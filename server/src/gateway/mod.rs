pub mod events;
pub mod token;
pub mod ws;

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, RwLock};

/// 会话上下文（F1：跨重连共享，进程内保存；重启重新 Identify）。
#[derive(Debug, Default, Clone)]
pub struct SessionCtx {
    pub session_id: Option<String>,
    pub last_seq: Option<u64>,
}

/// 跨重连共享的会话存储。
#[derive(Debug, Default)]
pub struct SessionStore(RwLock<SessionCtx>);

impl SessionStore {
    #[allow(dead_code)]
    pub fn new(ctx: SessionCtx) -> Self {
        Self(RwLock::new(ctx))
    }

    pub async fn read(&self) -> tokio::sync::RwLockReadGuard<'_, SessionCtx> {
        self.0.read().await
    }

    pub async fn write(&self) -> tokio::sync::RwLockWriteGuard<'_, SessionCtx> {
        self.0.write().await
    }
}

/// 重连前决定 Identify 还是 Resume（F1 纯函数）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectAction {
    Identify,
    Resume { session_id: String, seq: u64 },
}

pub fn connect_action(s: &SessionCtx) -> ConnectAction {
    match (&s.session_id, s.last_seq) {
        (Some(session_id), seq) => ConnectAction::Resume { session_id: session_id.clone(), seq: seq.unwrap_or(0) },
        (None, _) => ConnectAction::Identify,
    }
}

/// 当前心跳周期（ms）。真实值由 run_until_closed 按 Hello 设置；
/// op10 中途到达时与之比较判断周期是否变更（F2）。
static CURRENT_HEARTBEAT_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(45_000);

pub fn current_heartbeat_interval() -> u64 {
    CURRENT_HEARTBEAT_MS.load(std::sync::atomic::Ordering::SeqCst)
}

pub(crate) fn set_current_heartbeat_interval(ms: u64) {
    CURRENT_HEARTBEAT_MS.store(ms, std::sync::atomic::Ordering::SeqCst);
}

/// 网关对外状态（/api/state 暴露）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayPhase {
    /// 缺少凭据，网关任务未启动
    NotConfigured,
    Connecting,
    HelloReceived,
    Identifying,
    Ready,
    Reconnecting,
    /// 致命错误（intent 无权限/机器人封禁等），不再重试
    Fatal,
}

impl GatewayPhase {
    pub fn as_str(&self) -> &'static str {
        match self {
            GatewayPhase::NotConfigured => "not_configured",
            GatewayPhase::Connecting => "connecting",
            GatewayPhase::HelloReceived => "connecting",
            GatewayPhase::Identifying => "connecting",
            GatewayPhase::Ready => "ready",
            GatewayPhase::Reconnecting => "reconnecting",
            GatewayPhase::Fatal => "fatal",
        }
    }
}

/// 供 web 层读取的运行时统计。
#[derive(Debug, Clone)]
pub struct GatewayStats {
    pub phase: GatewayPhase,
    pub last_event_at: Option<std::time::SystemTime>,
    pub events_received: u64,
    /// 累计发送气泡数（hub 写）
    pub messages_sent: u64,
}

impl Default for GatewayStats {
    fn default() -> Self {
        Self { phase: GatewayPhase::NotConfigured, last_event_at: None, events_received: 0, messages_sent: 0 }
    }
}

/// 统计共享句柄（ws 任务写、web 读）。
#[derive(Clone)]
pub struct StatsHandle {
    tx: watch::Sender<GatewayStats>,
    rx: watch::Receiver<GatewayStats>,
}

impl Default for StatsHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl StatsHandle {
    pub fn new() -> Self {
        let (tx, rx) = watch::channel(GatewayStats::default());
        Self { tx, rx }
    }

    pub fn set(&self, f: impl FnOnce(&mut GatewayStats)) {
        let mut st = self.tx.borrow().clone();
        f(&mut st);
        let _ = self.tx.send(st);
    }

    pub fn get(&self) -> GatewayStats {
        self.rx.borrow().clone()
    }

    #[allow(dead_code)]
    pub fn subscribe(&self) -> watch::Receiver<GatewayStats> {
        self.rx.clone()
    }
}

/// 启动网关任务。凭据缺失时保持 NotConfigured，不启动任何连接。
///
/// 返回 Dispatch 事件广播接收器（hub 订阅；容量 256）。
pub fn spawn(config: crate::config::Config, stats: StatsHandle) -> tokio::sync::broadcast::Receiver<events::DispatchEvent> {
    let (tx, rx) = tokio::sync::broadcast::channel(256);
    if !config.has_credentials() {
        tracing::info!("缺少 YUWO_APP_ID / YUWO_APP_SECRET，网关保持 not_configured（面板仍可访问）");
        stats.set(|s| s.phase = GatewayPhase::NotConfigured);
        return rx;
    }
    let stats_clone = stats.clone();
    tokio::spawn(async move {
        run_forever(config, stats_clone, tx).await;
    });
    rx
}

/// 重连决策（F-D1 防风暴护栏纯逻辑）。
///
/// 输入：连续立即重连次数 streak、当前退避、上一轮连接存续时长。
/// 返回：Some(delay) = 先 sleep delay 再重连（不翻倍）；None = 立即重连。
fn reconnect_delay(streak: u32, backoff: Duration, last_conn_elapsed: Duration) -> Option<Duration> {
    // 连接已稳定 60s 以上：立即重连计数清零
    if last_conn_elapsed >= Duration::from_secs(60) {
        return None;
    }
    if streak > 5 {
        Some(backoff)
    } else {
        None
    }
}

/// 重连主循环：ReconnectNow 立即重连（带防风暴护栏）；Retryable 指数退避；Fatal 停机。
async fn run_forever(config: crate::config::Config, stats: StatsHandle, tx: tokio::sync::broadcast::Sender<events::DispatchEvent>) {
    let manager = Arc::new(token::AccessTokenManager::new(config.app_id.clone(), config.app_secret.clone()));
    let session = SessionStore::default();
    let mut backoff = Duration::from_secs(1);
    let mut immediate_streak: u32 = 0;
    loop {
        stats.set(|s| {
            s.phase = if s.phase == GatewayPhase::Ready { GatewayPhase::Reconnecting } else { GatewayPhase::Connecting };
        });
        let connect_started = std::time::Instant::now();
        let result = ws::run_until_closed(&config, &manager, &stats, &session, &tx).await;
        let elapsed = connect_started.elapsed();
        if elapsed >= Duration::from_secs(60) {
            immediate_streak = 0;
        }
        match result {
            ws::CloseReason::Fatal(msg) => {
                tracing::error!("网关致命错误，停止重连: {msg}");
                stats.set(|s| s.phase = GatewayPhase::Fatal);
                return;
            }
            ws::CloseReason::ReconnectNow(msg) => {
                immediate_streak += 1;
                match reconnect_delay(immediate_streak, backoff, elapsed) {
                    Some(delay) => {
                        tracing::warn!("网关连接断开（{msg}），连续立即重连过多，{:?} 后重连（不翻倍）", delay);
                        tokio::time::sleep(delay).await;
                    }
                    None => {
                        tracing::warn!("网关连接断开（{msg}），立即重连");
                    }
                }
            }
            ws::CloseReason::Retryable(msg) => {
                immediate_streak = 0;
                tracing::warn!("网关连接断开（{msg}），{:?} 后重连", backoff);
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(60));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_strings_match_api_contract() {
        assert_eq!(GatewayPhase::NotConfigured.as_str(), "not_configured");
        assert_eq!(GatewayPhase::Connecting.as_str(), "connecting");
        assert_eq!(GatewayPhase::Ready.as_str(), "ready");
        assert_eq!(GatewayPhase::Reconnecting.as_str(), "reconnecting");
        assert_eq!(GatewayPhase::Fatal.as_str(), "fatal");
    }

    #[test]
    fn stats_handle_updates() {
        let h = StatsHandle::new();
        assert_eq!(h.get().phase, GatewayPhase::NotConfigured);
        h.set(|s| {
            s.phase = GatewayPhase::Ready;
            s.events_received = 3;
        });
        let st = h.get();
        assert_eq!(st.phase, GatewayPhase::Ready);
        assert_eq!(st.events_received, 3);
        assert!(st.last_event_at.is_none());
    }

    #[test]
    fn reconnect_delay_guard_rail() {
        // F-D1：连续 6 次 ReconnectNow（连接均短命）→ 第 6 次触发 sleep（不翻倍）
        let short = Duration::from_secs(1);
        for streak in 1..=5u32 {
            assert_eq!(reconnect_delay(streak, Duration::from_secs(2), short), None, "streak={streak} 应立即重连");
        }
        assert_eq!(reconnect_delay(6, Duration::from_secs(2), short), Some(Duration::from_secs(2)));
        assert_eq!(reconnect_delay(7, Duration::from_secs(2), short), Some(Duration::from_secs(2)));
        // 连接已稳定 60s+：立即重连计数清零
        assert_eq!(reconnect_delay(7, Duration::from_secs(2), Duration::from_secs(61)), None);
    }

    #[test]
    fn backoff_is_exponential_capped() {
        // 与 run_forever 中的退避策略保持一致的纯逻辑验证
        let mut backoff = Duration::from_secs(1);
        let mut seq = vec![];
        for _ in 0..8 {
            seq.push(backoff.as_secs());
            backoff = (backoff * 2).min(Duration::from_secs(60));
        }
        assert_eq!(seq, vec![1, 2, 4, 8, 16, 32, 60, 60]);
    }

    #[test]
    fn connect_action_identify_when_empty() {
        // F1：空 session → Identify
        let ctx = SessionCtx::default();
        assert_eq!(connect_action(&ctx), ConnectAction::Identify);
    }

    #[test]
    fn connect_action_resume_with_session_and_seq() {
        // F1：session_id="sess"、seq=1337 → Resume
        let ctx = SessionCtx { session_id: Some("sess".into()), last_seq: Some(1337) };
        assert_eq!(
            connect_action(&ctx),
            ConnectAction::Resume { session_id: "sess".into(), seq: 1337 }
        );
    }

    #[test]
    fn connect_action_resume_defaults_seq_zero() {
        // 有 session_id 但无 seq → seq 取 0
        let ctx = SessionCtx { session_id: Some("sess".into()), last_seq: None };
        assert_eq!(
            connect_action(&ctx),
            ConnectAction::Resume { session_id: "sess".into(), seq: 0 }
        );
    }

    #[test]
    fn resume_action_serializes_expected_payload() {
        // Resume payload 断言 {token,session_id,seq}
        let action = connect_action(&SessionCtx { session_id: Some("sess".into()), last_seq: Some(1337) });
        let ConnectAction::Resume { session_id, seq } = action else { panic!("应为 Resume") };
        let payload = serde_json::to_value(events::Resume {
            token: "QQBot t".into(),
            session_id: session_id.clone(),
            seq,
        })
        .unwrap();
        assert_eq!(payload, serde_json::json!({ "token": "QQBot t", "session_id": "sess", "seq": 1337 }));
    }

    #[tokio::test]
    async fn session_store_roundtrip() {
        let store = SessionStore::default();
        {
            let mut w = store.write().await;
            w.session_id = Some("abc".into());
            w.last_seq = Some(10);
        }
        let r = store.read().await;
        assert_eq!(r.session_id.as_deref(), Some("abc"));
        assert_eq!(r.last_seq, Some(10));
    }
}
