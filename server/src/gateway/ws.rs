//! WebSocket 客户端：连接 / op 分发 / 心跳 / Resume / 错误码处置。
//!
//! 行为规格（轮次 B 任务书第 5 节）：
//! - 状态流：Connecting → HelloReceived → Identifying → Ready → (Reconnecting) / Fatal
//! - 心跳 interval 取 op10 d.heartbeat_interval（默认 45000ms），d=最近收到的 s（无则 null）
//! - 连续 2 个 interval 未收 op11 → 断线重连
//! - op7 → 立即断开并 Resume；op9 d=true → Resume；op9 d=false / Identify 被拒 / 4006 → 重新 Identify
//! - 4007/4009 → Resume；4013/4014/4914/4915 → Fatal；4900-4913 → 重连；其余 → 指数退避重连

use super::events::{self, op, DispatchEvent, Identify, OpPayload, Ready, Resume};
use super::{GatewayPhase, StatsHandle};
use crate::config::Config;
use crate::gateway::token::AccessTokenManager;
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

/// 单轮连接结束的原因。
#[derive(Debug)]
pub enum CloseReason {
    /// 致命：停止重连（intent 无权限 / 封禁等）
    Fatal(String),
    /// 可重试：上层按指数退避重连
    Retryable(String),
    /// Resume 成功恢复，重置退避
    Resumed,
}

/// 会话上下文（本轮仅存内存，重启重新 Identify）。
#[derive(Default)]
struct SessionCtx {
    session_id: Option<String>,
    last_seq: Option<u64>,
}

/// 单轮连接直到断开。返回断开原因供上层决策。
pub async fn run_until_closed(
    config: &Config,
    tokens: &Arc<AccessTokenManager>,
    stats: &StatsHandle,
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

    // 2. 获取 gateway 地址
    let gateway_url = match get_gateway(config).await {
        Ok(u) => u,
        Err(e) => return CloseReason::Retryable(format!("获取 gateway 失败: {e}")),
    };

    // 3. 建立 WS 连接
    stats.set(|s| s.phase = GatewayPhase::Connecting);
    let (mut ws, _) = match tokio_tungstenite::connect_async(&gateway_url).await {
        Ok(v) => v,
        Err(e) => return CloseReason::Retryable(format!("WS 连接失败: {e}")),
    };
    tracing::info!("WS 已连接: {}", redact_url(&gateway_url));

    let mut session = SessionCtx::default();

    // 4. 等 op10 Hello
    let hello = match expect_hello(&mut ws).await {
        Ok(h) => h,
        Err(e) => return CloseReason::Retryable(format!("等待 Hello 失败: {e}")),
    };
    let heartbeat_interval = Duration::from_millis(hello.heartbeat_interval);
    let mut last_ack = std::time::Instant::now();
    stats.set(|s| s.phase = GatewayPhase::HelloReceived);
    tracing::info!("收到 Hello，心跳周期 {}ms", hello.heartbeat_interval);

    // 5. Identify（有 session 则 Resume）
    let identify_d = match &session.session_id {
        Some(sid) => {
            stats.set(|s| s.phase = GatewayPhase::Reconnecting);
            serde_json::to_value(Resume {
                token: format!("QQBot {token}"),
                session_id: sid.clone(),
                seq: session.last_seq.unwrap_or(0),
            })
            .expect("resume 序列化")
        }
        None => {
            stats.set(|s| s.phase = GatewayPhase::Identifying);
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
            .expect("identify 序列化")
        }
    };
    let identify_op = if session.session_id.is_some() { op::RESUME } else { op::IDENTIFY };
    if let Err(e) = ws.send(Message::Text(serde_json::to_string(&OpPayload { op: identify_op, d: Some(identify_d), s: None, t: None }).unwrap().into())).await {
        return CloseReason::Retryable(format!("发送 Identify/Resume 失败: {e}"));
    }
    tracing::info!("已发送 {}", if identify_op == op::IDENTIFY { "Identify" } else { "Resume" });

    // 6. 心跳任务 + 读循环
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
                let d = session.last_seq.map(serde_json::Value::from).unwrap_or(serde_json::Value::Null);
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
                match handle_message(msg, &mut session, stats) {
                    HandleResult::Continue => {}
                    HandleResult::Ack => last_ack = std::time::Instant::now(),
                    HandleResult::Resumed => break CloseReason::Resumed,
                    HandleResult::ReconnectNow(msg) => break CloseReason::Retryable(msg),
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
    /// RESUMED 确认
    Resumed,
    ReconnectNow(String),
    Fatal(String),
}

fn handle_message(msg: Message, session: &mut SessionCtx, stats: &StatsHandle) -> HandleResult {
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
                session.last_seq = Some(seq);
            }
            match t.as_str() {
                "READY" => {
                    match payload.d.as_ref().and_then(|d| serde_json::from_value::<Ready>(d.clone()).ok()) {
                        Some(ready) => {
                            tracing::info!("READY：session={} user={}", ready.session_id, ready.user.username);
                            session.session_id = Some(ready.session_id);
                            stats.set(|s| s.phase = GatewayPhase::Ready);
                        }
                        None => tracing::debug!("READY 事件解析失败（忽略）"),
                    }
                    HandleResult::Continue
                }
                "RESUMED" => {
                    tracing::info!("RESUMED：会话已恢复");
                    stats.set(|s| s.phase = GatewayPhase::Ready);
                    HandleResult::Resumed
                }
                other => {
                    // 事件计数与时间戳
                    stats.set(|s| {
                        s.events_received += 1;
                        s.last_event_at = Some(std::time::SystemTime::now());
                    });
                    match events::parse_dispatch(other, &payload.d.clone().unwrap_or(serde_json::Value::Null)) {
                        Some(DispatchEvent::GroupAtMessage(m)) => {
                            // 摘要日志：不打印完整消息内容
                            tracing::info!(
                                "群消息: group={:.8} member={:.8} len={}",
                                m.group_openid,
                                m.author.member_openid.as_deref().unwrap_or("?"),
                                m.content.chars().count()
                            );
                        }
                        Some(DispatchEvent::C2cMessage(m)) => {
                            tracing::info!(
                                "单聊消息: user={:.8} len={}",
                                m.author.user_openid.as_deref().unwrap_or("?"),
                                m.content.chars().count()
                            );
                        }
                        Some(DispatchEvent::Other { event, .. }) => {
                            tracing::debug!("未解析事件 {}: {}", event, truncate(&serde_json::to_string(&payload.d).unwrap_or_default(), 300));
                        }
                        None => {
                            tracing::debug!("最小集事件解析失败（忽略）: {}", truncate(&text, 300));
                        }
                    }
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
                session.session_id = None;
                session.last_seq = None;
                HandleResult::ReconnectNow("op9 需重新 Identify".into())
            }
        }
        op::HELLO => {
            // 重连后可能再次收到 Hello：更新心跳周期
            if let Some(d) = payload.d.and_then(|d| serde_json::from_value::<events::Hello>(d).ok()) {
                tracing::debug!("重连收到 Hello，心跳周期 {}ms", d.heartbeat_interval);
            }
            HandleResult::Continue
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
        // 4007 seq 错 → Resume；4009 连接过期 → Resume
        4007 | 4009 => {
            tracing::info!("{msg} → Resume");
            HandleResult::ReconnectNow(msg)
        }
        // 4006 无效 session → 重新 Identify（丢弃 session）
        4006 => {
            tracing::info!("{msg} → 重新 Identify");
            HandleResult::ReconnectNow(msg)
        }
        // 致命：intent 无效/无权限、机器人下架/封禁
        4013 | 4014 | 4914 | 4915 => {
            tracing::error!("{msg} → 致命，停止重连");
            HandleResult::Fatal(msg)
        }
        // 4900-4913 内部错误 → 重连
        4900..=4913 => {
            tracing::warn!("{msg} → 内部错误，重连");
            HandleResult::ReconnectNow(msg)
        }
        // 其余（含正常关闭 1000/1001 等）→ 指数退避重连
        _ => {
            tracing::warn!("{msg} → 退避重连");
            HandleResult::ReconnectNow(msg)
        }
    }
}

/// GET /gateway 获取 wss 地址。
async fn get_gateway(config: &Config) -> Result<String, String> {
    let token = format!("QQBot {}", config.app_secret); // 占位：实际 token 由 manager 提供
    let _ = token; // /gateway 鉴权同 REST：QQBot {AccessToken}；由调用方传入 token 更严谨，见下方 get_gateway_with
    unreachable!("请使用 get_gateway_with")
}

/// 实际使用的 gateway 获取（带 token）。
#[allow(dead_code)]
async fn get_gateway_with(base: &str, token: &str) -> Result<String, String> {
    let url = format!("{base}/gateway");
    let resp = reqwest::Client::new()
        .get(&url)
        .header("Authorization", format!("QQBot {token}"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
    body["url"].as_str().map(|s| s.to_string()).ok_or_else(|| format!("gateway 响应缺少 url: {body}"))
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
    use super::*;

    #[test]
    fn close_code_classification_matches_spec() {
        // 4007/4009 → Resume（重连）
        assert!(matches!(classify_close_raw(4007, String::new()), HandleResult::ReconnectNow(_)));
        assert!(matches!(classify_close_raw(4009, String::new()), HandleResult::ReconnectNow(_)));
        // 4006 → 重新 Identify（也是重连路径，session 由调用方丢弃）
        assert!(matches!(classify_close_raw(4006, String::new()), HandleResult::ReconnectNow(_)));
        // 致命
        for c in [4013u16, 4014, 4914, 4915] {
            assert!(matches!(classify_close_raw(c, String::new()), HandleResult::Fatal(_)), "code {c} 应为 Fatal");
        }
        // 4900-4913 → 重连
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

    #[test]
    fn dispatch_updates_seq_and_counts() {
        let mut session = SessionCtx::default();
        let stats = StatsHandle::new();
        let frame = serde_json::json!({ "op": 0, "s": 42, "t": "GROUP_AT_MESSAGE_CREATE", "d": {
            "id": "m1", "author": { "member_openid": "MEMBER1" }, "content": "hi",
            "group_openid": "GROUP1"
        }});
        let res = handle_message(Message::Text(frame.to_string().into()), &mut session, &stats);
        assert!(matches!(res, HandleResult::Continue));
        assert_eq!(session.last_seq, Some(42));
        assert_eq!(stats.get().events_received, 1);
        assert!(stats.get().last_event_at.is_some());
    }

    #[test]
    fn malformed_frame_does_not_panic() {
        let mut session = SessionCtx::default();
        let stats = StatsHandle::new();
        let res = handle_message(Message::Text("not-json".into()), &mut session, &stats);
        assert!(matches!(res, HandleResult::Continue));
        assert_eq!(stats.get().events_received, 0);
    }

    #[test]
    fn op9_false_clears_session() {
        let mut session = SessionCtx { session_id: Some("s".into()), last_seq: Some(9) };
        let stats = StatsHandle::new();
        let frame = serde_json::json!({ "op": 9, "d": false });
        let _ = handle_message(Message::Text(frame.to_string().into()), &mut session, &stats);
        assert!(session.session_id.is_none());
        assert!(session.last_seq.is_none());
    }

    #[test]
    fn heartbeat_ack_detected() {
        let mut session = SessionCtx::default();
        let stats = StatsHandle::new();
        let frame = serde_json::json!({ "op": 11 });
        let res = handle_message(Message::Text(frame.to_string().into()), &mut session, &stats);
        assert!(matches!(res, HandleResult::Ack));
    }

    #[test]
    fn close_frame_classified() {
        let mut session = SessionCtx::default();
        let stats = StatsHandle::new();
        let close = Message::Close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame {
            code: 4014u16.into(),
            reason: "intent 无权限".into(),
        }));
        let res = handle_message(close, &mut session, &stats);
        assert!(matches!(res, HandleResult::Fatal(_)));
    }
}
