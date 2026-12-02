//! V 轮：TTS 多供应商路由（breezeblue）——resolve/rate 映射/HTTP 客户端均为纯 store 读现裁决，
//! **严禁把 breezeblue base/key 写进 cfg**（binding kv 是唯一真相；内置 Edge 路径原样透传，零漂移）。
//!
//! 端点形态（T0 实测坐实，见报告 §2）：
//! - 合成：POST {base}/v1/text-to-speech/{voice_id}?output_format=mp3[&speed=X]，头 xi-api-key（非 Bearer），
//!   body **仅 {"text": "..."}**——speed 是 **query 参数**（body 放 speed → 422 extra_forbidden: body.speed）。
//! - 响应：200 → 二进制 audio/mpeg；越界 speed（0.1/3.0）实测仍 200（服务端容忍），客户端侧按任务书 2.2 clamp。
//! - 探测：GET {base}/v1/voices（同头）→ 200 JSON（items 字段是 voice_id，非 id）。
//! - 鉴权失败：401 {"ok":false,"code":"AUTH_REQUIRED"}（合成与 voices 一致，body 不含 key）。

use crate::store::ConfigRepo;

/// breezeblue 默认音色（T0 实测存在且可直接合成，默认音色恒有效）。
pub const DEFAULT_TTS_VOICE_ID: &str = "voc_22b2x26tw9sj";
/// 内置 Edge TTS 供应商 id（绑定该 id 或空 = 走内置路径）。
pub const BUILTIN_TTS_ID: &str = "builtin-edge-tts";

/// TTS 路由裁决结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TtsRoute {
    /// 内置 Edge TTS（cfg.voice_voice/voice_rate 原路径）。
    Builtin,
    /// 第三方供应商（breezeblue 形态）。
    Provider {
        base_url: String,
        api_key: String,
        voice_id: String,
    },
}

/// 解析当前 TTS 路由（每次现读 store，不写 cfg）：
/// - binding.tts 空 或 == "builtin-edge-tts" → Builtin；
/// - 绑定命中 providers 中 supports_tts=true 的供应商 → Provider（音色 = binding.tts_voice 非空用之，否则默认）；
/// - 绑定指向已删供应商 → 回落 Builtin + warn（路由红线：binding 漂移时内置永远可用）。
pub fn resolve_tts_route(store: &ConfigRepo) -> TtsRoute {
    let binding = store.get("providers.binding.tts").unwrap_or_default();
    let binding = binding.trim();
    if binding.is_empty() || binding == BUILTIN_TTS_ID {
        return TtsRoute::Builtin;
    }
    let providers = store.providers_get();
    let Some(p) = providers.iter().find(|p| p["id"].as_str() == Some(binding)) else {
        tracing::warn!("TTS 绑定的供应商不存在: {binding}（回落内置 Edge TTS）");
        return TtsRoute::Builtin;
    };
    if p["supports_tts"].as_bool() != Some(true) {
        tracing::warn!("TTS 绑定的供应商未标注支持 TTS: {binding}（回落内置 Edge TTS）");
        return TtsRoute::Builtin;
    }
    let base_url = p["base_url"].as_str().unwrap_or("").trim_end_matches('/').to_string();
    let api_key = p["api_key"].as_str().unwrap_or("").to_string();
    let voice_kv = store.get("providers.binding.tts_voice").unwrap_or_default();
    let voice_id = if voice_kv.trim().is_empty() {
        DEFAULT_TTS_VOICE_ID.to_string()
    } else {
        voice_kv.trim().to_string()
    };
    TtsRoute::Provider { base_url, api_key, voice_id }
}

/// rate 串（"+10%"/"-5%"/"+0%"…）→ breezeblue speed（1.0 + pct/100，clamp 0.5..=2.0；解析失败回 1.0）。
/// 纯函数，只服务第三方路由；内置 Edge 路径的 rate 串原样透传（零漂移红线）。
pub fn rate_to_speed(rate: &str) -> f64 {
    let s = rate.trim();
    // 允许前导 +/-；剥去尾随 %
    let body = s.strip_suffix('%').unwrap_or(s);
    let Ok(pct) = body.trim().parse::<f64>() else {
        return 1.0;
    };
    (1.0 + pct / 100.0).clamp(0.5, 2.0)
}

/// speed → query 串：f64 格式化后剥除尾随 .0（1.0 → "1"，1.1 → "1.1"；端点对整数/小数 query 形态均接受，T0 实测）。
fn fmt_speed(speed: f64) -> String {
    // to_string() 与 format!("{speed}") 同为 Display 格式化，剥尾随 .0（1.0 → "1"）
    let s = speed.to_string();
    s.strip_suffix(".0").map(|x| x.to_string()).unwrap_or(s)
}

/// X 轮实测（X0，2026-12-01）：breezeblue 端点**支持** body instructions 字段
/// （`{"text","instructions"}` → 200 audio/mpeg，LAME magic）；任务书预案的"不支持→剥离+warn"形态
/// 被实测证伪，不再实现（instructions 空时 body 严格仅 text，既有形态零漂移）。
pub async fn breezeblue_tts(
    base_url: &str,
    api_key: &str,
    voice_id: &str,
    text: &str,
    speed: f64,
    instructions: &str,
) -> Result<Vec<u8>, String> {
    if base_url.trim().is_empty() {
        return Err("供应商 base_url 为空".to_string());
    }
    let base = base_url.trim_end_matches('/');
    let url = format!(
        "{base}/v1/text-to-speech/{voice_id}?output_format=mp3&speed={}",
        fmt_speed(speed)
    );
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP 客户端初始化失败: {e}"))?;
    // body 组词：X0 实测支持形态——instructions 非空 → {"text","instructions"}；空 → 仅 {"text"}
    //（严禁 instructions 进 query——422 镜像教训的位置）。
    let mut body = serde_json::json!({ "text": text });
    if !instructions.is_empty() {
        body["instructions"] = serde_json::json!(instructions);
    }
    let resp = http
        .post(&url)
        .header("xi-api-key", api_key)
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        // body 前 200 字（breezeblue 错误 JSON 不含 key；key 仅在请求头）
        let body = resp.text().await.unwrap_or_default();
        let brief: String = body.chars().take(200).collect();
        return Err(format!("HTTP {status}: {brief}"));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("读取响应失败: {e}"))?;
    if bytes.is_empty() {
        return Err("响应为空（非 mp3）".to_string());
    }
    Ok(bytes.to_vec())
}

/// 按当前绑定路由合成语音（三调用点统一入口）。Builtin → state.voice（cfg 现读）；Provider → breezeblue_tts。
pub async fn synthesize_routed(
    state: &std::sync::Arc<crate::state::AppState>,
    text: &str,
    rate: &str,
) -> Result<Vec<u8>, String> {
    synthesize_routed_styled(state, text, rate, "").await
}

/// X 轮：带风格指令的合成入口（/voice、面板测试、聊天语音共用）。
/// Builtin（Edge TTS 无 instructions 概念）→ 忽略 instructions 走原路径；
/// Provider → breezeblue_tts（X0 实测支持 body instructions；空指令 → body 仅 text）。
pub async fn synthesize_routed_styled(
    state: &std::sync::Arc<crate::state::AppState>,
    text: &str,
    rate: &str,
    instructions: &str,
) -> Result<Vec<u8>, String> {
    match resolve_tts_route(&state.store) {
        TtsRoute::Builtin => {
            let cfg = state.cfg.read().await;
            state.voice.synthesize(text, &cfg.voice_voice, rate).await
        }
        TtsRoute::Provider { base_url, api_key, voice_id } => {
            breezeblue_tts(&base_url, &api_key, &voice_id, text, rate_to_speed(rate), instructions).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (ConfigRepo, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "yuwo-ttsroute-{tag}-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()
        ));
        std::fs::remove_dir_all(&dir).ok();
        (ConfigRepo::open(dir.to_str().unwrap()).unwrap(), dir)
    }

    #[test]
    fn rate_to_speed_matrix() {
        assert_eq!(rate_to_speed("+0%"), 1.0);
        assert_eq!(rate_to_speed("+10%"), 1.1);
        assert_eq!(rate_to_speed("-5%"), 0.95);
        assert_eq!(rate_to_speed("+15%"), 1.15);
        assert_eq!(rate_to_speed("非数字"), 1.0);
        assert_eq!(rate_to_speed("+300%"), 2.0, "上 clamp 2.0");
        assert_eq!(rate_to_speed("-80%"), 0.5, "下 clamp 0.5");
    }

    #[test]
    fn fmt_speed_strips_trailing_zero() {
        assert_eq!(fmt_speed(1.0), "1");
        assert_eq!(fmt_speed(1.1), "1.1");
        assert_eq!(fmt_speed(0.95), "0.95");
    }

    #[tokio::test]
    async fn resolve_tts_route_matrix() {
        let (store, dir) = temp_store("resolve");
        // 1) 空 binding → Builtin
        assert_eq!(resolve_tts_route(&store), TtsRoute::Builtin);
        // 2) builtin id → Builtin
        store.set("providers.binding.tts", "builtin-edge-tts").unwrap();
        assert_eq!(resolve_tts_route(&store), TtsRoute::Builtin);
        // 3) 供应商命中（supports_tts=true）→ Provider；音色默认
        store.set("providers.binding.tts", "bz").unwrap();
        store.providers_set(&[serde_json::json!({
            "id": "bz", "name": "Breeze", "base_url": "https://api.breeze.blue",
            "api_key": "<test-key>", "context_window": 0, "vision": false,
            "supports_image_gen": false, "supports_tts": true, "models": []
        })]);
        assert_eq!(
            resolve_tts_route(&store),
            TtsRoute::Provider {
                base_url: "https://api.breeze.blue".into(),
                api_key: "<test-key>".into(),
                voice_id: DEFAULT_TTS_VOICE_ID.into(),
            }
        );
        // 4) tts_voice 自定义
        store.set("providers.binding.tts_voice", " voc_custom1 ").unwrap();
        match resolve_tts_route(&store) {
            TtsRoute::Provider { voice_id, .. } => assert_eq!(voice_id, "voc_custom1"),
            other => panic!("期望 Provider，得到 {other:?}"),
        }
        // 5) 指向已删供应商 → 回落 Builtin
        store.providers_set(&[serde_json::json!({"id": "other", "supports_tts": true})]);
        assert_eq!(resolve_tts_route(&store), TtsRoute::Builtin);
        // 6) 供应商存在但未标 supports_tts → 回落 Builtin
        store.providers_set(&[serde_json::json!({"id": "bz", "supports_tts": false})]);
        assert_eq!(resolve_tts_route(&store), TtsRoute::Builtin);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn breezeblue_tts_posts_query_speed_and_text_body() {
        use axum::body::Bytes;
        use axum::http::HeaderMap;
        // 捕获式 mock：断言 xi-api-key 头、query speed、body 仅 text
        #[derive(Default)]
        struct Capture(std::sync::Mutex<Vec<(String, String, String, String)>>);
        let cap = std::sync::Arc::new(Capture::default());
        let cap2 = std::sync::Arc::clone(&cap);
        let app = axum::Router::new().route(
            "/v1/text-to-speech/{voice_id}",
            axum::routing::post(
                move |vid: axum::extract::Path<String>,
                      q: axum::extract::Query<std::collections::HashMap<String, String>>,
                      headers: HeaderMap,
                      body: Bytes| {
                    let cap = std::sync::Arc::clone(&cap2);
                    async move {
                        let q = format!(
                            "output_format={}&speed={}",
                            q.0.get("output_format").cloned().unwrap_or_default(),
                            q.0.get("speed").cloned().unwrap_or_default()
                        );
                        let key = headers.get("xi-api-key").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                        let text: String = serde_json::from_slice::<serde_json::Value>(&body)
                            .map(|v| v["text"].as_str().unwrap_or("").to_string())
                            .unwrap_or_default();
                        // body 严格只含 text
                        let keys: Vec<String> = serde_json::from_slice::<serde_json::Value>(&body)
                            .ok()
                            .and_then(|v| v.as_object().map(|o| o.keys().cloned().collect()))
                            .unwrap_or_default();
                        cap.0.lock().unwrap().push((vid.0, key, q, format!("{}|{}", text, keys.join(","))));
                        ([(axum::http::header::CONTENT_TYPE, "audio/mpeg")], b"fake-mp3".to_vec())
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let out = breezeblue_tts(&format!("http://{addr}"), "K123", "voc_test1", "你好", 1.0, "")
            .await
            .unwrap();
        assert_eq!(out, b"fake-mp3");
        {
            let calls = cap.0.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].0, "voc_test1");
            assert_eq!(calls[0].1, "K123");
            // speed=1.0 → query "speed=1"（T0 实测整数形态可用）
            assert!(calls[0].2.contains("output_format=mp3"), "query={}", calls[0].2);
            assert!(calls[0].2.contains("speed=1"), "query={}", calls[0].2);
            // body 仅 text（speed 严禁入 body——422 教训）
            assert_eq!(calls[0].3, "你好|text");
        } // guard 出作用域即释放，避免跨 await 持锁

        // 1.1 → speed=1.1
        breezeblue_tts(&format!("http://{addr}"), "K123", "voc_x", "测试", 1.1, "").await.unwrap();
        let calls = cap.0.lock().unwrap();
        assert!(calls[1].2.contains("speed=1.1"), "query={}", calls[1].2);
    }

    /// X 轮 X0 实测两形态锚：X0 实测端点支持 instructions（200 audio/mpeg）→ 支持形态 body 含键；
    /// 空指令形态 body 严格仅 text（422 镜像教训：instructions 严禁进 query）。
    #[tokio::test]
    async fn breezeblue_tts_instructions_body_shape() {
        use axum::{body::Bytes, http::HeaderMap, Router};
        use std::sync::Arc;
        let bodies = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let b2 = Arc::clone(&bodies);
        let app = Router::new().route(
            "/v1/text-to-speech/{voice_id}",
            axum::routing::post(
                move |_vid: axum::extract::Path<String>,
                      _q: axum::extract::Query<std::collections::HashMap<String, String>>,
                      _headers: HeaderMap,
                      body: Bytes| {
                    let b2 = Arc::clone(&b2);
                    async move {
                        let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
                        b2.lock().unwrap().push(v);
                        ([(axum::http::header::CONTENT_TYPE, "audio/mpeg")], b"fake-mp3".to_vec())
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        // 支持形态：X0 实测 200 → body {"text","instructions"}
        breezeblue_tts(&format!("http://{addr}"), "K", "v", "你好", 1.0, "轻快，带点小得意")
            .await
            .unwrap();
        // 空指令形态 → body 仅 {"text"}
        breezeblue_tts(&format!("http://{addr}"), "K", "v", "你好", 1.0, "")
            .await
            .unwrap();
        let got = bodies.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["text"], "你好");
        assert_eq!(got[0]["instructions"], "轻快，带点小得意", "X0 支持形态：body 应含 instructions 键");
        assert!(got[1].get("instructions").is_none(), "空指令形态：body 不得含 instructions 键");
        assert_eq!(got[1]["text"], "你好");
    }

    #[tokio::test]
    async fn breezeblue_tts_errors_do_not_leak_key() {
        // 空 base → 本地错误
        let e = breezeblue_tts("", "SECRET_KEY_ABC", "v", "t", 1.0, "").await.unwrap_err();
        assert!(!e.contains("SECRET_KEY_ABC"), "错误串不应含 key: {e}");
        // 不可达端点 → Err 且不含 key
        let e = breezeblue_tts("http://127.0.0.1:1", "SECRET_KEY_ABC", "v", "t", 1.0, "")
            .await
            .unwrap_err();
        assert!(!e.contains("SECRET_KEY_ABC"));
    }

    #[tokio::test]
    async fn breezeblue_tts_non_2xx_carries_status_and_brief_body() {
        // 401 形态（breezeblue 实测：{"ok":false,"code":"AUTH_REQUIRED"}）
        let app = axum::Router::new().route(
            "/v1/text-to-speech/{voice_id}",
            axum::routing::post(|| async {
                (axum::http::StatusCode::UNAUTHORIZED, r#"{"ok":false,"code":"AUTH_REQUIRED"}"#)
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let e = breezeblue_tts(&format!("http://{addr}"), "K", "voc_a", "t", 1.0, "").await.unwrap_err();
        assert!(e.contains("401"), "应含状态码: {e}");
        assert!(e.contains("AUTH_REQUIRED"), "应含错误体摘要: {e}");
    }
}
