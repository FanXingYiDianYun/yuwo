//! SQLite 存储：连接管理（WAL）+ user_version 版本化 schema。
//!
//! 本轮仅建 kv 占位表；后续轮在此扩展会话/记忆等表。

use rusqlite::Connection;
use std::path::Path;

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
    Ok(())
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
        assert_eq!(v, 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
