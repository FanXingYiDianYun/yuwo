//! 管线编排：gateway 事件 → 权限闸 → 会话 → LLM → 拆条 → 被动回复 → chatlog。

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Semaphore};
use crate::api::message::{send_c2c, send_group, SendMessageBody};
use crate::api::RestClient;
use crate::chat::access::{AccessPolicy, Decision};
use crate::chat::chatlog::ChatlogWriter;
use crate::chat::llm::{ChatTurn, LlmClient, LlmError};
use crate::chat::reply::parse_reply;
use crate::chat::reply_window::WindowStore;
use crate::chat::session::{ChatId, ChatMessage, Role, SessionManager};
use crate::gateway::events::DispatchEvent;
use crate::gateway::StatsHandle;

/// 本轮 system 常量（E 轮替换为可编辑人格系统）。
const SYSTEM_PROMPT: &str = "你是「鱼窝」，一只通过 QQ 官方机器人接口与用户聊天的 AI 伙伴。说话口语化、简洁、自然；不要使用 markdown 标记与代码块；一次回复通常不超过三段。";

/// 全局 LLM 并发上限。
const LLM_CONCURRENCY: usize = 4;

pub struct Hub {
    sessions: Arc<SessionManager>,
    windows: Arc<WindowStore>,
    access: AccessPolicy,
    llm: Option<Arc<LlmClient>>,
    rest: Arc<RestClient>,
    stats: StatsHandle,
    chatlog: Arc<ChatlogWriter>,
    llm_permits: Arc<Semaphore>,
}

impl Hub {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        sessions: Arc<SessionManager>,
        windows: Arc<WindowStore>,
        access: AccessPolicy,
        llm: Option<Arc<LlmClient>>,
        rest: Arc<RestClient>,
        stats: StatsHandle,
        chatlog: Arc<ChatlogWriter>,
    ) -> Self {
        Self { sessions, windows, access, llm, rest, stats, chatlog, llm_permits: Arc::new(Semaphore::new(LLM_CONCURRENCY)) }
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

        // 2) 权限闸
        if let Decision::Deny(reason) = self.access.decide(&chat, &sender_openid) {
            // 绑定流程需要完整 openid：这里允许完整打印
            tracing::info!("access deny: chat_id={chat} sender={sender_openid} reason={reason}");
            return;
        }

        // 3) 用户侧 chatlog
        self.chatlog.record(&chat.to_string(), &sender_openid, "user", &text).await;

        // 4) 新事件开窗
        self.windows.record(&chat, &msg_id).await;

        // 5) 会话：追加用户消息
        let session = self.sessions.get_or_create(&chat).await;
        session.push_history(ChatMessage { role: Role::User, content: text.clone() }).await;

        // 6) 同会话串行 + 全局 LLM 并发上限
        let _turn = session.turn_lock().await;
        let llm = match &self.llm {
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

        // 9) 拆条 → 逐条被动回复
        let bubbles = parse_reply(&reply_text);
        let reply_full = reply_text.clone();
        let mut sent_any = false;
        for bubble in &bubbles {
            let Some(seq) = self.windows.acquire(&chat).await else {
                tracing::warn!("被动回复窗口耗尽/过期，停止余下气泡（{} 条未发）", bubbles.len() - bubbles.iter().position(|b| b == bubble).unwrap_or(0) - 1);
                break;
            };
            let body = SendMessageBody::text(bubble, Some(&msg_id), Some(seq));
            let r = match &chat {
                ChatId::Group(gid) => send_group(&self.rest, gid, &body).await,
                ChatId::C2c(uid) => send_c2c(&self.rest, uid, &body).await,
            };
            if let Err(e) = r {
                tracing::warn!("发送失败（{chat} seq={seq}），终止余下气泡: {e}");
                break;
            }
            sent_any = true;
            self.stats.set(|s| s.messages_sent += 1);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        // 10) 成功发出才记 assistant 历史 + chatlog
        if sent_any {
            session.push_history(ChatMessage { role: Role::Assistant, content: reply_full.clone() }).await;
            self.chatlog.record(&chat.to_string(), "yuwo", "assistant", &reply_full).await;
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

/// 从逗号分隔字符串解析 openid 集合。
#[allow(dead_code)]
pub fn parse_openid_set(s: &str) -> HashSet<String> {
    s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_openid_set_trims_and_filters() {
        let set = parse_openid_set(" a , b,,  c ,");
        assert_eq!(set, HashSet::from(["a".into(), "b".into(), "c".into()]));
        assert!(parse_openid_set("").is_empty());
    }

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

    #[tokio::test]
    async fn hub_skips_empty_text_and_other_events() {
        // 冒烟级：Other 事件与空文本不 panic、不发送
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            AccessPolicy { owner_openid: Some("O".into()), ..Default::default() },
            None,
            Arc::new(RestClient::new(Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into())))),
            StatsHandle::new(),
            Arc::new(ChatlogWriter::new(&std::env::temp_dir())),
        );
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
}
