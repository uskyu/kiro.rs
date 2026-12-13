//! 上下文自动压缩
//!
//! 背景：当输入接近 Kiro 上游实际可用窗口时，上游会静默截断输入并返回
//! `HTTP 200 + content: []`，客户端表现为「模型不回复」。本模块在请求转发前
//! 估算 token 数，超过阈值时主动丢弃较早的对话历史，把请求拉回安全区间。
//!
//! 说明：这里只处理「长度」，不重写工具历史；tool_use / tool_result 的合法性
//! 由 converter 的配对校验兜底。裁剪时仍尽量保证配对完整，避免丢失有效信息。

use std::collections::HashMap;
use std::sync::OnceLock;

use parking_lot::RwLock;
use serde_json::Value;

use crate::model::config::CompactionConfig;
use crate::token::count_tokens;

use super::converter::get_context_window_size;
use super::types::{Message, MessagesRequest};

/// 全局压缩配置
///
/// 与 `token::init_config` 同样的模式：应用启动时由 `main` 初始化，
/// 之后可由 Admin 层通过 [`set_config`] 动态更新。
static COMPACTION_CONFIG: OnceLock<RwLock<CompactionConfig>> = OnceLock::new();

/// 初始化全局压缩配置（应用启动时调用一次）
pub fn init_config(config: CompactionConfig) {
    let _ = COMPACTION_CONFIG.set(RwLock::new(config));
}

/// 读取当前全局压缩配置
///
/// 未初始化时返回默认配置（`enabled = false`），即不做任何压缩。
pub fn current_config() -> CompactionConfig {
    COMPACTION_CONFIG
        .get()
        .map(|config| config.read().clone())
        .unwrap_or_default()
}

/// 更新全局压缩配置（供 Admin 层动态修改）
pub fn set_config(config: CompactionConfig) {
    match COMPACTION_CONFIG.get() {
        Some(lock) => *lock.write() = config,
        None => {
            let _ = COMPACTION_CONFIG.set(RwLock::new(config));
        }
    }
}

/// 实际可用输入上限（实测值，比 `get_context_window_size` 的标称值保守）
///
/// 实测 Kiro 侧：haiku 约 200K，sonnet / opus 5.x 约 60 万；输入超过约 50 万时
/// 会静默丢弃大部分内容并返回空结果。因此非 haiku 模型按 550K 估算并留安全余量。
/// 标称窗口更小的旧模型（如 200K 的 4.5 系列）以标称值为上限，避免阈值超过真实容量。
fn effective_input_limit(model: &str) -> u64 {
    let empirical = if model.to_lowercase().contains("haiku") {
        200_000
    } else {
        // sonnet / opus 5.x 实测约 60 万，留安全余量
        550_000
    };
    let declared = get_context_window_size(model).max(1) as u64;
    empirical.min(declared)
}

/// 上游静默截断的危险水位
///
/// 实测输入超过约 50 万后，上游会丢弃大部分内容并返回空结果；
/// haiku 的实际容量则是 200K。
fn danger_limit(model: &str) -> u64 {
    effective_input_limit(model).min(500_000)
}

/// 压缩结果
#[derive(Debug, Clone)]
#[allow(dead_code)] // messages / compacted 供调用方展示或后续 Admin 使用
pub struct CompactionResult {
    /// 压缩后的消息列表
    pub messages: Vec<Message>,
    /// 压缩前估算的 token 数
    pub original_tokens: u64,
    /// 压缩后估算的 token 数
    pub compacted_tokens: u64,
    /// 是否真的执行了压缩
    pub compacted: bool,
    /// 丢弃的消息条数
    pub dropped_messages: usize,
}

/// 消息列表的工具调用索引
///
/// 预建一次，避免在反复试探裁剪边界时对每条消息重复扫描。
struct ToolIndex {
    /// tool_use id → 所在消息下标
    tool_use_at: HashMap<String, usize>,
    /// 每条消息引用的 tool_result tool_use_id
    tool_result_refs: Vec<Vec<String>>,
}

impl ToolIndex {
    fn build(messages: &[Message]) -> Self {
        let mut tool_use_at = HashMap::new();
        let mut tool_result_refs = Vec::with_capacity(messages.len());

        for (idx, msg) in messages.iter().enumerate() {
            let mut refs = Vec::new();
            if let Value::Array(blocks) = &msg.content {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("tool_use") => {
                            if let Some(id) = block.get("id").and_then(Value::as_str) {
                                tool_use_at.insert(id.to_string(), idx);
                            }
                        }
                        Some("tool_result") => {
                            if let Some(id) = block.get("tool_use_id").and_then(Value::as_str) {
                                refs.push(id.to_string());
                            }
                        }
                        _ => {}
                    }
                }
            }
            tool_result_refs.push(refs);
        }

        Self {
            tool_use_at,
            tool_result_refs,
        }
    }

    /// 判断 `start` 是否是一个安全的裁剪边界
    ///
    /// 条件：
    /// 1. 首条保留消息必须是 user（保证 user / assistant 交替不被破坏）
    /// 2. 开头连续的 user 消息中不能有 tool_result 引用已被丢弃的 tool_use
    ///    （tool_result 只可能引用更早的 tool_use，所以这类引用一定指向丢弃区）
    fn is_valid_boundary(&self, messages: &[Message], start: usize) -> bool {
        if start >= messages.len() {
            return true;
        }
        if messages[start].role != "user" {
            return false;
        }

        let mut i = start;
        while i < messages.len() && messages[i].role == "user" {
            for id in &self.tool_result_refs[i] {
                // 找不到 tool_use 的孤立 tool_result 交给 converter 清理，不算边界冲突
                if self.tool_use_at.get(id).is_some_and(|&idx| idx < start) {
                    return false;
                }
            }
            i += 1;
        }

        true
    }
}

/// 判断是否需要压缩并执行
///
/// 返回 `None` 表示无需压缩（未启用、未超阈值，或历史无法安全裁剪），
/// 请求保持原样。返回 `Some` 时 `req.messages` 已被就地裁剪。
pub fn maybe_compact(
    req: &mut MessagesRequest,
    model: &str,
    config: &CompactionConfig,
) -> Option<CompactionResult> {
    let original_tokens = estimate_request_tokens(req);

    // 未启用时仍检查危险水位：出现「模型不回复」时能直接从日志看到原因
    if !config.enabled {
        if original_tokens >= danger_limit(model) {
            tracing::warn!(
                model = %model,
                tokens = original_tokens,
                danger_tokens = danger_limit(model),
                "输入已接近上游静默截断危险区，但上下文压缩未启用（compaction.enabled=false）"
            );
        }
        return None;
    }

    // 1. 判断是否触发
    let window = effective_input_limit(model);
    let trigger_ratio = config.trigger_ratio.clamp(0.1, 1.0);
    let trigger_limit = (window as f64 * trigger_ratio) as u64;
    if original_tokens < trigger_limit {
        return None;
    }

    // 压缩目标水位必须低于触发线，否则压缩没有意义
    let target_ratio = config.target_ratio.clamp(0.1, 1.0);
    let target_limit = ((window as f64 * target_ratio) as u64)
        .min(trigger_limit.saturating_sub(trigger_limit / 10).max(1));

    // 本期只实现丢弃式压缩，其他策略回退并提示
    match config.strategy.as_str() {
        "drop" => {}
        "summarize" => {
            tracing::warn!(
                model = %model,
                "摘要式压缩（summarize）暂未实现，本次回退到丢弃式压缩"
            );
        }
        other => {
            tracing::warn!(
                model = %model,
                strategy = %other,
                "未知压缩策略，本次回退到丢弃式压缩"
            );
        }
    }

    // 2. 预计算每条消息的 token 数与工具索引
    let msg_tokens: Vec<u64> = req.messages.iter().map(count_message_tokens).collect();
    let tools = ToolIndex::build(&req.messages);

    // keep_recent_messages 是硬性下限：最近 N 条消息永不参与压缩
    let total = req.messages.len();
    let keep = config.keep_recent_messages.max(1).min(total);
    let max_start = total - keep;
    let mut start = max_start;

    // 起始点可能落在 assistant 或 tool_result 上，向前回退到合法边界：
    // - 首条保留消息必须是 user，避免破坏 user / assistant 交替
    // - 首条保留 user 不能引用已被丢弃的 tool_use（tool_use / tool_result 不拆散）
    while start > 0 && !tools.is_valid_boundary(&req.messages, start) {
        start -= 1;
    }

    if start == 0 {
        tracing::warn!(
            model = %model,
            original_tokens,
            message_count = total,
            trigger_tokens = trigger_limit,
            "上下文已超阈值，但历史无法安全裁剪（保留区覆盖全部消息或边界不合法），原样转发"
        );
        return None;
    }

    // 3. 从中段（最老的开始）持续丢弃，直到降到目标水位或触及 keep_recent 下限
    let mut compacted_tokens = original_tokens - msg_tokens[..start].iter().sum::<u64>();
    while compacted_tokens > target_limit && start < max_start {
        match (start + 1..=max_start).find(|&i| tools.is_valid_boundary(&req.messages, i)) {
            Some(next) => {
                compacted_tokens -= msg_tokens[start..next].iter().sum::<u64>();
                start = next;
            }
            None => {
                // 中间存在不合法边界（如 tool_use / tool_result 配对），
                // 继续保留这段历史比拆散配对更安全
                break;
            }
        }
    }

    if compacted_tokens > target_limit {
        tracing::debug!(
            model = %model,
            compacted_tokens,
            target_tokens = target_limit,
            keep_recent = keep,
            "压缩后仍高于目标水位（受 keep_recent 或不合法边界限制）"
        );
    }

    let dropped_messages = start;
    req.messages.drain(..start);
    let messages = req.messages.clone();

    // 4. 记录压缩结果
    tracing::info!(
        model = %model,
        window,
        trigger_tokens = trigger_limit,
        target_tokens = target_limit,
        original_tokens,
        compacted_tokens,
        dropped_messages,
        "上下文压缩生效"
    );
    tracing::info!(
        "上下文压缩: {} -> {} tokens（丢弃 {} 条消息）, model={}",
        original_tokens,
        compacted_tokens,
        dropped_messages,
        model
    );

    Some(CompactionResult {
        messages,
        original_tokens,
        compacted_tokens,
        compacted: true,
        dropped_messages,
    })
}

/// 估算整个请求（system + messages）的 token 数
fn estimate_request_tokens(req: &MessagesRequest) -> u64 {
    let system_tokens: u64 = req.system.as_ref().map_or(0, |system| {
        system.iter().map(|s| count_tokens(&s.text)).sum()
    });
    system_tokens + estimate_messages_tokens(&req.messages)
}

/// 估算一组消息的 token 数
fn estimate_messages_tokens(messages: &[Message]) -> u64 {
    messages.iter().map(count_message_tokens).sum()
}

/// 估算单条消息的 token 数（覆盖 string / content block 数组两种形式）
fn count_message_tokens(msg: &Message) -> u64 {
    match &msg.content {
        Value::String(text) => count_tokens(text),
        Value::Array(blocks) => blocks.iter().map(count_block_tokens).sum(),
        _ => 0,
    }
}

/// 估算单个内容块的 token 数
///
/// 图片（base64）不计入：它的体积与文本 token 不是同一量纲，
/// 计入会导致有图片的请求被误判超限。
fn count_block_tokens(block: &Value) -> u64 {
    let mut total = 0;

    if let Some(text) = block.get("text").and_then(Value::as_str) {
        total += count_tokens(text);
    }
    if let Some(thinking) = block.get("thinking").and_then(Value::as_str) {
        total += count_tokens(thinking);
    }

    match block.get("type").and_then(Value::as_str) {
        Some("tool_use") => {
            if let Some(input) = block.get("input") {
                let json = serde_json::to_string(input).unwrap_or_default();
                total += count_tokens(&json);
            }
        }
        Some("tool_result") => match block.get("content") {
            // tool_result 的内容可能是字符串，也可能是内容块数组
            Some(Value::String(text)) => total += count_tokens(text),
            Some(Value::Array(parts)) => {
                for part in parts {
                    if let Some(text) = part.get("text").and_then(Value::as_str) {
                        total += count_tokens(text);
                    }
                }
            }
            _ => {}
        },
        _ => {}
    }

    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anthropic::types::SystemMessage;
    use serde_json::json;

    /// 构造一个只含纯文本的消息（ASCII：4 字符 ≈ 1 token）
    fn text_message(role: &str, chars: usize) -> Message {
        Message {
            role: role.to_string(),
            content: Value::String("x".repeat(chars)),
        }
    }

    /// 构造带 tool_use 的 assistant 消息
    fn tool_use_message(id: &str, name: &str) -> Message {
        Message {
            role: "assistant".to_string(),
            content: json!([{
                "type": "tool_use",
                "id": id,
                "name": name,
                "input": {"path": "src/main.rs"}
            }]),
        }
    }

    /// 构造带 tool_result 的 user 消息
    fn tool_result_message(id: &str, result: &str) -> Message {
        Message {
            role: "user".to_string(),
            content: json!([{
                "type": "tool_result",
                "tool_use_id": id,
                "content": result
            }]),
        }
    }

    /// 构造测试请求（携带 system 提示词）
    fn request_with(model: &str, messages: Vec<Message>) -> MessagesRequest {
        MessagesRequest {
            model: model.to_string(),
            max_tokens: 8192,
            messages,
            stream: false,
            system: Some(vec![SystemMessage {
                text: "系统提示词".to_string(),
            }]),
            tools: None,
            tool_choice: None,
            thinking: None,
            output_config: None,
            metadata: None,
        }
    }

    /// 构造启用压缩的配置
    fn enabled_config(keep_recent: usize) -> CompactionConfig {
        CompactionConfig {
            enabled: true,
            keep_recent_messages: keep_recent,
            ..Default::default()
        }
    }

    /// 生成 n 条 user / assistant 交替的消息（每条 chars 个 ASCII 字符）
    fn alternating_messages(n: usize, chars: usize) -> Vec<Message> {
        (0..n)
            .map(|i| {
                let role = if i % 2 == 0 { "user" } else { "assistant" };
                text_message(role, chars)
            })
            .collect()
    }

    /// 收集消息列表里所有结构化 tool_use 的 id
    fn structured_tool_use_ids(messages: &[Message]) -> Vec<String> {
        let mut ids = Vec::new();
        for msg in messages {
            if let Value::Array(blocks) = &msg.content {
                for block in blocks {
                    if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                        if let Some(id) = block.get("id").and_then(Value::as_str) {
                            ids.push(id.to_string());
                        }
                    }
                }
            }
        }
        ids
    }

    #[test]
    fn effective_limit_uses_empirical_window() {
        // haiku 实测 200K，标称同值
        assert_eq!(effective_input_limit("claude-haiku-4-5-20251001"), 200_000);
        // sonnet-5 标称 1M，但实测约 60 万，按 550K 保守估算
        assert_eq!(effective_input_limit("claude-sonnet-5"), 550_000);
        // 标称 200K 的旧模型以标称值为上限
        assert_eq!(effective_input_limit("claude-sonnet-4-5-20250929"), 200_000);
    }

    #[test]
    fn no_compaction_below_threshold() {
        let mut req = request_with("claude-haiku-4-5-20251001", alternating_messages(3, 1_000));
        let original_len = req.messages.len();

        let result = maybe_compact(&mut req, "claude-haiku-4-5-20251001", &enabled_config(1));

        assert!(result.is_none(), "未超阈值不应触发压缩");
        assert_eq!(req.messages.len(), original_len);
    }

    #[test]
    fn disabled_config_never_compacts() {
        let mut req = request_with(
            "claude-haiku-4-5-20251001",
            alternating_messages(20, 50_000),
        );
        let original_len = req.messages.len();

        let result = maybe_compact(
            &mut req,
            "claude-haiku-4-5-20251001",
            &CompactionConfig::default(),
        );

        assert!(result.is_none(), "未启用压缩时应原样转发");
        assert_eq!(req.messages.len(), original_len);
    }

    #[test]
    fn drops_middle_and_keeps_recent() {
        // 21 条 * 30K tokens = 630K，远超 haiku 的 150K 触发线；末尾为 user
        let mut req = request_with(
            "claude-haiku-4-5-20251001",
            alternating_messages(21, 120_000),
        );
        let last_content = req.messages.last().unwrap().content.clone();

        // keep_recent = 5 时起点是 index 16（user），无需回退
        let result = maybe_compact(&mut req, "claude-haiku-4-5-20251001", &enabled_config(5))
            .expect("应触发压缩");

        assert!(result.compacted);
        assert_eq!(result.dropped_messages, 16);
        assert_eq!(req.messages.len(), 5);
        assert_eq!(result.messages.len(), 5);
        assert_eq!(req.messages[0].role, "user");
        for pair in req.messages.windows(2) {
            assert_ne!(
                pair[0].role, pair[1].role,
                "压缩后角色交替被破坏: {} -> {}",
                pair[0].role, pair[1].role
            );
        }
        assert_eq!(req.messages.last().unwrap().role, "user");
        assert_eq!(req.messages.last().unwrap().content, last_content);
        // system 不在 messages 里，压缩不会改动它
        assert_eq!(req.system.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn keeps_tool_use_and_tool_result_together() {
        let big = 120_000;
        let messages = vec![
            text_message("user", big),
            text_message("assistant", big),
            text_message("user", big),
            text_message("assistant", big),
            text_message("user", big),
            tool_use_message("toolu_1", "Read"),
            tool_result_message("toolu_1", "file content"),
            text_message("assistant", big),
            text_message("user", big),
        ];
        let mut req = request_with("claude-haiku-4-5-20251001", messages);

        // keep_recent = 2 时起点是 assistant（index 7），回退到 tool_result（index 6）仍不合法，
        // 必须再回退到它对应的 tool_use（index 5）之前的 user（index 4）
        let result = maybe_compact(&mut req, "claude-haiku-4-5-20251001", &enabled_config(2))
            .expect("应触发压缩");

        assert_eq!(result.dropped_messages, 4);
        assert_eq!(req.messages.len(), 5);
        assert_eq!(req.messages[0].role, "user");
        assert_eq!(req.messages[1].role, "assistant");

        // tool_use 与 tool_result 必须一起保留
        assert!(
            structured_tool_use_ids(&req.messages).contains(&"toolu_1".to_string()),
            "tool_use 应被保留"
        );

        // 保留区内每个 tool_result 都必须能找到对应的 tool_use
        let kept_ids = structured_tool_use_ids(&req.messages);
        for msg in &req.messages {
            if let Value::Array(blocks) = &msg.content {
                for block in blocks {
                    if block.get("type").and_then(Value::as_str) == Some("tool_result") {
                        let id = block
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .expect("tool_result 必须带 tool_use_id");
                        assert!(
                            kept_ids.iter().any(|kept| kept == id),
                            "tool_result 引用了被丢弃的 tool_use: {}",
                            id
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn compacted_tokens_are_lower() {
        let mut req = request_with(
            "claude-haiku-4-5-20251001",
            alternating_messages(21, 120_000),
        );

        // keep_recent = 3 时保留最后 3 条（各 30K），可降到目标水位 100K 以下
        let result = maybe_compact(&mut req, "claude-haiku-4-5-20251001", &enabled_config(3))
            .expect("应触发压缩");

        assert!(
            result.compacted_tokens < result.original_tokens,
            "压缩后 token 应下降: {} -> {}",
            result.original_tokens,
            result.compacted_tokens
        );
        // 21 条 * 30000 = 630000，丢弃 18 条后剩 3 条
        assert_eq!(result.original_tokens, 630_007);
        assert_eq!(result.compacted_tokens, 90_007);
        assert!(result.compacted_tokens <= 100_000, "应达到目标水位");
    }

    #[test]
    fn keep_recent_larger_than_total_does_not_panic() {
        let mut req = request_with(
            "claude-haiku-4-5-20251001",
            alternating_messages(5, 120_000),
        );
        let original_len = req.messages.len();

        let result = maybe_compact(&mut req, "claude-haiku-4-5-20251001", &enabled_config(100));

        assert!(result.is_none(), "保留数超过总消息数时不应压缩");
        assert_eq!(req.messages.len(), original_len);
    }

    #[test]
    fn summarize_strategy_falls_back_to_drop() {
        let mut req = request_with(
            "claude-haiku-4-5-20251001",
            alternating_messages(21, 120_000),
        );

        let config = CompactionConfig {
            enabled: true,
            keep_recent_messages: 5,
            strategy: "summarize".to_string(),
            ..Default::default()
        };
        let result = maybe_compact(&mut req, "claude-haiku-4-5-20251001", &config)
            .expect("summarize 应回退到 drop 并执行压缩");

        assert!(result.compacted);
        assert_eq!(result.dropped_messages, 16);
    }
}
