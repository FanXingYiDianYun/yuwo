//! axum 路由：/api/state + 静态托管 web/dist。

use crate::gateway::StatsHandle;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use std::path::PathBuf;

/// GET /api/state 响应。
#[derive(Debug, Serialize)]
pub struct StateResponse {
    /// not_configured | connecting | ready | reconnecting | fatal
    pub gateway: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_event_at: Option<u64>,
    pub events_received: u64,
}

pub fn router(stats: StatsHandle, web_dist: PathBuf) -> Router {
    let api = Router::new().route("/api/state", get(move || async move {
        let st = stats.get();
        Json(StateResponse {
            gateway: st.phase.as_str().to_string(),
            last_event_at: st.last_event_at.map(|t| {
                t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
            }),
            events_received: st.events_received,
        })
    }));

    let static_router = if web_dist.exists() {
        Router::new().fallback_service(tower_http::services::ServeDir::new(&web_dist))
    } else {
        Router::new().fallback(|| async {
            (
                axum::http::StatusCode::NOT_FOUND,
                "web/dist 不存在：请先在 web/ 下执行 pnpm build（开发期可直接访问 vite dev server 的 /api 代理）",
            )
                .into_response()
        })
    };

    api.merge(static_router)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn state_endpoint_returns_gateway_json() {
        let stats = StatsHandle::new();
        stats.set(|s| { s.events_received = 0; });
        let app = router(stats, PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let body: serde_json::Value =
            reqwest::get(format!("http://{addr}/api/state")).await.unwrap().json().await.unwrap();
        assert_eq!(body["gateway"], "not_configured");
        assert_eq!(body["events_received"], 0);
    }

    #[tokio::test]
    async fn missing_dist_returns_hint_text() {
        let app = router(StatsHandle::new(), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let resp = reqwest::get(format!("http://{addr}/")).await.unwrap();
        assert_eq!(resp.status(), 404);
        let text = resp.text().await.unwrap();
        assert!(text.contains("web/dist"), "应返回提示文本: {text}");
    }
}
