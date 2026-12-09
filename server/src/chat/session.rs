//! 会话管理：每个 chat 一个会话，保存最近历史并提供串行轮锁。

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock};

/// 会话标识：群聊 / 单聊。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ChatId {
    Group(String),
    C2c(String),
}

impl ChatId {
    /// 群/单聊发送端点所需 openid。
    #[allow(dead_code)]
    pub fn openid(&self) -> &str {
        match self {
            ChatId::Group(id) | ChatId::C2c(id) => id,
        }
    }
}

impl std::fmt::Display for ChatId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChatId::Group(id) => write!(f, "group:{id}"),
            ChatId::C2c(id) => write!(f, "c2c:{id}"),
        }
    }
}

/// 消息角色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    #[allow(dead_code)]
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

/// 一条会话消息。
#[derive(Debug, Clone)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

/// 单个会话：历史（上限 24 条）+ 轮锁（同会话串行）。
pub struct ChatSession {
    history: Mutex<VecDeque<ChatMessage>>,
    turn_lock: Mutex<()>,
}

const HISTORY_CAP: usize = 24;

impl ChatSession {
    fn new() -> Self {
        Self { history: Mutex::new(VecDeque::new()), turn_lock: Mutex::new(()) }
    }

    /// 追加历史；超出上限淘汰最旧。
    pub async fn push_history(&self, msg: ChatMessage) {
        let mut h = self.history.lock().await;
        if h.len() >= HISTORY_CAP {
            h.pop_front();
        }
        h.push_back(msg);
    }

    /// 取最近 n 条（时间升序，含最新）。
    pub async fn recent(&self, n: usize) -> Vec<ChatMessage> {
        let h = self.history.lock().await;
        let skip = h.len().saturating_sub(n);
        h.iter().skip(skip).cloned().collect()
    }

    /// 同会话串行锁。
    pub async fn turn_lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.turn_lock.lock().await
    }
}

/// 会话管理器：chat_id → 会话。
#[derive(Default)]
pub struct SessionManager {
    map: RwLock<HashMap<String, Arc<ChatSession>>>,
}

impl SessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// 取或建会话。
    pub async fn get_or_create(&self, chat: &ChatId) -> Arc<ChatSession> {
        let key = chat.to_string();
        let mut map = self.map.write().await;
        map.entry(key).or_insert_with(|| Arc::new(ChatSession::new())).clone()
    }

    /// 会话数（/api/state）。
    pub async fn len(&self) -> usize {
        self.map.read().await.len()
    }

    /// C1：当前内存中的全部会话 chat_id（供 /api/chats 并集）。
    pub async fn keys(&self) -> Vec<String> {
        self.map.read().await.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_id_display() {
        assert_eq!(ChatId::Group("G1".into()).to_string(), "group:G1");
        assert_eq!(ChatId::C2c("U1".into()).to_string(), "c2c:U1");
        assert_eq!(ChatId::Group("G1".into()).openid(), "G1");
        assert_eq!(ChatId::C2c("U1".into()).openid(), "U1");
    }

    #[tokio::test]
    async fn history_caps_at_24() {
        let s = ChatSession::new();
        for i in 0..30 {
            s.push_history(ChatMessage { role: Role::User, content: format!("m{i}") }).await;
        }
        let all = s.recent(100).await;
        assert_eq!(all.len(), 24);
        assert_eq!(all[0].content, "m6"); // 最旧 6 条被淘汰
        assert_eq!(all[23].content, "m29");
    }

    #[tokio::test]
    async fn recent_returns_last_n() {
        let s = ChatSession::new();
        for i in 0..5 {
            s.push_history(ChatMessage { role: Role::User, content: format!("m{i}") }).await;
        }
        let last3 = s.recent(3).await;
        assert_eq!(last3.iter().map(|m| m.content.as_str()).collect::<Vec<_>>(), ["m2", "m3", "m4"]);
    }

    #[tokio::test]
    async fn manager_get_or_create_is_same_instance() {
        let m = SessionManager::new();
        let a = m.get_or_create(&ChatId::Group("G1".into())).await;
        let b = m.get_or_create(&ChatId::Group("G1".into())).await;
        assert!(Arc::ptr_eq(&a, &b));
        let c = m.get_or_create(&ChatId::C2c("U1".into())).await;
        assert!(!Arc::ptr_eq(&a, &c));
        assert_eq!(m.len().await, 2);
    }
}
