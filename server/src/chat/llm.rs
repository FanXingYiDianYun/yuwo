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
        let first = self
            .http
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&body)
            .send()
            .await;
        // 传输错误（send Err）或非 2xx → 降级（无 response_format）重试一次
        let resp = match first {
            Ok(r) if r.status().is_success() => r,
            _ => {
                self.http
                    .post(&url)
                    .header("Authorization", format!("Bearer {}", self.api_key))
                    .json(&base_body)
                    .send()
                    .await
                    .map_err(|e| LlmError::Request(e.to_string()))?
            }
        };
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

    // ---- extract_json 四分支 ----

    /// mock 端点：按调用次数返回不同响应。
    async fn spawn_mock(
        handler: std::sync::Arc<
            dyn Fn(usize, serde_json::Value) -> (axum::http::StatusCode, serde_json::Value)
                + Send
                + Sync,
        >,
    ) -> String {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let calls = Arc::new(AtomicUsize::new(0));
        let calls2 = Arc::clone(&calls);
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let calls = Arc::clone(&calls2);
                let handler = Arc::clone(&handler);
                async move {
                    let n = calls.fetch_add(1, Ordering::SeqCst);
                    let (status, resp) = handler(n, body);
                    (status, axum::Json(resp))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn content_resp(content: &str) -> serde_json::Value {
        serde_json::json!({ "choices": [{ "message": { "content": content } }] })
    }

    #[tokio::test]
    async fn extract_json_plain_json_hits() {
        // 分支1：content 即纯 JSON，直接命中；且请求应带 response_format
        let addr = spawn_mock(std::sync::Arc::new(|_n, body| {
            assert_eq!(body["response_format"]["type"], "json_object", "首次应带 response_format");
            (axum::http::StatusCode::OK, content_resp(r#"{"memories":["a"],"mood":{"valence":0.5,"energy":0.5}}"#))
        }))
        .await;
        let client = LlmClient::new(&addr, "k", "m");
        let v = client.extract_json(&turns()).await.expect("纯 JSON 应命中");
        assert_eq!(v["memories"][0], "a");
        assert_eq!(v["mood"]["valence"], 0.5);
    }

    #[tokio::test]
    async fn extract_json_wrapped_in_prose_hits() {
        // 分支2：content 为杂文包裹的 JSON → 宽松解析（首 { 到末 }）命中
        let addr = spawn_mock(std::sync::Arc::new(|_n, _b| {
            (axum::http::StatusCode::OK, content_resp("好的，结果如下：{\"memories\":[\"冰美式\"]} 请查收"))
        }))
        .await;
        let client = LlmClient::new(&addr, "k", "m");
        let v = client.extract_json(&turns()).await.expect("宽松解析应命中");
        assert_eq!(v["memories"][0], "冰美式");
    }

    #[tokio::test]
    async fn extract_json_garbage_is_err() {
        // 分支3：纯垃圾（无花括号）→ Err
        let addr = spawn_mock(std::sync::Arc::new(
            |_n, _b| (axum::http::StatusCode::OK, content_resp("抱歉我不明白")),
        ))
        .await;
        let client = LlmClient::new(&addr, "k", "m");
        let err = client.extract_json(&turns()).await.expect_err("垃圾应 Err");
        let msg = err.to_string();
        assert!(!msg.contains("k"), "错误信息不得含 api_key");
        assert!(msg.contains("content") || msg.contains("JSON"), "应提示 content 非 JSON: {msg}");
    }

    #[tokio::test]
    async fn extract_json_4xx_falls_back_without_response_format() {
        // 分支4：首次 4xx → 去掉 response_format 降级重试一次 → 成功
        let addr = spawn_mock(std::sync::Arc::new(|n, body| {
            if n == 0 {
                assert_eq!(body["response_format"]["type"], "json_object");
                (axum::http::StatusCode::BAD_REQUEST, serde_json::json!({"error":"no json mode"}))
            } else {
                assert!(body["response_format"].is_null(), "降级请求不得带 response_format");
                (axum::http::StatusCode::OK, content_resp(r#"{"memories":[]}"#))
            }
        }))
        .await;
        let client = LlmClient::new(&addr, "k", "m");
        let v = client.extract_json(&turns()).await.expect("降级重试应成功");
        assert!(v["memories"].as_array().unwrap().is_empty());
    }

    #[tokio::test]
    async fn extract_json_transport_error_falls_back() {
        // 传输错误（服务端直接断开连接）也走一次降级重试：
        // 手写 TCP 服务器：请求体含 response_format → 直接断开（传输错误）；否则回正常 JSON。
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = match listener.accept().await {
                    Ok(x) => x,
                    Err(_) => return,
                };
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf = vec![0u8; 8192];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    if req.contains("response_format") {
                        // 直接断开 → 客户端传输错误
                        return;
                    }
                    let body = serde_json::json!({
                        "choices": [{ "message": { "content": "{\"memories\":[\"降级成功\"]}" } }]
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        let client = LlmClient::new(&format!("http://{addr}"), "k", "m");
        let v = client.extract_json(&turns()).await.expect("传输错误后降级重试应成功");
        assert_eq!(v["memories"][0], "降级成功");
    }
}
