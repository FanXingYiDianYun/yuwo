//! WebSocket 客户端：连接 / op 分发 / 心跳 / Resume / 错误码处置。
//!
//! 行为规格（轮次 B 第 5 节 + 轮次 C 修复 F1/F2）：
//! - 状态流：Connecting → HelloReceived → Identifying → Ready → (Reconnecting) / Fatal
//! - 心跳 interval 取 op10 d.heartbeat_interval（默认 45000ms），d=最近收到的 s（无则 null）；
//!   连接中途收到 op10 且周期变化 → ReconnectNow("心跳周期变更")
//! - 连续 2 个 interval 未收 op11 → 断线重连
//! - Resume 跨重连：session_id/last_seq 存于 SessionStore（gateway/mod.rs），不随单轮连接销毁
//! - op7 / op9（两种）/ close 4006/4007/4009 → ReconnectNow（上层不退避立即重连）
//! - 4013/4014/4914/4915 → Fatal；4900-4913 及其余 → Retryable（上层指数退避）
//! - RESUMED → 置 Ready 后继续读（不断开）

use super::events::{self, op, DispatchEvent, Identify, OpPayload, Ready, Resume};
use super::{connect_action, current_heartbeat_interval, set_current_heartbeat_interval, ConnectAction, GatewayPhase, SessionStore, StatsHandle};
use crate::api::RestClient;
use crate::config::Config;
use crate::gateway::token::AccessTokenManager;
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;

/// 单轮连接结束的原因。
#[derive(Debug)]
pub enum CloseReason {
    /// 致命：停止重连（intent 无权限 / 封禁等）
    Fatal(String),
    /// 可重试：上层按指数退避重连
    Retryable(String),
    /// 立即重连：上层不退避直接重连（op7/op9/4006/4007/4009）
    ReconnectNow(String),
}

/// 单轮连接直到断开。返回断开原因供上层决策。
///
/// `session` 跨重连共享（F1）；`events_tx` 向 hub 广播 Dispatch 事件。
pub async fn run_until_closed(
    _config: &Config,
    tokens: &Arc<AccessTokenManager>,
    stats: &StatsHandle,
    session: &SessionStore,
    events_tx: &broadcast::Sender<DispatchEvent>,
) -> CloseReason {
    // 1. 拿 token（失败按可重试处理，除凭据错误外）
    let token = match tokens.get().await {
        Ok(t) => t,
        Err(e) => {
            return match e {
                crate::gateway::token::TokenError::InvalidAppId
                | crate::gateway::token::TokenError::InvalidSecret
                | crate::gateway::token::TokenError::NoSuchBot => {
                    CloseReason::Fatal(format!("凭据错误: {e}"))
                }
                other => CloseReason::Retryable(format!("获取 token 失败: {other}")),
            }
        }
    };

    // 2. 获取 gateway 地址（复用 token 管理器同源的 REST 通道）
    let rest = RestClient::new(Arc::clone(tokens));
    let gateway_url = match rest.get("/gateway").await {
        Ok(v) => match v["url"].as_str() {
            Some(u) => u.to_string(),
            None => return CloseReason::Retryable(format!("gateway 响应缺少 url: {v}")),
        },
        Err(e) => return CloseReason::Retryable(format!("获取 gateway 失败: {e}")),
    };

    // 3. 建立 WS 连接
    stats.set(|s| s.phase = GatewayPhase::Connecting);
    let (mut ws, _) = match tokio_tungstenite::connect_async(&gateway_url).await {
        Ok(v) => v,
        Err(e) => return CloseReason::Retryable(format!("WS 连接失败: {e}")),
    };
    tracing::info!("WS 已连接: {}", redact_url(&gateway_url));

    // 4. 等 op10 Hello
    let hello = match expect_hello(&mut ws).await {
        Ok(h) => h,
        Err(e) => return CloseReason::Retryable(format!("等待 Hello 失败: {e}")),
    };
    let heartbeat_interval = Duration::from_millis(hello.heartbeat_interval);
    set_current_heartbeat_interval(hello.heartbeat_interval);
    let mut last_ack = std::time::Instant::now();
    stats.set(|s| s.phase = GatewayPhase::HelloReceived);
    tracing::info!("收到 Hello，心跳周期 {}ms", hello.heartbeat_interval);

    // 5. Identify / Resume（F1：从跨重连 store 读取会话）
    let connect = connect_action(&*session.read().await);
    let (identify_op, identify_d) = match &connect {
        ConnectAction::Resume { session_id, seq } => {
            stats.set(|s| s.phase = GatewayPhase::Reconnecting);
            (
                op::RESUME,
                serde_json::to_value(Resume {
                    token: format!("QQBot {token}"),
                    session_id: session_id.clone(),
                    seq: *seq,
                })
                .expect("resume 序列化"),
            )
        }
        ConnectAction::Identify => {
            stats.set(|s| s.phase = GatewayPhase::Identifying);
            (
                op::IDENTIFY,
                serde_json::to_value(Identify {
                    token: format!("QQBot {token}"),
                    intents: events::intents::SUBSCRIBED,
                    shard: [0, 1],
                    properties: events::IdentifyProperties {
                        os: std::env::consts::OS.into(),
                        browser: "yuwo".into(),
                        device: "yuwo".into(),
                    },
                })
                .expect("identify 序列化"),
            )
        }
    };
    if let Err(e) = ws
        .send(Message::Text(
            serde_json::to_string(&OpPayload { op: identify_op, d: Some(identify_d), s: None, t: None })
                .unwrap()
                .into(),
        ))
        .await
    {
        return CloseReason::Retryable(format!("发送 Identify/Resume 失败: {e}"));
    }
    tracing::info!("已发送 {}", if identify_op == op::IDENTIFY { "Identify" } else { "Resume" });

    // 6. 心跳 + 读循环
    let mut heartbeat_tick = tokio::time::interval(heartbeat_interval);
    heartbeat_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    heartbeat_tick.tick().await; // 第一个 tick 立即返回，跳过

    let close_reason: CloseReason = loop {
        tokio::select! {
            // 心跳：d = 最近收到的 s
            _ = heartbeat_tick.tick() => {
                if last_ack.elapsed() > heartbeat_interval * 2 {
                    break CloseReason::Retryable("连续 2 个心跳周期未收到 ACK".into());
                }
                let d = session.read().await.last_seq.map(serde_json::Value::from).unwrap_or(serde_json::Value::Null);
                let frame = serde_json::to_string(&OpPayload { op: op::HEARTBEAT, d: Some(d), s: None, t: None }).unwrap();
                if let Err(e) = ws.send(Message::Text(frame.into())).await {
                    break CloseReason::Retryable(format!("发送心跳失败: {e}"));
                }
                tracing::debug!("心跳已发送");
            }
            // 读消息
            item = ws.next() => {
                let msg = match item {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => break CloseReason::Retryable(format!("WS 读错误: {e}")),
                    None => break CloseReason::Retryable("WS 流已关闭".into()),
                };
                match handle_message(msg, session, stats, events_tx).await {
                    HandleResult::Continue => {}
                    HandleResult::Ack => last_ack = std::time::Instant::now(),
                    HandleResult::HeartbeatChanged => break CloseReason::ReconnectNow("心跳周期变更".into()),
                    HandleResult::ReconnectNow(msg) => break CloseReason::ReconnectNow(msg),
                    HandleResult::Fatal(msg) => break CloseReason::Fatal(msg),
                }
            }
        }
    };
    // 断开时主动关闭连接（对端可能已断，忽略错误）
    let _ = ws.close(None).await;
    close_reason
}

enum HandleResult {
    Continue,
    /// 收到 Heartbeat ACK
    Ack,
    /// 连接中途收到 op10 且心跳周期变化（F2）
    HeartbeatChanged,
    ReconnectNow(String),
    Fatal(String),
}

async fn handle_message(
    msg: Message,
    session: &SessionStore,
    stats: &StatsHandle,
    events_tx: &broadcast::Sender<DispatchEvent>,
) -> HandleResult {
    let text = match msg {
        Message::Text(t) => t,
        Message::Ping(_) | Message::Pong(_) | Message::Binary(_) | Message::Frame(_) => return HandleResult::Continue,
        Message::Close(c) => {
            let code = c.as_ref().map(|f| u16::from(f.code)).unwrap_or(0u16);
            return classify_close_raw(code, c.as_ref().map(|f| f.reason.to_string()).unwrap_or_default());
        }
    };
    // 解析失败不 panic：debug 后继续
    let payload: OpPayload = match serde_json::from_str(&text) {
        Ok(p) => p,
        Err(e) => {
            tracing::debug!("无法解析 WS 帧（继续）: {e}; raw={}", truncate(&text, 300));
            return HandleResult::Continue;
        }
    };
    match payload.op {
        op::DISPATCH => {
            let t = payload.t.clone().unwrap_or_default();
            if let Some(seq) = payload.s {
                session.write().await.last_seq = Some(seq);
            }
            match t.as_str() {
                "READY" => {
                    match payload.d.as_ref().and_then(|d| serde_json::from_value::<Ready>(d.clone()).ok()) {
                        Some(ready) => {
                            tracing::info!("READY：session={} user={}", ready.session_id, ready.user.username);
                            let mut ctx = session.write().await;
                            ctx.session_id = Some(ready.session_id);
                            drop(ctx);
                            stats.set(|s| s.phase = GatewayPhase::Ready);
                        }
                        None => tracing::debug!("READY 事件解析失败（忽略）"),
                    }
                    HandleResult::Continue
                }
                "RESUMED" => {
                    // F1：恢复成功后继续正常读流，不再断开
                    tracing::info!("RESUMED：会话已恢复");
                    stats.set(|s| s.phase = GatewayPhase::Ready);
                    HandleResult::Continue
                }
                other => {
                    // 事件计数与时间戳
                    stats.set(|s| {
                        s.events_received += 1;
                        s.last_event_at = Some(std::time::SystemTime::now());
                    });
                    let event = match events::parse_dispatch(other, &payload.d.clone().unwrap_or(serde_json::Value::Null)) {
                        Some(DispatchEvent::GroupAtMessage(m)) => {
                            // 摘要日志：不打印完整消息内容
                            tracing::info!(
                                "群消息: group={:.8} member={:.8} len={}",
                                m.group_openid,
                                m.author.member_openid.as_deref().unwrap_or("?"),
                                m.content.chars().count()
                            );
                            DispatchEvent::GroupAtMessage(m)
                        }
                        Some(DispatchEvent::C2cMessage(m)) => {
                            tracing::info!(
                                "单聊消息: user={:.8} len={}",
                                m.author.user_openid.as_deref().unwrap_or("?"),
                                m.content.chars().count()
                            );
                            DispatchEvent::C2cMessage(m)
                        }
                        Some(DispatchEvent::Other { event, .. }) => {
                            tracing::debug!(
                                "未解析事件 {}: {}",
                                event,
                                truncate(&serde_json::to_string(&payload.d).unwrap_or_default(), 300)
                            );
                            DispatchEvent::Other { event, payload: payload.d.clone().unwrap_or(serde_json::Value::Null) }
                        }
                        None => {
                            tracing::debug!("最小集事件解析失败（忽略）: {}", truncate(&text, 300));
                            return HandleResult::Continue;
                        }
                    };
                    // 广播给 hub（无订阅者/已满忽略）
                    let _ = events_tx.send(event);
                    HandleResult::Continue
                }
            }
        }
        op::HEARTBEAT_ACK => {
            tracing::debug!("心跳 ACK");
            HandleResult::Ack
        }
        op::RECONNECT => {
            tracing::info!("服务端要求重连（op7）");
            HandleResult::ReconnectNow("收到 op7 Reconnect".into())
        }
        op::INVALID_SESSION => {
            let can_resume = payload.d.as_ref().and_then(|d| d.as_bool()).unwrap_or(false);
            if can_resume {
                tracing::info!("op9 Invalid Session：可 Resume");
                HandleResult::ReconnectNow("op9 可恢复".into())
            } else {
                tracing::info!("op9 Invalid Session：需重新 Identify");
                let mut ctx = session.write().await;
                ctx.session_id = None;
                ctx.last_seq = None;
                drop(ctx);
                HandleResult::ReconnectNow("op9 需重新 Identify".into())
            }
        }
        op::HELLO => {
            // F2：连接中途收到 op10 且周期变化 → 立即重连，以新周期重建心跳
            match payload.d.and_then(|d| serde_json::from_value::<events::Hello>(d).ok()) {
                Some(h) => {
                    tracing::info!("收到 op10，心跳周期 {}ms", h.heartbeat_interval);
                    if h.heartbeat_interval != current_heartbeat_interval() {
                        HandleResult::HeartbeatChanged
                    } else {
                        HandleResult::Continue
                    }
                }
                None => HandleResult::Continue,
            }
        }
        other => {
            tracing::debug!("未处理 op={other}");
            HandleResult::Continue
        }
    }
}

/// WS Close 帧错误码分类。
fn classify_close_raw(code: u16, reason: String) -> HandleResult {
    let msg = format!("WS 关闭 code={code} reason={reason}");
    match code {
        // 4007 seq 错 → Resume；4009 连接过期 → Resume；4006 无效 session → 重新 Identify
        // 三者都走 ReconnectNow（4006 由调用方清空 store）
        4006 | 4007 | 4009 => {
            tracing::info!("{msg} → 立即重连");
            HandleResult::ReconnectNow(msg)
        }
        // 致命：intent 无效/无权限、机器人下架/封禁
        4013 | 4014 | 4914 | 4915 => {
            tracing::error!("{msg} → 致命，停止重连");
            HandleResult::Fatal(msg)
        }
        // 其余（含 4900-4913 内部错误、正常关闭 1000/1001 等）→ 指数退避重连
        _ => {
            tracing::warn!("{msg} → 退避重连");
            HandleResult::ReconnectNow(msg)
        }
    }
}

async fn expect_hello(
    ws: &mut tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
) -> Result<events::Hello, String> {
    loop {
        let msg = ws.next().await.ok_or("连接在 Hello 前关闭")?.map_err(|e| e.to_string())?;
        if let Message::Text(t) = msg {
            let payload: OpPayload = serde_json::from_str(&t).map_err(|e| format!("Hello 帧解析失败: {e}"))?;
            if payload.op == op::HELLO {
                let d = payload.d.ok_or("Hello 缺少 d")?;
                return serde_json::from_value::<events::Hello>(d).map_err(|e| format!("Hello d 解析失败: {e}"));
            }
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn redact_url(url: &str) -> &str {
    // gateway url 本身无凭据，直接返回；保留函数便于日后统一脱敏
    url
}

#[cfg(test)]
mod tests {
    use super::super::SessionCtx;
    use super::*;

    #[test]
    fn close_code_classification_matches_spec() {
        // 4006/4007/4009 → ReconnectNow（4006 由调用方清空 store）
        for c in [4006u16, 4007, 4009] {
            assert!(matches!(classify_close_raw(c, String::new()), HandleResult::ReconnectNow(_)));
        }
        // 致命
        for c in [4013u16, 4014, 4914, 4915] {
            assert!(matches!(classify_close_raw(c, String::new()), HandleResult::Fatal(_)), "code {c} 应为 Fatal");
        }
        // 4900-4913 → 退避重连
        for c in [4900u16, 4905, 4913] {
            assert!(matches!(classify_close_raw(c, String::new()), HandleResult::ReconnectNow(_)));
        }
        // 未知/正常关闭 → 退避重连
        assert!(matches!(classify_close_raw(1000, String::new()), HandleResult::ReconnectNow(_)));
        assert!(matches!(classify_close_raw(4999, String::new()), HandleResult::ReconnectNow(_)));
    }

    #[test]
    fn identify_payload_shape() {
        let id = Identify {
            token: "QQBot test-token".into(),
            intents: events::intents::SUBSCRIBED,
            shard: [0, 1],
            properties: events::IdentifyProperties { os: "linux".into(), browser: "yuwo".into(), device: "yuwo".into() },
        };
        let v = serde_json::to_value(&id).unwrap();
        assert_eq!(v["token"], "QQBot test-token");
        assert_eq!(v["intents"], events::intents::SUBSCRIBED);
        assert_eq!(v["shard"], serde_json::json!([0, 1]));
        assert!(v["properties"]["os"].is_string());
    }

    #[test]
    fn resume_payload_shape() {
        let r = Resume { token: "QQBot t".into(), session_id: "sess".into(), seq: 1337 };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v, serde_json::json!({ "token": "QQBot t", "session_id": "sess", "seq": 1337 }));
    }

    #[tokio::test]
    async fn dispatch_updates_seq_and_counts() {
        let session = SessionStore::default();
        let stats = StatsHandle::new();
        let (tx, _rx) = broadcast::channel(16);
        let frame = serde_json::json!({ "op": 0, "s": 42, "t": "GROUP_AT_MESSAGE_CREATE", "d": {
            "id": "m1", "author": { "member_openid": "MEMBER1" }, "content": "hi",
            "group_openid": "GROUP1"
        }});
        let res = handle_message(Message::Text(frame.to_string().into()), &session, &stats, &tx).await;
        assert!(matches!(res, HandleResult::Continue));
        assert_eq!(session.read().await.last_seq, Some(42));
        assert_eq!(stats.get().events_received, 1);
        assert!(stats.get().last_event_at.is_some());
    }

    #[tokio::test]
    async fn malformed_frame_does_not_panic() {
        let session = SessionStore::default();
        let stats = StatsHandle::new();
        let (tx, _rx) = broadcast::channel(16);
        let res = handle_message(Message::Text("not-json".into()), &session, &stats, &tx).await;
        assert!(matches!(res, HandleResult::Continue));
        assert_eq!(stats.get().events_received, 0);
    }

    #[tokio::test]
    async fn op9_false_clears_store() {
        let session = SessionStore::new(SessionCtx { session_id: Some("s".into()), last_seq: Some(9) });
        let stats = StatsHandle::new();
        let (tx, _rx) = broadcast::channel(16);
        let frame = serde_json::json!({ "op": 9, "d": false });
        let _ = handle_message(Message::Text(frame.to_string().into()), &session, &stats, &tx).await;
        let ctx = session.read().await;
        assert!(ctx.session_id.is_none());
        assert!(ctx.last_seq.is_none());
    }

    #[tokio::test]
    async fn resumed_event_is_continue_and_ready() {
        // F1：RESUMED → Continue（不断开），phase=Ready
        let session = SessionStore::new(SessionCtx { session_id: Some("s".into()), last_seq: Some(3) });
        let stats = StatsHandle::new();
        let (tx, mut rx) = broadcast::channel(16);
        let frame = serde_json::json!({ "op": 0, "s": 4, "t": "RESUMED", "d": {} });
        let res = handle_message(Message::Text(frame.to_string().into()), &session, &stats, &tx).await;
        assert!(matches!(res, HandleResult::Continue), "RESUMED 不应断开连接");
        assert_eq!(stats.get().phase, GatewayPhase::Ready);
        assert_eq!(session.read().await.last_seq, Some(4));
        // RESUMED 不应作为业务事件广播
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn hello_with_changed_interval_requests_reconnect() {
        // F2：连接中途 op10 且周期与当前不同 → HeartbeatChanged
        let session = SessionStore::default();
        let stats = StatsHandle::new();
        let (tx, _rx) = broadcast::channel(16);
        let frame = serde_json::json!({ "op": 10, "d": { "heartbeat_interval": 30000 } });
        let res = handle_message(Message::Text(frame.to_string().into()), &session, &stats, &tx).await;
        assert!(matches!(res, HandleResult::HeartbeatChanged));
        // 相同周期 → Continue
        set_current_heartbeat_interval(30_000);
        let frame2 = serde_json::json!({ "op": 10, "d": { "heartbeat_interval": 30000 } });
        let res2 = handle_message(Message::Text(frame2.to_string().into()), &session, &stats, &tx).await;
        assert!(matches!(res2, HandleResult::Continue));
        set_current_heartbeat_interval(45_000);
    }

    #[tokio::test]
    async fn dispatch_event_is_broadcast() {
        let session = SessionStore::default();
        let stats = StatsHandle::new();
        let (tx, mut rx) = broadcast::channel(16);
        let frame = serde_json::json!({ "op": 0, "s": 7, "t": "C2C_MESSAGE_CREATE", "d": {
            "id": "m2", "author": { "user_openid": "USER1" }, "content": "hello"
        }});
        let _ = handle_message(Message::Text(frame.to_string().into()), &session, &stats, &tx).await;
        let ev = rx.try_recv().expect("应广播事件");
        assert!(matches!(ev, DispatchEvent::C2cMessage(_)));
    }

    #[tokio::test]
    async fn heartbeat_ack_detected() {
        let session = SessionStore::default();
        let stats = StatsHandle::new();
        let (tx, _rx) = broadcast::channel(16);
        let frame = serde_json::json!({ "op": 11 });
        let res = handle_message(Message::Text(frame.to_string().into()), &session, &stats, &tx).await;
        assert!(matches!(res, HandleResult::Ack));
    }

    #[tokio::test]
    async fn close_frame_classified() {
        let session = SessionStore::default();
        let stats = StatsHandle::new();
        let (tx, _rx) = broadcast::channel(16);
        let close = Message::Close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame {
            code: 4014u16.into(),
            reason: "intent 无权限".into(),
        }));
        let res = handle_message(close, &session, &stats, &tx).await;
        assert!(matches!(res, HandleResult::Fatal(_)));
    }
}
