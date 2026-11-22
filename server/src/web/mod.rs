//! axum 路由：/api/state、/api/config（读写）、/api/llm/test、/api/access/log、/api/chatlog*、静态托管。

use crate::state::AppState;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use std::path::PathBuf;

/// GET /api/state 响应。
#[derive(Debug, Serialize)]
pub struct StateResponse {
    /// not_configured | connecting | ready | reconnecting | fatal
    pub gateway: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_event_at: Option<u64>,
    pub events_received: u64,
    pub sessions: usize,
    pub access: String,
    pub llm: String,
    pub messages_sent: u64,
    pub master_enabled: bool,
    pub trial_mode: bool,
    pub sticker_collect_enabled: bool,
    pub memory_extract_enabled: bool,
    pub needs_restart: bool,
}

/// GET /api/config 响应（脱敏视图：严禁出现 app_secret / llm_api_key 任何形态明文）。
#[derive(Debug, Serialize)]
pub struct ConfigView {
    pub app_id: String,
    pub has_app_secret: bool,
    pub listen_addr: String,
    pub data_dir: String,
    pub llm_base_url: String,
    pub llm_model: String,
    pub has_llm_api_key: bool,
    pub owner_openid: String,
    pub allow_groups: String,
    pub allow_private: String,
    pub master_enabled: bool,
    pub trial_mode: bool,
    pub sticker_collect_enabled: bool,
    pub memory_extract_enabled: bool,
    pub voice_enabled: bool,
    pub voice_voice: String,
    pub voice_rate: String,
    pub image_gen_enabled: bool,
    pub image_gen_base_url: String,
    pub image_gen_model: String,
    pub image_gen_size: String,
}

/// PUT /api/config 请求体（各字段均可选）。
#[derive(Debug, Clone, Deserialize)]
pub struct ConfigPatch {
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub app_secret: Option<String>,
    #[serde(default)]
    pub llm_base_url: Option<String>,
    #[serde(default)]
    pub llm_model: Option<String>,
    #[serde(default)]
    pub llm_api_key: Option<String>,
    #[serde(default)]
    pub owner_openid: Option<String>,
    #[serde(default)]
    pub allow_groups: Option<String>,
    #[serde(default)]
    pub allow_private: Option<String>,
    #[serde(default)]
    pub master_enabled: Option<bool>,
    #[serde(default)]
    pub trial_mode: Option<bool>,
    #[serde(default)]
    pub sticker_collect_enabled: Option<bool>,
    #[serde(default)]
    pub memory_extract_enabled: Option<bool>,
    #[serde(default)]
    pub voice_enabled: Option<bool>,
    #[serde(default)]
    pub voice_voice: Option<String>,
    #[serde(default)]
    pub voice_rate: Option<String>,
    #[serde(default)]
    pub image_gen_enabled: Option<bool>,
    #[serde(default)]
    pub image_gen_base_url: Option<String>,
    #[serde(default)]
    pub image_gen_model: Option<String>,
    #[serde(default)]
    pub image_gen_size: Option<String>,
}

/// 静态目录锚定（F-G4）：
/// 1) env YUWO_WEB_DIR（显式指定）；2) current_exe 上溯三级（target/debug/yuwo-server → server/）取 server/web/dist；
/// 3) 回退 "web/dist"（cwd 相对，开发期）。
pub fn resolve_web_dir(env_override: Option<&str>) -> PathBuf {
    if let Some(d) = env_override.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return PathBuf::from(d);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(server_dir) = exe.ancestors().nth(3)
        && let Some(project_dir) = server_dir.parent()
    {
        // server/../web/dist = 项目根下的 web/dist
        let candidate = project_dir.join("web").join("dist");
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from("web/dist")
}

#[cfg(test)]
mod web_dir_tests {
    use super::*;

    #[test]
    fn env_override_wins() {
        let d = resolve_web_dir(Some("/tmp/xyz"));
        assert_eq!(d, PathBuf::from("/tmp/xyz"));
    }

    #[test]
    fn empty_env_falls_through() {
        // 空串 env 视为未设置（回退分支；结果取决于运行环境，仅验证不 panic 且非空）
        let d = resolve_web_dir(Some("  "));
        assert!(!d.as_os_str().is_empty());
    }

    #[test]
    fn exe_ancestor_logic() {
        // 三级 parent = server/，取 server/../web/dist = 项目根 web/dist（F-G4 实测修正）
        let exe = PathBuf::from("/x/yuwo/server/target/debug/yuwo-server");
        let server_dir = exe.ancestors().nth(3).unwrap();
        assert_eq!(server_dir, PathBuf::from("/x/yuwo/server"));
        let project = server_dir.parent().unwrap();
        assert_eq!(project.join("web").join("dist"), PathBuf::from("/x/yuwo/web/dist"));
    }
}

pub fn router(state: std::sync::Arc<AppState>, web_dist: PathBuf) -> Router {
    let api = Router::new()
        .route("/api/state", get(state_handler))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/llm/test", post(llm_test))
        .route("/api/access/log", get(access_log))
        .route("/api/chatlog/dates", get(chatlog_dates))
        .route("/api/chatlog", get(chatlog_query))
        .route("/api/persona", get(get_persona).put(put_persona))
        .route("/api/policy/boundary", get(get_boundary).put(put_boundary))
        .route("/api/policy/cleaning", get(get_cleaning).put(put_cleaning))
        .route("/api/modules", get(list_modules))
        .route("/api/modules/rescan", post(rescan_modules))
        .route("/api/modules/{id}/enabled", put(module_enabled))
        .route("/api/modules/{id}/reload", post(reload_module))
        .route("/api/stickers", get(list_stickers))
        .route("/api/stickers/{hash}", axum::routing::delete(delete_sticker))
        .route("/api/stickers/{hash}/raw", get(sticker_raw))
        .route("/api/memories", get(list_memories).post(add_memory))
        .route("/api/memory/{id}", axum::routing::delete(delete_memory))
        .route("/api/mood", get(get_mood).put(put_mood))
        .route("/api/mood/reset", post(reset_mood))
        .route("/api/voice/test", post(voice_test))
        .route("/api/proactive", post(send_proactive_msg))
        .route("/api/proactive/quota", get(proactive_quota))
        .route("/api/proactive/log", get(proactive_log))
        .route("/api/persons", get(list_persons))
        .route("/api/image/test", post(image_test))
        .route("/api/providers", get(list_providers).post(save_providers))
        .route("/api/providers/bindings", get(get_bindings).put(put_bindings))
        .route("/api/person/{id}", axum::routing::delete(delete_person))
        .with_state(state);

    let static_router = if web_dist.exists() {
        // SPA 回退：前端 history 路由（如 /expression/stickers）深链接必须回 index.html，
        // 否则刷新 404。显式 fallback 返回 index.html（API 路由已在上层，不会落到这里）。
        let index = web_dist.join("index.html");
        Router::new()
            .nest_service("/assets", tower_http::services::ServeDir::new(web_dist.join("assets")))
            .fallback(move || {
                let index = index.clone();
                async move {
                    match tokio::fs::read(&index).await {
                        Ok(bytes) => (
                            [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                            bytes,
                        )
                            .into_response(),
                        Err(_) => (axum::http::StatusCode::NOT_FOUND, "index.html 缺失").into_response(),
                    }
                }
            })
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

async fn state_handler(State(state): State<std::sync::Arc<AppState>>) -> Json<StateResponse> {
    let st = state.stats.get();
    let cfg = state.cfg.read().await;
    Json(StateResponse {
        gateway: st.phase.as_str().to_string(),
        last_event_at: st
            .last_event_at
            .map(|t| t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)),
        events_received: st.events_received,
        sessions: state.sessions.len().await,
        access: access_mode(&cfg),
        llm: if cfg.has_llm() { "ok" } else { "not_configured" }.to_string(),
        messages_sent: st.messages_sent,
        master_enabled: state.master_enabled(),
        trial_mode: state.trial_enabled(),
        sticker_collect_enabled: state.cfg.read().await.sticker_collect_enabled,
        memory_extract_enabled: state.cfg.read().await.memory_extract_enabled,
        needs_restart: state.needs_restart(),
    })
}

fn access_mode(cfg: &crate::config::Config) -> String {
    if cfg.owner_openid.is_empty() {
        "unbound".to_string()
    } else if cfg.allow_groups.is_empty() && cfg.allow_private.is_empty() {
        "owner_only".to_string()
    } else {
        "allowlist".to_string()
    }
}

async fn get_config(State(state): State<std::sync::Arc<AppState>>) -> Json<ConfigView> {
    let cfg = state.cfg.read().await;
    Json(config_view(&cfg))
}

fn config_view(cfg: &crate::config::Config) -> ConfigView {
    ConfigView {
        app_id: cfg.app_id.clone(),
        has_app_secret: !cfg.app_secret.is_empty(),
        listen_addr: cfg.listen_addr.clone(),
        data_dir: cfg.data_dir.clone(),
        llm_base_url: cfg.llm_base_url.clone(),
        llm_model: cfg.llm_model.clone(),
        has_llm_api_key: !cfg.llm_api_key.is_empty(),
        owner_openid: cfg.owner_openid.clone(),
        allow_groups: cfg.allow_groups.clone(),
        allow_private: cfg.allow_private.clone(),
        master_enabled: cfg.master_enabled,
        trial_mode: cfg.trial_mode,
        sticker_collect_enabled: cfg.sticker_collect_enabled,
        memory_extract_enabled: cfg.memory_extract_enabled,
        voice_enabled: cfg.voice_enabled,
        voice_voice: cfg.voice_voice.clone(),
        voice_rate: cfg.voice_rate.clone(),
        image_gen_enabled: cfg.image_gen_enabled,
        image_gen_base_url: cfg.image_gen_base_url.clone(),
        image_gen_model: cfg.image_gen_model.clone(),
        image_gen_size: cfg.image_gen_size.clone(),
    }
}

/// PUT /api/config：写 repo → 热更新 AppState → 返回脱敏视图。
async fn put_config(
    State(state): State<std::sync::Arc<AppState>>,
    Json(patch): Json<ConfigPatch>,
) -> Result<Json<ConfigView>, (axum::http::StatusCode, String)> {
    // 校验：secret/key 空串拒绝（缺省/null = 不修改）
    if let Some(s) = &patch.app_secret
        && s.trim().is_empty()
    {
        return Err((axum::http::StatusCode::BAD_REQUEST, "app_secret 不能为空串（留空请勿传该字段）".into()));
    }
    if let Some(s) = &patch.llm_api_key
        && s.trim().is_empty()
    {
        return Err((axum::http::StatusCode::BAD_REQUEST, "llm_api_key 不能为空串（留空请勿传该字段）".into()));
    }

    let prev = state.cfg.read().await.clone();
    let mut next = prev.clone();

    // 各字段：Some 才修改；owner/allow 空串 = 清空（合法）
    if let Some(v) = &patch.app_id {
        next.app_id = v.trim().to_string();
    }
    if let Some(v) = &patch.app_secret {
        next.app_secret = v.trim().to_string();
    }
    if let Some(v) = &patch.llm_base_url {
        next.llm_base_url = v.trim().to_string();
    }
    if let Some(v) = &patch.llm_model {
        next.llm_model = v.trim().to_string();
    }
    if let Some(v) = &patch.llm_api_key {
        next.llm_api_key = v.trim().to_string();
    }
    if let Some(v) = &patch.owner_openid {
        next.owner_openid = v.trim().to_string();
    }
    if let Some(v) = &patch.allow_groups {
        next.allow_groups = v.trim().to_string();
    }
    if let Some(v) = &patch.allow_private {
        next.allow_private = v.trim().to_string();
    }
    if let Some(v) = patch.master_enabled {
        next.master_enabled = v;
    }
    if let Some(v) = patch.trial_mode {
        next.trial_mode = v;
    }
    if let Some(v) = patch.sticker_collect_enabled {
        next.sticker_collect_enabled = v;
    }
    if let Some(v) = patch.memory_extract_enabled {
        next.memory_extract_enabled = v;
    }
    if let Some(v) = patch.voice_enabled {
        next.voice_enabled = v;
    }
    // 语音相关字符串：空串 = 回退默认值（比报错更友好，任务书第 5 节）
    if let Some(v) = &patch.voice_voice {
        let t = v.trim();
        next.voice_voice = if t.is_empty() { "zh-CN-XiaoxiaoNeural".into() } else { t.to_string() };
    }
    if let Some(v) = &patch.voice_rate {
        let t = v.trim();
        next.voice_rate = if t.is_empty() { "+0%".into() } else { t.to_string() };
    }
    if let Some(v) = patch.image_gen_enabled {
        next.image_gen_enabled = v;
    }
    // 生图字符串：base_url/model 空串 = 回退默认（base_url 空即"跟随模型端点"）；size 空串回退 1024x1024
    if let Some(v) = &patch.image_gen_base_url {
        next.image_gen_base_url = v.trim().to_string();
    }
    if let Some(v) = &patch.image_gen_model {
        next.image_gen_model = v.trim().to_string();
    }
    if let Some(v) = &patch.image_gen_size {
        let t = v.trim();
        next.image_gen_size = if t.is_empty() { "1024x1024".into() } else { t.to_string() };
    }

    // 写 repo（secret 写入本地 SQLite，与 .env 同级风险，可接受）
    let repo_pairs: [(&str, String); 19] = [
        ("app_id", next.app_id.clone()),
        ("app_secret", next.app_secret.clone()),
        ("llm_base_url", next.llm_base_url.clone()),
        ("llm_model", next.llm_model.clone()),
        ("llm_api_key", next.llm_api_key.clone()),
        ("owner_openid", next.owner_openid.clone()),
        ("allow_groups", next.allow_groups.clone()),
        ("allow_private", next.allow_private.clone()),
        ("master_enabled", next.master_enabled.to_string()),
        ("trial_mode", next.trial_mode.to_string()),
        ("sticker_collect_enabled", next.sticker_collect_enabled.to_string()),
        ("memory_extract_enabled", next.memory_extract_enabled.to_string()),
        ("voice_enabled", next.voice_enabled.to_string()),
        ("voice_voice", next.voice_voice.clone()),
        ("voice_rate", next.voice_rate.clone()),
        ("image_gen_enabled", next.image_gen_enabled.to_string()),
        ("image_gen_base_url", next.image_gen_base_url.clone()),
        ("image_gen_model", next.image_gen_model.clone()),
        ("image_gen_size", next.image_gen_size.clone()),
    ];
    for (k, v) in &repo_pairs {
        if let Err(e) = state.store.set(k, v) {
            tracing::error!("配置写入失败: {e}");
            return Err((axum::http::StatusCode::INTERNAL_SERVER_ERROR, "配置写入失败".into()));
        }
    }

    // 热更新（读-改-写-热更在同一个调用内完成）
    state.apply_config(next, &prev).await;

    let cfg = state.cfg.read().await;
    Ok(Json(config_view(&cfg)))
}

/// POST /api/llm/test：用当前 LLM 设置发一条 "ping"。
/// POST /api/voice/test {"text"}：用当前 voice_voice/voice_rate 合成（不发送 QQ）。
/// 返回 {ok:true, bytes:n} 或 {ok:false, error}。text 上限 200 字（禁止做成长文本免费合成代理）。
async fn voice_test(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let text = body["text"].as_str().unwrap_or("").trim();
    let n = text.chars().count();
    if n == 0 {
        return Json(serde_json::json!({ "ok": false, "error": "text 不能为空" }));
    }
    if n > 200 {
        return Json(serde_json::json!({ "ok": false, "error": "text 最长 200 字" }));
    }
    let cfg = state.cfg.read().await.clone();
    match state.voice.synthesize(text, &cfg.voice_voice, &cfg.voice_rate).await {
        Ok(bytes) => Json(serde_json::json!({ "ok": true, "bytes": bytes.len() })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e })),
    }
}

/// chat_id 合法性：^(c2c|group):[0-9A-Za-z]{16,64}$
fn valid_chat_id(s: &str) -> bool {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"^(c2c|group):[0-9A-Za-z]{16,64}$").unwrap());
    re.is_match(s)
}

/// GET /api/proactive/quota?chat_id=...：该会话本月已用/剩余额度。
async fn proactive_quota(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let Some(chat_id) = q.get("chat_id").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
        return Err((axum::http::StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "缺少 chat_id" }))));
    };
    if !valid_chat_id(&chat_id) {
        return Err((axum::http::StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "chat_id 格式不合法" }))));
    }
    let now = crate::chat::memory::now_secs();
    let (from, to, month) = crate::api::proactive::month_range(now);
    let used = state.store.proactive_count(&chat_id, from, to);
    let limit = crate::store::PROACTIVE_MONTH_LIMIT;
    Ok(Json(serde_json::json!({
        "chat_id": chat_id,
        "month": month,
        "used": used,
        "limit": limit,
        "remaining": (limit - used).max(0),
        "exhausted": used >= limit,
    })))
}

/// POST /api/proactive {"chat_id","content"}：主动说一句。
/// content 不经清洗（owner 手写输入，非 LLM 输出；泄漏防护覆盖的是模型出站）。
/// 发送与配额检查之间无锁：单 owner 场景竞态可接受，不做重试队列。
async fn send_proactive_msg(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let chat_id = body["chat_id"].as_str().unwrap_or("").trim().to_string();
    let content = body["content"].as_str().unwrap_or("").trim().to_string();
    // 1) chat_id 格式
    if !valid_chat_id(&chat_id) {
        return Err((axum::http::StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "chat_id 格式不合法" }))));
    }
    // 2) content 1..=500 字
    let n = content.chars().count();
    if n == 0 || n > 500 {
        return Err((axum::http::StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "content 需 1~500 字符" }))));
    }
    // 3) 总开关（不落日志）
    if !state.master_enabled() {
        return Err((axum::http::StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "总开关关闭，无法发送" }))));
    }
    let now = crate::chat::memory::now_secs();
    // 4) 试运行：仅记录
    if state.trial_enabled() {
        state.store.proactive_insert(&chat_id, &content, "trial", now);
        return Ok(Json(serde_json::json!({ "ok": true, "trial": true })));
    }
    // 5) 配额（rejected_quota 计入=保守封禁）
    let (from, to, _month) = crate::api::proactive::month_range(now);
    let used = state.store.proactive_count(&chat_id, from, to);
    let limit = crate::store::PROACTIVE_MONTH_LIMIT;
    if used >= limit {
        return Err((axum::http::StatusCode::BAD_REQUEST, Json(serde_json::json!({
            "error": "本月额度已用完（每会话每月 4 条）",
            "used": used,
        }))));
    }
    // 6) 发送
    let chat = if let Some(uid) = chat_id.strip_prefix("c2c:") {
        crate::chat::session::ChatId::C2c(uid.to_string())
    } else {
        crate::chat::session::ChatId::Group(chat_id.strip_prefix("group:").unwrap_or("").to_string())
    };
    match crate::api::proactive::send_proactive(&state.rest, &chat, &content).await {
        Ok(()) => {
            state.store.proactive_insert(&chat_id, &content, "sent", now);
            Ok(Json(serde_json::json!({ "ok": true, "remaining": (limit - used - 1).max(0) })))
        }
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("40073001") {
                // 官方频控拒绝：该会话当月额度视为耗尽（保守封禁）
                state.store.proactive_insert(&chat_id, &content, "rejected_quota", now);
                Ok(Json(serde_json::json!({ "ok": false, "error": "官方频控拒绝（40073001），该会话本月额度视为耗尽" })))
            } else {
                state.store.proactive_insert(&chat_id, &content, "failed", now);
                let brief: String = msg.chars().take(200).collect();
                Ok(Json(serde_json::json!({ "ok": false, "error": brief })))
            }
        }
    }
}

/// GET /api/proactive/log?limit=&offset=：发送记录（新在前）。
async fn proactive_log(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).min(200);
    let offset = q.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let (total, items) = state.store.proactive_list(limit, offset);
    Json(serde_json::json!({ "total": total, "items": items }))
}

/// GET /api/persons?user=&q=&limit=&offset=：人物记忆列表（user 精确过滤；q LIKE 转义）。
async fn list_persons(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).min(200);
    let offset = q.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let user = q.get("user").map(|s| s.trim()).filter(|s| !s.is_empty());
    let query = q.get("q").map(|s| s.trim()).filter(|s| !s.is_empty());
    let (total, items) = state.store.person_search(user, query, limit, offset);
    Json(serde_json::json!({ "total": total, "items": items }))
}

/// DELETE /api/person/{id}：删除一条人物记忆。
async fn delete_person(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": state.store.person_delete(id) }))
}

/// GET /api/providers：供应商列表（api_key 脱敏为 has_api_key）。
async fn list_providers(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let list = state.store.providers_get();
    let items: Vec<serde_json::Value> = list
        .iter()
        .map(|p| {
            let mut o = p.clone();
            let has_key = o["api_key"].as_str().map(|k| !k.is_empty()).unwrap_or(false);
            o["has_api_key"] = serde_json::Value::Bool(has_key);
            o.as_object_mut().map(|m| m.remove("api_key"));
            o
        })
        .collect();
    Json(serde_json::json!({ "items": items }))
}

/// POST /api/providers：整表保存（覆盖式）。内置 edge-tts（id=builtin-edge-tts）不可删除/改名。
async fn save_providers(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let Some(items) = body["items"].as_array() else {
        return Err((axum::http::StatusCode::BAD_REQUEST, "缺少 items".into()));
    };
    let mut out: Vec<serde_json::Value> = Vec::new();
    for it in items {
        let id = it["id"].as_str().unwrap_or("").trim().to_string();
        let name = it["name"].as_str().unwrap_or("").trim().to_string();
        let base_url = it["base_url"].as_str().unwrap_or("").trim().to_string();
        let api_key = it["api_key"].as_str().unwrap_or("").trim().to_string();
        let context_window = it["context_window"].as_i64().unwrap_or(0);
        let vision = it["vision"].as_bool().unwrap_or(false);
        let supports_image_gen = it["supports_image_gen"].as_bool().unwrap_or(false);
        // 模型名列表：字符串数组（该供应商可用的模型，LLM 与生图模型都列在这里，绑定时报具体型号）
        let models: Vec<String> = it["models"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if id.is_empty() || name.is_empty() {
            return Err((axum::http::StatusCode::BAD_REQUEST, "id/name 不能为空".into()));
        }
        if id == "builtin-edge-tts" {
            // 内置 TTS 供应商：不可改，原样保留
            if let Some(orig) = state.store.providers_get().iter().find(|p| p["id"] == "builtin-edge-tts") {
                out.push(orig.clone());
            }
            continue;
        }
        // api_key 留空 = 保留原值（编辑时不回显明文）
        let api_key = if api_key.is_empty() {
            state
                .store
                .providers_get()
                .iter()
                .find(|p| p["id"] == id)
                .and_then(|p| p["api_key"].as_str())
                .unwrap_or("")
                .to_string()
        } else {
            api_key
        };
        out.push(serde_json::json!({
            "id": id, "name": name, "base_url": base_url, "api_key": api_key,
            "context_window": context_window, "vision": vision,
            "supports_image_gen": supports_image_gen,
            "models": models,
        }));
    }
    state.store.providers_set(&out);
    Ok(Json(serde_json::json!({ "ok": true, "items": out.len() })))
}

/// GET /api/providers/bindings：三类模型当前绑定的供应商 id。
async fn get_bindings(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "llm": state.store.get("providers.binding.llm").unwrap_or_default(),
        "image": state.store.get("providers.binding.image").unwrap_or_default(),
        "tts": "builtin-edge-tts",
        "llm_model": state.store.get("providers.binding.llm_model").unwrap_or_default(),
        "image_model": state.store.get("providers.binding.image_model").unwrap_or_default(),
    }))
}

/// PUT /api/providers/bindings：绑定 llm/image 供应商（tts 固定内置）。
async fn put_bindings(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let list = state.store.providers_get();
    let has = |id: &str| list.iter().any(|p| p["id"].as_str() == Some(id)) || id == "builtin-edge-tts";
    for key in ["llm", "image"] {
        if let Some(id) = body[key].as_str() {
            let id = id.trim();
            if !id.is_empty() && !has(id) {
                return Err((axum::http::StatusCode::BAD_REQUEST, format!("绑定的供应商不存在: {id}")));
            }
            let _ = state.store.set(&format!("providers.binding.{key}"), id);
        }
    }
    // 具体模型名：与绑定一并落 kv（面板“模型名”下拉的选中值）
    for key in ["llm_model", "image_model"] {
        if let Some(m) = body[key].as_str() {
            let _ = state.store.set(&format!("providers.binding.{key}"), m.trim());
        }
    }
    // 绑定即时生效：llm/image 的 base/key/model 从绑定供应商解析进 cfg（apply_config 重算 llm 客户端）
    let prev = state.cfg.read().await.clone();
    let mut next = prev.clone();
    let list = state.store.providers_get();
    let find = |id: &str| list.iter().find(|p| p["id"].as_str() == Some(id)).cloned();
    if let Some(id) = body["llm"].as_str().filter(|s| !s.trim().is_empty())
        && let Some(p) = find(id.trim()) {
            next.llm_base_url = p["base_url"].as_str().unwrap_or("").to_string();
            next.llm_api_key = p["api_key"].as_str().unwrap_or("").to_string();
            if let Some(m) = body["llm_model"].as_str() {
                next.llm_model = m.trim().to_string();
            }
        }
    if let Some(id) = body["image"].as_str().filter(|s| !s.trim().is_empty())
        && let Some(p) = find(id.trim()) {
            next.image_gen_base_url = p["base_url"].as_str().unwrap_or("").to_string();
            next.image_gen_model = body["image_model"].as_str().unwrap_or("").trim().to_string();
            // 生图 key 独立存（providers.api_key 复用进 image_gen 专用 kv，避免覆盖 llm key）
            if let Some(k) = p["api_key"].as_str() {
                let _ = state.store.set("image_gen_api_key", k);
            }
        }
    state.apply_config(next, &prev).await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// POST /api/image/test {"prompt"}：用当前配置生成（不发送 QQ）。prompt 1..=100 字。
async fn image_test(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let prompt = body["prompt"].as_str().unwrap_or("").trim();
    let n = prompt.chars().count();
    if n == 0 {
        return Json(serde_json::json!({ "ok": false, "error": "prompt 不能为空" }));
    }
    if n > 100 {
        return Json(serde_json::json!({ "ok": false, "error": "prompt 最长 100 字" }));
    }
    let cfg = state.cfg.read().await.clone();
    let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
    let prompt_cleaned = state.policies.read_cleaning().apply(prompt, &secrets);
    let mut base_url = cfg.image_gen_base_url.clone();
    let mut api_key = cfg.llm_api_key.clone();
    if base_url.trim().is_empty() {
        let binding = state.store.get("providers.binding.image");
        if let Some(id) = binding.filter(|s| !s.is_empty())
            && let Some(p) = state.store.providers_get().iter().find(|p| p["id"].as_str() == Some(&id)) {
                base_url = p["base_url"].as_str().unwrap_or("").to_string();
                api_key = p["api_key"].as_str().unwrap_or("").to_string();
            }
    }
    if base_url.trim().is_empty() {
        base_url = cfg.llm_base_url.clone();
    }
    match state.imagegen.generate(&base_url, &api_key, &cfg.image_gen_model, &prompt_cleaned, &cfg.image_gen_size).await {
        Ok(bytes) => Json(serde_json::json!({ "ok": true, "bytes": bytes.len() })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e })),
    }
}

async fn llm_test(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let llm = state.llm.read().await.clone();
    let Some(llm) = llm else {
        return Json(serde_json::json!({ "ok": false, "error": "LLM 未配置" }));
    };
    let model = state.cfg.read().await.llm_model.clone();
    let started = std::time::Instant::now();
    match llm.complete(&[crate::chat::llm::ChatTurn { role: "user", content: "ping".into() }]).await {
        Ok(text) => {
            let latency = started.elapsed().as_millis() as u64;
            let preview: String = text.chars().take(50).collect();
            Json(serde_json::json!({ "ok": true, "model": model, "latency_ms": latency, "reply_preview": preview }))
        }
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
    }
}

/// GET /api/access/log：最近 50 条访问日志（新在前）。
async fn access_log(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let entries = state.access_log_snapshot().await;
    Json(serde_json::json!({ "entries": entries }))
}

/// GET /api/chatlog/dates：chatlog 目录下的日期列表（降序）。
async fn chatlog_dates(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let data_dir = state.cfg.read().await.data_dir.clone();
    let dir = chatlog_dir(&data_dir);
    let mut dates: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(d) = name.strip_suffix(".jsonl")
                && is_valid_date(d)
            {
                dates.push(d.to_string());
            }
        }
    }
    dates.sort();
    dates.reverse();
    Json(serde_json::json!({ "dates": dates }))
}

/// GET/PUT persona / boundary 的文本包装。
#[derive(Debug, Serialize, Deserialize)]
pub struct TextBody {
    pub content: String,
}

const PERSONA_MAX_CHARS: usize = 32768;
const BOUNDARY_MAX_CHARS: usize = 16384;

async fn get_persona(State(state): State<std::sync::Arc<AppState>>) -> Json<TextBody> {
    Json(TextBody { content: state.policies.read_persona() })
}

async fn put_persona(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<TextBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if body.content.chars().count() > PERSONA_MAX_CHARS {
        return Err((axum::http::StatusCode::BAD_REQUEST, format!("人格卡过长（上限 {PERSONA_MAX_CHARS} 字符）")));
    }
    state.policies.write_persona(&body.content).map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn get_boundary(State(state): State<std::sync::Arc<AppState>>) -> Json<TextBody> {
    Json(TextBody { content: state.policies.read_boundary() })
}

async fn put_boundary(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<TextBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if body.content.chars().count() > BOUNDARY_MAX_CHARS {
        return Err((axum::http::StatusCode::BAD_REQUEST, format!("行为边界过长（上限 {BOUNDARY_MAX_CHARS} 字符）")));
    }
    state.policies.write_boundary(&body.content).map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn get_cleaning(State(state): State<std::sync::Arc<AppState>>) -> Json<TextBody> {
    Json(TextBody { content: state.policies.read_cleaning_raw() })
}

async fn put_cleaning(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<TextBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let cfg: crate::policies::cleaning::CleaningConfig = serde_json::from_str(&body.content)
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("JSON 解析失败: {e}")))?;
    cfg.validate().map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e))?;
    state.policies.write_cleaning(&body.content).map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// GET /api/stickers?limit=50&offset=0。
async fn list_stickers(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).min(200);
    let offset = q.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let (total, items) = state.store.sticker_list(limit, offset);
    Json(serde_json::json!({ "total": total, "items": items }))
}

/// DELETE /api/stickers/{hash}（hash 64 位十六进制防穿越）。
async fn delete_sticker(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(hash): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if !valid_hash(&hash) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "hash 格式非法".into()));
    }
    // 同步删文件（data_dir/stickers/<hash>.<ext>）
    let meta = state.store.sticker_get(&hash);
    let data_dir = state.cfg.read().await.data_dir.clone();
    if let Some(m) = &meta {
        let p = std::path::Path::new(&data_dir).join("stickers").join(format!("{}.{}", m.content_hash, m.ext));
        if p.exists() {
            std::fs::remove_file(&p).ok();
        }
    }
    let ok = state.store.sticker_delete(&hash);
    Ok(Json(serde_json::json!({ "ok": ok })))
}

/// GET /api/stickers/{hash}/raw：图片字节。
async fn sticker_raw(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(hash): axum::extract::Path<String>,
) -> Result<axum::response::Response, (axum::http::StatusCode, String)> {
    if !valid_hash(&hash) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "hash 格式非法".into()));
    }
    let meta = state.store.sticker_get(&hash).ok_or((axum::http::StatusCode::NOT_FOUND, "不存在".into()))?;
    let data_dir = state.cfg.read().await.data_dir.clone();
    let p = std::path::Path::new(&data_dir).join("stickers").join(format!("{}.{}", meta.content_hash, meta.ext));
    let bytes = std::fs::read(&p).map_err(|_| (axum::http::StatusCode::NOT_FOUND, "文件缺失".into()))?;
    let mime = match meta.ext.as_str() {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    };
    Ok((
        [(axum::http::header::CONTENT_TYPE, mime), (axum::http::header::CACHE_CONTROL, "no-store")],
        bytes,
    )
        .into_response())
}

/// GET /api/memories?q=&limit=&offset=。
async fn list_memories(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).min(200);
    let offset = q.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let query = q.get("q").map(|s| s.trim()).filter(|s| !s.is_empty());
    let (total, items) = state.store.memory_search(None, query, limit, offset);
    let count = state.store.memory_count();
    Json(serde_json::json!({ "total": total, "count": count, "items": items }))
}

/// POST /api/memory {"content"}：手动添加（chat_id="manual"）。
async fn add_memory(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let content = body["content"].as_str().unwrap_or("").trim();
    let n = content.chars().count();
    if n == 0 || n > 500 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "content 需 1~500 字符".into()));
    }
    let now = crate::chat::memory::now_secs();
    let ok = state.store.memory_insert(content, "manual", 1.0, now, crate::store::MEMORY_CAP);
    Ok(Json(serde_json::json!({ "ok": ok, "error": if ok { "" } else { "重复" } })))
}

/// DELETE /api/memory/{id}。
async fn delete_memory(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": state.store.memory_delete(id) }))
}

/// GET /api/mood。
async fn get_mood(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let (v, e, at) = state.store.get_mood();
    Json(serde_json::json!({
        "valence": v, "energy": e,
        "descriptor": crate::chat::mood::mood_descriptor(v, e),
        "updated_at": at,
    }))
}

/// PUT /api/mood {"valence","energy"}：校验范围后写 kv。
async fn put_mood(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let Some(v) = body["valence"].as_f64() else {
        return Err((axum::http::StatusCode::BAD_REQUEST, "缺少 valence".into()));
    };
    let Some(e) = body["energy"].as_f64() else {
        return Err((axum::http::StatusCode::BAD_REQUEST, "缺少 energy".into()));
    };
    if !(-1.0..=1.0).contains(&v) || !(0.0..=1.0).contains(&e) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "valence 需在 [-1,1]、energy 需在 [0,1]".into()));
    }
    let now = crate::chat::memory::now_secs();
    state.store.set_mood(v as f32, e as f32, now);
    let (v, e, at) = state.store.get_mood();
    Ok(Json(serde_json::json!({
        "valence": v, "energy": e,
        "descriptor": crate::chat::mood::mood_descriptor(v, e),
        "updated_at": at,
    })))
}

/// POST /api/mood/reset：回到基线。
async fn reset_mood(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let now = crate::chat::memory::now_secs();
    let (bv, be) = crate::chat::mood::MOOD_BASELINE;
    state.store.set_mood(bv, be, now);
    let (v, e, at) = state.store.get_mood();
    Json(serde_json::json!({
        "valence": v, "energy": e,
        "descriptor": crate::chat::mood::mood_descriptor(v, e),
        "updated_at": at,
    }))
}

/// GET /api/modules。
async fn list_modules(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let modules = state.modules.list().await;
    Json(serde_json::json!({ "modules": modules }))
}

/// PUT /api/modules/{id}/enabled。
async fn module_enabled(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let on = body["enabled"].as_bool().ok_or((axum::http::StatusCode::BAD_REQUEST, "缺少 enabled 布尔".into()))?;
    match state.modules.set_enabled(&id, on).await {
        Ok(()) => Ok(Json(serde_json::json!({ "ok": true }))),
        Err(e) if e.contains("未知模块") => Err((axum::http::StatusCode::NOT_FOUND, e)),
        Err(e) => Err((axum::http::StatusCode::BAD_REQUEST, e)),
    }
}

/// POST /api/modules/rescan。
async fn rescan_modules(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    state.modules.scan_plugins().await;
    let modules = state.modules.list().await;
    Json(serde_json::json!({ "ok": true, "modules": modules }))
}

/// POST /api/modules/{id}/reload。
async fn reload_module(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    match state.modules.reload_plugin(&id).await {
        Ok(()) => Ok(Json(serde_json::json!({ "ok": true }))),
        Err(e) if e.contains("未知模块") => Err((axum::http::StatusCode::NOT_FOUND, e)),
        Err(e) => Err((axum::http::StatusCode::BAD_REQUEST, e)),
    }
}

#[derive(Debug, Deserialize)]
pub struct ChatlogQuery {
    pub date: String,
    #[serde(default)]
    pub limit: Option<usize>,
}

fn chatlog_dir(data_dir: &str) -> PathBuf {
    PathBuf::from(data_dir).join("chatlog")
}

fn is_valid_date(s: &str) -> bool {
    // ^\d{4}-\d{2}-\d{2}$ 且数值合法（月 01-12、日 01-31）
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter().enumerate().all(|(i, c)| (i == 4 || i == 7) || c.is_ascii_digit())
        && (1..=12).contains(&s[5..7].parse::<u32>().unwrap_or(0))
        && (1..=31).contains(&s[8..10].parse::<u32>().unwrap_or(0))
}

/// GET /api/chatlog?date=YYYY-MM-DD&limit=500。
async fn chatlog_query(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<ChatlogQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    // 防路径穿越：严格正则校验
    if !is_valid_date(&q.date) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "date 格式必须为 YYYY-MM-DD".into()));
    }
    let limit = q.limit.unwrap_or(500).min(2000);
    let data_dir = state.cfg.read().await.data_dir.clone();
    let path = chatlog_dir(&data_dir).join(format!("{}.jsonl", q.date));
    if !path.exists() {
        return Err((axum::http::StatusCode::NOT_FOUND, format!("{} 无日志", q.date)));
    }
    let content = std::fs::read_to_string(&path).map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut rows: Vec<serde_json::Value> = Vec::new();
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            rows.push(v); // 坏行跳过
        }
    }
    let total = rows.len();
    let start = rows.len().saturating_sub(limit);
    let rows = &rows[start..];
    Ok(Json(serde_json::json!({ "date": q.date, "total": total, "rows": rows })))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use super::*;
    use crate::gateway::GatewayPhase;
    use crate::state::AccessLogEntry;

    async fn test_state() -> std::sync::Arc<AppState> {
        test_state_with_base(None).await
    }

    /// 可指定发送端基址（主动消息测试指向本地 mock）；None = 生产 API_BASE。
    async fn test_state_with_base(send_base: Option<&str>) -> std::sync::Arc<AppState> {
        let dir = std::env::temp_dir().join(format!("yuwo-web-test-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        let store = std::sync::Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "APP1".into(),
            app_secret: "SEC1".into(),
            listen_addr: "127.0.0.1:0".into(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: "http://127.0.0.1:1".into(),
            llm_api_key: "KEY1".into(),
            llm_model: "M1".into(),
            owner_openid: String::new(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: false,
            trial_mode: true,
            memory_extract_enabled: true,
            voice_enabled: true,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
        sticker_collect_enabled: true,
        };
        let modules = crate::modules::ModuleRegistry::new(
            std::sync::Arc::new(crate::store::ConfigRepo::open(dir.join("mods").to_str().unwrap()).unwrap()),
            dir.join("modules"),
        );
        std::sync::Arc::new(AppState::new(
            cfg,
            crate::gateway::StatsHandle::new(),
            std::sync::Arc::new(crate::chat::session::SessionManager::new()),
            std::sync::Arc::new(crate::chat::reply_window::WindowStore::new()),
            std::sync::Arc::new(crate::chat::chatlog::ChatlogWriter::new(&dir)),
            match send_base {
                Some(b) => {
                    let tokens = std::sync::Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
                    tokens.preset_token_for_test("t").await;
                    std::sync::Arc::new(crate::api::RestClient::with_base(b, tokens))
                }
                None => std::sync::Arc::new(crate::api::RestClient::new(std::sync::Arc::new(
                    crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()),
                ))),
            },
            std::sync::Arc::clone(&store),
            std::sync::Arc::new(crate::policies::PolicyStore::new(&dir)),
            modules,
            std::sync::Arc::new(crate::stickers::Collector::new(std::sync::Arc::clone(&store), dir.to_str().unwrap())),
            std::sync::Arc::new(crate::chat::memory::MemoryService::new(std::sync::Arc::clone(&store))),
            std::sync::Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
            std::sync::Arc::new(crate::bilibili::BiliClient::new()),
            std::sync::Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ))
    }

    #[tokio::test]
    async fn state_endpoint_returns_all_fields() {
        let state = test_state().await;
        state.stats.set(|s| {
            s.phase = GatewayPhase::NotConfigured;
            s.events_received = 5;
            s.messages_sent = 2;
        });
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let body: serde_json::Value = reqwest::get(format!("http://{addr}/api/state")).await.unwrap().json().await.unwrap();
        assert_eq!(body["gateway"], "not_configured");
        assert_eq!(body["events_received"], 5);
        assert_eq!(body["messages_sent"], 2);
        assert_eq!(body["sessions"], 0);
        assert_eq!(body["access"], "unbound");
        assert_eq!(body["llm"], "ok");
        assert_eq!(body["master_enabled"], false);
        assert_eq!(body["trial_mode"], true);
        assert_eq!(body["needs_restart"], false);
    }

    #[tokio::test]
    async fn get_config_hides_secrets() {
        let state = test_state().await;
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let body: serde_json::Value = reqwest::get(format!("http://{addr}/api/config")).await.unwrap().json().await.unwrap();
        // 脱敏：只有 has_* 布尔，绝无明文
        assert_eq!(body["app_id"], "APP1");
        assert_eq!(body["has_app_secret"], true);
        assert_eq!(body["has_llm_api_key"], true);
        assert_eq!(body["llm_model"], "M1");
        let raw = body.to_string();
        assert!(!raw.contains("SEC1"), "响应不得含 app_secret 明文: {raw}");
        assert!(!raw.contains("KEY1"), "响应不得含 llm_api_key 明文: {raw}");
        assert!(body.get("app_secret").is_none());
        assert!(body.get("llm_api_key").is_none());
    }

    #[tokio::test]
    async fn put_config_updates_and_hot_applies() {
        let state = test_state().await;
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        // owner_openid 空串 = 清空（合法）；布尔写入
        let r: serde_json::Value = reqwest::Client::new()
            .put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "owner_openid": "OWNER1", "master_enabled": true, "trial_mode": false }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["owner_openid"], "OWNER1");
        assert_eq!(r["master_enabled"], true);
        assert_eq!(r["trial_mode"], false);
        assert_eq!(state.master_enabled(), true);
        assert_eq!(state.access.read().await.owner_openid.as_deref(), Some("OWNER1"));

        // 回读一致
        let r: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(r["owner_openid"], "OWNER1");
        assert_eq!(r["master_enabled"], true);

        // secret 空串 → 400
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "app_secret": "" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);

        // secret 非空 → 写入 + needs_restart
        let r: serde_json::Value = reqwest::Client::new()
            .put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "app_secret": "NEWSEC" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["has_app_secret"], true);
        assert_eq!(state.needs_restart(), true);
        // GET 不回显
        let raw = serde_json::to_string(&r).unwrap();
        assert!(!raw.contains("NEWSEC"));
    }

    #[tokio::test]
    async fn access_log_endpoint() {
        let state = test_state().await;
        // 直接 push 55 条验证 50 封顶
        for i in 0..55 {
            state.push_access_log(AccessLogEntry {
                t: "t".into(),
                decision: "deny".into(),
                chat_id: format!("c2c:U{i}"),
                sender: format!("U{i}"),
                reason: "不在私聊白名单".into(),
            }).await;
        }
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let body: serde_json::Value = reqwest::get(format!("http://{addr}/api/access/log")).await.unwrap().json().await.unwrap();
        let entries = body["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 50);
        // 新在前
        assert_eq!(entries[0]["sender"], "U54");
        assert_eq!(entries[49]["sender"], "U5");
    }

    #[tokio::test]
    async fn chatlog_dates_and_query() {
        let state = test_state().await;
        let dir = PathBuf::from(&state.cfg.read().await.data_dir).join("chatlog");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2026-11-19.jsonl"), "{\"t\":\"t1\",\"text\":\"a\"}\n{\"t\":\"t2\",\"text\":\"b\"}\n坏行\n").unwrap();
        std::fs::write(dir.join("2026-11-18.jsonl"), "{\"t\":\"t3\",\"text\":\"c\"}\n").unwrap();
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog/dates")).await.unwrap().json().await.unwrap();
        assert_eq!(body["dates"], serde_json::json!(["2026-11-19", "2026-11-18"]));

        // 正常读取：坏行跳过、最后 N 条（total 只计合法行）
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog?date=2026-11-19&limit=1")).await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 2);
        assert_eq!(body["rows"].as_array().unwrap().len(), 1);
        assert_eq!(body["rows"][0]["text"], "b");

        // 非法 date → 400
        let resp = reqwest::get(format!("{base}/api/chatlog?date=../etc")).await.unwrap();
        assert_eq!(resp.status(), 400);
        // 未知日期 → 404
        let resp = reqwest::get(format!("{base}/api/chatlog?date=2020-01-01")).await.unwrap();
        assert_eq!(resp.status(), 404);
    }

    #[tokio::test]
    async fn persona_endpoints_roundtrip_and_limit() {
        let state = test_state().await;
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        // seeding 后 GET 回默认内容
        let body: serde_json::Value = reqwest::get(format!("{base}/api/persona")).await.unwrap().json().await.unwrap();
        assert_eq!(body["content"], crate::policies::DEFAULT_PERSONA);

        // PUT 超长 → 400
        let long = "x".repeat(32769);
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/persona"))
            .json(&serde_json::json!({ "content": long }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);

        // PUT 合法 → 200 且 GET 回读一致
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/persona"))
            .json(&serde_json::json!({ "content": "自定义人格" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/persona")).await.unwrap().json().await.unwrap();
        assert_eq!(body["content"], "自定义人格");
    }

    #[tokio::test]
    async fn cleaning_endpoints_validate() {
        let state = test_state().await;
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        // seeding 后 GET 回默认
        let body: serde_json::Value = reqwest::get(format!("{base}/api/policy/cleaning")).await.unwrap().json().await.unwrap();
        assert_eq!(body["content"], crate::policies::DEFAULT_CLEANING);

        // 非法 JSON → 400
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/policy/cleaning"))
            .json(&serde_json::json!({ "content": "not-json" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);

        // 非法正则 → 400
        let bad_json = serde_json::json!({
            "leak_guard": true,
            "replacements": [{ "from": "( unclosed", "to": "t", "regex": true }]
        }).to_string();
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/policy/cleaning"))
            .json(&serde_json::json!({ "content": bad_json }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);

        // 合法 → 200 且文件已写（GET 回读一致）
        let valid = r#"{"leak_guard":true,"replacements":[{"from":"咕","to":"呱","regex":false}]}"#;
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/policy/cleaning"))
            .json(&serde_json::json!({ "content": valid }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/policy/cleaning")).await.unwrap().json().await.unwrap();
        assert_eq!(body["content"], valid);
    }

    #[tokio::test]
    async fn boundary_endpoints_roundtrip_and_limit() {
        let state = test_state().await;
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        let body: serde_json::Value = reqwest::get(format!("{base}/api/policy/boundary")).await.unwrap().json().await.unwrap();
        assert_eq!(body["content"], crate::policies::DEFAULT_BOUNDARY);

        let long = "x".repeat(16385);
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/policy/boundary"))
            .json(&serde_json::json!({ "content": long }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);

        let resp = reqwest::Client::new()
            .put(format!("{base}/api/policy/boundary"))
            .json(&serde_json::json!({ "content": "自定义边界" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/policy/boundary")).await.unwrap().json().await.unwrap();
        assert_eq!(body["content"], "自定义边界");
    }

    #[tokio::test]
    async fn stickers_endpoints_roundtrip_and_traversal_guard() {
        let state = test_state().await;
        // 预置一张表情（走 repo + 落盘）
        let hash = "a".repeat(64);
        state.store.sticker_insert(&hash, "png", 10, "c2c:U1", "U1", 1);
        let data_dir = state.cfg.read().await.data_dir.clone();
        let sdir = std::path::Path::new(&data_dir).join("stickers");
        std::fs::create_dir_all(&sdir).unwrap();
        std::fs::write(sdir.join(format!("{hash}.png")), b"img").unwrap();

        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        // list
        let body: serde_json::Value = reqwest::get(format!("{base}/api/stickers")).await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 1);
        assert_eq!(body["items"][0]["content_hash"], hash);
        // raw
        let resp = reqwest::get(format!("{base}/api/stickers/{hash}/raw")).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(resp.headers()["content-type"], "image/png");
        // hash 非法 → 400
        let resp = reqwest::get(format!("{base}/api/stickers/NOTAHASH/raw")).await.unwrap();
        assert_eq!(resp.status(), 400);
        // delete
        let resp = reqwest::Client::new()
            .delete(format!("{base}/api/stickers/{hash}"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(state.store.sticker_count(), 0);
        assert!(!sdir.join(format!("{hash}.png")).exists());
    }

    #[test]
    fn date_validation() {
        assert!(is_valid_date("2026-11-19"));
        assert!(!is_valid_date("2026-11-32"));
        assert!(!is_valid_date("2026-13-01"));
        assert!(!is_valid_date("20261119"));
        assert!(!is_valid_date("../etc/passwd"));
        assert!(!is_valid_date(""));
    }

    /// 主动消息 mock 发送端：可编程返回（成功 / 400 code=40073001 / 500），记录收到的 body。
    async fn spawn_proactive_mock(mode: &str) -> (String, Arc<std::sync::Mutex<Vec<serde_json::Value>>>) {
        use axum::routing::post;
        let mode = mode.to_string();
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = Arc::clone(&seen);
        let app = Router::new().route(
            "/v2/{kind}/{openid}/messages",
            post(move |_path: axum::extract::Path<std::collections::HashMap<String, String>>,
                       Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                let mode = mode.clone();
                async move {
                    seen.lock().unwrap().push(body);
                    match mode.as_str() {
                        "quota" => (
                            axum::http::StatusCode::BAD_REQUEST,
                            Json(serde_json::json!({ "code": 40073001, "message": "frequency limit" })),
                        ),
                        "err500" => (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            Json(serde_json::json!({ "code": 500, "message": "boom" })),
                        ),
                        _ => (axum::http::StatusCode::OK, Json(serde_json::json!({ "id": "x" }))),
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    /// 启动 router 并返回 base 地址。
    async fn serve(state: Arc<AppState>) -> String {
        let app = router(state, PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    const VALID_C2C: &str = "c2c:013386213FAF6A9A";

    #[tokio::test]
    async fn proactive_quota_counts_semantics() {
        // quota GET：仅 sent/rejected_quota 计入
        let state = test_state().await;
        state.store.proactive_insert(VALID_C2C, "a", "sent", crate::chat::memory::now_secs());
        state.store.proactive_insert(VALID_C2C, "b", "rejected_quota", crate::chat::memory::now_secs());
        state.store.proactive_insert(VALID_C2C, "c", "failed", crate::chat::memory::now_secs());
        state.store.proactive_insert(VALID_C2C, "d", "trial", crate::chat::memory::now_secs());
        let base = serve(Arc::clone(&state)).await;
        let body: serde_json::Value = reqwest::get(format!("{base}/api/proactive/quota?chat_id={VALID_C2C}"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["used"], 2, "sent+rejected_quota 计 2");
        assert_eq!(body["limit"], 4);
        assert_eq!(body["remaining"], 2);
        assert_eq!(body["exhausted"], false);
        assert_eq!(body["month"].as_str().unwrap().len(), 7, "month 应为 YYYY-MM");
        // chat_id 非法 → 400
        let resp = reqwest::get(format!("{base}/api/proactive/quota?chat_id=bad")).await.unwrap();
        assert_eq!(resp.status(), 400);
    }

    #[tokio::test]
    async fn proactive_post_validation_paths() {
        // 校验 400 三路径：chat_id 非法 / content 空 / content 超长 / master off
        let state = test_state().await;
        state.master.store(true, std::sync::atomic::Ordering::SeqCst);
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // chat_id 非法
        let r = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":"nope","content":"hi"})).send().await.unwrap();
        assert_eq!(r.status(), 400);
        assert!(r.text().await.unwrap().contains("chat_id 格式不合法"));
        // content 空
        let r = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"  "})).send().await.unwrap();
        assert_eq!(r.status(), 400);
        // content 超长（501 字）
        let long = "字".repeat(501);
        let r = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":long})).send().await.unwrap();
        assert_eq!(r.status(), 400);
        // master off
        state.master.store(false, std::sync::atomic::Ordering::SeqCst);
        let r = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"hi"})).send().await.unwrap();
        assert_eq!(r.status(), 400);
        assert!(r.text().await.unwrap().contains("总开关关闭"));
        // master off 不落日志
        assert_eq!(state.store.proactive_list(10, 0).0, 0);
    }

    #[tokio::test]
    async fn proactive_post_trial_path() {
        // trial on：0 发送请求 + log 有 trial 行 + 不计配额
        let (send_base, seen) = spawn_proactive_mock("ok").await;
        let state = test_state_with_base(Some(&send_base)).await;
        state.master.store(true, std::sync::atomic::Ordering::SeqCst);
        state.trial.store(true, std::sync::atomic::Ordering::SeqCst);
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        let r: serde_json::Value = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"试试"})).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["trial"], true);
        assert_eq!(seen.lock().unwrap().len(), 0, "试运行不应真实发送");
        let (total, items) = state.store.proactive_list(10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].status, "trial");
        // quota 不变（trial 不计入）
        let q: serde_json::Value = reqwest::get(format!("{base}/api/proactive/quota?chat_id={VALID_C2C}"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(q["used"], 0);
    }

    #[tokio::test]
    async fn proactive_post_success_path() {
        // 成功：mock body 无 msg_id/msg_seq 键 + log sent + remaining 递减
        let (send_base, seen) = spawn_proactive_mock("ok").await;
        let state = test_state_with_base(Some(&send_base)).await;
        state.master.store(true, std::sync::atomic::Ordering::SeqCst);
        state.trial.store(false, std::sync::atomic::Ordering::SeqCst);
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        let r1: serde_json::Value = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"第一条"})).send().await.unwrap().json().await.unwrap();
        assert_eq!(r1["ok"], true);
        assert_eq!(r1["remaining"], 3);
        let r2: serde_json::Value = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"第二条"})).send().await.unwrap().json().await.unwrap();
        assert_eq!(r2["remaining"], 2);
        // mock body 断言：无 msg_id/msg_seq（序列化串中也不得出现）
        let sends = seen.lock().unwrap();
        assert_eq!(sends.len(), 2);
        for b in sends.iter() {
            assert!(b.get("msg_id").is_none(), "不得含 msg_id 键: {b}");
            assert!(b.get("msg_seq").is_none(), "不得含 msg_seq 键: {b}");
            let raw = serde_json::to_string(b).unwrap();
            assert!(!raw.contains("msg_id") && !raw.contains("msg_seq"), "序列化串不得出现: {raw}");
            assert_eq!(b["msg_type"], 0);
        }
        // log sent
        let (total, items) = state.store.proactive_list(10, 0);
        assert_eq!(total, 2);
        assert_eq!(items[0].status, "sent");
        assert_eq!(items[0].content, "第二条");
    }

    #[tokio::test]
    async fn proactive_post_quota_rejected_path() {
        // 40073001：insert rejected_quota（计入额度）→ 计满 4 后本地配额 400
        let (send_base, _seen) = spawn_proactive_mock("quota").await;
        let state = test_state_with_base(Some(&send_base)).await;
        state.master.store(true, std::sync::atomic::Ordering::SeqCst);
        state.trial.store(false, std::sync::atomic::Ordering::SeqCst);
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        let r: serde_json::Value = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"超限测试"})).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("40073001"));
        let (total, items) = state.store.proactive_list(10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].status, "rejected_quota");
        // 再发 3 次（仍被官方拒）→ 4 条 rejected_quota 计满
        for _ in 0..3 {
            let _r: serde_json::Value = client.post(format!("{base}/api/proactive"))
                .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"再来"})).send().await.unwrap().json().await.unwrap();
        }
        let used = state.store.proactive_count(VALID_C2C, 0, i64::MAX);
        assert_eq!(used, 4, "4 次 rejected_quota 应计满");
        // 第 5 次：本地配额 400（不再触网）
        let r = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"第五条"})).send().await.unwrap();
        assert_eq!(r.status(), 400, "配额满应本地 400");
        let t = r.text().await.unwrap();
        assert!(t.contains("本月额度已用完"), "{t}");
    }

    #[tokio::test]
    async fn proactive_post_generic_failure_path() {
        // 普通 500 → failed（不计入配额）
        let (send_base, _seen) = spawn_proactive_mock("err500").await;
        let state = test_state_with_base(Some(&send_base)).await;
        state.master.store(true, std::sync::atomic::Ordering::SeqCst);
        state.trial.store(false, std::sync::atomic::Ordering::SeqCst);
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        let r: serde_json::Value = client.post(format!("{base}/api/proactive"))
            .json(&serde_json::json!({"chat_id":VALID_C2C,"content":"会失败"})).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], false);
        assert!(!r["error"].as_str().unwrap().is_empty());
        let (total, items) = state.store.proactive_list(10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].status, "failed");
        // quota 不计 failed
        let q: serde_json::Value = reqwest::get(format!("{base}/api/proactive/quota?chat_id={VALID_C2C}"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(q["used"], 0);
    }

    #[tokio::test]
    async fn proactive_log_endpoint_paging() {
        let state = test_state().await;
        for i in 0..7 {
            state.store.proactive_insert(VALID_C2C, &format!("m{i}"), "sent", 100 + i);
        }
        let base = serve(state).await;
        let body: serde_json::Value = reqwest::get(format!("{base}/api/proactive/log?limit=3&offset=0"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 7);
        assert_eq!(body["items"].as_array().unwrap().len(), 3);
        assert_eq!(body["items"][0]["content"], "m6", "新在前");
    }

    #[tokio::test]
    async fn persons_endpoints_filter_delete() {
        // persons GET：user 精确过滤 + q 搜索 + 分页；DELETE 生效
        let state = test_state().await;
        state.store.person_insert("喜欢虾", "U1", 1.0, 1);
        state.store.person_insert("自称大肥鱼", "U1", 1.0, 2);
        state.store.person_insert("别人家的", "U2", 1.0, 3);
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // user 过滤
        let body: serde_json::Value = reqwest::get(format!("{base}/api/persons?user=U1"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 2);
        assert!(body["items"].as_array().unwrap().iter().all(|x| x["user_openid"] == "U1"));
        // q 搜索
        let body: serde_json::Value = reqwest::get(format!("{base}/api/persons?q=%E5%A4%A7%E8%82%A5%E9%B1%BC"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 1);
        assert_eq!(body["items"][0]["content"], "自称大肥鱼");
        // 分页
        let body: serde_json::Value = reqwest::get(format!("{base}/api/persons?limit=2&offset=0"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 3);
        assert_eq!(body["items"].as_array().unwrap().len(), 2);
        // 删除
        let id = body["items"][0]["id"].as_i64().unwrap();
        let r: serde_json::Value = client.delete(format!("{base}/api/person/{id}"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/persons"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 2);
    }
}
