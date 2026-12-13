//! Admin API 路由配置

use axum::{
    Router, middleware,
    routing::{delete, get, post, put},
};

use super::{
    handlers::{
        add_credential, delete_credential, export_credentials, force_refresh_token,
        get_all_credentials, get_cache_simulation, get_compaction, get_credential_balance,
        get_freeze_config, get_load_balancing_mode, get_model_system_prompts, get_stats,
        get_system_prompt, reset_failure_count, set_cache_simulation, set_compaction,
        set_credential_disabled, set_credential_priority, set_credentials_concurrency,
        set_freeze_config, set_load_balancing_mode, set_model_system_prompts, set_system_prompt,
        update_credential,
    },
    middleware::{AdminState, admin_auth_middleware},
};

/// 创建 Admin API 路由
///
/// # 端点
/// - `GET /credentials` - 获取所有凭据状态
/// - `POST /credentials` - 添加新凭据
/// - `PUT /credentials/concurrency` - 批量设置凭据并发上限
/// - `GET/PUT /config/compaction` - 上下文压缩配置
/// - `DELETE /credentials/:id` - 删除凭据
/// - `POST /credentials/:id/disabled` - 设置凭据禁用状态
/// - `POST /credentials/:id/priority` - 设置凭据优先级
/// - `POST /credentials/:id/reset` - 重置失败计数
/// - `POST /credentials/:id/refresh` - 强制刷新 Token
/// - `GET /credentials/:id/balance` - 获取凭据余额
/// - `GET /config/load-balancing` - 获取负载均衡模式
/// - `PUT /config/load-balancing` - 设置负载均衡模式
/// - `GET /stats` - 获取实时统计信息（并发数等）
///
/// # 认证
/// 需要 Admin API Key 认证，支持：
/// - `x-api-key` header
/// - `Authorization: Bearer *** header
pub fn create_admin_router(state: AdminState) -> Router {
    Router::new()
        .route(
            "/credentials",
            get(get_all_credentials).post(add_credential),
        )
        .route("/credentials/export", post(export_credentials))
        .route("/credentials/concurrency", put(set_credentials_concurrency))
        .route(
            "/credentials/{id}",
            delete(delete_credential).put(update_credential),
        )
        .route("/credentials/{id}/disabled", post(set_credential_disabled))
        .route("/credentials/{id}/priority", post(set_credential_priority))
        .route("/credentials/{id}/reset", post(reset_failure_count))
        .route("/credentials/{id}/refresh", post(force_refresh_token))
        .route("/credentials/{id}/balance", get(get_credential_balance))
        .route(
            "/config/load-balancing",
            get(get_load_balancing_mode).put(set_load_balancing_mode),
        )
        .route(
            "/config/system-prompt",
            get(get_system_prompt).put(set_system_prompt),
        )
        .route(
            "/config/model-system-prompts",
            get(get_model_system_prompts).put(set_model_system_prompts),
        )
        .route(
            "/config/cache-simulation",
            get(get_cache_simulation).put(set_cache_simulation),
        )
        .route(
            "/config/freeze",
            get(get_freeze_config).put(set_freeze_config),
        )
        .route(
            "/config/compaction",
            get(get_compaction).put(set_compaction),
        )
        .route("/stats", get(get_stats))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            admin_auth_middleware,
        ))
        .with_state(state)
}
