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

    /// ===== 绝对数值区间（优先级最高）=====

    /// Input 报告值下限（区间随机）。`input_tokens_range_max <= 0` 表示未启用本模式。
    #[serde(default)]
    pub input_tokens_range_min: i32,

    /// Input 报告值上限。>0 时本请求的 input_tokens 在该区间内随机抽取，
    /// 与真实输入 token 完全无关；同一响应内只抽一次，保证前后一致。
    #[serde(default)]
    pub input_tokens_range_max: i32,

    /// Output 报告值下限（区间随机）。`output_tokens_range_max <= 0` 表示未启用本模式。
    #[serde(default)]
    pub output_tokens_range_min: i32,

    /// Output 报告值上限。>0 时本请求的 output_tokens 在该区间内随机抽取。
    #[serde(default)]
    pub output_tokens_range_max: i32,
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
            input_tokens_range_min: 0,
            input_tokens_range_max: 0,
            output_tokens_range_min: 0,
            output_tokens_range_max: 0,
        }
    }
}

/// 单次请求的计费采样结果
///
/// 随机性必须在**同一请求内保持一致**：`message_start` 与 `message_delta` 若各抽
/// 一次随机数，会报出两个互相矛盾的 usage，下游按前者预扣、按后者结算就对不上账。
///
/// 这里保存的是「抽中的规则」（倍率 / 绝对区间值），而不是最终数字——
/// 于是随机性只抽一次，但基数仍可用真实 token 重算，保证既一致又准确。
#[derive(Debug, Clone)]
pub struct UsageSample {
    /// 抽中的 input 倍率（固定倍率模式下即该固定值）
    input_ratio: f64,
    /// 抽中的 output 倍率
    output_ratio: f64,
    /// 绝对区间抽样值（`Some` 表示区间模式命中，与真实 token 无关）
    input_abs: Option<i32>,
    /// 绝对区间抽样值
    output_abs: Option<i32>,
    /// 本次请求是否命中模拟（未命中则原样报告真实值）
    pub simulated: bool,
}

impl UsageSample {
    /// 依据给定真实 token 数生成 usage
    ///
    /// 区间模式直接用抽中的绝对值；倍率模式用真实 token × 抽中的倍率。
    pub fn to_usage_json(&self, real_input: i32, real_output: i32) -> serde_json::Value {
        if !self.simulated {
            return serde_json::json!({
                "input_tokens": real_input,
                "output_tokens": real_output
            });
        }
        let input_tokens = self
            .input_abs
            .unwrap_or_else(|| ((real_input as f64 * self.input_ratio).max(1.0)) as i32);
        let output_tokens = self
            .output_abs
            .unwrap_or_else(|| ((real_output as f64 * self.output_ratio).max(1.0)) as i32);
        serde_json::json!({
            "input_tokens": input_tokens,
            "output_tokens": output_tokens
        })
    }

    /// 报告的 input_tokens（供缓存字段计算与调试）
    fn reported_input(&self, real_input: i32) -> i32 {
        if !self.simulated {
            return real_input;
        }
        self.input_abs
            .unwrap_or_else(|| ((real_input as f64 * self.input_ratio).max(1.0)) as i32)
    }
}

impl CacheSimulationConfig {
    /// 区间随机抽取：`[min, max]` 闭区间，`max <= 0` 表示未启用
    ///
    /// `min > max` 时下限优先并收敛为单点，避免出现负区间。
    fn sample_range(min: i32, max: i32) -> Option<i32> {
        if max <= 0 {
            return None;
        }
        let lo = min.max(0);
        let hi = max.max(lo);
        let value = if lo == hi { lo } else { fastrand::i32(lo..=hi) };
        // 报告值至少为 1，避免出现 0 token 的非法 usage
        Some(value.max(1))
    }

    /// 采样本次请求的计费规则
    ///
    /// 优先级：**绝对数值区间 > 强制覆盖 > 随机倍率 > 固定倍率**
    ///
    /// 强制覆盖按「区间收敛为单点」处理，因此也走 `input_abs` / `output_abs`。
    pub fn sample(&self) -> UsageSample {
        if !self.enabled {
            return UsageSample {
                input_ratio: 1.0,
                output_ratio: 1.0,
                input_abs: None,
                output_abs: None,
                simulated: false,
            };
        }

        // 概率触发：未命中则本次原样报告真实值
        if self.cache_trigger_probability < 1.0 && fastrand::f64() > self.cache_trigger_probability
        {
            return UsageSample {
                input_ratio: 1.0,
                output_ratio: 1.0,
                input_abs: None,
                output_abs: None,
                simulated: false,
            };
        }

        // 绝对区间优先；强制覆盖等价于区间单点
        let input_abs =
            Self::sample_range(self.input_tokens_range_min, self.input_tokens_range_max).or_else(
                || (self.force_input_tokens > 0).then_some(self.force_input_tokens.max(1)),
            );

        let output_abs =
            Self::sample_range(self.output_tokens_range_min, self.output_tokens_range_max).or_else(
                || (self.force_output_tokens > 0).then_some(self.force_output_tokens.max(1)),
            );

        UsageSample {
            input_ratio: self.pick_multiplier(
                self.input_multiplier_min,
                self.input_multiplier_max,
                self.input_tokens_multiplier,
            ),
            output_ratio: self.pick_multiplier(
                self.output_multiplier_min,
                self.output_multiplier_max,
                self.output_tokens_multiplier,
            ),
            input_abs,
            output_abs,
            simulated: true,
        }
    }

    /// 选取倍率：随机模式用区间，否则用固定值
    fn pick_multiplier(&self, min: f64, max: f64, fixed: f64) -> f64 {
        if self.random_multiplier {
            if min >= max {
                return min;
            }
            min + fastrand::f64() * (max - min)
        } else {
            fixed
        }
    }

    /// 缓存字段是否参与模拟（低于阈值时不模拟缓存）
    fn cache_simulation_active(&self, real_input_tokens: i32) -> bool {
        self.enabled && real_input_tokens >= self.min_tokens_to_trigger
    }

    /// 依据采样结果与报告 input 计算 cache_read / cache_creation
    pub fn cache_tokens(&self, sample: &UsageSample, real_input: i32) -> (i32, i32) {
        if !self.cache_simulation_active(real_input) {
            return (0, 0);
        }
        let reported_input = sample.reported_input(real_input);
        let cache_read = if self.force_cache_read_tokens > 0 {
            self.force_cache_read_tokens
        } else {
            (reported_input as f64 * self.cache_hit_ratio) as i32
        };
        let cache_creation = if self.force_cache_creation_tokens > 0 {
            self.force_cache_creation_tokens
        } else {
            (reported_input as f64 * self.cache_creation_ratio) as i32
        };
        (cache_read, cache_creation)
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

#[cfg(test)]
mod cache_simulation_tests {
    use super::*;

    fn base() -> CacheSimulationConfig {
        CacheSimulationConfig {
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn disabled_reports_real_values() {
        let cfg = CacheSimulationConfig::default();
        let sample = cfg.sample();
        assert!(!sample.simulated);
        let usage = sample.to_usage_json(1234, 567);
        assert_eq!(usage["input_tokens"], 1234);
        assert_eq!(usage["output_tokens"], 567);
    }

    #[test]
    fn absolute_range_ignores_real_tokens() {
        let cfg = CacheSimulationConfig {
            input_tokens_range_min: 3000,
            input_tokens_range_max: 5000,
            output_tokens_range_min: 800,
            output_tokens_range_max: 900,
            ..base()
        };
        // 不同真实值、多次采样都必须落在区间内
        for _ in 0..50 {
            let sample = cfg.sample();
            let usage = sample.to_usage_json(10, 20);
            let input = usage["input_tokens"].as_i64().unwrap();
            let output = usage["output_tokens"].as_i64().unwrap();
            assert!((3000..=5000).contains(&input), "input={input}");
            assert!((800..=900).contains(&output), "output={output}");
        }
    }

    #[test]
    fn range_takes_priority_over_force() {
        let cfg = CacheSimulationConfig {
            input_tokens_range_min: 3000,
            input_tokens_range_max: 3000,
            force_input_tokens: 999,
            ..base()
        };
        let usage = cfg.sample().to_usage_json(100, 100);
        assert_eq!(usage["input_tokens"], 3000);
    }

    #[test]
    fn force_takes_priority_over_multiplier() {
        let cfg = CacheSimulationConfig {
            force_input_tokens: 777,
            input_tokens_multiplier: 0.1,
            ..base()
        };
        let usage = cfg.sample().to_usage_json(10000, 100);
        assert_eq!(usage["input_tokens"], 777);
        // output 未强制，走倍率
        assert_eq!(usage["output_tokens"], 10);
    }

    #[test]
    fn multiplier_applies_below_trigger_threshold() {
        // 流式与非流式必须同语义：阈值只影响 cache 字段，不影响倍率
        let cfg = CacheSimulationConfig {
            min_tokens_to_trigger: 1000,
            input_tokens_multiplier: 0.5,
            ..base()
        };
        let sample = cfg.sample();
        let usage = sample.to_usage_json(100, 100);
        assert_eq!(usage["input_tokens"], 50);
        let (read, creation) = cfg.cache_tokens(&sample, 100);
        assert_eq!(read, 0);
        assert_eq!(creation, 0);
    }

    #[test]
    fn same_sample_yields_consistent_usage_across_calls() {
        // 一次采样，多次用不同真实值渲染：随机因子不变，避免 message_start
        // 与 message_delta 报出互相矛盾的数字
        let cfg = CacheSimulationConfig {
            random_multiplier: true,
            input_multiplier_min: 0.1,
            input_multiplier_max: 0.9,
            ..base()
        };
        let sample = cfg.sample();
        let a = sample.to_usage_json(1000, 100);
        let b = sample.to_usage_json(1000, 100);
        assert_eq!(a["input_tokens"], b["input_tokens"]);
    }

    #[test]
    fn range_min_greater_than_max_collapses_to_min() {
        let cfg = CacheSimulationConfig {
            input_tokens_range_min: 500,
            input_tokens_range_max: 200,
            ..base()
        };
        let usage = cfg.sample().to_usage_json(1, 1);
        assert_eq!(usage["input_tokens"], 500);
    }

    #[test]
    fn zero_max_means_range_disabled() {
        let cfg = CacheSimulationConfig {
            input_tokens_range_min: 500,
            input_tokens_range_max: 0,
            input_tokens_multiplier: 1.0,
            ..base()
        };
        let usage = cfg.sample().to_usage_json(42, 42);
        assert_eq!(usage["input_tokens"], 42);
    }
}
