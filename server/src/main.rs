mod api;
mod config;
mod gateway;
mod logging;
mod store;
mod web;

use std::path::PathBuf;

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
    // 网关状态统计
    let stats = gateway::StatsHandle::new();

    // 启动网关（无凭据时保持 not_configured）
    gateway::spawn(cfg.clone(), stats.clone());

    // HTTP 面板
    let app = web::router(stats, PathBuf::from("web/dist"));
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
