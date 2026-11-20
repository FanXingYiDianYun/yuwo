/// 初始化 tracing 日志。
///
/// 支持 `RUST_LOG` 环境变量（env-filter）；未设置时默认 `info`。
pub fn init() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}
