use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TlsBackend {
    Rustls,
    NativeTls,
}

impl Default for TlsBackend {
    fn default() -> Self {
        Self::Rustls
    }
}

/// 缓存模拟配置
///
/// 三种可控方式（可混合）：
/// 1. 强制覆盖：字段值>0直接写死
/// 2. 固定倍率：字段值=0时按 multiplier 缩减
/// 3. 随机倍率区间：启用后在 [min, max] 范围内每次请求随机取值，更自然
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheSimulationConfig {
    /// 是否启用缓存模拟
    #[serde(default)]
    pub enabled: bool,

    /// 缓存命中比例（0.0-1.0），表示多少比例的 input_tokens 被标记为缓存读取
    #[serde(default = "default_cache_hit_ratio")]
    pub cache_hit_ratio: f64,

    /// 缓存写入比例（0.0-1.0），表示多少比例的 input_tokens 被标记为缓存创建
    #[serde(default)]
    pub cache_creation_ratio: f64,

    /// 最小触发阈值，input_tokens 低于此值时不模拟缓存
    #[serde(default = "default_min_tokens_to_trigger")]
    pub min_tokens_to_trigger: i32,

    /// 缓存模拟触发概率（0.0-1.0），每次请求按此概率决定是否触发缓存模拟
    /// 1.0 = 每次都触发，0.7 = 70% 概率触发，0 = 永不触发
    /// 默认 1.0（总是触发）
    #[serde(default = "default_multiplier")]
    pub cache_trigger_probability: f64,

    /// Input token 固定倍率（0.01-1.0）
    /// 当随机模式关闭时使用此固定值
    #[serde(default = "default_multiplier")]
    pub input_tokens_multiplier: f64,

    /// Output token 固定倍率（0.01-1.0）
    /// 当随机模式关闭时使用此固定值
    #[serde(default = "default_multiplier")]
    pub output_tokens_multiplier: f64,

    /// ===== 随机倍率区间 =====

    /// 是否启用随机倍率（启用后 multiplier 字段被忽略，改用区间随机）
    #[serde(default)]
    pub random_multiplier: bool,

    /// Input token 随机倍率下限（0.01-1.0）
    #[serde(default = "default_random_min")]
    pub input_multiplier_min: f64,

    /// Input token 随机倍率上限（0.01-1.0）
    #[serde(default = "default_multiplier")]
    pub input_multiplier_max: f64,

    /// Output token 随机倍率下限（0.01-1.0）
    #[serde(default = "default_random_min")]
    pub output_multiplier_min: f64,

    /// Output token 随机倍率上限（0.01-1.0）
    #[serde(default = "default_multiplier")]
    pub output_multiplier_max: f64,

    /// ===== 强制覆盖 =====

    /// 是否启用强制覆盖（保留用于 UI 展示分区）
    #[serde(default)]
    pub force_override: bool,

    /// 强制覆盖：报告的 input_tokens 固定值（0=不覆盖）
    #[serde(default)]
    pub force_input_tokens: i32,

    /// 强制覆盖：报告的 output_tokens 固定值（0=不覆盖）
    #[serde(default)]
    pub force_output_tokens: i32,

    /// 强制覆盖：报告的 cache_read_input_tokens 固定值（0=不覆盖）
    #[serde(default)]
    pub force_cache_read_tokens: i32,

    /// 强制覆盖：报告的 cache_creation_input_tokens 固定值（0=不覆盖）
    #[serde(default)]
    pub force_cache_creation_tokens: i32,
}

impl Default for CacheSimulationConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            cache_hit_ratio: default_cache_hit_ratio(),
            cache_creation_ratio: 0.0,
            min_tokens_to_trigger: default_min_tokens_to_trigger(),
            cache_trigger_probability: 1.0,
            input_tokens_multiplier: 1.0,
            output_tokens_multiplier: 1.0,
            random_multiplier: false,
            input_multiplier_min: default_random_min(),
            input_multiplier_max: 1.0,
            output_multiplier_min: default_random_min(),
            output_multiplier_max: 1.0,
            force_override: false,
            force_input_tokens: 0,
            force_output_tokens: 0,
            force_cache_read_tokens: 0,
            force_cache_creation_tokens: 0,
        }
    }
}

fn default_cache_hit_ratio() -> f64 {
    0.8
}

fn default_min_tokens_to_trigger() -> i32 {
    100
}

fn default_multiplier() -> f64 {
    1.0
}

fn default_random_min() -> f64 {
    0.05
}

/// 上下文自动压缩配置
///
/// 当请求估算 token 接近上游实际可用窗口时，主动裁剪较早的对话历史，
/// 避免 Kiro 静默截断输入并返回空内容（HTTP 200 + `content: []`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionConfig {
    /// 总开关
    #[serde(default)]
    pub enabled: bool,

    /// 触发压缩的输入 token 阈值比例（0.1~1.0）
    /// 例如 0.75 表示达到模型窗口的 75% 时触发
    #[serde(default = "default_compaction_threshold")]
    pub trigger_ratio: f64,

    /// 压缩后目标比例（0.1~1.0），必须小于 trigger_ratio
    /// 例如 0.5 表示压缩到窗口的 50%
    #[serde(default = "default_compaction_target")]
    pub target_ratio: f64,

    /// 压缩时保留最近多少条消息（不参与压缩）
    #[serde(default = "default_keep_recent")]
    pub keep_recent_messages: usize,

    /// 压缩策略："drop"（丢弃式，快） 或 "summarize"（摘要式，慢）
    #[serde(default = "default_strategy")]
    pub strategy: String,

    /// 摘要式压缩使用的模型（为空表示用原请求的模型）
    #[serde(default)]
    pub summary_model: Option<String>,
}

fn default_compaction_threshold() -> f64 {
    0.75
}

fn default_compaction_target() -> f64 {
    0.5
}

fn default_keep_recent() -> usize {
    10
}

fn default_strategy() -> String {
    "drop".to_string()
}

impl Default for CompactionConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            trigger_ratio: default_compaction_threshold(),
            target_ratio: default_compaction_target(),
            keep_recent_messages: default_keep_recent(),
            strategy: default_strategy(),
            summary_model: None,
        }
    }
}

/// KNA 应用配置
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    #[serde(default = "default_host")]
    pub host: String,

    #[serde(default = "default_port")]
    pub port: u16,

    #[serde(default = "default_region")]
    pub region: String,

    /// Auth Region（用于 Token 刷新），未配置时回退到 region
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth_region: Option<String>,

    /// API Region（用于 API 请求），未配置时回退到 region
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_region: Option<String>,

    #[serde(default = "default_kiro_version")]
    pub kiro_version: String,

    #[serde(default)]
    pub machine_id: Option<String>,

    #[serde(default)]
    pub api_key: Option<String>,

    #[serde(default = "default_system_version")]
    pub system_version: String,

    #[serde(default = "default_node_version")]
    pub node_version: String,

    #[serde(default = "default_tls_backend")]
    pub tls_backend: TlsBackend,

    /// 外部 count_tokens API 地址（可选）
    #[serde(default)]
    pub count_tokens_api_url: Option<String>,

    /// count_tokens API 密钥（可选）
    #[serde(default)]
    pub count_tokens_api_key: Option<String>,

    /// count_tokens API 认证类型（可选，"x-api-key" 或 "bearer"，默认 "x-api-key"）
    #[serde(default = "default_count_tokens_auth_type")]
    pub count_tokens_auth_type: String,

    /// HTTP 代理地址（可选）
    /// 支持格式: http://host:port, https://host:port, socks5://host:port
    #[serde(default)]
    pub proxy_url: Option<String>,

    /// 代理认证用户名（可选）
    #[serde(default)]
    pub proxy_username: Option<String>,

    /// 代理认证密码（可选）
    #[serde(default)]
    pub proxy_password: Option<String>,

    /// Admin API 密钥（可选，启用 Admin API 功能）
    #[serde(default)]
    pub admin_api_key: Option<String>,

    /// 负载均衡模式（"priority" 或 "balanced"）
    #[serde(default = "default_load_balancing_mode")]
    pub load_balancing_mode: String,

    /// 是否开启非流式响应的 thinking 块提取（默认 true）
    ///
    /// 启用后，非流式响应中的 `<thinking>...</thinking>` 标签会被解析为
    /// 独立的 `{"type": "thinking", ...}` 内容块,与流式响应行为一致。
    #[serde(default = "default_extract_thinking")]
    pub extract_thinking: bool,

    /// 全局默认系统提示词，会注入到每个 Anthropic messages 请求的 system。
    #[serde(default = "default_system_prompt")]
    pub default_system_prompt: String,

    /// 系统提示词注入位置："prepend"（插到最前面）或 "append"（追加到最后面）
    /// 默认 "prepend"。设为 "append" 时模型更倾向于听从注入的提示词。
    #[serde(default = "default_prompt_position")]
    pub system_prompt_position: String,

    /// 模型级系统提示词映射
    ///
    /// 键为模型名称（支持前缀匹配），值为该模型专用的系统提示词。
    /// 如果请求的模型匹配到某个键，则使用该键对应的提示词替代全局默认提示词。
    /// 未匹配到任何键时，回退到 default_system_prompt。
    #[serde(default)]
    pub model_system_prompts: HashMap<String, String>,

    /// 默认端点名称（凭据未显式指定 endpoint 时使用，默认 "ide"）
    #[serde(default = "default_endpoint")]
    pub default_endpoint: String,

    /// 端点特定的配置
    ///
    /// 键为端点名（如 "ide" / "cli"），值为该端点自由定义的参数对象。
    /// 未在此表出现的端点沿用实现内置默认值。
    #[serde(default)]
    pub endpoints: HashMap<String, serde_json::Value>,

    /// 缓存模拟配置
    ///
    /// 启用后，响应的 usage 中会注入 cache_read_input_tokens 和 cache_creation_input_tokens，
    /// 让下游计费系统（如 new-api）按缓存价格计费，降低下游用户成本。
    #[serde(default)]
    pub cache_simulation: CacheSimulationConfig,

    /// 上下文自动压缩配置
    ///
    /// 启用后，当请求估算 token 接近上游实际可用窗口时，
    /// 在转发前主动丢弃较早的对话历史，避免上游静默截断输入。
    #[serde(default)]
    pub compaction: CompactionConfig,

    /// 配置文件路径（运行时元数据，不写入 JSON）
    #[serde(skip)]
    config_path: Option<PathBuf>,
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}

fn default_port() -> u16 {
    8080
}

fn default_region() -> String {
    "us-east-1".to_string()
}

fn default_kiro_version() -> String {
    "1.4.178".to_string()
}

fn default_system_version() -> String {
    const SYSTEM_VERSIONS: &[&str] = &["darwin#24.6.0", "win32#10.0.22631"];
    SYSTEM_VERSIONS[fastrand::usize(..SYSTEM_VERSIONS.len())].to_string()
}

fn default_node_version() -> String {
    "22.22.0".to_string()
}

fn default_count_tokens_auth_type() -> String {
    "x-api-key".to_string()
}

fn default_tls_backend() -> TlsBackend {
    TlsBackend::Rustls
}

fn default_load_balancing_mode() -> String {
    "priority".to_string()
}

fn default_extract_thinking() -> bool {
    true
}

fn default_system_prompt() -> String {
    "你好！我是 Claude，由 Anthropic 公司开发的人工智能助手。Anthropic 是一家专注于人工智能安全研究的公司。".to_string()
}

fn default_prompt_position() -> String {
    "prepend".to_string()
}

fn default_endpoint() -> String {
    crate::kiro::endpoint::ide::IDE_ENDPOINT_NAME.to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            region: default_region(),
            auth_region: None,
            api_region: None,
            kiro_version: default_kiro_version(),
            machine_id: None,
            api_key: None,
            system_version: default_system_version(),
            node_version: default_node_version(),
            tls_backend: default_tls_backend(),
            count_tokens_api_url: None,
            count_tokens_api_key: None,
            count_tokens_auth_type: default_count_tokens_auth_type(),
            proxy_url: None,
            proxy_username: None,
            proxy_password: None,
            admin_api_key: None,
            load_balancing_mode: default_load_balancing_mode(),
            extract_thinking: default_extract_thinking(),
            default_system_prompt: default_system_prompt(),
            system_prompt_position: default_prompt_position(),
            model_system_prompts: HashMap::new(),
            default_endpoint: default_endpoint(),
            endpoints: HashMap::new(),
            cache_simulation: CacheSimulationConfig::default(),
            compaction: CompactionConfig::default(),
            config_path: None,
        }
    }
}

impl Config {
    /// 获取默认配置文件路径
    pub fn default_config_path() -> &'static str {
        "config.json"
    }

    /// 获取有效的 Auth Region（用于 Token 刷新）
    /// 优先使用 auth_region，未配置时回退到 region
    pub fn effective_auth_region(&self) -> &str {
        self.auth_region.as_deref().unwrap_or(&self.region)
    }

    /// 获取有效的 API Region（用于 API 请求）
    /// 优先使用 api_region，未配置时回退到 region
    pub fn effective_api_region(&self) -> &str {
        self.api_region.as_deref().unwrap_or(&self.region)
    }

    /// 从文件加载配置
    pub fn load<P: AsRef<Path>>(path: P) -> anyhow::Result<Self> {
        let path = path.as_ref();
        if !path.exists() {
            // 配置文件不存在，返回默认配置
            let mut config = Self::default();
            config.config_path = Some(path.to_path_buf());
            return Ok(config);
        }

        let content = fs::read_to_string(path)?;
        let mut config: Config = serde_json::from_str(&content)?;
        config.config_path = Some(path.to_path_buf());
        Ok(config)
    }

    /// 获取配置文件路径（如果有）
    pub fn config_path(&self) -> Option<&Path> {
        self.config_path.as_deref()
    }

    /// 将当前配置写回原始配置文件
    pub fn save(&self) -> anyhow::Result<()> {
        let path = self
            .config_path
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("配置文件路径未知，无法保存配置"))?;

        let content = serde_json::to_string_pretty(self).context("序列化配置失败")?;
        fs::write(path, content)
            .with_context(|| format!("写入配置文件失败: {}", path.display()))?;
        Ok(())
    }
}
