//! 本地聊天流水（jsonl，按天分文件；不做数据库）。

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::sync::Mutex;

pub struct ChatlogWriter {
    dir: PathBuf,
    current: Mutex<Option<(String, File)>>,
}

impl ChatlogWriter {
    pub fn new(data_dir: &Path) -> Self {
        Self { dir: data_dir.join("chatlog"), current: Mutex::new(None) }
    }

    /// 记一条流水。行格式：{"t": rfc3339, "chat_id", "openid", "role", "text"}。
    pub async fn record(&self, chat_id: &str, openid: &str, role: &str, text: &str) {
        let now = chrono::Local::now();
        self.record_full(chat_id, openid, role, text, &now.format("%Y-%m-%d").to_string(), false).await;
    }

    /// 试运行记录：行内附加 "trial": true。
    pub async fn record_trial(&self, chat_id: &str, openid: &str, role: &str, text: &str, trial: bool) {
        let now = chrono::Local::now();
        self.record_full(chat_id, openid, role, text, &now.format("%Y-%m-%d").to_string(), trial).await;
    }

    /// 内部：可注入日期（测试跨日换文件用）。
    #[allow(dead_code)]
    async fn record_with_day(&self, chat_id: &str, openid: &str, role: &str, text: &str, day: &str) {
        self.record_full(chat_id, openid, role, text, day, false).await;
    }

    async fn record_full(&self, chat_id: &str, openid: &str, role: &str, text: &str, day: &str, trial: bool) {
        let mut guard = self.current.lock().await;
        // 日期变更自动换文件
        let need_open = match &*guard {
            Some((d, _)) => d != day,
            None => true,
        };
        if need_open {
            std::fs::create_dir_all(&self.dir).ok();
            let f = OpenOptions::new().append(true).create(true).open(self.dir.join(format!("{day}.jsonl")));
            match f {
                Ok(f) => *guard = Some((day.to_string(), f)),
                Err(e) => {
                    tracing::warn!("chatlog 文件打开失败: {e}");
                    return;
                }
            }
        }
        let mut line = serde_json::json!({
            "t": chrono::Local::now().to_rfc3339(),
            "chat_id": chat_id,
            "openid": openid,
            "role": role,
            "text": text,
        });
        if trial {
            line["trial"] = serde_json::Value::Bool(true);
        }
        if let Some((_, f)) = guard.as_mut()
            && let Err(e) = writeln!(f, "{line}") {
                tracing::warn!("chatlog 写入失败: {e}");
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn writes_jsonl_lines() {
        let dir = std::env::temp_dir().join(format!("yuwo-chatlog-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let w = ChatlogWriter::new(&dir);
        w.record("c2c:U1", "U1", "user", "你好").await;
        w.record("c2c:U1", "yuwo", "assistant", "在呢").await;
        let path = dir.join("chatlog").join(chrono::Local::now().format("%Y-%m-%d").to_string() + ".jsonl");
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        let a: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(a["chat_id"], "c2c:U1");
        assert_eq!(a["openid"], "U1");
        assert_eq!(a["role"], "user");
        assert_eq!(a["text"], "你好");
        let b: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(b["role"], "assistant");
        assert_eq!(b["text"], "在呢");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn switches_file_on_day_change() {
        let dir = std::env::temp_dir().join(format!("yuwo-chatlog-day-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let w = ChatlogWriter::new(&dir);
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        // 第一天写 day1
        w.record_with_day("c2c:U1", "U1", "user", "day1", "2000-01-01").await;
        // 日期变更 → 换今天文件写 day2
        w.record_with_day("c2c:U1", "U1", "user", "day2", &today).await;
        let old = std::fs::read_to_string(dir.join("chatlog").join("2000-01-01.jsonl")).unwrap();
        assert!(old.contains("day1"), "旧文件应有 day1");
        assert!(!old.contains("day2"));
        let content = std::fs::read_to_string(dir.join("chatlog").join(format!("{today}.jsonl"))).unwrap();
        assert!(content.contains("day2"), "新文件应有 day2");
        assert!(!content.contains("day1"), "day1 不应出现在新文件");
        std::fs::remove_dir_all(&dir).ok();
    }
}
