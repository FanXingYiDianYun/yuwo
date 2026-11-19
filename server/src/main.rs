mod api;
mod chat;
mod config;
mod gateway;
mod logging;
mod store;
mod web;

use std::path::{Path, PathBuf};
use std::sync::Arc;

fn main() {
    // 加载 .env（存在才加载，不覆盖已有环境变量）
    let _ = dotenvy::dotenv();

    logging::init();

    let cfg = config::Config::from_env();
    tracing::info!("yuwo-server 启动: {cfg:?}");

    // 初始化存储（WAL + kv 占位表）
    match store::open(&cfg.data_dir) {
        Ok(conn) => {
            if let Err(e) = store::kv_set(&conn, "boot", &format!("{}", now_secs())) {
                tracing::warn!("kv 写入失败: {e}");
            }
        }
        Err(e) => tracing::error!("存储初始化失败: {e}"),
    }

    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime");
    runtime.block_on(async_main(cfg));
}

async fn async_main(cfg: config::Config) {
    let stats = gateway::StatsHandle::new();

    // 启动网关（无凭据时保持 not_configured），拿到事件广播接收器
    let events_rx = gateway::spawn(cfg.clone(), stats.clone());

    // 权限策略（env 组装）
    let access = chat::access::AccessPolicy {
        owner_openid: if cfg.owner_openid.is_empty() { None } else { Some(cfg.owner_openid.clone()) },
        allow_groups: cfg.allow_groups_set(),
        allow_private: cfg.allow_private_set(),
    };

    // LLM 客户端（未配 key 时为 None）
    let llm = if cfg.has_llm() {
        Some(Arc::new(chat::llm::LlmClient::new(&cfg.llm_base_url, &cfg.llm_api_key, &cfg.llm_model)))
    } else {
        None
    };

    // token 管理器与 REST 客户端（hub 发送用）
    let tokens = Arc::new(gateway::token::AccessTokenManager::new(cfg.app_id.clone(), cfg.app_secret.clone()));
    let rest = Arc::new(api::RestClient::new(Arc::clone(&tokens)));

    // chatlog / 会话 / 窗口
    let chatlog = Arc::new(chat::chatlog::ChatlogWriter::new(Path::new(&cfg.data_dir)));
    let sessions = Arc::new(chat::session::SessionManager::new());
    let windows = Arc::new(chat::reply_window::WindowStore::new());

    // hub 主循环
    let hub = chat::hub::Hub::new(
        Arc::clone(&sessions),
        windows,
        access,
        llm,
        Arc::clone(&rest),
        stats.clone(),
        Arc::clone(&chatlog),
    );
    tokio::spawn(async move { hub.run(events_rx).await });

    // HTTP 面板
    let access_mode = if cfg.owner_openid.is_empty() {
        "unbound"
    } else if cfg.allow_groups.is_empty() && cfg.allow_private.is_empty() {
        "owner_only"
    } else {
        "allowlist"
    };
    let app = web::router(
        web::WebState {
            stats,
            sessions,
            access: access_mode.into(),
            llm: if cfg.has_llm() { "ok" } else { "not_configured" }.into(),
        },
        PathBuf::from("web/dist"),
    );
    let listener = match tokio::net::TcpListener::bind(&cfg.listen_addr).await {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("监听 {} 失败: {e}", cfg.listen_addr);
            return;
        }
    };
    tracing::info!("面板监听 http://{}", cfg.listen_addr);
    let _ = axum::serve(listener, app).await;
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
