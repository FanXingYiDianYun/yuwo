//! 被动回复窗口管理器：群 5 分钟/5 次，单聊 60 分钟/4 次；msg_seq 从 1 递增。

use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use crate::chat::session::ChatId;

#[derive(Debug, Clone)]
pub struct ReplyWindow {
    pub msg_id: String,
    pub expires_at: Instant,
    pub max: u8,
    pub used: u8,
}

impl ReplyWindow {
    /// 按场景建窗：群 5 分钟/max 5；单聊 60 分钟/max 4。
    pub fn from_event(chat: &ChatId, msg_id: &str) -> Self {
        match chat {
            ChatId::Group(_) => Self { msg_id: msg_id.into(), expires_at: Instant::now() + Duration::from_secs(300), max: 5, used: 0 },
            ChatId::C2c(_) => Self { msg_id: msg_id.into(), expires_at: Instant::now() + Duration::from_secs(3600), max: 4, used: 0 },
        }
    }
}

#[derive(Default)]
pub struct WindowStore {
    map: RwLock<HashMap<String, ReplyWindow>>,
}

impl WindowStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 新事件到达：覆盖该 chat 的旧窗口。
    pub async fn record(&self, chat: &ChatId, msg_id: &str) {
        self.map.write().await.insert(chat.to_string(), ReplyWindow::from_event(chat, msg_id));
    }

    /// UI-1 轮：窗口存在性预检（调试台真实发送前置；不消耗窗口配额——判定条件与 acquire 一致）。
    pub async fn has_window(&self, chat: &ChatId) -> bool {
        let map = self.map.read().await;
        map.get(&chat.to_string())
            .map(|w| Instant::now() < w.expires_at && w.used < w.max)
            .unwrap_or(false)
    }

    /// 申请一次被动回复：返回 (msg_id, msg_seq)（seq 从 1 递增）；过期/超次返回 None。
    pub async fn acquire(&self, chat: &ChatId) -> Option<(String, u32)> {
        let mut map = self.map.write().await;
        let w = map.get_mut(&chat.to_string())?;
        if Instant::now() >= w.expires_at || w.used >= w.max {
            return None;
        }
        w.used += 1;
        Some((w.msg_id.clone(), w.used as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn group_window_sixth_acquire_fails() {
        let s = WindowStore::new();
        let chat = ChatId::Group("G".into());
        s.record(&chat, "m1").await;
        for i in 1..=5 {
            assert_eq!(s.acquire(&chat).await, Some(("m1".into(), i)), "第 {i} 次应成功");
        }
        assert_eq!(s.acquire(&chat).await, None, "第 6 次应失败");
    }

    #[tokio::test]
    async fn expired_window_denies() {
        let s = WindowStore::new();
        let chat = ChatId::Group("G".into());
        s.record(&chat, "m1").await;
        // 手动把窗口改为已过期
        {
            let mut map = s.map.write().await;
            let w = map.get_mut(&chat.to_string()).unwrap();
            w.expires_at = Instant::now() - Duration::from_secs(1);
        }
        assert_eq!(s.acquire(&chat).await, None);
    }

    #[tokio::test]
    async fn seq_increments_one_to_five() {
        let s = WindowStore::new();
        let chat = ChatId::Group("G".into());
        s.record(&chat, "m1").await;
        let mut seqs = vec![];
        for _ in 0..5 {
            if let Some((_, q)) = s.acquire(&chat).await {
                seqs.push(q);
            }
        }
        assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
    }

    #[tokio::test]
    async fn new_event_resets_window() {
        let s = WindowStore::new();
        let chat = ChatId::Group("G".into());
        s.record(&chat, "m1").await;
        for _ in 0..5 {
            let _ = s.acquire(&chat).await;
        }
        assert_eq!(s.acquire(&chat).await, None);
        // 新事件：重置窗口
        s.record(&chat, "m2").await;
        assert_eq!(s.acquire(&chat).await, Some(("m2".into(), 1)));
    }

    #[tokio::test]
    async fn c2c_window_four_limit() {
        let s = WindowStore::new();
        let chat = ChatId::C2c("U".into());
        s.record(&chat, "m1").await;
        for i in 1..=4 {
            assert_eq!(s.acquire(&chat).await, Some(("m1".into(), i)));
        }
        assert_eq!(s.acquire(&chat).await, None, "单聊第 5 次应失败");
    }
}
