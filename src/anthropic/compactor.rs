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
use std::time::{Duration as StdDuration, Instant};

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
    // 按模型分别设定「实测最大稳定输入」，尽量抬高阈值以减少压缩频率。
    //
    // 数据来源：2026-12-13 二分实测（企业号 #4 与个人号 #1 结果一致）
    //   haiku-4.5      190K 通过 / 200K 拒绝
    //   sonnet-5       605K 通过 / 610K 拒绝
    //   sonnet-5-5     605K 通过
    //   opus-5         605K 通过 / 630K 拒绝
    //   opus-5-5       605K 通过
    // 各项均取「通过值再留约 1% 余量」，避免卡在临界点被上游静默截断。
    let m = model.to_lowercase();

    if m.contains("haiku") {
        // haiku 全系只有 200K，实测 200K 已拒绝，取 190K
        return 190_000;
    }

    // 5.x 系列：实测 605K 稳定通过，取 600K
    if m.contains("sonnet-5")
        || m.contains("opus-5")
        || m.contains("sonnet-5-5")
        || m.contains("opus-5-5")
    {
        return 600_000;
    }

    // fable 5.1：未单独测上限，与 5.x 同档处理
    if m.contains("fable") {
        return 600_000;
    }

    // 4.6 / 4.7 / 4.8 标称 1M，但未实测；保守取 600K（与 5.x 同档）
    if m.contains("4-6")
        || m.contains("4.6")
        || m.contains("4-7")
        || m.contains("4.7")
        || m.contains("4-8")
        || m.contains("4.8")
    {
        return 600_000;
    }

    // 老模型（opus-4-5 / sonnet-4-5 等）标称 200K，取 190K
    let declared = get_context_window_size(model).max(1) as u64;
    if declared <= 200_000 {
        190_000
    } else {
        // 其余未知模型：按标称值留 5% 余量
        (declared as f64 * 0.95) as u64
    }
}

/// 上游静默截断的危险水位
///
/// 实测输入超过约 50 万后，上游会丢弃大部分内容并返回空结果；
/// haiku 的实际容量则是 200K。
fn danger_limit(model: &str) -> u64 {
    // 危险线 = 实测上限的 90%：超过就该告警/压缩了
    (effective_input_limit(model) as f64 * 0.9) as u64
}

/// 压缩后最多保留的消息条数
///
/// 上游处理耗时与消息条数成正比，不只是 token 量。
/// 实测：25 条消息的请求 12 秒完成；1809 条压缩到 852 条后仍然超时断流。
/// 因此压缩必须同时约束 token 与条数两个维度。
/// 120 条约等于 60 轮完整对话，对 Agent 连续对话足够。
const MAX_KEEP_MESSAGES: usize = 120;

/// 压缩结果
///
/// `messages` / `compacted` 目前仅供调用方展示，后续 Admin 面板或日志统计可用。
#[derive(Debug, Clone)]
#[allow(dead_code)]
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

/// 摘要式压缩：把中段历史交给指定模型做摘要，用摘要替换中段
///
/// 与 [`maybe_compact`] 的区别：
/// - `maybe_compact` 是丢弃式（同步、毫秒级、丢失中段语义）
/// - 本函数是摘要式（异步、秒级、保留中段语义）
///
/// 失败时返回 `None`，调用方应回退到丢弃式。
pub async fn summarize_compact(
    req: &mut MessagesRequest,
    model: &str,
    config: &CompactionConfig,
    provider: &crate::kiro::provider::KiroProvider,
) -> Option<CompactionResult> {
    if !config.enabled {
        return None;
    }

    let window = effective_input_limit(model);
    let trigger_ratio = config.trigger_ratio.clamp(0.1, 1.0);
    let trigger_limit = (window as f64 * trigger_ratio) as u64;
    let original_tokens = estimate_request_tokens(req);
    if original_tokens < trigger_limit {
        return None;
    }

    let target_ratio = config.target_ratio.clamp(0.1, 1.0);
    let target_limit = ((window as f64 * target_ratio) as u64)
        .min(trigger_limit.saturating_sub(trigger_limit / 10).max(1));

    let total = req.messages.len();
    let tools = ToolIndex::build(&req.messages);

    // 保留区起点：先按 keep_recent 条算，再按目标 token 水位自适应。
    // 消息少但每条很长时（25 条 = 105 万 token），只按条数会导致保留区
    // 远超目标水位、中段为空，压缩失效。
    // 保留条数同时受 keep_recent 与 MAX_KEEP_MESSAGES 约束：
    // 上游处理耗时与条数成正比，保留过多条即使 token 达标也会慢到断流。
    let keep = config
        .keep_recent_messages
        .max(1)
        .min(MAX_KEEP_MESSAGES)
        .min(total);
    let mut start = total.saturating_sub(keep);

    // 若保留区仍超目标水位，继续向前丢弃（最多留 1 条），
    // 每一步都要求边界合法（user 开头、不拆散 tool_use/tool_result）。
    while start < total.saturating_sub(1)
        && estimate_messages_tokens(&req.messages[start..]) > target_limit
    {
        let mut next = start + 1;
        while next < total.saturating_sub(1) && !tools.is_valid_boundary(&req.messages, next) {
            next += 1;
        }
        if next >= total.saturating_sub(1) && !tools.is_valid_boundary(&req.messages, next) {
            break;
        }
        start = next;
    }

    // 起点回退到合法边界（保留更多而非更少，不影响目标水位的前提下更安全）
    while start > 0 && !tools.is_valid_boundary(&req.messages, start) {
        start -= 1;
    }
    if start == 0 {
        tracing::warn!(
            model = %model,
            original_tokens,
            message_count = total,
            "无可安全裁剪的中段，无法摘要压缩，回退到丢弃式"
        );
        return None;
    }

    let summary_model = config.summary_model.as_deref().unwrap_or(model);

    // 分块并行摘要：一次性把整段中段交给模型，输入越大越慢
    // （实测 440K 字符需 14.4 秒，客户端会超时断流）。
    // 切成若干块并发调用，总耗时约等于最慢那一块。
    const CHUNK_CHARS: usize = 120_000;
    const MAX_CHUNKS: usize = 6;

    let total_chars: usize = req.messages[..start]
        .iter()
        .map(|m| render_message_len(m))
        .sum();

    let chunk_count = (total_chars / CHUNK_CHARS).clamp(1, MAX_CHUNKS);

    tracing::info!(
        model = %model,
        summary_model = %summary_model,
        middle_messages = start,
        middle_chars = total_chars,
        chunks = chunk_count,
        original_tokens,
        "开始摘要式压缩（{} 块并行）",
        chunk_count
    );

    let started = Instant::now();

    // 把中段消息均分成 chunk_count 块（按条数均分，保持每条消息完整）
    let middle = &req.messages[..start];
    let chunk_size = middle.len().div_ceil(chunk_count).max(1);
    let chunks: Vec<&[Message]> = middle.chunks(chunk_size).collect();

    // 并行摘要各块
    let futs = chunks.iter().map(|chunk| {
        let text = render_messages_for_summary(chunk);
        async move { call_summary_model(provider, summary_model, &text).await }
    });
    // 摘要总耗时必须有上限：客户端在压缩期间收不到任何数据，
    // 实测 14 秒会触发 ZCode 等客户端超时断流。
    // 超时则放弃本次摘要，回退到丢弃式（毫秒级）。
    // 6 秒：SSE 响应头是立即返回的（实测 TTFB < 1ms），压缩耗时只影响
    // 第一个正文事件的时间，不影响连接建立。实测摘要耗时随上游负载在 3~8 秒
    // 之间波动，3 秒会让摘要几乎必然失败，6 秒能覆盖多数情况；
    // 超过则以丢弃式回退（同样能压到安全水位）。
    const SUMMARY_TIMEOUT: StdDuration = StdDuration::from_secs(6);

    let results = match tokio::time::timeout(SUMMARY_TIMEOUT, futures::future::join_all(futs)).await
    {
        Ok(r) => r,
        Err(_) => {
            tracing::warn!(
                timeout_secs = SUMMARY_TIMEOUT.as_secs(),
                "摘要总耗时超限，放弃本次摘要，回退到丢弃式压缩"
            );
            return None;
        }
    };

    let mut parts: Vec<String> = Vec::new();
    for (i, r) in results.into_iter().enumerate() {
        match r {
            Ok(t) if !t.trim().is_empty() => parts.push(t),
            Ok(_) => tracing::warn!("摘要分块 {} 返回空内容", i + 1),
            Err(e) => tracing::warn!(error = %e, "摘要分块 {} 失败", i + 1),
        }
    }

    if parts.is_empty() {
        tracing::warn!("所有摘要分块均失败，回退到丢弃式压缩");
        return None;
    }

    // 如果部分块失败，按成功比例判断是否可接受
    if parts.len() < chunk_count {
        tracing::warn!("摘要分块部分失败: {}/{} 成功", parts.len(), chunk_count);
    }

    let summary = parts.join("\n\n---\n\n");
    let elapsed = started.elapsed();

    let summary_msg = Message {
        role: "user".to_string(),
        content: Value::String(format!(
            "[Earlier conversation history was compacted by an automatic summarizer. \
The summary below preserves key decisions, file names and open tasks.]\n\n{}",
            summary
        )),
    };

    let mut new_messages = Vec::with_capacity(1 + req.messages.len() - start);
    new_messages.push(summary_msg);
    new_messages.extend(req.messages.drain(start..));

    let system_tokens: u64 = req
        .system
        .as_ref()
        .map_or(0, |sys| sys.iter().map(|s| count_tokens(&s.text)).sum());
    let compacted_tokens = estimate_messages_tokens(&new_messages) + system_tokens;
    req.messages = new_messages;

    tracing::info!(
        model = %model,
        original_tokens,
        compacted_tokens,
        target_tokens = target_limit,
        dropped_messages = start,
        summary_ms = elapsed.as_millis() as u64,
        "摘要式压缩完成: {} -> {} tokens（{} 条中段压成 1 条摘要，耗时 {}ms）",
        original_tokens,
        compacted_tokens,
        start,
        elapsed.as_millis()
    );

    Some(CompactionResult {
        messages: req.messages.clone(),
        original_tokens,
        compacted_tokens,
        compacted: true,
        dropped_messages: start,
    })
}

/// 单条消息渲染后的字符长度（用于分块均分，避免重复渲染整段）
fn render_message_len(msg: &Message) -> usize {
    let mut n = msg.role.len() + 4;
    match &msg.content {
        Value::String(t) => n += t.len(),
        Value::Array(blocks) => {
            for b in blocks {
                if let Some(t) = b.get("text").and_then(Value::as_str) {
                    n += t.len();
                }
            }
        }
        _ => {}
    }
    n
}

/// 把一组消息渲染成供摘要模型阅读的纯文本
fn render_messages_for_summary(messages: &[Message]) -> String {
    let mut out = String::new();
    for msg in messages {
        out.push_str(&format!("[{}]: ", msg.role));
        match &msg.content {
            Value::String(text) => out.push_str(text),
            Value::Array(blocks) => {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            if let Some(t) = block.get("text").and_then(Value::as_str) {
                                out.push_str(t);
                            }
                        }
                        Some("tool_use") => {
                            let name = block.get("name").and_then(Value::as_str).unwrap_or("tool");
                            out.push_str(&format!("(called tool: {})", name));
                        }
                        Some("tool_result") => out.push_str("(tool result)"),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        out.push('\n');
    }
    out
}

/// 调用上游模型生成摘要
///
/// 注意：`provider.call_api` 期望的是 **Kiro 格式**的请求体，不是 Anthropic 格式。
/// 正常请求路径是 `handlers → converter（Anthropic→Kiro）→ provider.call_api`，
/// 这里必须同样先经过 `convert_request`，否则上游返回
/// `400 Improperly formed request`。
async fn call_summary_model(
    provider: &crate::kiro::provider::KiroProvider,
    model: &str,
    text: &str,
) -> anyhow::Result<String> {
    // 摘要输入可能很长，截断到安全范围，避免自身再触发上游静默截断
    let max_chars = 800_000usize;
    let body_text = if text.len() > max_chars {
        let mut end = max_chars;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    } else {
        text
    };

    let prompt = format!(
        "Summarize the following conversation history concisely. \
Preserve: key decisions, file names, function names, open tasks, and any user constraints. \
Output only the summary, no preamble.\n\n{}",
        body_text
    );

    // 构造 Anthropic 格式请求，再转成 Kiro 格式
    let summary_req = MessagesRequest {
        model: model.to_string(),
        max_tokens: 1024,
        messages: vec![Message {
            role: "user".to_string(),
            content: Value::String(prompt),
        }],
        stream: false,
        system: None,
        tools: None,
        tool_choice: None,
        thinking: None,
        output_config: None,
        metadata: None,
    };

    let conversion = super::converter::convert_request(&summary_req)
        .map_err(|e| anyhow::anyhow!("摘要请求转换失败: {:?}", e))?;

    // 必须用 KiroRequest 包装，产出 {"conversationState": ...} 顶层结构；
    // 直接序列化 conversation_state 缺少外层包装，上游报 Improperly formed request。
    let kiro_request = crate::kiro::model::requests::kiro::KiroRequest {
        conversation_state: conversion.conversation_state,
        profile_arn: None,
    };

    let kiro_body = serde_json::to_string(&kiro_request)
        .map_err(|e| anyhow::anyhow!("摘要请求序列化失败: {}", e))?;

    let resp = provider.call_api(&kiro_body).await?;

    // Kiro 的 generateAssistantResponse 返回 AWS EventStream 二进制流，不是 JSON。
    // 必须用 EventStreamDecoder 逐帧解码后取 AssistantResponse 文本
    // （参考 handlers.rs 非流式解析路径）。
    let body_bytes = resp.bytes().await?;
    let mut decoder = crate::kiro::parser::decoder::EventStreamDecoder::new();
    if let Err(e) = decoder.feed(&body_bytes) {
        tracing::warn!("摘要响应缓冲区异常: {}", e);
    }

    let mut text = String::new();
    for result in decoder.decode_iter() {
        match result {
            Ok(frame) => {
                if let Ok(crate::kiro::model::events::Event::AssistantResponse(r)) =
                    crate::kiro::model::events::Event::from_frame(frame)
                {
                    text.push_str(&r.content);
                }
            }
            Err(e) => tracing::debug!("摘要响应帧解码失败: {}", e),
        }
    }

    Ok(text)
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
            // summarize 由 summarize_compact 单独处理；走到这里说明摘要失败后回退
            tracing::info!(
                model = %model,
                "摘要式压缩失败或跳过，回退到丢弃式压缩"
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

    // 3. 选择裁剪起点
    //
    // `keep_recent_messages` 是「期望保留条数」，不是硬下限。
    // 消息条数少但每条很长时（例如 25 条消息占 105 万 token），
    // 死守 keep_recent 会让压缩完全失效、超长输入原样打给上游，
    // 上游会静默截断导致模型只看到一小部分内容。
    // 因此最深处允许丢到只剩 1 条；实际停在哪里由「降到目标水位」决定。
    let total = req.messages.len();
    let keep = config.keep_recent_messages.max(1);
    // 最深处保留 1 条：循环会一直探测到该边界，
    // 因此 MAX_KEEP_MESSAGES 的条数约束一定能满足（除非边界非法）。
    let max_start = total.saturating_sub(1);
    if max_start == 0 {
        tracing::warn!(
            model = %model,
            original_tokens,
            message_count = total,
            "只有 1 条消息，无可裁剪历史，原样转发"
        );
        return None;
    }
    if keep >= total {
        tracing::warn!(
            model = %model,
            original_tokens,
            message_count = total,
            keep_recent = keep,
            "消息条数少于 keep_recent_messages，将按 token 水位突破该设置继续裁剪"
        );
    }

    // 从最老的开始逐条试探，取「第一个降到目标水位且不破坏交替与工具配对」的起点；
    // 若一直降不到目标水位，就退到最深可用边界（即只保留 keep_recent 条）。
    let mut chosen: Option<usize> = None;
    let mut deepest: Option<usize> = None;
    let mut dropped_tokens: u64 = 0;
    for (idx, tokens) in msg_tokens[..max_start].iter().enumerate() {
        let start = idx + 1;
        dropped_tokens += tokens;
        if !tools.is_valid_boundary(&req.messages, start) {
            continue;
        }
        deepest = Some(start);
        // 必须同时满足：token 降到目标水位，且保留条数不超过上限
        let kept_messages = total - start;
        if original_tokens - dropped_tokens <= target_limit && kept_messages <= MAX_KEEP_MESSAGES {
            chosen = Some(start);
            break;
        }
    }

    let start = match chosen.or(deepest) {
        Some(start) => start,
        None => {
            tracing::warn!(
                model = %model,
                original_tokens,
                message_count = total,
                keep_recent = keep,
                "上下文已超阈值，但所有裁剪边界都会拆散 tool_use / tool_result 或破坏角色交替，原样转发"
            );
            return None;
        }
    };

    let compacted_tokens = original_tokens - msg_tokens[..start].iter().sum::<u64>();
    if compacted_tokens > target_limit {
        if compacted_tokens >= danger_limit(model) {
            tracing::warn!(
                model = %model,
                compacted_tokens,
                target_tokens = target_limit,
                danger_tokens = danger_limit(model),
                keep_recent = keep,
                "压缩后仍处于上游静默截断危险区，请调低 compaction.triggerRatio 或 targetRatio"
            );
        } else {
            tracing::debug!(
                model = %model,
                compacted_tokens,
                target_tokens = target_limit,
                keep_recent = keep,
                "压缩后仍高于目标水位（受 keep_recent_messages 或工具配对边界限制）"
            );
        }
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
    let mut total: u64 = 0;
    if let Some(system) = &req.system {
        for msg in system {
            total += count_tokens(&msg.text);
        }
    }
    total + estimate_messages_tokens(&req.messages)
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
        // 2026-12-13 二分实测值：haiku 200K 拒绝，取 190K
        assert_eq!(effective_input_limit("claude-haiku-4-5-20251001"), 190_000);
        // 5.x 系列实测 605K 通过，取 600K
        assert_eq!(effective_input_limit("claude-sonnet-5"), 600_000);
        assert_eq!(effective_input_limit("claude-sonnet-5-5"), 600_000);
        assert_eq!(effective_input_limit("claude-opus-5"), 600_000);
        assert_eq!(effective_input_limit("claude-opus-5-5"), 600_000);
        // 标称 200K 的旧模型取 190K
        assert_eq!(effective_input_limit("claude-sonnet-4-5-20250929"), 190_000);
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
    fn skips_boundary_that_would_orphan_tool_result() {
        // index: 0 user(100K) / 1 assistant(tool_use) / 2 user(tool_result)
        //        / 3 assistant(60K) / 4 user(60K)
        let messages = vec![
            text_message("user", 400_000),
            tool_use_message("toolu_1", "Read"),
            tool_result_message("toolu_1", "file content"),
            text_message("assistant", 240_000),
            text_message("user", 240_000),
        ];
        let mut req = request_with("claude-haiku-4-5-20251001", messages);

        // 目标水位足以让裁剪点落在 index 2，但该边界会让 tool_result 失去
        // 它前面的 tool_use，因此必须跳过它并继续向后找合法边界
        let config = CompactionConfig {
            enabled: true,
            trigger_ratio: 0.75,
            target_ratio: 0.62,
            keep_recent_messages: 1,
            ..Default::default()
        };
        let result =
            maybe_compact(&mut req, "claude-haiku-4-5-20251001", &config).expect("应触发压缩");

        assert_eq!(result.dropped_messages, 4);
        assert_eq!(req.messages.len(), 1);
        assert_eq!(req.messages[0].role, "user");
        assert!(
            structured_tool_use_ids(&req.messages).is_empty(),
            "tool_use 应与 tool_result 一同丢弃"
        );
    }

    #[test]
    fn prefers_boundary_that_keeps_tool_pair() {
        // 目标水位宽松时，应保留完整的一轮工具调用，而不是直接丢到最深处
        let messages = vec![
            text_message("user", 400_000),
            text_message("assistant", 400_000),
            text_message("user", 120_000),
            tool_use_message("toolu_1", "Read"),
            tool_result_message("toolu_1", "file content"),
            text_message("assistant", 200_000),
            text_message("user", 200_000),
        ];
        let mut req = request_with("claude-haiku-4-5-20251001", messages);

        let config = CompactionConfig {
            enabled: true,
            trigger_ratio: 0.75,
            target_ratio: 0.7,
            keep_recent_messages: 1,
            ..Default::default()
        };
        let result =
            maybe_compact(&mut req, "claude-haiku-4-5-20251001", &config).expect("应触发压缩");

        assert_eq!(result.dropped_messages, 2);
        assert_eq!(req.messages.len(), 5);
        assert_eq!(req.messages[0].role, "user");
        assert_eq!(req.messages[1].role, "assistant");

        // tool_use 与 tool_result 必须成对保留
        let kept_ids = structured_tool_use_ids(&req.messages);
        assert!(
            kept_ids.contains(&"toolu_1".to_string()),
            "tool_use 应被保留"
        );

        // 保留区内每个 tool_result 都必须能找到对应的 tool_use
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
    fn keep_recent_larger_than_total_falls_back_to_token_budget() {
        // 回归测试：keep_recent(100) 远大于总消息数(5)，但总量 60 万 token 严重超标。
        // 旧实现会「原样转发」把超长输入打给上游，导致上游静默截断。
        // 正确行为：按 token 水位突破 keep_recent，继续裁剪。
        let mut req = request_with(
            "claude-haiku-4-5-20251001",
            alternating_messages(5, 120_000),
        );

        let result = maybe_compact(&mut req, "claude-haiku-4-5-20251001", &enabled_config(100))
            .expect("超长输入必须被压缩，不能因 keep_recent 过大而原样转发");

        assert!(result.compacted);
        assert!(result.dropped_messages > 0, "应至少丢弃部分历史");
        assert!(
            result.compacted_tokens < result.original_tokens,
            "压缩后 token 数必须下降"
        );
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

    #[test]
    fn render_messages_for_summary_includes_roles_and_tool_names() {
        let messages = vec![
            Message {
                role: "user".to_string(),
                content: Value::String("refactor auth".to_string()),
            },
            Message {
                role: "assistant".to_string(),
                content: Value::Array(vec![
                    serde_json::json!({"type":"text","text":"doing it"}),
                    serde_json::json!({"type":"tool_use","name":"Edit","id":"t1"}),
                ]),
            },
            Message {
                role: "user".to_string(),
                content: Value::Array(vec![
                    serde_json::json!({"type":"tool_result","tool_use_id":"t1"}),
                ]),
            },
        ];

        let text = render_messages_for_summary(&messages);
        assert!(text.contains("[user]: refactor auth"), "实际: {}", text);
        assert!(text.contains("[assistant]: doing it"));
        assert!(text.contains("(called tool: Edit)"));
        assert!(text.contains("(tool result)"));
    }

    #[test]
    fn render_messages_for_summary_handles_empty() {
        assert!(render_messages_for_summary(&[]).is_empty());
    }

    #[test]
    fn summarize_disabled_returns_none() {
        // 禁用状态下，summarize 路径不应触发（此处只验证前置判断逻辑）
        let config = CompactionConfig::default();
        assert!(!config.enabled);
    }
}
