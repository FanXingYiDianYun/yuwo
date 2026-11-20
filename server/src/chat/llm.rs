//! OpenAI 兼容 LLM 客户端（/chat/completions，非流式）。

use reqwest::Client;
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    /// 未配置 api_key：不发起请求
    #[error("LLM 未配置（YUWO_LLM_API_KEY 为空）")]
    NotConfigured,
    /// 请求/解析失败（不含 api_key）
    #[error("LLM 请求失败: {0}")]
    Request(String),
}

/// 一条对话消息。role: "system" | "user" | "assistant"。
#[derive(Debug, Clone, Serialize)]
pub struct ChatTurn {
    pub role: &'static str,
    pub content: String,
}

pub struct LlmClient {
    http: Client,
    base_url: String,
    api_key: String,
    model: String,
}

impl std::fmt::Debug for LlmClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlmClient")
            .field("base_url", &self.base_url)
            .field("api_key", &"<redacted>")
            .field("model", &self.model)
            .finish()
    }
}

impl LlmClient {
    pub fn new(base_url: &str, api_key: &str, model: &str) -> Self {
        // base_url 尾斜杠归一化
        let base = base_url.trim_end_matches('/');
        Self {
            http: Client::builder().timeout(Duration::from_secs(60)).build().expect("llm client"),
            base_url: base.into(),
            api_key: api_key.into(),
            model: model.into(),
        }
    }

    /// 是否已配置（api_key 非空）。
    pub fn configured(&self) -> bool {
        !self.api_key.is_empty()
    }

    /// 一次补全。
    pub async fn complete(&self, messages: &[ChatTurn]) -> Result<String, LlmError> {
        if !self.configured() {
            return Err(LlmError::NotConfigured);
        }
        // OpenAI 兼容惯例：base 以 /v1 结尾时直接拼；否则补 /v1（官方 api.deepseek.com 即此形态）
        let url = if self.base_url.ends_with("/v1") {
            format!("{}/chat/completions", self.base_url)
        } else {
            format!("{}/v1/chat/completions", self.base_url)
        };
        let body = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": false,
        });
        // 传输错误重试 2 次（1s/2s 退避）：第三方端点偶发 error sending request
        let mut resp = None;
        for attempt in 0..=2 {
            match self
                .http
                .post(&url)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .json(&body)
                .send()
                .await
            {
                Ok(r) => {
                    resp = Some(r);
                    break;
                }
                Err(e) if attempt < 2 => {
                    tracing::warn!("LLM 请求失败（第 {} 次），重试: {e}", attempt + 1);
                    tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
                }
                Err(e) => return Err(LlmError::Request(e.to_string())),
            }
        }
        let resp = resp.expect("循环内必有响应");
        let status = resp.status();
        let text = resp.text().await.map_err(|e| LlmError::Request(e.to_string()))?;
        if !status.is_success() {
            return Err(LlmError::Request(format!("HTTP {status}: {}", truncate(&text, 200))));
        }
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| LlmError::Request(format!("响应解析失败: {e}")))?;
        v["choices"][0]["message"]["content"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| LlmError::Request(format!("响应缺少 choices[0].message.content: {}", truncate(&text, 200))))
    }
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

impl LlmClient {
    /// JSON 模式调用：请求体加 "response_format":{"type":"json_object"}；
    /// 请求失败（HTTP 4xx/传输错误）→ 去掉 response_format 降级重试一次。
    /// 响应 content 直接解析 JSON；失败 → 取第一个 '{' 到最后一个 '}' 子串再解析；仍失败 → Err。
    pub async fn extract_json(&self, messages: &[ChatTurn]) -> Result<serde_json::Value, LlmError> {
        if !self.configured() {
            return Err(LlmError::NotConfigured);
        }
        let url = if self.base_url.ends_with("/v1") {
            format!("{}/chat/completions", self.base_url)
        } else {
            format!("{}/v1/chat/completions", self.base_url)
        };
        let base_body = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": false,
        });
        // 1) 带 response_format 尝试；失败（HTTP 4xx/传输错误）→ 2) 去掉重试一次
        let mut body = base_body.clone();
        body["response_format"] = serde_json::json!({ "type": "json_object" });
        let mut resp = self
            .http
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&body)
            .send()
            .await
            .map_err(|e| LlmError::Request(e.to_string()))?;
        if !resp.status().is_success() {
            resp = self
                .http
                .post(&url)
                .header("Authorization", format!("Bearer {}", self.api_key))
                .json(&base_body)
                .send()
                .await
                .map_err(|e| LlmError::Request(e.to_string()))?;
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(LlmError::Request(format!("HTTP {status}: {}", truncate(&text, 200))));
        }
        let text = resp.text().await.map_err(|e| LlmError::Request(e.to_string()))?;
        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| LlmError::Request(format!("响应解析失败: {e}")))?;
        let content = v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| LlmError::Request(format!("响应缺少 content: {}", truncate(&text, 200))))?;
        // 直接解析；失败 → 取 {..} 子串再解析
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(content) {
            return Ok(parsed);
        }
        let first = content.find('{').ok_or_else(|| {
            LlmError::Request(format!("content 非 JSON: {}", truncate(content, 200)))
        })?;
        let last = content.rfind('}').ok_or_else(|| {
            LlmError::Request(format!("content 非 JSON: {}", truncate(content, 200)))
        })?;
        serde_json::from_str(&content[first..=last])
            .map_err(|e| LlmError::Request(format!("content JSON 解析失败: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::{Json, Router};

    fn turns() -> Vec<ChatTurn> {
        vec![
            ChatTurn { role: "system", content: "你是鱼窝".into() },
            ChatTurn { role: "user", content: "你好".into() },
            ChatTurn { role: "assistant", content: "在呢".into() },
            ChatTurn { role: "user", content: "今天吃什么".into() },
        ]
    }

    #[tokio::test]
    async fn complete_parses_content_and_sends_expected_shape() {
        // 本地 mock：校验 Authorization 头、body 结构与顺序
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|headers: axum::http::HeaderMap, Json(body): Json<serde_json::Value>| async move {
                assert!(headers["authorization"].to_str().unwrap().starts_with("Bearer "));
                assert_eq!(body["model"], "test-model");
                assert_eq!(body["stream"], false);
                let msgs = body["messages"].as_array().unwrap();
                assert_eq!(msgs.len(), 4);
                assert_eq!(msgs[0]["role"], "system");
                assert_eq!(msgs[0]["content"], "你是鱼窝");
                assert_eq!(msgs[3]["role"], "user");
                assert_eq!(msgs[3]["content"], "今天吃什么");
                Json(serde_json::json!({ "choices": [{ "message": { "content": "白米饭！" } }] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = LlmClient::new(&format!("http://{addr}"), "test-key", "test-model");
        let out = client.complete(&turns()).await.expect("应成功");
        assert_eq!(out, "白米饭！");
    }

    #[tokio::test]
    async fn non_200_is_error() {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async { (axum::http::StatusCode::UNAUTHORIZED, "bad key") }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = LlmClient::new(&format!("http://{addr}"), "wrong", "m");
        assert!(client.complete(&turns()).await.is_err());
    }

    #[test]
    fn empty_api_key_is_not_configured() {
        let client = LlmClient::new("http://127.0.0.1:1", "", "m");
        assert!(!client.configured());
    }

    #[tokio::test]
    async fn empty_api_key_short_circuits() {
        let client = LlmClient::new("http://127.0.0.1:1", "", "m");
        match client.complete(&turns()).await {
            Err(LlmError::NotConfigured) => {}
            other => panic!("应为 NotConfigured: {other:?}"),
        }
    }

    #[test]
    fn base_url_trailing_slash_normalized() {
        let client = LlmClient::new("http://127.0.0.1:1/", "k", "m");
        assert!(client.base_url.ends_with('1'));
    }

    #[test]
    fn debug_hides_api_key() {
        let client = LlmClient::new("http://127.0.0.1:1", "super-secret", "m");
        let s = format!("{client:?}");
        assert!(!s.contains("super-secret"), "Debug 不应含明文 key: {s}");
    }
}
