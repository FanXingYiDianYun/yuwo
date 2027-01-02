//! axum 路由：/api/state、/api/config（读写）、/api/llm/test、/api/access/log、/api/chatlog*、静态托管。

use crate::state::AppState;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use axum::response::IntoResponse;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use std::path::PathBuf;

/// RES 轮（模式 A 单二进制）：--features embed-web 时把 web/dist 编译期嵌入二进制，
/// 运行时零外部静态文件。默认（无 feature）本模块不存在，走既有磁盘托管（模式 B）。
/// folder 相对 crate 根（server/）解析：../web/dist = yuwo/web/dist。
/// 注：任务书原述 `$CARGO_MANIFEST_DIR` 前缀经 rust-embed 8.14 实测不被支持（占位符当字面目录名，
/// 拼出 server/$CARGO_MANIFEST_DIR/../web/dist 不存在），改用 rust-embed 官方"相对 crate 根"语义。
#[cfg(feature = "embed-web")]
#[derive(rust_embed::RustEmbed)]
#[folder = "../web/dist"]
struct WebAssets;

/// 嵌入资产 Content-Type 映射（扩展名 → mime；未识别默认 application/octet-stream）。
#[cfg(feature = "embed-web")]
fn embed_content_type(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("");
    match ext.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "json" => "application/json",
        "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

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
    pub group_admin_enabled: bool,
    pub forbidden_words: String,
    pub group_punish_mode: String,
    pub mute_duration_secs: i64,
    pub mute_cooldown_secs: i64,
    pub quiet_enabled: bool,
    pub quiet_start: String,
    pub quiet_end: String,
    pub sticker_catalog_enabled: bool,
    pub sticker_autolabel_enabled: bool,
    pub sticker_catalog_probability: i64,
    pub sticker_label_retry_forever: bool,
    pub llm_stream_enabled: bool,
    pub chat_voice_probability: i64,
    pub tts_style_default: String,
    /// Y 轮：bash 安全壳（bush）工具总开关。
    pub bush_enabled: bool,
    /// Y 轮：允许使用 bash 工具的成员 openid（逗号分隔；空 = 仅 owner）。
    pub bush_allowed_users: String,
    /// Y 轮：Order 应用工具（draw/sing/meme）总开关。
    pub order_tools_enabled: bool,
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
    #[serde(default)]
    pub group_admin_enabled: Option<bool>,
    #[serde(default)]
    pub forbidden_words: Option<String>,
    #[serde(default)]
    pub group_punish_mode: Option<String>,
    #[serde(default)]
    pub mute_duration_secs: Option<i64>,
    #[serde(default)]
    pub mute_cooldown_secs: Option<i64>,
    #[serde(default)]
    pub quiet_enabled: Option<bool>,
    #[serde(default)]
    pub quiet_start: Option<String>,
    #[serde(default)]
    pub quiet_end: Option<String>,
    #[serde(default)]
    pub sticker_catalog_enabled: Option<bool>,
    #[serde(default)]
    pub sticker_autolabel_enabled: Option<bool>,
    #[serde(default)]
    pub sticker_catalog_probability: Option<i64>,
    #[serde(default)]
    pub sticker_label_retry_forever: Option<bool>,
    #[serde(default)]
    pub llm_stream_enabled: Option<bool>,
    #[serde(default)]
    pub chat_voice_probability: Option<i64>,
    #[serde(default)]
    pub tts_style_default: Option<String>,
    #[serde(default)]
    pub bush_enabled: Option<bool>,
    #[serde(default)]
    pub bush_allowed_users: Option<String>,
    #[serde(default)]
    pub order_tools_enabled: Option<bool>,
}

/// 静态目录锚定（UI-3m A2 §2.6）：磁盘版**只**读「可执行文件所在目录/web/dist」（发行包布局：
/// 可执行文件与 web/dist 同级）。无 env 选择项（原 YUWO_WEB_DIR 已移除，见 UI-3m 报告 §1.1/§2.6
/// 被移除变量清单）、无 exe 上溯、无 cwd 兜底——缺失由 main 在启动阶段判定并打印明确路径（启动失败）。
/// 内置版（--features embed-web）不使用本函数，读编译期内嵌的 WebAssets（§2.7）。
/// 返回 Option：current_exe 取不到（极罕见）时 = None，main 据此报明确路径并退出。
pub fn resolve_web_dir() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    Some(dir.join("web").join("dist"))
}

#[cfg(test)]
mod web_dir_tests {
    use super::*;

    #[test]
    fn exe_dir_web_dist() {
        // 磁盘版唯一来源：current_exe 所在目录/web/dist（发行包布局）
        let d = resolve_web_dir().expect("测试环境 current_exe 必可得");
        let exe = std::env::current_exe().unwrap();
        let exe_dir = exe.parent().unwrap();
        assert_eq!(d, exe_dir.join("web").join("dist"), "只认 exe 同目录 web/dist，无 env/上溯/cwd");
    }

    #[test]
    fn no_cwd_fallback() {
        // 反证：解析结果不再是 cwd 相对 "web/dist"（测试进程 exe 在 target/ 下）
        let d = resolve_web_dir().unwrap();
        assert!(d.to_string_lossy().contains("target"), "exe 同目录应含 target/：{}", d.display());
        assert_ne!(d, PathBuf::from("web/dist"), "不再是 cwd 相对兜底");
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
        .route("/api/stickers/delete_batch", axum::routing::post(stickers_delete_batch))
        .route("/api/stickers/export", get(stickers_export))
        .route("/api/stickers/import", axum::routing::post(stickers_import))
        // U 轮：打标队列（同步 describe_missing 移除——T-c1）；{hash}/describe 同步端点保留（API 锚点，UI 走队列）
        .route("/api/stickers/label_queue", axum::routing::post(sticker_label_queue_post).get(sticker_label_queue_get))
        .route("/api/stickers/label_queue/retry_failed", axum::routing::post(sticker_label_retry_failed))
        .route("/api/stickers/label_queue/{id}", axum::routing::delete(sticker_label_queue_delete))
        .route("/api/stickers/label_prompt", get(get_label_prompt).put(put_label_prompt))
        // UI3p B6 §12.2：GIF 动图打标模式（compose 默认 3 帧拼图 / first 仅首帧 / skip 旧跳过语义）
        .route("/api/stickers/gif_mode", get(get_gif_mode).put(put_gif_mode))
        .route("/api/stickers/{hash}/description", axum::routing::put(sticker_put_description))
        .route("/api/stickers/{hash}/describe", axum::routing::post(sticker_describe))
        .route("/api/memories", get(list_memories).post(add_memory))
        .route("/api/memory/{id}", axum::routing::delete(delete_memory))
        // UI-3f §4：记忆编辑（PUT 写回 content + 自动加 dream 保护；GET/DELETE 保护名单）
        .route("/api/memory/item", axum::routing::put(update_memory_item))
        .route("/api/memory/protect", get(get_memory_protect).post(post_memory_protect))
        .route("/api/memory/protect/{id}", axum::routing::delete(delete_memory_protect))
        // UI-3e C1：会话别名（GET 并集；PUT/DELETE 别名，KV raw 家族）
        .route("/api/chats", get(list_chats))
        .route("/api/chats/alias", axum::routing::put(put_chat_alias).delete(delete_chat_alias))
        .route("/api/mood", get(get_mood).put(put_mood))
        .route("/api/mood/reset", post(reset_mood))
        .route("/api/mood/history", get(mood_history))
        .route("/api/voice/test", post(voice_test))
        .route("/api/proactive", post(send_proactive_msg))
        .route("/api/proactive/quota", get(proactive_quota))
        .route("/api/proactive/log", get(proactive_log))
        .route("/api/persons", get(list_persons))
        .route("/api/image/test", post(image_test))
        .route("/api/providers", get(list_providers).post(save_providers))
        .route("/api/providers/bindings", get(get_bindings).put(put_bindings))
        .route("/api/providers/export", get(export_providers))
        .route("/api/providers/import", post(import_providers))
        .route("/api/providers/{id}/test", post(test_provider))
        .route("/api/tools/bush", get(list_bush).post(add_bush))
        .route("/api/tools/bush/{id}", axum::routing::delete(delete_bush))
        .route("/api/tools/log", get(tool_log))
        // UI3o B2：人格多实例（数据根物理隔离；切换 = 写激活指针 + 既有重启端点生效，§8.3）
        .route("/api/personas", get(list_personas).post(create_persona))
        .route("/api/personas/{id}/activate", put(activate_persona))
        .route("/api/personas/{id}", axum::routing::delete(delete_persona))
        // UI3n B3：sudo 完全授权模式（高危；§9 设计——内存开关 + 加密落盘密码 + 确认口令 + 完整审计）
        .route("/api/sudo", get(get_sudo).put(put_sudo))
        // BI 轮：B 站凭据托管与健康检查（脱敏；GET 永不回显 cookie）
        .route("/api/bili/credential", get(get_bili_credential).put(put_bili_credential))
        .route("/api/bili/credential/check", post(check_bili_credential))
        // UI3q B5（§11）：B 站写操作（开关/限额/风控停写/审计）
        .route("/api/bili/write", get(get_bili_write).put(put_bili_write))
        .route("/api/bili/write/log", get(get_bili_write_log))
        .route("/api/keywords", get(list_keywords).post(add_keyword))
        // 工具总线（Y 轮）API：bash 白名单 CRUD + 工具审计日志（handler 定义见下方 tools 区）
        .route("/api/keywords/{id}/enabled", put(keyword_enabled))
        .route("/api/keywords/{id}", axum::routing::delete(delete_keyword))
        .route("/api/violations", get(list_violations))
        .route("/api/person/{id}", axum::routing::delete(delete_person))
        .route("/api/templates", get(list_templates))
        .route("/api/templates", axum::routing::put(put_template))
        // UI3p B4 §10.2：预设文案一键生成（SSE 逐条草稿；草稿存 tpl_draft.* 不覆盖 tpl.*）
        .route("/api/texts/generate", axum::routing::post(texts_generate))
        .route("/api/texts/drafts", get(list_text_drafts))
        .route("/api/texts/drafts/{key}", axum::routing::delete(delete_text_draft))
        // Z 轮：AI 娘人设系统（Schema/编译器/预设/重生成）
        .route("/api/persona_profile", get(get_persona_profile).put(put_persona_profile))
        .route("/api/persona_profile/preview", axum::routing::post(persona_profile_preview))
        .route("/api/persona_profile/apply", axum::routing::post(persona_profile_apply))
        .route("/api/persona_profile/regenerate", axum::routing::post(persona_profile_regenerate))
        // UI-2 轮：故事卡路线（单次 LLM 生成人格卡草稿，caller=regenerate，确认制不落盘）
        .route("/api/persona_profile/story", axum::routing::post(persona_profile_story))
        .route("/api/persona_presets", get(get_persona_presets))
        .route("/api/persona_presets/{id}", axum::routing::post(load_persona_preset))
        // UI-2 轮：星图共现图谱（零 token 纯读）
        .route("/api/memory/graph", get(memory_graph))
        // UI-2 轮：记忆提取作用域开关（kv raw 家族；"" = 全部已授权会话 | "owner_only" = 仅主人）
        .route("/api/memory/extract_scope", get(get_extract_scope).put(put_extract_scope))
        // AA 轮：记忆整理（做梦）手动触发 / 梦日志 / 状态
        .route("/api/memory/dream", axum::routing::post(dream_run))
        .route("/api/memory/dream/log", get(dream_log))
        .route("/api/memory/dream/status", get(dream_status))
        // UI-1 轮：Token 记账聚合 / 资源指标 / 日志文件端点族 / 调试对话台
        .route("/api/tokens/summary", get(tokens_summary))
        .route("/api/tokens/recent", get(tokens_recent))
        .route("/api/metrics", get(metrics_handler))
        .route("/api/logs/dates", get(logs_dates))
        .route("/api/logs", get(logs_query))
        .route("/api/logs/download", get(logs_download))
        .route("/api/logs/dir", get(get_logs_dir).put(put_logs_dir))
        .route("/api/debug/chat", post(debug_chat))
        // UI3k §3.3：关于抽屉版本信息端点（追加至链尾，不动既有行）
        .route("/api/version", get(version_handler))
        // UI3k §4：监听配置（kv listen_cfg 优先级三态）与重启（先确认接管再退出，失败保护）
        .route("/api/settings/listen", get(get_listen).put(put_listen))
        .route("/api/system/restart", post(system_restart))
        // 表情导入 base64 内联（单项 ≤5MB → 体 ≈6.7MB）超出 axum 默认 2MB；抬至 32MB（axum 内置，无新依赖）。
        // 其余端点 body 极小，抬上限无副作用；handler 内仍有逐项 5MB / 500 项校验兜底。
        .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024))
        .with_state(state);

    let static_router = {
        #[cfg(feature = "embed-web")]
        {
            // 模式 A：编译期嵌入 web/dist（rust-embed），运行时不碰文件系统（web_dist 参数不使用）。
            let _ = &web_dist;
            Router::new().fallback(embed_fallback)
        }
        #[cfg(not(feature = "embed-web"))]
        if web_dist.exists() {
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
        }
    };

    api.merge(static_router)
}

/// 嵌入模式（模式 A）fallback handler：
/// 路径规整（剥 query、规范化防 .. 穿越）→ WebAssets::get → 命中按扩展名 Content-Type；
/// SPA 兜底：未命中且"像前端路由"（非 /assets 深路径且无明确文件扩展）→ 回 index.html；
/// 仍 None → 404。index.html 加 Cache-Control: no-cache，其余资产不加（v1 从简）。
#[cfg(feature = "embed-web")]
async fn embed_fallback(req: axum::extract::Request) -> axum::response::Response {
    use axum::body::Body;
    use axum::http::{header, Response, StatusCode};

    let uri = req.uri();
    // 规范化：剥 query 已含于 path()（path 不含 query）；防 .. 穿越（嵌入键集白名单天然免疫，仍做收敛）
    let path = normalize_embed_path(uri.path());

    // 优先精确命中嵌入资产
    if let Some(bytes) = WebAssets::get(&path) {
        let ct = embed_content_type(&path);
        let mut resp = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, ct)
            .body(Body::from(bytes.data.to_vec()))
            .expect("嵌入响应构造");
        if path == "index.html" {
            resp.headers_mut()
                .insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
        }
        return resp;
    }

    // SPA 兜底：非 /assets 深路径且路径无扩展名（前端路由）→ index.html；其余未命中 → 404
    let is_asset_path = path.starts_with("assets/") || path.starts_with("/assets/");
    let has_ext = path.rsplit('/').next().unwrap_or("").contains('.');
    if !is_asset_path && !has_ext && let Some(index) = WebAssets::get("index.html") {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from(index.data.to_vec()))
            .expect("index.html 嵌入必然存在");
    }
    (StatusCode::NOT_FOUND, "嵌入资源缺失").into_response()
}

/// 嵌入路径规范化：统一前导斜杠、剥 query、收敛 ../ 与 . 段（防穿越；嵌入键为白名单，此为纵深防御）。
#[cfg(feature = "embed-web")]
fn normalize_embed_path(raw: &str) -> String {
    // 取 path 部分（若误带 query 则截断）
    let path = raw.split('?').next().unwrap_or(raw);
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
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
        group_admin_enabled: cfg.group_admin_enabled,
        forbidden_words: cfg.forbidden_words.clone(),
        group_punish_mode: cfg.group_punish_mode.clone(),
        mute_duration_secs: cfg.mute_duration_secs,
        mute_cooldown_secs: cfg.mute_cooldown_secs,
        quiet_enabled: cfg.quiet_enabled,
        quiet_start: cfg.quiet_start.clone(),
        quiet_end: cfg.quiet_end.clone(),
        sticker_catalog_enabled: cfg.sticker_catalog_enabled,
        sticker_autolabel_enabled: cfg.sticker_autolabel_enabled,
        sticker_catalog_probability: cfg.sticker_catalog_probability,
        sticker_label_retry_forever: cfg.sticker_label_retry_forever,
        llm_stream_enabled: cfg.llm_stream_enabled,
        chat_voice_probability: cfg.chat_voice_probability,
        tts_style_default: cfg.tts_style_default.clone(),
        bush_enabled: cfg.bush_enabled,
        bush_allowed_users: cfg.bush_allowed_users.clone(),
        order_tools_enabled: cfg.order_tools_enabled,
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
    if let Some(v) = patch.group_admin_enabled {
        next.group_admin_enabled = v;
    }
    if let Some(v) = &patch.forbidden_words {
        next.forbidden_words = v.trim().to_string();
    }
    // punish_mode 非 remind/mute → 回退 remind；非数字时长 → 回退默认（不 400）
    if let Some(v) = &patch.group_punish_mode {
        next.group_punish_mode = if v.trim() == "mute" { "mute".into() } else { "remind".into() };
    }
    if let Some(v) = patch.mute_duration_secs {
        next.mute_duration_secs = v.clamp(1, 2_592_000);
    }
    if let Some(v) = patch.mute_cooldown_secs {
        next.mute_cooldown_secs = v.clamp(0, 86_400);
    }
    // 安静时段：enabled 布尔直写；start/end 非法 HH:MM → 400（显式拒绝，防静默失效）
    if let Some(v) = patch.quiet_enabled {
        next.quiet_enabled = v;
    }
    if let Some(v) = &patch.quiet_start {
        if crate::chat::quiet::parse_hhmm(v.trim()).is_none() {
            return Err((
                axum::http::StatusCode::BAD_REQUEST,
                "quiet_start 需 HH:MM 格式".into(),
            ));
        }
        next.quiet_start = v.trim().to_string();
    }
    if let Some(v) = &patch.quiet_end {
        if crate::chat::quiet::parse_hhmm(v.trim()).is_none() {
            return Err((
                axum::http::StatusCode::BAD_REQUEST,
                "quiet_end 需 HH:MM 格式".into(),
            ));
        }
        next.quiet_end = v.trim().to_string();
    }
    // T 轮：表情包目录注入开关（布尔直写）
    if let Some(v) = patch.sticker_catalog_enabled {
        next.sticker_catalog_enabled = v;
    }
    // V 轮：三字段（布尔直写；概率 clamp 0..=100）
    if let Some(v) = patch.sticker_autolabel_enabled {
        next.sticker_autolabel_enabled = v;
    }
    if let Some(v) = patch.sticker_catalog_probability {
        next.sticker_catalog_probability = v.clamp(0, 100);
    }
    if let Some(v) = patch.sticker_label_retry_forever {
        next.sticker_label_retry_forever = v;
    }
    // W 轮：流式早发开关（布尔直写）
    if let Some(v) = patch.llm_stream_enabled {
        next.llm_stream_enabled = v;
    }
    // X 轮：聊天语音概率（clamp 0..=100；非数字由 serde 拒绝、None=不修改）
    if let Some(v) = patch.chat_voice_probability {
        next.chat_voice_probability = v.clamp(0, 100);
    }
    // X 轮：语音风格指令默认值（trim 直写；空串=无）
    if let Some(v) = patch.tts_style_default {
        next.tts_style_default = v.trim().to_string();
    }
    // Y 轮：工具总线三字段（trim 直写；开关透传）
    if let Some(v) = patch.bush_enabled {
        next.bush_enabled = v;
    }
    if let Some(v) = &patch.bush_allowed_users {
        next.bush_allowed_users = v.trim().to_string();
    }
    if let Some(v) = patch.order_tools_enabled {
        next.order_tools_enabled = v;
    }

    // 写 repo（secret 写入本地 SQLite，与 .env 同级风险，可接受）
    let repo_pairs: [(&str, String); 37] = [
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
        ("group_admin_enabled", next.group_admin_enabled.to_string()),
        ("forbidden_words", next.forbidden_words.clone()),
        ("group_punish_mode", next.group_punish_mode.clone()),
        ("mute_duration_secs", next.mute_duration_secs.to_string()),
        ("mute_cooldown_secs", next.mute_cooldown_secs.to_string()),
        ("quiet_enabled", next.quiet_enabled.to_string()),
        ("quiet_start", next.quiet_start.clone()),
        ("quiet_end", next.quiet_end.clone()),
        ("sticker_catalog_enabled", next.sticker_catalog_enabled.to_string()),
        ("sticker_autolabel_enabled", next.sticker_autolabel_enabled.to_string()),
        ("sticker_catalog_probability", next.sticker_catalog_probability.to_string()),
        ("sticker_label_retry_forever", next.sticker_label_retry_forever.to_string()),
        ("llm_stream_enabled", next.llm_stream_enabled.to_string()),
        ("chat_voice_probability", next.chat_voice_probability.to_string()),
        ("tts_style_default", next.tts_style_default.clone()),
        ("bush_enabled", next.bush_enabled.to_string()),
        ("bush_allowed_users", next.bush_allowed_users.clone()),
        ("order_tools_enabled", next.order_tools_enabled.to_string()),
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
    // X 轮：可选 "style"（1..=100 字）覆盖 tts_style_default 单次生效；均无 → 不带 instructions 键。
    let style = body["style"].as_str().unwrap_or("").trim();
    if style.chars().count() > 100 {
        return Json(serde_json::json!({ "ok": false, "error": "风格指令最长 100 字" }));
    }
    let instructions = if !style.is_empty() {
        style.to_string()
    } else {
        cfg.tts_style_default.trim().to_string()
    };
    // V 轮：面板测试即测实际路由（binding 空/builtin → Edge；第三方 → breezeblue）
    // X 轮：带风格指令（Builtin 忽略；breezeblue instructions；空 → 无键）
    match crate::chat::tts_route::synthesize_routed_styled(&state, text, &cfg.voice_rate, &instructions).await {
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
        // V 轮：TTS 供应商标注（breezeblue 等第三方；内置行由 canonical 补种）
        let supports_tts = it["supports_tts"].as_bool().unwrap_or(false);
        // 模型名列表：字符串数组（该供应商可用的模型，LLM 与生图模型都列在这里，绑定时报具体型号）
        let models: Vec<String> = it["models"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        if id.is_empty() || name.is_empty() {
            return Err((axum::http::StatusCode::BAD_REQUEST, "id/name 不能为空".into()));
        }
        if id == "builtin-edge-tts" {
            // 内置 TTS 供应商：不可删改。提交里出现时强制写回规范行（无则补种），名称/参数一律忽略
            let canonical = serde_json::json!({
                "id": "builtin-edge-tts",
                "name": "Edge TTS（内置）",
                "base_url": "",
                "api_key": "",
                "context_window": 0,
                "vision": false,
                "supports_image_gen": false,
                "supports_tts": true,
                "models": []
            });
            if !out.iter().any(|x| x["id"] == "builtin-edge-tts") {
                out.push(canonical);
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
            "supports_tts": supports_tts,
            "models": models,
        }));
    }
    // P-c1：提交完全省略 builtin 时也补齐规范行（内置供应商不可删的完整语义）
    if !out.iter().any(|x| x["id"] == "builtin-edge-tts") {
        out.push(serde_json::json!({
            "id": "builtin-edge-tts",
            "name": "Edge TTS（内置）",
            "base_url": "",
            "api_key": "",
            "context_window": 0,
            "vision": false,
            "supports_image_gen": false,
            "supports_tts": true,
            "models": []
        }));
    }
    state.store.providers_set(&out);
    // UI-3k §1：供应商整表保存后热重载 LLM 路线（reload_routes 单一来源）——
    // 已绑定供应商改 base/key/model、或供应商被删（绑定漂移 → apply_llm_binding 保持直连底）都不重启即生效。
    let prev = state.cfg.read().await.clone();
    state.reload_routes(&prev, &prev).await;
    Ok(Json(serde_json::json!({ "ok": true, "items": out.len() })))
}

/// GET /api/providers/bindings：各功能当前绑定的供应商 id。
async fn get_bindings(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    // V 轮：tts 空 kv 显示生效值 "builtin-edge-tts"（内置为默认路由）；tts_voice 返回原始值（空 = 用默认音色）
    let tts = state.store.get("providers.binding.tts").unwrap_or_default();
    Json(serde_json::json!({
        "llm": state.store.get("providers.binding.llm").unwrap_or_default(),
        "image": state.store.get("providers.binding.image").unwrap_or_default(),
        "tts": if tts.trim().is_empty() { "builtin-edge-tts".to_string() } else { tts },
        "vision": state.store.get("providers.binding.vision").unwrap_or_default(),
        "llm_model": state.store.get("providers.binding.llm_model").unwrap_or_default(),
        "image_model": state.store.get("providers.binding.image_model").unwrap_or_default(),
        "vision_model": state.store.get("providers.binding.vision_model").unwrap_or_default(),
        "tts_voice": state.store.get("providers.binding.tts_voice").unwrap_or_default(),
    }))
}

/// PUT /api/providers/bindings：绑定 llm/image/vision/tts 供应商。
async fn put_bindings(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let list = state.store.providers_get();
    let has = |id: &str| list.iter().any(|p| p["id"].as_str() == Some(id)) || id == "builtin-edge-tts";
    // llm/image/vision 供应商 id：非空校验存在；空串 = 解绑（清除 kv）
    for key in ["llm", "image", "vision"] {
        if let Some(id) = body[key].as_str() {
            let id = id.trim();
            if !id.is_empty() && !has(id) {
                return Err((axum::http::StatusCode::BAD_REQUEST, format!("绑定的供应商不存在: {id}")));
            }
            let _ = state.store.set(&format!("providers.binding.{key}"), id);
        }
    }
    // V 轮：tts 绑定（存在性校验同构：providers 中或 =="builtin-edge-tts"；空串 = 解绑回内置）。
    // tts 变更不触发 cfg 重建（路由每次现读 binding kv，binding 是唯一真相）。
    if let Some(id) = body["tts"].as_str() {
        let id = id.trim();
        let ok = id.is_empty()
            || id == "builtin-edge-tts"
            || list.iter().any(|p| p["id"].as_str() == Some(id) && p["supports_tts"].as_bool() == Some(true));
        if !ok {
            return Err((axum::http::StatusCode::BAD_REQUEST, format!("TTS 绑定的供应商不存在或未标注支持 TTS: {id}")));
        }
        let _ = state.store.set("providers.binding.tts", id);
    }
    // tts_voice：音色 id 自由文本（trim 落 kv；空 = 用默认音色 voc_22b2x26tw9sj，不做存在性校验）
    if let Some(v) = body["tts_voice"].as_str() {
        let _ = state.store.set("providers.binding.tts_voice", v.trim());
    }
    // 具体模型名：与绑定一并落 kv（面板"模型名"下拉的选中值）
    for key in ["llm_model", "image_model", "vision_model"] {
        if let Some(m) = body[key].as_str() {
            let _ = state.store.set(&format!("providers.binding.{key}"), m.trim());
        }
    }
    // 绑定即时生效（llm）：reload_routes 单一来源（UI-3k §1；apply_llm_binding + apply_config 重算 llm 客户端）。
    // image 绑定不写 cfg（运行时由 resolve_image_endpoint 每次按 binding kv 裁决；binding 是唯一真相）。
    // llm 解绑（空串）→ 以 effective() 为底重建（回落 env/上次保存值），binding 已清 → apply_llm_binding 不覆盖。
    let prev = state.cfg.read().await.clone();
    let base = if body["llm"].as_str().map(|s| s.trim().is_empty()).unwrap_or(false) {
        let env_cfg = crate::config::Config::from_env();
        crate::config::Config::effective(&state.store, &env_cfg)
    } else {
        prev.clone()
    };
    state.reload_routes(&base, &prev).await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// POST /api/providers/{id}/test：按供应商标注探测连通性（60s 超时，与聊天路径一致；单 id 单次）。
/// UI3l Q1：原 15s 对冷启模型（如 siliconflow Qwen3.5-4B 实测首字节 44~87s）必然误判超时，抬到 60s。
/// UI3n B7：可选 `?model=` 指定探针模型；优先级 = 显式 model > 该供应商绑定模型（llm/image/vision slot
/// 绑定且对应 binding model 非空）> models[0]；显式值任意字符串直传。响应回 `probe_model` 供前端展示实际探针。
#[derive(serde::Deserialize)]
struct ProviderTestQuery {
    model: Option<String>,
}

async fn test_provider(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<ProviderTestQuery>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Json<serde_json::Value> {
    let providers = state.store.providers_get();
    let Some(p) = providers.iter().find(|p| p["id"].as_str() == Some(&id)) else {
        return Json(serde_json::json!({ "ok": false, "error": "供应商不存在" }));
    };
    let base = p["base_url"].as_str().unwrap_or("").trim_end_matches('/').to_string();
    let key = p["api_key"].as_str().unwrap_or("").to_string();
    let models: Vec<String> = p["models"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let supports_image = p["supports_image_gen"].as_bool().unwrap_or(false);
    // 探针模型解析（B7）
    let explicit = q.model.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let mut probe = explicit.map(|s| s.to_string());
    if probe.is_none() {
        for (slot, mk) in [("llm", "llm_model"), ("image", "image_model"), ("vision", "vision_model")] {
            if state.store.get(&format!("providers.binding.{slot}")).as_deref() == Some(id.as_str()) {
                let bm = state.store.get(&format!("providers.binding.{mk}")).unwrap_or_default();
                if !bm.is_empty() {
                    probe = Some(bm);
                    break;
                }
            }
        }
    }
    if probe.is_none() {
        probe = models.first().cloned();
    }
    let started = std::time::Instant::now();
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("provider test client");
    if base.is_empty() {
        return Json(serde_json::json!({ "ok": false, "error": "base_url 为空（内置供应商无需测试）" }));
    }
    let result: Result<axum::http::StatusCode, reqwest::Error> = if supports_image {
        // images 探测（B7：探针模型；无探针则不带 model 字段）
        let mut body = serde_json::json!({ "prompt": "ping", "n": 1, "size": "1024x1024", "response_format": "url" });
        if let Some(m) = &probe {
            body["model"] = serde_json::Value::String(m.clone());
        }
        let mut req = http.post(format!("{base}/v1/images/generations")).json(&body);
        if !key.is_empty() {
            req = req.header("Authorization", format!("Bearer {key}"));
        }
        req.send().await.map(|r| r.status())
    } else if probe.is_some() || !models.is_empty() {
        // chat completions 探测（B7：探针模型；无模型供应商显式传 model 时也可探测 chat 端点）
        let m = probe.clone().or_else(|| models.first().cloned()).unwrap_or_default();
        let mut req = http
            .post(format!("{base}/v1/chat/completions"))
            .json(&serde_json::json!({
                "model": m,
                "messages": [{ "role": "user", "content": "ping" }],
                "stream": false,
            }));
        if !key.is_empty() {
            req = req.header("Authorization", format!("Bearer {key}"));
        }
        req.send().await.map(|r| r.status())
    } else if p["supports_tts"].as_bool().unwrap_or(false) {
        // V 轮：TTS 供应商探测（breezeblue 形态，T0 实测 GET /v1/voices 200）——鉴权头 xi-api-key（非 Bearer）
        let mut req = http.get(format!("{base}/v1/voices"));
        if !key.is_empty() {
            req = req.header("xi-api-key", key.as_str());
        }
        req.send().await.map(|r| r.status())
    } else {
        // 无标注：GET 根路径判可达
        http.get(&base).send().await.map(|r| r.status())
    };
    let latency = started.elapsed().as_millis() as u64;
    let probe_reported = probe.clone().unwrap_or_default();
    match result {
        Ok(st) if st.is_success() => Json(serde_json::json!({ "ok": true, "latency_ms": latency, "probe_model": probe_reported })),
        Ok(st) => {
            let brief = format!("HTTP {st}");
            Json(serde_json::json!({ "ok": false, "error": brief, "probe_model": probe_reported }))
        }
        Err(e) => {
            // UI-3j Z1 §1.5：DEBUG 级错误链（is_connect/is_timeout/is_request + source 链；不含凭据）
            let mut chain: Vec<String> = Vec::new();
            let mut src: Option<&dyn std::error::Error> = std::error::Error::source(&e);
            while let Some(err) = src {
                chain.push(err.to_string());
                if chain.len() >= 4 { break; }
                src = std::error::Error::source(err);
            }
            tracing::debug!(
                "供应商测试失败: url={base} 分类(connect={}, timeout={}, request={}) source链=[{}]",
                e.is_connect(),
                e.is_timeout(),
                e.is_request(),
                chain.join(" | ")
            );
            // UI3l Q1：区分「超时（模型排队/网关慢）」与「连接失败」，供前端错误文案分流（不泄凭据）
            Json(serde_json::json!({
                "ok": false,
                "error": e.to_string(),
                "timeout": e.is_timeout(),
                "connect": e.is_connect(),
                "probe_model": probe_reported,
            }))
        }
    }
}

/// GET /api/providers/export：下载 JSON 附件（含明文 api_key；本机自用迁移必需，严禁日志打印内容）。
async fn export_providers(State(state): State<std::sync::Arc<AppState>>) -> axum::response::Response {
    let list = state.store.providers_get();
    let body = serde_json::to_string_pretty(&serde_json::json!({ "items": list })).unwrap_or_default();
    (
        [
            (axum::http::header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "attachment; filename=\"yuwo-providers.json\"",
            ),
        ],
        body,
    )
        .into_response()
}

/// POST /api/providers/import：导入（复用 save_providers 校验逻辑覆盖写入）。
async fn import_providers(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    save_providers(State(state), Json(body)).await
}

/// GET /api/keywords?limit=&offset=：关键词规则列表。
async fn list_keywords(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).min(200);
    let offset = q.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let (total, items) = state.store.keyword_list(limit, offset);
    Json(serde_json::json!({ "total": total, "items": items }))
}

/// POST /api/keywords {"pattern"(1..=100),"reply"(1..=500)}：新增规则（chat_id=""）。
async fn add_keyword(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let pattern = body["pattern"].as_str().unwrap_or("").trim();
    let reply = body["reply"].as_str().unwrap_or("").trim();
    let pn = pattern.chars().count();
    let rn = reply.chars().count();
    if pn == 0 || pn > 100 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "pattern 需 1~100 字符".into()));
    }
    if rn == 0 || rn > 500 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "reply 需 1~500 字符".into()));
    }
    let id = state.store.keyword_insert("", pattern, reply, crate::chat::memory::now_secs());
    Ok(Json(serde_json::json!({ "ok": id > 0, "id": id })))
}

/// PUT /api/keywords/{id}/enabled {"enabled":bool}。
async fn keyword_enabled(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let on = body["enabled"].as_bool().unwrap_or(true);
    Json(serde_json::json!({ "ok": state.store.keyword_set_enabled(id, on) }))
}

/// DELETE /api/keywords/{id}。
async fn delete_keyword(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": state.store.keyword_delete(id) }))
}

// ---------- Y 轮：工具总线（bash 白名单 + 审计日志）API ----------

/// GET /api/tools/bush → 白名单条目列表。
async fn list_bush(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "items": state.store.bush_list() }))
}

/// POST /api/tools/bush {"tokens","note"}：deny_check 校验（元字符/特权名/引号/超 token 四类 → 400）后插入。
async fn add_bush(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let tokens = body["tokens"].as_str().unwrap_or("").trim();
    let note = body["note"].as_str().unwrap_or("").trim();
    // 保存侧校验（单一来源 = tools::deny_check；与执行侧双保险同源）
    if let Err(reason) = crate::chat::tools::deny_check(tokens) {
        return Err((axum::http::StatusCode::BAD_REQUEST, reason));
    }
    let id = state.store.bush_add(tokens, note, crate::chat::memory::now_secs());
    Ok(Json(serde_json::json!({ "ok": id > 0, "id": id })))
}

/// DELETE /api/tools/bush/{id}。
async fn delete_bush(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": state.store.bush_delete(id) }))
}

/// GET /api/tools/log?limit= → 最近工具审计日志。
async fn tool_log(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).min(500);
    Json(serde_json::json!({ "items": state.store.tool_list_recent(limit) }))
}

/// UI3o B2（§8.3/§8.4）：人格多实例端点（操作 env 层 base 下 personas/；数据根物理隔离）。
/// GET /api/personas → {active, base, items:[{id, active, has_db, modified}]}。
async fn list_personas(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let base = state.persona_base.as_str();
    if base.is_empty() {
        return Json(serde_json::json!({ "ok": false, "error": "人格目录未初始化（测试构建）" }));
    }
    let (active, items) = crate::persona::list(base);
    Json(serde_json::json!({ "active": active, "base": base, "items": items }))
}

/// POST /api/personas {id, mode:"fresh"|"fork", fork_from?} → 创建人格（不切激活；§8.1 C：fork = 整数据根复制）。
async fn create_persona(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let base = state.persona_base.as_str();
    if base.is_empty() {
        return Err((axum::http::StatusCode::INTERNAL_SERVER_ERROR, "人格目录未初始化".into()));
    }
    let id = body["id"].as_str().unwrap_or("").trim().to_string();
    let mode = body["mode"].as_str().unwrap_or("fresh");
    let fork_from = body["fork_from"].as_str().map(|s| s.trim().to_string());
    crate::persona::create(base, &id, mode, fork_from.as_deref())
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

/// PUT /api/personas/{id}/activate → 写激活指针；**切换生效 = 随后调 POST /api/system/restart**
/// （§8.3：既有重启端点先确认新进程存活再退旧进程；新进程按新指针重开数据根）。
/// 响应 ok=true + needs_restart=true；面板收到后引导用户确认重启。
async fn activate_persona(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let base = state.persona_base.as_str();
    if base.is_empty() {
        return Err((axum::http::StatusCode::INTERNAL_SERVER_ERROR, "人格目录未初始化".into()));
    }
    crate::persona::set_active(base, &id)
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e))?;
    tracing::warn!("激活人格已切换为 {id}（重启后生效）");
    Ok(Json(serde_json::json!({ "ok": true, "needs_restart": true, "active": id })))
}

/// DELETE /api/personas/{id} → 删整数据根（激活中的人格拒删，§8.4 数据根=备份单元）。
async fn delete_persona(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let base = state.persona_base.as_str();
    if base.is_empty() {
        return Err((axum::http::StatusCode::INTERNAL_SERVER_ERROR, "人格目录未初始化".into()));
    }
    crate::persona::remove(base, &id)
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// UI3n B3：GET /api/sudo → 提权状态（enabled 为内存标志，每次重启默认关闭；kv 仅存加密密码 blob）。
async fn get_sudo(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let s = &state.sudo;
    Json(serde_json::json!({
        "platform_supported": crate::sudo::SudoState::platform_supported(),
        "enabled": s.enabled.load(std::sync::atomic::Ordering::SeqCst),
        "secret_stored": state.store.get_raw(crate::sudo::SUDO_SECRET_KEY).is_some(),
        "pw_cached": s.sudo_pw.lock().unwrap().is_some(),
        "auth_failed": s.auth_failed.load(std::sync::atomic::Ordering::SeqCst),
        "enable_phrase": crate::sudo::SUDO_ENABLE_PHRASE,
        "disable_phrase": crate::sudo::SUDO_DISABLE_PHRASE,
        "fail_limit": crate::sudo::SUDO_FAIL_LIMIT,
    }))
}

/// UI3n B3：PUT /api/sudo：
/// - {action:"enable", master_password, sudo_password, phrase}：phrase 必须逐字等于确认口令（§9.3 后端同校验）；
///   平台支持 + sudo 密码经 `sudo -S -k -v` 真验证通过后 → argon2id→XChaCha20 加密落盘 kv + 内存启用。
/// - {action:"disable"}：内存停用 + 清槽（zeroize）；kv 密文保留（§9.4 重启默认关、停用不删数据）。
/// - {action:"clear_secret"}：删 kv 密文 + 停用 + 清槽（连续失效达限自动触发；面板手动兜底）。
#[derive(serde::Deserialize)]
struct SudoBody {
    action: String,
    master_password: Option<String>,
    sudo_password: Option<String>,
    phrase: Option<String>,
}

async fn put_sudo(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<SudoBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    use std::sync::atomic::Ordering;
    let s = &state.sudo;
    match body.action.as_str() {
        "enable" => {
            if !crate::sudo::SudoState::platform_supported() {
                return Err((
                    axum::http::StatusCode::BAD_REQUEST,
                    "平台不支持：仅 Linux 有 sudo -S -k 语义（Windows/macOS 无等价通道，§9.5）".into(),
                ));
            }
            // §9.3：确认口令逐字校验（不只前端）
            if body.phrase.as_deref() != Some(crate::sudo::SUDO_ENABLE_PHRASE) {
                return Err((axum::http::StatusCode::BAD_REQUEST, "需先输入风险确认口令".into()));
            }
            let master = body.master_password.filter(|v| !v.trim().is_empty()).ok_or_else(|| {
                (axum::http::StatusCode::BAD_REQUEST, "主口令必填（用于加密 sudo 密码）".to_string())
            })?;
            let spw = body.sudo_password.filter(|v| !v.trim().is_empty()).ok_or_else(|| {
                (axum::http::StatusCode::BAD_REQUEST, "sudo 密码必填".to_string())
            })?;
            // §9.2：启用前真验证 sudo 密码（sudo -S -k -v；失败拒绝写入）
            let ok = crate::sudo::verify_sudo_password(spw.as_str()).await;
            if !ok {
                return Err((
                    axum::http::StatusCode::BAD_REQUEST,
                    "sudo 密码验证失败（密码错误或该用户无 sudo 权限/NOPASSWD 未配置）".into(),
                ));
            }
            // 加密落盘（KEK 不落盘；blob 含 salt/nonce/ct/kdf 参数）
            let blob = crate::sudo::seal_sudo_secret(master.as_bytes(), spw.as_bytes())
                .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e))?;
            crate::sudo::store_set_secret(&state.store, &blob)
                .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e))?;
            // 内存槽：明文 sudo 密码（zeroize 槽位；进程退出即失；主口令不缓存 §9.2）
            *s.sudo_pw.lock().unwrap() = Some(spw.into_bytes());
            s.fails.store(0, Ordering::SeqCst);
            s.auth_failed.store(false, Ordering::SeqCst);
            s.enabled.store(true, Ordering::SeqCst);
            tracing::warn!("sudo 完全授权模式已启用（内存开关；重启默认关闭）");
            Ok(Json(serde_json::json!({ "ok": true, "enabled": true })))
        }
        "unlock" => {
            // §9.2：重启后凭主口令解出已存 kv 密文再启用（不开启时不落任何明文）
            let master = body.master_password.filter(|v| !v.trim().is_empty()).ok_or_else(|| {
                (axum::http::StatusCode::BAD_REQUEST, "主口令必填（解出已存加密的 sudo 密码）".to_string())
            })?;
            match s.unlock(master.as_str(), &state.store) {
                Ok(()) => {
                    tracing::warn!("sudo 提权已解锁（主口令解出 kv 密文；重启默认关闭仍生效）");
                    Ok(Json(serde_json::json!({ "ok": true, "enabled": true })))
                }
                Err(e) => {
                    s.auth_failed.store(true, Ordering::SeqCst);
                    Err((axum::http::StatusCode::BAD_REQUEST, e))
                }
            }
        }
        "disable" => {
            s.enabled.store(false, Ordering::SeqCst);
            s.clear_secrets();
            Ok(Json(serde_json::json!({ "ok": true, "enabled": false })))
        }
        "clear_secret" => {
            crate::sudo::store_clear_secret(&state.store);
            s.enabled.store(false, Ordering::SeqCst);
            s.clear_secrets();
            s.fails.store(0, Ordering::SeqCst);
            s.auth_failed.store(false, Ordering::SeqCst);
            Ok(Json(serde_json::json!({ "ok": true })))
        }
        other => Err((
            axum::http::StatusCode::BAD_REQUEST,
            format!("未知 action: {other}（支持 enable/unlock/disable/clear_secret）"),
        )),
    }
}

/// GET /api/violations?limit=&offset=：违规记录列表。
async fn list_violations(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(50).min(200);
    let offset = q.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let (total, items) = state.store.violation_list(limit, offset);
    Json(serde_json::json!({ "total": total, "items": items }))
}

/// GET /api/templates：预设文案全量 29 项（key/label/value=生效值/default/modified）。
async fn list_templates(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let items = crate::chat::replies::list(&state.store);
    Json(serde_json::json!({ "items": items }))
}

/// PUT /api/templates {"key","value"}：保存预设文案。未知 key / 越界 / 缺 value 字段 → 400；
/// 显式空串 = 重置回默认（与"缺 value"语义不同：缺字段是请求不合法）。
async fn put_template(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<crate::chat::replies::TemplateItem>, (axum::http::StatusCode, String)> {
    let key = body["key"].as_str().unwrap_or("");
    // R-c2（S 轮）：value 键缺失或为 Null/非字符串 → 400；显式 "" 仍是合法重置
    let value = body["value"]
        .as_str()
        .ok_or((axum::http::StatusCode::BAD_REQUEST, "缺少 value（显式空串 = 重置，请传 \"\"）".into()))?;
    if let Err(e) = crate::chat::replies::set(&state.store, key, value) {
        return Err((axum::http::StatusCode::BAD_REQUEST, e));
    }
    let item = crate::chat::replies::list(&state.store)
        .into_iter()
        .find(|i| i.key == key)
        .ok_or((axum::http::StatusCode::NOT_FOUND, "未知模板".into()))?;
    Ok(Json(item))
}

/// UI3p B4 §10.2：POST /api/texts/generate {keys?: [tpl.*]} → SSE 逐条生成草稿（默认全部 29 项）。
/// 路线 = 当前对话路线（state.llm）；逐部件顺序调用（一件一请求）；可中断（客户端断连 → tx.send 失败 →
/// 任务自行返回）；草稿写 kv raw `tpl_draft.*`（不写 tpl.*，采用前不覆盖现文案）；
/// 事件：item{key,index,total,draft,valid,error?} → done{generated,invalid,errors,total}。
/// 单飞（texts_gen_busy 旗标）：并发 → 409。草稿校验 = replies::draft_validate（长度/裸标记/未知占位符）。
#[derive(serde::Deserialize)]
struct TextsGenerateBody {
    keys: Option<Vec<String>>,
}

async fn texts_generate(
    State(state): State<std::sync::Arc<AppState>>,
    Json(b): Json<TextsGenerateBody>,
) -> Result<axum::response::sse::Sse<DebugSseStream>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    use axum::http::StatusCode;
    // keys：缺省全部 29；显式则全须在注册表（未知 → 400）
    let keys: Vec<String> = match &b.keys {
        Some(ks) if !ks.is_empty() => {
            for k in ks {
                if crate::chat::replies::default_of(k).is_none() {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        Json(serde_json::json!({ "error": format!("未知模板 {k}") })),
                    ));
                }
            }
            ks.clone()
        }
        _ => crate::chat::replies::all_keys().into_iter().map(|s| s.to_string()).collect(),
    };
    let llm = match state.llm.read().await.clone() {
        Some(l) => l,
        None => {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "LLM 未配置" })),
            ))
        }
    };
    // 单飞：与调试对话台同构（swap 置位；BusyGuard Drop 复位）
    use std::sync::atomic::Ordering;
    if state.texts_gen_busy.swap(true, Ordering::SeqCst) {
        return Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "已有文案生成进行中" })),
        ));
    }
    let state2 = std::sync::Arc::clone(&state);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<axum::response::sse::Event, std::convert::Infallible>>();
    tokio::spawn(async move {
        let busy_guard = BusyGuard(&state2.texts_gen_busy);
        run_texts_generate(&state2, &llm, &keys, &tx).await;
        drop(busy_guard);
    });
    use futures_util::StreamExt;
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    })
    .boxed();
    Ok(axum::response::sse::Sse::new(stream))
}

/// 文案生成管线（§10.2 + UI3r G2）：当前人格摘要（前 600 字）+ 档案要点（≤300 字）+ 记忆前 3 条 +
/// 槽位说明 → 当前对话 LLM → 出站清洗 → 剥离出站标记 → draft_validate；未知占位符自动重试 1 次
/// （错误原因附进提示词）；合法时写 `tpl_draft.<key>` 并发 item 事件。逐条容错（失败续下一条）。
async fn run_texts_generate(
    state: &std::sync::Arc<AppState>,
    llm: &std::sync::Arc<crate::chat::llm::LlmClient>,
    keys: &[String],
    tx: &tokio::sync::mpsc::UnboundedSender<Result<axum::response::sse::Event, std::convert::Infallible>>,
) {
    use axum::response::sse::Event;
    use crate::chat::llm::ChatTurn;
    enum GenOutcome {
        Valid(String),
        Invalid { draft: String, error: String },
        Error(String),
    }
    let ev = |name: &str, data: String| -> Result<Event, std::convert::Infallible> {
        Ok(Event::default().event(name).data(data))
    };
    let total = keys.len();
    let persona = state.policies.read_persona();
    // UI3r G2 §2.1：档案要点（标签/兴趣/价值观 ≤300 字）
    let profile_pts = crate::chat::replies::profile_points(&state.policies.read_persona_profile_json());
    let (_, mems) = state.store.memory_search(None, None, 8, 0);
    let mem_texts: Vec<String> = mems.iter().map(|m| m.content.clone()).collect();
    let cfg = state.cfg.read().await.clone();
    let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
    let (mut ok_n, mut bad_n, mut err_n) = (0usize, 0usize, 0usize);
    for (i, key) in keys.iter().enumerate() {
        // UI3r G2 §2.2：未知/未闭合占位符 → 自动重试 1 次（把错误原因附进提示词）
        let mut retry_hint: Option<String> = None;
        let mut attempt = 0usize;
        let outcome = loop {
            let (system, mut user) =
                crate::chat::replies::gen_messages(key, &persona, &profile_pts, &mem_texts);
            if let Some(h) = &retry_hint {
                user.push_str(&format!("\n【上次输出被拒原因】{h}。请修正后重新只输出文案正文。"));
            }
            let messages = [
                ChatTurn { role: "system", content: system },
                ChatTurn { role: "user", content: user },
            ];
            match llm.complete(&messages).await {
                Ok(raw) => {
                    let cleaned = state.policies.read_cleaning().apply(&raw, &secrets);
                    // UI3r G2 §2.2：校验前自动剥离出站格式标记（[[ / ]] / |||），剥离次数入日志
                    let (stripped, strip_n) = crate::chat::replies::strip_markers(&cleaned);
                    if strip_n > 0 {
                        tracing::info!("文案生成 {key}：校验前自动剥离出站标记 {strip_n} 次");
                    }
                    let draft = stripped.trim().to_string();
                    match crate::chat::replies::draft_validate(&draft) {
                        Ok(valid) => break GenOutcome::Valid(valid),
                        Err(e) => {
                            let placeholder_err =
                                e.starts_with("未知占位符") || e.starts_with("未闭合");
                            if attempt == 0 && placeholder_err {
                                attempt = 1;
                                tracing::info!("文案生成 {key}：占位符校验失败（{e}）→ 自动重试 1 次");
                                retry_hint = Some(e);
                                continue;
                            }
                            break GenOutcome::Invalid { draft, error: e };
                        }
                    }
                }
                Err(e) => break GenOutcome::Error(e.to_string()),
            }
        };
        match outcome {
            GenOutcome::Valid(valid) => {
                let _ = state.store.set_raw(&format!("tpl_draft.{key}"), &valid);
                ok_n += 1;
                let payload = serde_json::json!({
                    "key": key, "index": i, "total": total, "draft": valid, "valid": true
                })
                .to_string();
                if tx.send(ev("item", payload)).is_err() {
                    return; // 客户端断连 → 中断（可中断语义）
                }
            }
            GenOutcome::Invalid { draft, error } => {
                bad_n += 1;
                let payload = serde_json::json!({
                    "key": key, "index": i, "total": total, "draft": draft, "valid": false, "error": error
                })
                .to_string();
                if tx.send(ev("item", payload)).is_err() {
                    return;
                }
            }
            GenOutcome::Error(e) => {
                err_n += 1;
                let payload = serde_json::json!({
                    "key": key, "index": i, "total": total, "error": e
                })
                .to_string();
                if tx.send(ev("item", payload)).is_err() {
                    return;
                }
            }
        }
    }
    let payload = serde_json::json!({
        "generated": ok_n, "invalid": bad_n, "errors": err_n, "total": total
    })
    .to_string();
    let _ = tx.send(ev("done", payload));
}

/// UI3p B4：GET /api/texts/drafts → {items:[{key, draft}]}（kv raw `tpl_draft.*` 前缀扫描）。
async fn list_text_drafts(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let items: Vec<serde_json::Value> = state
        .store
        .raw_scan("tpl_draft.")
        .into_iter()
        .map(|(k, v)| serde_json::json!({ "key": k.trim_start_matches("tpl_draft."), "draft": v }))
        .collect();
    Json(serde_json::json!({ "items": items }))
}

/// UI3p B4：DELETE /api/texts/drafts/{key} → 删单条草稿。
async fn delete_text_draft(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(key): axum::extract::Path<String>,
) -> Json<serde_json::Value> {
    if crate::chat::replies::default_of(&key).is_none() {
        return Json(serde_json::json!({ "ok": false, "error": format!("未知模板 {key}") }));
    }
    let _ = state.store.delete_raw(&format!("tpl_draft.{key}"));
    Json(serde_json::json!({ "ok": true }))
}

// ---------- Z 轮：AI 娘人设系统（Schema v2 / Big Five 编译器 / 预设 / 重生成） ----------

/// Z 轮：PersonaProfile Schema v2 校验（越界 → 400 逐字段）。
/// 纯结构校验（serde 宽松字符串），运行时零改动（编译输出 persona.md）。
fn validate_persona_profile(v: &serde_json::Value) -> Result<(), String> {
    // version / entry_point
    if v["version"].as_str() != Some("1.0") {
        return Err("version 必须为 \"1.0\"".into());
    }
    let ep = v["entry_point"].as_str().unwrap_or("");
    if !matches!(ep, "persona" | "tag_cards" | "quiz" | "mbti" | "preset") {
        return Err("entry_point 必须为 persona/tag_cards/quiz/mbti/preset".into());
    }
    // descriptor_tags ≤8 项每项 1..=12 字
    let tags: Vec<&str> = v["descriptor_tags"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    if tags.len() > 8 {
        return Err("descriptor_tags 至多 8 项".into());
    }
    for t in &tags {
        let n = t.chars().count();
        if n == 0 || n > 12 {
            return Err(format!("标签 {t} 需 1~12 字（实际 {n}）"));
        }
    }
    // big_five 五维 0..=100 整数
    let dims = [
        ("openness", "开放性"), ("conscientiousness", "尽责性"),
        ("extraversion", "外向性"), ("agreeableness", "宜人性"), ("neuroticism", "神经质"),
    ];
    for (k, label) in dims {
        let b = v["big_five"][k]
            .as_i64()
            .ok_or_else(|| format!("big_five.{label} 需为整数"))?;
        if !(0..=100).contains(&b) {
            return Err(format!("big_five.{label} 需 0..=100（实际 {b}）"));
        }
    }
    // interests ≤8 项每项 ≤10 字；values ≤5 项每项 ≤10 字
    for (key, label, max) in [("interests", "兴趣", 8usize), ("values", "价值观", 5usize)] {
        let items: Vec<&str> = v[key]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        if items.len() > max {
            return Err(format!("{label} 至多 {max} 项"));
        }
        for it in &items {
            if it.chars().count() > 10 {
                return Err(format!("{label} 项 \"{it}\" 需 ≤10 字"));
            }
        }
    }
    // persona_card 四字段长度限制
    let card = &v["persona_card"];
    if let Some(n) = card["backstory"].as_str().map(|s| s.chars().count()).filter(|&n| n > 500) {
        return Err(format!("backstory 需 ≤500 字（实际 {n} 字）"));
    }
    if card["speech_style"].as_str().is_some_and(|s| s.chars().count() > 200) {
        return Err("speech_style 需 ≤200 字".into());
    }
    if let Some(arr) = card["catchphrase"].as_array() {
        if arr.len() > 5 {
            return Err("catchphrase 至多 5 条".into());
        }
        for c in arr.iter().filter_map(|x| x.as_str()) {
            if c.chars().count() > 30 {
                return Err(format!("口头禅 \"{c}\" 需 ≤30 字"));
            }
        }
    }
    if card["first_message"].as_str().is_some_and(|s| s.chars().count() > 100) {
        return Err("first_message 需 ≤100 字".into());
    }
    // mood_baseline（预留）：0..=1 三标量
    if let Some(mb) = v["mood_baseline"].as_object() {
        for k in ["pleasure", "arousal", "dominance"] {
            if let Some(x) = mb.get(k).and_then(|x| x.as_f64()).filter(|x| !(0.0..=1.0).contains(x)) {
                return Err(format!("mood_baseline.{k} 需 0..=1（实际 {x}）"));
            }
        }
    }
    Ok(())
}

/// Z 轮：预设卡目录解析（同 resolve_web_dir 模式；严禁 embed）。
fn personas_presets_dir() -> std::path::PathBuf {
    if let Some(d) = std::env::var("YUWO_PERSONA_PRESETS_DIR")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return std::path::PathBuf::from(d);
    }
    // exe 上溯三级：target/debug/yuwo-server → server/ → 项目根
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().skip(1) {
            if anc.file_name().map(|f| f == "server").unwrap_or(false) {
                return anc.join("..").join("personas").join("presets");
            }
        }
    }
    // 回退 cwd 相对
    std::path::PathBuf::from("personas/presets")
}

/// GET /api/persona_profile：当前档案 + 编译产物 + persona.md 全文。
async fn get_persona_profile(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let profile = state.policies.read_persona_profile_json();
    let compiled = crate::chat::persona_compiler::compile_profile(&profile);
    let persona_md = state.policies.read_persona();
    Json(serde_json::json!({ "profile": profile, "compiled": compiled, "persona_md": persona_md }))
}

/// PUT /api/persona_profile {"profile"}：校验 → 落盘 → 返回含 compiled（不触碰 persona.md）。
async fn put_persona_profile(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let profile = &body["profile"];
    if profile.is_null() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "缺少 profile".into()));
    }
    validate_persona_profile(profile).map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e))?;
    state
        .policies
        .write_persona_profile_json(profile)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let compiled = crate::chat::persona_compiler::compile_profile(profile);
    Ok(Json(serde_json::json!({ "ok": true, "profile": profile, "compiled": compiled })))
}

/// POST /api/persona_profile/preview {"profile"}：编译（不落盘；滑条实时预览）。
async fn persona_profile_preview(
    State(_state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let profile = &body["profile"];
    if profile.is_null() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "缺少 profile".into()));
    }
    validate_persona_profile(profile).map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e))?;
    let compiled = crate::chat::persona_compiler::compile_profile(profile);
    Ok(Json(serde_json::json!({ "compiled": compiled })))
}

/// POST /api/persona_profile/apply：compile → 旧 persona.md 先写 .bak → 覆盖 persona.md。
async fn persona_profile_apply(
    State(state): State<std::sync::Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let profile = state.policies.read_persona_profile_json();
    let compiled = crate::chat::persona_compiler::compile_profile(&profile);
    let persona_path = state.policies.persona_path_for_bak();
    // 备份：旧文件存在且不为空 → .bak（防丢生命线）
    let backed_up = match std::fs::read_to_string(&persona_path) {
        Ok(old) if !old.trim().is_empty() => {
            std::fs::write(format!("{}.bak", persona_path.display()), &old)
                .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, format!(".bak 备份失败: {e}")))?;
            true
        }
        _ => false,
    };
    state
        .policies
        .write_persona(&compiled)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "persona_md": compiled,
        "backed_up": backed_up,
    })))
}

/// POST /api/persona_profile/regenerate：单次 LLM 生成 personaCard 草稿 JSON（清洗+解析；不落盘）。
async fn persona_profile_regenerate(
    State(state): State<std::sync::Arc<AppState>>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let llm = match &*state.llm.read().await {
        Some(l) => l.clone(),
        None => return Err((axum::http::StatusCode::BAD_REQUEST, "LLM 未配置".into())),
    };
    let profile = state.policies.read_persona_profile_json();
    let summary = serde_json::json!({
        "tags": profile["descriptor_tags"],
        "big_five": profile["big_five"],
        "interests": profile["interests"],
        "values": profile["values"],
    });
    let sys = "你是个人设写手。依据用户 JSON 摘要生成中文 AI 娘人格卡草稿 JSON，字段：backstory（100~200 字中文背景）、speech_style（说话方式一句）、catchphrase（3 条口头禅）、first_message（开场白一句）。口语化、与标签一致。只输出 JSON，不要解释。";
    let user = serde_json::to_string(&summary).unwrap_or_default();
    let messages = [
        crate::chat::llm::ChatTurn { role: "system", content: sys.into() },
        crate::chat::llm::ChatTurn { role: "user", content: user },
    ];
    let (draft_raw, usage) = llm.complete_with_usage(&messages)
        .await
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("LLM 调用失败: {e}")))?;
    // UI-1 轮：persona regenerate 记账（caller=regenerate；chat_id 为空串 = 非会话来源）
    crate::chat::hub::note_usage(&state.store, "", "regenerate", llm.model(), usage, crate::chat::memory::now_secs());
    let cfg = state.cfg.read().await.clone();
    let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
    let cleaned = state.policies.read_cleaning().apply(&draft_raw, &secrets);
    // 提取首个 JSON 对象（宽容：剥前后解释文字）
    let json_str = {
        let start = cleaned.find('{').ok_or((axum::http::StatusCode::BAD_REQUEST, "输出无 JSON（垃圾）".into()))?;
        let end = cleaned.rfind('}').ok_or((axum::http::StatusCode::BAD_REQUEST, "输出无 JSON（垃圾）".into()))?;
        cleaned[start..=end].to_string()
    };
    let draft: serde_json::Value = serde_json::from_str(&json_str)
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("JSON 解析失败: {e}")))?;
    // 字段长度约束（与 Schema 一致；越界截断不报错）
    let cap = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let mut out = serde_json::json!({
        "backstory": cap(draft["backstory"].as_str().unwrap_or(""), 500),
        "speech_style": cap(draft["speech_style"].as_str().unwrap_or(""), 200),
    });
    let cps: Vec<String> = draft["catchphrase"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).map(|c| cap(c, 30)).collect())
        .unwrap_or_default();
    out["catchphrase"] = serde_json::json!(cps.iter().take(5).collect::<Vec<_>>());
    out["first_message"] = serde_json::json!(cap(draft["first_message"].as_str().unwrap_or(""), 100));
    Ok(Json(serde_json::json!({ "draft": out })))
}

/// UI-2 轮：POST /api/persona_profile/story {"story"(1..=500 字)} → 单次 LLM 生成人格卡草稿。
/// system 逐字骨架（§5.1）+ user=story 原文 → caller=regenerate 记账 → 清洗（铁律 17）→
/// 宽容取 {..} → clamp 对齐（tags ≤6×12 字截、big_five 0..=100、card 同 regenerate cap）→
/// {draft}（确认制不落盘，与 regenerate 同安全边界；严禁自动 apply）。
#[derive(Debug, Deserialize)]
struct PersonaStoryBody {
    story: String,
}

async fn persona_profile_story(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<PersonaStoryBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let story = body.story.trim();
    let n = story.chars().count();
    if n == 0 || n > 500 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "story 需 1~500 字".into()));
    }
    let llm = match &*state.llm.read().await {
        Some(l) => l.clone(),
        None => return Err((axum::http::StatusCode::BAD_REQUEST, "LLM 未配置".into())),
    };
    let sys = "你是人设编剧。用户会描述一段故事情境。推断'这样一个角色'的性格，只输出 JSON：{\"descriptor_tags\":[\"≤6个词，每个≤12字\"],\"big_five\":{\"openness\":0-100,\"conscientiousness\":0-100,\"extraversion\":0-100,\"agreeableness\":0-100,\"neuroticism\":0-100},\"persona_card\":{\"backstory\":\"100~200字\",\"speech_style\":\"一句\",\"catchphrase\":[\"3条\"],\"first_message\":\"一句\"}}。只输出 JSON。";
    let messages = [
        crate::chat::llm::ChatTurn { role: "system", content: sys.into() },
        crate::chat::llm::ChatTurn { role: "user", content: story.to_string() },
    ];
    let (draft_raw, usage) = llm.complete_with_usage(&messages)
        .await
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("LLM 调用失败: {e}")))?;
    // caller=regenerate（人格生成族；chat_id 空串 = 非会话来源）
    crate::chat::hub::note_usage(&state.store, "", "regenerate", llm.model(), usage, crate::chat::memory::now_secs());
    let cfg = state.cfg.read().await.clone();
    let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
    let cleaned = state.policies.read_cleaning().apply(&draft_raw, &secrets);
    // 宽容取 {..}（剥前后解释文字）
    let json_str = {
        let start = cleaned.find('{').ok_or((axum::http::StatusCode::BAD_REQUEST, "输出无 JSON（垃圾）".into()))?;
        let end = cleaned.rfind('}').ok_or((axum::http::StatusCode::BAD_REQUEST, "输出无 JSON（垃圾）".into()))?;
        cleaned[start..=end].to_string()
    };
    let draft: serde_json::Value = serde_json::from_str(&json_str)
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("JSON 解析失败: {e}")))?;
    let cap = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    // descriptor_tags ≤6 项每项 ≤12 字截（越界截断不报错）
    let tags: Vec<String> = draft["descriptor_tags"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .map(|t| cap(t, 12))
                .take(6)
                .collect()
        })
        .unwrap_or_default();
    // big_five 五维 clamp 0..=100（缺省 50）
    let dims = ["openness", "conscientiousness", "extraversion", "agreeableness", "neuroticism"];
    let mut big_five = serde_json::Map::new();
    for k in dims {
        big_five.insert(k.to_string(), serde_json::json!(draft["big_five"][k].as_i64().unwrap_or(50).clamp(0, 100)));
    }
    // persona_card 同 regenerate cap
    let pc = &draft["persona_card"];
    let card = serde_json::json!({
        "backstory": cap(pc["backstory"].as_str().unwrap_or(""), 500),
        "speech_style": cap(pc["speech_style"].as_str().unwrap_or(""), 200),
        "catchphrase": pc["catchphrase"].as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).map(|c| cap(c, 30)).take(5).collect::<Vec<_>>())
            .unwrap_or_default(),
        "first_message": cap(pc["first_message"].as_str().unwrap_or(""), 100),
    });
    Ok(Json(serde_json::json!({
        "draft": {
            "descriptor_tags": tags,
            "big_five": big_five,
            "persona_card": card,
        }
    })))
}

/// GET /api/persona_presets：4 张预设卡清单（运行时读盘，不嵌入）。
async fn get_persona_presets(State(_state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let dir = personas_presets_dir();
    let mut items = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
            items.push(serde_json::json!({
                "id": p.file_stem().and_then(|x| x.to_str()).unwrap_or(""),
                "preset_persona": v["preset_persona"].as_str().unwrap_or(""),
                "descriptor_tags": v["descriptor_tags"],
                "summary": v["persona_card"]["backstory"].as_str().map(|s| s.chars().take(40).collect::<String>()).unwrap_or_default(),
            }));
        }
    }
    Json(serde_json::json!({ "items": items }))
}

/// POST /api/persona_presets/{id}：读预设写 persona_profile.json（entry_point=preset；不自动 apply）。
async fn load_persona_preset(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let path = personas_presets_dir().join(format!("{id}.json"));
    let text = std::fs::read_to_string(&path)
        .map_err(|_| (axum::http::StatusCode::NOT_FOUND, format!("预设 {id} 不存在: {}", path.display())))?;
    let mut profile: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("预设 JSON 非法: {e}")))?;
    profile["entry_point"] = serde_json::json!("preset");
    validate_persona_profile(&profile).map_err(|e| (axum::http::StatusCode::BAD_REQUEST, e))?;
    state
        .policies
        .write_persona_profile_json(&profile)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let compiled = crate::chat::persona_compiler::compile_profile(&profile);
    // 预设卡只写档案，不自动 apply（面板手动确认）
    Ok(Json(serde_json::json!({ "ok": true, "compiled": compiled })))
}

// ---------- AA 轮：记忆整理（做梦）——手动触发 / 梦日志 / 状态 ----------

/// POST /api/memory/dream {"force"}：手动强制整理（跳过节流）。返回当次统计。
async fn dream_run(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let force = body["force"].as_bool().unwrap_or(true);
    let before = state.store.dream_count();
    let groups = crate::chat::dream::check_and_dream(&state, &state.llm_permits, force).await;
    let after = state.store.dream_count();
    // 当次新增行统计（dream_count diff → 取最近 after-before 行）
    let fresh = state.store.dream_list_recent(after - before);
    let merged: i64 = fresh.iter().map(|r| r.merged).sum();
    let dropped: i64 = fresh.iter().map(|r| r.dropped).sum();
    let rejected: i64 = fresh.iter().filter(|r| r.status == "rejected").count() as i64;
    Json(serde_json::json!({ "ok": true, "groups": groups, "merged": merged, "dropped": dropped, "rejected": rejected }))
}

/// GET /api/memory/dream/log?limit：梦日志最近 N 条（新在前）。
async fn dream_log(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit: i64 = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(50).clamp(1, 200);
    let items = state.store.dream_list_recent(limit);
    Json(serde_json::json!({ "items": items }))
}

/// GET /api/memory/dream/status：上次整理 / 节流秒 / 备份文件清单。
async fn dream_status(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let last_at: i64 = state.store.get(crate::chat::dream::DREAM_LAST_AT_KEY).and_then(|s| s.parse().ok()).unwrap_or(0);
    let data_dir = state.data_dir().await;
    let backup_dir = std::path::Path::new(&data_dir).join(crate::chat::dream::DREAM_BACKUP_DIR);
    let mut backups: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&backup_dir) {
        for e in rd.flatten() {
            if let Some(n) = e.file_name().to_str() {
                backups.push(n.to_string());
            }
        }
    }
    backups.sort();
    Json(serde_json::json!({
        "last_at": last_at,
        "throttle_secs": crate::chat::dream::DREAM_THROTTLE_SECS,
        "backups": backups,
        "backup_dir": backup_dir.display().to_string(),
    }))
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
    // 端点裁决统一走 resolve_image_endpoint（绑定优先序；单一来源）
    let binding = state.store.get("providers.binding.image");
    let binding_image_model = state.store.get("providers.binding.image_model").unwrap_or_default();
    let ep = crate::chat::imagegen::resolve_image_endpoint(&cfg, &state.store.providers_get(), binding.as_deref(), &binding_image_model);
    match state.imagegen.generate(&ep.base_url, &ep.api_key, &ep.model, &prompt_cleaned, &cfg.image_gen_size).await {
        Ok(bytes) => Json(serde_json::json!({ "ok": true, "bytes": bytes.len() })),
        Err(e) => Json(serde_json::json!({ "ok": false, "error": e })),
    }
}

// ---------- BI 轮：B 站凭据托管与健康检查（专用 kv，不入 Config；GET 永不回显 cookie） ----------

/// GET /api/bili/credential：脱敏视图（has_cookie / 上次检查 / 结果 / uname / reason）。
/// 响应序列化串严禁含 cookie 原文（测试锚：credential_get_no_leak）。
async fn get_bili_credential(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let has_cookie = state
        .store
        .get_raw("bili_cookie")
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let last_check_at = state
        .store
        .get_raw("bili_last_check_at")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0);
    let last_ok = state.store.get_raw("bili_last_ok").map(|s| s == "true").unwrap_or(false);
    let uname = state.store.get_raw("bili_uname").unwrap_or_default();
    let reason = state.store.get_raw("bili_last_reason").unwrap_or_default();
    Json(serde_json::json!({
        "has_cookie": has_cookie,
        "last_check_at": last_check_at,
        "last_ok": last_ok,
        "uname": uname,
        "reason": reason,
    }))
}

/// PUT /api/bili/credential {"cookie"}：trim 空 = 清除（删全部状态 kv）；含 SESSDATA= 且 ≤2048 → 存；
/// 否则 400。存原文（面板粘贴完整 Cookie 或仅 SESSDATA=…）。
async fn put_bili_credential(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let cookie = body["cookie"].as_str().unwrap_or("").trim().to_string();
    if cookie.is_empty() {
        for k in ["bili_cookie", "bili_last_check_at", "bili_last_ok", "bili_uname", "bili_last_reason"] {
            let _ = state.store.delete_raw(k);
        }
        return Ok(Json(serde_json::json!({ "ok": true, "has_cookie": false })));
    }
    if !cookie.contains("SESSDATA=") || cookie.chars().count() > 2048 {
        return Err((
            axum::http::StatusCode::BAD_REQUEST,
            "需完整 Cookie 或 SESSDATA=… 开头，长度 ≤2048".to_string(),
        ));
    }
    state
        .store
        .set_raw("bili_cookie", &cookie)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true, "has_cookie": true })))
}

/// POST /api/bili/credential/check：无 cookie → 不触网 {ok:false,reason:"未配置 Cookie"}；
/// 有 → check_credential → 更新状态 kv；失效 WARN（不含 cookie）。响应不含 cookie。
async fn check_bili_credential(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let cookie = state.store.get_raw("bili_cookie").unwrap_or_default();
    if cookie.trim().is_empty() {
        return Json(serde_json::json!({ "ok": false, "reason": "未配置 Cookie" }));
    }
    let res = crate::bilibili::check_credential(&cookie).await;
    Json(finish_bili_check(&state, res))
}

/// 检查结果落库 + 组装响应（生产/测试共用；响应不含 cookie）。
fn finish_bili_check(
    state: &std::sync::Arc<AppState>,
    res: Result<crate::bilibili::BiliIdentity, String>,
) -> serde_json::Value {
    let now = crate::chat::memory::now_secs();
    match res {
        Ok(id) => {
            let _ = state.store.set_raw("bili_last_check_at", &now.to_string());
            let _ = state.store.set_raw("bili_last_ok", "true");
            let _ = state.store.set_raw("bili_uname", &id.uname);
            let _ = state.store.delete_raw("bili_last_reason");
            serde_json::json!({ "ok": true, "uname": id.uname, "mid": id.mid })
        }
        Err(reason) => {
            let _ = state.store.set_raw("bili_last_check_at", &now.to_string());
            let _ = state.store.set_raw("bili_last_ok", "false");
            let truncated: String = reason.chars().take(100).collect();
            let _ = state.store.set_raw("bili_last_reason", &truncated);
            // 只记 code/摘要，不含 cookie 原文
            tracing::warn!("B 站凭据检查失败: {truncated}");
            serde_json::json!({ "ok": false, "reason": reason })
        }
    }
}

/// 测试可注入基址的检查实现（不触网当无 cookie；与生产 check 共用 finish 逻辑）。
#[cfg(test)]
async fn check_bili_credential_at(
    state: &std::sync::Arc<AppState>,
    url: &str,
) -> serde_json::Value {
    let cookie = state.store.get_raw("bili_cookie").unwrap_or_default();
    if cookie.trim().is_empty() {
        return serde_json::json!({ "ok": false, "reason": "未配置 Cookie" });
    }
    let res = crate::bilibili::check_credential_at(url, &cookie).await;
    finish_bili_check(state, res)
}

// ---------- UI3q B5（§11）：B 站写操作（开关/限额/风控停写/审计） ----------

/// GET /api/bili/write → 写操作视图（enabled / jct_present / auto_stopped / caps / 当日计数 / 最近 5 审计）。
/// §11.3 缺 jct 面板禁用提示面（jct_present=false 时前端禁用写功能 + 引导重贴完整 Cookie）。
async fn get_bili_write(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let now = crate::chat::memory::now_secs();
    let view = crate::bili_write::write_view(&state.store, now);
    let log = state.store.bili_write_recent(5);
    Json(serde_json::json!({
        "enabled": view.enabled,
        "jct_present": view.jct_present,
        "auto_stopped": view.auto_stopped,
        "caps": view.caps,
        "today_like": view.today_like,
        "today_comment": view.today_comment,
        "last_ts": view.last_ts,
        "log": log,
    }))
}

/// PUT /api/bili/write {enabled?, caps?} → 开关注入（"1"/"0"）+ 限额参数（越界 400）。
/// §11.4 恢复面：显式 enabled=true 时清 auto_stopped 标记（owner 确认恢复）；enabled=false 不动标记。
#[derive(Debug, Deserialize)]
struct BiliWritePutBody {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    caps: Option<crate::bili_write::Caps>,
}

async fn put_bili_write(
    State(state): State<std::sync::Arc<AppState>>,
    Json(b): Json<BiliWritePutBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    use axum::http::StatusCode;
    if let Some(caps) = b.caps {
        if !(0..=20).contains(&caps.comment) || !(0..=100).contains(&caps.like) || !(0..=86400).contains(&caps.min_interval_secs) {
            return Err((StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "限额越界（评论 0~20 / 点赞 0~100 / 间隔 0~86400s）" }))));
        }
        let _ = state.store.set_raw(crate::bili_write::WRITE_CAPS_KEY, &serde_json::to_string(&caps).unwrap());
    }
    if let Some(on) = b.enabled {
        let _ = state.store.set_raw(crate::bili_write::WRITE_ENABLED_KEY, if on { "1" } else { "0" });
        if on {
            // §11.4：owner 手动开启 = 确认恢复（清自动停写标记）
            let _ = state.store.delete_raw(crate::bili_write::WRITE_AUTO_STOP_KEY);
        }
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// GET /api/bili/write/log?limit=50 → 审计列表（§11.2 字段全回显；chat_id 已截 24 字脱敏，error ≤120 字）。
async fn get_bili_write_log(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<BiliWriteLogQuery>,
) -> Json<serde_json::Value> {
    let limit = q.limit.clamp(1, 100);
    let items = state.store.bili_write_recent(limit);
    Json(serde_json::json!({ "items": items }))
}

#[derive(Debug, Deserialize)]
struct BiliWriteLogQuery {
    #[serde(default)]
    limit: usize,
}

// ================= UI-1 轮：Token 记账 / 资源指标 / 日志文件端点族 =================

#[derive(Debug, Deserialize)]
struct TokensSummaryQuery {
    #[serde(default)]
    days: Option<usize>,
}

/// GET /api/tokens/summary?days=14 → 逐日 / 调用方 / 总计（days clamp 1..=365，默认 14）。
async fn tokens_summary(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<TokensSummaryQuery>,
) -> Json<serde_json::Value> {
    let days = q.days.unwrap_or(14).clamp(1, 365);
    let now = crate::chat::memory::now_secs();
    let (daily, by_caller, total) = state.store.token_summary(now, days);
    Json(serde_json::json!({ "daily": daily, "by_caller": by_caller, "total": total }))
}

#[derive(Debug, Deserialize)]
struct TokensRecentQuery {
    #[serde(default)]
    limit: Option<usize>,
}

/// GET /api/tokens/recent?limit=50 → 原始行倒序（limit clamp 1..=500，默认 50）。
async fn tokens_recent(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<TokensRecentQuery>,
) -> Json<serde_json::Value> {
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let items = state.store.token_recent(limit);
    Json(serde_json::json!({ "items": items }))
}

/// GET /api/metrics → {rss_kb, uptime_secs, workers, available_parallelism, build_mode, version}。
/// rss_kb 读 /proc/self/status VmRSS（Linux；解析失败 → 0，报告注明）。
async fn metrics_handler(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let rss_kb = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<i64>().ok())
        })
        .unwrap_or(0);
    Json(serde_json::json!({
        "rss_kb": rss_kb,
        "uptime_secs": state.started_at.elapsed().as_secs(),
        // YUWO_TOKIO_WORKERS 未设 = available_parallelism（main.rs 同规则解析，保持单一口径）
        "workers": std::env::var("YUWO_TOKIO_WORKERS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|&n| (1..=64).contains(&n))
            .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4)),
        "available_parallelism": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        "build_mode": if cfg!(feature = "embed-web") { "embed" } else { "disk" },
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

/// UI3k §3.3：GET /api/version → {version, sha, built_at}（sha/built_at 由 build.rs 编译期注入，
/// 非 git 环境 = "unknown"；前端关于抽屉展示）。
async fn version_handler() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "sha": env!("YUWO_GIT_SHA"),
        "built_at": env!("YUWO_BUILD_DATE"),
    }))
}

/// UI3k §4：监听地址优先级解析（面板 kv `listen_cfg` > 环境变量 YUWO_BIND/YUWO_PORT > 默认 127.0.0.1:8787）。
/// 纯函数（仅依赖 kv 原始值、env 输入与 cfg listen_addr）→ 三态单测直接覆盖；main.rs 启动链与
/// GET /api/settings/listen 共用。kv raw 家族（铁律 16，与 log_dir 同路，勿用 cfg. json kv）。
/// env 层与 UI-3c A16 旧逻辑逐字一致（YUWO_PORT 空 → 整串沿用 cfg listen_addr；非空 → "YUWO_BIND:YUWO_PORT"），
/// kv 层前置其上；YUWO_PORT=0 随机端口语义保留（listen_addr 端口 "0"，bind 后 local_addr 得真实值）。
#[derive(Debug, Clone, PartialEq)]
pub struct ListenPlan {
    /// 直接传给 TcpListener::bind 的地址串（"host:port"；port=0 随机）
    pub listen_addr: String,
    /// 来源：panel(kv listen_cfg) | env(YUWO_BIND/YUWO_PORT) | default
    pub source: &'static str,
}

pub fn resolve_listen(
    kv_raw: Option<&str>,
    env_bind: Option<&str>,
    env_port: Option<&str>,
    cfg_listen_addr: &str,
) -> ListenPlan {
    // 面板设置（kv listen_cfg = {"bind","port"}；坏 JSON/缺字段/port 越界 视为未设置回退 env/默认——
    // PUT 侧已有 validate_listen 门禁，正常写入口径不会走到回退）。edition2024 let-chain 单式表达。
    if let Some(raw) = kv_raw.map(|s| s.trim()).filter(|s| !s.is_empty())
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(raw)
        && let (Some(b), Some(p)) = (
            v.get("bind").and_then(|x| x.as_str()),
            v.get("port").and_then(|x| x.as_u64()),
        )
        && p <= u64::from(u16::MAX)
    {
        return ListenPlan {
            listen_addr: format!("{b}:{p}"),
            source: "panel",
        };
    }
    // env 层（UI-3c A16 原逻辑）：YUWO_PORT 空 → 沿用 cfg listen_addr；非空 → "host:port"
    if env_bind.is_some() || env_port.is_some() {
        let host = env_bind.filter(|s| !s.trim().is_empty()).unwrap_or("127.0.0.1");
        let listen_addr = match env_port.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            Some(p) => format!("{host}:{p}"),
            None => cfg_listen_addr.to_string(),
        };
        return ListenPlan { listen_addr, source: "env" };
    }
    ListenPlan {
        listen_addr: cfg_listen_addr.to_string(),
        source: "default",
    }
}

/// listen_addr 串 → (bind, port)（port "0" = 随机端口；无端口段 = 0）。
pub fn split_listen_addr(listen_addr: &str) -> (String, u16) {
    match listen_addr.rsplit_once(':') {
        Some((host, port)) => (
            host.to_string(),
            port.parse::<u16>().unwrap_or(0),
        ),
        None => (listen_addr.to_string(), 0),
    }
}

/// 校验 bind（合法 IPv4 字面量或 "0.0.0.0" 或 "localhost"）与 port（0..=65535）；Ok 即放行。
pub fn validate_listen(bind: &str, port: u64) -> Result<(), String> {
    let b = bind.trim();
    let ok_bind = b == "0.0.0.0" || b == "localhost" || b.parse::<std::net::Ipv4Addr>().is_ok();
    if !ok_bind {
        return Err(format!("bind 非法: {b:?}（仅允许合法 IPv4 字面量、0.0.0.0 或 localhost）"));
    }
    if port > u64::from(u16::MAX) {
        return Err(format!("port 越界: {port}（须 0..=65535，0 = 随机端口）"));
    }
    Ok(())
}

/// UI3k §4：GET /api/settings/listen → {effective:{bind,port}, source, cfg（kv 原始值或 null）}。
/// effective = 重启后实际将监听值（面板 > env > 默认三态解析）；本进程实际监听仍为启动时解析结果。
async fn get_listen(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let cfg_listen = state.cfg.read().await.listen_addr.clone();
    let kv_raw = state.store.get_raw("listen_cfg");
    let plan = resolve_listen(
        kv_raw.as_deref(),
        std::env::var("YUWO_BIND").ok().as_deref(),
        std::env::var("YUWO_PORT").ok().as_deref(),
        &cfg_listen,
    );
    let (bind, port) = split_listen_addr(&plan.listen_addr);
    Json(serde_json::json!({
        "effective": { "bind": bind, "port": port },
        "source": plan.source,
        "cfg": kv_raw.filter(|s| !s.trim().is_empty()).map(|s| s.parse::<serde_json::Value>().unwrap_or(serde_json::Value::Null)),
    }))
}

#[derive(Debug, Deserialize)]
struct ListenBody {
    bind: String,
    port: u64,
}

/// UI3k §4：PUT /api/settings/listen {bind,port} → 校验 → set_raw("listen_cfg") + needs_restart。
/// 校验失败 400+原因；成功 {ok, needs_restart:true}。port 0..=65535（0 = 随机端口语义保留）。
async fn put_listen(
    State(state): State<std::sync::Arc<AppState>>,
    Json(b): Json<ListenBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    // 校验（validate_listen 内含 port 越界 400 分支；bind 非法 400+原因）
    validate_listen(&b.bind, b.port).map_err(|reason| (axum::http::StatusCode::BAD_REQUEST, reason))?;
    let v = serde_json::json!({ "bind": b.bind.trim(), "port": b.port });
    state
        .store
        .set_raw("listen_cfg", &v.to_string())
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.needs_restart.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(Json(serde_json::json!({ "ok": true, "needs_restart": true })))
}

/// UI3k §4：POST /api/system/restart —— 高危：先确认新进程成功拉起才允许旧进程退出。
/// 以 current_exe + 原 args + 原 env、process_group(0)（setsid 语义，零新依赖）新进程组 detached
/// 重拉；spawn 或 300ms 存活确认失败 → 500 + 原进程继续服务（绝不把自己杀了又没起起来）。
/// 同端口接管的端口竞争由新进程侧解决：main.rs 见 YUWO_RESTART_WAIT_SECS（本 handler 注入 =3）
/// 时 bind 失败按 200ms 步长重试至 3s；旧进程响应发出后 80ms 即 exit(0) 释放端口——新实例
/// 下一次 200ms 重试（≤ 80+200ms < 3s 窗口）bind 成功即接管；若 3s 窗口耗尽仍未成功则新实例
/// 自行退出，旧进程早已让位继续服务（双保险：任一时刻至少一个实例在 listen，除非 spawn 本身失败
/// ——那才 500 + 旧进程不动）。
/// 铁律：不在持有 cfg/store 写锁的 guard 作用域内 spawn/await——本 handler 只读 env/procfs，无锁。
#[cfg(unix)]
mod restart_impl {
    use std::os::unix::process::CommandExt;

    /// spawn setsid detached 新进程（新进程组 leader：旧进程退出与信号均不影响它；原 env 整体
    /// 继承，仅注入 YUWO_RESTART_WAIT_SECS=3 让新实例带 bind 重试窗口），返回 child pid。
    ///（测试构建中经 cfg(test) 的 restart_spawn 强制失败路径不使用，故 allow dead_code）
    #[cfg_attr(test, allow(dead_code))]
    pub fn spawn_replacement() -> Result<u32, String> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe 失败: {e}"))?;
        let args: Vec<String> = std::env::args().collect(); // argv[0]=程序名
        let child = std::process::Command::new(&exe)
            .args(&args[1..])
            .env("YUWO_RESTART_WAIT_SECS", "3")
            .process_group(0)
            .spawn()
            .map_err(|e| format!("spawn 新进程失败: {e}"))?;
        Ok(child.id())
    }

    /// 300ms 后查 /proc 存活性（拦 exec 失败/早期崩溃；detached 子进程不 waitpid——父不回收、
    /// 不阻塞；正常路径下 300ms 内新进程必然仍在启动链上或已 listen）。
    pub async fn confirm_alive(pid: u32) -> Result<(), String> {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        if !std::path::Path::new("/proc").join(pid.to_string()).exists() {
            return Err(format!("新进程 pid={pid} 启动期退出（拉起失败，旧进程继续服务）"));
        }
        Ok(())
    }
}

/// 单测分支：spawn 强制失败（测试二进制 spawn 自身会重跑整个测试套件——绝不真拉）→
/// 确定性验证 500 失败保护路径（原进程继续服务）。真实重启只在 §4.5 临时实例实测一次。
#[cfg(all(unix, test))]
fn restart_spawn() -> Result<u32, String> {
    Err("单测内 restart spawn 被强制失败（仅验证 500 失败保护路径；真实重启在临时实例实测）".to_string())
}

#[cfg(all(unix, not(test)))]
fn restart_spawn() -> Result<u32, String> {
    restart_impl::spawn_replacement()
}

#[cfg(unix)]
async fn system_restart() -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    // 顺序不可反：先 spawn + 确认存活，才允许旧进程退出。
    let pid = restart_spawn().map_err(|e| {
        tracing::error!("restart spawn 失败: {e}（旧进程继续服务）");
        (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e)
    })?;
    restart_impl::confirm_alive(pid).await.map_err(|e| {
        tracing::error!("restart 确认存活失败: {e}（旧进程继续服务）");
        (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e)
    })?;
    tracing::info!("restart: 新进程 pid={pid} 已拉起（setsid 新进程组）——响应发出后旧进程 80ms 内 exit(0)");
    // 先返回 {ok:true}（axum 立即序列化并 flush 响应）再退出：80ms 足够响应落线；
    // 新实例按 YUWO_RESTART_WAIT_SECS 200ms 步长重试 bind，旧进程 exit 释放端口后接管。
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        std::process::exit(0);
    });
    Ok(Json(serde_json::json!({ "ok": true, "pid": pid })))
}

/// 非 unix（Windows 等）未实现——本环境 Linux 专属，跨平台构建给出明确 501 而非静默。
#[cfg(not(unix))]
async fn system_restart() -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    Err((
        axum::http::StatusCode::NOT_IMPLEMENTED,
        "restart 端点仅支持 unix（本环境 Linux）".to_string(),
    ))
}

/// 日志文件名 → 日期（yuwo.log.YYYY-MM-DD，与 tracing-appender rolling daily 同命名模式）。
fn log_file_date(name: &str) -> Option<String> {
    name.strip_prefix("yuwo.log.")
        .filter(|d| is_valid_date(d))
        .map(|d| d.to_string())
}

/// GET /api/logs/dates → 日志目录文件名解析（降序）。
async fn logs_dates(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let mut dates: Vec<String> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&state.log_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(d) = log_file_date(&name) {
                dates.push(d);
            }
        }
    }
    dates.sort();
    dates.reverse();
    Json(serde_json::json!({ "dates": dates }))
}

#[derive(Debug, Deserialize)]
struct LogsQuery {
    date: String,
    /// offset = 从**最新行**向前的偏移（终端式上翻；0 = 最新）。
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    limit: Option<usize>,
}

/// GET /api/logs?date=&offset=&limit= → {date, total_lines, rows}（rows 新→旧，
/// 即"最新 500 行"为首屏，offset/limit 向上翻页）。limit clamp 1..=2000；
/// 日期校验复用 is_valid_date（chatlog 同型）；文件缺失 → 404。
async fn logs_query(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<LogsQuery>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if !is_valid_date(&q.date) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "date 格式必须为 YYYY-MM-DD".into()));
    }
    let limit = q.limit.unwrap_or(500).clamp(1, 2000);
    let path = state.log_dir.join(format!("yuwo.log.{}", q.date));
    let content = std::fs::read_to_string(&path)
        .map_err(|_| (axum::http::StatusCode::NOT_FOUND, format!("{} 无日志", q.date)))?;
    let lines: Vec<&str> = content.lines().filter(|l| !l.is_empty()).collect();
    let total_lines = lines.len();
    // 从最新行向前的窗口：start_newest = offset（距最新端的行数），取 limit 行，反转成"新→旧"
    let start = total_lines.saturating_sub(q.offset).saturating_sub(limit);
    let window: Vec<&str> = lines[start..total_lines.saturating_sub(q.offset)].to_vec();
    let mut rows = window.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    rows.reverse(); // 终端式：新行在上
    Ok(Json(serde_json::json!({
        "date": q.date,
        "total_lines": total_lines,
        "rows": rows,
    })))
}

/// GET /api/logs/download?date= → 日志文件原样下载（附件；与面板同权限面，本机信任模型）。
async fn logs_download(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<serde_json::Value>,
) -> Result<axum::response::Response, (axum::http::StatusCode, String)> {
    let date = q["date"].as_str().unwrap_or("");
    if !is_valid_date(date) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "date 格式必须为 YYYY-MM-DD".into()));
    }
    let path = state.log_dir.join(format!("yuwo.log.{date}"));
    let bytes = std::fs::read(&path)
        .map_err(|_| (axum::http::StatusCode::NOT_FOUND, format!("{date} 无日志")))?;
    Ok(axum::http::Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(
            axum::http::header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"yuwo.{date}.log\""),
        )
        .body(axum::body::Body::from(bytes))
        .unwrap_or_else(|e| {
            axum::http::Response::builder()
                .status(axum::http::StatusCode::INTERNAL_SERVER_ERROR)
                .body(axum::body::Body::from(e.to_string()))
                .unwrap_or_default()
        }))
}

/// GET /api/logs/dir → {dir: 当前生效值（kv/默认），needs_restart}。
/// 铁律 16：log_dir 为无前缀 raw kv，读侧 get_raw 对称（BI-c1 教训）。
async fn get_logs_dir(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let kv_val = state.store.get_raw("log_dir").map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    Json(serde_json::json!({
        "dir": kv_val.clone().unwrap_or_else(|| state.log_dir.to_string_lossy().into_owned()),
        // kv 与启动生效值不一致 → 需重启才生效（面板提示 toast）
        "needs_restart": kv_val.is_some() && kv_val.as_deref() != state.log_dir.to_str(),
    }))
}

#[derive(Debug, Deserialize)]
struct LogsDirBody {
    dir: String,
}

/// PUT /api/logs/dir {"dir"} → trim 空 = 清除回默认；非空校验（≤512 字符，父目录可创建）
/// → set_raw("log_dir") + needs_restart=true。目录绝对或 cwd 相对均可。
async fn put_logs_dir(
    State(state): State<std::sync::Arc<AppState>>,
    Json(b): Json<LogsDirBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let dir = b.dir.trim().to_string();
    if dir.is_empty() {
        // 清除回默认
        state.store.delete_raw("log_dir").map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        return Ok(Json(serde_json::json!({ "ok": true, "needs_restart": true })));
    }
    if dir.chars().count() > 512 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "路径过长（>512 字符）".into()));
    }
    // 父目录可创建试探（create_dir_all 幂等；失败 → 400）
    if std::fs::create_dir_all(&dir).is_err() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "路径不可创建".into()));
    }
    state.store.set_raw("log_dir", &dir).map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    state.needs_restart.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(Json(serde_json::json!({ "ok": true, "needs_restart": true })))
}

// ================= UI-1 轮：调试对话台（§6 SSE 管线） =================

/// POST /api/debug/chat body：{"text"(1..=500), "chat_id"(可选，默认 c2c:{owner_openid}), "real_send"(默认 false)}。
#[derive(Debug, Deserialize)]
struct DebugChatBody {
    text: String,
    #[serde(default)]
    chat_id: Option<String>,
    #[serde(default)]
    real_send: bool,
}

/// UI2-c3：调试台单飞旗标 RAII 复位 guard。
/// debug_busy swap(true) 成功后构造，move 进 spawn 任务；任务结束（含提前 return/panic/任务取消）
/// Drop 自动 store(false)，消除手动复位行遗漏路径（此前在 run 尾部单点复位，若 spawn 体
/// 内部提前 panic 于复位点之前则旗标永久占用）。
struct BusyGuard<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// POST /api/debug/chat：与真实对话同管线的流式预览（§2.3/§6）。
/// 事件序列：status(building) → token(增量) → stage(cleaning|splitting|sending) → done{...} / error{message}。
/// 预览 = 不写 history 不发送记 trial 行；real_send（且非 trial）= history + 窗口 + 真实发送（全约束）。
/// 清洗不可绕过（铁律 17）；工具/语气/表情标记任何模式均**不执行**（仅展示命中）。
/// 调试台 SSE 流类型（Result<Event, Infallible> 盒化——axum Sse 要求 Stream + Send + 'static）。
type DebugSseStream =
    futures_util::stream::BoxStream<'static, Result<axum::response::sse::Event, std::convert::Infallible>>;

async fn debug_chat(
    State(state): State<std::sync::Arc<AppState>>,
    Json(b): Json<DebugChatBody>,
) -> Result<
    axum::response::sse::Sse<DebugSseStream>,
    (axum::http::StatusCode, Json<serde_json::Value>),
> {
    use axum::http::StatusCode;
    let text = b.text.trim().to_string();
    let n_chars = text.chars().count();
    if n_chars == 0 {
        return Err((StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "text 不能为空" }))));
    }
    if n_chars > 500 {
        return Err((StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "text 最长 500 字" }))));
    }
    let cfg = state.cfg.read().await.clone();
    // 默认 owner 私聊；owner 未绑定 → 400 引导显式填 chat_id
    let chat_str = match &b.chat_id {
        Some(c) if c.trim().chars().count() > 4 => c.trim().to_string(),
        _ => {
            if cfg.owner_openid.is_empty() {
                return Err((
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": "owner openid 未绑定，请显式填写 chat_id（c2c:openid 或 group:groupid）" })),
                ));
            }
            format!("c2c:{}", cfg.owner_openid)
        }
    };
    let chat: crate::chat::session::ChatId = if let Some(uid) = chat_str.strip_prefix("c2c:") {
        crate::chat::session::ChatId::C2c(uid.to_string())
    } else {
        crate::chat::session::ChatId::Group(chat_str.strip_prefix("group:").unwrap_or("").to_string())
    };
    // 单飞：同一时刻至多一条调试管线（防多标签页并发烧 token）。
    // swap 原子置位即占用；RAII BusyGuard Drop 复位——guard move 进 spawn 任务，
    // 任务结束（含 panic/取消）自动 store(false)，无手动复位遗漏路径（UI2-c3）
    use std::sync::atomic::Ordering;
    if state.debug_busy.swap(true, Ordering::SeqCst) {
        return Err((StatusCode::CONFLICT, Json(serde_json::json!({ "error": "已有调试会话进行中" }))));
    }
    let llm = match state.llm.read().await.clone() {
        Some(l) => l,
        None => {
            state.debug_busy.store(false, Ordering::SeqCst); // 前置失败复位（guard 尚未构造），不占用单飞
            return Err((StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "LLM 未配置" }))));
        }
    };
    let state2 = std::sync::Arc::clone(&state);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Result<axum::response::sse::Event, std::convert::Infallible>>();
    let chat_str_owned = chat_str.clone();
    let text_owned = text.clone();
    let owner = cfg.owner_openid.clone();
    tokio::spawn(async move {
        // RAII 复位：guard 借用本闭包拥有的 state2，任务结束（含提前 return/panic/取消）Drop 复位
        let busy_guard = BusyGuard(&state2.debug_busy);
        run_debug_pipeline(&state2, &llm, &chat, &chat_str_owned, &owner, &text_owned, b.real_send, &tx).await;
        drop(busy_guard); // 管线结束放行下一调试请求
    });
    // UnboundedReceiver 经 unfold 转 Stream（Item = Result<Event, Infallible>；零新依赖——
    // futures-util 0.3.34 既有），再 .boxed() 盒化钉死为 DebugSseStream（避免 axum Sse 泛型
    // 推断回退触发 E0308/E0277）
    use futures_util::StreamExt;
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    })
    .boxed();
    Ok(axum::response::sse::Sse::new(stream))
}

/// 调试管线（§6.2 事件序列）：building → LLM 流式（token 增量）→ cleaning → splitting → (sending) → done。
/// 预览铁律：不写 history、不发送、chatlog 记 trial 行；trial 开启时 real_send 强制回落预览（trial 高于开关）。
#[allow(clippy::too_many_arguments)]
async fn run_debug_pipeline(
    state: &std::sync::Arc<AppState>,
    llm: &std::sync::Arc<crate::chat::llm::LlmClient>,
    chat: &crate::chat::session::ChatId,
    chat_str: &str,
    owner_openid: &str,
    text: &str,
    real_send: bool,
    tx: &tokio::sync::mpsc::UnboundedSender<Result<axum::response::sse::Event, std::convert::Infallible>>,
) {
    use crate::chat::hub::{
        build_main_messages, extract_sticker_marker, extract_voice_tone, note_usage, send_replies,
        strip_voice_tone,
    };
    use crate::chat::llm::UsageInfo;
    use crate::chat::reply::parse_reply;
    use crate::chat::tools::{extract_tool_display, strip_all_tool_markers};
    use crate::modules::MsgCtx;
    use axum::response::sse::Event;
    use std::convert::Infallible;

    let ev = |name: &str, data: &str| -> Result<Event, Infallible> {
        Ok(Event::default().event(name).data(data))
    };
    let err_evt = |msg: &str| -> Result<Event, Infallible> {
        Ok(Event::default()
            .event("error")
            .data(serde_json::json!({ "message": msg }).to_string()))
    };

    // 1) building：与主对话完全同源的 system 组装（§2.3；build_main_messages 单一实现）
    let _ = tx.send(ev("status", &serde_json::json!({ "stage": "building" }).to_string()));
    let session = state.sessions.get_or_create(chat).await;
    let recent = session.recent(12).await;
    let ctx = MsgCtx { chat_id: chat_str.to_string(), sender: owner_openid.to_string(), text: text.to_string() };
    let (mut messages, _, _) =
        build_main_messages(state, &state.modules, chat, owner_openid, &ctx, &recent).await;
    // 预览不写 history → 当前 user 消息手动追加（主对话路径是 push_history 后进 recent；此处等价且无污染）
    messages.push(crate::chat::llm::ChatTurn { role: "user", content: text.to_string() });

    let cfg_view = state.cfg.read().await.clone();
    let secrets = [cfg_view.app_secret.as_str(), cfg_view.llm_api_key.as_str()];
    let cleaning = state.policies.read_cleaning();

    // 2) LLM 流式（§6.2：token = LLM 原始增量流透传。§10 红旗裁定：流式过程若幻觉输出
    // secret 会短暂出现在 SSE——与主对话早发机制同源的既有风险，本轮不改流式清洗时序；
    // 保证面在 done.bubbles（全文必过 cleaning）。流式不可用 → 降级非流式一次性整体 done
    // （无 token 事件，端点行为如实报告））
    let mut raw = String::new();
    // usage 定型：流式成功 → 0+no_usage=1（T0 实测当前端点流式帧不回 usage，与主对话流式路径同口径）；
    // 降级非流式 → 真值。done 事件如实报 usage。
    let usage: UsageInfo = match llm.complete_stream(&messages).await {
        Ok(mut rx) => {
            while let Some(delta) = rx.recv().await {
                match delta {
                    Ok(d) => {
                        raw.push_str(&d);
                        let _ = tx.send(ev("token", &d));
                    }
                    Err(e) => {
                        let _ = tx.send(err_evt(&format!("LLM 流式失败: {e}")));
                        return;
                    }
                }
            }
            note_usage(
                &state.store,
                chat_str,
                "debug",
                llm.model(),
                UsageInfo { prompt_tokens: 0, completion_tokens: 0, no_usage: true },
                crate::chat::memory::now_secs(),
            );
            UsageInfo { prompt_tokens: 0, completion_tokens: 0, no_usage: true }
        }
        Err(e) => {
            // 流式建立失败 → 一次性非流式降级（无 token 事件；仍走同源记账真值）
            match llm.complete_with_usage(&messages).await {
                Ok((content, u)) => {
                    raw = content;
                    note_usage(&state.store, chat_str, "debug", llm.model(), u.clone(), crate::chat::memory::now_secs());
                    u
                }
                Err(e2) => {
                    let _ = tx.send(err_evt(&format!("LLM 调用失败: {e}（降级亦失败: {e2}）")));
                    return;
                }
            }
        }
    };

    // 3) cleaning（铁律 17：任何路径清洗不可绕过；全文再洗一次幂等，供下游剥离/拆条）
    let _ = tx.send(ev("stage", &serde_json::json!({ "stage": "cleaning" }).to_string()));
    let cleaned = cleaning.apply(&raw, &secrets);

    // 4) 标记解析（与主对话同源函数；**仅展示命中，任何模式均不执行**——trial 零执行铁律）
    let voice_hit = extract_voice_tone(&cleaned).is_some();
    let tool_hit = extract_tool_display(&cleaned);
    let (sticker_n, sticker_stripped) = extract_sticker_marker(&cleaned);
    let full = strip_all_tool_markers(&sticker_stripped);
    // 全量标记剥离（表情 + 工具 + 语气）：与主对话 history/chatlog 口径一致
    let full = strip_voice_tone(&full);

    // 5) 拆条
    let _ = tx.send(ev("stage", &serde_json::json!({ "stage": "splitting" }).to_string()));
    let bubbles = parse_reply(&full);

    // 6) 发送决策：trial 铁律高于 real_send 开关（trial 开 → 强制预览行为）
    let trial = state.trial_enabled();
    let effective_real = real_send && !trial;
    let mut sent = false;
    if effective_real {
        let _ = tx.send(ev("stage", &serde_json::json!({ "stage": "sending" }).to_string()));
        // 群聊安静时段约束（与主对话同源：owner 豁免；owner 调试自身 → 不命中）
        if let crate::chat::session::ChatId::Group(_) = chat
            && cfg_view.quiet_enabled
            && crate::chat::quiet::quiet_active(&cfg_view.quiet_start, &cfg_view.quiet_end, crate::chat::quiet::now_local_minutes())
            && owner_openid != cfg_view.owner_openid
        {
            let _ = tx.send(err_evt("群聊处于安静时段（仅主人可唤醒），未发送"));
            return;
        }
        // 被动回复窗口预检（无近期 QQ 事件 → 无窗口；如实 error，不自行开窗）
        if !state.windows.has_window(chat).await {
            let _ = tx.send(err_evt("无被动回复窗口（需先有该会话的 QQ 事件），未发送"));
            return;
        }
        // history 写入（user + assistant；清洗后文本，严禁存标记原文）
        session
            .push_history(crate::chat::session::ChatMessage { role: crate::chat::session::Role::User, content: text.to_string() })
            .await;
        session
            .push_history(crate::chat::session::ChatMessage { role: crate::chat::session::Role::Assistant, content: full.clone() })
            .await;
        // 窗口与频控全约束（send_replies 内部逐气泡 acquire；耗尽即停）
        let n = send_replies(state, chat, &bubbles).await;
        state.chatlog.record(chat_str, owner_openid, "assistant", "[debug sent]").await;
        sent = n > 0;
        if n == 0 {
            let _ = tx.send(err_evt("发送失败（窗口耗尽或接口错误），详见服务端日志"));
            return;
        }
    } else {
        // 预览：不写 history、不发送；chatlog 记 trial 行（trial 强制回落时同样记 trial 行，chatlog 字段 = "trial"）
        state.chatlog.record_trial(chat_str, "yuwo", "assistant", &full, true).await;
    }

    // 7) done（usage：流式 = 0+no_usage；降级非流式 = 真值——done 事件如实报）
    let done = serde_json::json!({
        "bubbles": bubbles,
        "markers": {
            "stickers": sticker_n,
            "voice": voice_hit,
            "tool": tool_hit,
        },
        "usage": {
            "prompt_tokens": usage.prompt_tokens,
            "completion_tokens": usage.completion_tokens,
            "no_usage": usage.no_usage,
        },
        "sent": sent,
        "chatlog": if sent { "sent" } else { "trial" },
    });
    let _ = tx.send(ev("done", &done.to_string()));
}

async fn llm_test(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let llm = state.llm.read().await.clone();
    let Some(llm) = llm else {
        return Json(serde_json::json!({ "ok": false, "error": "LLM 未配置" }));
    };
    let model = state.cfg.read().await.llm_model.clone();
    let started = std::time::Instant::now();
    match llm.complete_with_usage(&[crate::chat::llm::ChatTurn { role: "user", content: "ping".into() }]).await {
        Ok((text, usage)) => {
            // UI-1 轮：连通性测试记账（caller=other；不计入主对话口径）
            crate::chat::hub::note_usage(&state.store, "", "other", &model, usage, crate::chat::memory::now_secs());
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

/// 表情文件路径（data_dir/stickers/<hash>.<ext>）。
fn sticker_file_path(data_dir: &str, meta: &crate::store::StickerMeta) -> std::path::PathBuf {
    std::path::Path::new(data_dir).join("stickers").join(format!("{}.{}", meta.content_hash, meta.ext))
}

/// POST /api/stickers/delete_batch {"hashes":[...]}：逐个 valid_hash 校验（任一非法 → 400）→
/// 数量 1..=200 → 循环复用既有删除逻辑（删文件 + 删行）→ {ok:true, deleted:n}。
#[derive(serde::Deserialize)]
struct StickerBatchBody {
    hashes: Vec<String>,
}

async fn stickers_delete_batch(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<StickerBatchBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    for h in &body.hashes {
        if !valid_hash(h) {
            return Err((axum::http::StatusCode::BAD_REQUEST, format!("hash 格式非法: {h}")));
        }
    }
    if body.hashes.is_empty() || body.hashes.len() > 200 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "数量需 1~200".into()));
    }
    let data_dir = state.cfg.read().await.data_dir.clone();
    let mut deleted = 0usize;
    for h in &body.hashes {
        // 复用既有单删逻辑：删文件 + 删行（防孤儿文件）
        if let Some(m) = state.store.sticker_get(h) {
            let p = sticker_file_path(&data_dir, &m);
            if p.exists() {
                std::fs::remove_file(&p).ok();
            }
        }
        if state.store.sticker_delete(h) {
            deleted += 1;
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "deleted": deleted })))
}

/// GET /api/stickers/export：全部表情 → JSON（data_b64 = 文件字节 base64 内联，零新依赖）。
/// 总原始字节 > 50MB → 400。Content-Disposition: attachment。
async fn stickers_export(
    State(state): State<std::sync::Arc<AppState>>,
) -> Result<axum::response::Response, (axum::http::StatusCode, String)> {
    use base64::Engine as _;
    const MAX_TOTAL: u64 = 50 * 1024 * 1024;
    let data_dir = state.cfg.read().await.data_dir.clone();
    // i64::MAX（SQLite 整数域内）；usize::MAX 超出 i64 域会导致 LIMIT 绑定失败返回空
    let (total, metas) = state.store.sticker_list(i64::MAX as usize, 0);
    let mut raw_total: u64 = 0;
    for m in &metas {
        raw_total += m.bytes.max(0) as u64;
    }
    if raw_total > MAX_TOTAL {
        return Err((axum::http::StatusCode::BAD_REQUEST, "表情库过大，请先分批删除".into()));
    }
    let mut items = Vec::new();
    for m in &metas {
        let p = sticker_file_path(&data_dir, m);
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(_) => continue, // 文件缺失：跳过（不中断导出）
        };
        let data_b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        items.push(serde_json::json!({
            "content_hash": m.content_hash,
            "ext": m.ext,
            "bytes": m.bytes,
            "first_seen": m.first_seen,
            "use_count": m.use_count,
            "data_b64": data_b64,
        }));
    }
    let body = serde_json::json!({ "exported_at": crate::chat::memory::now_secs(), "count": total, "items": items }).to_string();
    Ok(axum::response::Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .header(axum::http::header::CONTENT_DISPOSITION, "attachment; filename=\"yuwo-stickers.json\"")
        .body(axum::body::Body::from(body))
        .unwrap())
}

/// POST /api/stickers/import {"items":[{ext, data_b64}]}：items ≤500、单项解码 ≤5MB、
/// ext ∈ png/jpg/gif/webp、base64 可解码 → sha256 → 复用 sticker_insert（hash 已存在 → skip）。
/// 不校验图片 magic（信任本地文件，与收集器同口径）。
#[derive(serde::Deserialize)]
struct StickerImportBody {
    items: Vec<serde_json::Value>,
}

async fn stickers_import(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<StickerImportBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    use base64::Engine as _;
    use sha2::Digest as _;
    const MAX_ONE: usize = 5 * 1024 * 1024;
    if body.items.len() > 500 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "items 超过 500 项".into()));
    }
    let data_dir = state.cfg.read().await.data_dir.clone();
    let dir = std::path::Path::new(&data_dir).join("stickers");
    let now = crate::chat::memory::now_secs();
    // V 轮：循环前读一次自动入队 flag
    let autolabel = state.store.get("sticker_autolabel_enabled").as_deref() == Some("true");
    let mut imported = 0usize;
    let mut skipped = 0usize;
    for it in &body.items {
        let ext = it["ext"].as_str().unwrap_or("").trim().to_string().to_ascii_lowercase();
        let data_b64 = it["data_b64"].as_str().unwrap_or("");
        if !matches!(ext.as_str(), "png" | "jpg" | "gif" | "webp") {
            return Err((axum::http::StatusCode::BAD_REQUEST, format!("ext 非法: {ext}")));
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data_b64)
            .map_err(|_| (axum::http::StatusCode::BAD_REQUEST, "data_b64 非法".into()))?;
        if bytes.len() > MAX_ONE {
            return Err((axum::http::StatusCode::BAD_REQUEST, "单项超过 5MB".into()));
        }
        let mut hasher = sha2::Sha256::new();
        hasher.update(&bytes);
        let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        // 落盘（幂等）
        std::fs::create_dir_all(&dir).ok();
        let path = dir.join(format!("{hash}.{ext}"));
        if !path.exists() {
            let _ = std::fs::write(&path, &bytes);
        }
        // 仅"新插入"项触发自动入队（重复导入 skipped 零动作；去重由队列保证）
        // §2：GIF 动图入队即终态 skipped（不耗配额不计失败）
        if state.store.sticker_insert(&hash, &ext, bytes.len() as i64, "import", "import", now) {
            imported += 1;
            if autolabel {
                crate::chat::labeler::label_enqueue_or_skip_gif(&state.store, &hash, now);
            }
        } else {
            skipped += 1;
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "imported": imported, "skipped": skipped })))
}

/// 单张表情描述（U 轮迁移：实现居 chat/labeler.rs，web 与 worker 共用单一来源）。
use crate::chat::labeler::describe_one_sticker;

/// POST /api/stickers/{hash}/describe：生成并保存单张表情描述（T 轮锚点保留；UI 已改走队列）。
async fn sticker_describe(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(hash): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if !crate::web::valid_hash(&hash) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "hash 格式非法".into()));
    }
    let desc = describe_one_sticker(&state, &hash).await?;
    Ok(Json(serde_json::json!({ "ok": true, "description": desc })))
}

/// POST /api/stickers/label_queue：多选入队 / 全部未标注入队（cap 500）。
async fn sticker_label_queue_post(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let now = crate::chat::memory::now_secs();
    // 模式 2：missing=true → 全部未标注入队（cap 500，防误触发全库天量账单；§2 旧语义过滤 gif——
    // UI3p B6：仅 skip 模式才过滤 gif（compose/first 模式 gif 抽帧入队可打标）
    let gif_mode = crate::chat::labeler::effective_gif_mode(&state.store);
    if body["missing"].as_bool() == Some(true) {
        let (_, all) = state.store.sticker_list(i64::MAX as usize, 0);
        let hashes: Vec<String> = all
            .iter()
            .filter(|m| {
                m.description.trim().is_empty()
                    && (m.ext != "gif" || gif_mode != "skip")
            })
            .take(500)
            .map(|m| m.content_hash.clone())
            .collect();
        let (queued, skipped) = state.store.label_enqueue_many(&hashes, now);
        return Ok(Json(serde_json::json!({ "ok": true, "queued": queued, "skipped": skipped })));
    }
    // 模式 1：hashes 数组（1..=200 全 valid_hash）——gif 动图入队即置终态 skipped（§2，worker 不取）
    let hashes: Vec<String> = match body["hashes"].as_array() {
        Some(a) => a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect(),
        None => return Err((axum::http::StatusCode::BAD_REQUEST, "缺少 hashes 数组".into())),
    };
    if hashes.is_empty() || hashes.len() > 200 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "hashes 需 1~200 个".into()));
    }
    if hashes.iter().any(|h| !valid_hash(h)) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "含非法 hash".into()));
    }
    let mut skipped = 0usize;
    for h in &hashes {
        if !crate::chat::labeler::label_enqueue_or_skip_gif(&state.store, h, now) {
            skipped += 1;
        }
    }
    Ok(Json(serde_json::json!({ "ok": true, "queued": hashes.len() - skipped, "skipped": skipped })))
}

/// GET /api/stickers/label_queue：状态聚合 + 最近 50 条。
async fn sticker_label_queue_get(
    State(state): State<std::sync::Arc<AppState>>,
) -> Json<serde_json::Value> {
    let (pending, running, failed, done, skipped) = state.store.label_stats();
    Json(serde_json::json!({
        "ok": true,
        "pending": pending,
        "running": running,
        "failed": failed,
        "done": done,
        "skipped": skipped,
        "items": state.store.label_list_recent(50),
    }))
}

/// POST /api/stickers/label_queue/retry_failed：全部 failed → pending。
async fn sticker_label_retry_failed(
    State(state): State<std::sync::Arc<AppState>>,
) -> Json<serde_json::Value> {
    let n = state.store.label_requeue_failed(crate::chat::memory::now_secs());
    Json(serde_json::json!({ "ok": true, "requeued": n }))
}

/// DELETE /api/stickers/label_queue/{id}：仅 pending/failed 可删。
async fn sticker_label_queue_delete(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if state.store.label_delete(id) {
        Ok(Json(serde_json::json!({ "ok": true })))
    } else {
        Err((axum::http::StatusCode::BAD_REQUEST, "仅待打标/失败可删".into()))
    }
}

/// PUT /api/stickers/{hash}/description：人工编辑描述（同过消毒——投毒面不区分人工/模型；空串 = 清除标注）。
async fn sticker_put_description(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(hash): axum::extract::Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if !crate::web::valid_hash(&hash) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "hash 格式非法".into()));
    }
    let raw = body["description"].as_str().unwrap_or_default();
    let desc = crate::chat::vision::sanitize_description(raw);
    if !state.store.sticker_set_description(&hash, &desc) {
        return Err((axum::http::StatusCode::NOT_FOUND, "表情不存在".into()));
    }
    Ok(Json(serde_json::json!({ "ok": true, "description": desc })))
}

/// GET /api/stickers/label_prompt：生效提示词 + 默认值 + modified。
async fn get_label_prompt(
    State(state): State<std::sync::Arc<AppState>>,
) -> Json<serde_json::Value> {
    let default = crate::chat::vision::DEFAULT_LABEL_PROMPT;
    let stored = state.store.get("sticker_label_prompt").unwrap_or_default();
    let modified = !stored.trim().is_empty();
    let prompt = if stored.trim().is_empty() { default.to_string() } else { stored };
    Json(serde_json::json!({ "prompt": prompt, "default": default, "modified": modified }))
}

/// PUT /api/stickers/label_prompt：trim 空 = 重置（删 kv）；1..=2000 字 → 写 kv（即时生效，worker 每次现读）。
async fn put_label_prompt(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let raw = body["prompt"].as_str().unwrap_or("").trim();
    if raw.is_empty() {
        // 重置 = 删 kv（回默认）
        let _ = state.store.delete("sticker_label_prompt");
    } else if raw.chars().count() > 2000 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "提示词需 1~2000 字".into()));
    } else {
        let _ = state.store.set("sticker_label_prompt", raw);
    }
    let stored = state.store.get("sticker_label_prompt").unwrap_or_default();
    let modified = !stored.trim().is_empty();
    let prompt = if stored.trim().is_empty() { crate::chat::vision::DEFAULT_LABEL_PROMPT.to_string() } else { stored };
    Ok(Json(serde_json::json!({ "prompt": prompt, "default": crate::chat::vision::DEFAULT_LABEL_PROMPT, "modified": modified })))
}

/// UI3p B6 §12.2：GET /api/stickers/gif_mode → {mode, options, default}。
/// mode = 生效值（compose/first/skip；kv 空/未知 → compose，effective_gif_mode 单一来源）。
async fn get_gif_mode(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let mode = crate::chat::labeler::effective_gif_mode(&state.store);
    Json(serde_json::json!({
        "mode": mode,
        "default": "compose",
        "options": [
            { "value": "compose", "label": "拼图（默认：3 帧横向拼图一次视觉请求）" },
            { "value": "first", "label": "仅首帧（取第 1 帧打标）" },
            { "value": "skip", "label": "跳过（旧语义：动图不自动打标）" },
        ]
    }))
}

/// UI3p B6 §12.2：PUT /api/stickers/gif_mode {mode} → 校验（compose/first/skip 三选一）写 kv；
/// 空 = 重置默认（删 kv → compose）。即时生效（worker/describe 每次现读，改动不需重启）。
async fn put_gif_mode(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    use crate::chat::labeler::GIF_MODE_KEY;
    let raw = body["mode"].as_str().unwrap_or("").trim().to_string();
    match raw.as_str() {
        "" => {
            let _ = state.store.delete(GIF_MODE_KEY);
        }
        "compose" | "first" | "skip" => {
            let _ = state.store.set(GIF_MODE_KEY, &raw);
        }
        other => {
            return Err((
                axum::http::StatusCode::BAD_REQUEST,
                format!("mode 仅支持 compose/first/skip（收到 {other}）"),
            ))
        }
    }
    let mode = crate::chat::labeler::effective_gif_mode(&state.store);
    Ok(Json(serde_json::json!({ "ok": true, "mode": mode })))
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

/// UI-3a 轮：GET /api/memory/graph?chat=&max_topics= → {total, topics}（主题聚合星图，纯读）。
/// max_topics clamp 5..=16（默认 12）；候选 memory_search(chat, None, 500, 0)。
/// UI-2 旧 {nodes, links} 形状已移除（内部破坏性变更，前端同轮替换）。
#[derive(Debug, Deserialize)]
struct MemoryGraphQuery {
    #[serde(default)]
    max_topics: Option<usize>,
    #[serde(default)]
    chat: Option<String>,
}

async fn memory_graph(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<MemoryGraphQuery>,
) -> Json<serde_json::Value> {
    use crate::chat::graph::build_star_map;
    let max_topics = q.max_topics.unwrap_or(12).clamp(5, 16);
    let chat = q.chat.as_deref().map(|s| s.trim()).filter(|s| !s.is_empty());
    let (_, items) = state.store.memory_search(chat, None, 500, 0);
    let map = build_star_map(&items, max_topics);
    Json(serde_json::json!({ "total": map.total, "topics": map.topics }))
}

/// UI-2 轮：GET /api/memory/extract_scope → {scope}（"" 全部已授权会话 | "owner_only" 仅主人）。
/// kv "memory_extract_scope" 走 raw 家族（铁律 16：无前缀专用 kv）。
async fn get_extract_scope(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let scope = state.store.get_raw("memory_extract_scope").unwrap_or_default();
    Json(serde_json::json!({ "scope": scope }))
}

/// UI-2 轮：PUT /api/memory/extract_scope {"scope":""|"owner_only"}。校验枚举后 set_raw（raw 家族，铁律 16）。
#[derive(Debug, Deserialize)]
struct ExtractScopeBody {
    scope: String,
}

async fn put_extract_scope(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<ExtractScopeBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let scope = body.scope.trim();
    if !matches!(scope, "" | "owner_only") {
        return Err((axum::http::StatusCode::BAD_REQUEST, "scope 须为 \"\"（全部已授权会话）或 \"owner_only\"".into()));
    }
    state
        .store
        .set_raw("memory_extract_scope", scope)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true, "scope": scope })))
}

/// DELETE /api/memory/{id}。
async fn delete_memory(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": state.store.memory_delete(id) }))
}

/// UI-3f §4.1：PUT /api/memory/item {"id", "content"(1..=500)}。
/// 清洗（secret 脱敏）后写回 content（仅该列）；weight/chat_id/created_at/last_hit_at/hit_count 不变。
/// 写入同时把该 id 加进 dream 保护名单（§4.2 方案乙：手改记忆永不进 LLM 整理候选）。
/// 日志 INFO 仅记 id + 字节数（脱敏红线：内容不进日志）；响应 {ok, id}。
#[derive(Debug, Deserialize)]
struct MemoryItemBody {
    id: i64,
    content: String,
}

async fn update_memory_item(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<MemoryItemBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let content = body.content.trim();
    let n = content.chars().count();
    if n == 0 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "content 不可为空".into()));
    }
    if n > 500 {
        return Err((axum::http::StatusCode::BAD_REQUEST, "content 需 1~500 字符".into()));
    }
    let cfg = state.cfg.read().await.clone();
    let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
    let cleaned = state.policies.read_cleaning().apply(content, &secrets);
    if !state.store.memory_update_content(body.id, &cleaned) {
        return Err((axum::http::StatusCode::NOT_FOUND, format!("记忆 {} 不存在", body.id)));
    }
    // §4.2：受保护（PUT 写入时自动加名单）
    state.store.add_dream_protect(body.id).map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    tracing::info!(memory_id = body.id, bytes = cleaned.len(), "记忆编辑写回（content 脱敏不入日志）");
    Ok(Json(serde_json::json!({ "ok": true, "id": body.id })))
}

/// UI-3f §4.2：GET /api/memory/protect → {ids:[...]}（做梦保护名单，raw kv "dream_protect" json 数组）。
async fn get_memory_protect(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ids": state.store.get_dream_protected() }))
}

/// UI-3g Z5：POST /api/memory/protect {id} → {ok, added}（记忆主动保护；不存在 404；重复幂等 added=false）。
async fn post_memory_protect(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let id = body["id"].as_i64().ok_or((
        axum::http::StatusCode::BAD_REQUEST,
        "id 需为数字".to_string(),
    ))?;
    if !state.store.memory_exists(id) {
        return Err((axum::http::StatusCode::NOT_FOUND, format!("记忆 {id} 不存在")));
    }
    let added = state
        .store
        .add_dream_protect(id)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true, "id": id, "added": added })))
}

/// UI-3f §4.2：DELETE /api/memory/protect/{id} → {ok, removed}（解除保护；MemoryView「解除保护」入口）。
async fn delete_memory_protect(
    State(state): State<std::sync::Arc<AppState>>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    let removed = state
        .store
        .remove_dream_protect(id)
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true, "removed": removed })))
}

// ================= UI-3e C1：会话别名（B4 T1/T2） =================

/// chat_id 前缀 → kind（"group:xxx"→group，"c2c:xxx"→c2c，其余→c2c 兜底）。
fn chat_kind(chat_id: &str) -> &'static str {
    if chat_id.starts_with("group:") { "group" } else { "c2c" }
}

/// 取 chat_id 冒号后的 openid 段。
fn chat_openid(chat_id: &str) -> &str {
    chat_id.split_once(':').map(|(_, o)| o).unwrap_or(chat_id)
}

/// C1 默认别名（无 manual/auto 记录时的回退显示；不入表，source=default）：
///  - c2c 且 openid==owner → 「主人」
///  - 其余 c2c → 「私聊 · 尾号{openid 末4}」
///  - group → 「群 · 尾号{openid 末4}」（任务书未例举群默认，按同「尾号」口径，报告登记为我的裁定）
fn default_alias(chat_id: &str, owner_openid: &str) -> String {
    let openid = chat_openid(chat_id);
    let tail: String = openid.chars().rev().take(4).collect::<String>().chars().rev().collect();
    match chat_kind(chat_id) {
        "group" => format!("群 · 尾号{tail}"),
        _ if !owner_openid.is_empty() && openid == owner_openid => "主人".to_string(),
        _ => format!("私聊 · 尾号{tail}"),
    }
}

/// GET /api/chats → {items:[{chat_id, kind, alias, source, last_ts}]}。
/// 并集（零新表，复用既有结构）：内存 sessions + chatlog 索引 + memories chat_ids + 别名表。
/// alias 优先级：manual > auto > default。last_ts 取 chatlog 该会话最近一条 t（rfc3339 串，无则 ""）。
async fn list_chats(
    State(state): State<std::sync::Arc<AppState>>,
) -> Json<serde_json::Value> {
    let owner_openid = state.cfg.read().await.owner_openid.clone();
    let data_dir = state.cfg.read().await.data_dir.clone();
    let aliases = state.store.get_chat_aliases();
    let mut ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    // 1) sessions 内存键
    for k in state.sessions.keys().await {
        ids.insert(k);
    }
    // 2) memories chat_ids
    for c in state.store.memory_distinct_chats() {
        if !c.is_empty() { ids.insert(c); }
    }
    // 3) 别名表键
    for (k, _) in aliases.iter() {
        ids.insert(k.clone());
    }
    // 4) chatlog 索引：扫描各日 jsonl，收集 chat_id → 最近 t（同格式 rfc3339 字典序即时间序）
    let mut last_ts: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let dir = chatlog_dir(&data_dir);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        let mut files: Vec<PathBuf> = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("jsonl") {
                files.push(p);
            }
        }
        files.sort();
        for f in files {
            let Ok(content) = std::fs::read_to_string(&f) else { continue };
            for line in content.lines() {
                if line.trim().is_empty() { continue }
                let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
                let Some(cid) = v.get("chat_id").and_then(|x| x.as_str()) else { continue };
                let t = v.get("t").and_then(|x| x.as_str()).unwrap_or("");
                ids.insert(cid.to_string());
                // 同格式 rfc3339 字典序即时间序，取最大
                match last_ts.get_mut(cid) {
                    Some(cur) => { if t > cur.as_str() { *cur = t.to_string(); } }
                    None => { last_ts.insert(cid.to_string(), t.to_string()); }
                }
            }
        }
    }
    let items: Vec<serde_json::Value> = ids.iter().map(|cid| {
        let (alias, source) = match aliases.get(cid) {
            Some(v) => (
                v.get("name").and_then(|s| s.as_str()).unwrap_or("").to_string(),
                v.get("source").and_then(|s| s.as_str()).unwrap_or("manual").to_string(),
            ),
            None => (default_alias(cid, &owner_openid), "default".to_string()),
        };
        serde_json::json!({
            "chat_id": cid,
            "kind": chat_kind(cid),
            "alias": alias,
            "source": source,
            "last_ts": last_ts.get(cid).cloned().unwrap_or_default(),
        })
    }).collect();
    Json(serde_json::json!({ "items": items }))
}

#[derive(Debug, Deserialize)]
struct ChatAliasBody {
    chat_id: String,
    #[serde(default)]
    name: String,
}

/// PUT /api/chats/alias {"chat_id","name"(1..=24)} → 写 source=manual。
async fn put_chat_alias(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<ChatAliasBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if body.chat_id.trim().is_empty() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "chat_id 不能为空".into()));
    }
    let name = body.name.trim();
    let n = name.chars().count();
    if !(1..=24).contains(&n) {
        return Err((axum::http::StatusCode::BAD_REQUEST, "name 需 1~24 字符".into()));
    }
    state.store
        .set_chat_alias(body.chat_id.trim(), name, "manual")
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// DELETE /api/chats/alias {"chat_id"} → 删除手动/自动条目，回退默认（default 或 auto）。
async fn delete_chat_alias(
    State(state): State<std::sync::Arc<AppState>>,
    Json(body): Json<ChatAliasBody>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, String)> {
    if body.chat_id.trim().is_empty() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "chat_id 不能为空".into()));
    }
    let removed = state.store
        .remove_chat_alias(body.chat_id.trim())
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true, "removed": removed })))
}

/// GET /api/mood（M1：返回结算值；M2：滞回标签）。
async fn get_mood(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let (_, _, at) = state.store.get_mood();
    let (v, e, descriptor) = state.mood_view().await;
    Json(serde_json::json!({
        "valence": v, "energy": e,
        "descriptor": descriptor,
        "updated_at": at,
    }))
}

/// PUT /api/mood {"valence","energy"}：校验范围后直写（手动值不受拉扯钳制）+ 记历史 source=manual。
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
    let (lv, le, descriptor) = state.mood_view().await;
    state.store.set_mood_label(descriptor);
    state.store.append_mood_history(now, "manual", lv, le, descriptor);
    Ok(Json(serde_json::json!({
        "valence": lv, "energy": le,
        "descriptor": descriptor,
        "updated_at": now,
    })))
}

/// POST /api/mood/reset：回到基线（直写）+ 记历史 source=reset。
async fn reset_mood(State(state): State<std::sync::Arc<AppState>>) -> Json<serde_json::Value> {
    let now = crate::chat::memory::now_secs();
    let (bv, be) = crate::chat::mood::MOOD_BASELINE;
    state.store.set_mood(bv, be, now);
    let (v, e, at) = state.store.get_mood();
    let descriptor = crate::chat::mood::mood_descriptor(v, e, None);
    state.store.set_mood_label(descriptor);
    state.store.append_mood_history(now, "reset", v, e, descriptor);
    Json(serde_json::json!({
        "valence": v, "energy": e,
        "descriptor": descriptor,
        "updated_at": at,
    }))
}

/// M3：GET /api/mood/history?limit=200（上限钳 500）。
async fn mood_history(
    State(state): State<std::sync::Arc<AppState>>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit: usize = q.get("limit").and_then(|s| s.parse().ok()).unwrap_or(200).clamp(1, 500);
    Json(serde_json::json!({ "items": state.store.mood_history(limit) }))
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
    // UI-3f §3.1：会话过滤 + 尾部游标。chat_id 精确过滤；offset = 在过滤结果尾部之前再往前 N 条
    // （offset=0 ≡ 原行为；offset ≥ 过滤后总行数 → rows 空且 total 不变）。两参数皆空时行为逐字节不变。
    #[serde(default)]
    pub chat_id: Option<String>,
    #[serde(default)]
    pub offset: Option<usize>,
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
    let chat_filter = q.chat_id.as_deref().map(|s| s.trim()).filter(|s| !s.is_empty());
    let mut rows: Vec<serde_json::Value> = Vec::new();
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            // UI-3f §3.1：chat_id 精确过滤（坏行仍跳过；chat_id 键缺失的行不命中过滤）
            if chat_filter.is_some() && v.get("chat_id").and_then(|x| x.as_str()) != chat_filter {
                continue;
            }
            rows.push(v);
        }
    }
    // 过滤后总行数（total 恒为过滤后基数，与 offset/limit 无关）
    let total = rows.len();
    // 尾部游标：offset = 在尾部之前再往前 N 条（offset=0 ≡ 原行为取尾部 limit；
    // offset ≥ total → 区间为空，rows=[] 且 total 不变）。时间线「加载更早」= 累加 offset += limit。
    let offset = q.offset.unwrap_or(0);
    let end = total.saturating_sub(offset);
    let start = end.saturating_sub(limit);
    let rows = &rows[start..end];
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

    // UI3k §3.3：不联网、不依赖真实 git 值（build.rs 非 git 环境注入 "unknown"，断言只查键与类型）
    #[tokio::test]
    async fn version_endpoint_returns_three_keys() {
        let state = test_state().await;
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let body: serde_json::Value =
            reqwest::get(format!("http://{addr}/api/version")).await.unwrap().json().await.unwrap();
        assert!(body.get("version").map(|v| !v.as_str().unwrap_or("").is_empty()).unwrap_or(false));
        assert!(body.get("sha").is_some_and(|v| v.is_string()));
        assert!(body.get("built_at").is_some_and(|v| v.is_string()));
    }

    // ---------- UI3k §4：监听配置与重启（kv listen_cfg 优先级三态 + PUT 校验门禁 + restart 端点门禁） ----------

    /// 三态优先级：kv(panel) > env > default。纯函数直测（不依赖真实 env），覆盖
    /// 面板设置时生效值来自 kv、仅 env 时来自 env（UI-3c A16 原语义：YUWO_PORT 空→整串沿用 cfg、
    /// 非空→"host:port" 且 0=随机）、都无时默认（沿用 cfg listen_addr）。
    #[test]
    fn listen_priority_three_states() {
        // ① 面板设置（kv listen_cfg）→ 来源 panel，env 即便存在也不看
        let p = resolve_listen(Some(r#"{"bind":"0.0.0.0","port":9000}"#), Some("127.0.0.1"), Some("8888"), "127.0.0.1:8787");
        assert_eq!(p, ListenPlan { listen_addr: "0.0.0.0:9000".into(), source: "panel" });
        // ①b kv 坏 JSON / port 越界 → 回退 env 层（PUT 侧 validate 门禁保证正常写入不会坏）
        let p = resolve_listen(Some("{oops"), Some("10.1.1.1"), Some("0"), "127.0.0.1:8787");
        assert_eq!(p.source, "env");
        // ② 仅 env：YUWO_PORT 空/未设 → 整串沿用 cfg listen_addr（原语义零漂移）
        let p = resolve_listen(None, Some("0.0.0.0"), None, "127.0.0.1:8787");
        assert_eq!(p, ListenPlan { listen_addr: "127.0.0.1:8787".into(), source: "env" });
        // ②b 仅 env：YUWO_PORT 非空（含 0 随机端口）→ "YUWO_BIND:YUWO_PORT"
        let p = resolve_listen(None, Some("0.0.0.0"), Some("0"), "127.0.0.1:8787");
        assert_eq!(p, ListenPlan { listen_addr: "0.0.0.0:0".into(), source: "env" });
        // ③ 都无 → default（沿用 cfg listen_addr，其默认 127.0.0.1:8787）
        let p = resolve_listen(None, None, None, "127.0.0.1:8787");
        assert_eq!(p, ListenPlan { listen_addr: "127.0.0.1:8787".into(), source: "default" });
        // split：port "0" = 随机端口语义保留（bind 后 local_addr 得真实值）
        assert_eq!(split_listen_addr("0.0.0.0:0"), ("0.0.0.0".to_string(), 0u16));
        assert_eq!(split_listen_addr("127.0.0.1:8787"), ("127.0.0.1".to_string(), 8787u16));
    }

    /// PUT 校验门禁：非法 bind / port 越界 → 400+原因；合法（含 port 0 随机端口）→ needs_restart + kv 落值。
    #[tokio::test]
    async fn listen_put_validation_and_get_shape() {
        let state = test_state().await;
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        // 非法 bind → 400 且含原因
        let resp = client
            .put(format!("{base}/api/settings/listen"))
            .json(&serde_json::json!({ "bind": "not-an-ip", "port": 8080 }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 合法 IPv4 / 0.0.0.0 / localhost → 放行
        for bind in ["192.168.1.5", "0.0.0.0", "localhost"] {
            let r: serde_json::Value = client
                .put(format!("{base}/api/settings/listen"))
                .json(&serde_json::json!({ "bind": bind, "port": 8080 }))
                .send().await.unwrap().json().await.unwrap();
            assert_eq!(r["ok"], true);
            assert_eq!(r["needs_restart"], true, "bind={bind} 应标记需重启");
        }
        // kv 落值（raw 家族 listen_cfg）
        let kv = state.store.get_raw("listen_cfg").unwrap();
        let v: serde_json::Value = serde_json::from_str(&kv).unwrap();
        assert_eq!(v["bind"], "localhost");
        assert_eq!(v["port"], 8080);
        // GET 形状：effective/source/cfg 三键；kv 写入后来源 = panel、effective = kv 值
        let g: serde_json::Value =
            reqwest::get(format!("{base}/api/settings/listen")).await.unwrap().json().await.unwrap();
        assert_eq!(g["source"], "panel");
        assert_eq!(g["effective"]["bind"], "localhost");
        assert_eq!(g["effective"]["port"], 8080);
        assert_eq!(g["cfg"]["bind"], "localhost");
    }

    /// restart 端点门禁（测试实例 current_exe = cargo test 的测试二进制，spawn 必失败）：
    /// 失败保护路径 = 500 + 原进程继续服务（后续 GET 仍 200，证明没把自己杀了）。
    /// 真实重启行为只在 §4.5 临时实例实测一次，本单测只验证失败保护不 panic、不误退出。
    #[tokio::test]
    async fn restart_endpoint_failsafe_in_test_process() {
        let state = test_state().await;
        let base = serve(state).await;
        let client = reqwest::Client::new();
        let resp = client
            .post(format!("{base}/api/system/restart"))
            .send().await.unwrap();
        // spawn 成功但测试二进制 300ms 内退出（cargo test 收尾）→ confirm_alive 判接管失败 → 500
        assert_eq!(resp.status(), 500, "测试进程内 restart 必须 500（拉起失败保护），实际: {resp:?}");
        // 原进程继续服务：随后 GET /api/state 仍 200
        assert_eq!(reqwest::get(format!("{base}/api/state")).await.unwrap().status(), 200);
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
        assert!(state.master_enabled());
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
        assert!(state.needs_restart());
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
        // UI-3f §3.1：多会话流水（chat_id 过滤 + offset 尾部游标）
        std::fs::write(
            dir.join("2026-11-20.jsonl"),
            "{\"t\":\"t1\",\"chat_id\":\"c2c:A\",\"role\":\"user\",\"text\":\"a1\"}\n\
             {\"t\":\"t2\",\"chat_id\":\"c2c:B\",\"role\":\"user\",\"text\":\"b1\"}\n\
             {\"t\":\"t3\",\"chat_id\":\"c2c:A\",\"role\":\"assistant\",\"text\":\"a2\"}\n\
             {\"t\":\"t4\",\"chat_id\":\"c2c:B\",\"role\":\"user\",\"text\":\"b2\"}\n\
             {\"t\":\"t5\",\"chat_id\":\"c2c:A\",\"role\":\"user\",\"text\":\"a3\"}\n",
        )
        .unwrap();
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog/dates")).await.unwrap().json().await.unwrap();
        assert_eq!(body["dates"], serde_json::json!(["2026-11-20", "2026-11-19", "2026-11-18"]));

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

        // UI-3f §3.1：2026-11-20 共 5 行（c2c:A×3 t1/t3/t5，c2c:B×2 t2/t4）
        // ① chat_id 精确过滤：total = 过滤后基数，rows 全命中该会话
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog?date=2026-11-20&chat_id=c2c:A")).await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 3, "total 应为过滤后基数");
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r["chat_id"] == "c2c:A"), "rows 应全为 c2c:A");
        assert_eq!(rows[0]["text"], "a1", "尾部语义：无 offset 仍取尾部 N=limit(默认500)→全量升序");

        // ② offset=0 ≡ 原行为（limit=2 取尾部 2 行）
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog?date=2026-11-20&chat_id=c2c:A&limit=2&offset=0")).await.unwrap().json().await.unwrap();
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(body["total"], 3);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["text"], "a2");
        assert_eq!(rows[1]["text"], "a3", "尾部 2 条 = a2,a3（原 limit=2 行为逐字节不变）");

        // ③ offset 尾部游标：offset=1 = 尾部往前 1 行（a3 归入「更早」），再取 limit=2 → a1,a2
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog?date=2026-11-20&chat_id=c2c:A&limit=2&offset=1")).await.unwrap().json().await.unwrap();
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(body["total"], 3, "total 不随 offset 变");
        assert_eq!(rows.len(), 2, "end=3-1=2, start=2-2=0 → 2 行");
        assert_eq!(rows[0]["text"], "a1");
        assert_eq!(rows[1]["text"], "a2", "a3 已在第一页尾部，不再重复");
        // offset=2 = 尾部往前 2（a2,a3 归更早），limit=2 → 仅 a1
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog?date=2026-11-20&chat_id=c2c:A&limit=2&offset=2")).await.unwrap().json().await.unwrap();
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "end=3-2=1, start=1-2=0 → 1 行");
        assert_eq!(rows[0]["text"], "a1");

        // ④ offset 超界（≥ 过滤后总数）→ rows 空且 total 不变
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog?date=2026-11-20&chat_id=c2c:B&limit=1&offset=99")).await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 2);
        assert!(body["rows"].as_array().unwrap().is_empty(), "offset 超界应空");

        // ⑤ 无过滤参数：全量 5 行（原行为不变）
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chatlog?date=2026-11-20&limit=50")).await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 5);
        assert_eq!(body["rows"].as_array().unwrap().len(), 5);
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

    /// 预置一张表情（repo + 落盘）并返回其 hash。
    async fn seed_sticker(state: &std::sync::Arc<AppState>, hash: &str, ext: &str, content: &[u8]) {
        state.store.sticker_insert(hash, ext, content.len() as i64, "c2c:U1", "U1", 1);
        let data_dir = state.cfg.read().await.data_dir.clone();
        let sdir = std::path::Path::new(&data_dir).join("stickers");
        std::fs::create_dir_all(&sdir).unwrap();
        std::fs::write(sdir.join(format!("{hash}.{ext}")), content).unwrap();
    }

    #[tokio::test]
    async fn stickers_batch_delete() {
        // GATE-S3：3 张删 2 → count 1 且对应文件已删；含非法 hash → 400
        let state = test_state().await;
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        let h3 = "c".repeat(64);
        seed_sticker(&state, &h1, "png", b"x1").await;
        seed_sticker(&state, &h2, "png", b"x2").await;
        seed_sticker(&state, &h3, "png", b"x3").await;
        assert_eq!(state.store.sticker_count(), 3);
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 删 2 张
        let r: serde_json::Value = client
            .post(format!("{base}/api/stickers/delete_batch"))
            .json(&serde_json::json!({ "hashes": [h1, h2] }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["deleted"], 2);
        assert_eq!(state.store.sticker_count(), 1);
        let data_dir = state.cfg.read().await.data_dir.clone();
        let sdir = std::path::Path::new(&data_dir).join("stickers");
        assert!(!sdir.join(format!("{h1}.png")).exists(), "文件应随删除移除");
        assert!(!sdir.join(format!("{h2}.png")).exists());
        assert!(sdir.join(format!("{h3}.png")).exists(), "未删的保留");
        // 含非法 hash → 400
        let resp = client
            .post(format!("{base}/api/stickers/delete_batch"))
            .json(&serde_json::json!({ "hashes": ["NOTAHASH", h3] }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 空数组 → 400
        let resp = client
            .post(format!("{base}/api/stickers/delete_batch"))
            .json(&serde_json::json!({ "hashes": [] }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
    }

    #[tokio::test]
    async fn stickers_export_import_roundtrip() {
        // GATE-S3：2 张 → export（附件头 + data_b64 可解码）→ 全删 → import → count 2
        // → 再次 import 同批 → imported 0 skipped 2（hash 去重）
        use base64::Engine as _;
        let state = test_state().await;
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        seed_sticker(&state, &h1, "png", b"img1").await;
        seed_sticker(&state, &h2, "gif", b"img2").await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // export
        let resp = reqwest::get(format!("{base}/api/stickers/export")).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert!(resp.headers().get("content-disposition").map(|v| v.to_str().unwrap().contains("attachment; filename=\"yuwo-stickers.json\"")).unwrap_or(false), "导出应带附件头");
        let exp: serde_json::Value = resp.json().await.unwrap();
        let exp_items = exp["items"].as_array().unwrap();
        assert_eq!(exp_items.len(), 2);
        let mut decoded_by_hash = std::collections::HashMap::new();
        for it in exp_items {
            let b64 = it["data_b64"].as_str().unwrap();
            let decoded = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
            decoded_by_hash.insert(it["content_hash"].as_str().unwrap().to_string(), decoded);
        }
        assert_eq!(decoded_by_hash.get(h1.as_str()).unwrap(), b"img1");
        // 全删
        let r: serde_json::Value = client
            .post(format!("{base}/api/stickers/delete_batch"))
            .json(&serde_json::json!({ "hashes": [h1, h2] }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["deleted"], 2);
        assert_eq!(state.store.sticker_count(), 0);
        // import（用导出的 items）
        let import_body = serde_json::json!({ "items": exp["items"].as_array().unwrap() });
        let r: serde_json::Value = client
            .post(format!("{base}/api/stickers/import"))
            .json(&import_body)
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["imported"], 2);
        assert_eq!(r["skipped"], 0);
        assert_eq!(state.store.sticker_count(), 2);
        // 再次 import 同批 → 全部 skip（hash 去重）
        let r: serde_json::Value = client
            .post(format!("{base}/api/stickers/import"))
            .json(&import_body)
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["imported"], 0);
        assert_eq!(r["skipped"], 2);
        assert_eq!(state.store.sticker_count(), 2);
    }

    #[tokio::test]
    async fn stickers_import_bounds() {
        // GATE-S3：非法 ext / 单项超限 / 501 项 → 400
        use base64::Engine as _;
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let b64 = base64::engine::general_purpose::STANDARD.encode(b"x");
        // 非法 ext
        let resp = client
            .post(format!("{base}/api/stickers/import"))
            .json(&serde_json::json!({ "items": [ { "ext": "exe", "data_b64": b64 } ] }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 单项超限（5MB+1）
        let big = vec![0u8; 5 * 1024 * 1024 + 1];
        let big64 = base64::engine::general_purpose::STANDARD.encode(&big);
        let resp = client
            .post(format!("{base}/api/stickers/import"))
            .json(&serde_json::json!({ "items": [ { "ext": "png", "data_b64": big64 } ] }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 501 项
        let items: Vec<serde_json::Value> = (0..501).map(|_| serde_json::json!({ "ext": "png", "data_b64": b64 })).collect();
        let resp = client
            .post(format!("{base}/api/stickers/import"))
            .json(&serde_json::json!({ "items": items }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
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

    /// UI-3m §2.6/§2.7：磁盘版静态路径单测——router 只从传入的 dist 目录供 index.html 与 assets。
    #[cfg(not(feature = "embed-web"))]
    #[tokio::test]
    async fn disk_router_serves_dist_dir() {
        let state = test_state().await;
        let dir = std::env::temp_dir().join(format!(
            "yuwo-dist-test-{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()
        ));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>disk-dist-ok</html>").unwrap();
        std::fs::write(dir.join("assets/app.js"), "console.log('disk-asset-ok')").unwrap();
        let app = router(state, dir.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");
        // SPA 深链接回落 index.html
        let resp = reqwest::get(format!("{base}/expression/stickers")).await.unwrap();
        assert!(resp.status().is_success());
        let html = resp.text().await.unwrap();
        assert!(html.contains("disk-dist-ok"), "SPA fallback 应返回 index.html: {html}");
        // 静态资产 ServeDir
        let resp = reqwest::get(format!("{base}/assets/app.js")).await.unwrap();
        assert!(resp.status().is_success());
        let js = resp.text().await.unwrap();
        assert!(js.contains("disk-asset-ok"), "assets 应由 ServeDir 提供: {js}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// UI-3m §2.7：内置版（--features embed-web）静态路径单测——router 不读磁盘（传占位路径），
    /// GET / 返回编译期嵌入的 index.html，未知资产 404。
    #[cfg(feature = "embed-web")]
    #[tokio::test]
    async fn embed_router_serves_index() {
        let state = test_state().await;
        let app = router(state, PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");
        let resp = reqwest::get(format!("{base}/")).await.unwrap();
        assert!(resp.status().is_success(), "内置版 GET / 应 200");
        let html = resp.text().await.unwrap();
        assert!(html.to_ascii_lowercase().contains("<html"), "应返回嵌入 index.html: {html}");
        let resp = reqwest::get(format!("{base}/assets/definitely-missing-file.js")).await.unwrap();
        assert_eq!(resp.status(), 404, "未知资产应 404（内嵌键集命中失败）");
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

    #[tokio::test]
    async fn keywords_endpoints_crud_and_400() {
        // P5 补测（Q-F1）：POST 合法 → GET 分页 → PUT enabled → DELETE → 四条 400
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // POST 合法
        let r: serde_json::Value = client.post(format!("{base}/api/keywords"))
            .json(&serde_json::json!({ "pattern": "打卡", "reply": "收到打卡" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert!(r["id"].as_i64().unwrap() > 0);
        // GET 分页（插 3 条查 limit=2：total 3、2 条、id 升序）
        for p in ["早", "晚安"] {
            let r: serde_json::Value = client.post(format!("{base}/api/keywords"))
                .json(&serde_json::json!({ "pattern": p, "reply": "hi" }))
                .send().await.unwrap().json().await.unwrap();
            assert_eq!(r["ok"], true);
        }
        let body: serde_json::Value = reqwest::get(format!("{base}/api/keywords?limit=2&offset=0"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 3);
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        let ids: Vec<i64> = items.iter().map(|x| x["id"].as_i64().unwrap()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "id 升序: {ids:?}");
        // PUT /{id}/enabled → {ok:true} 且 GET 反映
        let first_id = ids[0];
        let r: serde_json::Value = client.put(format!("{base}/api/keywords/{first_id}/enabled"))
            .json(&serde_json::json!({ "enabled": false }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/keywords?limit=200&offset=0"))
            .await.unwrap().json().await.unwrap();
        let it = body["items"].as_array().unwrap().iter().find(|x| x["id"] == first_id).unwrap();
        assert_eq!(it["enabled"], false);
        // DELETE → {ok:true} 且列表减一
        let r: serde_json::Value = client.delete(format!("{base}/api/keywords/{first_id}"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/keywords"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 2);
        // 四条 400：pattern 空 / pattern 101 字 / reply 空 / reply 501 字
        let p101 = "词".repeat(101);
        let r501 = "回".repeat(501);
        for payload in [
            serde_json::json!({ "pattern": "", "reply": "r" }),
            serde_json::json!({ "pattern": p101, "reply": "r" }),
            serde_json::json!({ "pattern": "k", "reply": "" }),
            serde_json::json!({ "pattern": "k", "reply": r501 }),
        ] {
            let resp = client.post(format!("{base}/api/keywords")).json(&payload).send().await.unwrap();
            assert_eq!(resp.status(), 400, "payload: {payload}");
        }
    }

    #[tokio::test]
    async fn violations_endpoint_paging() {
        // P5 补测（Q-F1）：插 7 条（acted_at 递增）→ GET limit=3 offset=0 → total 7、3 条、acted_at 最新在前
        let state = test_state().await;
        let now = crate::chat::memory::now_secs();
        for i in 0..7i64 {
            state.store.violation_insert("c2c:013386213FAF6A9A", "U1", "w", "remind", now + i);
        }
        let base = serve(Arc::clone(&state)).await;
        let body: serde_json::Value = reqwest::get(format!("{base}/api/violations?limit=3&offset=0"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(body["total"], 7);
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        let acted: Vec<i64> = items.iter().map(|x| x["acted_at"].as_i64().unwrap()).collect();
        assert!(acted[0] > acted[1] && acted[1] > acted[2], "acted_at 最新在前: {acted:?}");
    }

    #[tokio::test]
    async fn config_group_admin_fields_roundtrip() {
        // P5 补测（Q-F1）：PUT 五字段 → GET 回读一致；非法 punish_mode 回退 remind；cooldown 越界 clamp 上界
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({
                "group_admin_enabled": false, "forbidden_words": "词A,词B",
                "group_punish_mode": "mute", "mute_duration_secs": 3600, "mute_cooldown_secs": 60
            }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["group_admin_enabled"], false);
        assert_eq!(r["forbidden_words"], "词A,词B");
        assert_eq!(r["group_punish_mode"], "mute");
        assert_eq!(r["mute_duration_secs"], 3600);
        assert_eq!(r["mute_cooldown_secs"], 60);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(body["group_admin_enabled"], false);
        assert_eq!(body["forbidden_words"], "词A,词B");
        assert_eq!(body["group_punish_mode"], "mute");
        assert_eq!(body["mute_duration_secs"], 3600);
        assert_eq!(body["mute_cooldown_secs"], 60);
        // 非法 punish_mode → 回退 remind（PUT 响应即热更后 cfg）
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "group_punish_mode": "ban" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["group_punish_mode"], "remind", "非法值应回退 remind");
        let body: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(body["group_punish_mode"], "remind", "GET 回读应为 remind");
        // cooldown 999999 → clamp 上界 86400
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "mute_cooldown_secs": 999999 }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["mute_cooldown_secs"], 86400, "越界应 clamp 上界");
        let body: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(body["mute_cooldown_secs"], 86400);
    }

    #[tokio::test]
    async fn config_quiet_fields_roundtrip_and_400() {
        // GATE-S2：quiet 三字段 PUT/GET 回读一致；非法 HH:MM（quiet_start/quiet_end）→ 400（防静默失效）
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 合法 HH:MM 回读
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "quiet_enabled": true, "quiet_start": "22:30", "quiet_end": "05:15" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["quiet_enabled"], true);
        assert_eq!(r["quiet_start"], "22:30");
        assert_eq!(r["quiet_end"], "05:15");
        let body: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(body["quiet_enabled"], true);
        assert_eq!(body["quiet_start"], "22:30");
        assert_eq!(body["quiet_end"], "05:15");
        // 非法 quiet_start → 400
        let resp = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "quiet_start": "25:00" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "quiet_start 非法应 400");
        let resp = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "quiet_start": "9:00" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "一位小时 HH:MM 非法应 400");
        // 非法 quiet_end → 400
        let resp = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "quiet_end": "07:60" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "quiet_end 非法应 400");
        // 400 后 quiet 字段不应被部分写入（拒绝发生在写 repo 之前）
        let body: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(body["quiet_start"], "22:30", "非法请求不得部分写入 quiet_start");
    }

    #[tokio::test]
    async fn templates_endpoints_list_save_reset_bounds() {
        // GATE-R2：list 全 29 项默认 modified=false；PUT 自定义 → modified=true 且 GET 反映；PUT 空串 → 回默认；未知 key / 501 字 → 400
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // list：29 项、全默认、modified 全 false
        let body: serde_json::Value = reqwest::get(format!("{base}/api/templates")).await.unwrap().json().await.unwrap();
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 29, "注册表 29 项");
        let keys: Vec<&str> = items.iter().map(|x| x["key"].as_str().unwrap()).collect();
        assert!(keys.contains(&"tpl.mod.remind") && keys.contains(&"tpl.help") && keys.contains(&"tpl.meme.list") && keys.contains(&"tpl.tool.phase2fail"));
        assert!(items.iter().all(|x| x["modified"] == false), "未自定义应全 modified=false");
        // 自定义 tpl.mod.remind
        let r: serde_json::Value = client.put(format!("{base}/api/templates"))
            .json(&serde_json::json!({ "key": "tpl.mod.remind", "value": "主人自定义提醒" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["modified"], true, "自定义后应 modified=true");
        assert_eq!(r["value"], "主人自定义提醒");
        assert_eq!(r["default"], "请注意言辞，该内容包含违禁词。");
        let body: serde_json::Value = reqwest::get(format!("{base}/api/templates")).await.unwrap().json().await.unwrap();
        let it = body["items"].as_array().unwrap().iter().find(|x| x["key"] == "tpl.mod.remind").unwrap();
        assert_eq!(it["modified"], true);
        assert_eq!(it["value"], "主人自定义提醒");
        // 重置：PUT 空串 → 回默认 modified=false
        let r: serde_json::Value = client.put(format!("{base}/api/templates"))
            .json(&serde_json::json!({ "key": "tpl.mod.remind", "value": "   " }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["modified"], false, "重置后应 modified=false");
        assert_eq!(r["value"], "请注意言辞，该内容包含违禁词。");
        // 未知 key → 400
        let resp = client.put(format!("{base}/api/templates"))
            .json(&serde_json::json!({ "key": "tpl.nope", "value": "x" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // R-c2：缺 value 字段 → 400（显式空串仍是合法重置，上面已验证）
        let resp = client.put(format!("{base}/api/templates"))
            .json(&serde_json::json!({ "key": "tpl.help" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        let resp = client.put(format!("{base}/api/templates"))
            .json(&serde_json::json!({ "key": "tpl.help", "value": null }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 501 字 → 400
        let long = "字".repeat(501);
        let resp = client.put(format!("{base}/api/templates"))
            .json(&serde_json::json!({ "key": "tpl.help", "value": long }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 模板与 cfg.* 隔离：GET /api/config 无 tpl 字段
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert!(cfg.get("templates").is_none() && cfg.get("tpl.help").is_none(), "模板键不得混入 config 视图");
    }

    /// UI3p B4 §10.2：/api/texts/generate SSE 端到端——
    /// ① 未配 LLM → 400；未知 key → 400；② 指定 2 个 key → SSE 2 条 item 事件 + done；
    /// ③ 草稿落 tpl_draft.*（不覆盖 tpl.* 生效值）；④ drafts GET 列出 + DELETE 单删；⑤ 单飞 409。
    #[tokio::test]
    async fn texts_generate_sse_drafts_and_guards() {
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // ① 未配 LLM（test_state 默认可能已配 → 显式置 None）→ 400
        *state.llm.write().await = None;
        let resp = client.post(format!("{base}/api/texts/generate"))
            .json(&serde_json::json!({ "keys": ["tpl.ping"] }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "LLM 未配置应 400");
        // 绑 mock LLM
        let (llm_base, seen) = spawn_llm_mock("主人你好呀，今天也要开心～").await;
        bind_llm(&state, &llm_base).await;
        // 未知 key → 400
        let resp = client.post(format!("{base}/api/texts/generate"))
            .json(&serde_json::json!({ "keys": ["tpl.nope"] }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "未知 key 应 400");
        // ② 2 key 生成：读全量 SSE 文本
        let body = client.post(format!("{base}/api/texts/generate"))
            .json(&serde_json::json!({ "keys": ["tpl.ping", "tpl.remember.ok"] }))
            .send().await.unwrap().text().await.unwrap();
        let items = body.matches("event: item").count();
        assert_eq!(items, 2, "恰 2 条 item 事件: {body}");
        assert!(body.contains("event: done"), "含 done 事件: {body}");
        assert!(body.contains("\"key\":\"tpl.ping\""), "item 含 key: {body}");
        assert!(body.contains("主人你好呀"), "item 含草稿正文: {body}");
        assert!(body.contains("\"valid\":true"), "合法草稿 valid=true: {body}");
        let calls = seen.lock().unwrap().len();
        assert_eq!(calls, 2, "逐条一请求（2 key = 2 次 LLM）");
        // ③ 草稿存 tpl_draft.*；生效值未被覆盖
        let draft = state.store.get_raw("tpl_draft.tpl.ping").unwrap();
        assert!(draft.contains("主人你好呀"), "草稿落 kv: {draft}");
        assert_eq!(state.store.get_raw("tpl.ping"), None, "tpl.ping 生效值未被覆盖（原样默认）");
        let t: serde_json::Value = reqwest::get(format!("{base}/api/templates")).await.unwrap().json().await.unwrap();
        let ping = t["items"].as_array().unwrap().iter().find(|x| x["key"] == "tpl.ping").unwrap();
        assert_eq!(ping["value"], "pong", "模板列表仍为默认值");
        // ④ drafts GET 列出 2 项；DELETE 单删
        let d: serde_json::Value = reqwest::get(format!("{base}/api/texts/drafts")).await.unwrap().json().await.unwrap();
        assert_eq!(d["items"].as_array().unwrap().len(), 2, "2 条草稿");
        let del: serde_json::Value = client.delete(format!("{base}/api/texts/drafts/tpl.ping")).send().await.unwrap().json().await.unwrap();
        assert_eq!(del["ok"], true);
        let d: serde_json::Value = reqwest::get(format!("{base}/api/texts/drafts")).await.unwrap().json().await.unwrap();
        assert_eq!(d["items"].as_array().unwrap().len(), 1, "删 1 剩 1");
        // ⑤ 单飞：占用中 → 409
        state.texts_gen_busy.store(true, std::sync::atomic::Ordering::SeqCst);
        let resp = client.post(format!("{base}/api/texts/generate"))
            .json(&serde_json::json!({ "keys": ["tpl.ping"] }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 409, "单飞并发应 409");
        state.texts_gen_busy.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// UI3r G2 §2.2：校验前剥离出站标记（[[ / ]] / |||）+ 未知占位符自动重试 1 次（原因附进提示词）。
    #[tokio::test]
    async fn texts_generate_strip_and_retry() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let state = test_state().await;
        // 序列 mock：第1答 tpl.ping（含裸标记 → 剥离后合法）；第2答 tpl.meme.list 未知占位符（触发重试）；
        // 第3答重试成功（合法 {count}）。
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = Arc::clone(&seen);
        let idx = Arc::new(AtomicUsize::new(0));
        let idx2 = Arc::clone(&idx);
        let replies = Arc::new(vec![
            "[[好呀]] 主人".to_string(),
            "共 {foo} 张".to_string(),
            "共 {count} 张".to_string(),
        ]);
        let app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                let i = idx2.fetch_add(1, Ordering::SeqCst);
                let replies = Arc::clone(&replies);
                async move {
                    seen.lock().unwrap().push(body);
                    let content = replies.get(i).cloned().unwrap_or_else(|| replies.last().cloned().unwrap_or_default());
                    Json(serde_json::json!({
                        "choices": [{ "message": { "content": content } }],
                        "usage": { "prompt_tokens": 9, "completion_tokens": 5 }
                    }))
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        bind_llm(&state, &format!("http://{addr}")).await;
        let base = serve(Arc::clone(&state)).await;
        // §2.1 记忆面：seed 3 条（gen_messages 仅取前 3 作口吻参考 + 明示不写入文案）
        let now = crate::chat::memory::now_secs();
        for c in ["喜欢猫", "住在海边", "爱吃鱼"] {
            state.store.memory_insert(c, "c2c:U1", 1.0, now, 100);
        }
        let client = reqwest::Client::new();
        let body = client.post(format!("{base}/api/texts/generate"))
            .json(&serde_json::json!({ "keys": ["tpl.ping", "tpl.meme.list"] }))
            .send().await.unwrap().text().await.unwrap();
        assert!(body.contains("\"generated\":2"), "2 条合法: {body}");
        assert!(body.contains("\"invalid\":0"), "无 invalid: {body}");
        // 剥离后草稿（裸标记已去）
        let ping_draft = state.store.get_raw("tpl_draft.tpl.ping").unwrap();
        assert_eq!(ping_draft, "好呀 主人", "标记剥离后落库");
        assert!(!ping_draft.contains("[[") && !ping_draft.contains("]]"));
        // 重试成功草稿
        let list_draft = state.store.get_raw("tpl_draft.tpl.meme.list").unwrap();
        assert_eq!(list_draft, "共 {count} 张");
        // 调用 3 次（ping 1 + meme.list 2：初次 + 重试）
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 3, "未知占位符触发 1 次重试");
        // 第 3 次请求的 user 提示词含上次被拒原因
        let retry_user = reqs[2]["messages"][1]["content"].as_str().unwrap();
        assert!(retry_user.contains("上次输出被拒原因"), "重试提示附原因: {retry_user}");
        assert!(retry_user.contains("未知占位符 {foo}"), "原因含占位符错误: {retry_user}");
        // §2.1 提示词：档案要点段（test_state 默认空档 → 不出现段；记忆注入 ≤3 且带提示）
        let first_user = reqs[0]["messages"][1]["content"].as_str().unwrap();
        assert!(first_user.contains("不要把记忆内容写进文案"), "记忆提示语: {first_user}");
    }

    /// UI3r G2 §2.2：占位符重试仍失败 → invalid 带原因（不落草稿、不多试）。
    #[tokio::test]
    async fn texts_generate_retry_still_invalid() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let state = test_state().await;
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = Arc::clone(&seen);
        let idx = Arc::new(AtomicUsize::new(0));
        let idx2 = Arc::clone(&idx);
        let app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                let i = idx2.fetch_add(1, Ordering::SeqCst);
                async move {
                    seen.lock().unwrap().push(body);
                    let _ = i;
                    Json(serde_json::json!({
                        "choices": [{ "message": { "content": "共 {bogus} 张" } }],
                        "usage": { "prompt_tokens": 9, "completion_tokens": 5 }
                    }))
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        bind_llm(&state, &format!("http://{addr}")).await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let body = client.post(format!("{base}/api/texts/generate"))
            .json(&serde_json::json!({ "keys": ["tpl.meme.list"] }))
            .send().await.unwrap().text().await.unwrap();
        assert!(body.contains("\"valid\":false"), "仍失败 → invalid: {body}");
        assert!(body.contains("未知占位符 {bogus}"), "带原因: {body}");
        assert!(body.contains("\"invalid\":1"), "done 计数: {body}");
        assert_eq!(seen.lock().unwrap().len(), 2, "初次 + 重试 1 次 = 2 请求（不多试）");
        assert!(state.store.get_raw("tpl_draft.tpl.meme.list").is_none(), "invalid 不落草稿");
    }

    #[tokio::test]
    async fn providers_save_desensitize_and_keep_key() {
        // O-F3：脱敏回显（has_api_key、无明文）；api_key 留空 = 保留原值；builtin 不可删改；空 id/name → 400
        let state = test_state().await;
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // 首存：带 key
        let r: serde_json::Value = client.post(format!("{base}/api/providers"))
            .json(&serde_json::json!({ "items": [
                { "id": "p1", "name": "P1", "base_url": "http://p1", "api_key": "KEY_P1", "context_window": 1, "vision": false, "supports_image_gen": false, "models": [] },
                { "id": "builtin-edge-tts", "name": "试图改名", "base_url": "http://x", "api_key": "X", "context_window": 0, "vision": false, "supports_image_gen": false, "models": [] }
            ]}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        // GET：脱敏
        let body: serde_json::Value = reqwest::get(format!("{base}/api/providers")).await.unwrap().json().await.unwrap();
        let items = body["items"].as_array().unwrap();
        assert_eq!(items.len(), 2, "builtin-edge-tts 应被保留");
        let p1 = items.iter().find(|x| x["id"] == "p1").unwrap();
        assert_eq!(p1["has_api_key"], true);
        assert!(p1.get("api_key").is_none(), "响应不得含明文 key");
        let builtin = items.iter().find(|x| x["id"] == "builtin-edge-tts").unwrap();
        assert_eq!(builtin["name"], "Edge TTS（内置）", "builtin 不可改名");
        assert_eq!(builtin["base_url"], "", "builtin 不可改 base_url");
        // 二存：p1 api_key 留空 → 保留原值
        let r: serde_json::Value = client.post(format!("{base}/api/providers"))
            .json(&serde_json::json!({ "items": [
                { "id": "p1", "name": "P1", "base_url": "http://p1", "api_key": "", "context_window": 1, "vision": false, "supports_image_gen": false, "models": [] }
            ]}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/providers")).await.unwrap().json().await.unwrap();
        let items = body["items"].as_array().unwrap();
        let p1 = items.iter().find(|x| x["id"] == "p1").unwrap();
        assert_eq!(p1["has_api_key"], true, "留空应保留原 key");
        // 二存省略了 builtin 提交行 → builtin 仍应保留（P-c1 缺口回归断言）
        assert!(items.iter().any(|x| x["id"] == "builtin-edge-tts"), "省略提交后 builtin 仍应保留");
        // 空 name → 400
        let resp = client.post(format!("{base}/api/providers"))
            .json(&serde_json::json!({ "items": [ { "id": "p2", "name": "", "base_url": "", "api_key": "", "context_window": 0, "vision": false, "supports_image_gen": false, "models": [] } ]}))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
    }

    #[tokio::test]
    async fn providers_has_api_key_empty_and_filled() {
        // UI-3j Z1 §1.7：has_api_key = 非空判定（空串 false / 非空 true），钉住既有语义
        let state = test_state().await;
        state.store.providers_set(&[
            serde_json::json!({"id":"pk-empty","name":"E","base_url":"http://pk-e","api_key":"","context_window":0,"vision":false,"supports_image_gen":false,"models":[]}),
            serde_json::json!({"id":"pk-full","name":"F","base_url":"http://pk-f","api_key":"K123","context_window":0,"vision":false,"supports_image_gen":false,"models":[]}),
        ]);
        let base = serve(state).await;
        let body: serde_json::Value = reqwest::get(format!("{base}/api/providers")).await.unwrap().json().await.unwrap();
        let items = body["items"].as_array().unwrap();
        let empty = items.iter().find(|x| x["id"] == "pk-empty").unwrap();
        assert_eq!(empty["has_api_key"], false, "空 key → has_api_key=false");
        let full = items.iter().find(|x| x["id"] == "pk-full").unwrap();
        assert_eq!(full["has_api_key"], true, "非空 key → has_api_key=true");
        // 响应体不得含明文 key
        assert!(empty.get("api_key").is_none() && full.get("api_key").is_none());
    }

    #[tokio::test]
    async fn providers_bindings_hot_apply_and_400() {
        // O-F3：llm 绑定后 cfg 热更（base/key 变化）；绑定不存在 id → 400；image 绑定不污染 cfg.image_gen_base_url
        let state = test_state().await;
        state.store.providers_set(&[
            serde_json::json!({"id":"prov-a","name":"A","base_url":"http://prov-a","api_key":"KEY_A","context_window":0,"vision":false,"supports_image_gen":true,"models":["ma"]}),
        ]);
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // 绑定 llm=prov-a → cfg 热更
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "prov-a", "llm_model": "ma" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["llm_base_url"], "http://prov-a", "llm 绑定应热更 base");
        assert_eq!(cfg["llm_model"], "ma");
        // has_llm_api_key 仍为 true（key 来自供应商）
        assert_eq!(cfg["has_llm_api_key"], true);
        // 绑定 image=prov-a → binding kv 正确，cfg.image_gen_base_url 不被污染（O-F1：binding 是唯一真相）
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "image": "prov-a", "image_model": "ma" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["image"], "prov-a");
        assert_eq!(b["image_model"], "ma");
        // 绑定不存在 id → 400
        let resp = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "no-such" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
    }

    #[tokio::test]
    async fn image_test_endpoint_paths() {
        // O-F3：image/test ok（mock images）/100 字上限/出站 prompt 含 [已脱敏]
        let state = test_state().await;
        // mock images 端点
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = std::sync::Arc::clone(&seen);
        let images_app = Router::new().route(
            "/v1/images/generations",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let seen = std::sync::Arc::clone(&seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({ "data": [ { "b64_json": "" } ] }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let images_addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, images_app).await.unwrap() });
        state.cfg.write().await.image_gen_base_url = format!("http://{images_addr}");
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // ok 路径（带 secret 的 prompt → 出站应脱敏）；secret 取 test_state 预置的 app_secret
        let secret = "SEC1";
        let r: serde_json::Value = client.post(format!("{base}/api/image/test"))
            .json(&serde_json::json!({ "prompt": format!("画一只猫 {secret}") }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        let req_body = seen.lock().unwrap().last().unwrap()["prompt"].as_str().unwrap().to_string();
        assert!(req_body.contains("[已脱敏]"), "出站 prompt 应脱敏: {req_body}");
        assert!(!req_body.contains(secret), "出站 prompt 不得含明文 secret");
        // 100 字上限
        let long = "字".repeat(101);
        let r: serde_json::Value = client.post(format!("{base}/api/image/test"))
            .json(&serde_json::json!({ "prompt": long }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("100"));
        // 空 prompt
        let r: serde_json::Value = client.post(format!("{base}/api/image/test"))
            .json(&serde_json::json!({ "prompt": "  " }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], false);
    }

    #[tokio::test]
    async fn providers_unbind_falls_back() {
        // 4.1 解绑：llm 传空串 = 清除绑定 kv；cfg 回落（binding 清空后 llm base 回 effective 值）
        let state = test_state().await;
        state.store.providers_set(&[
            serde_json::json!({"id":"prov-a","name":"A","base_url":"http://prov-a","api_key":"KEY_A","context_window":0,"vision":false,"supports_image_gen":true,"models":["ma"]}),
        ]);
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // 先绑定
        let _: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "prov-a" }))
            .send().await.unwrap().json().await.unwrap();
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["llm_base_url"], "http://prov-a");
        // 解绑（llm 空串）
        let _: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "" }))
            .send().await.unwrap().json().await.unwrap();
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["llm"], "", "解绑后 binding 应为空");
        // cfg 回落：解绑后 llm_base_url 不再是 prov-a
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_ne!(cfg["llm_base_url"], "http://prov-a", "解绑后应回落");
    }

    #[tokio::test]
    async fn providers_test_endpoint_mock() {
        // 4.1 test 端点：chat 探测 ok / 401 / 不可达 三形态
        let state = test_state().await;
        let ok_app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(|| async { Json(serde_json::json!({ "choices": [] })) }),
        );
        let ok_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ok_addr = ok_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(ok_listener, ok_app).await.unwrap() });
        let unauth_app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(|| async { (axum::http::StatusCode::UNAUTHORIZED, "bad key") }),
        );
        let unauth_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let unauth_addr = unauth_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(unauth_listener, unauth_app).await.unwrap() });
        state.store.providers_set(&[
            serde_json::json!({"id":"pok","name":"OK","base_url":format!("http://{ok_addr}"),"api_key":"k","context_window":0,"vision":false,"supports_image_gen":false,"models":["m1"]}),
            serde_json::json!({"id":"p401","name":"UNAUTH","base_url":format!("http://{unauth_addr}"),"api_key":"bad","context_window":0,"vision":false,"supports_image_gen":false,"models":["m1"]}),
            serde_json::json!({"id":"pdead","name":"DEAD","base_url":"http://127.0.0.1:1","api_key":"k","context_window":0,"vision":false,"supports_image_gen":false,"models":["m1"]}),
        ]);
        let base = serve(state).await;
        let client = reqwest::Client::new();
        let r: serde_json::Value = client.post(format!("{base}/api/providers/pok/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert!(r["latency_ms"].as_u64().is_some());
        let r: serde_json::Value = client.post(format!("{base}/api/providers/p401/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("401"), "{r}");
        let r: serde_json::Value = client.post(format!("{base}/api/providers/pdead/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], false);
    }

    /// B7（UI3n）：test 探针模型优先级 = 显式 ?model > 该供应商绑定模型（llm/image/vision slot 且 binding model 非空）> models[0]；响应回 probe_model。
    #[tokio::test]
    async fn providers_test_probe_model_precedence() {
        let state = test_state().await;
        let (base_url, seen) = spawn_vision_mock("ok").await;
        state.store.providers_set(&[
            serde_json::json!({"id":"pmod","name":"MOD","base_url":base_url,"api_key":"k","context_window":0,"vision":false,"supports_image_gen":false,"models":["slow1","fast2"]}),
        ]);
        let state = Arc::clone(&state);
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // 1) 未绑定无显式：探针 = models[0]
        let r: serde_json::Value = client.post(format!("{base}/api/providers/pmod/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["probe_model"], "slow1");
        {
            let bodies = seen.lock().unwrap();
            assert_eq!(bodies[0]["model"], "slow1");
        }
        // 2) 显式 ?model=fast2：显式优先于 models[0]
        let r: serde_json::Value = client.post(format!("{base}/api/providers/pmod/test?model=fast2"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["probe_model"], "fast2");
        {
            let bodies = seen.lock().unwrap();
            assert_eq!(bodies[1]["model"], "fast2");
        }
        // 3) 绑定 llm=pmod 且 llm_model=fast2：绑定模型优先于 models[0]
        let _: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "pmod", "llm_model": "fast2" }))
            .send().await.unwrap().json().await.unwrap();
        let r: serde_json::Value = client.post(format!("{base}/api/providers/pmod/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["probe_model"], "fast2", "绑定模型应优先于 models[0]");
        {
            let bodies = seen.lock().unwrap();
            assert_eq!(bodies[2]["model"], "fast2");
        }
        // 4) 显式 > 绑定：绑定 fast2 时传 ?model=slow1 → slow1
        let r: serde_json::Value = client.post(format!("{base}/api/providers/pmod/test?model=slow1"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["probe_model"], "slow1");
    }

    #[tokio::test]
    async fn providers_import_export_roundtrip() {
        // 4.1 导入（合法/非法）+ 导出（含明文 key，Content-Disposition）
        let state = test_state().await;
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // 非法：缺 name → 400
        let resp = client.post(format!("{base}/api/providers/import"))
            .json(&serde_json::json!({ "items": [ { "id": "x", "base_url": "http://x", "api_key": "", "context_window": 0, "vision": false, "supports_image_gen": false, "models": [] } ]}))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 合法导入
        let r: serde_json::Value = client.post(format!("{base}/api/providers/import"))
            .json(&serde_json::json!({ "items": [ { "id": "imp1", "name": "Imported", "base_url": "http://imp", "api_key": "KEY_IMP", "context_window": 8, "vision": false, "supports_image_gen": false, "models": [] } ]}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        // 导出：附件头 + 明文 key（决策 2：本机自用迁移必需）
        let resp = reqwest::get(format!("{base}/api/providers/export")).await.unwrap();
        assert!(resp.headers()["content-disposition"].to_str().unwrap().contains("yuwo-providers.json"));
        let body: serde_json::Value = resp.json().await.unwrap();
        let items = body["items"].as_array().unwrap();
        let imp1 = items.iter().find(|x| x["id"] == "imp1").unwrap();
        assert_eq!(imp1["api_key"], "KEY_IMP", "导出应含明文 key（迁移必需）");
    }

    /// mock vision 端点：/v1/chat/completions 返回可编程描述文本，记录收到的 body。
    async fn spawn_vision_mock(desc: &str) -> (String, Arc<std::sync::Mutex<Vec<serde_json::Value>>>) {
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = Arc::clone(&seen);
        let desc = desc.to_string();
        let app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                let desc = desc.clone();
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({ "choices": [ { "message": { "content": desc } } ] }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    /// GATE-T：describe 成功路径 — mock vision 端点断言 data URI 可解码回文件字节、system 含"表情包"；
    /// 未绑定 → 400 明确引导（mock 收 0 请求）；vision 失败 → {ok:false, error}。
    #[tokio::test]
    async fn sticker_describe_three_paths() {
        use base64::Engine as _;
        let state = test_state().await;
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        seed_sticker(&state, &h2, "gif", b"imgB").await;
        // UI3p B6：本测试验「gif 单张拒绝（skip 语义）」→ 显式设 skip（默认 compose 会抽帧）
        state.store.set("sticker_gif_label_mode", "skip").unwrap();
        // 双空格 + 目录投毒标记 → 消毒后应为 "猫咪 卖萌1结尾"（压缩空格、剥离标记）
        let (vbase, seen) = spawn_vision_mock("猫咪  卖萌[[表情:1]]结尾").await;
        let state = Arc::clone(&state);
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        // 1) 未绑定 → 400 明确引导，且未触网
        let resp = client
            .post(format!("{base}/api/stickers/{h1}/describe"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        let t = resp.text().await.unwrap();
        assert!(t.contains("未绑定视觉模型"), "{t}");
        assert_eq!(seen.lock().unwrap().len(), 0, "未绑定不得触网");
        // 2) 绑定 vision 供应商 → 成功：mock body data URI 解码 == 文件字节 + system 含"表情包" + 描述已消毒落库
        state.store.providers_set(&[
            serde_json::json!({"id":"pvis","name":"VIS","base_url":vbase,"api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":["vm1"]}),
        ]);
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "vision": "pvis" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let r: serde_json::Value = client
            .post(format!("{base}/api/stickers/{h1}/describe"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["description"], "猫咪 卖萌1结尾", "描述应消毒（标记剥离+空格压缩+换行折叠）");
        assert_eq!(state.store.sticker_get(&h1).unwrap().description, "猫咪 卖萌1结尾", "描述应落库");
        // 断言块独立作用域：MutexGuard 在此 drop（后续 describe_missing 会再次触发 mock 取锁，持锁跨步会自死锁）
        {
            let bodies = seen.lock().unwrap();
            assert_eq!(bodies.len(), 1, "绑定后仅 1 次 vision 调用");
            let b = &bodies[0];
            let content = b["messages"][1]["content"].as_array().unwrap();
            let img = content.iter().find(|x| x["type"] == "image_url").unwrap();
            let url = img["image_url"]["url"].as_str().unwrap();
            assert!(url.starts_with("data:image/png;base64,"), "应为 png data URI: {url}");
            let b64_part = &url.as_bytes()[b"data:image/png;base64,".len()..];
            let decoded = base64::engine::general_purpose::STANDARD.decode(b64_part).unwrap();
            assert_eq!(decoded, b"imgA", "data URI 解码应等于文件字节");
            assert!(b["messages"][0]["content"].as_str().unwrap().contains("表情包"), "system 应含表情包指令");
            assert_eq!(b["model"], "vm1", "binding_model 空 → 供应商 models 首项");
            assert_eq!(b["max_tokens"], 100);
        }
        // 3) describe_missing 已移除（U-T-c1）：批量打标走 label_queue 队列（worker 测试覆盖）；
        // 此处断言旧端点 405（路径在 bindings 语义下不再挂 POST handler）；
        // §2：gif（h2）单张打标被拒 400「动图暂不支持自动打标」，vision 仍只被 png 调用 1 次
        let resp = client
            .post(format!("{base}/api/stickers/describe_missing"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 405, "describe_missing 已移除（T-c1）");
        let resp = client
            .post(format!("{base}/api/stickers/{h2}/describe"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "§2 gif 单张打标应 400");
        let t = resp.text().await.unwrap();
        assert_eq!(t, "动图暂不支持自动打标", "§2 逐字文案: {t}");
        assert_eq!(state.store.sticker_get(&h2).unwrap().description, "", "gif 不得写描述");
        assert_eq!(seen.lock().unwrap().len(), 1, "vision 只应被 png 调用 1 次");
        // 4) 失败路径：vision 端点 500 → 500 错误串（含 HTTP 500）且不写库
        let state2 = test_state().await;
        let h3 = "c".repeat(64);
        seed_sticker(&state2, &h3, "png", b"imgC").await;
        let dead_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let dead_app = Router::new()
            .route("/v1/chat/completions", axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let ds = Arc::clone(&dead_seen);
                async move {
                    ds.lock().unwrap().push(body);
                    (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "boom" })))
                }
            }));
        let dl = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let daddr = dl.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(dl, dead_app).await.unwrap() });
        state2.store.providers_set(&[
            serde_json::json!({"id":"pdead","name":"DEAD","base_url":format!("http://{daddr}"),"api_key":"k","context_window":0,"vision":true,"supports_image_gen":false,"models":["dm"]}),
        ]);
        let base2 = serve(state2.clone()).await;
        let _: serde_json::Value = client.put(format!("{base2}/api/providers/bindings"))
            .json(&serde_json::json!({ "vision": "pdead" }))
            .send().await.unwrap().json().await.unwrap();
        let resp = client
            .post(format!("{base2}/api/stickers/{h3}/describe"))
            .send().await.unwrap();
        assert_eq!(resp.status(), 500, "vision 失败应 500");
        let t = resp.text().await.unwrap();
        assert!(t.contains("HTTP 500"), "错误串应含 HTTP 500: {t}");
        assert_eq!(state2.store.sticker_get(&h3).unwrap().description, "", "失败不得写库");
    }

    /// GATE-T：vision 绑定/解绑回读 + catalog_enabled PUT/GET 回读。
    #[tokio::test]
    async fn vision_bindings_roundtrip_and_catalog_flag() {
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 默认：未绑定
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["vision"], "");
        assert_eq!(b["vision_model"], "");
        // 供应商（vision 标注，models 两项）
        state.store.providers_set(&[
            serde_json::json!({"id":"pvis","name":"VIS","base_url":"http://vis","api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":["vm1","vm2"]}),
        ]);
        // 绑定 + 指定模型 → 回读一致
        let _: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "vision": "pvis", "vision_model": "vm2" }))
            .send().await.unwrap().json().await.unwrap();
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["vision"], "pvis");
        assert_eq!(b["vision_model"], "vm2");
        // 绑定不存在 id → 400
        let resp = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "vision": "no-such" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "vision 绑定不存在 id 应 400");
        // 解绑（空串）→ 回读空串
        let _: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "vision": "" }))
            .send().await.unwrap().json().await.unwrap();
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["vision"], "");
        // catalog_enabled 默认 true（test_state）→ PUT false → 回读
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["sticker_catalog_enabled"], true, "默认应开启");
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "sticker_catalog_enabled": false }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["sticker_catalog_enabled"], false);
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["sticker_catalog_enabled"], false);
    }

    // ---------- U 轮：打标队列 worker 与 API ----------

    /// 可编程 vision mock：按调用次数返回（次数 → desc_or_status 序列，末项之后重复末项）。
    /// items 元素：Ok(描述串) 或 Err(status_code)。
    async fn spawn_vision_mock_seq(script: Vec<Result<String, u16>>) -> (String, Arc<std::sync::Mutex<Vec<serde_json::Value>>>) {
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = Arc::clone(&seen);
        let script = Arc::new(std::sync::Mutex::new(script));
        let app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                let script = Arc::clone(&script);
                async move {
                    // 按调用序前进：第 n 次请求取 script[n]，超出脚本长度 → 复用末项
                    let item = {
                        let call = {
                            let mut s = seen.lock().unwrap();
                            s.push(body);
                            s.len() - 1
                        };
                        let q = script.lock().unwrap();
                        q.get(call).or_else(|| q.last()).unwrap_or(&Err(500)).clone()
                    };
                    match item {
                        Ok(d) => axum::response::IntoResponse::into_response(
                            Json(serde_json::json!({ "choices": [ { "message": { "content": d } } ] })),
                        ),
                        Err(code) => (
                            axum::http::StatusCode::from_u16(code).unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR),
                            Json(serde_json::json!({ "error": { "message": "rate limited" } })),
                        )
                            .into_response(),
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    /// 为 state 绑定 vision 供应商（指向给定 base）。
    fn bind_vision(state: &std::sync::Arc<AppState>, base: &str, id: &str) {
        state.store.providers_set(&[
            serde_json::json!({"id":id,"name":id,"base_url":base,"api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":["vm1"]}),
        ]);
        let _ = state.store.set("providers.binding.vision", id);
    }

    /// GATE-U2：enqueue 2 张未标注 → worker → png 行 done、description 落库、sticker_catalog 吸收；
    /// §2：gif 行动图兜底 → skipped（原因「动图暂不支持自动打标」），不发 vision、不计失败。
    #[tokio::test]
    async fn worker_processes_queue() {
        let state = test_state().await;
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        seed_sticker(&state, &h2, "gif", b"imgB").await;
        // UI3p B6：本测试验「gif 行 worker 置 skipped」→ 显式设 skip（默认 compose 会抽帧打标）
        state.store.set("sticker_gif_label_mode", "skip").unwrap();
        let (vbase, _seen) = spawn_vision_mock("描述甲").await;
        bind_vision(&state, &vbase, "pvis");
        let (q, s) = state.store.label_enqueue_many(&[h1.clone(), h2.clone()], crate::chat::memory::now_secs());
        assert_eq!((q, s), (2, 0));
        // worker 短参后台消费
        let st = Arc::clone(&state);
        tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 10, 10).await });
        // 轮询 ≤5s 断言 png 行 done + gif 行 skipped（worker 兜底不耗配额）
        let mut ok = false;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let (p, r, f, d, sk) = state.store.label_stats();
            if (p, r, f, d, sk) == (0, 0, 0, 1, 1) {
                ok = true;
                break;
            }
        }
        assert!(ok, "5s 内 png 应 done、gif 应 skipped: {:?}", state.store.label_stats());
        assert_eq!(state.store.sticker_get(&h1).unwrap().description, "描述甲");
        assert_eq!(state.store.sticker_get(&h2).unwrap().description, "", "gif 描述应保持空");
        let g = state.store.label_list_recent(10).into_iter().find(|x| x.hash == h2).unwrap();
        assert_eq!(g.status, "skipped", "gif 行应 skipped 终态");
        assert_eq!(g.error, "动图暂不支持自动打标", "§2 逐字文案");
        let cat = state.store.sticker_catalog(10);
        assert_eq!(cat.len(), 1, "目录应只吸收 png（gif 无描述不入目录）");
    }

    /// V1（UI3l）：视觉路线运行时热切——vision 端点「binding 现读现裁决」，无运行时缓存（对照 §1 LLM 需
    /// reload_routes）：绑定 A 的 worker 命中 A；不重启改绑 B → 下一个任务即时命中 B（同一 worker 进程）。
    /// 追加：绑定到无 models 的视觉供应商 → resolve_vision_endpoint 回退链第 1 层「供应商 models 首项」
    /// 落空为模型空串（vision.rs:30-40），describe 400 判失败；retry_failed 重解析路线（worker 每任务
    /// 现读 binding，labeler.rs:56-63）后成功。
    #[tokio::test]
    async fn vision_binding_hot_switch_no_restart() {
        let state = test_state().await;
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        let h3 = "c".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        seed_sticker(&state, &h2, "png", b"imgB").await;
        seed_sticker(&state, &h3, "png", b"imgC").await;
        // A / B 两个独立 vision mock（各收请求计数）+ 一个恒 500 mock（供无模型供应商指认回退层落点）
        let (vbase_a, seen_a) = spawn_vision_mock("来自A").await;
        let (vbase_b, _seen_b) = spawn_vision_mock("来自B").await;
        let five_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let five_seen2 = Arc::clone(&five_seen);
        let five_app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let fs = Arc::clone(&five_seen2);
                async move {
                    fs.lock().unwrap().push(body);
                    (axum::http::StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "no vision model" })))
                }
            }),
        );
        let fl = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let faddr = fl.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(fl, five_app).await.unwrap() });
        let fbase = format!("http://{faddr}");
        // 1) 绑 A → worker 命中 A
        state.store.providers_set(&[
            serde_json::json!({"id":"pA","name":"A","base_url":vbase_a,"api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":["vm1"]}),
            serde_json::json!({"id":"pB","name":"B","base_url":vbase_b,"api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":["vm1"]}),
            // pNV：有 vision 标志但 models 空 → resolve 回退链第 1 层命中（供应商 base/key 生效、模型空串，
            // vision.rs:30-40，resolve_vision_matrix 用例3 钉住）；指向 500 mock 使其实际判失败
            serde_json::json!({"id":"pNV","name":"NV","base_url":fbase,"api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":[]}),
        ]);
        let _ = state.store.set("providers.binding.vision", "pA");
        state.store.label_enqueue(&h1, crate::chat::memory::now_secs());
        let st = Arc::clone(&state);
        tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 20, 20).await });
        let mut ok = false;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if state.store.sticker_get(&h1).map(|s| s.description == "来自A").unwrap_or(false) {
                ok = true;
                break;
            }
        }
        assert!(ok, "绑 A 时 worker 应命中 A：{:?}", state.store.label_stats());
        assert_eq!(seen_a.lock().unwrap().len(), 1, "vision 命中 A");
        // 2) 不重启改绑 B → 下一任务即时命中 B（describe 现读 binding，labeler.rs:56-63）
        let _ = state.store.set("providers.binding.vision", "pB");
        state.store.label_enqueue(&h2, crate::chat::memory::now_secs());
        let mut ok2 = false;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if state.store.sticker_get(&h2).map(|s| s.description == "来自B").unwrap_or(false) {
                ok2 = true;
                break;
            }
        }
        assert!(ok2, "切 B 后同 worker 应即时命中 B（无运行时缓存）");
        // 3) 绑定指向无 vision 模型供应商 pNV → 回退链第 1 层落空模型空串 → 400 判失败（不回落 llm——
        //    resolve_vision_endpoint 仅 binding 空/id 未命中才回落 cfg.llm_*，vision.rs:50-54）
        let _ = state.store.set("providers.binding.vision", "pNV");
        state.store.label_enqueue(&h3, crate::chat::memory::now_secs());
        let mut failed = false;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let row = state.store.label_list_recent(10).into_iter().find(|x| x.hash == h3);
            let st2 = row.map(|r| r.status.clone()).unwrap_or_default();
            if st2 == "failed" {
                failed = true;
                break;
            }
        }
        assert!(failed, "空模型供应商应判 failed: {:?}", state.store.label_stats());
        let n = state.store.label_requeue_failed(crate::chat::memory::now_secs());
        assert_eq!(n, 1, "failed 应可重入队");
        // 4) 重试时重新解析路线：切回 pB → 重入队即成功
        let _ = state.store.set("providers.binding.vision", "pB");
        let mut ok4 = false;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if state.store.sticker_get(&h3).map(|s| s.description == "来自B").unwrap_or(false) {
                ok4 = true;
                break;
            }
        }
        assert!(ok4, "retry_failed 后重新解析路线（现读 binding）应成功");
    }

    /// §2 证据（最小真实 GIF 字节走通 收集入库→入队→worker 不发起 vision→队列 GET 带出跳过文案）：
    /// 1×1 GIF89a 经 import 入库 + API 入队 → worker 兜底置 skipped（bound vision mock 收 0 请求），
    /// GET /api/stickers/label_queue 的 items[].error 即后端队列数据结构里的「动图暂不支持自动打标」。
    #[tokio::test]
    async fn gif_e2e_enqueue_worker_skip_no_vision() {
        use base64::Engine as _;
        // 1×1 最小 GIF（GIF89a 魔数 + 图形控制扩展 + 帧 + 终止块）
        const TINY_GIF: &[u8] = &[
            0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00,
            0x21, 0xF9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x2C, 0x00, 0x00, 0x00, 0x00, 0x01,
            0x00, 0x00, 0x00, 0x02, 0x02, 0x4C, 0x01, 0x00, 0x3B,
        ];
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 绑定 vision 并起 mock：若 worker 误对 gif 发起调用，mock 计数将 >0
        let (vbase, seen) = spawn_vision_mock("不应被调用").await;
        bind_vision(&state, &vbase, "pvis");
        // UI3p B6：默认 gif 模式已改 compose（抽帧打标）；本测试验「skip 语义」→ 显式设 skip
        state.store.set("sticker_gif_label_mode", "skip").unwrap();
        // import 最小 GIF（ext 白名单含 gif）→ 入库
        let b64 = base64::engine::general_purpose::STANDARD.encode(TINY_GIF);
        let r: serde_json::Value = client
            .post(format!("{base}/api/stickers/import"))
            .json(&serde_json::json!({ "items": [{ "ext": "gif", "data_b64": b64 }] }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["imported"], 1, "最小 GIF 应入库");
        // 取入库 hash（落盘文件断言：收集入库证据）
        let data_dir = state.cfg.read().await.data_dir.clone();
        let gif_file = std::path::Path::new(&data_dir).join("stickers").read_dir().unwrap().next().unwrap().unwrap();
        let gif_name = gif_file.file_name().to_str().unwrap().to_string();
        assert!(gif_name.ends_with(".gif"), "落盘扩展名应 .gif: {gif_name}");
        let hash = gif_name.trim_end_matches(".gif").to_string();
        // API 入队 → gif 行入队即终态 skipped（逐字文案）
        let r: serde_json::Value = client
            .post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "hashes": [hash] })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let q: serde_json::Value = reqwest::get(format!("{base}/api/stickers/label_queue"))
            .await.unwrap().json().await.unwrap();
        let row = q["items"].as_array().unwrap().iter().find(|x| x["hash"] == hash).unwrap();
        assert_eq!(row["status"], "skipped", "gif 入队即 skipped 终态");
        assert_eq!(row["error"], "动图暂不支持自动打标", "队列行数据结构里的跳过文案（前端既有渲染可带出）");
        assert_eq!(q["skipped"], 1, "四格统计新增 skipped 桶");
        // worker 启动兜底跑一轮：即使 gif 行仍在 pending（不可能），也只置 skipped 不发 vision
        let st = Arc::clone(&state);
        let wh = tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 5, 5).await });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        wh.abort();
        assert_eq!(seen.lock().unwrap().len(), 0, "worker 对 gif 行 0 次 vision 调用");
    }

    /// GATE-U2：mock 前 2 次 429 后成功 → 最终 done、attempts==2、error 含"429"。
    #[tokio::test]
    async fn worker_rate_limit_backoff() {
        let state = test_state().await;
        let h1 = "a".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        let (vbase, _seen) = spawn_vision_mock_seq(vec![Err(429), Err(429), Ok("退避后成功".into())]).await;
        bind_vision(&state, &vbase, "pvis");
        state.store.label_enqueue(&h1, crate::chat::memory::now_secs());
        let st = std::sync::Arc::clone(&state);
        tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 10, 10).await });
        let mut done = false;
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let rows = state.store.label_list_recent(10);
            if rows.iter().any(|x| x.hash == h1 && x.status == "done") {
                done = true;
                break;
            }
        }
        assert!(done, "退避后应完成");
        let rows = state.store.label_list_recent(10);
        let row = rows.iter().find(|x| x.hash == h1).unwrap();
        assert_eq!(row.status, "done");
        assert_eq!(row.attempts, 2, "429 两次重排 attempts 应 +1+1");
        assert!(row.error.contains("429"), "error 应含 429 痕迹: {}", row.error);
        assert_eq!(state.store.sticker_get(&h1).unwrap().description, "退避后成功");
        // abort: 终止（返回 ! 的 worker 不可能结束——abort 杀掉即可）
        // worker 在测试进程退出时随之销毁
    }

    /// GATE-U2：未绑定 → 立即 failed、error 含"未绑定"、attempts 不增（无重试）、不触网。
    #[tokio::test]
    async fn worker_unbound_fails_no_retry() {
        let state = test_state().await;
        let h1 = "a".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        let (_vbase, seen) = spawn_vision_mock("不应被调用").await;
        // 不绑定 vision（binding 空）——但把供应商放着，确认 0 请求
        state.store.label_enqueue(&h1, crate::chat::memory::now_secs());
        let st = Arc::clone(&state);
        tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 10, 10).await });
        let mut failed = false;
        for _ in 0..50 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let rows = state.store.label_list_recent(10);
            if rows.iter().any(|x| x.hash == h1 && x.status == "failed") {
                failed = true;
                break;
            }
        }
        assert!(failed, "未绑定应立即 failed");
        let rows = state.store.label_list_recent(10);
        let row = rows.iter().find(|x| x.hash == h1).unwrap();
        assert!(row.error.contains("未绑定"), "error 应含未绑定: {}", row.error);
        assert_eq!(row.attempts, 0, "未绑定不应重试（不触发退避）");
        assert_eq!(seen.lock().unwrap().len(), 0, "未绑定不得触网");
    }

    /// GATE-U2：手工插 running 行 → 起 worker → 复位并完成（崩溃恢复）。
    #[tokio::test]
    async fn worker_reset_running_on_start() {
        let state = test_state().await;
        let h1 = "a".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        let (vbase, _seen) = spawn_vision_mock("重启后打标").await;
        bind_vision(&state, &vbase, "pvis");
        state.store.label_enqueue(&h1, crate::chat::memory::now_secs());
        {
            let conn = rusqlite::Connection::open(
                std::path::Path::new(&state.cfg.read().await.data_dir).join("yuwo.db"),
            ).unwrap();
            let _: i64 = conn.execute("UPDATE label_queue SET status='running' WHERE hash=?1", [h1.as_str()]).map(|_| 0).unwrap_or(0);
        }
        let st = Arc::clone(&state);
        tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 10, 10).await });
        let mut done = false;
        for _ in 0..60 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let rows = state.store.label_list_recent(10);
            if rows.iter().any(|x| x.hash == h1 && x.status == "done") {
                done = true;
                break;
            }
        }
        assert!(done, "running 行应被复位并完成");
        assert_eq!(state.store.sticker_get(&h1).unwrap().description, "重启后打标");
    }

    /// GATE-U2：恒 429 → 5 次后 failed、error 含"5 次"。
    #[tokio::test]
    async fn worker_max_attempts() {
        let state = test_state().await;
        let h1 = "a".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        let (vbase, seen) = spawn_vision_mock_seq(vec![Err(429)]).await;
        bind_vision(&state, &vbase, "pvis429");
        state.store.label_enqueue(&h1, crate::chat::memory::now_secs());
        let st = std::sync::Arc::clone(&state);
        tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 10, 10).await });
        let mut failed = false;
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let rows = state.store.label_list_recent(10);
            if rows.iter().any(|x| x.hash == h1 && x.status == "failed") {
                failed = true;
                break;
            }
        }
        assert!(failed, "恒 429 应 5 次后 failed");
        let rows = state.store.label_list_recent(10);
        let row = rows.iter().find(|x| x.hash == h1).unwrap();
        assert_eq!(row.attempts, 4, "4 次退避重排各 +1；终态 fail 不计尝试");
        assert!(row.error.contains("5 次"), "error 应含放弃语义: {}", row.error);
        assert!(seen.lock().unwrap().len() >= 5, "应至少 5 次 vision 调用（4 次重排 + 1 次终败）");
    }

    /// GATE-U3：label_queue API — hashes 模式 + missing 模式 + 校验 400 + 状态聚合 + retry_failed + delete 限 pending/failed
    /// + description 端点（消毒落库/清空/非法 hash）+ label_prompt 三态。
    #[tokio::test]
    async fn label_queue_api_and_description_and_prompt() {
        let state = test_state().await;
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        seed_sticker(&state, &h2, "png", b"imgB").await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 校验：空数组/超量/非法 hash → 400
        let resp = client.post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "hashes": [] })).send().await.unwrap();
        assert_eq!(resp.status(), 400);
        let hashes201: Vec<String> = (0..201).map(|i| format!("{i:064}")).collect();
        let resp = client.post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "hashes": hashes201 })).send().await.unwrap();
        assert_eq!(resp.status(), 400);
        let resp = client.post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "hashes": ["NOTAHASH"] })).send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // hashes 模式：入队 2 张
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "hashes": [h1, h2] })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["queued"], 2);
        assert_eq!(r["skipped"], 0);
        // 同 hash 再入队 → skipped（去重）
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "hashes": [h1] })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["queued"], 0);
        assert_eq!(r["skipped"], 1);
        // GET 队列状态
        let q: serde_json::Value = reqwest::get(format!("{base}/api/stickers/label_queue")).await.unwrap().json().await.unwrap();
        assert_eq!(q["pending"], 2);
        let items = q["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0]["hash"].as_str().unwrap().len() == 64);
        // delete：取一个 pending id 删除
        let id0 = items[0]["id"].as_i64().unwrap();
        let r: serde_json::Value = client.delete(format!("{base}/api/stickers/label_queue/{id0}"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let q: serde_json::Value = reqwest::get(format!("{base}/api/stickers/label_queue")).await.unwrap().json().await.unwrap();
        assert_eq!(q["pending"], 1);
        // missing 模式：h2 已在队列（skipped=1），先把描述写上再清空验证
        // description 端点：消毒落库（投毒标记剥离）
        let r: serde_json::Value = client.put(format!("{base}/api/stickers/{h1}/description"))
            .json(&serde_json::json!({ "description": "人工  [[表情:1]]描述" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["description"], "人工 1描述", "人工输入应同过消毒（标记剥离+空格压缩）");
        // 清空 = 清除标注
        let r: serde_json::Value = client.put(format!("{base}/api/stickers/{h2}/description"))
            .json(&serde_json::json!({ "description": "" })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["description"], "");
        assert_eq!(state.store.sticker_get(&h2).unwrap().description, "", "空串 = 清除标注");
        // 非法 hash → 400
        let resp = client.put(format!("{base}/api/stickers/NOTAHASH/description"))
            .json(&serde_json::json!({ "description": "x" })).send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // missing 模式：h2 未标注 → 入队 1（h1 无行）；再跑一次 → skipped=1（已在队列）
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "missing": true })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["queued"], 1, "仅 h2 未标注且不在队列");
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/label_queue"))
            .json(&serde_json::json!({ "missing": true })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["queued"], 0);
        assert_eq!(r["skipped"], 1, "已 pending 的不重复入队");
        // label_prompt：默认 → PUT 自定义 → 回读 modified；2001 字 → 400；空 = 重置
        let p: serde_json::Value = reqwest::get(format!("{base}/api/stickers/label_prompt")).await.unwrap().json().await.unwrap();
        assert_eq!(p["modified"], false);
        assert_eq!(p["prompt"], p["default"], "默认时 prompt == default");
        let long = "字".repeat(2001);
        let resp = client.put(format!("{base}/api/stickers/label_prompt"))
            .json(&serde_json::json!({ "prompt": long })).send().await.unwrap();
        assert_eq!(resp.status(), 400, "2001 字应 400");
        let p: serde_json::Value = client.put(format!("{base}/api/stickers/label_prompt"))
            .json(&serde_json::json!({ "prompt": "侧重描述表情包的情绪强度与使用场景" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(p["prompt"], "侧重描述表情包的情绪强度与使用场景");
        assert_eq!(p["modified"], true);
        // 重置（空串）→ 回默认
        let p: serde_json::Value = client.put(format!("{base}/api/stickers/label_prompt"))
            .json(&serde_json::json!({ "prompt": "  " })).send().await.unwrap().json().await.unwrap();
        assert_eq!(p["modified"], false);
        assert_eq!(p["prompt"], p["default"], "重置后应回默认");
    }

    /// UI3p B6 §12.2：gif_mode 端点三态（GET 回显 + PUT compose/first/skip + 空重置 + 非法 400）。
    #[tokio::test]
    async fn stickers_gif_mode_endpoint() {
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // GET 默认 compose（kv 空 → effective 回落）
        let g: serde_json::Value = client.get(format!("{base}/api/stickers/gif_mode")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["mode"], "compose");
        assert_eq!(g["options"].as_array().unwrap().len(), 3, "三选项");
        // PUT first → 生效
        let r: serde_json::Value = client.put(format!("{base}/api/stickers/gif_mode"))
            .json(&serde_json::json!({ "mode": "first" })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["mode"], "first");
        let g: serde_json::Value = client.get(format!("{base}/api/stickers/gif_mode")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["mode"], "first");
        // PUT skip → 生效
        let r: serde_json::Value = client.put(format!("{base}/api/stickers/gif_mode"))
            .json(&serde_json::json!({ "mode": "skip" })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["mode"], "skip");
        // 非法 → 400（原值不动）
        let resp = client.put(format!("{base}/api/stickers/gif_mode"))
            .json(&serde_json::json!({ "mode": "bogus" })).send().await.unwrap();
        assert_eq!(resp.status(), 400);
        let g: serde_json::Value = client.get(format!("{base}/api/stickers/gif_mode")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["mode"], "skip", "非法不覆盖原值");
        // 空 = 重置 → 回 compose
        let r: serde_json::Value = client.put(format!("{base}/api/stickers/gif_mode"))
            .json(&serde_json::json!({ "mode": "" })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["mode"], "compose");
    }

    /// UI3p B6 §12.2/§12.3：compose 模式 end-to-end——gif 抽帧拼图送 vision（mock 收 1 次请求，
    /// data URI = image/jpg + note 项注明帧序），描述写库；skip 模式同路径 0 vision 调用。
    #[tokio::test]
    async fn gif_compose_mode_end_to_end() {
        use base64::Engine as _;
        let state = test_state().await;
        let h = "b".repeat(64);
        // 3 帧 GIF（GifEncoder 构造合法字节）
        let gif = {
            let mut buf: Vec<u8> = Vec::new();
            {
                let mut enc = image::codecs::gif::GifEncoder::new(&mut buf);
                let _ = enc.set_repeat(image::codecs::gif::Repeat::Infinite);
                for px in [[250u8, 0, 0, 255], [0, 250, 0, 255], [0, 0, 250, 255]] {
                    let mut img = image::RgbaImage::new(2, 2);
                    for p in img.pixels_mut() {
                        *p = image::Rgba::from(px);
                    }
                    let _ = enc.encode_frame(image::Frame::new(img));
                }
            }
            buf
        };
        seed_sticker(&state, &h, "gif", &gif).await;
        let (vbase, seen) = spawn_vision_mock("动图三帧").await;
        bind_vision(&state, &vbase, "pvis");
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // compose（默认）：单张 describe → 抽帧拼图 1 次 vision（note 项 + jpg data URI）
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/{h}/describe"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["description"], "动图三帧", "描述写库");
        // UI3r G1 §1.1/§1.3：字节级取证——mock 捕获实际请求：
        // (a) 发送的是拼图 buffer（解码前 2 字节 FF D8 JPEG 魔数）而非原始 GIF 字节（GIF 魔数 47 49 46）；
        // (b) mime 前缀与实际字节一致（规范 image/jpeg，非 image/jpg）；
        // (c) content 结构：text×2 + image_url×1，image 在末位（与静态路径同形）。
        {
            let bodies = seen.lock().unwrap();
            assert_eq!(bodies.len(), 1, "compose 模式 1 次 vision 调用");
            let content = bodies[0]["messages"][1]["content"].as_array().unwrap();
            assert_eq!(content.len(), 3, "note 非空 = 3 项（text+text+image）");
            assert_eq!(content[0]["type"], "text", "首项固定指令");
            let note = &content[1];
            assert_eq!(note["type"], "text");
            assert!(note["text"].as_str().unwrap().contains("GIF"), "note 应注明 GIF 帧序");
            let img = &content[2];
            assert_eq!(img["type"], "image_url", "image 项在末位");
            let url = img["image_url"]["url"].as_str().unwrap();
            assert!(url.starts_with("data:image/jpeg;base64,"), "规范 mime（§1.2b）: {url}");
            let b64 = &url["data:image/jpeg;base64,".len()..];
            let dec = base64::engine::general_purpose::STANDARD.decode(b64).expect("b64 解码");
            assert_eq!(&dec[..2], b"\xFF\xD8", "解码前 2 字节 = JPEG 魔数 FF D8（§1.3，非 GIF 47 49 46）");
            // §1.1(d) 尺寸取证：3 帧各 2×2 → 拼图 6×2（≤448 未缩放）
            let dim_probe = crate::chat::gifframe::compose_gif_frames(&gif).unwrap();
            let (pb, _, _) = dim_probe.parts();
            assert_eq!(pb.len(), dec.len(), "vision 收到的字节 = 拼图 buffer 全量（未截断）");
        }
        // 切 skip：同 hash 再 describe → 400 旧文案 + vision 计数不涨（worker 路径入队即 skipped 语义同源）
        state.store.set("sticker_gif_label_mode", "skip").unwrap();
        let resp = client.post(format!("{base}/api/stickers/{h}/describe")).send().await.unwrap();
        assert_eq!(resp.status(), 400, "skip 模式 gif 单张拒绝");
        let t = resp.text().await.unwrap();
        assert_eq!(t, "动图暂不支持自动打标");
        assert_eq!(seen.lock().unwrap().len(), 1, "skip 模式 0 次 vision 调用");
    }

    /// UI3r G1 §1.5：first 模式端到端——mock vision 收到单帧 JPEG（FF D8 + 规范 mime + note 注明首帧）。
    #[tokio::test]
    async fn gif_first_mode_end_to_end() {
        use base64::Engine as _;
        let state = test_state().await;
        let h = "c".repeat(64);
        // 3 帧 GIF（与 compose 测试同构造；first 应仅取第 0 帧）
        let gif = {
            let mut buf: Vec<u8> = Vec::new();
            {
                let mut enc = image::codecs::gif::GifEncoder::new(&mut buf);
                let _ = enc.set_repeat(image::codecs::gif::Repeat::Infinite);
                for px in [[250u8, 0, 0, 255], [0, 250, 0, 255], [0, 0, 250, 255]] {
                    let mut img = image::RgbaImage::new(2, 2);
                    for p in img.pixels_mut() {
                        *p = image::Rgba::from(px);
                    }
                    let _ = enc.encode_frame(image::Frame::new(img));
                }
            }
            buf
        };
        seed_sticker(&state, &h, "gif", &gif).await;
        state.store.set("sticker_gif_label_mode", "first").unwrap();
        let (vbase, seen) = spawn_vision_mock("首帧描述").await;
        bind_vision(&state, &vbase, "pvis");
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/{h}/describe"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(r["description"], "首帧描述");
        {
            let bodies = seen.lock().unwrap();
            assert_eq!(bodies.len(), 1, "first 模式 1 次 vision 调用");
            let content = bodies[0]["messages"][1]["content"].as_array().unwrap();
            assert_eq!(content.len(), 3, "text + note + image（与 compose 同形，§1.3）");
            let note = &content[1];
            assert!(note["text"].as_str().unwrap().contains("首帧"), "note 注明首帧");
            let img = &content[2];
            let url = img["image_url"]["url"].as_str().unwrap();
            assert!(url.starts_with("data:image/jpeg;base64,"), "规范 mime");
            let b64 = &url["data:image/jpeg;base64,".len()..];
            let dec = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
            assert_eq!(&dec[..2], b"\xFF\xD8", "JPEG 魔数（非原始 GIF 字节）");
            // 首帧 = 单 2×2 帧（无拼接 → 解码宽高 2×2）
            let dim = image::load_from_memory(&dec).unwrap().to_rgb8();
            assert_eq!((dim.width(), dim.height()), (2, 2), "first = 单帧不拼接");
        }
    }

    // ---------- V 轮：TTS 绑定/探测 + 自动入队 + config 三字段 + 永不放弃 ----------

    #[tokio::test]
    async fn bindings_tts_roundtrip_and_400() {
        // GATE-V5：tts 绑定 exists+supports_tts → 回读；builtin/空 → 允许（空显示生效值 builtin）；
        //   绑定不存在 id 或未标 supports_tts → 400；tts_voice 自由文本 trim 落 kv。
        let state = test_state().await;
        state.store.providers_set(&[
            serde_json::json!({"id":"bz","name":"BZ","base_url":"http://bz","api_key":"K","context_window":0,"vision":false,"supports_image_gen":false,"supports_tts":true,"models":[]}),
            serde_json::json!({"id":"notts","name":"NT","base_url":"http://notts","api_key":"K2","context_window":0,"vision":false,"supports_image_gen":false,"supports_tts":false,"models":[]}),
        ]);
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 默认空 kv → 生效值显示 builtin-edge-tts
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["tts"], "builtin-edge-tts", "空 tts binding 应显示内置生效值");
        assert_eq!(b["tts_voice"], "");
        // 绑定 bz + 自定义音色（带空格应 trim）
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "tts": "bz", "tts_voice": " voc_abc " }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["tts"], "bz");
        assert_eq!(b["tts_voice"], "voc_abc", "音色应 trim 落 kv");
        // 不存在 id → 400
        let resp = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "tts": "ghost" })).send().await.unwrap();
        assert_eq!(resp.status(), 400, "绑定不存在 tts id 应 400");
        // 存在但未标 supports_tts → 400
        let resp = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "tts": "notts" })).send().await.unwrap();
        assert_eq!(resp.status(), 400, "未标注 supports_tts 应 400");
        // 解绑（空串）→ 回读生效值 builtin；builtin id 显式绑定 → 允许
        let _: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "tts": "" })).send().await.unwrap().json().await.unwrap();
        let b: serde_json::Value = reqwest::get(format!("{base}/api/providers/bindings")).await.unwrap().json().await.unwrap();
        assert_eq!(b["tts"], "builtin-edge-tts");
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "tts": "builtin-edge-tts" })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "显式绑定 builtin id 应允许");
    }

    #[tokio::test]
    async fn supports_tts_save_and_readback() {
        // GATE-V5：providers 保存保留 supports_tts；GET 回读一致；省略 builtin 时补种 canonical supports_tts=true。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let r: serde_json::Value = client.post(format!("{base}/api/providers"))
            .json(&serde_json::json!({ "items": [
                {"id":"bz","name":"BZ","base_url":"http://bz","api_key":"K","context_window":0,"vision":false,"supports_image_gen":false,"supports_tts":true,"models":[]}
            ]}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let list: serde_json::Value = reqwest::get(format!("{base}/api/providers")).await.unwrap().json().await.unwrap();
        let bz = list["items"].as_array().unwrap().iter().find(|p| p["id"] == "bz").unwrap().clone();
        assert_eq!(bz["supports_tts"], true, "supports_tts 应保存回读");
        assert!(bz.get("api_key").is_none(), "列表应脱敏 api_key");
        // builtin 省略也应补种（supports_tts=true）
        let builtin = list["items"].as_array().unwrap().iter().find(|p| p["id"] == "builtin-edge-tts").expect("应补种 builtin");
        assert_eq!(builtin["supports_tts"], true);
    }

    #[tokio::test]
    async fn test_provider_tts_ok_and_401() {
        // GATE-V7：supports_tts 供应商探测走 GET /v1/voices + xi-api-key 头；ok 200 / 401 两形态。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // mock voices：命中 xi-api-key=GOOD 且带 /v1/voices 路径 → 200；否则 401
        let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
        let seen2 = Arc::clone(&seen);
        let app = Router::new().route(
            "/v1/voices",
            axum::routing::get(move |headers: axum::http::HeaderMap| {
                let seen = Arc::clone(&seen2);
                async move {
                    let key = headers.get("xi-api-key").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                    seen.lock().unwrap().push(("/v1/voices".into(), key.clone()));
                    if key == "GOOD" {
                        return (axum::http::StatusCode::OK, r#"{"voices":[],"total":0}"#);
                    }
                    (axum::http::StatusCode::UNAUTHORIZED, r#"{"ok":false,"code":"AUTH_REQUIRED"}"#)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let tts_base = format!("http://{addr}");
        // 好 key → ok=true
        state.store.providers_set(&[
            serde_json::json!({"id":"bz","name":"BZ","base_url":tts_base,"api_key":"GOOD","context_window":0,"vision":false,"supports_image_gen":false,"supports_tts":true,"models":[]}),
        ]);
        let r: serde_json::Value = client.post(format!("{base}/api/providers/bz/test")).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "voices 200 → ok: {r}");
        assert!(r.get("latency_ms").is_some());
        // 坏 key → 401 → ok=false error 含 HTTP 401
        state.store.providers_set(&[
            serde_json::json!({"id":"bz","name":"BZ","base_url":tts_base,"api_key":"BAD","context_window":0,"vision":false,"supports_image_gen":false,"supports_tts":true,"models":[]}),
        ]);
        let r: serde_json::Value = client.post(format!("{base}/api/providers/bz/test")).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap().contains("401"), "应透传 HTTP 401: {r}");
        // 探测确实命中 /v1/voices 且带头
        let calls = seen.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|(p, _)| p == "/v1/voices"), "应走 voices 探测");
    }

    #[tokio::test]
    async fn import_autolabel_enqueues() {
        // GATE-V3：autolabel=true → 仅"新插入"项入队（重复导入 skipped 零动作）；false → 不入队。
        use base64::Engine as _;
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        state.store.set("sticker_autolabel_enabled", "true").unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(b"import-img-A");
        let body = serde_json::json!({ "items": [ { "ext": "png", "data_b64": b64 } ] });
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/import")).json(&body).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["imported"], 1);
        let (p, _r, _f, _d, _sk) = state.store.label_stats();
        assert_eq!(p, 1, "自动入队 pending=1");
        // 重复导入 → skipped=1 → 不新增队列（去重双保险）
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/import")).json(&body).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["skipped"], 1);
        let (p, _, _, _, _) = state.store.label_stats();
        assert_eq!(p, 1, "skipped 项不应再入队");
    }

    #[tokio::test]
    async fn config_sticker_v_three_fields_roundtrip_and_clamp() {
        // GATE-V6 API 面：PUT 三字段 → 回读；概率越界 clamp；hot apply 写 AppState.cfg。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 默认回读
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["sticker_autolabel_enabled"], false);
        assert_eq!(cfg["sticker_catalog_probability"], 100);
        assert_eq!(cfg["sticker_label_retry_forever"], false);
        // 写入合法值
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "sticker_autolabel_enabled": true, "sticker_catalog_probability": 42, "sticker_label_retry_forever": true }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["sticker_autolabel_enabled"], true);
        assert_eq!(r["sticker_catalog_probability"], 42);
        assert_eq!(r["sticker_label_retry_forever"], true);
        // AppState 热更
        let c = state.cfg.read().await.clone();
        assert!(c.sticker_autolabel_enabled && c.sticker_label_retry_forever && c.sticker_catalog_probability == 42);
        // 越界 clamp：150 → 100；-5 → 0
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "sticker_catalog_probability": 150 })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["sticker_catalog_probability"], 100, "上越界 clamp 100");
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "sticker_catalog_probability": -5 })).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["sticker_catalog_probability"], 0, "下越界 clamp 0");
        // repo 落库回读
        assert_eq!(state.store.get("sticker_catalog_probability").as_deref(), Some("0"));
    }

    #[tokio::test]
    async fn config_llm_stream_roundtrip() {
        // GATE-W3 API 面：llm_stream_enabled 默认 false → PUT true 回读 + AppState 热更 + repo 落库；再关回 false。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 默认回读 false
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["llm_stream_enabled"], false, "默认应关");
        // 开
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "llm_stream_enabled": true }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["llm_stream_enabled"], true);
        let c = state.cfg.read().await.clone();
        assert!(c.llm_stream_enabled, "AppState 应热更");
        assert_eq!(state.store.get("llm_stream_enabled").as_deref(), Some("true"), "repo 应落库");
        // 关回
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "llm_stream_enabled": false }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["llm_stream_enabled"], false);
        assert_eq!(state.store.get("llm_stream_enabled").as_deref(), Some("false"));
    }

    #[tokio::test]
    async fn config_chat_voice_two_fields_roundtrip_and_clamp() {
        // GATE-X3：chat_voice_probability 默认 0、150→clamp 100、-5→0；tts_style_default put/get 回读 + 热更。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["chat_voice_probability"], 0, "默认 0");
        assert_eq!(cfg["tts_style_default"], "", "默认空串");
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "chat_voice_probability": 150, "tts_style_default": "温柔一点" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["chat_voice_probability"], 100, "上越界 clamp 100");
        assert_eq!(r["tts_style_default"], "温柔一点");
        let c = state.cfg.read().await.clone();
        assert_eq!(c.chat_voice_probability, 100, "AppState 热更");
        assert_eq!(c.tts_style_default, "温柔一点");
        assert_eq!(state.store.get("chat_voice_probability").as_deref(), Some("100"), "repo 落库");
        assert_eq!(state.store.get("tts_style_default").as_deref(), Some("温柔一点"));
        // 下越界
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "chat_voice_probability": -5 }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["chat_voice_probability"], 0, "下越界 clamp 0");
    }

    #[tokio::test]
    async fn config_tool_bus_three_fields_roundtrip() {
        // GATE-Y4：三字段默认全关（零漂移）；put 热更 + repo 落库 + 回读。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["bush_enabled"], false, "默认关");
        assert_eq!(cfg["bush_allowed_users"], "");
        assert_eq!(cfg["order_tools_enabled"], false, "默认关");
        let r: serde_json::Value = client.put(format!("{base}/api/config"))
            .json(&serde_json::json!({ "bush_enabled": true, "bush_allowed_users": " U1 , U2 ", "order_tools_enabled": true }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["bush_enabled"], true);
        // 外层 trim（" U1 , U2 " → "U1 , U2"）；消费侧按逗号拆分并逐元素 trim（hub run_tool 内），语义不变
        assert_eq!(r["bush_allowed_users"], "U1 , U2", "外层 trim 落库");
        assert_eq!(r["order_tools_enabled"], true);
        let c = state.cfg.read().await.clone();
        assert!(c.bush_enabled && c.order_tools_enabled, "AppState 热更");
        assert_eq!(state.store.get("bush_enabled").as_deref(), Some("true"), "repo 落库");
    }

    #[tokio::test]
    async fn tools_bush_api_crud_and_deny() {
        // GATE-Y4：bush CRUD + deny_check 四类 400（元字符/特权名/引号/超 token）+ log 列表。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 正常插入
        let r: serde_json::Value = client.post(format!("{base}/api/tools/bush"))
            .json(&serde_json::json!({ "tokens": "echo yuwo-ok", "note": "冒烟" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "合法命令应插入: {r}");
        let id: i64 = r["id"].as_i64().unwrap();
        assert!(id > 0);
        // 四类 400（元字符/特权名/引号/超 token）
        let cases: Vec<String> = vec![
            "echo a;b".into(),
            "sudo ls".into(),
            "echo \"x\"".into(),
            (0..9).map(|i| format!("t{i}")).collect::<Vec<_>>().join(" "),
        ];
        for tokens in &cases {
            let resp = client.post(format!("{base}/api/tools/bush"))
                .json(&serde_json::json!({ "tokens": tokens }))
                .send().await.unwrap();
            assert_eq!(resp.status(), 400, "应 400: {tokens}");
        }
        // 列表回读
        let g: serde_json::Value = client.get(format!("{base}/api/tools/bush")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["items"].as_array().unwrap().len(), 1, "仅 1 条合法");
        assert_eq!(g["items"][0]["tokens"], "echo yuwo-ok");
        // 删除
        let d: serde_json::Value = client.delete(format!("{base}/api/tools/bush/{id}")).send().await.unwrap().json().await.unwrap();
        assert_eq!(d["ok"], true);
        let g: serde_json::Value = client.get(format!("{base}/api/tools/bush")).send().await.unwrap().json().await.unwrap();
        assert!(g["items"].as_array().unwrap().is_empty(), "删除后空");
        // log：手工插 2 行 → 倒序回读
        state.store.tool_insert("c2c:O", "O", "bash", "echo hi", true, Some(0), "hi", 1000);
        state.store.tool_insert("c2c:O", "O", "draw", "a cat", true, None, "ok", 1001);
        let l: serde_json::Value = client.get(format!("{base}/api/tools/log?limit=5")).send().await.unwrap().json().await.unwrap();
        let items = l["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["tool"], "draw", "倒序最新在前");
        assert!(items[0]["exit_code"].is_null(), "Order 工具 exit_code null");
        assert_eq!(items[1]["exit_code"], 0);
    }

    #[tokio::test]
    async fn sudo_endpoint_semantics() {
        // UI3n B3 §9：GET 状态字段 + PUT 口令校验（phrase 错 → 400，不触 sudo 验证）+ 停用 + 清密文。
        // 成功路径需真 sudo 密码（环境相关，不在此断言；sudo::tests::exec_sudo_ls_safe 覆盖）。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // GET：开关字段齐 + 默认关
        let g: serde_json::Value = client.get(format!("{base}/api/sudo")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["enabled"], false, "重启默认关（§9.4）");
        assert!(g["platform_supported"].as_bool().is_some());
        assert_eq!(g["secret_stored"], false);
        assert_eq!(g["enable_phrase"], crate::sudo::SUDO_ENABLE_PHRASE);
        assert_eq!(g["disable_phrase"], crate::sudo::SUDO_DISABLE_PHRASE);
        // PUT enable：phrase 错 → 400（口令校验先于一切副作用）
        let resp = client.put(format!("{base}/api/sudo"))
            .json(&serde_json::json!({ "action": "enable", "phrase": "错口令", "master_password": "m", "sudo_password": "s" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "确认口令错必须 400");
        // PUT enable：phrase 对但缺主口令 → 400（不触 sudo）
        let resp = client.put(format!("{base}/api/sudo"))
            .json(&serde_json::json!({ "action": "enable", "phrase": crate::sudo::SUDO_ENABLE_PHRASE, "sudo_password": "s" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "缺主口令 400");
        // PUT disable（未启用也幂等成功）
        let r: serde_json::Value = client.put(format!("{base}/api/sudo"))
            .json(&serde_json::json!({ "action": "disable" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["enabled"], false);
        // PUT clear_secret：删 kv（未存过也幂等）
        let r: serde_json::Value = client.put(format!("{base}/api/sudo"))
            .json(&serde_json::json!({ "action": "clear_secret" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        // 未知 action → 400
        let resp = client.put(format!("{base}/api/sudo"))
            .json(&serde_json::json!({ "action": "bogus" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // unlock：无已存密文 → 400（不触 sudo）
        let resp = client.put(format!("{base}/api/sudo"))
            .json(&serde_json::json!({ "action": "unlock", "master_password": "m" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "无密文时 unlock 必须 400");
    }

    #[tokio::test]
    async fn tool_log_mode_column_sudo() {
        // UI3n B3 §9.2：tool_log.mode —— sudo 行 mode=sudo，白名单行缺省 whitelist（COALESCE 回读）。
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        state.store.tool_insert("c2c:O", "O", "bash", "echo hi", true, Some(0), "hi", 1000);
        state.store.tool_insert_sudo("c2c:O", "O", "bash", "ls -la /", true, Some(0), "out", 1001);
        let client = reqwest::Client::new();
        let l: serde_json::Value = client.get(format!("{base}/api/tools/log?limit=5")).send().await.unwrap().json().await.unwrap();
        let items = l["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["target"], "ls -la /", "倒序最新在前");
        assert_eq!(items[0]["mode"], "sudo");
        assert_eq!(items[1]["mode"], "whitelist", "旧路径缺省 whitelist");
    }

    /// UI3o B2（§8.3/§8.4）：/api/personas* 端点——列表（激活标记）/ fresh/fork 创建 / 激活（needs_restart）/ 删除守卫（激活中拒删）。
    /// 测试构建 persona_base 默认空 → 覆写为临时 base（与 main 启动路径同一 persona 模块）。
    #[tokio::test]
    async fn personas_endpoints_crud_and_activate() {
        let mut state = test_state().await;
        let pbase = std::env::temp_dir().join(format!("yuwo-personas-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pbase);
        // serve 前 Arc 唯一 → get_mut 覆写 base（main 路径由 AppState 构造后赋值）
        std::sync::Arc::get_mut(&mut state).unwrap().persona_base = pbase.to_string_lossy().to_string();
        // 模拟 main 启动路径：resolve_active 建 personas/default + 写激活指针（list 本身不建目录）
        crate::persona::resolve_active(&state.persona_base);
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let g: serde_json::Value = client.get(format!("{base}/api/personas")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["active"], "default", "{g}");
        let ids: Vec<String> = g["items"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect();
        assert!(ids.contains(&"default".to_string()), "default 应已建: {ids:?}");
        // fork 创建（来源 default）→ 成功
        let r: serde_json::Value = client.post(format!("{base}/api/personas"))
            .json(&serde_json::json!({ "id": "zoe", "mode": "fork", "fork_from": "default" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        // fresh 创建
        let r: serde_json::Value = client.post(format!("{base}/api/personas"))
            .json(&serde_json::json!({ "id": "bob", "mode": "fresh" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        // 非法 id → 400
        let resp = client.post(format!("{base}/api/personas"))
            .json(&serde_json::json!({ "id": "Bad Id", "mode": "fresh" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 重复创建 → 400
        let resp = client.post(format!("{base}/api/personas"))
            .json(&serde_json::json!({ "id": "zoe", "mode": "fresh" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 激活 zoe（写指针，不重启）→ needs_restart=true
        let r: serde_json::Value = client.put(format!("{base}/api/personas/zoe/activate"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["needs_restart"], true, "切换须重启生效（§8.3）");
        let g: serde_json::Value = client.get(format!("{base}/api/personas")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["active"], "zoe");
        // 删除激活中的人格 → 400（守卫）
        let resp = client.delete(format!("{base}/api/personas/zoe")).send().await.unwrap();
        assert_eq!(resp.status(), 400, "激活中不可删");
        // 切回 default 再删 bob → 成功
        let _: serde_json::Value = client.put(format!("{base}/api/personas/default/activate")).send().await.unwrap().json().await.unwrap();
        let r: serde_json::Value = client.delete(format!("{base}/api/personas/bob")).send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let g: serde_json::Value = client.get(format!("{base}/api/personas")).send().await.unwrap().json().await.unwrap();
        let ids: Vec<String> = g["items"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap().to_string()).collect();
        assert!(!ids.contains(&"bob".to_string()), "bob 应已删: {ids:?}");
        let _ = std::fs::remove_dir_all(&pbase);
    }

    #[tokio::test]
    async fn voice_test_style_override() {
        // GATE-X3：voice/test body "style" 覆盖默认（breezeblue mock 断言 body.instructions）；
        //   显式 style 优先；无 style 时用 tts_style_default。
        let state = test_state().await;
        // voice_test 读内存 state.cfg（非 repo）→ 直写 cfg 默认风格
        state.cfg.write().await.tts_style_default = "默认风格".to_string();
        // breezeblue 路由 mock：捕获 body
        let cap = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let cap2 = Arc::clone(&cap);
        let tts_app = Router::new().route(
            "/v1/text-to-speech/{voice_id}",
            axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                let cap = Arc::clone(&cap2);
                async move {
                    cap.lock().unwrap().push(body);
                    ([(axum::http::header::CONTENT_TYPE, "audio/mpeg")], b"fake-mp3".to_vec())
                }
            }),
        );
        let tts_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tts_addr = tts_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(tts_listener, tts_app).await.unwrap() });
        // 供应商 + 绑定（三步法语义在测试里用 providers_set 直写安全：本测试独立 state）
        state.store.providers_set(&[serde_json::json!({
            "id": "bz", "name": "BZ", "base_url": format!("http://{tts_addr}"), "api_key": "K",
            "context_window": 0, "vision": false, "supports_image_gen": false, "supports_tts": true, "models": []
        })]);
        state.store.set("providers.binding.tts", "bz").unwrap();
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 显式 style → body.instructions == style
        let r: serde_json::Value = client.post(format!("{base}/api/voice/test"))
            .json(&serde_json::json!({ "text": "你好", "style": "俏皮一点" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "voice/test 应成功: {r}");
        // 无 style → 用 tts_style_default
        let r: serde_json::Value = client.post(format!("{base}/api/voice/test"))
            .json(&serde_json::json!({ "text": "你好" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let calls = cap.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0]["instructions"], "俏皮一点", "显式 style 应覆盖默认: {:?}", calls[0]);
        assert_eq!(calls[1]["instructions"], "默认风格", "无 style 时用默认: {:?}", calls[1]);
    }

    #[tokio::test]
    async fn worker_retry_forever_never_fails() {
        // GATE-V8：retry_forever=true + 恒 429 mock + 短退避 → 长期 pending（attempts 持续涨，不终态 failed）；
        //   非 429（这里未绑定→引导错误）仍直接 failed（只豁免 429）。用 JoinHandle.abort 收掉无限 worker。
        let state = test_state().await;
        let h1 = "a".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        let (vbase, seen) = spawn_vision_mock_seq(vec![Err(429)]).await;
        bind_vision(&state, &vbase, "pvis");
        state.store.label_enqueue(&h1, crate::chat::memory::now_secs());
        // 开永不放弃
        state.cfg.write().await.sticker_label_retry_forever = true;
        let st = Arc::clone(&state);
        let h = tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 5, 2).await });
        // 轮询：给足时间冲过旧上限 5（每 2ms 级退避）
        let mut attempts_high = false;
        for _ in 0..80 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let rows = state.store.label_list_recent(10);
            if let Some(row) = rows.iter().find(|x| x.hash == h1) {
                assert_ne!(row.status, "failed", "forever=true 遇 429 不应终态 failed");
                if row.attempts >= 6 {
                    attempts_high = true;
                    assert_eq!(row.status, "pending", "退避中应回 pending");
                    break;
                }
            }
        }
        assert!(attempts_high, "应冲过旧上限 5 仍持续重试");
        // 收掉无限 worker（! 返回类型 → 靠 abort 终止）
        h.abort();
        assert!(seen.lock().unwrap().len() >= 6, "至少 6 次 vision 调用");
    }

    #[tokio::test]
    async fn worker_forever_only_exempts_429() {
        // GATE-V8 对照：forever=true 但错误非 429（未绑定引导错误）→ 仍立即 failed、attempts=0（只豁免 429）。
        let state = test_state().await;
        let h1 = "a".repeat(64);
        seed_sticker(&state, &h1, "png", b"imgA").await;
        // 不绑定 vision（binding 空）→ describe 返回"未绑定"（非 429）
        state.cfg.write().await.sticker_label_retry_forever = true;
        state.store.label_enqueue(&h1, crate::chat::memory::now_secs());
        let st = Arc::clone(&state);
        let h = tokio::spawn(async move { crate::chat::labeler::run_label_worker_with(st, 5, 2).await });
        let mut failed = false;
        for _ in 0..40 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let rows = state.store.label_list_recent(10);
            if rows.iter().any(|x| x.hash == h1 && x.status == "failed") {
                failed = true;
                break;
            }
        }
        h.abort();
        assert!(failed, "非 429 错误应即便 forever=true 也立即 failed");
        let rows = state.store.label_list_recent(10);
        let row = rows.iter().find(|x| x.hash == h1).unwrap();
        assert_eq!(row.attempts, 0, "非 429 不触发退避重试");
        assert!(row.error.contains("未绑定"), "error 应为引导错误: {}", row.error);
    }

    // ---------- Z 轮：PersonaProfile Schema v2 纯校验 ----------

    fn valid_profile() -> serde_json::Value {
        serde_json::json!({
            "version": "1.0",
            "entry_point": "persona",
            "descriptor_tags": ["话痨", "淡定"],
            "preset_persona": null,
            "big_five": { "openness": 60, "conscientiousness": 40, "extraversion": 80, "agreeableness": 20, "neuroticism": 100 },
            "interests": ["睡觉"],
            "values": ["舒服"],
            "persona_card": { "backstory": "一条鲸鱼娘。", "speech_style": "拖长音。", "catchphrase": ["别催"], "first_message": "嗷。" },
            "mood_baseline": null,
            "visuals": null
        })
    }

    #[test]
    fn persona_profile_valid_passes() {
        assert!(validate_persona_profile(&valid_profile()).is_ok());
    }

    #[test]
    fn persona_profile_rejects_bad_version_and_entry() {
        let mut p = valid_profile();
        p["version"] = serde_json::json!("2.0");
        assert!(validate_persona_profile(&p).is_err());
        let mut p2 = valid_profile();
        p2["entry_point"] = serde_json::json!("wizard");
        assert!(validate_persona_profile(&p2).is_err());
    }

    #[test]
    fn persona_profile_rejects_bad_big_five() {
        let mut p = valid_profile();
        p["big_five"]["openness"] = serde_json::json!(101);
        assert!(validate_persona_profile(&p).is_err());
        let mut p2 = valid_profile();
        p2["big_five"]["openness"] = serde_json::json!("high");
        assert!(validate_persona_profile(&p2).is_err(), "非整数维度应拒");
        let mut p3 = valid_profile();
        p3["big_five"]["openness"] = serde_json::json!(-1);
        assert!(validate_persona_profile(&p3).is_err());
    }

    #[test]
    fn persona_profile_rejects_overlong_fields() {
        let mut p = valid_profile();
        p["descriptor_tags"].as_array_mut().unwrap().push(serde_json::json!("a".repeat(13)));
        assert!(validate_persona_profile(&p).is_err(), "13 字标签应拒");
        let mut p2 = valid_profile();
        p2["persona_card"]["backstory"] = serde_json::json!("字".repeat(501));
        assert!(validate_persona_profile(&p2).is_err(), "501 字 backstory 应拒");
        let mut p3 = valid_profile();
        p3["mood_baseline"] = serde_json::json!({ "pleasure": 1.5 });
        assert!(validate_persona_profile(&p3).is_err(), "mood 越界应拒");
    }

    // ---------- BI 轮：B 站凭据托管与健康检查 ----------

    const TEST_COOKIE: &str = "SESSDATA=abc123def456; bili_jct=xyz789";

    #[tokio::test]
    async fn credential_set_clear_400() {
        let state = test_state().await;
        let base = serve(state).await;
        let client = reqwest::Client::new();
        // 空 → 清除（首次本无 cookie）
        let r: serde_json::Value = client
            .put(format!("{base}/api/bili/credential"))
            .json(&serde_json::json!({ "cookie": "" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["has_cookie"], false);
        // 缺 SESSDATA → 400
        let resp = client
            .put(format!("{base}/api/bili/credential"))
            .json(&serde_json::json!({ "cookie": "just-some-text" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 超 2048 → 400
        let long = format!("SESSDATA={}", "a".repeat(2100));
        let resp = client
            .put(format!("{base}/api/bili/credential"))
            .json(&serde_json::json!({ "cookie": long }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 合法 → 存
        let r: serde_json::Value = client
            .put(format!("{base}/api/bili/credential"))
            .json(&serde_json::json!({ "cookie": TEST_COOKIE }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["has_cookie"], true);
        // 再清除
        let r: serde_json::Value = client
            .put(format!("{base}/api/bili/credential"))
            .json(&serde_json::json!({ "cookie": "  " }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["has_cookie"], false);
    }

    #[tokio::test]
    async fn credential_get_no_leak() {
        let state = test_state().await;
        state.store.set_raw("bili_cookie", TEST_COOKIE).unwrap();
        state.store.set_raw("bili_last_ok", "true").unwrap();
        state.store.set_raw("bili_uname", "测试UP").unwrap();
        let base = serve(state).await;
        let body: serde_json::Value = reqwest::get(format!("{base}/api/bili/credential")).await.unwrap().json().await.unwrap();
        assert_eq!(body["has_cookie"], true);
        assert_eq!(body["last_ok"], true);
        assert_eq!(body["uname"], "测试UP");
        // 响应序列化串严禁含 cookie 值（SESSDATA=abc123def456 / bili_jct=xyz789 任一）
        let s = body.to_string();
        assert!(!s.contains("abc123def456"), "响应不得含 cookie 片段: {s}");
        assert!(!s.contains("xyz789"), "响应不得含 cookie 片段: {s}");
        assert!(!s.contains("SESSDATA="), "响应不得含 SESSDATA 明文: {s}");
    }

    /// mock nav 端点（GET），返回固定 JSON 并计数请求次数。
    async fn spawn_nav_mock(json_body: serde_json::Value) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let cnt = std::sync::Arc::new(AtomicUsize::new(0));
        let c2 = std::sync::Arc::clone(&cnt);
        let app = Router::new().route(
            "/x/web-interface/nav",
            axum::routing::get(move || {
                let c = std::sync::Arc::clone(&c2);
                let body = json_body.clone();
                async move {
                    c.fetch_add(1, Ordering::SeqCst);
                    Json(body)
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (format!("http://{addr}/x/web-interface/nav"), cnt)
    }

    #[tokio::test]
    async fn bili_check_three_paths() {
        use std::sync::atomic::Ordering;
        let state = test_state().await;
        // 形态 A：code0 + isLogin + uname → ok
        let (url_a, cnt_a) = spawn_nav_mock(serde_json::json!({
            "code": 0, "data": { "isLogin": true, "mid": 12345, "uname": "真UP" }
        })).await;
        state.store.set_raw("bili_cookie", TEST_COOKIE).unwrap();
        let r = check_bili_credential_at(&state, &url_a).await;
        assert_eq!(r["ok"], true);
        assert_eq!(r["uname"], "真UP");
        assert_eq!(r["mid"], "12345");
        assert_eq!(cnt_a.load(Ordering::SeqCst), 1, "形态A 应触网 1 次");
        assert_eq!(state.store.get_raw("bili_last_ok").as_deref(), Some("true"));
        assert_eq!(state.store.get_raw("bili_uname").as_deref(), Some("真UP"));

        // 形态 B：code -101 → 凭据失效
        let (url_b, _cnt_b) = spawn_nav_mock(serde_json::json!({
            "code": -101, "message": "账号未登录", "data": { "isLogin": false }
        })).await;
        let r = check_bili_credential_at(&state, &url_b).await;
        assert_eq!(r["ok"], false);
        assert_eq!(r["reason"], "凭据失效或未登录");
        assert_eq!(state.store.get_raw("bili_last_ok").as_deref(), Some("false"));
        assert!(state.store.get_raw("bili_last_reason").unwrap().contains("失效"));

        // 形态 C：连接拒绝（127.0.0.1:1 不可达）→ 网络错误
        let r = check_bili_credential_at(&state, "http://127.0.0.1:1/x/web-interface/nav").await;
        assert_eq!(r["ok"], false);
        assert!(r["reason"].as_str().unwrap().contains("网络错误"), "连接拒绝应为网络错误: {r}");
        assert_eq!(state.store.get_raw("bili_last_ok").as_deref(), Some("false"));

        // 无 cookie → 不触网（mock 请求计数不增）
        state.store.delete_raw("bili_cookie").unwrap();
        let (url_d, cnt_d) = spawn_nav_mock(serde_json::json!({ "code": 0, "data": { "isLogin": true } })).await;
        let r = check_bili_credential_at(&state, &url_d).await;
        assert_eq!(r["ok"], false);
        assert_eq!(r["reason"], "未配置 Cookie");
        assert_eq!(cnt_d.load(Ordering::SeqCst), 0, "无 cookie 不得触网（mock 收 0 请求）");
    }

    /// UI3q B5 §11.3/§11.4：写操作端点——GET 视图（jct 三态/停写标记/限额回显）+
    /// PUT 开关与限额（越界 400 / 开启清停写标记）+ 审计列表倒序。
    #[tokio::test]
    async fn bili_write_endpoints() {
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        // 缺省视图：关、无 jct、默认限额、计数 0
        let g: serde_json::Value = client.get(format!("{base}/api/bili/write")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["enabled"], false, "缺省关");
        assert_eq!(g["jct_present"], false, "无 cookie → 缺 jct");
        assert_eq!(g["caps"]["comment"], 3, "默认限额");
        assert_eq!(g["caps"]["like"], 10);
        assert_eq!(g["caps"]["min_interval_secs"], 1800);
        assert_eq!(g["today_like"], 0);
        assert!(g["auto_stopped"].is_null(), "未停写");
        assert_eq!(g["log"].as_array().unwrap().len(), 0);
        // 无 jct 的 cookie → 仍缺 jct（§11.3 禁用面）
        state.store.set_raw("bili_cookie", "SESSDATA=abc").unwrap();
        let g: serde_json::Value = client.get(format!("{base}/api/bili/write")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["jct_present"], false, "无 bili_jct 的 cookie 不得判可用");
        // 完整 cookie → jct 可用
        state.store.set_raw("bili_cookie", TEST_COOKIE).unwrap();
        let g: serde_json::Value = client.get(format!("{base}/api/bili/write")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["jct_present"], true, "含 bili_jct → 可用");
        // 开关注入 + 限额自定义
        let r: serde_json::Value = client.put(format!("{base}/api/bili/write"))
            .json(&serde_json::json!({ "enabled": true, "caps": { "comment": 2, "like": 5, "min_interval_secs": 600 } }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(state.store.get_raw(crate::bili_write::WRITE_ENABLED_KEY).as_deref(), Some("1"));
        assert_eq!(state.store.get_raw(crate::bili_write::WRITE_CAPS_KEY).as_deref(), Some(r#"{"comment":2,"like":5,"min_interval_secs":600}"#));
        // 限额越界 → 400（原值不动）
        let resp = client.put(format!("{base}/api/bili/write"))
            .json(&serde_json::json!({ "caps": { "comment": 99, "like": 10, "min_interval_secs": 1800 } }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "评论限额越界应 400");
        let g: serde_json::Value = client.get(format!("{base}/api/bili/write")).send().await.unwrap().json().await.unwrap();
        assert_eq!(g["caps"]["comment"], 2, "越界不覆盖原值");
        // 停写标记面：模拟 §11.4 自动停写 → GET 回显；重新开启清除
        state.store.set_raw(crate::bili_write::WRITE_AUTO_STOP_KEY, "风控停写: code -352").unwrap();
        let g: serde_json::Value = client.get(format!("{base}/api/bili/write")).send().await.unwrap().json().await.unwrap();
        assert!(g["auto_stopped"].as_str().unwrap().contains("-352"), "停写原因回显");
        let _: serde_json::Value = client.put(format!("{base}/api/bili/write"))
            .json(&serde_json::json!({ "enabled": true }))
            .send().await.unwrap().json().await.unwrap();
        let g: serde_json::Value = client.get(format!("{base}/api/bili/write")).send().await.unwrap().json().await.unwrap();
        assert!(g["auto_stopped"].is_null(), "手动开启清除停写标记");
        // 审计列表（§11.2 字段全 + 倒序）
        let now = crate::chat::memory::now_secs();
        state.store.bili_write_insert(now, "like", "BV1xx", "123", "group:G1", "ok", "");
        state.store.bili_write_insert(now + 1, "comment", "BV1xx", "123", "group:G1", "limited", "当日限额已满");
        let g: serde_json::Value = client.get(format!("{base}/api/bili/write/log?limit=10")).send().await.unwrap().json().await.unwrap();
        let items = g["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["status"], "limited", "新在前");
        assert_eq!(items[0]["error"], "当日限额已满");
        assert_eq!(items[1]["action"], "like");
        // 关闭（不碰停写标记）
        let _: serde_json::Value = client.put(format!("{base}/api/bili/write"))
            .json(&serde_json::json!({ "enabled": false }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(state.store.get_raw(crate::bili_write::WRITE_ENABLED_KEY).as_deref(), Some("0"));
    }

    // ================= UI-1 轮：调试对话台 / 日志端点 / metrics / tokens =================

    /// LLM mock：/v1/chat/completions 双形态——stream=true 回 SSE 帧，否则 JSON+usage。
    /// 返回 (base, seen)；seen 记每次请求 body（用于断言 stream 标志）。
    async fn spawn_llm_mock(content: &str) -> (String, Arc<std::sync::Mutex<Vec<serde_json::Value>>>) {
        use axum::routing::post;
        let content = content.to_string();
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = Arc::clone(&seen);
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                let content = content.clone();
                async move {
                    let is_stream = body["stream"].as_bool().unwrap_or(false);
                    seen.lock().unwrap().push(body);
                    if is_stream {
                        // 单段 SSE：一个 delta 帧 + [DONE]（无 usage 帧——对齐 T0 实测）
                        let frame = format!(
                            "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{content}\"}}}}]}}\n\ndata: [DONE]\n\n"
                        );
                        (
                            [(axum::http::header::CONTENT_TYPE, axum::http::HeaderValue::from_static("text/event-stream"))],
                            frame,
                        ).into_response()
                    } else {
                        let json = serde_json::json!({
                            "choices": [{ "message": { "content": content } }],
                            "usage": { "prompt_tokens": 9, "completion_tokens": 5 }
                        })
                        .to_string();
                        Json(serde_json::from_str::<serde_json::Value>(&json).unwrap()).into_response()
                    }
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    /// 注入 LlmClient 指向 mock（生产 llm_base_url 是假地址，必须覆写才能触 mock）。
    async fn bind_llm(state: &Arc<AppState>, base: &str) {
        *state.llm.write().await =
            Some(Arc::new(crate::chat::llm::LlmClient::new(base, "K", "M")));
    }

    /// UI-3k §1 测试 mock：LlmClient 指向，记录 (Authorization 头, body)——路线指纹断言
    /// （客户端缓存的 key/model 随 供应商保存/改绑 是否热重建；脱敏由断言串本身保证，不落盘不明文）。
    async fn spawn_llm_mock_with_auth(content: &str) -> (String, Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>) {
        use axum::routing::post;
        let content = content.to_string();
        let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, serde_json::Value)>::new()));
        let seen2 = Arc::clone(&seen);
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |headers: axum::http::HeaderMap, Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                let content = content.clone();
                async move {
                    let auth = headers.get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok()).map(|s| s.to_string()).unwrap_or_default();
                    seen.lock().unwrap().push((auth, body));
                    let json = serde_json::json!({
                        "choices": [{ "message": { "content": content } }],
                        "usage": { "prompt_tokens": 9, "completion_tokens": 5 }
                    })
                    .to_string();
                    Json(serde_json::from_str::<serde_json::Value>(&json).unwrap()).into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    /// UI-3k §1：改绑/改 key 不重启 → 下一调用命中新供应商（llm 走 reload_routes 重建；vision 现读现裁决）。
    #[tokio::test]
    async fn ui3k_rebind_no_restart_switches_provider() {
        let state = test_state().await;
        // 双 LLM mock（指纹：各自 base + 记录 auth/model）
        let (a_base, a_seen) = spawn_llm_mock_with_auth("hi-a").await;
        let (b_base, b_seen) = spawn_llm_mock_with_auth("hi-b").await;
        state.store.providers_set(&[
            serde_json::json!({"id":"prov-a","name":"A","base_url":a_base,"api_key":"KEY_A","context_window":0,"vision":false,"supports_image_gen":false,"models":["ma"]}),
            serde_json::json!({"id":"prov-b","name":"B","base_url":b_base,"api_key":"KEY_B","context_window":0,"vision":false,"supports_image_gen":false,"models":["mb"]}),
        ]);
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        // 绑定 llm=prov-a → llm_test 命中 A
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "prov-a", "llm_model": "ma" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let r: serde_json::Value = client.post(format!("{base}/api/llm/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        {
            let a = a_seen.lock().unwrap();
            assert_eq!(a.len(), 1, "绑定后 llm_test 应命中 prov-a mock");
            assert_eq!(a[0].0, "Bearer KEY_A", "指纹: prov-a key");
            assert_eq!(a[0].1["model"], "ma");
        }
        assert_eq!(b_seen.lock().unwrap().len(), 0, "prov-b 未绑定不得命中");
        // 改绑 llm=prov-b（不重启）→ 下一 llm_test 即命中 B（reload_routes 重建 state.llm）
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "prov-b", "llm_model": "mb" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let r: serde_json::Value = client.post(format!("{base}/api/llm/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        {
            let b = b_seen.lock().unwrap();
            assert_eq!(b.len(), 1, "改绑后 llm_test 应命中 prov-b mock（不重启）");
            assert_eq!(b[0].0, "Bearer KEY_B", "指纹: prov-b key");
            assert_eq!(b[0].1["model"], "mb");
        }
        assert_eq!(a_seen.lock().unwrap().len(), 1, "改绑后 prov-a 不得再命中");
        // vision 切换（现读现裁决线，回归守护）：打标命中随 binding 即时切换
        let (va, va_seen) = spawn_vision_mock("desc-a").await;
        let (vb, vb_seen) = spawn_vision_mock("desc-b").await;
        let mut items = state.store.providers_get();
        items.push(serde_json::json!({"id":"pvis-a","name":"VA","base_url":va,"api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":["vm"]}));
        items.push(serde_json::json!({"id":"pvis-b","name":"VB","base_url":vb,"api_key":"VK","context_window":0,"vision":true,"supports_image_gen":false,"models":["vm"]}));
        state.store.providers_set(&items);
        let h = "f".repeat(64);
        seed_sticker(&state, &h, "png", b"imgF").await;
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "vision": "pvis-a" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/{h}/describe"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(va_seen.lock().unwrap().len(), 1, "vision 绑 A 应命中 A mock");
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "vision": "pvis-b" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let r: serde_json::Value = client.post(format!("{base}/api/stickers/{h}/describe"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(vb_seen.lock().unwrap().len(), 1, "vision 改绑 B 后打标应命中 B mock（不重启）");
        assert_eq!(va_seen.lock().unwrap().len(), 1, "vision 改绑后 A 不得再命中");
    }

    /// UI-3k §1（stale 修复线）：改绑定供应商的 api_key 并整表保存（不重启）→
    /// LLM 路线指纹（auth 头 key）随保存热更新；修前该线 stale（缓存客户端仍携旧 key）。
    #[tokio::test]
    async fn ui3k_providers_save_hot_applies_llm_key() {
        let state = test_state().await;
        let (a_base, a_seen) = spawn_llm_mock_with_auth("hi-key").await;
        state.store.providers_set(&[
            serde_json::json!({"id":"prov-a","name":"A","base_url":a_base,"api_key":"KEY_A","context_window":0,"vision":false,"supports_image_gen":false,"models":["ma"]}),
        ]);
        let base = serve(state.clone()).await;
        let client = reqwest::Client::new();
        // 绑定 llm=prov-a → 指纹 KEY_A
        let r: serde_json::Value = client.put(format!("{base}/api/providers/bindings"))
            .json(&serde_json::json!({ "llm": "prov-a", "llm_model": "ma" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        let r: serde_json::Value = client.post(format!("{base}/api/llm/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        assert_eq!(a_seen.lock().unwrap()[0].0, "Bearer KEY_A", "绑定后指纹应为 KEY_A");
        // 改该供应商 api_key 并整表保存（GET 现表 → 改键 → POST；不重启）
        let mut items = state.store.providers_get();
        let row = items.iter_mut().find(|p| p["id"] == "prov-a").unwrap();
        row["api_key"] = serde_json::json!("KEY_A_NEW");
        let r: serde_json::Value = client.post(format!("{base}/api/providers"))
            .json(&serde_json::json!({ "items": items }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        // 下一 llm_test 的路线指纹（auth 头）应为新 key（reload_routes 已重建客户端）
        let r: serde_json::Value = client.post(format!("{base}/api/llm/test"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true, "{r}");
        {
            let calls = a_seen.lock().unwrap();
            assert_eq!(calls.len(), 2, "两次 llm_test 均应到达 mock");
            assert_eq!(calls[1].0, "Bearer KEY_A_NEW", "改 key 保存后指纹应热更新为新 key（修前此处 stale 为 KEY_A）");
            assert_eq!(calls[1].1["model"], "ma");
        }
        // cfg 指纹同步：绑定命中 → llm_base_url 维持供应商 base，key 非空
        let cfg: serde_json::Value = reqwest::get(format!("{base}/api/config")).await.unwrap().json().await.unwrap();
        assert_eq!(cfg["llm_base_url"], a_base, "绑定优先序不变：命中供应商 base");
        assert_eq!(cfg["has_llm_api_key"], true);
    }

    /// 解析 SSE 响应全文为事件序列 [(event, data)]（axum 帧格式：event:name\ndata:...\n\n）。
    fn parse_sse_frames(body: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for chunk in body.split("\n\n") {
            let mut event = String::new();
            let mut data = String::new();
            for line in chunk.lines() {
                if let Some(e) = line.strip_prefix("event:") {
                    event = e.trim_start().to_string();
                } else if let Some(d) = line.strip_prefix("data:") {
                    data.push_str(d.trim_start());
                }
            }
            if !event.is_empty() {
                out.push((event, data));
            }
        }
        out
    }

    /// 找事件序列中某 event 的首个 data（无则 None）。
    fn sse_data(frames: &[(String, String)], want: &str) -> Option<String> {
        frames.iter().find(|(e, _)| e == want).map(|(_, d)| d.clone())
    }

    /// POST /api/debug/chat 收全文（SSE 一次性读尽——管线短，无超时风险）。
    async fn debug_chat_post(base: &str, payload: serde_json::Value) -> String {
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/debug/chat"))
            .json(&payload)
            .send()
            .await
            .unwrap();
        let status = resp.status();
        let body = resp.text().await.unwrap();
        assert_eq!(status, 200, "调试台应 200 SSE，实际 {status}，body: {body}");
        body
    }

    /// 轮询等待 debug_busy 复位（管线 spawn 异步；done 事件已发即近似完成，兜底再等旗标）。
    async fn wait_debug_idle(state: &Arc<AppState>) {
        for _ in 0..100 {
            if !state.debug_busy.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn debug_chat_preview_flow() {
        // 预览：写 chatlog trial 行、token≥1、done.bubbles 非空；不写 history、0 真实发送
        let (send_base, seen) = spawn_proactive_mock("ok").await;
        let state = test_state_with_base(Some(&send_base)).await;
        let (llm_base, _lseem) = spawn_llm_mock("你好呀小鱼").await;
        bind_llm(&state, &llm_base).await;
        let base = serve(Arc::clone(&state)).await;

        let body = debug_chat_post(&base, serde_json::json!({ "text": "在吗", "chat_id": "c2c:U1" })).await;
        let frames = parse_sse_frames(&body);
        assert_eq!(sse_data(&frames, "status").as_deref(), Some("{\"stage\":\"building\"}"));
        assert!(sse_data(&frames, "token").is_some(), "至少一个 token 事件");
        let done_json: serde_json::Value =
            serde_json::from_str(&sse_data(&frames, "done").expect("done 事件")).unwrap();
        assert!(!done_json["bubbles"].as_array().unwrap().is_empty());
        assert_eq!(done_json["sent"], false, "预览不发送");
        assert_eq!(done_json["chatlog"], "trial");
        // usage 定型：流式成功 → 0 + no_usage=true
        assert_eq!(done_json["usage"]["no_usage"], true);
        assert_eq!(done_json["usage"]["prompt_tokens"], 0);

        // 真实发送端 0 命中
        assert_eq!(seen.lock().unwrap().len(), 0, "预览不得发送");
        // history 未写
        let chat = crate::chat::session::ChatId::C2c("U1".into());
        let session = state.sessions.get_or_create(&chat).await;
        assert_eq!(session.recent(50).await.len(), 0, "预览不得写 history");

        // chatlog 当日文件出现 trial:true 行（经 GET /api/chatlog?date= 今日 查询，免 dir 访问）
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log: serde_json::Value =
            reqwest::get(format!("{base}/api/chatlog?date={today}")).await.unwrap().json().await.unwrap();
        let trial_rows: Vec<_> = log["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["trial"] == serde_json::Value::Bool(true) && r["text"] == "你好呀小鱼")
            .collect();
        assert_eq!(trial_rows.len(), 1, "应恰有一条 trial 行: {log}");

        wait_debug_idle(&state).await;
    }

    #[tokio::test]
    async fn debug_chat_real_send() {
        // 真实发送：trial 关 + 有窗口 → send 命中 + history+2 + chatlog 非 trial（[debug sent] 行）
        let (send_base, seen) = spawn_proactive_mock("ok").await;
        let state = test_state_with_base(Some(&send_base)).await;
        state.trial.store(false, std::sync::atomic::Ordering::SeqCst);
        let (llm_base, _l) = spawn_llm_mock("真实回复").await;
        bind_llm(&state, &llm_base).await;
        let chat = crate::chat::session::ChatId::C2c("U1".into());
        state.windows.record(&chat, "msg-1").await;
        let base = serve(Arc::clone(&state)).await;

        let body = debug_chat_post(
            &base,
            serde_json::json!({ "text": "发我", "chat_id": "c2c:U1", "real_send": true }),
        )
        .await;
        let frames = parse_sse_frames(&body);
        let done_json: serde_json::Value =
            serde_json::from_str(&sse_data(&frames, "done").expect("done 事件")).unwrap();
        assert_eq!(done_json["sent"], true);
        assert_eq!(done_json["chatlog"], "sent");
        assert_eq!(seen.lock().unwrap().len(), 1, "真实发送应命中 1 次");

        // history 写入 user + assistant 两条
        let session = state.sessions.get_or_create(&chat).await;
        let recent = session.recent(50).await;
        assert_eq!(recent.len(), 2, "真实发送写 history 2 条");
        assert_eq!(recent[0].role, crate::chat::session::Role::User);
        assert_eq!(recent[1].role, crate::chat::session::Role::Assistant);

        // chatlog 有 [debug sent] 行（record，非 trial）
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log: serde_json::Value =
            reqwest::get(format!("{base}/api/chatlog?date={today}")).await.unwrap().json().await.unwrap();
        let has_sent = log["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["text"] == "[debug sent]" && r.get("trial").is_none());
        assert!(has_sent, "应有一条 [debug sent] 非 trial 流水: {log}");

        wait_debug_idle(&state).await;
    }

    #[tokio::test]
    async fn debug_chat_trial_mode_forces_preview() {
        // trial 铁律高于 real_send 开关：trial 开 + real_send=true → 仍预览（0 发送、写 trial 行）
        let (send_base, seen) = spawn_proactive_mock("ok").await;
        let state = test_state_with_base(Some(&send_base)).await;
        // trial 默认即 true，不关
        let (llm_base, _l) = spawn_llm_mock("测试回落").await;
        bind_llm(&state, &llm_base).await;
        // 即便有窗口也绝不发送
        let chat = crate::chat::session::ChatId::C2c("U1".into());
        state.windows.record(&chat, "msg-1").await;
        let base = serve(Arc::clone(&state)).await;

        let body = debug_chat_post(
            &base,
            serde_json::json!({ "text": "发我", "chat_id": "c2c:U1", "real_send": true }),
        )
        .await;
        let frames = parse_sse_frames(&body);
        let done_json: serde_json::Value =
            serde_json::from_str(&sse_data(&frames, "done").expect("done 事件")).unwrap();
        assert_eq!(done_json["sent"], false, "trial 开启时强制预览");
        assert_eq!(done_json["chatlog"], "trial");
        assert_eq!(seen.lock().unwrap().len(), 0, "trial 下不得真实发送");

        wait_debug_idle(&state).await;
    }

    #[tokio::test]
    async fn debug_chat_cleaning_never_bypassed() {
        // §10 红旗裁定：token = LLM 原始流（与主对话早发同源既有风险，不改流式清洗时序）；
        // 保证面在 done.bubbles——铁律 17：LLM 输出含 app_secret（SEC1）/llm_api_key（KEY1）
        // → bubbles 必过 cleaning（无明文 + [已脱敏]）。
        let state = test_state().await;
        let (llm_base, _l) = spawn_llm_mock("我的密钥是 SEC1 还有 KEY1 别泄露").await;
        bind_llm(&state, &llm_base).await;
        let base = serve(Arc::clone(&state)).await;

        let body = debug_chat_post(&base, serde_json::json!({ "text": "hi", "chat_id": "c2c:U1" })).await;
        let frames = parse_sse_frames(&body);
        let done_json: serde_json::Value =
            serde_json::from_str(&sse_data(&frames, "done").expect("done 事件")).unwrap();
        let bubbles_str = done_json["bubbles"].to_string();
        assert!(!bubbles_str.contains("SEC1"), "bubbles 不得含明文密钥: {bubbles_str}");
        assert!(!bubbles_str.contains("KEY1"), "bubbles 不得含明文密钥: {bubbles_str}");
        assert!(bubbles_str.contains("[已脱敏]"), "应替换为脱敏标记: {bubbles_str}");

        wait_debug_idle(&state).await;
    }

    #[tokio::test]
    async fn debug_chat_single_flight() {
        // 预置 debug_busy=true → 409
        let state = test_state().await;
        let (llm_base, _l) = spawn_llm_mock("x").await;
        bind_llm(&state, &llm_base).await;
        state.debug_busy.store(true, std::sync::atomic::Ordering::SeqCst);
        let base = serve(Arc::clone(&state)).await;

        let resp = reqwest::Client::new()
            .post(format!("{base}/api/debug/chat"))
            .json(&serde_json::json!({ "text": "你好", "chat_id": "c2c:U1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 409, "已有调试会话进行中应 409");
        // 409 后旗标不得被误复位（仍占用，由持锁方负责释放）
        assert!(state.debug_busy.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn debug_chat_owner_unbound_400() {
        // 不带 chat_id 且 owner 未绑定 → 400；且不污染 debug_busy（owner 检查在 swap 之前）
        let state = test_state().await; // owner_openid 默认空
        let (llm_base, _l) = spawn_llm_mock("x").await;
        bind_llm(&state, &llm_base).await;
        let base = serve(Arc::clone(&state)).await;

        let resp = reqwest::Client::new()
            .post(format!("{base}/api/debug/chat"))
            .json(&serde_json::json!({ "text": "你好" }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 400, "owner 未绑定应 400");
        assert!(!state.debug_busy.load(std::sync::atomic::Ordering::SeqCst), "400 不得占用单飞旗标");
    }

    #[tokio::test]
    async fn debug_chat_text_length_guards() {
        // 空 text → 400；超 500 字 → 400（均在校验链最前，不触 LLM）
        let state = test_state().await;
        let (llm_base, _l) = spawn_llm_mock("x").await;
        bind_llm(&state, &llm_base).await;
        let base = serve(Arc::clone(&state)).await;

        let resp = reqwest::Client::new()
            .post(format!("{base}/api/debug/chat"))
            .json(&serde_json::json!({ "text": "   ", "chat_id": "c2c:U1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 400, "空/纯空白 text → 400");

        let long = "字".repeat(501);
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/debug/chat"))
            .json(&serde_json::json!({ "text": long, "chat_id": "c2c:U1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 400, "超 500 字 → 400");
    }

    #[tokio::test]
    async fn debug_chat_markers_hit_not_executed() {
        // 标记命中仅展示、任何模式不执行：表情 2、draw 工具、无语气；bubbles 无 [[ 标记残留；0 发送
        let (send_base, seen) = spawn_proactive_mock("ok").await;
        let state = test_state_with_base(Some(&send_base)).await;
        let (llm_base, _l) = spawn_llm_mock("嗨[[表情:2]][[tool:draw:一只猫]]").await;
        bind_llm(&state, &llm_base).await;
        let base = serve(Arc::clone(&state)).await;

        let body = debug_chat_post(&base, serde_json::json!({ "text": "在吗", "chat_id": "c2c:U1" })).await;
        let frames = parse_sse_frames(&body);
        let done_json: serde_json::Value =
            serde_json::from_str(&sse_data(&frames, "done").expect("done 事件")).unwrap();
        assert_eq!(done_json["markers"]["stickers"], 2, "表情命中 2");
        assert_eq!(done_json["markers"]["tool"], "draw", "工具命中 draw");
        assert_eq!(done_json["markers"]["voice"], false, "无语气标记");
        // 不执行：真实发送 0 命中；bubbles 内无任何 [[ 标记残留
        assert_eq!(seen.lock().unwrap().len(), 0, "调试台不得执行工具/表情");
        let bubbles_str = done_json["bubbles"].to_string();
        assert!(!bubbles_str.contains("[["), "bubbles 不得残留标记: {bubbles_str}");
        assert!(!bubbles_str.contains("draw"), "bubbles 不得残留工具词: {bubbles_str}");

        wait_debug_idle(&state).await;
    }

    #[tokio::test]
    async fn debug_chat_real_send_no_window_error() {
        // 真实发送但无被动回复窗口 → error 事件，不发送
        let (send_base, seen) = spawn_proactive_mock("ok").await;
        let state = test_state_with_base(Some(&send_base)).await;
        state.trial.store(false, std::sync::atomic::Ordering::SeqCst);
        let (llm_base, _l) = spawn_llm_mock("无窗回复").await;
        bind_llm(&state, &llm_base).await;
        // 故意不 record window
        let base = serve(Arc::clone(&state)).await;

        let body = debug_chat_post(
            &base,
            serde_json::json!({ "text": "发我", "chat_id": "c2c:U1", "real_send": true }),
        )
        .await;
        let frames = parse_sse_frames(&body);
        let err = sse_data(&frames, "error").expect("无窗口应发 error 事件");
        assert!(err.contains("无被动回复窗口"), "error 应指明无窗口: {err}");
        assert!(sse_data(&frames, "done").is_none(), "无窗口不发 done");
        assert_eq!(seen.lock().unwrap().len(), 0, "无窗口不得发送");

        wait_debug_idle(&state).await;
    }

    #[tokio::test]
    async fn debug_chat_llm_unbound_resets_busy() {
        // LLM 未配置 → 400 且复位 debug_busy（不占用单飞）
        let state = test_state().await;
        *state.llm.write().await = None; // 解绑
        let base = serve(Arc::clone(&state)).await;
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/debug/chat"))
            .json(&serde_json::json!({ "text": "你好", "chat_id": "c2c:U1" }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 400, "LLM 未配置 → 400");
        assert!(!state.debug_busy.load(std::sync::atomic::Ordering::SeqCst), "失败路径须复位旗标");
    }

    // ---------- 日志端点族 ----------

    #[tokio::test]
    async fn logs_dates_and_pagination() {
        let state = test_state().await;
        let dir = state.log_dir.clone();
        std::fs::create_dir_all(&dir).unwrap();
        // 两个日期各写若干行（l5 为最新）
        std::fs::write(
            dir.join("yuwo.log.2030-01-01"),
            "line a1\nline a2\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("yuwo.log.2030-01-02"),
            "l1\nl2\nl3\nl4\nl5\n",
        )
        .unwrap();
        // 非命名文件应被忽略
        std::fs::write(dir.join("other.txt"), "x").unwrap();
        let base = serve(Arc::clone(&state)).await;

        // dates 降序
        let body: serde_json::Value =
            reqwest::get(format!("{base}/api/logs/dates")).await.unwrap().json().await.unwrap();
        assert_eq!(body["dates"], serde_json::json!(["2030-01-02", "2030-01-01"]));

        // offset=0 limit=2 → 最新两行、新→旧
        let r: serde_json::Value = reqwest::get(format!("{base}/api/logs?date=2030-01-02&offset=0&limit=2"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(r["total_lines"], 5);
        assert_eq!(r["rows"], serde_json::json!(["l5", "l4"]));
        // offset=2 → 再上翻两行
        let r: serde_json::Value = reqwest::get(format!("{base}/api/logs?date=2030-01-02&offset=2&limit=2"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(r["rows"], serde_json::json!(["l3", "l2"]));
        // offset=4 limit=2 → 只剩最旧一行
        let r: serde_json::Value = reqwest::get(format!("{base}/api/logs?date=2030-01-02&offset=4&limit=2"))
            .await.unwrap().json().await.unwrap();
        assert_eq!(r["rows"], serde_json::json!(["l1"]));

        // 缺日期 → 404
        let resp = reqwest::get(format!("{base}/api/logs?date=2029-12-31")).await.unwrap();
        assert_eq!(resp.status(), 404);
        // 非法 date → 400
        let resp = reqwest::get(format!("{base}/api/logs?date=../etc")).await.unwrap();
        assert_eq!(resp.status(), 400);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn logs_download_attachment() {
        let state = test_state().await;
        let dir = state.log_dir.clone();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("yuwo.log.2030-03-03"), "hello log\n").unwrap();
        let base = serve(Arc::clone(&state)).await;

        let resp = reqwest::get(format!("{base}/api/logs/download?date=2030-03-03")).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert!(resp
            .headers()
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("attachment; filename=\"yuwo.2030-03-03.log\""));
        assert_eq!(resp.text().await.unwrap(), "hello log\n");

        // 缺日期 → 404；非法 → 400
        assert_eq!(reqwest::get(format!("{base}/api/logs/download?date=2030-03-04")).await.unwrap().status(), 404);
        assert_eq!(reqwest::get(format!("{base}/api/logs/download?date=bad")).await.unwrap().status(), 400);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn logs_dir_put_get_clear() {
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let new_dir = std::env::temp_dir().join(format!("yuwo-logdir-{}", std::process::id()));
        std::fs::remove_dir_all(&new_dir).ok();

        // GET 初始：无 kv → 回落 state.log_dir，needs_restart=false
        let r: serde_json::Value = reqwest::get(format!("{base}/api/logs/dir")).await.unwrap().json().await.unwrap();
        assert_eq!(r["needs_restart"], false);
        assert_eq!(r["dir"].as_str().unwrap(), state.log_dir.to_string_lossy().as_ref());

        // PUT 新目录 → {ok, needs_restart:true} + kv set_raw
        let r: serde_json::Value = reqwest::Client::new()
            .put(format!("{base}/api/logs/dir"))
            .json(&serde_json::json!({ "dir": new_dir.to_str().unwrap() }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["needs_restart"], true);
        assert_eq!(state.store.get_raw("log_dir").as_deref(), Some(new_dir.to_str().unwrap()));
        assert!(state.needs_restart());
        // GET 现值反映 kv，且与启动值不一致 → needs_restart=true
        let r: serde_json::Value = reqwest::get(format!("{base}/api/logs/dir")).await.unwrap().json().await.unwrap();
        assert_eq!(r["dir"], new_dir.to_str().unwrap());
        assert_eq!(r["needs_restart"], true);

        // PUT 空 → 清除回默认
        let r: serde_json::Value = reqwest::Client::new()
            .put(format!("{base}/api/logs/dir"))
            .json(&serde_json::json!({ "dir": "   " }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert!(state.store.get_raw("log_dir").map(|s| s.trim().is_empty()).unwrap_or(true));

        std::fs::remove_dir_all(&new_dir).ok();
    }

    // ---------- metrics / tokens ----------

    #[tokio::test]
    async fn metrics_endpoint_fields() {
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;
        let r: serde_json::Value = reqwest::get(format!("{base}/api/metrics")).await.unwrap().json().await.unwrap();
        assert!(r["rss_kb"].as_i64().unwrap() > 0, "rss_kb 应 >0（/proc/self/status）");
        assert!(r["workers"].as_u64().unwrap() >= 1);
        assert!(r["available_parallelism"].as_u64().unwrap() >= 1);
        let expect_mode = if cfg!(feature = "embed-web") { "embed" } else { "disk" };
        assert_eq!(r["build_mode"], expect_mode, "build_mode 随 embed-web 特性切换");
        assert_eq!(r["version"], env!("CARGO_PKG_VERSION"));
        assert!(r["uptime_secs"].as_u64().is_some());
    }

    #[tokio::test]
    async fn tokens_summary_and_recent_endpoints() {
        let state = test_state().await;
        let now = crate::chat::memory::now_secs();
        state.store.token_insert("c2c:U1", "main", "M", 100, 200, false, now);
        state.store.token_insert("c2c:U1", "extract", "M", 10, 20, false, now + 1);
        state.store.token_insert("group:G1", "dream", "M", 0, 0, true, now + 2);
        let base = serve(Arc::clone(&state)).await;

        // summary：days 默认 14；total 覆盖今日三行
        let r: serde_json::Value = reqwest::get(format!("{base}/api/tokens/summary")).await.unwrap().json().await.unwrap();
        assert_eq!(r["daily"].as_array().unwrap().len(), 14, "days 默认 14 逐日填充");
        assert_eq!(r["total"]["calls"], 3);
        assert_eq!(r["total"]["prompt"], 110);
        assert_eq!(r["by_caller"][0]["caller"], "main", "按 prompt+completion 降序");
        // days 越界 clamp 到 365
        let r: serde_json::Value = reqwest::get(format!("{base}/api/tokens/summary?days=99999")).await.unwrap().json().await.unwrap();
        assert_eq!(r["daily"].as_array().unwrap().len(), 365);

        // recent：limit 默认 50，倒序最新在前
        let r: serde_json::Value = reqwest::get(format!("{base}/api/tokens/recent")).await.unwrap().json().await.unwrap();
        let items = r["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["caller"], "dream", "ts 最大在前");
        assert_eq!(items[0]["no_usage"], true);
        // limit clamp 到 500 上限（传超大不报错）
        let r: serde_json::Value = reqwest::get(format!("{base}/api/tokens/recent?limit=999999")).await.unwrap().json().await.unwrap();
        assert_eq!(r["items"].as_array().unwrap().len(), 3);
    }

    /// UI-3a 轮：星图端点（主题聚合；形状 {total,topics} + max_topics clamp + chat 过滤 + 非法入参 400）。
    #[tokio::test]
    async fn memory_graph_endpoint() {
        let state = test_state().await;
        let now = crate::chat::memory::now_secs();
        state.store.memory_insert("喜欢冰美式", "c2c:U1", 1.0, now, crate::store::MEMORY_CAP);
        state.store.memory_insert("冰箱里还有冰美式", "c2c:U1", 1.0, now, crate::store::MEMORY_CAP);
        state.store.memory_insert("今天天气晴朗", "c2c:U1", 1.0, now, crate::store::MEMORY_CAP);
        state.store.memory_insert("服务器部署", "group:G1", 1.0, now, crate::store::MEMORY_CAP);
        let base = serve(Arc::clone(&state)).await;

        // 全部会话：冰美式簇 2 + 杂项 2；total=4
        let r: serde_json::Value = reqwest::get(format!("{base}/api/memory/graph")).await.unwrap().json().await.unwrap();
        assert_eq!(r["total"].as_u64().unwrap(), 4);
        let topics = r["topics"].as_array().unwrap();
        assert_eq!(topics.len(), 2, "冰美式 + 杂项");
        assert_eq!(topics[0]["label"].as_str().unwrap(), "冰美式");
        assert_eq!(topics[0]["count"].as_u64().unwrap(), 2);
        assert_eq!(topics[0]["chats"].as_array().unwrap(), &vec![serde_json::json!("c2c:U1")]);
        assert_eq!(topics[0]["samples"].as_array().unwrap().len(), 2);
        assert_eq!(topics[0]["color_index"].as_u64().unwrap(), 0);

        // chat 过滤：group:G1 仅一条 → 无共享 → 杂项 1 / total 1
        let r: serde_json::Value =
            reqwest::get(format!("{base}/api/memory/graph?chat=group:G1")).await.unwrap().json().await.unwrap();
        assert_eq!(r["total"].as_u64().unwrap(), 1);
        assert_eq!(r["topics"].as_array().unwrap()[0]["label"].as_str().unwrap(), "杂项");

        // max_topics clamp：传 100 → 16（不报错，簇数仍受实际约束）
        let r: serde_json::Value =
            reqwest::get(format!("{base}/api/memory/graph?max_topics=100")).await.unwrap().json().await.unwrap();
        assert_eq!(r["total"].as_u64().unwrap(), 4, "clamp 后正常返回");

        // max_topics 非法（非数字）→ 400（Query 反序列化拒绝）
        let resp = reqwest::get(format!("{base}/api/memory/graph?max_topics=abc")).await.unwrap();
        assert_eq!(resp.status(), 400, "非法 max_topics 400");
    }

    /// UI-2 轮：记忆提取作用域 API（GET 回显 / PUT 枚举校验 / 非法值 400 / 清除回默认）。
    #[tokio::test]
    async fn extract_scope_api_roundtrip() {
        let state = test_state().await;
        let base = serve(Arc::clone(&state)).await;

        // GET 默认（未设 = 空串，零漂移）
        let r: serde_json::Value = reqwest::get(format!("{base}/api/memory/extract_scope")).await.unwrap().json().await.unwrap();
        assert_eq!(r["scope"], "", "默认空串");

        // PUT owner_only
        let r: serde_json::Value = reqwest::Client::new()
            .put(format!("{base}/api/memory/extract_scope"))
            .json(&serde_json::json!({ "scope": "owner_only" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(state.store.get_raw("memory_extract_scope").as_deref(), Some("owner_only"), "raw 家族写入");
        let r: serde_json::Value = reqwest::get(format!("{base}/api/memory/extract_scope")).await.unwrap().json().await.unwrap();
        assert_eq!(r["scope"], "owner_only", "GET 回读一致");

        // PUT 非法值 → 400
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/memory/extract_scope"))
            .json(&serde_json::json!({ "scope": "bogus" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "非法枚举 400");

        // PUT 空串清除回默认
        let _ = reqwest::Client::new()
            .put(format!("{base}/api/memory/extract_scope"))
            .json(&serde_json::json!({ "scope": "" }))
            .send().await.unwrap();
        assert_eq!(state.store.get_raw("memory_extract_scope").as_deref(), Some(""), "清除 = 空串");
    }

    /// UI-3f §4.4：记忆编辑 API（PUT 清洗/超长/空内容/不存在 id + 自动加 dream 保护 + 名单 GET/DELETE 解除）。
    #[tokio::test]
    async fn memory_item_update_and_protect_api() {
        let state = test_state().await;
        let now = crate::chat::memory::now_secs();
        let ok = state
            .store
            .memory_insert("原内容", "c2c:U1", 1.0, now, crate::store::MEMORY_CAP);
        assert!(ok);
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();

        // 取行 id
        let (_total, items) = state.store.memory_search(Some("c2c:U1"), None, 10, 0);
        let id = items[0].id;

        // PUT 空内容 → 400
        let resp = client
            .put(format!("{base}/api/memory/item"))
            .json(&serde_json::json!({ "id": id, "content": "   " }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "空内容 400");

        // PUT 超长（501 字）→ 400
        let resp = client
            .put(format!("{base}/api/memory/item"))
            .json(&serde_json::json!({ "id": id, "content": "字".repeat(501) }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "超长 400");

        // PUT 不存在的 id → 404
        let resp = client
            .put(format!("{base}/api/memory/item"))
            .json(&serde_json::json!({ "id": 999_999, "content": "内容" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 404, "不存在 id 404");

        // PUT 成功：清洗（secret 脱敏）+ 写回 + 自动加保护名单
        let r: serde_json::Value = client
            .put(format!("{base}/api/memory/item"))
            .json(&serde_json::json!({ "id": id, "content": "改后内容" }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["id"], id);
        let (_t, items2) = state.store.memory_search(Some("c2c:U1"), None, 10, 0);
        let row = items2.iter().find(|m| m.id == id).unwrap();
        assert_eq!(row.content, "改后内容", "content 写回");
        assert_eq!(row.weight, 1.0, "weight 不变");
        assert!(state.store.get_dream_protected().contains(&id), "PUT 自动加 dream 保护名单");

        // GET 保护名单含该 id
        let r: serde_json::Value =
            reqwest::get(format!("{base}/api/memory/protect")).await.unwrap().json().await.unwrap();
        let ids: Vec<i64> = r["ids"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect();
        assert!(ids.contains(&id), "GET 名单含该 id");

        // DELETE 解除保护（removed=true；二次 removed=false）
        let r: serde_json::Value = client
            .delete(format!("{base}/api/memory/protect/{id}"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["removed"], true, "解除保护 removed=true");
        assert!(!state.store.get_dream_protected().contains(&id), "名单已移出");
        let r: serde_json::Value = client
            .delete(format!("{base}/api/memory/protect/{id}"))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["removed"], false, "二次解除 removed=false");
    }

    /// UI-3g Z5：POST /api/memory/protect {id}（记忆主动保护；不存在 404；重复添加幂等 added=false）。
    #[tokio::test]
    async fn memory_protect_post_api() {
        let state = test_state().await;
        let now = chrono::Utc::now().timestamp();
        let ok = state
            .store
            .memory_insert("主动保护目标", "c2c:U1", 1.0, now, crate::store::MEMORY_CAP);
        assert!(ok);
        let base = serve(Arc::clone(&state)).await;
        let client = reqwest::Client::new();
        let (_total, items) = state.store.memory_search(Some("c2c:U1"), None, 10, 0);
        let id = items[0].id;

        // 不存在的 id → 404
        let resp = client
            .post(format!("{base}/api/memory/protect"))
            .json(&serde_json::json!({ "id": 99_999 }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 404, "不存在的记忆 404");

        // 首次添加 → added=true
        let r: serde_json::Value = client
            .post(format!("{base}/api/memory/protect"))
            .json(&serde_json::json!({ "id": id }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["ok"], true);
        assert_eq!(r["added"], true, "首次添加 true");
        assert!(state.store.get_dream_protected().contains(&id), "名单含该 id");

        // 重复添加 → 幂等 added=false，名单不重复追加
        let r: serde_json::Value = client
            .post(format!("{base}/api/memory/protect"))
            .json(&serde_json::json!({ "id": id }))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(r["added"], false, "重复添加幂等 false");
        assert_eq!(
            state.store.get_dream_protected().iter().filter(|x| **x == id).count(),
            1,
            "名单不重复追加"
        );
    }

    /// UI-2 轮：故事卡端点（§5.1 五场景：mock 200 / 垃圾 400 / secret 脱敏 / 越界 clamp / caller 断言）。
    #[tokio::test]
    async fn persona_story_five_scenarios() {
        // 草稿 JSON（含越界值：tags 8 项、12 字超长、big_five 越界、catchphrase 超长）
        let draft_json = r#"{"descriptor_tags":["t1","这是一个超过十二字的标签哦","t3","t4","t5","t6","t7","t8"],"big_five":{"openness":150,"conscientiousness":-5,"extraversion":50,"agreeableness":30,"neuroticism":200},"persona_card":{"backstory":"背景故事","speech_style":"口语化","catchphrase":["哈哈","一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十一二三四五","嘿嘿"],"first_message":"你好呀"}}"#;
        let state = test_state().await;
        let (llm_base, seen) = spawn_llm_mock(draft_json).await;
        bind_llm(&state, &llm_base).await;
        let base = serve(Arc::clone(&state)).await;

        // 场景 1：正常 200 + clamp + caller=regenerate 记账
        let r: serde_json::Value = reqwest::Client::new()
            .post(format!("{base}/api/persona_profile/story"))
            .json(&serde_json::json!({ "story": "一个爱钓鱼的沉默少女" }))
            .send().await.unwrap().json().await.unwrap();
        let d = &r["draft"];
        assert_eq!(d["descriptor_tags"].as_array().unwrap().len(), 6, "tags 截断 ≤6");
        let t12 = d["descriptor_tags"][1].as_str().unwrap();
        assert_eq!(t12.chars().count(), 12, "单 tag 截 ≤12 字");
        assert_eq!(d["big_five"]["openness"], 100, "越界上 clamp 100");
        assert_eq!(d["big_five"]["conscientiousness"], 0, "越界下 clamp 0");
        assert_eq!(d["big_five"]["neuroticism"], 100, "越界上 clamp 100");
        assert_eq!(d["persona_card"]["catchphrase"].as_array().unwrap().len(), 3);
        assert_eq!(d["persona_card"]["catchphrase"][1].as_str().unwrap().chars().count(), 30, "catchphrase 截 ≤30");
        let rows = state.store.token_recent(5);
        assert!(rows.iter().any(|row| row.caller == "regenerate"), "caller=regenerate 记账（token_log）");

        // 场景 2：story 长度校验（0 / >500 → 400）
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/persona_profile/story"))
            .json(&serde_json::json!({ "story": "  " }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "空 story 400");
        let long_story = "字".repeat(501);
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/persona_profile/story"))
            .json(&serde_json::json!({ "story": long_story }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "501 字 story 400");

        // 场景 3：LLM 输出垃圾（无 JSON）→ 400
        let (llm_base2, _) = spawn_llm_mock("这不是 JSON 内容").await;
        *state.llm.write().await = Some(std::sync::Arc::new(crate::chat::llm::LlmClient::new(llm_base2.as_str(), "K", "M")));
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/persona_profile/story"))
            .json(&serde_json::json!({ "story": "任意故事" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "垃圾输出 400");

        // 场景 4：LLM 输出含 secret → [已脱敏]（铁律 17 清洗不可绕过）
        let (llm_base3, _) = spawn_llm_mock("我的密钥是 SEC1 还有 KEY1 别泄露").await;
        *state.llm.write().await = Some(std::sync::Arc::new(crate::chat::llm::LlmClient::new(llm_base3.as_str(), "K", "M")));
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/persona_profile/story"))
            .json(&serde_json::json!({ "story": "任意故事" }))
            .send().await.unwrap();
        // 清洗把 SEC1/KEY1 → [已脱敏]，破坏 JSON 结构 → 400（如实）；关键断言：响应不得回显明文
        assert_eq!(resp.status(), 400, "脱敏后无 JSON 对象 → 400");
        let body = resp.text().await.unwrap();
        assert!(!body.contains("SEC1") && !body.contains("KEY1"), "明文 secret 不得回显: {body}");

        // 场景 5：LLM 未配置 400 + 请求体 system 逐字骨架
        *state.llm.write().await = None;
        let resp = reqwest::Client::new()
            .post(format!("{base}/api/persona_profile/story"))
            .json(&serde_json::json!({ "story": "任意故事" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400, "LLM 未配置 400");
        let sys_req: String = seen.lock().unwrap().first().map(|b| b["messages"][0]["content"].as_str().unwrap().to_string()).unwrap_or_default();
        assert!(sys_req.contains("你是人设编剧"), "system 逐字骨架入请求: {sys_req}");
    }

    // ---------- UI-3e C1：会话别名 API + 自动规则 ----------

    /// PUT manual → GET 显示 manual；DELETE → 回退 default；chatlog 并集 + last_ts。
    #[tokio::test]
    async fn chat_alias_manual_put_delete_fallback() {
        let state = test_state().await;
        state.cfg.write().await.owner_openid = "OWNER1".into();
        // chatlog 造一条 c2c:U1 流水（并集来源 + last_ts）
        let log_dir = chatlog_dir(&state.cfg.read().await.data_dir.clone());
        std::fs::create_dir_all(&log_dir).unwrap();
        std::fs::write(
            log_dir.join("2026-01-01.jsonl"),
            "{\"t\":\"2026-01-01T10:00:00+08:00\",\"chat_id\":\"c2c:U1\",\"openid\":\"U1\",\"role\":\"user\",\"text\":\"hi\"}\n",
        )
        .unwrap();
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");

        // 未命名：chatlog 并集命中，default 回退（尾号）
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chats")).await.unwrap().json().await.unwrap();
        let item = body["items"].as_array().unwrap().iter().find(|i| i["chat_id"] == "c2c:U1").cloned().unwrap();
        assert_eq!(item["kind"], "c2c");
        assert_eq!(item["source"], "default");
        assert_eq!(item["alias"], "私聊 · 尾号U1");
        assert_eq!(item["last_ts"], "2026-01-01T10:00:00+08:00");

        // PUT manual（1~24 字符）
        let r = reqwest::Client::new()
            .put(format!("{base}/api/chats/alias"))
            .json(&serde_json::json!({ "chat_id": "c2c:U1", "name": "小明" }))
            .send().await.unwrap();
        assert_eq!(r.status(), 200);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chats")).await.unwrap().json().await.unwrap();
        let item = body["items"].as_array().unwrap().iter().find(|i| i["chat_id"] == "c2c:U1").cloned().unwrap();
        assert_eq!(item["alias"], "小明");
        assert_eq!(item["source"], "manual");

        // name 越界 → 400（0 与 25 字符）
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/chats/alias"))
            .json(&serde_json::json!({ "chat_id": "c2c:U1", "name": "" }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/chats/alias"))
            .json(&serde_json::json!({ "chat_id": "c2c:U1", "name": "字".repeat(25) }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 400);
        // 24 字符边界 → 200
        let resp = reqwest::Client::new()
            .put(format!("{base}/api/chats/alias"))
            .json(&serde_json::json!({ "chat_id": "c2c:U1", "name": "字".repeat(24) }))
            .send().await.unwrap();
        assert_eq!(resp.status(), 200);

        // DELETE → 回退 default
        let r = reqwest::Client::new()
            .request(reqwest::Method::DELETE, format!("{base}/api/chats/alias"))
            .json(&serde_json::json!({ "chat_id": "c2c:U1" }))
            .send().await.unwrap();
        assert_eq!(r.status(), 200);
        let del: serde_json::Value = r.json().await.unwrap();
        assert_eq!(del["removed"], true);
        let body: serde_json::Value = reqwest::get(format!("{base}/api/chats")).await.unwrap().json().await.unwrap();
        let item = body["items"].as_array().unwrap().iter().find(|i| i["chat_id"] == "c2c:U1").cloned().unwrap();
        assert_eq!(item["source"], "default");
        assert_eq!(item["alias"], "私聊 · 尾号U1");
        // 表删空后键应已移除（kv raw）
        assert!(state.store.get_raw(crate::store::CHAT_ALIASES_KEY).is_none());
    }

    /// 自动规则三态：auto 写入 → manual 不被覆盖 → DELETE manual 后 auto 也不存在（回退 default）。
    #[tokio::test]
    async fn chat_alias_auto_rules_three_states() {
        let state = test_state().await;
        let store = std::sync::Arc::clone(&state.store);
        // ① 无记录 + nickname → 写 auto
        assert_eq!(store.record_group_alias("group:G1", "群昵称").unwrap(), true);
        let map = store.get_chat_aliases();
        assert_eq!(map["group:G1"]["name"], "群昵称");
        assert_eq!(map["group:G1"]["source"], "auto");
        // ② 已有 auto → nickname 更新仍写入（非 manual）
        assert_eq!(store.record_group_alias("group:G1", "新昵称").unwrap(), true);
        assert_eq!(store.get_chat_aliases()["group:G1"]["name"], "新昵称");
        // ③ manual → auto 不覆盖
        store.set_chat_alias("group:G1", "手动名", "manual").unwrap();
        assert_eq!(store.record_group_alias("group:G1", "群昵称2").unwrap(), false);
        assert_eq!(store.get_chat_aliases()["group:G1"]["name"], "手动名");
        assert_eq!(store.get_chat_aliases()["group:G1"]["source"], "manual");
        // 空 nickname 不写
        assert_eq!(store.record_group_alias("group:G2", "  ").unwrap(), false);
        assert!(store.get_chat_aliases().get("group:G2").is_none());
        // DELETE manual → 回退（auto 早已被 manual 取代，不存在）
        assert_eq!(store.remove_chat_alias("group:G1").unwrap(), true);
        assert!(store.get_chat_aliases().is_empty());
        // owner 默认名 + 群默认名（default_alias 纯函数）
        assert_eq!(default_alias("c2c:OWNER1", "OWNER1"), "主人");
        assert_eq!(default_alias("c2c:USER_9998", "OWNER1"), "私聊 · 尾号9998");
        assert_eq!(default_alias("group:G_1234", "OWNER1"), "群 · 尾号1234");
        assert_eq!(chat_kind("group:G1"), "group");
        assert_eq!(chat_kind("c2c:U1"), "c2c");
    }

    /// sessions 并集：get_or_create 的会话未出现在 chatlog/别名表也应返回（default）。
    #[tokio::test]
    async fn chat_alias_union_includes_sessions() {
        let state = test_state().await;
        state.sessions.get_or_create(&crate::chat::session::ChatId::Group("GS1".into())).await;
        let app = router(std::sync::Arc::clone(&state), PathBuf::from("/nonexistent-dist"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let body: serde_json::Value = reqwest::get(format!("http://{addr}/api/chats")).await.unwrap().json().await.unwrap();
        let item = body["items"].as_array().unwrap().iter().find(|i| i["chat_id"] == "group:GS1").cloned().unwrap();
        assert_eq!(item["kind"], "group");
        assert_eq!(item["source"], "default");
        assert_eq!(item["alias"], "群 · 尾号GS1");
        assert_eq!(item["last_ts"], "");
    }
}

// ---------- RES 轮：embed-web 模式测试（仅 --features embed-web 编译；需 web/dist 已 pnpm build） ----------
#[cfg(all(test, feature = "embed-web"))]
mod embed_tests {
    use super::*;

    /// 取嵌入键集中任一 .js 文件名（动态查找，免硬编码哈希名）；内置版只读内嵌内容，不碰磁盘。
    fn assets_js_name() -> String {
        match WebAssets::iter().find(|k| k.ends_with(".js")) {
            Some(k) => k.to_string(),
            None => "assets/none.js".to_string(),
        }
    }

    fn index_html_bytes() -> Vec<u8> {
        WebAssets::get("index.html").map(|f| f.data.to_vec()).expect("嵌入必须含 index.html")
    }

    #[test]
    fn embed_serves_index() {
        // /index.html（规整后 index.html）200 + text/html + no-cache 头
        let path = normalize_embed_path("/index.html");
        assert!(WebAssets::get(&path).is_some(), "index.html 应嵌入");
        assert_eq!(embed_content_type(&path), "text/html; charset=utf-8");
    }

    #[test]
    fn embed_spa_fallback() {
        // /platform/tools（SPA 前端路由，无文件扩展名）→ 兜底 index.html 内容
        let path = normalize_embed_path("/platform/tools");
        assert_eq!(path, "platform/tools", "规整：去前导斜杠");
        // 非 assets、无扩展名 → 走 index 兜底；内容应等于嵌入 index.html
        let index = index_html_bytes();
        assert!(!index.is_empty());
        // 直接请求该路径不应命中嵌入键（它是虚拟路由）
        assert!(WebAssets::get(&path).is_none(), "platform/tools 非实体文件");
        // 兜底逻辑：!is_asset && !has_ext → index；验证判定
        let is_asset_path = path.starts_with("assets/") || path.starts_with("/assets/");
        let has_ext = path.rsplit('/').next().unwrap_or("").contains('.');
        assert!(!is_asset_path && !has_ext, "platform/tools 应走 SPA 兜底");
    }

    #[test]
    fn embed_content_type_map() {
        // 真实 .js 资产 → javascript
        let js = assets_js_name();
        let ct = embed_content_type(&js);
        assert!(
            ct.contains("javascript"),
            ".js 应为 javascript，实际 {ct}: {js}"
        );
        // 不存在路径 → WebAssets::get None
        assert!(WebAssets::get("assets/definitely-not-exist-xyz.js").is_none());
        // 扩展名映射抽查
        assert_eq!(embed_content_type("a.css"), "text/css; charset=utf-8");
        assert_eq!(embed_content_type("a.png"), "image/png");
        assert_eq!(embed_content_type("a.webmanifest"), "application/manifest+json");
        assert_eq!(embed_content_type("a"), "application/octet-stream", "无扩展名默认 octet-stream");
    }

}
