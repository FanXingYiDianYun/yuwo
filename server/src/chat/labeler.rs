//! 表情打标后台化（U 轮）：持久队列（store.label_queue）+ 单 worker 串行消费 + 429 二进制退避。
//!
//! 串行是 429 防护的根：同一时刻至多 1 个 running；持久化 + 启动 running 复位是崩溃恢复生命线。
//! 描述生成逻辑（describe_one_sticker）自 web/mod.rs 迁入此处——worker 与 web 同步端点共用单一来源。
//! vision 端点裁决保持「binding 现读现裁决，不写 cfg」；打标提示词专用 kv（sticker_label_prompt）每次现读，改动即时生效。

use crate::store::ConfigRepo;

/// 打标系统提示词默认值（U 轮：提为常量，内容与 T 轮逐字一致；面板可自定义覆盖）。
pub use crate::chat::vision::DEFAULT_LABEL_PROMPT;

/// 空闲轮询间隔（无任务时）。
pub const LABEL_IDLE_POLL_MS: u64 = 2000;
/// 429 退避基数（首次 2s，二进制翻倍）。
pub const LABEL_BACKOFF_BASE_MS: u64 = 2000;
/// 退避封顶。
pub const LABEL_BACKOFF_CAP_MS: u64 = 60_000;
/// 连续 429 放弃上限（attempts 达 5 即终态）。
pub const LABEL_MAX_ATTEMPTS: u32 = 5;

/// 生效打标提示词：专用 kv 非空 → 用之；否则默认。
pub fn effective_label_prompt(store: &ConfigRepo) -> String {
    let v = store.get("sticker_label_prompt").unwrap_or_default();
    if v.trim().is_empty() {
        DEFAULT_LABEL_PROMPT.to_string()
    } else {
        v
    }
}

/// 单张表情打标（读文件 → vision 端点裁决（binding 现读现裁决，不写 cfg）→ 多模态调用 →
/// 消毒 → 写库）。未绑定视觉模型 → 明确引导错误（严禁静默回落非视觉模型硬试）；
/// vision 失败 → Err((500, 错误串))（含 HTTP 状态，如 "HTTP 429: ..."）。worker 与 web 同步端点共用单一来源。
pub async fn describe_one_sticker(
    state: &std::sync::Arc<crate::state::AppState>,
    hash: &str,
) -> Result<String, (axum::http::StatusCode, String)> {
    use base64::Engine as _;
    let meta = state
        .store
        .sticker_get(hash)
        .ok_or((axum::http::StatusCode::NOT_FOUND, "表情不存在".into()))?;
    let data_dir = state.cfg.read().await.data_dir.clone();
    let p = std::path::Path::new(&data_dir)
        .join("stickers")
        .join(format!("{}.{}", meta.content_hash, meta.ext));
    let bytes = std::fs::read(&p).map_err(|_| (axum::http::StatusCode::NOT_FOUND, "表情文件缺失".into()))?;
    // vision 端点裁决：binding 未配置 → 明确引导 400；已绑定但供应商被删（未命中）→ resolve 回落 llm（显式设计）
    let cfg = state.cfg.read().await.clone();
    let providers = state.store.providers_get();
    let binding = state.store.get("providers.binding.vision").unwrap_or_default();
    if binding.trim().is_empty() {
        return Err((axum::http::StatusCode::BAD_REQUEST, "未绑定视觉模型，请在模型页绑定".into()));
    }
    let binding_model = state.store.get("providers.binding.vision_model").unwrap_or_default();
    let ep = crate::chat::vision::resolve_vision_endpoint(&cfg, &providers, Some(binding.as_str()), &binding_model);
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("vision client");
    let prompt = effective_label_prompt(&state.store);
    let raw = crate::chat::vision::describe_image(&http, &ep, &b64, &meta.ext, &prompt)
        .await
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let desc = crate::chat::vision::sanitize_description(&raw);
    if desc.is_empty() {
        return Err((axum::http::StatusCode::INTERNAL_SERVER_ERROR, "描述为空，请重试".into()));
    }
    state.store.sticker_set_description(hash, &desc);
    Ok(desc)
}

/// 二进制退避：min(base << attempts, CAP)（attempts 为本次失败后的尝试次数，从 1 起；2s,4s,8s,16s…封顶 60s）。
pub fn backoff_ms(base: u64, attempts: u32) -> u64 {
    let shift = attempts.min(63);
    base.saturating_mul(1u64 << shift).min(LABEL_BACKOFF_CAP_MS)
}

/// 生产 worker：无限循环消费队列（严格串行；全程 warn 容错，严禁 panic）。
pub async fn run_label_worker(state: std::sync::Arc<crate::state::AppState>) -> ! {
    run_label_worker_with(state, LABEL_IDLE_POLL_MS, LABEL_BACKOFF_BASE_MS).await
}

/// worker 主体（idle_ms/backoff_base_ms 参数化供测试用短值）。
pub async fn run_label_worker_with(state: std::sync::Arc<crate::state::AppState>, idle_ms: u64, backoff_base_ms: u64) -> ! {
    let now = || crate::chat::memory::now_secs();
    // a) 启动复位：全部 running → pending（崩溃恢复生命线）
    let reset = state.store.label_reset_running(now());
    if reset > 0 {
        tracing::warn!("打标队列启动复位 running→pending：{reset} 行");
    }
    loop {
        // b) 空队 → 休眠续轮询
        let Some(task) = state.store.label_pop_next(now()) else {
            tokio::time::sleep(std::time::Duration::from_millis(idle_ms)).await;
            continue;
        };
        // c) 逐张打标（单 worker 串行；429 二进制退避：2s,4s,8s,16s）
        match describe_one_sticker(&state, &task.hash).await {
            Ok(_desc) => {
                state.store.label_finish(task.id, now());
            }
            Err((_status, err_msg)) => {
                let attempts_next = task.attempts + 1;
                // is_rate_limited 单点判定（错误串形态 "视觉识别失败: HTTP 429: ..."，与 VisionError Display 一致）
                if crate::chat::vision::is_rate_limited(&err_msg) {
                    // V 轮：永不放弃开关（每次失败读一次；只豁免 429——非 429 仍直接 failed）
                    let forever = state.cfg.read().await.sticker_label_retry_forever;
                    if forever || attempts_next < i64::from(LABEL_MAX_ATTEMPTS) {
                        let delay = backoff_ms(backoff_base_ms, attempts_next as u32);
                        tracing::warn!(
                            "打标 429 退避：id={} hash={} 第 {} 次，等待 {delay}ms",
                            task.id, task.hash, attempts_next
                        );
                        state.store.label_requeue(task.id, "429 退避中", now());
                        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                    } else {
                        tracing::warn!("打标放弃：id={} hash={}（429 连续 5 次退避后放弃）", task.id, task.hash);
                        state.store.label_fail(task.id, "429 连续 5 次退避后放弃", now());
                    }
                } else {
                    tracing::warn!("打标失败：id={} hash={} err={err_msg}", task.id, task.hash);
                    state.store.label_fail(task.id, &err_msg, now());
                }
            }
        }
    }
}
