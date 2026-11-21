//! 生图引擎：ImageGen trait + OpenAI 兼容 /v1/images/generations 实现。
//!
//! 响应双形态兼容：data[0].b64_json 优先；部分兼容端点忽略 response_format 返回 data[0].url → GET 下载兜底。
//! 生成耗时远长于对话：客户端 timeout 120s；url 下载 10s、≤10MB。

use base64::Engine as _;

/// 生图引擎抽象（与 VoiceSynth 同型：手动装箱 future 支持 dyn 分发）。
pub trait ImageGen: Send + Sync {
    fn generate<'a>(
        &'a self,
        base_url: &'a str,
        api_key: &'a str,
        model: &'a str,
        prompt: &'a str,
        size: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>>;
}

/// OpenAI 兼容 /v1/images/generations 实现。
#[derive(Clone)]
pub struct OpenAiImagesGen {
    http: reqwest::Client,
}

impl OpenAiImagesGen {
    pub fn new() -> Self {
        // 生图请求常见 10~60s：120s 超时（区别于 B站客户端 10s）
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("imagegen client");
        Self { http }
    }
}

impl Default for OpenAiImagesGen {
    fn default() -> Self {
        Self::new()
    }
}

/// url 兜底下载上限。
const MAX_DOWNLOAD_BYTES: usize = 10 * 1024 * 1024;

impl ImageGen for OpenAiImagesGen {
    fn generate<'a>(
        &'a self,
        base_url: &'a str,
        api_key: &'a str,
        model: &'a str,
        prompt: &'a str,
        size: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
        Box::pin(async move {
            let base = base_url.trim_end_matches('/');
            let url = format!("{base}/v1/images/generations");
            // model 空串 → 省略 model 键（由端点默认模型决定）
            let mut body = serde_json::json!({
                "prompt": prompt,
                "n": 1,
                "size": size,
                "response_format": "b64_json",
            });
            if !model.trim().is_empty() {
                body["model"] = serde_json::Value::String(model.trim().to_string());
            }
            let mut req = self.http.post(&url).json(&body);
            // key 非空才带 Authorization（本地/免费端点场景）
            if !api_key.trim().is_empty() {
                req = req.header("Authorization", format!("Bearer {}", api_key));
            }
            let resp = req.send().await.map_err(|e| format!("生图请求失败: {e}"))?;
            let status = resp.status();
            let v: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("生图响应解析失败: {e}"))?;
            if !status.is_success() {
                let msg = v["error"]["message"].as_str().unwrap_or("").to_string();
                // 实测（2026-11-21，mosi 端点）：部分兼容端点仅支持 response_format=url。
                // 收到该 400 时用 response_format=url 重试一次，url 形态走下方下载兜底。
                if msg.contains("response_format must be url") {
                    body["response_format"] = serde_json::Value::String("url".into());
                    let mut req2 = self.http.post(&url).json(&body);
                    if !api_key.trim().is_empty() {
                        req2 = req2.header("Authorization", format!("Bearer {}", api_key));
                    }
                    let resp2 = req2
                        .send()
                        .await
                        .map_err(|e| format!("生图请求失败: {e}"))?;
                    let status2 = resp2.status();
                    let v2: serde_json::Value = resp2
                        .json()
                        .await
                        .map_err(|e| format!("生图响应解析失败: {e}"))?;
                    if !status2.is_success() {
                        let m2 = v2["error"]["message"].as_str().unwrap_or("");
                        let brief: String = if m2.is_empty() { v2.to_string() } else { m2.to_string() };
                        let brief: String = brief.chars().take(200).collect();
                        return Err(format!("生图端点返回 HTTP {status2}: {brief}"));
                    }
                    return Self::extract_image(&self.http, &v2).await;
                }
                let brief: String = if msg.is_empty() { v.to_string() } else { msg };
                let brief: String = brief.chars().take(200).collect();
                return Err(format!("生图端点返回 HTTP {status}: {brief}"));
            }
            Self::extract_image(&self.http, &v).await
        })
    }
}

impl OpenAiImagesGen {
    /// 从响应提取图片：b64_json 优先；url 兜底（GET 下载 10s、≤10MB）。
    fn extract_image<'a>(
        http: &'a reqwest::Client,
        v: &'a serde_json::Value,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
        Box::pin(async move {
            let item = v["data"]
                .as_array()
                .and_then(|a| a.first())
                .ok_or_else(|| "响应无图片数据".to_string())?;
            if let Some(b64) = item["b64_json"].as_str() {
                return base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|e| format!("b64_json 解码失败: {e}"));
            }
            if let Some(url) = item["url"].as_str() {
                let bytes = http
                    .get(url)
                    .timeout(std::time::Duration::from_secs(10))
                    .send()
                    .await
                    .map_err(|e| format!("图片下载失败: {e}"))?
                    .bytes()
                    .await
                    .map_err(|e| format!("图片下载失败: {e}"))?;
                if bytes.len() > MAX_DOWNLOAD_BYTES {
                    return Err("下载的图片超过 10MB 上限".to_string());
                }
                return Ok(bytes.to_vec());
            }
            Err("响应无图片数据".to_string())
        })
    }
}

/// 生图服务：包装引擎，供 AppState 持有。
pub struct ImageGenService {
    pub inner: std::sync::Arc<dyn ImageGen>,
}

impl ImageGenService {
    pub fn new(inner: std::sync::Arc<dyn ImageGen>) -> Self {
        Self { inner }
    }

    pub async fn generate(
        &self,
        base_url: &str,
        api_key: &str,
        model: &str,
        prompt: &str,
        size: &str,
    ) -> Result<Vec<u8>, String> {
        self.inner.generate(base_url, api_key, model, prompt, size).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::{Json, Router};

    #[tokio::test]
    async fn b64_path_hits() {
        let payload = base64::engine::general_purpose::STANDARD.encode(b"fake-png");
        let app = Router::new().route(
            "/v1/images/generations",
            post(|Json(body): Json<serde_json::Value>| async move {
                assert_eq!(body["prompt"], "一只猫");
                assert_eq!(body["size"], "1024x1024");
                assert_eq!(body["response_format"], "b64_json");
                assert_eq!(body["model"], "m1");
                Json(serde_json::json!({ "data": [ { "b64_json": payload } ] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let generator = OpenAiImagesGen::new();
        let out = generator
            .generate(&format!("http://{addr}"), "k", "m1", "一只猫", "1024x1024")
            .await
            .expect("b64 路径应命中");
        assert_eq!(out, b"fake-png");
    }

    #[tokio::test]
    async fn url_fallback_downloads() {
        // images 端点返回 url；GET /get.png 返回固定字节
        let payload: &[u8] = b"url-fallback-bytes";
        let download_app = Router::new().route(
            "/get.png",
            axum::routing::get(|| async { ([("content-type", "image/png")], payload.to_vec()) }),
        );
        let dl_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dl_addr = dl_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(dl_listener, download_app).await.unwrap() });
        let app = Router::new().route(
            "/v1/images/generations",
            post(move |Json(_body): Json<serde_json::Value>| async move {
                Json(serde_json::json!({ "data": [ { "url": format!("http://{dl_addr}/get.png") } ] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let generator = OpenAiImagesGen::new();
        let out = generator
            .generate(&format!("http://{addr}"), "", "m", "p", "512x512")
            .await
            .expect("url 兜底应下载成功");
        assert_eq!(out, payload);
    }

    #[tokio::test]
    async fn url_over_limit_is_err() {
        // url 指向 >10MB 响应 → Err
        let big = vec![0u8; 10 * 1024 * 1024 + 1];
        let download_app = Router::new().route(
            "/big.png",
            axum::routing::get(move || async move { big.clone() }),
        );
        let dl_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dl_addr = dl_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(dl_listener, download_app).await.unwrap() });
        let url_tpl = format!("http://{dl_addr}/big.png");
        let app = Router::new().route(
            "/v1/images/generations",
            post(move || {
                let url_tpl = url_tpl.clone();
                async move { Json(serde_json::json!({ "data": [ { "url": url_tpl } ] })) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let generator = OpenAiImagesGen::new();
        let err = generator
            .generate(&format!("http://{addr}"), "", "", "p", "1024x1024")
            .await
            .expect_err("超限应 Err");
        assert!(err.contains("10MB"), "{err}");
    }

    #[tokio::test]
    async fn empty_model_omits_key() {
        // model 空串 → 请求体不含 model 键
        let app = Router::new().route(
            "/v1/images/generations",
            post(|Json(body): Json<serde_json::Value>| async move {
                assert!(body.get("model").is_none(), "model 空串应省略键: {body}");
                Json(serde_json::json!({ "data": [ { "b64_json": "" } ] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let generator = OpenAiImagesGen::new();
        let out = generator
            .generate(&format!("http://{addr}"), "", "", "p", "1024x1024")
            .await
            .expect("空 model 应成功");
        assert!(out.is_empty(), "空 b64 解码为空字节");
    }

    #[tokio::test]
    async fn no_data_is_err() {
        let app = Router::new().route(
            "/v1/images/generations",
            post(|| async { Json(serde_json::json!({ "code": 0 })) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let generator = OpenAiImagesGen::new();
        let err = generator
            .generate(&format!("http://{addr}"), "", "", "p", "1024x1024")
            .await
            .expect_err("无 data 应 Err");
        assert!(err.contains("无图片数据"), "{err}");
    }
}
