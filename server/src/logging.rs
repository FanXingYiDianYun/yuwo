//! tracing 日志初始化：stdout 层（既有行为逐字保留）+ UI-1 轮双层按天轮转文件。

/// 初始化 tracing 日志（stdout 单层；测试用——生产 main.rs 走 init_with_file 双层）。
///
/// 支持 `RUST_LOG` 环境变量（env-filter）；未设置时默认 `info`。
#[allow(dead_code)]
pub fn init() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

/// UI-1 轮：双层初始化——stdout fmt 层逐字保留（零漂移，终端可见行为不变），
/// 外加按天轮转文件层（tracing-appender rolling daily，文件名 `yuwo.log.YYYY-MM-DD`，
/// /api/logs* 端点解析同一命名模式）。
///
/// 文件层经 non_blocking worker 线程写入；返回 `WorkerGuard`——**调用方必须持有至
/// 进程结束**（提前 drop = 尾段日志静默丢失；与 W 轮 ReadGuard 内联自死锁同类作用域陷阱，
/// main.rs 顶层变量持有即覆盖整个 block_on 期间）。
/// 目录不可创建 → 降级 stdout 单层（返回 None），不阻断启动。
pub fn init_with_file(log_dir: &std::path::Path) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::EnvFilter;

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // stdout 层配置与 init() 完全一致（默认 fmt：ANSI 自动探测终端）——终端可见输出零漂移
    let stdout_layer = tracing_subscriber::fmt::layer();

    match std::fs::create_dir_all(log_dir) {
        Ok(()) => {
            let appender = tracing_appender::rolling::daily(log_dir, "yuwo.log");
            let (writer, guard) = tracing_appender::non_blocking(appender);
            let file_layer = tracing_subscriber::fmt::layer().with_ansi(false).with_writer(writer);
            // 单条 fluent 链（拆成局部变量会丢泛型）；两层共用同一 filter
            let _ = tracing_subscriber::registry()
                .with(filter)
                .with(stdout_layer)
                .with(file_layer)
                .try_init();
            Some(guard)
        }
        Err(e) => {
            eprintln!("日志目录创建失败（{log_dir:?}），文件层降级为仅 stdout: {e}");
            let _ = tracing_subscriber::registry().with(filter).with(stdout_layer).try_init();
            None
        }
    }
}
