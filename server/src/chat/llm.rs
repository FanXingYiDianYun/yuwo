//! OpenAI 兼容 LLM 客户端（/chat/completions，非流式 + W 轮 SSE 流式）。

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

/// UI-1 轮：一次 LLM 调用的用量（供 Token 记账）。
#[derive(Debug, Clone)]
pub struct UsageInfo {
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    /// 端点未返回 usage 字段（流式常见）记 1。
    pub no_usage: bool,
}

impl UsageInfo {
    fn zero_no_usage() -> Self {
        Self { prompt_tokens: 0, completion_tokens: 0, no_usage: true }
    }
}

/// 解析 OpenAI 兼容响应体 usage 字段（T0 实测：当前绑定供应商支持）。
fn parse_usage(v: &serde_json::Value) -> UsageInfo {
    let Some(u) = v.get("usage").and_then(|u| u.as_object()) else {
        return UsageInfo::zero_no_usage();
    };
    let prompt = u.get("prompt_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
    let completion = u.get("completion_tokens").and_then(|x| x.as_i64()).unwrap_or(0);
    UsageInfo { prompt_tokens: prompt, completion_tokens: completion, no_usage: false }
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

    /// 当前模型名（Token 记账记录用）。
    pub fn model(&self) -> &str {
        &self.model
    }

    /// 非流式内部实现（content + usage 一次请求取齐；T0 实测当前绑定供应商含 usage 真值）。
    async fn complete_inner(
        &self,
        messages: &[ChatTurn],
    ) -> Result<(String, UsageInfo), LlmError> {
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
        let content = v["choices"][0]["message"]["content"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| LlmError::Request(format!("响应缺少 choices[0].message.content: {}", truncate(&text, 200))))?;
        let usage = parse_usage(&v);
        // R9①：截断归因——每次调用记 finish_reason + completion_tokens（DEBUG 级，不记内容）；
        // finish_reason=="length" 即 LLM 侧截断信号
        tracing::debug!(
            "LLM 非流式完成: finish_reason={:?} completion_tokens={} model={}",
            v["choices"][0]["finish_reason"].as_str(),
            usage.completion_tokens,
            self.model
        );
        Ok((content, usage))
    }

    /// 一次补全（既有签名逐字不动；委托 complete_inner 取 content，usage 丢弃——零漂移）。
    /// UI-1 轮：生产调用面已全切 complete_with_usage（Token 记账）；本方法保留为既有
    /// 公开 API 与测试锚点（零漂移红线——签名不删不改）。
    #[allow(dead_code)]
    pub async fn complete(&self, messages: &[ChatTurn]) -> Result<String, LlmError> {
        Ok(self.complete_inner(messages).await?.0)
    }

    /// UI-1 轮：非流式 + 用量采集（Token 记账入口）。
    pub async fn complete_with_usage(
        &self,
        messages: &[ChatTurn],
    ) -> Result<(String, UsageInfo), LlmError> {
        self.complete_inner(messages).await
    }

    /// SSE 流式补全（W 轮）：请求 body 同 complete 加 "stream": true；返回 mpsc receiver，
    /// 每帧一个 Ok(content 非空增量段)；[DONE] 或连接结束 → drop receiver；解析/网络错误 → 发一个 Err 后 drop。
    /// 首帧 role delta 的 content 为 null/缺省 → 跳过（不 panic）；推理模型的 delta.reasoning_content 一律忽略。
    pub async fn complete_stream(
        &self,
        messages: &[ChatTurn],
    ) -> Result<tokio::sync::mpsc::UnboundedReceiver<Result<String, LlmError>>, LlmError> {
        if !self.configured() {
            return Err(LlmError::NotConfigured);
        }
        let url = if self.base_url.ends_with("/v1") {
            format!("{}/chat/completions", self.base_url)
        } else {
            format!("{}/v1/chat/completions", self.base_url)
        };
        let body = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": true,
        });
        let resp = self
            .http
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .json(&body)
            .send()
            .await
            .map_err(|e| LlmError::Request(e.to_string()))?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(LlmError::Request(format!("HTTP {status}: {}", truncate(&text, 200))));
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<String, LlmError>>();
        use futures_util::StreamExt as _;
        let stream = resp.bytes_stream();
        let model = self.model.clone();
        tokio::spawn(async move {
            let mut stream = stream;
            let mut buf: Vec<u8> = Vec::new();
            // R9①：跟踪是否收到 [DONE]——连接结束却未见 [DONE] → 流侧截断信号
            let mut got_done = false;
            // 按 \n\n 分帧（SSE 事件以空行分隔；残帧攒到下一个事件）
            while let Some(chunk) = stream.next().await {
                let chunk = match chunk {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = tx.send(Err(LlmError::Request(format!("流读取失败: {e}"))));
                        return;
                    }
                };
                buf.extend_from_slice(&chunk);
                // 逐帧处理完整事件
                while let Some(pos) = find_double_newline(&buf) {
                    let frame: Vec<u8> = buf.drain(..pos + 2).collect();
                    match parse_sse_frame(&frame) {
                        SseFrame::Done => got_done = true,
                        SseFrame::Content(content) if !content.is_empty() => {
                            let _ = tx.send(Ok(content));
                        }
                        _ => {}
                    }
                }
            }
            if !got_done {
                // R9①：流提前终止（无 [DONE] 即连接结束）——截断归因的流侧证据；
                // 行为不变（仍不补发 done，调用方 recv None 收尾），仅记 WARN
                tracing::warn!("流提前终止：连接结束但未收到 [DONE]，回复可能被截断 model={}", model);
            }
        });
        Ok(rx)
    }
}

/// 找首个 "\n\n"（SSE 事件分隔）。
fn find_double_newline(buf: &[u8]) -> Option<usize> {
    buf.windows(2).position(|w| w == b"\n\n")
}

/// SSE 帧解析结果（R9①：区分 [DONE] 与空帧，供 got_done 跟踪）。
#[derive(Debug)]
enum SseFrame {
    /// 普通内容帧（可能为空串 = null content 跳过）
    Content(String),
    /// data: [DONE] 结束标记
    Done,
    /// 无 data 行 / 非 JSON（keepalive 等）
    Skip,
}

/// 解析一个 SSE 事件帧：跳过非 data: 行，收集 data: 行（concat 后 JSON 解析）；只取 delta.content；
/// 推理模型的 delta.reasoning_content 一律忽略；"data: [DONE]" → Done。
/// 非 JSON data 行（如 keepalive 注释包成 data）→ 静默跳过。
fn parse_sse_frame(frame: &[u8]) -> SseFrame {
    let text = String::from_utf8_lossy(frame);
    let mut data = String::new();
    let mut is_done = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("data:") {
            let rest = rest.trim_start();
            if rest == "[DONE]" {
                is_done = true;
            } else {
                data.push_str(rest);
            }
        }
    }
    if is_done {
        return SseFrame::Done;
    }
    if data.is_empty() {
        return SseFrame::Skip;
    }
    let v: serde_json::Value = match serde_json::from_str(&data) {
        Ok(v) => v,
        Err(_) => return SseFrame::Skip,
    };
    match v["choices"][0]["delta"]["content"].as_str() {
        Some(s) => SseFrame::Content(s.to_string()),
        None => SseFrame::Skip,
    }
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

impl LlmClient {
    /// JSON 模式调用：请求体加 "response_format":{"type":"json_object"}；
    /// 请求失败（HTTP 4xx/传输错误）→ 去掉 response_format 降级重试一次。
    /// 响应 content 直接解析 JSON；失败 → 取第一个 '{' 到最后一个 '}' 子串再解析；仍失败 → Err。
    /// UI-1 轮：生产调用面已全切 extract_json_with_usage（记忆提取记账）；本方法保留为既有
    /// 公开 API 与测试锚点（零漂移红线）——仅测试使用。
    #[allow(dead_code)]
    pub async fn extract_json(&self, messages: &[ChatTurn]) -> Result<serde_json::Value, LlmError> {
        Ok(self.extract_json_inner(messages).await?.0)
    }

    /// UI-1 轮：JSON 模式 + 用量采集（记忆提取记账；extract_json 签名逐字不动）。
    pub async fn extract_json_with_usage(
        &self,
        messages: &[ChatTurn],
    ) -> Result<(serde_json::Value, UsageInfo), LlmError> {
        self.extract_json_inner(messages).await
    }

    /// JSON 模式内部实现（content JSON + usage 一次请求取齐）。
    async fn extract_json_inner(
        &self,
        messages: &[ChatTurn],
    ) -> Result<(serde_json::Value, UsageInfo), LlmError> {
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
        // R9①：提取调用同样记 finish_reason + completion_tokens（DEBUG 级，不记内容）
        let usage = parse_usage(&v);
        tracing::debug!(
            "LLM JSON 提取完成: finish_reason={:?} completion_tokens={} model={}",
            v["choices"][0]["finish_reason"].as_str(),
            usage.completion_tokens,
            self.model
        );
        // 直接解析；失败 → 取 {..} 子串再解析
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(content) {
            return Ok((parsed, usage));
        }
        let first = content.find('{').ok_or_else(|| {
            LlmError::Request(format!("content 非 JSON: {}", truncate(content, 200)))
        })?;
        let last = content.rfind('}').ok_or_else(|| {
            LlmError::Request(format!("content 非 JSON: {}", truncate(content, 200)))
        })?;
        let parsed = serde_json::from_str(&content[first..=last])
            .map_err(|e| LlmError::Request(format!("content JSON 解析失败: {e}")))?;
        Ok((parsed, parse_usage(&v)))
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

    // ---- W 轮：SSE 流式客户端 ----

    /// 数据帧 SSE 样本（role 帧 + 三帧 content + [DONE]，事件间 \n\n 分隔，data 行尾带空格）。
    const SSE_BODY: &str = "\
data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}

data: {\"choices\":[{\"delta\":{\"content\":\"你\"}}]}

data: {\"choices\":[{\"delta\":{\"content\":\"好呀\"}}]}

data: {\"choices\":[{\"delta\":{\"content\":\"鱼窝\"}}]}

data: [DONE]

";

    #[tokio::test]
    async fn llm_stream_parses_sse() {
        // 请求 body 断言 stream==true（GATE-W1）；SSE 分帧投递
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|Json(body): Json<serde_json::Value>| {
                assert_eq!(body["stream"], true, "complete_stream 请求应带 stream:true");
                async move {
                    (
                        [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                        axum::body::Body::from(SSE_BODY.as_bytes().to_vec()),
                    )
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = LlmClient::new(&format!("http://{addr}"), "k", "m");
        let mut rx = client.complete_stream(&turns()).await.expect("应建立流");
        let mut out = String::new();
        while let Some(item) = rx.recv().await {
            match item {
                Ok(delta) => out.push_str(&delta),
                Err(e) => panic!("流中不应出错: {e}"),
            }
        }
        assert_eq!(out, "你好呀鱼窝", "拼接文本应正确: {out:?}");
    }

    #[tokio::test]
    async fn llm_stream_ignores_reasoning() {
        // 推理模型形态：reasoning_content 帧、null content 帧、空 delta 帧 → 只累计 content
        const SSE_REASONING: &str = "\
data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"先想一下\"}}]}

data: {\"choices\":[{\"delta\":{\"content\":null}}]}

data: {\"choices\":[{\"delta\":{}}]}

data: {\"choices\":[{\"delta\":{\"content\":\"答案\"}}]}

data: [DONE]

";
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async move {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    axum::body::Body::from(SSE_REASONING.as_bytes().to_vec()),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = LlmClient::new(&format!("http://{addr}"), "k", "m");
        let mut rx = client.complete_stream(&turns()).await.expect("应建立流");
        let mut out = String::new();
        while let Some(item) = rx.recv().await {
            if let Ok(delta) = item {
                out.push_str(&delta);
            }
        }
        assert_eq!(out, "答案", "只累计 content，reasoning/null 帧应被忽略: {out:?}");
    }

    #[tokio::test]
    async fn llm_stream_without_done_still_delivers() {
        // R9①：连接结束但无 [DONE] → 内容照常投递（行为不变），内部记 WARN"流提前终止"（副作用不断言）。
        // 校验 got_done 逻辑不吞帧、recv None 正常收尾。
        const SSE_NO_DONE: &str = "\
data: {\"choices\":[{\"delta\":{\"content\":\"前半\"}}]}

data: {\"choices\":[{\"delta\":{\"content\":\"后半\"}}]}

";
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async move {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                    axum::body::Body::from(SSE_NO_DONE.as_bytes().to_vec()),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = LlmClient::new(&format!("http://{addr}"), "k", "m");
        let mut rx = client.complete_stream(&turns()).await.expect("应建立流");
        let mut out = String::new();
        while let Some(item) = rx.recv().await {
            match item {
                Ok(delta) => out.push_str(&delta),
                Err(e) => panic!("无 [DONE] 流不应报读错: {e}"),
            }
        }
        assert_eq!(out, "前半后半", "无 [DONE] 也应收齐已发帧: {out:?}");
    }

    #[test]
    fn parse_sse_frame_classifies() {
        // R9①：SseFrame 三态——[DONE] → Done，内容帧 → Content，空/垃圾帧 → Skip
        let done = br#"data: [DONE]"#;
        assert!(matches!(parse_sse_frame(done), SseFrame::Done));
        let content = br#"data: {"choices":[{"delta":{"content":"hi"}}]}"#;
        match parse_sse_frame(content) {
            SseFrame::Content(s) => assert_eq!(s, "hi"),
            other => panic!("应 Content，实际 {other:?}"),
        }
        let empty = br#": keepalive comment"#;
        assert!(matches!(parse_sse_frame(empty), SseFrame::Skip));
    }

    #[tokio::test]
    async fn llm_stream_error_status() {
        let app = Router::new().route(
            "/v1/chat/completions",
            post(|| async { (axum::http::StatusCode::UNAUTHORIZED, "bad key") }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let client = LlmClient::new(&format!("http://{addr}"), "stream-secret-key", "m");
        let err = client.complete_stream(&turns()).await.expect_err("非 2xx 应 Err");
        let msg = err.to_string();
        assert!(msg.contains("401"), "应含状态码: {msg}");
        assert!(!msg.contains("stream-secret-key"), "错误串不得含 key: {msg}");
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
