//! Admin API 业务逻辑服务

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use chrono::Utc;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

use crate::kiro::model::credentials::KiroCredentials;
use crate::kiro::token_manager::MultiTokenManager;
use crate::model::config::{CacheSimulationConfig, Config};

use super::error::AdminServiceError;
use super::types::{
    AddCredentialRequest, AddCredentialResponse, BalanceResponse, CacheSimulationResponse,
    CompactionResponse, CredentialStatusItem, CredentialsStatusResponse, LoadBalancingModeResponse,
    ModelSystemPromptsResponse, SetCacheSimulationRequest, SetCompactionRequest,
    SetConcurrencyRequest, SetLoadBalancingModeRequest, SetModelSystemPromptsRequest,
    SetSystemPromptRequest, SystemPromptResponse,
};

/// 余额缓存过期时间（秒），5 分钟
const BALANCE_CACHE_TTL_SECS: i64 = 300;

/// 凭据并发上限的合法范围
const MIN_MAX_CONCURRENCY: u32 = 1;
const MAX_MAX_CONCURRENCY: u32 = 1000;

/// 校验凭据并发上限是否在合法范围内
/// 压缩配置的默认 JSON（配置文件缺失或序列化失败时使用）
fn default_compaction_json() -> serde_json::Value {
    serde_json::json!({
        "enabled": false,
        "triggerRatio": 0.75,
        "targetRatio": 0.5,
        "keepRecentMessages": 10,
        "strategy": "drop",
        "summaryModel": null
    })
}

/// 校验上下文压缩配置
fn validate_compaction(req: &SetCompactionRequest) -> Result<(), AdminServiceError> {
    if !(0.1..=1.0).contains(&req.trigger_ratio) {
        return Err(AdminServiceError::InvalidCredential(
            "triggerRatio 必须在 0.1 到 1.0 之间".to_string(),
        ));
    }
    if !(0.1..=1.0).contains(&req.target_ratio) {
        return Err(AdminServiceError::InvalidCredential(
            "targetRatio 必须在 0.1 到 1.0 之间".to_string(),
        ));
    }
    if req.target_ratio >= req.trigger_ratio {
        return Err(AdminServiceError::InvalidCredential(
            "targetRatio 必须小于 triggerRatio，否则压缩后会立刻再次触发".to_string(),
        ));
    }
    if req.strategy != "drop" && req.strategy != "summarize" {
        return Err(AdminServiceError::InvalidCredential(
            "strategy 只能是 drop 或 summarize".to_string(),
        ));
    }
    if let Some(ref m) = req.summary_model {
        if m.to_lowercase().contains("haiku") {
            return Err(AdminServiceError::InvalidCredential(
                "haiku 窗口仅 200K，无法压缩长对话，请选 sonnet 或 opus".to_string(),
            ));
        }
    }
    if req.keep_recent_messages > 200 {
        return Err(AdminServiceError::InvalidCredential(
            "keepRecentMessages 不能超过 200".to_string(),
        ));
    }
    Ok(())
}

fn validate_max_concurrency(max_concurrency: u32) -> Result<(), AdminServiceError> {
    if !(MIN_MAX_CONCURRENCY..=MAX_MAX_CONCURRENCY).contains(&max_concurrency) {
        return Err(AdminServiceError::InvalidCredential(format!(
            "max_concurrency 必须在 {} 到 {} 之间",
            MIN_MAX_CONCURRENCY, MAX_MAX_CONCURRENCY
        )));
    }
    Ok(())
}

/// 缓存的余额条目（含时间戳）
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedBalance {
    /// 缓存时间（Unix 秒）
    cached_at: f64,
    /// 缓存的余额数据
    data: BalanceResponse,
}

/// Admin 服务
///
/// 封装所有 Admin API 的业务逻辑
pub struct AdminService {
    token_manager: Arc<MultiTokenManager>,
    balance_cache: Mutex<HashMap<u64, CachedBalance>>,
    cache_path: Option<PathBuf>,
    /// 已注册的端点名称集合（用于 add_credential 校验）
    known_endpoints: HashSet<String>,
    default_system_prompt: Arc<RwLock<String>>,
    /// 系统提示词注入位置
    system_prompt_position: Arc<RwLock<String>>,
    /// 模型级系统提示词映射
    model_system_prompts: Arc<RwLock<HashMap<String, String>>>,
    /// 缓存模拟配置（可动态修改）
    cache_simulation: Arc<RwLock<CacheSimulationConfig>>,
    /// 上下文压缩配置（可动态修改，JSON 形式与配置文件一致）
    compaction: Arc<RwLock<serde_json::Value>>,
}

impl AdminService {
    pub fn new(
        token_manager: Arc<MultiTokenManager>,
        known_endpoints: impl IntoIterator<Item = String>,
        default_system_prompt: Arc<RwLock<String>>,
        system_prompt_position: Arc<RwLock<String>>,
        model_system_prompts: Arc<RwLock<HashMap<String, String>>>,
        cache_simulation: Arc<RwLock<CacheSimulationConfig>>,
    ) -> Self {
        let cache_path = token_manager
            .cache_dir()
            .map(|d| d.join("kiro_balance_cache.json"));

        let balance_cache = Self::load_balance_cache_from(&cache_path);

        Self {
            token_manager,
            balance_cache: Mutex::new(balance_cache),
            cache_path,
            known_endpoints: known_endpoints.into_iter().collect(),
            default_system_prompt,
            system_prompt_position,
            model_system_prompts,
            cache_simulation,
            // 从当前配置读取压缩配置；缺失时用默认值
            compaction: {
                let initial = serde_json::to_value(&token_manager.config().compaction)
                    .unwrap_or_else(|_| default_compaction_json());
                Arc::new(RwLock::new(initial))
            },
        }
    }

    /// 获取所有凭据状态
    pub fn get_all_credentials(&self) -> CredentialsStatusResponse {
        let snapshot = self.token_manager.snapshot();
        let default_endpoint = self.token_manager.config().default_endpoint.clone();

        let mut credentials: Vec<CredentialStatusItem> = snapshot
            .entries
            .into_iter()
            .map(|entry| CredentialStatusItem {
                id: entry.id,
                priority: entry.priority,
                disabled: entry.disabled,
                failure_count: entry.failure_count,
                is_current: entry.id == snapshot.current_id,
                expires_at: entry.expires_at,
                auth_method: entry.auth_method,
                has_profile_arn: entry.has_profile_arn,
                refresh_token_hash: entry.refresh_token_hash,
                api_key_hash: entry.api_key_hash,
                masked_api_key: entry.masked_api_key,
                email: entry.email,
                success_count: entry.success_count,
                last_used_at: entry.last_used_at.clone(),
                has_proxy: entry.has_proxy,
                proxy_url: entry.proxy_url,
                refresh_failure_count: entry.refresh_failure_count,
                disabled_reason: entry.disabled_reason,
                endpoint: entry.endpoint.unwrap_or_else(|| default_endpoint.clone()),
                freeze_remaining_secs: entry.freeze_remaining_secs,
                freeze_count: entry.freeze_count,
                max_concurrency: entry.max_concurrency,
                in_flight: entry.in_flight,
                cooldown_remaining_secs: entry.cooldown_remaining_secs,
            })
            .collect();

        // 按优先级排序（数字越小优先级越高）
        credentials.sort_by_key(|c| c.priority);

        CredentialsStatusResponse {
            total: snapshot.total,
            available: snapshot.available,
            current_id: snapshot.current_id,
            credentials,
        }
    }

    /// 设置凭据禁用状态
    pub fn set_disabled(&self, id: u64, disabled: bool) -> Result<(), AdminServiceError> {
        // 先获取当前凭据 ID，用于判断是否需要切换
        let snapshot = self.token_manager.snapshot();
        let current_id = snapshot.current_id;

        self.token_manager
            .set_disabled(id, disabled)
            .map_err(|e| self.classify_error(e, id))?;

        // 只有禁用的是当前凭据时才尝试切换到下一个
        if disabled && id == current_id {
            let _ = self.token_manager.switch_to_next();
        }
        Ok(())
    }

    /// 设置凭据优先级
    pub fn set_priority(&self, id: u64, priority: u32) -> Result<(), AdminServiceError> {
        self.token_manager
            .set_priority(id, priority)
            .map_err(|e| self.classify_error(e, id))
    }

    /// 批量设置凭据并发上限
    ///
    /// 返回实际更新的凭据数量；并发上限必须在 1..=1000 之间。
    pub fn set_max_concurrency_for(
        &self,
        req: SetConcurrencyRequest,
    ) -> Result<usize, AdminServiceError> {
        validate_max_concurrency(req.max_concurrency)?;

        // 先校验再写入，避免部分凭据被更新后才发现参数非法
        let updated = self
            .token_manager
            .set_max_concurrency_for(&req.ids, req.max_concurrency);
        Ok(updated)
    }

    /// 设置单个凭据并发上限
    pub fn set_credential_max_concurrency(
        &self,
        id: u64,
        max_concurrency: u32,
    ) -> Result<(), AdminServiceError> {
        validate_max_concurrency(max_concurrency)?;

        if self
            .token_manager
            .set_credential_max_concurrency(id, max_concurrency)
        {
            Ok(())
        } else {
            Err(AdminServiceError::NotFound { id })
        }
    }

    /// 重置失败计数并重新启用
    pub fn reset_and_enable(&self, id: u64) -> Result<(), AdminServiceError> {
        self.token_manager
            .reset_and_enable(id)
            .map_err(|e| self.classify_error(e, id))
    }

    /// 获取凭据余额（带缓存）
    pub async fn get_balance(&self, id: u64) -> Result<BalanceResponse, AdminServiceError> {
        // 先查缓存
        {
            let cache = self.balance_cache.lock();
            if let Some(cached) = cache.get(&id) {
                let now = Utc::now().timestamp() as f64;
                if (now - cached.cached_at) < BALANCE_CACHE_TTL_SECS as f64 {
                    tracing::debug!("凭据 #{} 余额命中缓存", id);
                    return Ok(cached.data.clone());
                }
            }
        }

        // 缓存未命中或已过期，从上游获取
        let balance = self.fetch_balance(id).await?;

        // 更新缓存
        {
            let mut cache = self.balance_cache.lock();
            cache.insert(
                id,
                CachedBalance {
                    cached_at: Utc::now().timestamp() as f64,
                    data: balance.clone(),
                },
            );
        }
        self.save_balance_cache();

        Ok(balance)
    }

    /// 从上游获取余额（无缓存）
    async fn fetch_balance(&self, id: u64) -> Result<BalanceResponse, AdminServiceError> {
        let usage = self
            .token_manager
            .get_usage_limits_for(id)
            .await
            .map_err(|e| self.classify_balance_error(e, id))?;

        let current_usage = usage.current_usage();
        let usage_limit = usage.usage_limit();
        let remaining = (usage_limit - current_usage).max(0.0);
        let usage_percentage = if usage_limit > 0.0 {
            (current_usage / usage_limit * 100.0).min(100.0)
        } else {
            0.0
        };

        Ok(BalanceResponse {
            id,
            subscription_title: usage.subscription_title().map(|s| s.to_string()),
            current_usage,
            usage_limit,
            remaining,
            usage_percentage,
            next_reset_at: usage.next_date_reset,
        })
    }

    /// 添加新凭据
    pub async fn add_credential(
        &self,
        req: AddCredentialRequest,
    ) -> Result<AddCredentialResponse, AdminServiceError> {
        // 校验端点名：未指定则默认合法，指定则必须已注册
        if let Some(ref name) = req.endpoint {
            if !self.known_endpoints.contains(name) {
                let mut known: Vec<&str> =
                    self.known_endpoints.iter().map(|s| s.as_str()).collect();
                known.sort();
                return Err(AdminServiceError::InvalidCredential(format!(
                    "未知端点 \"{}\"，已注册端点: {:?}",
                    name, known
                )));
            }
        }

        // 构建凭据对象
        let email = req.email.clone();
        let new_cred = KiroCredentials {
            id: None,
            access_token: None,
            refresh_token: req.refresh_token,
            profile_arn: None,
            expires_at: None,
            auth_method: Some(req.auth_method),
            client_id: req.client_id,
            client_secret: req.client_secret,
            priority: req.priority,
            region: req.region,
            auth_region: req.auth_region,
            api_region: req.api_region,
            machine_id: req.machine_id,
            email: req.email,
            subscription_title: None, // 将在首次获取使用额度时自动更新
            proxy_url: req.proxy_url,
            proxy_username: req.proxy_username,
            proxy_password: req.proxy_password,
            disabled: false, // 新添加的凭据默认启用
            kiro_api_key: req.kiro_api_key,
            endpoint: req.endpoint,
        };

        // 调用 token_manager 添加凭据
        let credential_id = self
            .token_manager
            .add_credential(new_cred)
            .await
            .map_err(|e| self.classify_add_error(e))?;

        // 主动获取订阅等级，避免首次请求时 Free 账号绕过 Opus 模型过滤
        if let Err(e) = self.token_manager.get_usage_limits_for(credential_id).await {
            tracing::warn!("添加凭据后获取订阅等级失败（不影响凭据添加）: {}", e);
        }

        Ok(AddCredentialResponse {
            success: true,
            message: format!("凭据添加成功，ID: {}", credential_id),
            credential_id,
            email,
        })
    }

    /// 删除凭据
    pub fn delete_credential(&self, id: u64) -> Result<(), AdminServiceError> {
        self.token_manager
            .delete_credential(id)
            .map_err(|e| self.classify_delete_error(e, id))?;

        // 清理已删除凭据的余额缓存
        {
            let mut cache = self.balance_cache.lock();
            cache.remove(&id);
        }
        self.save_balance_cache();

        Ok(())
    }

    /// 更新凭据配置
    pub fn update_credential(
        &self,
        id: u64,
        req: super::types::UpdateCredentialRequest,
    ) -> Result<(), AdminServiceError> {
        // 并发上限单独处理：先取出并校验，避免其他字段已写入后才发现参数非法
        let max_concurrency = req.max_concurrency;
        if let Some(limit) = max_concurrency {
            validate_max_concurrency(limit)?;
        }

        self.token_manager
            .update_credential(
                id,
                req.proxy_url,
                req.proxy_username,
                req.proxy_password,
                req.endpoint,
                req.auth_region,
                req.api_region,
                req.machine_id,
            )
            .map_err(|e| self.classify_error(e, id))?;

        // 并发上限由 token_manager 的专用方法写入
        if let Some(max_concurrency) = max_concurrency {
            self.set_credential_max_concurrency(id, max_concurrency)?;
        }

        Ok(())
    }

    /// 批量导出凭据原始信息
    pub fn export_credentials(&self, ids: &[u64]) -> Vec<KiroCredentials> {
        self.token_manager.export_credentials(ids)
    }

    /// 获取负载均衡模式
    pub fn get_load_balancing_mode(&self) -> LoadBalancingModeResponse {
        LoadBalancingModeResponse {
            mode: self.token_manager.get_load_balancing_mode(),
        }
    }

    /// 设置负载均衡模式
    pub fn set_load_balancing_mode(
        &self,
        req: SetLoadBalancingModeRequest,
    ) -> Result<LoadBalancingModeResponse, AdminServiceError> {
        // 验证模式值（实际调度逻辑与最终校验由 token_manager 负责）
        if req.mode != "priority" && req.mode != "balanced" && req.mode != "sub" {
            return Err(AdminServiceError::InvalidCredential(
                "mode 必须是 'priority'、'balanced' 或 'sub'".to_string(),
            ));
        }

        self.token_manager
            .set_load_balancing_mode(req.mode.clone())
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;

        Ok(LoadBalancingModeResponse { mode: req.mode })
    }

    /// 获取全局默认系统提示词
    pub fn get_system_prompt(&self) -> SystemPromptResponse {
        SystemPromptResponse {
            default_system_prompt: self.default_system_prompt.read().clone(),
        }
    }

    pub fn set_system_prompt(
        &self,
        req: SetSystemPromptRequest,
    ) -> Result<SystemPromptResponse, AdminServiceError> {
        let prompt = req.default_system_prompt;

        let config_path = self
            .token_manager
            .config()
            .config_path()
            .map(|path| path.to_path_buf())
            .ok_or_else(|| {
                AdminServiceError::InternalError("config path is unknown".to_string())
            })?;

        let mut config = Config::load(&config_path)
            .with_context(|| format!("failed to reload config: {}", config_path.display()))
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;
        config.default_system_prompt = prompt.clone();
        config
            .save()
            .with_context(|| {
                format!(
                    "failed to persist default system prompt: {}",
                    config_path.display()
                )
            })
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;

        *self.default_system_prompt.write() = prompt.clone();

        Ok(SystemPromptResponse {
            default_system_prompt: prompt,
        })
    }

    /// 获取模型级系统提示词映射
    pub fn get_model_system_prompts(&self) -> ModelSystemPromptsResponse {
        ModelSystemPromptsResponse {
            model_system_prompts: self.model_system_prompts.read().clone(),
            system_prompt_position: self.system_prompt_position.read().clone(),
        }
    }

    /// 设置模型级系统提示词映射
    pub fn set_model_system_prompts(
        &self,
        req: SetModelSystemPromptsRequest,
    ) -> Result<ModelSystemPromptsResponse, AdminServiceError> {
        let prompts = req.model_system_prompts;
        let position = if req.system_prompt_position == "append" {
            "append".to_string()
        } else {
            "prepend".to_string()
        };

        // 持久化到配置文件
        let config_path = self
            .token_manager
            .config()
            .config_path()
            .map(|path| path.to_path_buf())
            .ok_or_else(|| {
                AdminServiceError::InternalError("config path is unknown".to_string())
            })?;

        let mut config = Config::load(&config_path)
            .with_context(|| format!("failed to reload config: {}", config_path.display()))
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;
        config.model_system_prompts = prompts.clone();
        config.system_prompt_position = position.clone();
        config
            .save()
            .with_context(|| {
                format!(
                    "failed to persist model system prompts: {}",
                    config_path.display()
                )
            })
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;

        *self.model_system_prompts.write() = prompts.clone();
        *self.system_prompt_position.write() = position.clone();

        Ok(ModelSystemPromptsResponse {
            model_system_prompts: prompts,
            system_prompt_position: position,
        })
    }

    /// 强制刷新指定凭据的 Token
    pub async fn force_refresh_token(&self, id: u64) -> Result<(), AdminServiceError> {
        self.token_manager
            .force_refresh_token_for(id)
            .await
            .map_err(|e| self.classify_balance_error(e, id))
    }

    /// 读取冷冻策略（以 token_manager 内的实际值为准）
    pub fn get_freeze_policy(&self) -> crate::kiro::token_manager::FreezePolicy {
        self.token_manager.get_freeze_policy()
    }

    /// 更新冷冻策略，立即生效
    pub fn set_freeze_policy(&self, policy: crate::kiro::token_manager::FreezePolicy) {
        self.token_manager.set_freeze_policy(policy);
    }

    /// 获取上下文压缩配置
    pub fn get_compaction(&self) -> CompactionResponse {
        let cfg = self.compaction.read().clone();
        CompactionResponse {
            enabled: cfg
                .get("enabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            trigger_ratio: cfg
                .get("triggerRatio")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.75),
            target_ratio: cfg
                .get("targetRatio")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.5),
            keep_recent_messages: cfg
                .get("keepRecentMessages")
                .and_then(|v| v.as_u64())
                .unwrap_or(10) as usize,
            strategy: cfg
                .get("strategy")
                .and_then(|v| v.as_str())
                .unwrap_or("drop")
                .to_string(),
            summary_model: cfg
                .get("summaryModel")
                .and_then(|v| v.as_str())
                .map(str::to_owned),
        }
    }

    /// 设置上下文压缩配置（校验后写入内存并持久化）
    pub fn set_compaction(
        &self,
        req: SetCompactionRequest,
    ) -> Result<CompactionResponse, AdminServiceError> {
        validate_compaction(&req)?;

        let value = serde_json::json!({
            "enabled": req.enabled,
            "triggerRatio": req.trigger_ratio,
            "targetRatio": req.target_ratio,
            "keepRecentMessages": req.keep_recent_messages,
            "strategy": req.strategy,
            "summaryModel": req.summary_model,
        });

        let config_path = self
            .token_manager
            .config()
            .config_path()
            .map(|path| path.to_path_buf())
            .ok_or_else(|| {
                AdminServiceError::InternalError("config path is unknown".to_string())
            })?;

        let mut config = Config::load(&config_path)
            .with_context(|| format!("failed to reload config: {}", config_path.display()))
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;
        config.compaction = serde_json::from_value(value.clone())
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;
        config
            .save()
            .with_context(|| "failed to persist compaction config".to_string())
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;

        *self.compaction.write() = value;

        // 同步到全局压缩配置，让 Anthropic 请求路径立即生效（无需重启）
        if let Ok(cfg) = serde_json::from_value::<crate::model::config::CompactionConfig>(
            self.compaction.read().clone(),
        ) {
            crate::anthropic::compactor::set_config(cfg);
        }

        Ok(self.get_compaction())
    }

    /// 获取缓存模拟配置
    pub fn get_cache_simulation(&self) -> CacheSimulationResponse {
        let config = self.cache_simulation.read().clone();
        CacheSimulationResponse {
            enabled: config.enabled,
            cache_hit_ratio: config.cache_hit_ratio,
            cache_creation_ratio: config.cache_creation_ratio,
            min_tokens_to_trigger: config.min_tokens_to_trigger,
            cache_trigger_probability: config.cache_trigger_probability,
            input_tokens_multiplier: config.input_tokens_multiplier,
            output_tokens_multiplier: config.output_tokens_multiplier,
            random_multiplier: config.random_multiplier,
            input_multiplier_min: config.input_multiplier_min,
            input_multiplier_max: config.input_multiplier_max,
            output_multiplier_min: config.output_multiplier_min,
            output_multiplier_max: config.output_multiplier_max,
            force_override: config.force_override,
            force_input_tokens: config.force_input_tokens,
            force_output_tokens: config.force_output_tokens,
            force_cache_read_tokens: config.force_cache_read_tokens,
            force_cache_creation_tokens: config.force_cache_creation_tokens,
        }
    }

    /// 设置缓存模拟配置
    pub fn set_cache_simulation(
        &self,
        req: SetCacheSimulationRequest,
    ) -> Result<CacheSimulationResponse, AdminServiceError> {
        // 验证参数
        if req.cache_hit_ratio < 0.0 || req.cache_hit_ratio > 1.0 {
            return Err(AdminServiceError::InvalidCredential(
                "cache_hit_ratio 必须在 0.0 到 1.0 之间".to_string(),
            ));
        }
        if req.cache_creation_ratio < 0.0 || req.cache_creation_ratio > 1.0 {
            return Err(AdminServiceError::InvalidCredential(
                "cache_creation_ratio 必须在 0.0 到 1.0 之间".to_string(),
            ));
        }
        if req.cache_hit_ratio + req.cache_creation_ratio > 1.0 {
            return Err(AdminServiceError::InvalidCredential(
                "cache_hit_ratio + cache_creation_ratio 不能超过 1.0".to_string(),
            ));
        }
        if req.input_tokens_multiplier < 0.01 || req.input_tokens_multiplier > 1.0 {
            return Err(AdminServiceError::InvalidCredential(
                "input_tokens_multiplier 必须在 0.01 到 1.0 之间".to_string(),
            ));
        }
        if req.output_tokens_multiplier < 0.01 || req.output_tokens_multiplier > 1.0 {
            return Err(AdminServiceError::InvalidCredential(
                "output_tokens_multiplier 必须在 0.01 到 1.0 之间".to_string(),
            ));
        }
        if req.force_override {
            if req.force_input_tokens < 0 || req.force_output_tokens < 0 {
                return Err(AdminServiceError::InvalidCredential(
                    "强制覆盖的 token 值不能为负数".to_string(),
                ));
            }
            if req.force_cache_read_tokens < 0 || req.force_cache_creation_tokens < 0 {
                return Err(AdminServiceError::InvalidCredential(
                    "强制覆盖的缓存 token 值不能为负数".to_string(),
                ));
            }
        }
        if req.random_multiplier {
            if req.input_multiplier_min < 0.01
                || req.input_multiplier_min > 1.0
                || req.input_multiplier_max < 0.01
                || req.input_multiplier_max > 1.0
            {
                return Err(AdminServiceError::InvalidCredential(
                    "随机倍率区间必须在 0.01 到 1.0 之间".to_string(),
                ));
            }
            if req.input_multiplier_min > req.input_multiplier_max {
                return Err(AdminServiceError::InvalidCredential(
                    "input 随机倍率下限不能大于上限".to_string(),
                ));
            }
            if req.output_multiplier_min < 0.01
                || req.output_multiplier_min > 1.0
                || req.output_multiplier_max < 0.01
                || req.output_multiplier_max > 1.0
            {
                return Err(AdminServiceError::InvalidCredential(
                    "随机倍率区间必须在 0.01 到 1.0 之间".to_string(),
                ));
            }
            if req.output_multiplier_min > req.output_multiplier_max {
                return Err(AdminServiceError::InvalidCredential(
                    "output 随机倍率下限不能大于上限".to_string(),
                ));
            }
        }

        let new_config = CacheSimulationConfig {
            enabled: req.enabled,
            cache_hit_ratio: req.cache_hit_ratio,
            cache_creation_ratio: req.cache_creation_ratio,
            min_tokens_to_trigger: req.min_tokens_to_trigger,
            cache_trigger_probability: req.cache_trigger_probability,
            input_tokens_multiplier: req.input_tokens_multiplier,
            output_tokens_multiplier: req.output_tokens_multiplier,
            random_multiplier: req.random_multiplier,
            input_multiplier_min: req.input_multiplier_min,
            input_multiplier_max: req.input_multiplier_max,
            output_multiplier_min: req.output_multiplier_min,
            output_multiplier_max: req.output_multiplier_max,
            force_override: req.force_override,
            force_input_tokens: req.force_input_tokens,
            force_output_tokens: req.force_output_tokens,
            force_cache_read_tokens: req.force_cache_read_tokens,
            force_cache_creation_tokens: req.force_cache_creation_tokens,
        };

        // 持久化到配置文件
        let config_path = self
            .token_manager
            .config()
            .config_path()
            .map(|path| path.to_path_buf())
            .ok_or_else(|| {
                AdminServiceError::InternalError("config path is unknown".to_string())
            })?;

        let mut config = Config::load(&config_path)
            .with_context(|| format!("failed to reload config: {}", config_path.display()))
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;
        config.cache_simulation = new_config.clone();
        config
            .save()
            .with_context(|| {
                format!(
                    "failed to persist cache simulation config: {}",
                    config_path.display()
                )
            })
            .map_err(|e| AdminServiceError::InternalError(e.to_string()))?;

        // 更新内存中的配置
        *self.cache_simulation.write() = new_config;

        Ok(CacheSimulationResponse {
            enabled: req.enabled,
            cache_hit_ratio: req.cache_hit_ratio,
            cache_creation_ratio: req.cache_creation_ratio,
            min_tokens_to_trigger: req.min_tokens_to_trigger,
            cache_trigger_probability: req.cache_trigger_probability,
            input_tokens_multiplier: req.input_tokens_multiplier,
            output_tokens_multiplier: req.output_tokens_multiplier,
            random_multiplier: req.random_multiplier,
            input_multiplier_min: req.input_multiplier_min,
            input_multiplier_max: req.input_multiplier_max,
            output_multiplier_min: req.output_multiplier_min,
            output_multiplier_max: req.output_multiplier_max,
            force_override: req.force_override,
            force_input_tokens: req.force_input_tokens,
            force_output_tokens: req.force_output_tokens,
            force_cache_read_tokens: req.force_cache_read_tokens,
            force_cache_creation_tokens: req.force_cache_creation_tokens,
        })
    }

    // ============ 余额缓存持久化 ============

    fn load_balance_cache_from(cache_path: &Option<PathBuf>) -> HashMap<u64, CachedBalance> {
        let path = match cache_path {
            Some(p) => p,
            None => return HashMap::new(),
        };

        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(_) => return HashMap::new(),
        };

        // 文件中使用字符串 key 以兼容 JSON 格式
        let map: HashMap<String, CachedBalance> = match serde_json::from_str(&content) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("解析余额缓存失败，将忽略: {}", e);
                return HashMap::new();
            }
        };

        let now = Utc::now().timestamp() as f64;
        map.into_iter()
            .filter_map(|(k, v)| {
                let id = k.parse::<u64>().ok()?;
                // 丢弃超过 TTL 的条目
                if (now - v.cached_at) < BALANCE_CACHE_TTL_SECS as f64 {
                    Some((id, v))
                } else {
                    None
                }
            })
            .collect()
    }

    fn save_balance_cache(&self) {
        let path = match &self.cache_path {
            Some(p) => p,
            None => return,
        };

        // 持有锁期间完成序列化和写入，防止并发损坏
        let cache = self.balance_cache.lock();
        let map: HashMap<String, &CachedBalance> =
            cache.iter().map(|(k, v)| (k.to_string(), v)).collect();

        match serde_json::to_string_pretty(&map) {
            Ok(json) => {
                if let Err(e) = std::fs::write(path, json) {
                    tracing::warn!("保存余额缓存失败: {}", e);
                }
            }
            Err(e) => tracing::warn!("序列化余额缓存失败: {}", e),
        }
    }

    // ============ 错误分类 ============

    /// 分类简单操作错误（set_disabled, set_priority, reset_and_enable）
    fn classify_error(&self, e: anyhow::Error, id: u64) -> AdminServiceError {
        let msg = e.to_string();
        if msg.contains("不存在") {
            AdminServiceError::NotFound { id }
        } else {
            AdminServiceError::InternalError(msg)
        }
    }

    /// 分类余额查询错误（可能涉及上游 API 调用）
    fn classify_balance_error(&self, e: anyhow::Error, id: u64) -> AdminServiceError {
        let msg = e.to_string();

        // 1. 凭据不存在
        if msg.contains("不存在") {
            return AdminServiceError::NotFound { id };
        }

        // 2. API Key 凭据不支持刷新：客户端请求错误，映射为 400
        if msg.contains("API Key 凭据不支持刷新") {
            return AdminServiceError::InvalidCredential(msg);
        }

        // 3. 上游服务错误特征：HTTP 响应错误或网络错误
        let is_upstream_error =
            // HTTP 响应错误（来自 refresh_*_token 的错误消息）
            msg.contains("凭证已过期或无效") ||
            msg.contains("权限不足") ||
            msg.contains("已被限流") ||
            msg.contains("服务器错误") ||
            msg.contains("Token 刷新失败") ||
            msg.contains("暂时不可用") ||
            // 网络错误（reqwest 错误）
            msg.contains("error trying to connect") ||
            msg.contains("connection") ||
            msg.contains("timeout") ||
            msg.contains("timed out");

        if is_upstream_error {
            AdminServiceError::UpstreamError(msg)
        } else {
            // 4. 默认归类为内部错误（本地验证失败、配置错误等）
            // 包括：缺少 refreshToken、refreshToken 已被截断、无法生成 machineId 等
            AdminServiceError::InternalError(msg)
        }
    }

    /// 分类添加凭据错误
    fn classify_add_error(&self, e: anyhow::Error) -> AdminServiceError {
        let msg = e.to_string();

        // 凭据验证失败（refreshToken 无效、格式错误等）
        let is_invalid_credential = msg.contains("缺少 refreshToken")
            || msg.contains("refreshToken 为空")
            || msg.contains("refreshToken 已被截断")
            || msg.contains("凭据已存在")
            || msg.contains("refreshToken 重复")
            || msg.contains("kiroApiKey 重复")
            || msg.contains("缺少 kiroApiKey")
            || msg.contains("kiroApiKey 为空")
            || msg.contains("凭证已过期或无效")
            || msg.contains("权限不足")
            || msg.contains("已被限流");

        if is_invalid_credential {
            AdminServiceError::InvalidCredential(msg)
        } else if msg.contains("error trying to connect")
            || msg.contains("connection")
            || msg.contains("timeout")
        {
            AdminServiceError::UpstreamError(msg)
        } else {
            AdminServiceError::InternalError(msg)
        }
    }

    /// 分类删除凭据错误
    fn classify_delete_error(&self, e: anyhow::Error, id: u64) -> AdminServiceError {
        let msg = e.to_string();
        if msg.contains("不存在") {
            AdminServiceError::NotFound { id }
        } else if msg.contains("只能删除已禁用的凭据") || msg.contains("请先禁用凭据")
        {
            AdminServiceError::InvalidCredential(msg)
        } else {
            AdminServiceError::InternalError(msg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 合法边界（1 和 1000）应通过校验
    #[test]
    fn test_validate_max_concurrency_accepts_boundaries() {
        assert!(validate_max_concurrency(1).is_ok());
        assert!(validate_max_concurrency(1000).is_ok());
        assert!(validate_max_concurrency(25).is_ok());
    }

    /// 非法边界（0 和 1001）应被拒绝，且为 InvalidCredential（HTTP 400）
    #[test]
    fn test_validate_max_concurrency_rejects_out_of_range() {
        for invalid in [0u32, 1001, 5000, u32::MAX] {
            match validate_max_concurrency(invalid) {
                Err(AdminServiceError::InvalidCredential(msg)) => {
                    assert!(msg.contains("max_concurrency"))
                }
                other => panic!("期望 InvalidCredential，实际: {:?}", other),
            }
        }
    }
}
