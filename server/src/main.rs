mod api;
mod bilibili;
mod bili_write;
mod chat;
mod config;
mod gateway;
mod logging;
mod modules;
mod persona;
mod policies;
mod state;
mod stickers;
mod store;
mod sudo;
mod web;

use std::path::{Path, PathBuf};
use std::sync::Arc;

fn main() {
    // 加载 .env（存在才加载，不覆盖已有环境变量）
    let _ = dotenvy::dotenv();

    // 依赖树同时启用 rustls 的 aws-lc-rs 与 ring 两个 CryptoProvider
    //（reqwest 0.13 默认 aws-lc-rs；edge-tts-rust 的 reqwest 0.12/tokio-tungstenite 0.28 走 ring），
    // 不显式安装时 rustls 无法自动选择，WS/TLS 连接会 panic。这里固定用 aws-lc-rs。
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let cfg = config::Config::from_env();

    // UI3o B2（§8.3）：在打开任何人格 DB 之前解析激活数据根（personas/active 指针 +
    // §8.5 旧单实例布局零丢失迁移）。base = env 层 YUWO_DATA_DIR（./data）；
    // 解析结果 root = <base>/personas/<active_id>，旧布局文件 move 入 default（回滚 = 删 personas/）。
    let plan = persona::resolve_active(&cfg.data_dir);
    for w in &plan.warnings {
        // 日志尚未初始化（log_dir 依赖 store），迁移告警先走 stderr
        eprintln!("persona: {w}");
    }
    let persona_root = plan.root.clone();

    // UI-1 轮：先开激活人格的配置仓库（root 下 yuwo.db），再初始化双层日志
    let store = match store::ConfigRepo::open(&persona_root) {
        Ok(r) => Arc::new(r),
        Err(e) => {
            eprintln!("配置仓库打开失败（{persona_root}/yuwo.db）: {e}");
            return;
        }
    };
    let log_dir = resolve_log_dir(&store, &persona_root);
    // 按天轮转文件层（stdout 零漂移）；WorkerGuard 必须持有至进程结束——
    // 顶层变量在整个 main（含 block_on）期间存活，提前 drop 会静默丢失尾段日志。
    let _log_guard = logging::init_with_file(&log_dir);
    tracing::info!("yuwo-server 启动: 激活人格={} 数据根={persona_root}（base={}）", plan.active_id, cfg.data_dir);

    // UI-1 轮：YUWO_TOKIO_WORKERS 可配（1..=64；未设 = available_parallelism = 行为零漂移）
    let workers = std::env::var("YUWO_TOKIO_WORKERS")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| (1..=64).contains(&n));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(
            workers.unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4)
            }),
        )
        .build()
        .expect("tokio runtime");
    runtime.block_on(async_main(cfg, store, plan));
}

/// UI-1 轮：日志目录解析——kv `log_dir`（铁律 16：无前缀 raw kv，get_raw 对称读取）
/// 非空且目录可创建 → 用之；否则默认 `data_dir/logs/`。
fn resolve_log_dir(store: &store::ConfigRepo, data_dir: &str) -> std::path::PathBuf {
    if let Some(dir) = store.get_raw("log_dir").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        if std::path::Path::new(&dir).is_absolute() {
            return std::path::PathBuf::from(dir);
        }
        return std::path::PathBuf::from(&dir);
    }
    std::path::Path::new(data_dir).join("logs")
}

async fn async_main(env_cfg: config::Config, store: Arc<store::ConfigRepo>, plan: persona::PersonaPlan) {
    let stats = gateway::StatsHandle::new();

    // 生效配置（repo > env > 默认）
    let mut cfg = config::Config::effective(&store, &env_cfg);
    // UI3o B2（§8.3）：激活人格根 = 全部文件类资源的单一来源（chatlog/policies/stickers/
    // modules/dream_backup/mood_history 均自 cfg.data_dir 派生 → 改此一处即全对；kv 层
    // 无 data_dir 概念，ConfigRepo 已按 root 下的 yuwo.db 打开）。env 层 data_dir（base）保留于
    // env_cfg，日志/回滚语义不变。
    cfg.data_dir = plan.root.clone();
    // LLM 绑定跨重启持久化：启动时按 providers.binding.llm 解析供应商覆盖 base/key/model（O-F2）
    chat::imagegen::apply_llm_binding(&mut cfg, &store);
    // 内置供应商 seeding：providers 为空时写入 builtin-edge-tts（幂等）
    chat::imagegen::seed_builtin_provider(&store);
    let cfg_for_state = cfg.clone();
    tracing::info!("生效配置: master_enabled={} trial_mode={} owner_bound={}", cfg.master_enabled, cfg.trial_mode, !cfg.owner_openid.is_empty());

    // 初始化存储（WAL + kv 占位表）
    match store::open(&cfg.data_dir) {
        Ok(conn) => {
            if let Err(e) = store::kv_set(&conn, "boot", &format!("{}", now_secs())) {
                tracing::warn!("kv 写入失败: {e}");
            }
        }
        Err(e) => tracing::error!("存储初始化失败: {e}"),
    }

    // 启动网关（无凭据时保持 not_configured），拿到事件广播接收器
    let events_rx = gateway::spawn(cfg.clone(), stats.clone());

    // token 管理器与 REST 客户端
    let tokens = Arc::new(gateway::token::AccessTokenManager::new(cfg.app_id.clone(), cfg.app_secret.clone()));
    let rest = Arc::new(api::RestClient::new(Arc::clone(&tokens)));

    // 共享状态
    let sessions = Arc::new(chat::session::SessionManager::new());
    let windows = Arc::new(chat::reply_window::WindowStore::new());
    let chatlog = Arc::new(chat::chatlog::ChatlogWriter::new(Path::new(&cfg.data_dir)));
    let policies = Arc::new(policies::PolicyStore::new(Path::new(&cfg.data_dir)));
    policies.ensure_seeded();

    // 表情收集器与记忆服务
    let stickers = Arc::new(stickers::Collector::new(Arc::clone(&store), &cfg.data_dir));
    let memory = Arc::new(chat::memory::MemoryService::new(Arc::clone(&store)));

    // 语音合成服务（Edge TTS；初始化失败不阻断启动，调用期报错降级）
    let voice: Arc<chat::tts::TtsService> = match chat::tts::EdgeTtsSynth::new() {
        Ok(synth) => Arc::new(chat::tts::TtsService::new(Arc::new(synth))),
        Err(e) => {
            tracing::warn!("EdgeTts 初始化失败（语音功能不可用）: {e}");
            Arc::new(chat::tts::TtsService::new(Arc::new(chat::tts::UnimplementedSynth)))
        }
    };

    // 模块注册表（内置 + 插件扫描）
    let modules = modules::ModuleRegistry::new(Arc::clone(&store), PathBuf::from(&cfg.data_dir).join("modules"));
    modules.register_builtin(modules::BuiltinModule::PrefixCommand).await;
    modules.register_builtin(modules::BuiltinModule::BilibiliLink).await;
    modules.scan_plugins().await;

    let bili = Arc::new(bilibili::BiliClient::new());
    let imagegen = Arc::new(chat::imagegen::ImageGenService::new(Arc::new(chat::imagegen::OpenAiImagesGen::new())));
    // UI-1 轮：日志目录按 resolve_log_dir 现值覆写（与启动初始化文件层的目录同源；
    // 面板修改 kv log_dir 需重启生效——/api/logs/dir 读侧同步反映 needs_restart 语义）
    let state_log_dir = resolve_log_dir(&store, &cfg.data_dir);
    let mut state = state::AppState::new(cfg_for_state, stats.clone(), Arc::clone(&sessions), windows, chatlog, rest, Arc::clone(&store), Arc::clone(&policies), Arc::clone(&modules), Arc::clone(&stickers), Arc::clone(&memory), voice, bili, imagegen);
    state.log_dir = state_log_dir;
    // UI3o B2：base = env 层 YUWO_DATA_DIR（cfg.data_dir 已覆写为激活人格根；/api/personas* 操作 base 下 personas/）
    state.persona_base = env_cfg.data_dir.clone();
    let state = Arc::new(state);

    // hub 主循环
    let hub = chat::hub::Hub::new(Arc::clone(&state), Arc::clone(&modules));
    tokio::spawn(async move { hub.run(events_rx).await });

    // 打标 worker（U 轮）：持久队列串行消费（启动时 running 复位 pending）
    tokio::spawn(chat::labeler::run_label_worker(Arc::clone(&state)));

    // 记忆做梦（AA 轮）：启动一次性检查（24h 节流内跳过；面板"整理一次"走 API 强制）
    {
        let dream_state = Arc::clone(&state);
        let dream_permits = Arc::clone(&state.llm_permits);
        tokio::spawn(async move {
            let n = chat::dream::check_and_dream(&dream_state, &dream_permits, false).await;
            if n > 0 {
                tracing::info!("记忆做梦：启动整理处理 {n} 组");
            }
        });
    }

    // HTTP 面板（UI-3m A2 §2.6 静态目录锚定）：
    //   内置版（--features embed-web）：前端资产编译期内嵌，运行时不碰文件系统（§2.7 build.rs 已校验 dist 存在），传占位路径。
    //   磁盘版：只读「可执行文件所在目录/web/dist」；缺失则启动失败并打印明确路径（无 env/上溯/cwd 兜底）。
    let web_dist = {
        let p = web::resolve_web_dir();
        #[cfg(feature = "embed-web")]
        {
            let _ = &p; // 内置版不读磁盘；保持单一来源函数，仅不用其结果
            PathBuf::from("embedded")
        }
        #[cfg(not(feature = "embed-web"))]
        {
            let d = p.unwrap_or_else(|| PathBuf::from("web/dist"));
            if !d.join("index.html").exists() {
                tracing::error!(
                    "磁盘版需要可执行文件同目录下的 web/dist（未找到: {}）——发行包应含 web/dist/；单文件部署请用 --features embed-web 构建",
                    d.to_string_lossy()
                );
                eprintln!(
                    "启动失败：未找到可执行文件同目录下的 web/dist（需要 {}）",
                    d.join("index.html").to_string_lossy()
                );
                std::process::exit(1);
            }
            d
        }
    };
    let app = web::router(Arc::clone(&state), web_dist);
    // UI3k §4 启动监听优先级（面板 kv listen_cfg > env YUWO_BIND/YUWO_PORT > 默认 127.0.0.1:8787）：
    //   kv 层：面板「监听地址与端口」卡 PUT 写入 raw kv `listen_cfg`={"bind","port"}（铁律 16 对称读）
    //   env 层（UI-3c A16 原语义，kv 之上前置、不破坏）：YUWO_BIND 控制 host（默认 127.0.0.1；0.0.0.0 = 监听所有网卡），
    //     YUWO_PORT 控制端口（默认沿用 config.json/YUWO_LISTEN 的 listen_addr；设 "0" = 随机端口）
    //   无 kv 无 env 时完全回退既有 listen_addr（config.json 优先、YUWO_LISTEN、默认 127.0.0.1:8787）
    let cfg_listen = state.cfg.read().await.listen_addr.clone();
    let kv_listen_raw = store.get_raw("listen_cfg");
    let plan = web::resolve_listen(
        kv_listen_raw.as_deref(),
        std::env::var("YUWO_BIND").ok().as_deref(),
        std::env::var("YUWO_PORT").ok().as_deref(),
        &cfg_listen,
    );
    let listen_addr = plan.listen_addr.clone();
    // 重启接管窗口（UI3k §4）：/api/system/restart spawn 的新进程带 YUWO_RESTART_WAIT_SECS=3，
    // bind 失败按 200ms 步长重试至该上限（旧进程响应后 80ms 内 exit(0) 释放端口）；未设 = 原单次 bind 行为零漂移
    let restart_wait_secs = std::env::var("YUWO_RESTART_WAIT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&s| (1..=30).contains(&s))
        .unwrap_or(0);
    let mut listener: Option<tokio::net::TcpListener> = None;
    let mut last_err = String::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(restart_wait_secs);
    loop {
        match tokio::net::TcpListener::bind(&listen_addr).await {
            Ok(l) => {
                listener = Some(l);
                break;
            }
            Err(e) => {
                last_err = e.to_string();
                if restart_wait_secs == 0 || std::time::Instant::now() >= deadline {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
    }
    let listener = match listener {
        Some(l) => l,
        None => {
            tracing::error!(
                "监听失败: {last_err}（提示：端口被占用时可设 YUWO_PORT=0 随机端口，或 YUWO_PORT=<空闲端口> 换端口；远程访问另设 YUWO_BIND=0.0.0.0；面板「权限」页监听卡可持久化改端口）"
            );
            return;
        }
    };
    // 端口 0 时 local_addr 返回实际分配端口 → 打印真实可访问 URL
    let actual = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| listen_addr.clone());
    tracing::info!("面板监听 http://{actual}");
    let _ = axum::serve(listener, app).await;
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
