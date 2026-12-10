//! 生图引擎：ImageGen trait + OpenAI 兼容 /v1/images/generations 实现。
//!
//! 响应双形态兼容：data[0].b64_json 优先；部分兼容端点忽略 response_format 返回 data[0].url → GET 下载兜底。
//! 生成耗时远长于对话：客户端 timeout 120s；url 下载 10s、≤10MB。

use base64::Engine as _;

use crate::config::Config;

/// 生图端点解析结果（base/key/model 三元组）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageEndpoint {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

/// 生图端点裁决（纯函数，单一来源；严禁在调用方再内联解析）。
/// 优先级：
/// 1) binding 非空且在 providers 中命中 → base/key 取供应商行；
///    模型按绑定优先序（UI-3f §2.1，镜像 LLM apply_llm_binding）：
///    binding_image_model 非空用它，否则该供应商 models 数组第一个非空项，否则空串；
///    （cfg.image_gen_model 在此分支**不生效**，与 LLM 绑定命中时 cfg.llm_model 被覆盖同序）
/// 2) binding 缺失/未命中且 cfg.image_gen_base_url 非空 → (该 base, cfg.llm_api_key, cfg.image_gen_model)
///    （N 轮语义：key 复用 llm_api_key 的手动覆盖）；
/// 3) 全空 → (cfg.llm_base_url, cfg.llm_api_key, cfg.image_gen_model)。
///
/// binding_image_model = kv "providers.binding.image_model"（调用方读好传入，保持本函数纯）。
pub fn resolve_image_endpoint(
    cfg: &Config,
    providers: &[serde_json::Value],
    binding: Option<&str>,
    binding_image_model: &str,
) -> ImageEndpoint {
    if let Some(id) = binding.map(|s| s.trim()).filter(|s| !s.is_empty())
        && let Some(p) = providers.iter().find(|p| p["id"].as_str() == Some(id))
    {
        let base_url = p["base_url"].as_str().unwrap_or("").to_string();
        let api_key = p["api_key"].as_str().unwrap_or("").to_string();
        let model = if !binding_image_model.trim().is_empty() {
            binding_image_model.trim().to_string()
        } else {
            p["models"]
                .as_array()
                .and_then(|a| {
                    a.iter()
                        .filter_map(|m| m.as_str())
                        .find(|m| !m.trim().is_empty())
                        .map(|s| s.to_string())
                })
                .unwrap_or_default()
        };
        return ImageEndpoint { base_url, api_key, model };
    }
    if !cfg.image_gen_base_url.trim().is_empty() {
        return ImageEndpoint {
            base_url: cfg.image_gen_base_url.clone(),
            api_key: cfg.llm_api_key.clone(),
            model: cfg.image_gen_model.clone(),
        };
    }
    ImageEndpoint {
        base_url: cfg.llm_base_url.clone(),
        api_key: cfg.llm_api_key.clone(),
        model: cfg.image_gen_model.clone(),
    }
}

/// LLM 绑定共享应用（main.rs 启动与 put_bindings 热更共用，单一来源）。
/// 读 providers.binding.llm / llm_model kv → 供应商存在 → 覆写 cfg 的 base/key/model；
/// 绑定空/供应商不存在 → 不动 + warn。
pub fn apply_llm_binding(cfg: &mut Config, store: &crate::store::ConfigRepo) {
    let binding = store.get("providers.binding.llm").unwrap_or_default();
    if binding.trim().is_empty() {
        return;
    }
    let providers = store.providers_get();
    let Some(p) = providers.iter().find(|p| p["id"].as_str() == Some(binding.as_str())) else {
        tracing::warn!("LLM 绑定的供应商不存在: {binding}（保持现有配置）");
        return;
    };
    cfg.llm_base_url = p["base_url"].as_str().unwrap_or("").to_string();
    cfg.llm_api_key = p["api_key"].as_str().unwrap_or("").to_string();
    let model_kv = store.get("providers.binding.llm_model").unwrap_or_default();
    if !model_kv.trim().is_empty() {
        cfg.llm_model = model_kv;
    } else if let Some(m) = p["models"]
        .as_array()
        .and_then(|a| a.iter().filter_map(|x| x.as_str()).find(|x| !x.trim().is_empty()))
    {
        cfg.llm_model = m.to_string();
    }
}

/// 启动时 seed 内置供应商（providers 为空时写入 builtin-edge-tts；幂等）。
pub fn seed_builtin_provider(store: &crate::store::ConfigRepo) {
    let providers = store.providers_get();
    if providers.iter().any(|p| p["id"].as_str() == Some("builtin-edge-tts")) {
        return;
    }
    let mut next = providers;
    next.insert(
        0,
        serde_json::json!({
            "id": "builtin-edge-tts",
            "name": "Edge TTS（内置）",
            "base_url": "",
            "api_key": "",
            "context_window": 0,
            "vision": false,
            "supports_image_gen": false,
            "supports_tts": true,
            "models": []
        }),
    );
    store.providers_set(&next);
}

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

    // ---- resolve_image_endpoint 矩阵（O-F1）----

    fn cfg_of(base: &str, key: &str, model: &str, img_base: &str) -> Config {
        Config {
            app_id: "a".into(),
            app_secret: "s".into(),
            listen_addr: String::new(),
            data_dir: String::new(),
            llm_base_url: base.into(),
            llm_api_key: key.into(),
            llm_model: "llm-m".into(),
            owner_openid: String::new(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: false,
            trial_mode: true,
            sticker_collect_enabled: true,
            memory_extract_enabled: true,
            voice_enabled: true,
            voice_voice: String::new(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: img_base.into(),
            image_gen_model: model.into(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: true,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "06:00".into(),
            sticker_catalog_enabled: true,
            sticker_autolabel_enabled: false,
            sticker_catalog_probability: 100,
            sticker_label_retry_forever: false,
            llm_stream_enabled: false,
            chat_voice_probability: 0,
            tts_style_default: String::new(),
            bush_enabled: false,
            bush_allowed_users: String::new(),
            order_tools_enabled: false,
        }
    }

    fn provider_row(id: &str, base: &str, key: &str, models: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "id": id, "name": id, "base_url": base, "api_key": key,
            "context_window": 0, "vision": false, "supports_image_gen": true,
            "models": models,
        })
    }

    // ---- resolve_image_endpoint 矩阵（O-F1 → UI-3f §2.1 绑定优先序：binding.image_model > 供应商 models > cfg）----

    #[test]
    fn resolve_binding_hit_model_from_binding_kv() {
        // 绑定命中 + binding.image_model 非空 → 模型 = 绑定模型（cfg.image_gen_model 不生效，镜像 LLM）
        let cfg = cfg_of("http://llm", "KEY_LLM", "img-model-cfg", "");
        let providers = vec![provider_row("img1", "http://img1", "KEY_IMG", &["m-a", "m-b"])];
        let ep = resolve_image_endpoint(&cfg, &providers, Some("img1"), "img-model-bound");
        assert_eq!(ep.base_url, "http://img1");
        assert_eq!(ep.api_key, "KEY_IMG");
        assert_eq!(ep.model, "img-model-bound", "绑定模型优先于 cfg 与供应商 models");
    }

    #[test]
    fn resolve_binding_hit_model_from_provider_models() {
        // 绑定命中 + binding.image_model 空 → 取供应商 models 第一个非空项
        let cfg = cfg_of("http://llm", "KEY_LLM", "cfg-model", "");
        let providers = vec![provider_row("img1", "http://img1", "KEY_IMG", &["", "m-first"])];
        let ep = resolve_image_endpoint(&cfg, &providers, Some("img1"), "");
        assert_eq!(ep.model, "m-first", "绑定模型空时取供应商 models 首项，非 cfg");
    }

    #[test]
    fn resolve_binding_hit_whitespace_image_model_falls_to_provider() {
        // 绑定命中 + image_model 纯空白 → 视同未设（与 binding trim 口径一致）
        let cfg = cfg_of("http://llm", "KEY_LLM", "cfg-model", "");
        let providers = vec![provider_row("img1", "http://img1", "KEY_IMG", &["m-a"])];
        let ep = resolve_image_endpoint(&cfg, &providers, Some("img1"), "   ");
        assert_eq!(ep.model, "m-a");
    }

    #[test]
    fn resolve_no_binding_uses_cfg_model() {
        // 无绑定 → cfg.image_gen_model 生效（直连/回退分支；绑定模型不参与）
        let cfg = cfg_of("http://llm", "KEY_LLM", "cfg-model", "");
        let ep = resolve_image_endpoint(&cfg, &[], None, "img-model-bound");
        assert_eq!(ep.model, "cfg-model");
        // 无绑定 + 显式 base：base 取显式、model 仍取 cfg
        let cfg2 = cfg_of("http://llm", "KEY_LLM", "cfg-model", "http://explicit");
        let ep2 = resolve_image_endpoint(&cfg2, &[], None, "img-model-bound");
        assert_eq!(ep2.base_url, "http://explicit");
        assert_eq!(ep2.model, "cfg-model");
    }

    #[test]
    fn resolve_binding_missing_id_falls_back_to_explicit() {
        // 绑定指向不存在的 id → 回落分支 2（显式 base + llm key + cfg model；绑定模型不参与）
        let cfg = cfg_of("http://llm", "KEY_LLM", "m", "http://explicit");
        let providers = vec![provider_row("other", "http://other", "K", &[])];
        let ep = resolve_image_endpoint(&cfg, &providers, Some("no-such"), "img-model-bound");
        assert_eq!(ep.base_url, "http://explicit");
        assert_eq!(ep.api_key, "KEY_LLM");
        assert_eq!(ep.model, "m");
    }

    #[test]
    fn resolve_explicit_base_uses_llm_key() {
        // 无绑定 + 显式 image_gen_base_url → llm key（N 轮语义保持）
        let cfg = cfg_of("http://llm", "KEY_LLM", "m", "http://explicit");
        let ep = resolve_image_endpoint(&cfg, &[], None, "");
        assert_eq!(ep.base_url, "http://explicit");
        assert_eq!(ep.api_key, "KEY_LLM");
    }

    #[test]
    fn resolve_all_empty_follows_llm() {
        // 全空 → 跟随 llm
        let cfg = cfg_of("http://llm", "KEY_LLM", "m", "");
        let ep = resolve_image_endpoint(&cfg, &[], None, "");
        assert_eq!(ep.base_url, "http://llm");
        assert_eq!(ep.api_key, "KEY_LLM");
        assert_eq!(ep.model, "m");
    }

    // ---- apply_llm_binding（O-F2）----

    #[test]
    fn apply_llm_binding_overrides_cfg() {
        let dir = std::env::temp_dir().join(format!("yuwo-apply-llm-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let store = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        store.providers_set(&[provider_row("prov-llm", "http://prov", "KEY_PROV", &["prov-model"])]);
        let _ = store.set("providers.binding.llm", "prov-llm");
        let _ = store.set("providers.binding.llm_model", "prov-model");
        let mut cfg = cfg_of("http://llm", "KEY_LLM", "old-model", "");
        apply_llm_binding(&mut cfg, &store);
        assert_eq!(cfg.llm_base_url, "http://prov");
        assert_eq!(cfg.llm_api_key, "KEY_PROV");
        assert_eq!(cfg.llm_model, "prov-model");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn apply_llm_binding_missing_provider_keeps_cfg() {
        let dir = std::env::temp_dir().join(format!("yuwo-apply-llm-miss-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let store = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let _ = store.set("providers.binding.llm", "gone");
        let mut cfg = cfg_of("http://llm", "KEY_LLM", "old-model", "");
        apply_llm_binding(&mut cfg, &store);
        assert_eq!(cfg.llm_base_url, "http://llm");
        assert_eq!(cfg.llm_api_key, "KEY_LLM");
        assert_eq!(cfg.llm_model, "llm-m", "供应商不存在 → cfg 完全不动");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn apply_llm_binding_empty_keeps_cfg() {
        let dir = std::env::temp_dir().join(format!("yuwo-apply-llm-empty-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let store = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let mut cfg = cfg_of("http://llm", "KEY_LLM", "old-model", "");
        apply_llm_binding(&mut cfg, &store);
        assert_eq!(cfg.llm_base_url, "http://llm");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn seed_builtin_provider_idempotent() {
        let dir = std::env::temp_dir().join(format!("yuwo-seed-builtin-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let store = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        seed_builtin_provider(&store);
        seed_builtin_provider(&store);
        let list = store.providers_get();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0]["id"], "builtin-edge-tts");
        assert_eq!(list[0]["name"], "Edge TTS（内置）");
        std::fs::remove_dir_all(&dir).ok();
    }
}
