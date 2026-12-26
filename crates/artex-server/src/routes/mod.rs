pub mod agents_tools_skills;
pub mod assets_companies;
pub mod exploration;
pub mod findings;
pub mod helpers;
pub mod intercept_sandbox;
pub mod llm_conversations;
pub mod mcp_v2;
pub mod proxy_notify_ops;
pub mod schedules;
pub mod tasks;
pub mod traffic_ext;

use crate::state::AppState;
use axum::Router;

/// Builds the strictly additive parity & v2 enhancement router merged ahead of the
/// legacy `/api/{*rest}` 501 fallback in [`crate::router::build_router`].
pub fn build_additive_router() -> Router<AppState> {
    Router::new()
        .merge(tasks::router())
        .merge(schedules::router())
        .merge(assets_companies::router())
        .merge(findings::router())
        .merge(exploration::router())
        .merge(traffic_ext::router())
        .merge(agents_tools_skills::router())
        .merge(llm_conversations::router())
        .merge(intercept_sandbox::router())
        .merge(proxy_notify_ops::router())
}
