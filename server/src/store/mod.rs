//! SQLite 存储：连接管理（WAL）+ user_version 版本化 schema + 配置仓库。

use rusqlite::Connection;
use std::path::Path;
use std::sync::Mutex;

/// 打开（或创建）数据库连接，设置 WAL，并跑 schema 迁移。
pub fn open(data_dir: &str) -> Result<Connection, anyhow::Error> {
    std::fs::create_dir_all(data_dir)?;
    let path = Path::new(data_dir).join("yuwo.db");
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    migrate(&conn)?;
    Ok(conn)
}

/// 版本化迁移：以 PRAGMA user_version 为准。
fn migrate(conn: &Connection) -> Result<(), anyhow::Error> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version < 1 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS kv (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL,
                 updated_at INTEGER NOT NULL
             );
             PRAGMA user_version = 1;
             COMMIT;",
        )?;
    }
    if version < 2 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS stickers (
                 content_hash TEXT PRIMARY KEY,
                 ext TEXT NOT NULL,
                 bytes INTEGER NOT NULL,
                 chat_id TEXT NOT NULL,
                 sender TEXT NOT NULL,
                 first_seen INTEGER NOT NULL,
                 use_count INTEGER NOT NULL DEFAULT 0
             );
             PRAGMA user_version = 2;
             COMMIT;",
        )?;
    }
    Ok(())
}

/// 表情库元数据。
#[derive(Debug, Clone, serde::Serialize)]
pub struct StickerMeta {
    pub content_hash: String,
    pub ext: String,
    pub bytes: i64,
    pub chat_id: String,
    pub sender: String,
    pub first_seen: i64,
    pub use_count: i64,
}

impl ConfigRepo {
    /// 插入表情；content_hash 冲突返回 false（幂等去重）。
    pub fn sticker_insert(
        &self,
        content_hash: &str,
        ext: &str,
        bytes: i64,
        chat_id: &str,
        sender: &str,
        first_seen: i64,
    ) -> bool {
        let conn = match self.conn.lock() {
            Ok(c) => c,
            Err(_) => return false,
        };
        conn.execute(
            "INSERT INTO stickers(content_hash, ext, bytes, chat_id, sender, first_seen, use_count)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, 0)
             ON CONFLICT(content_hash) DO NOTHING",
            [content_hash, ext, &bytes.to_string(), chat_id, sender, &first_seen.to_string()],
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    /// 分页列出（新在前）。
    pub fn sticker_list(&self, limit: usize, offset: usize) -> (i64, Vec<StickerMeta>) {
        let Ok(conn) = self.conn.lock() else { return (0, vec![]) };
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM stickers", [], |r| r.get(0))
            .unwrap_or(0);
        let mut stmt = match conn.prepare(
            "SELECT content_hash, ext, bytes, chat_id, sender, first_seen, use_count
             FROM stickers ORDER BY first_seen DESC LIMIT ?1 OFFSET ?2",
        ) {
            Ok(s) => s,
            Err(_) => return (total, vec![]),
        };
        let rows = stmt.query_map([limit.to_string(), offset.to_string()], |r| {
            Ok(StickerMeta {
                content_hash: r.get(0)?,
                ext: r.get(1)?,
                bytes: r.get(2)?,
                chat_id: r.get(3)?,
                sender: r.get(4)?,
                first_seen: r.get(5)?,
                use_count: r.get(6)?,
            })
        });
        let items = rows.map(|rows| rows.flatten().collect()).unwrap_or_default();
        (total, items)
    }

    /// 单个查询。
    pub fn sticker_get(&self, hash: &str) -> Option<StickerMeta> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT content_hash, ext, bytes, chat_id, sender, first_seen, use_count
             FROM stickers WHERE content_hash = ?1",
            [hash],
            |r| {
                Ok(StickerMeta {
                    content_hash: r.get(0)?,
                    ext: r.get(1)?,
                    bytes: r.get(2)?,
                    chat_id: r.get(3)?,
                    sender: r.get(4)?,
                    first_seen: r.get(5)?,
                    use_count: r.get(6)?,
                })
            },
        )
        .ok()
    }

    /// 删除；返回是否删除了行。
    pub fn sticker_delete(&self, hash: &str) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute("DELETE FROM stickers WHERE content_hash = ?1", [hash])
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// 使用计数 +1（面板展示留后续）。
    pub fn sticker_bump_use(&self, hash: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "UPDATE stickers SET use_count = use_count + 1 WHERE content_hash = ?1",
                [hash],
            );
        }
    }

    /// 总数。
    pub fn sticker_count(&self) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row("SELECT COUNT(*) FROM stickers", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// 随机取一张。
    pub fn sticker_random(&self) -> Option<StickerMeta> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT content_hash, ext, bytes, chat_id, sender, first_seen, use_count
             FROM stickers ORDER BY RANDOM() LIMIT 1",
            [],
            |r| {
                Ok(StickerMeta {
                    content_hash: r.get(0)?,
                    ext: r.get(1)?,
                    bytes: r.get(2)?,
                    chat_id: r.get(3)?,
                    sender: r.get(4)?,
                    first_seen: r.get(5)?,
                    use_count: r.get(6)?,
                })
            },
        )
        .ok()
    }
}

/// kv 写入（占位表的最小用法）。
pub fn kv_set(conn: &Connection, key: &str, value: &str) -> Result<(), anyhow::Error> {
    conn.execute(
        "INSERT INTO kv(key, value, updated_at) VALUES(?1, ?2, strftime('%s','now'))
         ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=excluded.updated_at",
        [key, value],
    )?;
    Ok(())
}

/// 配置仓库：内部 Mutex 串行化同步写；键前缀 "cfg."。
pub struct ConfigRepo {
    conn: Mutex<Connection>,
}

impl ConfigRepo {
    pub fn open(data_dir: &str) -> Result<Self, anyhow::Error> {
        Ok(Self { conn: Mutex::new(open(data_dir)?) })
    }

    /// 读取配置项。
    pub fn get(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        kv_get(&conn, &format!("cfg.{key}")).ok().flatten()
    }

    /// 写入配置项。
    pub fn set(&self, key: &str, value: &str) -> Result<(), anyhow::Error> {
        let conn = self.conn.lock().map_err(|_| anyhow::anyhow!("store 锁中毒"))?;
        kv_set(&conn, &format!("cfg.{key}"), value)
    }
}

/// kv 读取。
#[allow(dead_code)]
pub fn kv_get(conn: &Connection, key: &str) -> Result<Option<String>, anyhow::Error> {
    let mut stmt = conn.prepare("SELECT value FROM kv WHERE key = ?1")?;
    let mut rows = stmt.query([key])?;
    match rows.next()? {
        Some(row) => Ok(Some(row.get(0)?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_creates_wal_db_with_kv_table() {
        let dir = std::env::temp_dir().join(format!("yuwo-store-test-{}", std::process::id()));
        let conn = open(dir.to_str().unwrap()).expect("open 应成功");
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode.to_lowercase(), "wal");
        kv_set(&conn, "k", "v1").unwrap();
        assert_eq!(kv_get(&conn, "k").unwrap().as_deref(), Some("v1"));
        kv_set(&conn, "k", "v2").unwrap();
        assert_eq!(kv_get(&conn, "k").unwrap().as_deref(), Some("v2"));
        assert!(kv_get(&conn, "missing").unwrap().is_none());
        // 幂等迁移
        migrate(&conn).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stickers_crud_and_random() {
        let dir = std::env::temp_dir().join(format!("yuwo-sticker-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        assert_eq!(repo.sticker_count(), 0);
        assert!(repo.sticker_random().is_none());
        assert!(repo.sticker_insert("a".repeat(64).as_str(), "png", 100, "c2c:U1", "U1", 111));
        // 冲突 → false
        assert!(!repo.sticker_insert("a".repeat(64).as_str(), "png", 100, "c2c:U1", "U1", 112));
        repo.sticker_insert("b".repeat(64).as_str(), "gif", 200, "group:G1", "U2", 222);
        assert_eq!(repo.sticker_count(), 2);
        let (total, list) = repo.sticker_list(1, 0);
        assert_eq!(total, 2);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].content_hash, "b".repeat(64)); // 新在前
        assert!(repo.sticker_get("a".repeat(64).as_str()).is_some());
        assert!(repo.sticker_get("c".repeat(64).as_str()).is_none());
        // 随机必为库中之一
        let r = repo.sticker_random().unwrap();
        assert!(r.content_hash == "a".repeat(64) || r.content_hash == "b".repeat(64));
        assert!(repo.sticker_delete("a".repeat(64).as_str()));
        assert!(!repo.sticker_delete("a".repeat(64).as_str()));
        assert_eq!(repo.sticker_count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v2_creates_stickers() {
        let dir = std::env::temp_dir().join(format!("yuwo-mig2-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let conn = open(dir.to_str().unwrap()).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn config_repo_roundtrip_and_prefix() {
        let dir = std::env::temp_dir().join(format!("yuwo-repo-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        assert_eq!(repo.get("owner_openid"), None);
        repo.set("owner_openid", "ABC").unwrap();
        repo.set("master_enabled", "true").unwrap();
        assert_eq!(repo.get("owner_openid").as_deref(), Some("ABC"));
        assert_eq!(repo.get("master_enabled").as_deref(), Some("true"));
        // 覆盖写
        repo.set("owner_openid", "DEF").unwrap();
        assert_eq!(repo.get("owner_openid").as_deref(), Some("DEF"));
        // kv 原生读取应带 cfg. 前缀
        let conn = open(dir.to_str().unwrap()).unwrap();
        assert_eq!(kv_get(&conn, "cfg.owner_openid").unwrap().as_deref(), Some("DEF"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
