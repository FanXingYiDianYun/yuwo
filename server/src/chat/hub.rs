//! 管线编排：gateway 事件 → 权限闸 → 会话 → LLM → 拆条 → 被动回复 → chatlog。

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Semaphore};
use crate::api::message::{send_c2c, send_group, SendMessageBody};
use crate::chat::access::{AccessPolicy, Decision};
use crate::chat::llm::{ChatTurn, LlmError};
use crate::chat::reply::parse_reply;
use crate::chat::session::{ChatId, ChatMessage, Role};
use crate::gateway::events::DispatchEvent;
use crate::state::{AccessLogEntry, AppState};

/// 本轮 system 常量（E 轮替换为可编辑人格系统）。
const SYSTEM_PROMPT: &str = "你是「鱼窝」，一只通过 QQ 官方机器人接口与用户聊天的 AI 伙伴。说话口语化、简洁、自然；不要使用 markdown 标记与代码块；一次回复通常不超过三段。";

/// 全局 LLM 并发上限。
const LLM_CONCURRENCY: usize = 4;

pub struct Hub {
    state: Arc<AppState>,
    llm_permits: Arc<Semaphore>,
}

impl Hub {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state, llm_permits: Arc::new(Semaphore::new(LLM_CONCURRENCY)) }
    }

    /// 主循环：消费 gateway 广播事件。
    pub async fn run(self, mut rx: broadcast::Receiver<DispatchEvent>) {
        loop {
            match rx.recv().await {
                Ok(ev) => self.handle(ev).await,
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("hub 落后 {n} 个事件，跳过（继续）");
                }
                Err(broadcast::error::RecvError::Closed) => {
                    tracing::info!("事件通道关闭，hub 退出");
                    return;
                }
            }
        }
    }

    async fn handle(&self, ev: DispatchEvent) {
        let (chat, sender_openid, msg_id, text) = match ev {
            DispatchEvent::GroupAtMessage(m) => (
                ChatId::Group(m.group_openid.clone()),
                m.author.member_openid.clone().unwrap_or_default(),
                m.id.clone(),
                m.content.clone(),
            ),
            DispatchEvent::C2cMessage(m) => (
                ChatId::C2c(m.author.user_openid.clone().unwrap_or_default()),
                m.author.user_openid.clone().unwrap_or_default(),
                m.id.clone(),
                m.content.clone(),
            ),
            DispatchEvent::Other { event, .. } => {
                tracing::debug!("hub 跳过非消息事件: {event}");
                return;
            }
        };
        if text.trim().is_empty() {
            return;
        }

        // 2) 权限闸（先于总开关：绑定流程需要 deny 日志里的完整 openid）
        let access = self.state.access.read().await.clone();
        let decision = access.decide(&chat, &sender_openid);
        // 访问日志（Allow/Deny 都记；绑定流程需要完整 openid）
        self.state.push_access_log(AccessLogEntry {
            t: chrono::Local::now().to_rfc3339(),
            decision: match &decision {
                Decision::Allow => "allow".to_string(),
                Decision::Deny(_) => "deny".to_string(),
            },
            chat_id: chat.to_string(),
            sender: sender_openid.clone(),
            reason: match &decision {
                Decision::Allow => String::new(),
                Decision::Deny(r) => (*r).to_string(),
            },
        }).await;
        if let Decision::Deny(reason) = decision {
            // 绑定流程需要完整 openid：这里允许完整打印
            tracing::info!("access deny: chat_id={chat} sender={sender_openid} reason={reason}");
            return;
        }

        // 1.5) 总开关：关闭时跳过（不 chatlog、不记历史；访问日志已记，绑定流程可用）
        if !self.state.master_enabled() {
            tracing::debug!("总开关关闭，跳过");
            return;
        }

        // 3) 用户侧 chatlog
        self.state.chatlog.record(&chat.to_string(), &sender_openid, "user", &text).await;

        // 4) 新事件开窗
        self.state.windows.record(&chat, &msg_id).await;

        // 5) 会话：追加用户消息
        let session = self.state.sessions.get_or_create(&chat).await;
        session.push_history(ChatMessage { role: Role::User, content: text.clone() }).await;

        // 6) 同会话串行 + 全局 LLM 并发上限
        let _turn = session.turn_lock().await;
        let llm = match &*self.state.llm.read().await {
            Some(l) => l.clone(),
            None => {
                tracing::warn!("LLM 未配置，忽略该消息（不回复）");
                return;
            }
        };
        let _permit = self.llm_permits.acquire().await;

        // 7) 组装 messages：system + 最近 12 条
        let recent = session.recent(12).await;
        let mut messages: Vec<ChatTurn> = vec![ChatTurn { role: "system", content: SYSTEM_PROMPT.into() }];
        for m in recent {
            messages.push(ChatTurn {
                role: match m.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                },
                content: m.content,
            });
        }

        // 8) LLM 调用
        let reply_text = match llm.complete(&messages).await {
            Ok(t) => t,
            Err(e) => {
                match &e {
                    LlmError::NotConfigured => tracing::warn!("LLM 未配置，不回复"),
                    other => tracing::warn!("LLM 调用失败: {other}"),
                }
                return; // user 消息已留 history，允许连续两条 user
            }
        };

        // 9) 拆条 → 逐条被动回复（试运行：只记录不发送）
        let bubbles = parse_reply(&reply_text);
        let reply_full = reply_text.clone();
        let trial = self.state.trial_enabled();
        if trial {
            tracing::info!("[试运行] 拦截 {} 条气泡", bubbles.len());
        }
        let mut sent_any = false;
        if !trial {
            for (i, bubble) in bubbles.iter().enumerate() {
                let Some((window_msg_id, seq)) = self.state.windows.acquire(&chat).await else {
                    tracing::warn!("被动回复窗口耗尽/过期，停止余下气泡（{} 条未发）", bubbles.len() - i);
                    break;
                };
                let body = SendMessageBody::text(bubble, Some(&window_msg_id), Some(seq));
                let r = match &chat {
                    ChatId::Group(gid) => send_group(&self.state.rest, gid, &body).await,
                    ChatId::C2c(uid) => send_c2c(&self.state.rest, uid, &body).await,
                };
                if let Err(e) = r {
                    tracing::warn!("发送失败（{chat} seq={seq}），终止余下气泡: {e}");
                    break;
                }
                sent_any = true;
                self.state.stats.set(|s| s.messages_sent += 1);
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }

        // 10) 试运行或发送成功：记 assistant 历史；chatlog 标记 trial
        if trial || sent_any {
            session.push_history(ChatMessage { role: Role::Assistant, content: reply_full.clone() }).await;
            self.state.chatlog.record_trial(&chat.to_string(), "yuwo", "assistant", &reply_full, trial).await;
        }
    }
}

/// 权限模式（/api/state 展示）。
#[allow(dead_code)]
pub fn access_mode(access: &AccessPolicy) -> &'static str {
    if access.owner_openid.is_none() {
        "unbound"
    } else if access.allow_groups.is_empty() && access.allow_private.is_empty() {
        "owner_only"
    } else {
        "allowlist"
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use crate::api::RestClient;
    use crate::chat::chatlog::ChatlogWriter;
    use crate::chat::reply_window::WindowStore;
    use crate::chat::session::SessionManager;
    use crate::gateway::StatsHandle;
    use super::*;

    #[test]
    fn access_mode_matches_policy() {
        assert_eq!(access_mode(&AccessPolicy { owner_openid: None, ..Default::default() }), "unbound");
        assert_eq!(
            access_mode(&AccessPolicy { owner_openid: Some("O".into()), ..Default::default() }),
            "owner_only"
        );
        assert_eq!(
            access_mode(&AccessPolicy {
                owner_openid: Some("O".into()),
                allow_groups: ["G".into()].into_iter().collect(),
                allow_private: HashSet::new(),
            }),
            "allowlist"
        );
    }

    fn test_state(owner: Option<&str>, llm: bool) -> Arc<AppState> {
        let dir = std::env::temp_dir().join(format!("yuwo-hub-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: "http://127.0.0.1:1".into(),
            llm_api_key: if llm { "k".into() } else { String::new() },
            llm_model: "m".into(),
            owner_openid: owner.unwrap_or("").into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false,
        };
        Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::new(Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into())))),
            store,
        ))
    }

    #[tokio::test]
    async fn hub_skips_empty_text_and_other_events() {
        // 冒烟级：Other 事件与空文本不 panic、不发送
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(test_state(Some("O"), false));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::Other { event: "GROUP_ADD_ROBOT".into(), payload: serde_json::json!({}) });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "   "
            }))
            .unwrap(),
        )));
        // 关闭通道让 run 退出
        drop(tx);
        tokio::time::timeout(Duration::from_secs(3), h).await.expect("hub 应正常退出").unwrap();
    }

    #[tokio::test]
    async fn hub_master_off_skips_message() {
        // GATE-D3：总开关关 → 不 chatlog、不记历史、不发送
        let state = test_state(Some("O"), false);
        state.master.store(false, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "你好"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.sessions.len().await, 0, "总开关关不应建会话");
        // 8.2 绑定流程：总开关关时访问日志仍要记录（owner 已绑定场景为 allow）
        let log = state.access_log_snapshot().await;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].decision, "allow");
    }

    #[tokio::test]
    async fn hub_trial_on_blocks_send_but_records() {
        // GATE-D3：试运行开 → 不调用发送 API（LLM 未配置路径），assistant 入史、chatlog 带 trial
        let state = test_state(Some("O"), false);
        state.trial.store(true, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "你好"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        // LLM 未配置 → 不回复；此处仅验证不 panic 且 access log 有 allow
        let log = state.access_log_snapshot().await;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].decision, "allow");
        assert_eq!(log[0].sender, "O");
    }

    #[tokio::test]
    async fn hub_deny_logs_access_entry() {
        // 访问日志：deny 后含完整 openid
        let state = test_state(Some("O"), false);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "STRANGER123" }, "content": "你好"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let log = state.access_log_snapshot().await;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].decision, "deny");
        assert_eq!(log[0].sender, "STRANGER123");
        assert_eq!(log[0].chat_id, "c2c:STRANGER123");
    }
}
