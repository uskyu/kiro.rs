//! Admin API HTTP 处理器

use axum::{
    Json,
    extract::{Path, State},
    response::IntoResponse,
};

use super::{
    middleware::AdminState,
    types::{
        AddCredentialRequest, ExportCredentialsRequest, SetCacheSimulationRequest,
        SetConcurrencyRequest, SetDisabledRequest, SetLoadBalancingModeRequest,
        SetModelSystemPromptsRequest, SetPriorityRequest, SetSystemPromptRequest, SuccessResponse,
        UpdateCredentialRequest,
    },
};

/// GET /api/admin/credentials
/// 获取所有凭据状态
pub async fn get_all_credentials(State(state): State<AdminState>) -> impl IntoResponse {
    let response = state.service.get_all_credentials();
    Json(response)
}

/// POST /api/admin/credentials/:id/disabled
/// 设置凭据禁用状态
pub async fn set_credential_disabled(
    State(state): State<AdminState>,
    Path(id): Path<u64>,
    Json(payload): Json<SetDisabledRequest>,
) -> impl IntoResponse {
    match state.service.set_disabled(id, payload.disabled) {
        Ok(_) => {
            let action = if payload.disabled { "禁用" } else { "启用" };
            Json(SuccessResponse::new(format!("凭据 #{} 已{}", id, action))).into_response()
        }
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// POST /api/admin/credentials/:id/priority
/// 设置凭据优先级
pub async fn set_credential_priority(
    State(state): State<AdminState>,
    Path(id): Path<u64>,
    Json(payload): Json<SetPriorityRequest>,
) -> impl IntoResponse {
    match state.service.set_priority(id, payload.priority) {
        Ok(_) => Json(SuccessResponse::new(format!(
            "凭据 #{} 优先级已设置为 {}",
            id, payload.priority
        )))
        .into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// PUT /api/admin/credentials/concurrency
/// 批量设置凭据并发上限
pub async fn set_credentials_concurrency(
    State(state): State<AdminState>,
    Json(payload): Json<SetConcurrencyRequest>,
) -> impl IntoResponse {
    let requested = payload.ids.len();
    let max_concurrency = payload.max_concurrency;
    match state.service.set_max_concurrency_for(payload) {
        Ok(updated) => {
            if updated < requested {
                // 部分 ID 不存在时仍然返回成功，但记录实际更新数量
                tracing::warn!(
                    "批量设置并发上限：请求 {} 个凭据，实际更新 {} 个",
                    requested,
                    updated
                );
            }
            Json(SuccessResponse::new(format!(
                "已为 {} 个凭据设置并发上限 {}",
                updated, max_concurrency
            )))
            .into_response()
        }
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// POST /api/admin/credentials/:id/reset
/// 重置失败计数并重新启用
pub async fn reset_failure_count(
    State(state): State<AdminState>,
    Path(id): Path<u64>,
) -> impl IntoResponse {
    match state.service.reset_and_enable(id) {
        Ok(_) => Json(SuccessResponse::new(format!(
            "凭据 #{} 失败计数已重置并重新启用",
            id
        )))
        .into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// PUT /api/admin/credentials/:id
/// 更新凭据配置
pub async fn update_credential(
    State(state): State<AdminState>,
    Path(id): Path<u64>,
    Json(payload): Json<UpdateCredentialRequest>,
) -> impl IntoResponse {
    match state.service.update_credential(id, payload) {
        Ok(_) => Json(SuccessResponse::new(format!("凭据 #{} 配置已更新", id))).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// GET /api/admin/credentials/:id/balance
/// 获取指定凭据的余额
pub async fn get_credential_balance(
    State(state): State<AdminState>,
    Path(id): Path<u64>,
) -> impl IntoResponse {
    match state.service.get_balance(id).await {
        Ok(response) => Json(response).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// POST /api/admin/credentials
/// 添加新凭据
pub async fn add_credential(
    State(state): State<AdminState>,
    Json(payload): Json<AddCredentialRequest>,
) -> impl IntoResponse {
    match state.service.add_credential(payload).await {
        Ok(response) => Json(response).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// DELETE /api/admin/credentials/:id
/// 删除凭据
pub async fn delete_credential(
    State(state): State<AdminState>,
    Path(id): Path<u64>,
) -> impl IntoResponse {
    match state.service.delete_credential(id) {
        Ok(_) => Json(SuccessResponse::new(format!("凭据 #{} 已删除", id))).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// POST /api/admin/credentials/:id/refresh
/// 强制刷新凭据 Token
pub async fn force_refresh_token(
    State(state): State<AdminState>,
    Path(id): Path<u64>,
) -> impl IntoResponse {
    match state.service.force_refresh_token(id).await {
        Ok(_) => Json(SuccessResponse::new(format!(
            "凭据 #{} Token 已强制刷新",
            id
        )))
        .into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// GET /api/admin/config/load-balancing
/// 获取负载均衡模式
pub async fn get_load_balancing_mode(State(state): State<AdminState>) -> impl IntoResponse {
    let response = state.service.get_load_balancing_mode();
    Json(response)
}

/// PUT /api/admin/config/load-balancing
/// 设置负载均衡模式
pub async fn set_load_balancing_mode(
    State(state): State<AdminState>,
    Json(payload): Json<SetLoadBalancingModeRequest>,
) -> impl IntoResponse {
    match state.service.set_load_balancing_mode(payload) {
        Ok(response) => Json(response).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// GET /api/admin/config/system-prompt
/// 获取全局默认系统提示词
pub async fn get_system_prompt(State(state): State<AdminState>) -> impl IntoResponse {
    let response = state.service.get_system_prompt();
    Json(response)
}

/// PUT /api/admin/config/system-prompt
/// 设置全局默认系统提示词
pub async fn set_system_prompt(
    State(state): State<AdminState>,
    Json(payload): Json<SetSystemPromptRequest>,
) -> impl IntoResponse {
    match state.service.set_system_prompt(payload) {
        Ok(response) => Json(response).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// GET /api/admin/config/model-system-prompts
/// 获取模型级系统提示词映射
pub async fn get_model_system_prompts(State(state): State<AdminState>) -> impl IntoResponse {
    let response = state.service.get_model_system_prompts();
    Json(response)
}

/// PUT /api/admin/config/model-system-prompts
/// 设置模型级系统提示词映射
pub async fn set_model_system_prompts(
    State(state): State<AdminState>,
    Json(payload): Json<SetModelSystemPromptsRequest>,
) -> impl IntoResponse {
    match state.service.set_model_system_prompts(payload) {
        Ok(response) => Json(response).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// GET /api/admin/config/cache-simulation
/// 获取缓存模拟配置
pub async fn get_cache_simulation(State(state): State<AdminState>) -> impl IntoResponse {
    let response = state.service.get_cache_simulation();
    Json(response)
}

/// PUT /api/admin/config/cache-simulation
/// 设置缓存模拟配置
pub async fn set_cache_simulation(
    State(state): State<AdminState>,
    Json(payload): Json<SetCacheSimulationRequest>,
) -> impl IntoResponse {
    match state.service.set_cache_simulation(payload) {
        Ok(response) => Json(response).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// GET /api/admin/config/compaction
/// 获取上下文压缩配置
pub async fn get_compaction(State(state): State<AdminState>) -> impl IntoResponse {
    let cfg = state.service.get_compaction();
    Json(cfg)
}

/// PUT /api/admin/config/compaction
/// 设置上下文压缩配置
///
/// 校验规则：
/// - triggerRatio / targetRatio 必须在 0.1~1.0
/// - targetRatio 必须小于 triggerRatio（否则压缩后仍会超限）
/// - strategy 只能是 "drop" 或 "summarize"
/// - summaryModel 只允许 600K 档模型（haiku 窗口仅 200K，压不了大对话）
pub async fn set_compaction(
    State(state): State<AdminState>,
    Json(payload): Json<crate::admin::types::SetCompactionRequest>,
) -> impl IntoResponse {
    match state.service.set_compaction(payload) {
        Ok(resp) => Json(resp).into_response(),
        Err(e) => (e.status_code(), Json(e.into_response())).into_response(),
    }
}

/// POST /api/admin/credentials/export
/// 批量导出凭据原始信息（refresh_token、proxy 等）
pub async fn export_credentials(
    State(state): State<AdminState>,
    Json(payload): Json<ExportCredentialsRequest>,
) -> impl IntoResponse {
    let credentials = state.service.export_credentials(&payload.ids);
    Json(credentials)
}

/// GET /api/admin/stats
/// 获取实时并发统计
pub async fn get_stats(State(state): State<AdminState>) -> impl IntoResponse {
    let response = serde_json::json!({
        "active_requests": state.concurrency.current(),
        "total_requests": state.concurrency.total_requests(),
    });
    Json(response)
}

/// GET /api/admin/config/freeze
/// 获取冷冻配置
pub async fn get_freeze_config(State(state): State<AdminState>) -> impl IntoResponse {
    // 以 token_manager 内的实际策略为准，避免界面显示与实际行为不一致
    let policy = state.service.get_freeze_policy();
    Json(serde_json::to_value(policy).unwrap_or_else(|_| serde_json::json!({})))
}

/// PUT /api/admin/config/freeze
/// 设置冷冻配置
pub async fn set_freeze_config(
    State(state): State<AdminState>,
    Json(payload): Json<serde_json::Value>,
) -> impl IntoResponse {
    // 解析并更新冷冻配置
    let mut config = state.freeze_config.write();
    if let Some(v) = payload.get("tooManyFailures") {
        if let (Some(base), Some(max)) = (
            v.get("baseSecs").and_then(|x| x.as_u64()),
            v.get("maxSecs").and_then(|x| x.as_u64()),
        ) {
            config["tooManyFailures"]["baseSecs"] = serde_json::json!(base);
            config["tooManyFailures"]["maxSecs"] = serde_json::json!(max);
        }
    }
    if let Some(v) = payload.get("tooManyRefreshFailures") {
        if let (Some(base), Some(max)) = (
            v.get("baseSecs").and_then(|x| x.as_u64()),
            v.get("maxSecs").and_then(|x| x.as_u64()),
        ) {
            config["tooManyRefreshFailures"]["baseSecs"] = serde_json::json!(base);
            config["tooManyRefreshFailures"]["maxSecs"] = serde_json::json!(max);
        }
    }
    if let Some(v) = payload.get("quotaExceeded") {
        if let (Some(base), Some(max)) = (
            v.get("baseSecs").and_then(|x| x.as_u64()),
            v.get("maxSecs").and_then(|x| x.as_u64()),
        ) {
            config["quotaExceeded"]["baseSecs"] = serde_json::json!(base);
            config["quotaExceeded"]["maxSecs"] = serde_json::json!(max);
        }
    }
    if let Some(v) = payload.get("invalidRefreshToken") {
        if let (Some(base), Some(max)) = (
            v.get("baseSecs").and_then(|x| x.as_u64()),
            v.get("maxSecs").and_then(|x| x.as_u64()),
        ) {
            config["invalidRefreshToken"]["baseSecs"] = serde_json::json!(base);
            config["invalidRefreshToken"]["maxSecs"] = serde_json::json!(max);
        }
    }
    if let Some(v) = payload.get("maxWaitForThawSecs").and_then(|x| x.as_u64()) {
        config["maxWaitForThawSecs"] = serde_json::json!(v);
    }
    let result = config.clone();
    drop(config);

    // 同步到 token_manager，使冷冻参数立即生效
    if let Ok(policy) =
        serde_json::from_value::<crate::kiro::token_manager::FreezePolicy>(result.clone())
    {
        state.service.set_freeze_policy(policy);
    }

    Json(result)
}
