//! Admin API 类型定义

use serde::{Deserialize, Serialize};

// ============ 凭据状态 ============

/// 所有凭据状态响应
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialsStatusResponse {
    /// 凭据总数
    pub total: usize,
    /// 可用凭据数量（未禁用）
    pub available: usize,
    /// 当前活跃凭据 ID
    pub current_id: u64,
    /// 各凭据状态列表
    pub credentials: Vec<CredentialStatusItem>,
}

/// 单个凭据的状态信息
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CredentialStatusItem {
    /// 凭据唯一 ID
    pub id: u64,
    /// 优先级（数字越小优先级越高）
    pub priority: u32,
    /// 是否被禁用
    pub disabled: bool,
    /// 连续失败次数
    pub failure_count: u32,
    /// 是否为当前活跃凭据
    pub is_current: bool,
    /// Token 过期时间（RFC3339 格式）
    pub expires_at: Option<String>,
    /// 认证方式
    pub auth_method: Option<String>,
    /// 是否有 Profile ARN
    pub has_profile_arn: bool,
    /// refreshToken 的 SHA-256 哈希（仅 OAuth 凭据，用于前端去重）
    pub refresh_token_hash: Option<String>,
    /// kiroApiKey 的 SHA-256 哈希（仅 API Key 凭据，用于前端去重）
    pub api_key_hash: Option<String>,
    /// kiroApiKey 的脱敏展示（仅 API Key 凭据，用于前端显示）
    pub masked_api_key: Option<String>,
    /// 用户邮箱（用于前端显示）
    pub email: Option<String>,
    /// API 调用成功次数
    pub success_count: u64,
    /// 最后一次 API 调用时间（RFC3339 格式）
    pub last_used_at: Option<String>,
    /// 是否配置了凭据级代理
    pub has_proxy: bool,
    /// 代理 URL（用于前端展示）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxy_url: Option<String>,
    /// Token 刷新连续失败次数
    pub refresh_failure_count: u32,
    /// 禁用原因
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled_reason: Option<String>,
    /// 端点名称（决定该凭据走哪套 Kiro API，已回退到默认端点）
    pub endpoint: String,
    /// 冷冻剩余秒数（0 = 未冷冻或已解冻）
    #[serde(default)]
    pub freeze_remaining_secs: u64,
    /// 连续冷冻次数（用于前端展示指数退避进度）
    #[serde(default)]
    pub freeze_count: u32,
    /// 该凭据最大并发数（同时承接的请求数上限）
    pub max_concurrency: u32,
    /// 当前在途请求数
    pub in_flight: u32,
    /// 429 冷却剩余秒数（0 = 未冷却）
    pub cooldown_remaining_secs: u64,
}

// ============ 操作请求 ============

/// 启用/禁用凭据请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetDisabledRequest {
    /// 是否禁用
    pub disabled: bool,
}

/// 修改优先级请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetPriorityRequest {
    /// 新优先级值
    pub priority: u32,
}

/// 批量设置凭据并发上限请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetConcurrencyRequest {
    /// 要设置的凭据 ID 列表
    pub ids: Vec<u64>,
    /// 最大并发数（1..=1000）
    pub max_concurrency: u32,
}

/// 添加凭据请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCredentialRequest {
    /// 刷新令牌（OAuth 凭据必填，API Key 凭据不需要）
    pub refresh_token: Option<String>,

    /// 认证方式（可选，默认 social）
    #[serde(default = "default_auth_method")]
    pub auth_method: String,

    /// OIDC Client ID（IdC 认证需要）
    pub client_id: Option<String>,

    /// OIDC Client Secret（IdC 认证需要）
    pub client_secret: Option<String>,

    /// 优先级（可选，默认 0）
    #[serde(default)]
    pub priority: u32,

    /// 凭据级 Region 配置（用于 OIDC token 刷新）
    /// 未配置时回退到 config.json 的全局 region
    pub region: Option<String>,

    /// 凭据级 Auth Region（用于 Token 刷新）
    pub auth_region: Option<String>,

    /// 凭据级 API Region（用于 API 请求）
    pub api_region: Option<String>,

    /// 凭据级 Machine ID（可选，64 位字符串）
    /// 未配置时回退到 config.json 的 machineId
    pub machine_id: Option<String>,

    /// 用户邮箱（可选，用于前端显示）
    pub email: Option<String>,

    /// 凭据级代理 URL（可选，特殊值 "direct" 表示不使用代理）
    pub proxy_url: Option<String>,

    /// 凭据级代理认证用户名（可选）
    pub proxy_username: Option<String>,

    /// 凭据级代理认证密码（可选）
    pub proxy_password: Option<String>,

    /// Kiro API Key（API Key 凭据必填，格式: ksk_xxxxxxxx）
    /// 设置后直接作为 Bearer Token 使用，无需 refreshToken
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kiro_api_key: Option<String>,

    /// 端点名称（可选，未配置时使用 config.defaultEndpoint）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

/// 更新凭据请求（仅允许修改运行时配置字段）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCredentialRequest {
    /// 代理 URL（null=清空, 字符串=设置, 字段不存在=不修改）
    #[serde(default, deserialize_with = "deserialize_optional_field")]
    pub proxy_url: Option<Option<String>>,

    /// 代理用户名
    #[serde(default, deserialize_with = "deserialize_optional_field")]
    pub proxy_username: Option<Option<String>>,

    /// 代理密码
    #[serde(default, deserialize_with = "deserialize_optional_field")]
    pub proxy_password: Option<Option<String>>,

    /// 端点名称
    #[serde(default, deserialize_with = "deserialize_optional_field")]
    pub endpoint: Option<Option<String>>,

    /// Auth Region
    #[serde(default, deserialize_with = "deserialize_optional_field")]
    pub auth_region: Option<Option<String>>,

    /// API Region
    #[serde(default, deserialize_with = "deserialize_optional_field")]
    pub api_region: Option<Option<String>>,

    /// Machine ID
    #[serde(default, deserialize_with = "deserialize_optional_field")]
    pub machine_id: Option<Option<String>>,

    /// 最大并发数（缺失=不修改, 取值 1..=1000）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u32>,
}

/// 反序列化 Option<Option<String>>：
/// - 字段不存在 → None（不修改）
/// - 字段为 null → Some(None)（清空）
/// - 字段为字符串 → Some(Some(value))（设置）
fn deserialize_optional_field<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<String> = Option::deserialize(deserializer)?;
    Ok(Some(value))
}

fn default_auth_method() -> String {
    "social".to_string()
}

/// 批量导出凭据请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCredentialsRequest {
    /// 要导出的凭据 ID 列表
    pub ids: Vec<u64>,
}

/// 添加凭据成功响应
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCredentialResponse {
    pub success: bool,
    pub message: String,
    /// 新添加的凭据 ID
    pub credential_id: u64,
    /// 用户邮箱（如果获取成功）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

// ============ 余额查询 ============

/// 余额查询响应
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceResponse {
    /// 凭据 ID
    pub id: u64,
    /// 订阅类型
    pub subscription_title: Option<String>,
    /// 当前使用量
    pub current_usage: f64,
    /// 使用限额
    pub usage_limit: f64,
    /// 剩余额度
    pub remaining: f64,
    /// 使用百分比
    pub usage_percentage: f64,
    /// 下次重置时间（Unix 时间戳）
    pub next_reset_at: Option<f64>,
}

// ============ 负载均衡配置 ============

/// 负载均衡模式响应
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadBalancingModeResponse {
    /// 当前模式（"priority" / "balanced" / "sub"）
    pub mode: String,
}

/// 设置负载均衡模式请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetLoadBalancingModeRequest {
    /// 模式（"priority" / "balanced" / "sub"）
    pub mode: String,
}

/// 默认系统提示词响应
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemPromptResponse {
    pub default_system_prompt: String,
}

/// 设置默认系统提示词请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSystemPromptRequest {
    pub default_system_prompt: String,
}

// ============ 模型级系统提示词映射 ============

/// 模型级系统提示词映射响应
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSystemPromptsResponse {
    /// 模型名称 → 专用系统提示词
    pub model_system_prompts: std::collections::HashMap<String, String>,
    /// 注入位置："prepend" 或 "append"
    pub system_prompt_position: String,
}

/// 设置模型级系统提示词映射请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetModelSystemPromptsRequest {
    /// 模型名称 → 专用系统提示词
    pub model_system_prompts: std::collections::HashMap<String, String>,
    /// 注入位置："prepend" 或 "append"
    #[serde(default = "default_prompt_position")]
    pub system_prompt_position: String,
}

fn default_prompt_position() -> String {
    "prepend".to_string()
}

// ============ 上下文压缩配置 ============

/// 上下文压缩配置响应
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionResponse {
    /// 总开关
    pub enabled: bool,
    /// 触发压缩的窗口占比（0.1~1.0）
    pub trigger_ratio: f64,
    /// 压缩后的目标窗口占比（0.1~1.0），必须小于 trigger_ratio
    pub target_ratio: f64,
    /// 压缩时保留最近多少条消息
    pub keep_recent_messages: usize,
    /// 压缩策略："drop" 或 "summarize"
    pub strategy: String,
    /// 摘要模型（None = 跟随原请求模型）
    pub summary_model: Option<String>,
}

/// 设置上下文压缩配置请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCompactionRequest {
    pub enabled: bool,
    #[serde(default = "default_trigger_ratio")]
    pub trigger_ratio: f64,
    #[serde(default = "default_target_ratio")]
    pub target_ratio: f64,
    #[serde(default = "default_keep_recent")]
    pub keep_recent_messages: usize,
    #[serde(default = "default_compaction_strategy")]
    pub strategy: String,
    #[serde(default)]
    pub summary_model: Option<String>,
}

fn default_trigger_ratio() -> f64 {
    0.75
}

fn default_target_ratio() -> f64 {
    0.5
}

fn default_keep_recent() -> usize {
    10
}

fn default_compaction_strategy() -> String {
    "drop".to_string()
}

// ============ 缓存模拟配置 ============

/// 缓存模拟配置响应
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheSimulationResponse {
    /// 是否启用
    pub enabled: bool,
    /// 缓存命中比例（0.0-1.0）
    pub cache_hit_ratio: f64,
    /// 缓存写入比例（0.0-1.0）
    pub cache_creation_ratio: f64,
    /// 最小触发阈值
    pub min_tokens_to_trigger: i32,
    /// 缓存模拟触发概率（0.0-1.0）
    pub cache_trigger_probability: f64,
    /// Input token 倍率（0.01-1.0）
    pub input_tokens_multiplier: f64,
    /// Output token 倍率（0.01-1.0）
    pub output_tokens_multiplier: f64,
    /// 是否启用随机倍率
    pub random_multiplier: bool,
    /// Input 随机倍率下限
    pub input_multiplier_min: f64,
    /// Input 随机倍率上限
    pub input_multiplier_max: f64,
    /// Output 随机倍率下限
    pub output_multiplier_min: f64,
    /// Output 随机倍率上限
    pub output_multiplier_max: f64,
    /// 是否启用强制覆盖模式
    pub force_override: bool,
    /// 强制覆盖：input_tokens 固定值
    pub force_input_tokens: i32,
    /// 强制覆盖：output_tokens 固定值
    pub force_output_tokens: i32,
    /// 强制覆盖：cache_read_input_tokens 固定值
    pub force_cache_read_tokens: i32,
    /// 强制覆盖：cache_creation_input_tokens 固定值
    pub force_cache_creation_tokens: i32,
}

/// 设置缓存模拟配置请求
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetCacheSimulationRequest {
    /// 是否启用
    pub enabled: bool,
    /// 缓存命中比例（0.0-1.0）
    pub cache_hit_ratio: f64,
    /// 缓存写入比例（0.0-1.0）
    pub cache_creation_ratio: f64,
    /// 最小触发阈值
    pub min_tokens_to_trigger: i32,
    /// 缓存模拟触发概率（0.0-1.0）
    #[serde(default = "default_multiplier")]
    pub cache_trigger_probability: f64,
    /// Input token 倍率（0.01-1.0）
    #[serde(default = "default_multiplier")]
    pub input_tokens_multiplier: f64,
    /// Output token 倍率（0.01-1.0）
    #[serde(default = "default_multiplier")]
    pub output_tokens_multiplier: f64,
    /// 是否启用随机倍率
    #[serde(default)]
    pub random_multiplier: bool,
    /// Input 随机倍率下限
    #[serde(default = "default_random_min")]
    pub input_multiplier_min: f64,
    /// Input 随机倍率上限
    #[serde(default = "default_multiplier")]
    pub input_multiplier_max: f64,
    /// Output 随机倍率下限
    #[serde(default = "default_random_min")]
    pub output_multiplier_min: f64,
    /// Output 随机倍率上限
    #[serde(default = "default_multiplier")]
    pub output_multiplier_max: f64,
    /// 是否启用强制覆盖模式
    #[serde(default)]
    pub force_override: bool,
    /// 强制覆盖：input_tokens 固定值
    #[serde(default)]
    pub force_input_tokens: i32,
    /// 强制覆盖：output_tokens 固定值
    #[serde(default)]
    pub force_output_tokens: i32,
    /// 强制覆盖：cache_read_input_tokens 固定值
    #[serde(default)]
    pub force_cache_read_tokens: i32,
    /// 强制覆盖：cache_creation_input_tokens 固定值
    #[serde(default)]
    pub force_cache_creation_tokens: i32,
}

fn default_multiplier() -> f64 {
    1.0
}

fn default_random_min() -> f64 {
    0.05
}

// ============ 通用响应 ============

/// 操作成功响应
#[derive(Debug, Serialize)]
pub struct SuccessResponse {
    pub success: bool,
    pub message: String,
}

impl SuccessResponse {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            success: true,
            message: message.into(),
        }
    }
}

/// 错误响应
#[derive(Debug, Serialize)]
pub struct AdminErrorResponse {
    pub error: AdminError,
}

#[derive(Debug, Serialize)]
pub struct AdminError {
    #[serde(rename = "type")]
    pub error_type: String,
    pub message: String,
}

impl AdminErrorResponse {
    pub fn new(error_type: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            error: AdminError {
                error_type: error_type.into(),
                message: message.into(),
            },
        }
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new("invalid_request", message)
    }

    pub fn authentication_error() -> Self {
        Self::new("authentication_error", "Invalid or missing admin API key")
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", message)
    }

    pub fn api_error(message: impl Into<String>) -> Self {
        Self::new("api_error", message)
    }

    pub fn internal_error(message: impl Into<String>) -> Self {
        Self::new("internal_error", message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_set_concurrency_request_deserialize() {
        let json = r#"{"ids": [1, 2, 3], "maxConcurrency": 25}"#;
        let req: SetConcurrencyRequest = serde_json::from_str(json).unwrap();
        assert_eq!(req.ids, vec![1, 2, 3]);
        assert_eq!(req.max_concurrency, 25);
    }

    #[test]
    fn test_set_concurrency_request_missing_field() {
        // 缺少 maxConcurrency 或 ids 时应反序列化失败，避免静默使用默认值
        assert!(serde_json::from_str::<SetConcurrencyRequest>(r#"{"ids": [1]}"#).is_err());
        assert!(
            serde_json::from_str::<SetConcurrencyRequest>(r#"{"maxConcurrency": 10}"#).is_err()
        );
    }

    #[test]
    fn test_update_credential_request_max_concurrency() {
        // 字段缺失 → 不修改
        let req: UpdateCredentialRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(req.max_concurrency, None);

        // 显式设置 → 修改
        let req: UpdateCredentialRequest =
            serde_json::from_str(r#"{"maxConcurrency": 32}"#).unwrap();
        assert_eq!(req.max_concurrency, Some(32));
    }

    #[test]
    fn test_set_load_balancing_mode_request_deserialize() {
        let req: SetLoadBalancingModeRequest = serde_json::from_str(r#"{"mode": "sub"}"#).unwrap();
        assert_eq!(req.mode, "sub");
    }

    #[test]
    fn test_set_compaction_request_deserialize() {
        let json = r#"{
            "enabled": true,
            "triggerRatio": 0.8,
            "targetRatio": 0.4,
            "keepRecentMessages": 20,
            "strategy": "summarize",
            "summaryModel": "claude-sonnet-5"
        }"#;
        let req: SetCompactionRequest = serde_json::from_str(json).unwrap();
        assert!(req.enabled);
        assert!((req.trigger_ratio - 0.8).abs() < 1e-9);
        assert!((req.target_ratio - 0.4).abs() < 1e-9);
        assert_eq!(req.keep_recent_messages, 20);
        assert_eq!(req.strategy, "summarize");
        assert_eq!(req.summary_model.as_deref(), Some("claude-sonnet-5"));
    }

    #[test]
    fn test_set_compaction_request_defaults() {
        let req: SetCompactionRequest = serde_json::from_str(r#"{"enabled": false}"#).unwrap();
        assert!(!req.enabled);
        assert!((req.trigger_ratio - 0.75).abs() < 1e-9);
        assert!((req.target_ratio - 0.5).abs() < 1e-9);
        assert_eq!(req.keep_recent_messages, 10);
        assert_eq!(req.strategy, "drop");
        assert!(req.summary_model.is_none());
    }
}
