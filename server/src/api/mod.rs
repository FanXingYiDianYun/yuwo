pub mod groupadmin;
pub mod keyboard;
pub mod media;
pub mod message;
pub mod proactive;

use crate::gateway::token::AccessTokenManager;
use reqwest::Client;
use std::sync::Arc;

/// OpenAPI 统一错误响应体。
#[derive(Debug, serde::Deserialize)]
pub struct ApiErrorBody {
    #[serde(default)]
    pub code: Option<i64>,
    #[serde(default)]
    pub message: Option<String>,
    /// 官方链路追踪 ID（已单独从响应头记录，此字段保留以完整呈现错误体）
    #[serde(default)]
    #[allow(dead_code)]
    pub trace_id: Option<String>,
}

impl std::fmt::Display for ApiErrorBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "code={:?} message={:?}", self.code, self.message)
    }
}

/// REST 客户端：统一 baseURL / Authorization 头 / 错误处理 / trace 记录。
/// 本轮仅骨架（消息发送等接口未接通），待后续轮使用。
#[allow(dead_code)]
pub struct RestClient {
    http: Client,
    base: String,
    tokens: Arc<AccessTokenManager>,
}

impl RestClient {
    #[allow(dead_code)]
    pub fn new(tokens: Arc<AccessTokenManager>) -> Self {
        Self { http: Client::new(), base: crate::gateway::token::API_BASE.into(), tokens }
    }

    /// 测试专用：自定义基址（指向本地 mock）。生产路径请用 new()。
    #[allow(dead_code)]
    pub fn with_base(base: &str, tokens: Arc<AccessTokenManager>) -> Self {
        Self { http: Client::new(), base: base.trim_end_matches('/').to_string(), tokens }
    }

    /// GET 请求。
    #[allow(dead_code)]
    pub async fn get(&self, path: &str) -> Result<serde_json::Value, anyhow::Error> {
        self.request(reqwest::Method::GET, path, None).await
    }

    /// POST JSON 请求。
    #[allow(dead_code)]
    pub async fn post(&self, path: &str, body: &serde_json::Value) -> Result<serde_json::Value, anyhow::Error> {
        self.request(reqwest::Method::POST, path, Some(body.clone())).await
    }

    /// DELETE 请求。
    #[allow(dead_code)]
    pub async fn delete(&self, path: &str) -> Result<serde_json::Value, anyhow::Error> {
        self.request(reqwest::Method::DELETE, path, None).await
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, anyhow::Error> {
        let token = self.tokens.get().await?;
        let url = format!("{}{}", self.base, path);
        let mut req = self.http.request(method.clone(), &url).header("Authorization", format!("QQBot {token}"));
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await?;
        // 链路追踪 ID（排障用）
        if let Some(trace) = resp.headers().get("X-Tps-trace-ID").and_then(|v| v.to_str().ok()) {
            tracing::debug!("{} {} trace_id={}", method, path, trace);
        }
        let status = resp.status();
        let value: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
        if !status.is_success() {
            let err: ApiErrorBody = serde_json::from_value(value.clone()).unwrap_or(ApiErrorBody {
                code: None,
                message: Some(value.to_string()),
                trace_id: None,
            });
            anyhow::bail!("OpenAPI {method} {path} HTTP {status}: {err}");
        }
        Ok(value)
    }
}
