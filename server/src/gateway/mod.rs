pub mod events;
pub mod token;
pub mod ws;

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;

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
}

impl Default for GatewayStats {
    fn default() -> Self {
        Self { phase: GatewayPhase::NotConfigured, last_event_at: None, events_received: 0 }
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
pub fn spawn(config: crate::config::Config, stats: StatsHandle) {
    if !config.has_credentials() {
        tracing::info!("缺少 YUWO_APP_ID / YUWO_APP_SECRET，网关保持 not_configured（面板仍可访问）");
        stats.set(|s| s.phase = GatewayPhase::NotConfigured);
        return;
    }
    let stats_clone = stats.clone();
    tokio::spawn(async move {
        run_forever(config, stats_clone).await;
    });
}

/// 重连主循环：连接失败/掉线按指数退避重试；Fatal 错误停机。
async fn run_forever(config: crate::config::Config, stats: StatsHandle) {
    let manager = Arc::new(token::AccessTokenManager::new(config.app_id.clone(), config.app_secret.clone()));
    let mut backoff = Duration::from_secs(1);
    loop {
        stats.set(|s| {
            s.phase = if s.phase == GatewayPhase::Ready { GatewayPhase::Reconnecting } else { GatewayPhase::Connecting };
        });
        let result = ws::run_until_closed(&config, &manager, &stats).await;
        match result {
            ws::CloseReason::Fatal(msg) => {
                tracing::error!("网关致命错误，停止重连: {msg}");
                stats.set(|s| s.phase = GatewayPhase::Fatal);
                return;
            }
            ws::CloseReason::Retryable(msg) => {
                tracing::warn!("网关连接断开（{msg}），{:?} 后重连", backoff);
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(60));
            }
            ws::CloseReason::Resumed => {
                // Resume 成功：重置退避
                backoff = Duration::from_secs(1);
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
}
