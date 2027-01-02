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
    if version < 3 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS memories (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 content TEXT NOT NULL,
                 chat_id TEXT NOT NULL,
                 weight REAL NOT NULL DEFAULT 1.0,
                 created_at INTEGER NOT NULL,
                 last_hit_at INTEGER NOT NULL,
                 hit_count INTEGER NOT NULL DEFAULT 0
             );
             PRAGMA user_version = 3;
             COMMIT;",
        )?;
    }
    if version < 4 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS proactive_log (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 chat_id TEXT NOT NULL,
                 content TEXT NOT NULL,
                 status TEXT NOT NULL,
                 sent_at INTEGER NOT NULL
             );
             PRAGMA user_version = 4;
             COMMIT;",
        )?;
    }
    if version < 5 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS person_memories (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 user_openid TEXT NOT NULL,
                 content TEXT NOT NULL,
                 weight REAL NOT NULL DEFAULT 1.0,
                 created_at INTEGER NOT NULL,
                 last_hit_at INTEGER NOT NULL,
                 hit_count INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_person_user ON person_memories(user_openid);
             PRAGMA user_version = 5;
             COMMIT;",
        )?;
    }
    if version < 6 {
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS keyword_rules (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 chat_id TEXT NOT NULL DEFAULT '',
                 pattern TEXT NOT NULL,
                 reply TEXT NOT NULL,
                 enabled INTEGER NOT NULL DEFAULT 1,
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS violation_log (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 chat_id TEXT NOT NULL,
                 sender TEXT NOT NULL,
                 matched TEXT NOT NULL,
                 action TEXT NOT NULL,
                 acted_at INTEGER NOT NULL
             );
             PRAGMA user_version = 6;
             COMMIT;",
        )?;
    }
    if version < 7 {
        // T 轮：表情描述（vision 生成；目录注入与 [[表情:N]] 标记用）
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE stickers ADD COLUMN description TEXT NOT NULL DEFAULT '';
             PRAGMA user_version = 7;
             COMMIT;",
        )?;
    }
    if version < 8 {
        // U 轮：打标持久队列（后台 worker 串行消费；running 行启动时复位 pending = 崩溃恢复）
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS label_queue(
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 hash TEXT NOT NULL,
                 status TEXT NOT NULL DEFAULT 'pending',
                 attempts INTEGER NOT NULL DEFAULT 0,
                 error TEXT NOT NULL DEFAULT '',
                 created_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_label_queue_status ON label_queue(status, id);
             PRAGMA user_version = 8;
             COMMIT;",
        )?;
    }
    if version < 9 {
        // Y 轮：工具总线——bash 安全壳白名单 + 工具审计日志
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS bush_allowlist(
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 tokens TEXT NOT NULL,
                 note TEXT NOT NULL DEFAULT '',
                 created_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS tool_log(
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 chat_id TEXT NOT NULL,
                 sender TEXT NOT NULL,
                 tool TEXT NOT NULL,
                 target TEXT NOT NULL DEFAULT '',
                 allowed INTEGER NOT NULL,
                 exit_code INTEGER,
                 output TEXT NOT NULL DEFAULT '',
                 created_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_tool_log_created ON tool_log(created_at, id);
             PRAGMA user_version = 9;
             COMMIT;",
        )?;
    }
    if version < 10 {
        // AA 轮：记忆做梦（dream_log 梦日志；memories 表结构不变，整理经既有读写方法）
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS dream_log(
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 chat_id TEXT NOT NULL,
                 status TEXT NOT NULL,
                 kept INTEGER NOT NULL DEFAULT 0,
                 merged INTEGER NOT NULL DEFAULT 0,
                 dropped INTEGER NOT NULL DEFAULT 0,
                 detail TEXT NOT NULL DEFAULT '',
                 created_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_dream_created ON dream_log(created_at, id);
             PRAGMA user_version = 10;
             COMMIT;",
        )?;
    }
    if version < 11 {
        // UI-1 轮：Token 记账（v11）
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS token_usage(
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 ts INTEGER NOT NULL,
                 chat_id TEXT NOT NULL DEFAULT '',
                 caller TEXT NOT NULL,
                 model TEXT NOT NULL DEFAULT '',
                 prompt_tokens INTEGER NOT NULL DEFAULT 0,
                 completion_tokens INTEGER NOT NULL DEFAULT 0,
                 no_usage INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_token_ts ON token_usage(ts);
             PRAGMA user_version = 11;
             COMMIT;",
        )?;
    }
    if version < 12 {
        // UI3n B3：sudo 提权审计——tool_log 增加 mode 列（whitelist/sudo，默认 whitelist 兼容旧库）
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE tool_log ADD COLUMN mode TEXT NOT NULL DEFAULT 'whitelist';
             PRAGMA user_version = 12;
             COMMIT;",
        )?;
    }
    if version < 13 {
        // UI3q B5（§11.2）：B 站写操作（点赞/评论）审计表——限额判定与停写状态查询共用此表
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE IF NOT EXISTS bili_write_log(
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 ts INTEGER NOT NULL,
                 action TEXT NOT NULL,
                 bvid TEXT NOT NULL DEFAULT '',
                 uid TEXT NOT NULL DEFAULT '',
                 chat_id TEXT NOT NULL DEFAULT '',
                 status TEXT NOT NULL,
                 error TEXT NOT NULL DEFAULT ''
             );
             CREATE INDEX IF NOT EXISTS idx_bili_write_ts ON bili_write_log(ts);
             PRAGMA user_version = 13;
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
    /// T 轮：表情描述（vision 生成；空串 = 未标注）。
    pub description: String,
}

/// U 轮：打标任务（pop_next 出队形态）。
#[derive(Debug, Clone)]
pub struct LabelTask {
    pub id: i64,
    pub hash: String,
    pub attempts: i64,
}

/// U 轮：打标队列行（面板列表）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct LabelTaskRow {
    pub id: i64,
    pub hash: String,
    pub status: String,
    pub attempts: i64,
    pub error: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// UI3r G1 §1.5：表情扩展名（LEFT JOIN stickers；无元数据行 = None，前端 GIF 徽标用）。
    pub ext: Option<String>,
}

/// Y 轮：bash 白名单条目（面板列表；tokens = 空格分词的完整命令，逐字匹配对象）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct BushRule {
    pub id: i64,
    pub tokens: String,
    pub note: String,
    pub created_at: i64,
}

/// Y 轮：工具审计日志行（面板列表；exit_code 仅 bash 有值，Order 工具为 None；
/// UI3n B3：mode = whitelist（白名单逐字匹配）/ sudo（提权执行）；旧库 DEFAULT 'whitelist'）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ToolLogRow {
    pub id: i64,
    pub chat_id: String,
    pub sender: String,
    pub tool: String,
    pub target: String,
    pub allowed: bool,
    pub exit_code: Option<i32>,
    pub output: String,
    pub created_at: i64,
    pub mode: String,
}

/// UI3q B5：B 站写操作审计行。
#[derive(Debug, Clone, serde::Serialize)]
pub struct BiliWriteRow {
    pub id: i64,
    pub ts: i64,
    pub action: String,
    pub bvid: String,
    pub uid: String,
    pub chat_id: String,
    pub status: String,
    pub error: String,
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
            "SELECT content_hash, ext, bytes, chat_id, sender, first_seen, use_count, description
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
                description: r.get(7)?,
            })
        });
        let items = rows.map(|rows| rows.flatten().collect()).unwrap_or_default();
        (total, items)
    }

    /// 单个查询。
    pub fn sticker_get(&self, hash: &str) -> Option<StickerMeta> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT content_hash, ext, bytes, chat_id, sender, first_seen, use_count, description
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
                    description: r.get(7)?,
                })
            },
        )
        .ok()
    }

    /// 写入表情描述（vision 生成；空串 = 清空）。返回是否更新到行。
    pub fn sticker_set_description(&self, hash: &str, desc: &str) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute(
            "UPDATE stickers SET description = ?2 WHERE content_hash = ?1",
            [hash, desc],
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    /// 表情目录（仅已标注：description != ''；按 use_count 降序、first_seen 降序；limit 上限）。
    /// 返回 (hash, description)。
    pub fn sticker_catalog(&self, limit: usize) -> Vec<(String, String)> {
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let mut stmt = match conn.prepare(
            "SELECT content_hash, description FROM stickers
             WHERE description != ''
             ORDER BY use_count DESC, first_seen DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = stmt.query_map([limit.to_string()], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// 删除；返回是否删除了行。
    pub fn sticker_delete(&self, hash: &str) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute("DELETE FROM stickers WHERE content_hash = ?1", [hash])
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    // ---------- U 轮：打标持久队列 ----------

    /// 入队：同 hash 存在 pending/running 行 → false（去重）；否则插 pending 行。
    pub fn label_enqueue(&self, hash: &str, now: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM label_queue WHERE hash = ?1 AND status IN ('pending','running')",
                [hash],
                |r| r.get(0),
            )
            .unwrap_or(1);
        if exists > 0 {
            return false;
        }
        conn.execute(
            "INSERT INTO label_queue(hash, status, attempts, error, created_at, updated_at)
             VALUES(?1, 'pending', 0, '', ?2, ?2)",
            [hash, &now.to_string()],
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    /// 批量入队，返回 (queued, skipped)。
    pub fn label_enqueue_many(&self, hashes: &[String], now: i64) -> (usize, usize) {
        let mut queued = 0usize;
        let mut skipped = 0usize;
        for h in hashes {
            if self.label_enqueue(h, now) {
                queued += 1;
            } else {
                skipped += 1;
            }
        }
        (queued, skipped)
    }

    /// 最旧 pending → 原子置 running 并返回（单 worker 无竞争，单事务保证语义）。
    pub fn label_pop_next(&self, now: i64) -> Option<LabelTask> {
        let Ok(conn) = self.conn.lock() else { return None };
        let task = conn
            .query_row(
                "SELECT id, hash, attempts FROM label_queue WHERE status = 'pending' ORDER BY id ASC LIMIT 1",
                [],
                |r| Ok(LabelTask { id: r.get(0)?, hash: r.get(1)?, attempts: r.get(2)? }),
            )
            .ok()?;
        let updated = conn
            .execute(
                "UPDATE label_queue SET status = 'running', updated_at = ?2 WHERE id = ?1 AND status = 'pending'",
                [task.id.to_string().as_str(), &now.to_string()],
            )
            .map(|n| n > 0)
            .unwrap_or(false);
        updated.then_some(task)
    }

    /// 完成（done；error 保留——done 行可能带「429 退避中」等重试痕迹）。
    pub fn label_finish(&self, id: i64, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "UPDATE label_queue SET status = 'done', updated_at = ?2 WHERE id = ?1",
            [id.to_string().as_str(), now.to_string().as_str()],
        );
    }

    /// 失败终态（attempts 不动——尝试计数只由退避重试路径增长；error 截断 200）。
    pub fn label_fail(&self, id: i64, error: &str, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let err: String = error.chars().take(200).collect();
        let _ = conn.execute(
            "UPDATE label_queue SET status = 'failed', error = ?2, updated_at = ?3 WHERE id = ?1",
            [id.to_string().as_str(), err.as_str(), now.to_string().as_str()],
        );
    }

    /// GIF 动图跳过终态（§2：不耗配额、不计失败）：该 hash 的 pending 行 → status='skipped' + 逐字原因文案（截断 200）。
    /// worker 永不取 skipped 行（label_pop_next 只认 pending）；幂等（已 skipped 行再调 = 原样改写）。
    pub fn label_skip(&self, hash: &str, reason: &str, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let msg: String = reason.chars().take(200).collect();
        let _ = conn.execute(
            "UPDATE label_queue SET status = 'skipped', error = ?2, updated_at = ?3
             WHERE hash = ?1 AND status = 'pending'",
            [hash, msg.as_str(), now.to_string().as_str()],
        );
    }

    /// worker 兜底版跳过（按行 id）：出队后行已 running，hash 版只认 pending 改不动，故按 id 置 skipped。
    /// 仅用于 worker 对 gif 行的兜底终态化（§2）。
    pub fn label_skip_id(&self, id: i64, reason: &str, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let msg: String = reason.chars().take(200).collect();
        let _ = conn.execute(
            "UPDATE label_queue SET status = 'skipped', error = ?2, updated_at = ?3 WHERE id = ?1",
            [id.to_string().as_str(), msg.as_str(), now.to_string().as_str()],
        );
    }

    /// 该 hash 是否已有 skipped 终态行（§2 gif 幂等判定：label_enqueue 的去重只看 pending/running，
    /// gif 置 skipped 后重入队会另插一行，需据此显式挡）。
    pub fn label_row_skipped(&self, hash: &str) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.query_row(
            "SELECT COUNT(*) FROM label_queue WHERE hash = ?1 AND status = 'skipped'",
            [hash],
            |r| r.get::<_, i64>(0),
        )
        .map(|c| c > 0)
        .unwrap_or(false)
    }

    /// 退避重入队（status 回 pending + attempts+1 + error 记录）。
    pub fn label_requeue(&self, id: i64, error: &str, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let msg: String = error.chars().take(200).collect();
        let _ = conn.execute(
            "UPDATE label_queue SET status = 'pending', attempts = attempts + 1, error = ?2, updated_at = ?3 WHERE id = ?1",
            [id.to_string().as_str(), msg.as_str(), now.to_string().as_str()],
        );
    }

    /// 启动复位：全部 running → pending（error 追加「服务重启复位」）。
    /// V-a3：追加后统一截断 200 字符（SQLite substr 对 TEXT 按字符计，等价 error.chars().take(200)），
    /// 防同一行经历多次重启后 "；服务重启复位" 反复累积无限增长。
    pub fn label_reset_running(&self, now: i64) -> usize {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.execute(
            "UPDATE label_queue SET status = 'pending',
                 error = substr(error || '；服务重启复位', 1, 200), updated_at = ?1
             WHERE status = 'running'",
            [now.to_string().as_str()],
        )
        .unwrap_or(0)
    }

    /// 队列计数 (pending, running, failed, done, skipped)。skipped = GIF 动图终态（§2，不计失败）。
    pub fn label_stats(&self) -> (i64, i64, i64, i64, i64) {
        let Ok(conn) = self.conn.lock() else { return (0, 0, 0, 0, 0) };
        let (mut p, mut r, mut f, mut d, mut sk) = (0i64, 0i64, 0i64, 0i64, 0i64);
        if let Ok(mut stmt) = conn.prepare("SELECT status, COUNT(*) FROM label_queue GROUP BY status")
            && let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
        {
            for (s, n) in rows.flatten() {
                match s.as_str() {
                    "pending" => p = n,
                    "running" => r = n,
                    "failed" => f = n,
                    "done" => d = n,
                    "skipped" => sk = n,
                    _ => {}
                }
            }
        }
        (p, r, f, d, sk)
    }

    /// 最近队列行（updated_at DESC）。
    pub fn label_list_recent(&self, limit: usize) -> Vec<LabelTaskRow> {
        let Ok(conn) = self.conn.lock() else { return vec![] };
        let mut stmt = match conn.prepare(
            "SELECT q.id, q.hash, q.status, q.attempts, q.error, q.created_at, q.updated_at,
                    s.ext
             FROM label_queue q
             LEFT JOIN stickers s ON s.content_hash = q.hash
             ORDER BY q.updated_at DESC, q.id DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return vec![],
        };
        let rows = stmt.query_map([limit.to_string()], |r| {
            Ok(LabelTaskRow {
                id: r.get(0)?,
                hash: r.get(1)?,
                status: r.get(2)?,
                attempts: r.get(3)?,
                error: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
                ext: r.get(7).ok().flatten(),
            })
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// 全部 failed → pending（attempts 归 0、error 清空）。返回重排数量。
    pub fn label_requeue_failed(&self, now: i64) -> usize {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.execute(
            "UPDATE label_queue SET status = 'pending', attempts = 0, error = '', updated_at = ?1
             WHERE status = 'failed'",
            [now.to_string().as_str()],
        )
        .unwrap_or(0)
    }

    /// 删除队列行（仅 pending/failed；running/done 返回 false）。
    pub fn label_delete(&self, id: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute(
            "DELETE FROM label_queue WHERE id = ?1 AND status IN ('pending','failed')",
            [id.to_string().as_str()],
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    // ---------- Y 轮：工具总线（bash 白名单 + 工具审计日志） ----------

    /// 插入 bash 白名单条目；返回新行 id。
    pub fn bush_add(&self, tokens: &str, note: &str, now: i64) -> i64 {
        let Ok(conn) = self.conn.lock() else { return -1 };
        match conn.execute(
            "INSERT INTO bush_allowlist(tokens, note, created_at) VALUES(?1, ?2, ?3)",
            [tokens, note, now.to_string().as_str()],
        ) {
            Ok(_) => conn.last_insert_rowid(),
            Err(_) => -1,
        }
    }

    /// 白名单全部条目（id 升序；面板展示与执行侧逐字匹配源）。
    pub fn bush_list(&self) -> Vec<BushRule> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let mut stmt = match conn.prepare("SELECT id, tokens, note, created_at FROM bush_allowlist ORDER BY id ASC") {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([], |r| {
            Ok(BushRule {
                id: r.get(0)?,
                tokens: r.get(1)?,
                note: r.get(2)?,
                created_at: r.get(3)?,
            })
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// 删除白名单条目；存在则 true。
    pub fn bush_delete(&self, id: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute("DELETE FROM bush_allowlist WHERE id = ?1", [id.to_string().as_str()])
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// 白名单 tokens 列表（执行侧逐字匹配用）。
    pub fn bush_all(&self) -> Vec<String> {
        self.bush_list().into_iter().map(|r| r.tokens).collect()
    }

    /// 写入一条工具审计日志（allowed=1 放行执行；exit_code 仅 bash 有值，Order 传 None）。
    #[allow(clippy::too_many_arguments)]
    pub fn tool_insert(
        &self,
        chat_id: &str,
        sender: &str,
        tool: &str,
        target: &str,
        allowed: bool,
        exit_code: Option<i32>,
        output: &str,
        now: i64,
    ) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "INSERT INTO tool_log(chat_id, sender, tool, target, allowed, exit_code, output, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                chat_id,
                sender,
                tool,
                target,
                if allowed { 1i64 } else { 0 },
                exit_code.map(|c| c as i64),
                output,
                now,
            ],
        );
    }

    /// UI3n B3：sudo 提权执行专用审计写入（mode=sudo；其余字段语义同 tool_insert）。
    #[allow(clippy::too_many_arguments)]
    pub fn tool_insert_sudo(
        &self,
        chat_id: &str,
        sender: &str,
        tool: &str,
        target: &str,
        allowed: bool,
        exit_code: Option<i32>,
        output: &str,
        now: i64,
    ) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "INSERT INTO tool_log(chat_id, sender, tool, target, allowed, exit_code, output, created_at, mode)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'sudo')",
            rusqlite::params![
                chat_id,
                sender,
                tool,
                target,
                if allowed { 1i64 } else { 0 },
                exit_code.map(|c| c as i64),
                output,
                now,
            ],
        );
    }

    /// 最近工具审计日志（created_at 倒序，同刻 id 倒序；面板列表；含 mode 列）。
    pub fn tool_list_recent(&self, limit: usize) -> Vec<ToolLogRow> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let mut stmt = match conn.prepare(
            "SELECT id, chat_id, sender, tool, target, allowed, exit_code, output, created_at,
                    COALESCE(mode, 'whitelist')
             FROM tool_log ORDER BY created_at DESC, id DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([limit.to_string()], |r| {
            Ok(ToolLogRow {
                id: r.get(0)?,
                chat_id: r.get(1)?,
                sender: r.get(2)?,
                tool: r.get(3)?,
                target: r.get(4)?,
                allowed: r.get::<_, i64>(5)? == 1,
                exit_code: r.get::<_, Option<i64>>(6)?.map(|v| v as i32),
                output: r.get(7)?,
                created_at: r.get(8)?,
                mode: r.get(9)?,
            })
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
    }

    /// UI3q B5（§11.2）：B 站写操作审计记录（status = ok/limited/failed）。
    #[allow(clippy::too_many_arguments)]
    pub fn bili_write_insert(&self, ts: i64, action: &str, bvid: &str, uid: &str, chat_id: &str, status: &str, error: &str) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "INSERT INTO bili_write_log (ts, action, bvid, uid, chat_id, status, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![ts, action, bvid, uid, chat_id, status, error],
        );
    }

    /// UI3q B5（§11.2）：当日 0 点起按 action 计数（限额判定：评论 ≤3 / 点赞 ≤10）。
    pub fn bili_write_today_count(&self, action: &str, since_ts: i64) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row(
            "SELECT COUNT(*) FROM bili_write_log WHERE action = ?1 AND ts >= ?2 AND status = 'ok'",
            rusqlite::params![action, since_ts],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }

    /// UI3q B5（§11.2）：最近一条写操作时刻（写间隔 ≥30min 判定；无记录 → 0）。
    pub fn bili_write_last_ts(&self) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row(
            "SELECT MAX(ts) FROM bili_write_log WHERE status = 'ok'",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }

    /// UI3q B5：审计列表（面板/端点，新在前）。
    pub fn bili_write_recent(&self, limit: usize) -> Vec<BiliWriteRow> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let mut stmt = match conn.prepare(
            "SELECT id, ts, action, bvid, uid, chat_id, status, error FROM bili_write_log
             ORDER BY ts DESC, id DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([limit.to_string()], |r| {
            Ok(BiliWriteRow {
                id: r.get(0)?,
                ts: r.get(1)?,
                action: r.get(2)?,
                bvid: r.get(3)?,
                uid: r.get(4)?,
                chat_id: r.get(5)?,
                status: r.get(6)?,
                error: r.get(7)?,
            })
        });
        rows.map(|rows| rows.flatten().collect()).unwrap_or_default()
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
            "SELECT content_hash, ext, bytes, chat_id, sender, first_seen, use_count, description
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
                    description: r.get(7)?,
                })
            },
        )
        .ok()
    }
}

/// 记忆容量上限（生产；测试可传小 cap）。
pub const MEMORY_CAP: usize = 3000;

/// 主动消息月度配额（官方硬限制：每会话每自然月 4 条）。
pub const PROACTIVE_MONTH_LIMIT: i64 = 4;

/// 人物记忆每用户容量上限。
pub const PERSON_PER_USER_CAP: usize = 50;

/// 关键词规则。
#[derive(Debug, Clone, serde::Serialize)]
pub struct KeywordRule {
    pub id: i64,
    pub chat_id: String,
    pub pattern: String,
    pub reply: String,
    pub enabled: bool,
    pub created_at: i64,
}

/// 违规处置记录。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ViolationEntry {
    pub id: i64,
    pub chat_id: String,
    pub sender: String,
    pub matched: String,
    pub action: String,
    pub acted_at: i64,
}

/// 人物记忆条目（按 user_openid 作用域，跨会话跟随用户）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonItem {
    pub id: i64,
    pub user_openid: String,
    pub content: String,
    pub weight: f64,
    pub created_at: i64,
    pub last_hit_at: i64,
    pub hit_count: i64,
}

/// 主动消息发送记录。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ProactiveEntry {
    pub id: i64,
    pub chat_id: String,
    pub content: String,
    pub status: String,
    pub sent_at: i64,
}

/// 记忆条目。
#[derive(Debug, Clone, serde::Serialize)]
pub struct MemoryItem {
    pub id: i64,
    pub content: String,
    pub chat_id: String,
    pub weight: f64,
    pub created_at: i64,
    pub last_hit_at: i64,
    pub hit_count: i64,
}

/// 做梦（记忆整理）日志行（AA 轮）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct DreamLogRow {
    pub id: i64,
    pub chat_id: String,
    pub status: String,
    pub kept: i64,
    pub merged: i64,
    pub dropped: i64,
    pub detail: String,
    pub created_at: i64,
}

/// UI-1 轮：Token 记账行（按日聚合）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TokenDayRow {
    pub date: String,
    pub prompt: i64,
    pub completion: i64,
    pub calls: i64,
    pub no_usage_calls: i64,
}

/// UI-1 轮：Token 记账行（调用方聚合）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TokenCallerRow {
    pub caller: String,
    pub prompt: i64,
    pub completion: i64,
    pub calls: i64,
}

/// UI-1 轮：Token 总计。
#[derive(Debug, Clone, serde::Serialize, Default)]
pub struct TokenTotalRow {
    pub prompt: i64,
    pub completion: i64,
    pub calls: i64,
}

/// UI-1 轮：Token 原始行（recent）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TokenUsageRow {
    pub id: i64,
    pub ts: i64,
    pub chat_id: String,
    pub caller: String,
    pub model: String,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub no_usage: bool,
}

/// ui-1：unix 秒 → 本地日 "YYYY-MM-DD"（chrono Local，与 chatlog 同口径）。
pub fn cn_date(ts: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// LIKE 查询转义：% _ \。
pub fn escape_like(q: &str) -> String {
    q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

impl ConfigRepo {
    /// 容量淘汰（锁内执行；调用方需已持有 conn）：按 score = weight/(1+距 last_hit 天数)
    /// 反复删除最低者直至总数 ≤ cap。返回是否全程成功。
    fn memory_evict(conn: &Connection, now: i64, cap: usize) -> bool {
        loop {
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))
                .unwrap_or(0);
            if count <= cap as i64 {
                return true;
            }
            let overflow = (count - cap as i64) as usize;
            let take = (overflow * 2).to_string();
            let mut stmt = match conn.prepare(
                "SELECT id, weight, last_hit_at FROM memories ORDER BY last_hit_at ASC LIMIT ?1",
            ) {
                Ok(s) => s,
                Err(_) => return false,
            };
            let candidates: Vec<(i64, f64, i64)> = stmt
                .query_map([&take], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map(|rows| rows.flatten().collect::<Vec<_>>())
                .unwrap_or_default();
            drop(stmt);
            if candidates.is_empty() {
                return false;
            }
            let mut scored: Vec<(f64, i64)> = candidates
                .into_iter()
                .map(|(id, weight, last_hit)| {
                    let days = (now - last_hit).max(0) as f64 / 86400.0;
                    (weight / (1.0 + days), id)
                })
                .collect();
            scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let victims = scored.into_iter().take(overflow).map(|(_, id)| id).collect::<Vec<_>>();
            for vid in victims {
                if conn.execute("DELETE FROM memories WHERE id = ?1", [vid]).is_err() {
                    return false;
                }
            }
        }
    }

    /// 插入记忆（同 chat 同 content 精确匹配存在 → false）。
    /// 插入后 count > cap → 按 score = weight/(1+距 last_hit 天数) 反复淘汰最低者直至 ≤ cap。
    pub fn memory_insert(
        &self,
        content: &str,
        chat_id: &str,
        weight: f64,
        now: i64,
        cap: usize,
    ) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM memories WHERE chat_id = ?1 AND content = ?2",
                [chat_id, content],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)
            .unwrap_or(false);
        if exists {
            return false;
        }
        if conn
            .execute(
                "INSERT INTO memories(content, chat_id, weight, created_at, last_hit_at, hit_count)
                 VALUES(?1, ?2, ?3, ?4, ?4, 0)",
                [content, chat_id, &weight.to_string(), &now.to_string()],
            )
            .is_err()
        {
            return false;
        }
        ConfigRepo::memory_evict(&conn, now, cap)
    }

    /// 搜索/分页（q 非空 → content LIKE；chat_id Some → 过滤；新在前）。
    pub fn memory_search(
        &self,
        chat_id: Option<&str>,
        q: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> (i64, Vec<MemoryItem>) {
        let Ok(conn) = self.conn.lock() else { return (0, vec![]) };
        let mut where_clauses: Vec<String> = Vec::new();
        let mut params: Vec<String> = Vec::new();
        if let Some(chat) = chat_id {
            where_clauses.push("chat_id = ?".into());
            params.push(chat.to_string());
        }
        if let Some(q) = q.filter(|s| !s.is_empty()) {
            where_clauses.push("content LIKE '%' || ? || '%' ESCAPE '\\'".into());
            params.push(escape_like(q));
        }
        let where_sql = if where_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_clauses.join(" AND "))
        };
        let total: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM memories {where_sql}"),
                rusqlite::params_from_iter(params.iter()),
                |r| r.get(0),
            )
            .unwrap_or(0);
        let mut stmt = match conn.prepare(&format!(
            "SELECT id, content, chat_id, weight, created_at, last_hit_at, hit_count
             FROM memories {where_sql} ORDER BY last_hit_at DESC LIMIT ? OFFSET ?"
        )) {
            Ok(s) => s,
            Err(_) => return (total, vec![]),
        };
        params.push(limit.to_string());
        params.push(offset.to_string());
        let items = stmt
            .query_map(rusqlite::params_from_iter(params.iter()), |r| {
                Ok(MemoryItem {
                    id: r.get(0)?,
                    content: r.get(1)?,
                    chat_id: r.get(2)?,
                    weight: r.get(3)?,
                    created_at: r.get(4)?,
                    last_hit_at: r.get(5)?,
                    hit_count: r.get(6)?,
                })
            })
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default();
        (total, items)
    }

    /// 删除；返回是否删除了行。
    pub fn memory_delete(&self, id: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute("DELETE FROM memories WHERE id = ?1", [id])
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// UI-3f §4.1：改回记忆 content（仅 content 一列；weight/chat_id/created_at/last_hit_at/hit_count 不动；
    /// content 传清洗后的终值，去重与清洗在 web 层负责）。返回是否更新了行。
    pub fn memory_update_content(&self, id: i64, content: &str) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute(
            "UPDATE memories SET content = ?1 WHERE id = ?2",
            [content.to_string(), id.to_string()],
        )
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// 总数。
    pub fn memory_count(&self) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// 命中数与 last_hit 更新（循环调用即可）。
    pub fn memory_bump_hits(&self, ids: &[i64], now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        for id in ids {
            let _ = conn.execute(
                "UPDATE memories SET hit_count = hit_count + 1, last_hit_at = ?1 WHERE id = ?2",
                [now.to_string(), id.to_string()],
            );
        }
    }

    /// AA 轮做梦：某会话全部记忆行（id/content/created_at，created_at DESC cap 50）。
    pub fn memory_all_ids_by_chat(&self, chat_id: &str, cap: usize) -> Vec<(i64, String, i64)> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let take = cap.to_string();
        let mut stmt = match conn.prepare(
            "SELECT id, content, created_at FROM memories WHERE chat_id = ?1 ORDER BY created_at DESC LIMIT ?2",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([chat_id, &take], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// AA 轮做梦：记忆表出现过的全部会话作用域（'' 空串排除）。
    pub fn memory_distinct_chats(&self) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let mut stmt = match conn.prepare(
            "SELECT DISTINCT chat_id FROM memories WHERE chat_id <> '' ORDER BY chat_id",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| r.get(0))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// AA 轮做梦：全表导出（备份用；[{id,content,chat_id,weight,created_at,last_hit_at,hit_count}]）。
    pub fn memory_dump_all(&self) -> Vec<MemoryItem> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let mut stmt = match conn.prepare(
            "SELECT id, content, chat_id, weight, created_at, last_hit_at, hit_count FROM memories ORDER BY id",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([], |r| {
            Ok(MemoryItem {
                id: r.get(0)?,
                content: r.get(1)?,
                chat_id: r.get(2)?,
                weight: r.get(3)?,
                created_at: r.get(4)?,
                last_hit_at: r.get(5)?,
                hit_count: r.get(6)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// AA 轮做梦：按 id 批量删除（事务；全成功才提交）。
    pub fn memory_delete_many(&self, ids: &[i64]) -> bool {
        if ids.is_empty() {
            return true;
        }
        let Ok(conn) = self.conn.lock() else { return false };
        if conn.execute("BEGIN", []).is_err() {
            return false;
        }
        let mut all_ok = true;
        for id in ids {
            let n = conn.execute("DELETE FROM memories WHERE id = ?1", [id.to_string()]);
            if n.is_err() || n.unwrap() == 0 {
                all_ok = false;
            }
        }
        if all_ok {
            conn.execute("COMMIT", []).ok();
        } else {
            conn.execute("ROLLBACK", []).ok();
        }
        all_ok
    }

    /// AA 轮做梦：合并行插入（保留最旧 created_at 与最新 last_hit_at；容量淘汰与
    /// memory_insert 同规则，now 取 last_hit_at 供 score 计算；hit_count 归零重记）。
    pub fn memory_insert_keep_time(
        &self,
        content: &str,
        chat_id: &str,
        weight: f64,
        created_at: i64,
        last_hit_at: i64,
        cap: usize,
    ) -> Option<i64> {
        let Ok(conn) = self.conn.lock() else { return None };
        if conn
            .execute(
                "INSERT INTO memories(content, chat_id, weight, created_at, last_hit_at, hit_count)
                 VALUES(?1, ?2, ?3, ?4, ?5, 0)",
                [
                    content,
                    chat_id,
                    &weight.to_string(),
                    &created_at.to_string(),
                    &last_hit_at.to_string(),
                ],
            )
            .is_err()
        {
            return None;
        }
        let new_id = conn.last_insert_rowid();
        ConfigRepo::memory_evict(&conn, last_hit_at, cap).then_some(new_id)
    }

    /// AA 轮做梦：按 id 取整行（合并行需源行 weight/last_hit_at；缺失 id 静默跳过）。
    pub fn memory_rows_by_ids(&self, ids: &[i64]) -> Vec<MemoryItem> {
        if ids.is_empty() {
            return Vec::new();
        }
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let sql = format!(
            "SELECT id, content, chat_id, weight, created_at, last_hit_at, hit_count
             FROM memories WHERE id IN ({})",
            (0..ids.len()).map(|_| "?".to_string()).collect::<Vec<_>>().join(",")
        );
        let params: Vec<Box<dyn rusqlite::types::ToSql>> =
            ids.iter().map(|id| Box::new(*id) as Box<dyn rusqlite::types::ToSql>).collect();
        let mut stmt = match conn.prepare(&sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map(rusqlite::params_from_iter(&params), |r| {
            Ok(MemoryItem {
                id: r.get(0)?,
                content: r.get(1)?,
                chat_id: r.get(2)?,
                weight: r.get(3)?,
                created_at: r.get(4)?,
                last_hit_at: r.get(5)?,
                hit_count: r.get(6)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// AA 轮做梦：梦日志写入（detail 由调用方截 300）。
    #[allow(clippy::too_many_arguments)]
    pub fn dream_insert(&self, chat_id: &str, status: &str, kept: i64, merged: i64, dropped: i64, detail: &str, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "INSERT INTO dream_log(chat_id, status, kept, merged, dropped, detail, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![chat_id, status, kept, merged, dropped, detail, now],
        );
    }

    /// AA 轮做梦：梦日志最近 N 条（新在前）。
    pub fn dream_list_recent(&self, limit: i64) -> Vec<DreamLogRow> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let n = limit.to_string();
        let mut stmt = match conn.prepare(
            "SELECT id, chat_id, status, kept, merged, dropped, detail, created_at
             FROM dream_log ORDER BY created_at DESC, id DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([&n], |r| {
            Ok(DreamLogRow {
                id: r.get(0)?,
                chat_id: r.get(1)?,
                status: r.get(2)?,
                kept: r.get(3)?,
                merged: r.get(4)?,
                dropped: r.get(5)?,
                detail: r.get(6)?,
                created_at: r.get(7)?,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// AA 轮做梦：梦日志总行数（面板轮次 diff 统计用）。
    pub fn dream_count(&self) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row("SELECT COUNT(*) FROM dream_log", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// AA 轮做梦：当日（UTC 自然日；宿主机 UTC8+ 时对应本地 08:00 界）已成功整理组数
    /// （status=done），供 LLM 调用突刺保护。粗粒度突刺保护闸门，不作为业务日界。
    pub fn dream_count_today(&self, now: i64) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        let day_start = now - now % 86400;
        let day_end = day_start + 86400;
        conn.query_row(
            "SELECT COUNT(*) FROM dream_log
             WHERE created_at >= ?1 AND created_at < ?2 AND status = 'done'",
            rusqlite::params![day_start, day_end],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }

    /// UI-1 轮：Token 记账行写入（caller: main|extract|dream|sing|tool|regenerate|debug|other）。
    #[allow(clippy::too_many_arguments)]
    pub fn token_insert(
        &self,
        chat_id: &str,
        caller: &str,
        model: &str,
        prompt_tokens: i64,
        completion_tokens: i64,
        no_usage: bool,
        now: i64,
    ) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "INSERT INTO token_usage(ts, chat_id, caller, model, prompt_tokens, completion_tokens, no_usage)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![now, chat_id, caller, model, prompt_tokens, completion_tokens, no_usage as i64],
        );
    }

    /// UI-1 轮：按本地日界聚合近 days 天（UTC unix 天界与 dream 同惯例）。
    /// UI2-c2：UTC 日界（UTC8+ 宿主机对应本地 08:00 切日；仪表盘曲线跨日点在本地早 8 点）。
    pub fn token_summary(&self, now: i64, days: usize) -> (Vec<TokenDayRow>, Vec<TokenCallerRow>, TokenTotalRow) {
        let Ok(conn) = self.conn.lock() else {
            return (Vec::new(), Vec::new(), TokenTotalRow::default());
        };
        let cutoff = now - now % 86400 - (days.saturating_sub(1) as i64) * 86400;
        // 逐日填充（含无数据空日）
        let mut daily: Vec<TokenDayRow> = Vec::with_capacity(days);
        for i in 0..days {
            let ts = cutoff + (i as i64) * 86400;
            let date = crate::store::cn_date(ts);
            let (p, c, calls, nu) = conn
                .query_row(
                    "SELECT COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0),
                            COUNT(*), COALESCE(SUM(no_usage),0)
                     FROM token_usage WHERE ts >= ?1 AND ts < ?2",
                    rusqlite::params![ts, ts + 86400],
                    |r| Ok::<_, rusqlite::Error>((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, i64>(3)?,
                    )),
                )
                .unwrap_or((0, 0, 0, 0));
            daily.push(TokenDayRow { date, prompt: p, completion: c, calls, no_usage_calls: nu });
        }
        // 按调用方聚合
        let mut stmt = match conn.prepare(
            "SELECT caller, COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0), COUNT(*)
             FROM token_usage WHERE ts >= ?1 GROUP BY caller ORDER BY SUM(prompt_tokens)+SUM(completion_tokens) DESC",
        ) {
            Ok(s) => s,
            Err(_) => return (daily, Vec::new(), TokenTotalRow::default()),
        };
        let by_caller = stmt
            .query_map([cutoff], |r| {
                Ok(TokenCallerRow {
                    caller: r.get(0)?,
                    prompt: r.get(1)?,
                    completion: r.get(2)?,
                    calls: r.get(3)?,
                })
            })
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default();
        let (tp, tc, tn) = conn
            .query_row(
                "SELECT COALESCE(SUM(prompt_tokens),0), COALESCE(SUM(completion_tokens),0), COUNT(*)
                 FROM token_usage WHERE ts >= ?1",
                rusqlite::params![cutoff],
                |r| Ok::<_, rusqlite::Error>((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap_or((0, 0, 0));
        (daily, by_caller, TokenTotalRow { prompt: tp, completion: tc, calls: tn })
    }

    /// UI-1 轮：最近 N 条（新在前）。
    pub fn token_recent(&self, limit: usize) -> Vec<TokenUsageRow> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let n = limit.to_string();
        let mut stmt = match conn.prepare(
            "SELECT id, ts, chat_id, caller, model, prompt_tokens, completion_tokens, no_usage
             FROM token_usage ORDER BY ts DESC, id DESC LIMIT ?1",
        ) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        stmt.query_map([n], |r| {
            Ok(TokenUsageRow {
                id: r.get(0)?,
                ts: r.get(1)?,
                chat_id: r.get(2)?,
                caller: r.get(3)?,
                model: r.get(4)?,
                prompt_tokens: r.get(5)?,
                completion_tokens: r.get(6)?,
                no_usage: r.get::<_, i64>(7)? != 0,
            })
        })
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    /// 心情读取（无记录 → baseline, updated_at=0）。
    pub fn get_mood(&self) -> (f32, f32, i64) {
        let v = self.get("mood.valence");
        let e = self.get("mood.energy");
        let at = self.get("mood.updated_at");
        match (v, e) {
            (Some(v), Some(e)) => (
                v.parse().unwrap_or(crate::chat::mood::MOOD_BASELINE.0),
                e.parse().unwrap_or(crate::chat::mood::MOOD_BASELINE.1),
                at.and_then(|a| a.parse().ok()).unwrap_or(0),
            ),
            _ => (crate::chat::mood::MOOD_BASELINE.0, crate::chat::mood::MOOD_BASELINE.1, 0),
        }
    }

    /// 心情写入。
    pub fn set_mood(&self, valence: f32, energy: f32, now: i64) {
        let _ = self.set("mood.valence", &valence.to_string());
        let _ = self.set("mood.energy", &energy.to_string());
        let _ = self.set("mood.updated_at", &now.to_string());
    }

    /// M2：上次落库标签（滞回记忆；无记录 → None）。
    pub fn get_mood_label(&self) -> Option<String> {
        self.get("mood.label")
    }

    /// M2：写入标签（仅随 mood 写入更新；读取侧结算不写回）。
    pub fn set_mood_label(&self, label: &str) {
        let _ = self.set("mood.label", label);
    }

    /// M3：追加一条心情历史（append-only jsonl，data_dir/mood_history.jsonl）。
    /// source: extract | manual | reset。写失败仅 warn，绝不阻塞主链路。
    pub fn append_mood_history(&self, ts: i64, source: &str, valence: f32, energy: f32, label: &str) {
        use std::io::Write;
        let line = serde_json::json!({
            "ts": ts, "source": source,
            "valence": valence, "energy": energy, "label": label,
        });
        let path = self.data_dir.join("mood_history.jsonl");
        match std::fs::OpenOptions::new().append(true).create(true).open(&path) {
            Ok(mut f) => {
                if let Err(e) = writeln!(f, "{line}") {
                    tracing::warn!("mood_history 写入失败: {e}");
                }
            }
            Err(e) => tracing::warn!("mood_history 打开失败: {e}"),
        }
    }

    /// M3：读最近 limit 条心情历史（jsonl 尾行优先，返回按 ts 升序的切片）。
    /// 文件不存在 / 坏行（非 JSON）跳过。
    pub fn mood_history(&self, limit: usize) -> Vec<serde_json::Value> {
        let path = self.data_dir.join("mood_history.jsonl");
        let Ok(content) = std::fs::read_to_string(&path) else {
            return Vec::new();
        };
        let mut all: Vec<serde_json::Value> = content
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        let start = all.len().saturating_sub(limit);
        all.drain(..start);
        all
    }

    /// 供应商列表（JSON 存 kv："providers.list"）。
    pub fn providers_get(&self) -> Vec<serde_json::Value> {
        let raw = self.get("providers.list").unwrap_or_default();
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// 供应商列表写入。
    pub fn providers_set(&self, list: &[serde_json::Value]) {
        let _ = self.set("providers.list", &serde_json::to_string(list).unwrap_or_default());
    }

    /// 关键词规则：插入（chat_id 空 = 全部白名单会话），返回 id。
    pub fn keyword_insert(&self, chat_id: &str, pattern: &str, reply: &str, now: i64) -> i64 {
        let Ok(conn) = self.conn.lock() else { return -1 };
        match conn.execute(
            "INSERT INTO keyword_rules(chat_id, pattern, reply, enabled, created_at) VALUES(?1, ?2, ?3, 1, ?4)",
            [chat_id, pattern, reply, &now.to_string()],
        ) {
            Ok(_) => conn.last_insert_rowid(),
            Err(_) => -1,
        }
    }

    /// 关键词规则：列表（新在前）。
    pub fn keyword_list(&self, limit: usize, offset: usize) -> (i64, Vec<KeywordRule>) {
        let Ok(conn) = self.conn.lock() else { return (0, vec![]) };
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM keyword_rules", [], |r| r.get(0))
            .unwrap_or(0);
        let mut stmt = match conn.prepare(
            "SELECT id, chat_id, pattern, reply, enabled, created_at FROM keyword_rules
             ORDER BY id ASC LIMIT ?1 OFFSET ?2",
        ) {
            Ok(s) => s,
            Err(_) => return (total, vec![]),
        };
        let items = stmt
            .query_map([limit.to_string(), offset.to_string()], |r| {
                Ok(KeywordRule {
                    id: r.get(0)?,
                    chat_id: r.get(1)?,
                    pattern: r.get(2)?,
                    reply: r.get(3)?,
                    enabled: r.get::<_, i64>(4)? != 0,
                    created_at: r.get(5)?,
                })
            })
            .map(|rows| rows.flatten().collect::<Vec<_>>())
            .unwrap_or_default();
        (total, items)
    }

    /// 关键词规则：启停。
    pub fn keyword_set_enabled(&self, id: i64, on: bool) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute(
            "UPDATE keyword_rules SET enabled = ?1 WHERE id = ?2",
            [(if on { "1".to_string() } else { "0".to_string() }), id.to_string()],
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    /// 关键词规则：删除。
    pub fn keyword_delete(&self, id: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute("DELETE FROM keyword_rules WHERE id = ?1", [id.to_string()])
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// 违规记录：插入。
    pub fn violation_insert(&self, chat_id: &str, sender: &str, matched: &str, action: &str, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "INSERT INTO violation_log(chat_id, sender, matched, action, acted_at) VALUES(?1, ?2, ?3, ?4, ?5)",
            [chat_id, sender, matched, action, &now.to_string()],
        );
    }

    /// 违规记录：列表（新在前）。
    pub fn violation_list(&self, limit: usize, offset: usize) -> (i64, Vec<ViolationEntry>) {
        let Ok(conn) = self.conn.lock() else { return (0, vec![]) };
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM violation_log", [], |r| r.get(0))
            .unwrap_or(0);
        let mut stmt = match conn.prepare(
            "SELECT id, chat_id, sender, matched, action, acted_at FROM violation_log
             ORDER BY acted_at DESC, id DESC LIMIT ?1 OFFSET ?2",
        ) {
            Ok(s) => s,
            Err(_) => return (total, vec![]),
        };
        let items = stmt
            .query_map([limit.to_string(), offset.to_string()], |r| {
                Ok(ViolationEntry {
                    id: r.get(0)?,
                    chat_id: r.get(1)?,
                    sender: r.get(2)?,
                    matched: r.get(3)?,
                    action: r.get(4)?,
                    acted_at: r.get(5)?,
                })
            })
            .map(|rows| rows.flatten().collect::<Vec<_>>())
            .unwrap_or_default();
        (total, items)
    }

    /// 违规记录：该 sender 是否处于冷却期。
    /// 冷却期 = 禁言执行时刻起 (duration + cooldown) 秒（禁言期间本就发不出消息，
    /// 冷却从禁言结束后再计 cooldown 秒才有意义——owner 实测反馈）。
    pub fn violation_in_cooldown(&self, sender: &str, action: &str, duration_secs: i64, cooldown_secs: i64, now: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.query_row(
            "SELECT COUNT(*) FROM violation_log
             WHERE sender = ?1 AND action = ?2 AND ?3 - acted_at < ?4 + ?5",
            [
                sender,
                action,
                &now.to_string(),
                &duration_secs.to_string(),
                &cooldown_secs.to_string(),
            ],
            |r| r.get::<_, i64>(0),
        )
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    /// 主动消息：插入一条发送记录（status: sent | failed | rejected_quota | trial）。
    pub fn proactive_insert(&self, chat_id: &str, content: &str, status: &str, now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        let _ = conn.execute(
            "INSERT INTO proactive_log(chat_id, content, status, sent_at) VALUES(?1, ?2, ?3, ?4)",
            [chat_id, content, status, &now.to_string()],
        );
    }

    /// 主动消息：某会话 [from_ts, to_ts) 内的已用额度。
    /// 口径：sent 与 rejected_quota 计入（官方拒绝也消耗额度，保守封禁）；failed / trial 不计。
    pub fn proactive_count(&self, chat_id: &str, from_ts: i64, to_ts: i64) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row(
            "SELECT COUNT(*) FROM proactive_log
             WHERE chat_id = ?1 AND status IN ('sent','rejected_quota') AND sent_at >= ?2 AND sent_at < ?3",
            [chat_id, &from_ts.to_string(), &to_ts.to_string()],
            |r| r.get(0),
        )
        .unwrap_or(0)
    }

    /// 主动消息：发送记录（新在前），返回 (total, 分页条目)。
    pub fn proactive_list(&self, limit: usize, offset: usize) -> (i64, Vec<ProactiveEntry>) {
        let Ok(conn) = self.conn.lock() else { return (0, vec![]) };
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM proactive_log", [], |r| r.get(0))
            .unwrap_or(0);
        let mut stmt = match conn.prepare(
            "SELECT id, chat_id, content, status, sent_at FROM proactive_log
             ORDER BY sent_at DESC, id DESC LIMIT ?1 OFFSET ?2",
        ) {
            Ok(s) => s,
            Err(_) => return (total, vec![]),
        };
        let items = stmt
            .query_map([limit.to_string(), offset.to_string()], |r| {
                Ok(ProactiveEntry {
                    id: r.get(0)?,
                    chat_id: r.get(1)?,
                    content: r.get(2)?,
                    status: r.get(3)?,
                    sent_at: r.get(4)?,
                })
            })
            .map(|rows| rows.flatten().collect::<Vec<_>>())
            .unwrap_or_default();
        (total, items)
    }

    /// 人物记忆：插入（同 user 同 content 精确去重）；超 cap 在该 user 范围内按分淘汰，严禁跨用户删。
    pub fn person_insert(&self, content: &str, user_openid: &str, weight: f64, now: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM person_memories WHERE user_openid = ?1 AND content = ?2",
                [user_openid, content],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)
            .unwrap_or(true);
        if exists {
            return false;
        }
        if conn
            .execute(
                "INSERT INTO person_memories(user_openid, content, weight, created_at, last_hit_at) VALUES(?1, ?2, ?3, ?4, ?4)",
                [user_openid, content, &weight.to_string(), &now.to_string()],
            )
            .is_err()
        {
            return false;
        }
        // per-user 淘汰：仅在该 user 范围内
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM person_memories WHERE user_openid = ?1",
                [user_openid],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let mut overflow = count as usize - if count as usize > PERSON_PER_USER_CAP { PERSON_PER_USER_CAP } else { count as usize };
        while overflow > 0 {
            let batch = (overflow * 2).max(2) as i64;
            // 取该 user last_hit 最旧前 batch 条，Rust 算分删最低
            let candidates: Vec<(i64, f64, i64)> = {
                let mut stmt = match conn.prepare(
                    "SELECT id, weight, last_hit_at FROM person_memories WHERE user_openid = ?1 ORDER BY last_hit_at ASC, id ASC LIMIT ?2",
                ) {
                    Ok(s) => s,
                    Err(_) => break,
                };
                stmt.query_map([user_openid, &batch.to_string()], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, i64>(2)?))
                })
                .map(|rows| rows.flatten().collect::<Vec<_>>())
                .unwrap_or_default()
            };
            if candidates.is_empty() {
                break;
            }
            let mut scored: Vec<(i64, f64)> = candidates
                .iter()
                .map(|(id, w, last)| {
                    let days = (now - last).max(0) as f64 / 86400.0;
                    (*id, w / (1.0 + days))
                })
                .collect();
            scored.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
            let del = overflow.min(scored.len());
            for (id, _) in scored.iter().take(del) {
                let _ = conn.execute("DELETE FROM person_memories WHERE id = ?1", [id.to_string()]);
            }
            overflow -= del;
        }
        true
    }

    /// 人物记忆：搜索/分页（user 精确过滤可选；q LIKE 转义；新在前）。
    pub fn person_search(
        &self,
        user_openid: Option<&str>,
        q: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> (i64, Vec<PersonItem>) {
        let Ok(conn) = self.conn.lock() else { return (0, vec![]) };
        let mut where_clauses: Vec<String> = Vec::new();
        let mut params: Vec<String> = Vec::new();
        if let Some(u) = user_openid {
            where_clauses.push("user_openid = ?".into());
            params.push(u.to_string());
        }
        if let Some(q) = q.filter(|s| !s.is_empty()) {
            where_clauses.push("content LIKE ? ESCAPE '\\'".into());
            params.push(format!("%{}%", escape_like(q)));
        }
        let where_sql = if where_clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", where_clauses.join(" AND "))
        };
        let total: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM person_memories {where_sql}"),
                rusqlite::params_from_iter(params.iter()),
                |r| r.get(0),
            )
            .unwrap_or(0);
        let mut stmt = match conn.prepare(&format!(
            "SELECT id, user_openid, content, weight, created_at, last_hit_at, hit_count FROM person_memories {where_sql}
             ORDER BY last_hit_at DESC LIMIT ? OFFSET ?"
        )) {
            Ok(s) => s,
            Err(_) => return (total, vec![]),
        };
        let mut all_params = params.clone();
        all_params.push(limit.to_string());
        all_params.push(offset.to_string());
        let items = stmt
            .query_map(rusqlite::params_from_iter(all_params.iter()), |r| {
                Ok(PersonItem {
                    id: r.get(0)?,
                    user_openid: r.get(1)?,
                    content: r.get(2)?,
                    weight: r.get(3)?,
                    created_at: r.get(4)?,
                    last_hit_at: r.get(5)?,
                    hit_count: r.get(6)?,
                })
            })
            .map(|rows| rows.flatten().collect::<Vec<_>>())
            .unwrap_or_default();
        (total, items)
    }

    /// 人物记忆：删除。
    pub fn person_delete(&self, id: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.execute("DELETE FROM person_memories WHERE id = ?1", [id.to_string()])
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// 人物记忆：总数（测试与面板统计用）。
    #[allow(dead_code)]
    pub fn person_count(&self) -> i64 {
        let Ok(conn) = self.conn.lock() else { return 0 };
        conn.query_row("SELECT COUNT(*) FROM person_memories", [], |r| r.get(0))
            .unwrap_or(0)
    }

    /// 人物记忆：命中数与 last_hit 更新。
    pub fn person_bump_hits(&self, ids: &[i64], now: i64) {
        let Ok(conn) = self.conn.lock() else { return };
        for id in ids {
            let _ = conn.execute(
                "UPDATE person_memories SET hit_count = hit_count + 1, last_hit_at = ?1 WHERE id = ?2",
                [now.to_string(), id.to_string()],
            );
        }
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
    /// M3：数据目录（mood_history.jsonl 文件型存储锚点；open 入参内聚，避免上层再线程化）
    data_dir: std::path::PathBuf,
}

impl ConfigRepo {
    pub fn open(data_dir: &str) -> Result<Self, anyhow::Error> {
        Ok(Self {
            conn: Mutex::new(open(data_dir)?),
            data_dir: std::path::PathBuf::from(data_dir),
        })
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

    /// 无 cfg. 前缀读取原始 kv（预设文案模板专用；与 cfg.* 配置完全隔离，严禁混入 put_config）。
    pub fn get_raw(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        kv_get(&conn, key).ok().flatten()
    }

    /// 无 cfg. 前缀写入原始 kv。
    pub fn set_raw(&self, key: &str, value: &str) -> Result<(), anyhow::Error> {
        let conn = self.conn.lock().map_err(|_| anyhow::anyhow!("store 锁中毒"))?;
        kv_set(&conn, key, value)
    }

    /// 删除配置项（与 set 对称；cfg. 前缀内聚在此）。
    pub fn delete(&self, key: &str) -> Result<(), anyhow::Error> {
        let conn = self.conn.lock().map_err(|_| anyhow::anyhow!("store 锁中毒"))?;
        conn.execute("DELETE FROM kv WHERE key = ?1", [format!("cfg.{key}")])
            .map(|_| ())
            .map_err(|e| anyhow::anyhow!("kv 删除失败: {e}"))
    }

    /// 无 cfg. 前缀删除原始 kv（模板重置）。
    pub fn delete_raw(&self, key: &str) -> Result<(), anyhow::Error> {
        let conn = self.conn.lock().map_err(|_| anyhow::anyhow!("store 锁中毒"))?;
        conn.execute("DELETE FROM kv WHERE key = ?1", [key])
            .map(|_| ())
            .map_err(|e| anyhow::anyhow!("kv 删除失败: {e}"))
    }

    /// UI3p B4：无 cfg. 前缀的 raw kv 前缀扫描（草稿族 `tpl_draft.*`；kv 表量级 ~百行，
    /// 全表读 + Rust 侧前缀过滤——简单且零 SQL 转义面）。
    pub fn raw_scan(&self, prefix: &str) -> Vec<(String, String)> {
        let Ok(conn) = self.conn.lock() else { return Vec::new() };
        let mut stmt = match conn.prepare("SELECT key, value FROM kv") {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
        match rows {
            Ok(rows) => rows.flatten().filter(|(k, _)| k.starts_with(prefix)).collect(),
            Err(_) => Vec::new(),
        }
    }

    // ---------- UI-3e C1：会话别名（kv raw 家族 "chat_aliases"，与 cfg.* 隔离） ----------

    /// 读别名表（chat_id → {name, source}）。缺失/坏 JSON → 空表。
    pub fn get_chat_aliases(&self) -> serde_json::Map<String, serde_json::Value> {
        match self.get_raw(CHAT_ALIASES_KEY) {
            Some(s) => serde_json::from_str::<serde_json::Value>(&s)
                .ok()
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default(),
            None => serde_json::Map::new(),
        }
    }

    /// 写单条别名（读-改-写整表；source = "manual" | "auto"）。
    pub fn set_chat_alias(&self, chat_id: &str, name: &str, source: &str) -> Result<(), anyhow::Error> {
        let mut map = self.get_chat_aliases();
        map.insert(
            chat_id.to_string(),
            serde_json::json!({ "name": name, "source": source }),
        );
        self.set_raw(CHAT_ALIASES_KEY, &serde_json::Value::Object(map).to_string())
    }

    /// 删单条别名（表删空则删键）；返回是否删掉了条目。
    pub fn remove_chat_alias(&self, chat_id: &str) -> Result<bool, anyhow::Error> {
        let mut map = self.get_chat_aliases();
        let hit = map.remove(chat_id).is_some();
        if map.is_empty() {
            self.delete_raw(CHAT_ALIASES_KEY)?;
        } else {
            self.set_raw(CHAT_ALIASES_KEY, &serde_json::Value::Object(map).to_string())?;
        }
        Ok(hit)
    }

    /// 自动规则（T2）：群事件带 nickname 且现值非 manual → 写 source=auto。
    /// 返回是否写入（manual 存在 → 不覆盖）。
    pub fn record_group_alias(&self, chat_id: &str, nickname: &str) -> Result<bool, anyhow::Error> {
        let name = nickname.trim();
        if name.is_empty() {
            return Ok(false);
        }
        if let Some(v) = self.get_chat_aliases().get(chat_id)
            && v.get("source").and_then(|s| s.as_str()) == Some("manual")
        {
            return Ok(false); // manual 优先，不被 auto 覆盖
        }
        self.set_chat_alias(chat_id, name, "auto")?;
        Ok(true)
    }

    // ---------- UI-3f §4.2：做梦保护名单（kv raw 家族 "dream_protect"，json 数组存 memories.id） ----------

    /// UI-3g Z5：memories 行存在性（POST /api/memory/protect 的 404 校验用）。
    pub fn memory_exists(&self, id: i64) -> bool {
        let Ok(conn) = self.conn.lock() else { return false };
        conn.query_row("SELECT COUNT(*) FROM memories WHERE id = ?1", [id], |r| {
            let n: i64 = r.get(0)?;
            Ok(n > 0)
        })
        .unwrap_or(false)
    }

    /// 读保护名单（缺失/坏 JSON → 空名单）。
    pub fn get_dream_protected(&self) -> Vec<i64> {
        match self.get_raw(DREAM_PROTECT_KEY) {
            Some(s) => serde_json::from_str::<serde_json::Value>(&s)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default()
                .iter()
                .filter_map(|v| v.as_i64())
                .collect(),
            None => Vec::new(),
        }
    }

    /// 加入保护名单（去重；空名单则删键）。返回是否新增了该项。
    pub fn add_dream_protect(&self, id: i64) -> Result<bool, anyhow::Error> {
        let mut ids = self.get_dream_protected();
        let hit = ids.contains(&id);
        if !hit {
            ids.push(id);
        }
        if ids.is_empty() {
            self.delete_raw(DREAM_PROTECT_KEY)?;
        } else {
            self.set_raw(DREAM_PROTECT_KEY, &serde_json::to_string(&ids).unwrap_or_default())?;
        }
        Ok(!hit)
    }

    /// 移出保护名单（名单删空则删键）。返回是否删掉了该项。
    pub fn remove_dream_protect(&self, id: i64) -> Result<bool, anyhow::Error> {
        let mut ids = self.get_dream_protected();
        let before = ids.len();
        ids.retain(|x| *x != id);
        if ids.len() == before {
            return Ok(false);
        }
        if ids.is_empty() {
            self.delete_raw(DREAM_PROTECT_KEY)?;
        } else {
            self.set_raw(DREAM_PROTECT_KEY, &serde_json::to_string(&ids).unwrap_or_default())?;
        }
        Ok(true)
    }
}

/// C1 别名表 kv 键（raw 家族，无 cfg. 前缀）。
pub const CHAT_ALIASES_KEY: &str = "chat_aliases";

/// UI-3f §4.2 做梦保护名单 kv 键（raw 家族，json 数组存 memories.id）。
pub const DREAM_PROTECT_KEY: &str = "dream_protect";

/// kv 读取。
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
        assert_eq!(v, 13);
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
        assert_eq!(v, 13, "open 后应迁移至 v13");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn escape_like_escapes_wildcards() {
        assert_eq!(escape_like("100%"), "100\\%");
        assert_eq!(escape_like("a_b"), "a\\_b");
        assert_eq!(escape_like("a\\b"), "a\\\\b");
        assert_eq!(escape_like("普通文字"), "普通文字");
    }

    #[test]
    fn memory_insert_dedup_and_cap_eviction() {
        let dir = std::env::temp_dir().join(format!("yuwo-mem-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        // cap=5 插 8 条（last_hit 递增，越新越后插）
        for i in 0..8 {
            assert!(repo.memory_insert(&format!("fact-{i}"), "c2c:U1", 1.0, 1000 + i, 5));
        }
        assert_eq!(repo.memory_count(), 5);
        // 重复内容 → false
        assert!(!repo.memory_insert("fact-7", "c2c:U1", 1.0, 2000, 5));
        // 淘汰的是低分（旧 last_hit）条目
        let (_, items) = repo.memory_search(Some("c2c:U1"), None, 10, 0);
        for it in &items {
            assert!(it.content.as_str() >= "fact-3", "应淘汰最旧者: {:?}", items);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn memory_search_filter_and_paging() {
        let dir = std::env::temp_dir().join(format!("yuwo-mems-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        repo.memory_insert("苹果", "c2c:A", 1.0, 1, 3000);
        repo.memory_insert("香蕉", "c2c:B", 1.0, 2, 3000);
        let (total, items) = repo.memory_search(None, Some("苹"), 10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].content, "苹果");
        // LIKE 通配符被转义：搜 "苹果%" 不应命中
        let (total, _) = repo.memory_search(None, Some("苹果%"), 10, 0);
        assert_eq!(total, 0);
        // chat_id 过滤 + 分页
        let (total, _) = repo.memory_search(Some("c2c:A"), None, 10, 0);
        assert_eq!(total, 1);
        let (total, items) = repo.memory_search(None, None, 1, 1);
        assert_eq!(total, 2);
        assert_eq!(items.len(), 1);
        // bump_hits 更新 last_hit
        repo.memory_bump_hits(&[items[0].id], 999);
        let (_, items) = repo.memory_search(None, None, 10, 0);
        assert!(items.iter().any(|m| m.last_hit_at == 999));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// UI-3f §4.4：记忆编辑 + 做梦保护名单（store 层）。
    #[test]
    fn memory_update_content_and_dream_protect() {
        let dir = std::env::temp_dir().join(format!("yuwo-memedit-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let a = repo.memory_insert("苹果", "c2c:A", 1.0, 1, 3000);
        assert!(a);
        let (_total, items) = repo.memory_search(Some("c2c:A"), None, 10, 0);
        let id = items[0].id;

        // memory_update_content：改 content，其余列不变
        assert!(repo.memory_update_content(id, "改后的苹果"));
        let (_t, row) = repo.memory_search(Some("c2c:A"), None, 10, 0);
        assert_eq!(row[0].content, "改后的苹果");
        assert_eq!(row[0].weight, 1.0, "weight 不动");
        assert_eq!(row[0].chat_id, "c2c:A", "chat_id 不动");
        // 不存在的 id → false
        assert!(!repo.memory_update_content(99_999, "x"));

        // dream_protect 家族：缺失 → 空名单
        assert!(repo.get_dream_protected().is_empty());
        // 加入
        assert!(repo.add_dream_protect(id).unwrap(), "首次加入 true");
        assert_eq!(repo.get_dream_protected(), vec![id]);
        // 重复加入 → 幂等 false
        assert!(!repo.add_dream_protect(id).unwrap(), "重复加入 false");
        assert_eq!(repo.get_dream_protected(), vec![id], "名单不变");
        // 移除
        assert!(repo.remove_dream_protect(id).unwrap(), "移除 true");
        assert!(repo.get_dream_protected().is_empty(), "名单删空则删键");
        assert!(!repo.remove_dream_protect(id).unwrap(), "二次移除 false");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn memory_exists_and_protect_add_idempotent() {
        // UI-3g Z5：memory_exists + add_dream_protect 幂等（POST /api/memory/protect 的存储层行为）
        let dir = std::env::temp_dir().join(format!("yuwo-z5-protect-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let ok = repo.memory_insert("事实A", "c2c:A", 1.0, 1, 3000);
        assert!(ok);
        let (_total, items) = repo.memory_search(Some("c2c:A"), None, 10, 0);
        let id = items[0].id;
        // 存在性：命中 true / 不存在 false
        assert!(repo.memory_exists(id), "已插入行 → true");
        assert!(!repo.memory_exists(99_999), "不存在的 id → false");
        // 保护添加：首次 true、重复幂等 false、名单不变
        assert!(repo.add_dream_protect(id).unwrap(), "首次加入 true");
        assert!(!repo.add_dream_protect(id).unwrap(), "重复加入幂等 false");
        assert_eq!(repo.get_dream_protected(), vec![id], "名单不重复追加");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn mood_roundtrip_and_baseline() {
        let dir = std::env::temp_dir().join(format!("yuwo-mood-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        // 无记录 → baseline
        let (v, e, at) = repo.get_mood();
        assert_eq!((v, e, at), (0.0, 0.5, 0));
        repo.set_mood(0.6, 0.8, 12345);
        let (v, e, at) = repo.get_mood();
        assert_eq!((v, e, at), (0.6, 0.8, 12345));
        // 解析失败 → 该字段回 baseline（另一字段保持）
        let _ = repo.set("mood.valence", "not-a-number");
        let (v, e, _) = repo.get_mood();
        assert_eq!(v, crate::chat::mood::MOOD_BASELINE.0);
        assert_eq!(e, 0.8);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v2_to_v3_upgrades_old_db() {
        // 手工构造 v2 旧库（只建 kv+stickers），open 后应升到 v4 且 memories/proactive_log 表存在
        let dir = std::env::temp_dir().join(format!("yuwo-mig23-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0);
                 PRAGMA user_version = 2;",
            ).unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let conn = open(dir.to_str().unwrap()).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 13, "open 后应迁移至 v13");
        // memories 表可写
        assert!(repo.memory_insert("x", "c2c:U", 1.0, 1, 3000));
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

    #[test]
    fn proactive_count_status_semantics() {
        // 计数口径：sent / rejected_quota 计入；failed / trial 不计
        let dir = std::env::temp_dir().join(format!("yuwo-proactive-cnt-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let (from, to) = (1000i64, 2000i64);
        repo.proactive_insert("c2c:U1", "m1", "sent", 1100);
        repo.proactive_insert("c2c:U1", "m2", "rejected_quota", 1200);
        repo.proactive_insert("c2c:U1", "m3", "failed", 1300);
        repo.proactive_insert("c2c:U1", "m4", "trial", 1400);
        assert_eq!(repo.proactive_count("c2c:U1", from, to), 2, "sent+rejected_quota 计 2，failed/trial 不计");
        // 边界：[from, to) 左闭右开
        repo.proactive_insert("c2c:U1", "m5", "sent", 1000); // == from → 计入
        repo.proactive_insert("c2c:U1", "m6", "sent", 2000); // == to → 不计入
        assert_eq!(repo.proactive_count("c2c:U1", from, to), 3);
        // 会话隔离
        repo.proactive_insert("group:G1", "g1", "sent", 1500);
        assert_eq!(repo.proactive_count("group:G1", from, to), 1);
        assert_eq!(repo.proactive_count("c2c:U2", from, to), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn proactive_list_paging_and_order() {
        let dir = std::env::temp_dir().join(format!("yuwo-proactive-list-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        for i in 0..5 {
            repo.proactive_insert("c2c:U1", &format!("msg-{i}"), "sent", 100 + i);
        }
        let (total, items) = repo.proactive_list(50, 0);
        assert_eq!(total, 5);
        assert_eq!(items.len(), 5);
        // 新在前（sent_at DESC, id DESC）
        assert_eq!(items[0].content, "msg-4");
        assert_eq!(items[4].content, "msg-0");
        assert_eq!(items[0].status, "sent");
        // 分页
        let (total, page2) = repo.proactive_list(2, 2);
        assert_eq!(total, 5);
        assert_eq!(page2.len(), 2);
        assert_eq!(page2[0].content, "msg-2");
        assert_eq!(page2[1].content, "msg-1");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v3_to_v4_upgrades_old_db() {
        // 手工构造 v3 旧库（kv+stickers+memories），open 后应升到 v4 且 proactive_log 可写
        let dir = std::env::temp_dir().join(format!("yuwo-mig34-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE memories(id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT NOT NULL, chat_id TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0, created_at INTEGER NOT NULL, last_hit_at INTEGER NOT NULL, hit_count INTEGER NOT NULL DEFAULT 0);
                 PRAGMA user_version = 3;",
            ).unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let conn = open(dir.to_str().unwrap()).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 13, "v3 旧库应升级到 v13");
        // proactive_log 可写可查
        repo.proactive_insert("c2c:U1", "hello", "sent", 123);
        assert_eq!(repo.proactive_count("c2c:U1", 0, 1000), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v4_to_v5_upgrades_old_db() {
        // 手工构造 v4 旧库，open 后应升到 v5 且 person_memories 可写
        let dir = std::env::temp_dir().join(format!("yuwo-mig45-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE memories(id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT NOT NULL, chat_id TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0, created_at INTEGER NOT NULL, last_hit_at INTEGER NOT NULL, hit_count INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE proactive_log(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL, content TEXT NOT NULL, status TEXT NOT NULL, sent_at INTEGER NOT NULL);
                 PRAGMA user_version = 4;",
            ).unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let conn = open(dir.to_str().unwrap()).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 13, "v4 旧库应升级到 v13");
        // person_memories 可写
        assert!(repo.person_insert("自称测试", "U1", 1.0, 123));
        assert_eq!(repo.person_count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn person_insert_dedup_and_per_user_cap() {
        // 去重 + per-user cap 淘汰 + 跨用户隔离
        let dir = std::env::temp_dir().join(format!("yuwo-person-cap-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        // U1 插 55 条触发淘汰（cap=50）
        for i in 0..55 {
            assert!(repo.person_insert(&format!("事实-{i}"), "U1", 1.0, 1000 + i as i64), "第 {i} 条应插入");
        }
        // 重复内容 → false
        assert!(!repo.person_insert("事实-54", "U1", 1.0, 9999));
        // U1 应只剩 50 条
        let (u1_total, _) = repo.person_search(Some("U1"), None, 100, 0);
        assert_eq!(u1_total, 50, "U1 应淘汰至 50 条");
        // 淘汰的是低分（last_hit 最旧）者：55 条插 1000..1054，淘汰 5 条最旧（事实-0..4）→ 剩余编号 >= 5
        let (_, u1_items) = repo.person_search(Some("U1"), None, 100, 0);
        for it in &u1_items {
            let n: i64 = it.content.strip_prefix("事实-").and_then(|s| s.parse().ok()).unwrap_or(-1);
            assert!(n >= 5, "应淘汰最旧者（事实-0..4），残留: {}", it.content);
        }
        assert!(!u1_items.iter().any(|x| x.content == "事实-0"), "事实-0 应被淘汰");
        assert!(u1_items.iter().any(|x| x.content == "事实-54"), "最新的 事实-54 应保留");
        // U2 插 3 条 → U1 的淘汰绝不波及 U2
        repo.person_insert("U2-甲", "U2", 1.0, 100);
        repo.person_insert("U2-乙", "U2", 1.0, 101);
        repo.person_insert("U2-丙", "U2", 1.0, 102);
        let (u2_total, u2_items) = repo.person_search(Some("U2"), None, 100, 0);
        assert_eq!(u2_total, 3, "U2 应有 3 条（U1 淘汰不波及）");
        assert!(u2_items.iter().any(|x| x.content == "U2-甲"));
        assert!(u2_items.iter().any(|x| x.content == "U2-乙"));
        assert!(u2_items.iter().any(|x| x.content == "U2-丙"));
        // 全局总数 = 50 + 3
        assert_eq!(repo.person_count(), 53);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn person_search_filter_and_paging() {
        let dir = std::env::temp_dir().join(format!("yuwo-person-search-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        repo.person_insert("喜欢虾", "U1", 1.0, 1);
        repo.person_insert("自称大肥鱼", "U1", 1.0, 2);
        repo.person_insert("群里的", "U2", 1.0, 3);
        // user 过滤
        let (total, items) = repo.person_search(Some("U1"), None, 10, 0);
        assert_eq!(total, 2);
        assert!(items.iter().all(|x| x.user_openid == "U1"));
        // q 过滤（LIKE 转义）
        let (total, items) = repo.person_search(None, Some("大肥鱼"), 10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].content, "自称大肥鱼");
        let (total, _) = repo.person_search(None, Some("大%鱼"), 10, 0);
        assert_eq!(total, 0, "通配符应被转义");
        // 分页（last_hit DESC：U2 的"群里的"最新在前）
        let (total, page1) = repo.person_search(None, None, 2, 0);
        assert_eq!(total, 3);
        assert_eq!(page1.len(), 2);
        assert_eq!(page1[0].content, "群里的");
        let (_, page2) = repo.person_search(None, None, 2, 2);
        assert_eq!(page2.len(), 1);
        // bump_hits 更新
        repo.person_bump_hits(&[page2[0].id], 999);
        let (_, after) = repo.person_search(None, None, 10, 0);
        assert!(after.iter().any(|x| x.id == page2[0].id && x.last_hit_at == 999));
        // 删除
        assert!(repo.person_delete(page2[0].id));
        assert!(!repo.person_delete(page2[0].id));
        assert_eq!(repo.person_count(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v5_to_v6_upgrades_old_db() {
        let dir = std::env::temp_dir().join(format!("yuwo-mig56-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE memories(id INTEGER PRIMARY KEY AUTOINCREMENT, content TEXT NOT NULL, chat_id TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0, created_at INTEGER NOT NULL, last_hit_at INTEGER NOT NULL, hit_count INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE proactive_log(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL, content TEXT NOT NULL, status TEXT NOT NULL, sent_at INTEGER NOT NULL);
                 CREATE TABLE person_memories(id INTEGER PRIMARY KEY AUTOINCREMENT, user_openid TEXT NOT NULL, content TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0, created_at INTEGER NOT NULL, last_hit_at INTEGER NOT NULL, hit_count INTEGER NOT NULL DEFAULT 0);
                 PRAGMA user_version = 5;",
            ).unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let conn = open(dir.to_str().unwrap()).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 13, "v5 旧库应升级到 v13");
        // 两张新表可写
        assert!(repo.keyword_insert("", "p", "r", 1) > 0);
        repo.violation_insert("c2c:U1", "U1", "w", "remind", 1);
        assert_eq!(repo.person_count() + 1, 1); // person 表未受影响
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v6_to_v7_adds_sticker_description() {
        // 手工建 v6 库（stickers 无 description 列，keyword/violation 表已在）→ open 升级 v7 → 可读写描述
        let dir = std::env::temp_dir().join(format!("yuwo-mig67-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE keyword_rules(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL DEFAULT '', pattern TEXT NOT NULL, reply TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, created_at INTEGER NOT NULL);
                 CREATE TABLE violation_log(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL, sender TEXT NOT NULL, matched TEXT NOT NULL, action TEXT NOT NULL, acted_at INTEGER NOT NULL);
                 PRAGMA user_version = 6;",
            ).unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        {
            let conn = open(dir.to_str().unwrap()).unwrap();
            let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, 13, "v6 旧库应升级到 v13");
        }
        // 旧行 description 默认空串
        repo.sticker_insert("h1", "png", 10, "c2c:U1", "U1", 1);
        assert_eq!(repo.sticker_get("h1").unwrap().description, "");
        // 描述可读写
        assert!(repo.sticker_set_description("h1", "一只猫"));
        assert_eq!(repo.sticker_get("h1").unwrap().description, "一只猫");
        // 目录仅含已标注：此时仅 h1 有描述
        repo.sticker_insert("h2", "gif", 10, "c2c:U1", "U1", 2);
        let cat = repo.sticker_catalog(10);
        assert_eq!(cat.len(), 1, "未标注的 h2 不进目录");
        assert_eq!(cat[0].0, "h1");
        assert_eq!(cat[0].1, "一只猫");
        repo.sticker_set_description("h2", "两只狗");
        let cat = repo.sticker_catalog(10);
        assert_eq!(cat.len(), 2);
        assert_eq!(cat[0].0, "h2", "use_count 相同 → first_seen 降序（h2 first_seen=2）");
        assert_eq!(cat[0].1, "两只狗");
        // 排序：h2 使用次数高 → 仍排前
        repo.sticker_bump_use("h2");
        let cat = repo.sticker_catalog(10);
        assert_eq!(cat[0].0, "h2", "use_count 高的应排前");
        assert_eq!(cat.len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keyword_crud_roundtrip() {
        let dir = std::env::temp_dir().join(format!("yuwo-kw-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let id1 = repo.keyword_insert("", "早安", "早上好呀", 100);
        let id2 = repo.keyword_insert("", "晚安", "晚安啦", 200);
        assert!(id1 > 0 && id2 > id1);
        let (total, items) = repo.keyword_list(50, 0);
        assert_eq!(total, 2);
        assert_eq!(items[0].pattern, "早安"); // id 升序
        assert!(items[0].enabled);
        // 启停
        assert!(repo.keyword_set_enabled(id1, false));
        let (_, items) = repo.keyword_list(50, 0);
        assert!(!items[0].enabled);
        // 分页
        let (total, page) = repo.keyword_list(1, 1);
        assert_eq!(total, 2);
        assert_eq!(page.len(), 1);
        assert_eq!(page[0].id, id2);
        // 删除
        assert!(repo.keyword_delete(id1));
        assert!(!repo.keyword_delete(id1));
        assert_eq!(repo.keyword_list(50, 0).0, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn violation_cooldown_after_mute_ends() {
        // 冷却期 = 禁言期 + 冷却秒（自禁言结束后起算——owner 实测反馈）。
        // 场景：duration=600、cooldown=300、now=1000。
        let dir = std::env::temp_dir().join(format!("yuwo-viol-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        // acted_at=500：禁言期 500~1100，冷却期 1100~1400；now=1000 处于禁言期内 → 冷却中
        repo.violation_insert("group:G1", "U1", "w", "mute", 500);
        assert!(repo.violation_in_cooldown("U1", "mute", 600, 300, 1000), "禁言期内即冷却中");
        // acted_at=100：禁言期 100~700、冷却 700~1000；now=1000 恰在冷却结束边界（acted_at+d+c > now → 1000 > 1000 不成立）→ 冷却外
        repo.violation_insert("group:G1", "U2", "w", "mute", 100);
        assert!(!repo.violation_in_cooldown("U2", "mute", 600, 300, 1000), "冷却期恰满 → 冷却外");
        // acted_at=200：冷却 800~1100；now=1000 → 冷却内
        repo.violation_insert("group:G1", "U3", "w", "mute", 200);
        assert!(repo.violation_in_cooldown("U3", "mute", 600, 300, 1000));
        // action/sender 不匹配 → false
        assert!(!repo.violation_in_cooldown("U1", "remind", 600, 300, 1000));
        assert!(!repo.violation_in_cooldown("U9", "mute", 600, 300, 1000));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v7_to_v8_creates_label_queue() {
        // 手工建 v7 库（无 label_queue 表）→ open 升级 v8 → 队列可写
        let dir = std::env::temp_dir().join(format!("yuwo-mig78-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0, description TEXT NOT NULL DEFAULT '');
                 CREATE TABLE keyword_rules(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL DEFAULT '', pattern TEXT NOT NULL, reply TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 1, created_at INTEGER NOT NULL);
                 CREATE TABLE violation_log(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL, sender TEXT NOT NULL, matched TEXT NOT NULL, action TEXT NOT NULL, acted_at INTEGER NOT NULL);
                 PRAGMA user_version = 7;",
            ).unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        {
            let conn = open(dir.to_str().unwrap()).unwrap();
            let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, 13, "v7 旧库应升级到 v13");
        }
        // 队列表可写
        assert!(repo.label_enqueue("h1", 100));
        assert_eq!(repo.label_stats().0, 1, "1 条 pending");
        repo.label_finish(repo.label_pop_next(101).unwrap().id, 102);
        assert_eq!(repo.label_stats().3, 1, "1 条 done");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v8_to_v9_creates_bush_and_tool_log() {
        // 手工建 v8 库（无 bush_allowlist / tool_log）→ open 升级 v9 → 两表可写
        let dir = std::env::temp_dir().join(format!("yuwo-mig89-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0, description TEXT NOT NULL DEFAULT '');
                 CREATE TABLE label_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, hash TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                 PRAGMA user_version = 8;",
            )
            .unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        {
            let conn = open(dir.to_str().unwrap()).unwrap();
            let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, 13, "v8 旧库应升级到 v13");
        }
        // bush_allowlist 可写
        let id = repo.bush_add("echo hi", "note", 1000);
        assert!(id > 0);
        assert_eq!(repo.bush_all(), vec!["echo hi".to_string()]);
        // tool_log 可写（bash 有 exit_code，Order 为 None）
        repo.tool_insert("c2c:O", "O", "bash", "echo hi", true, Some(0), "hi", 1001);
        repo.tool_insert("c2c:O", "O", "draw", "a cat", true, None, "ok", 1002);
        let rows = repo.tool_list_recent(10);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].tool, "draw", "倒序：最新在前");
        assert_eq!(rows[0].exit_code, None, "Order 工具无 exit_code");
        assert_eq!(rows[1].tool, "bash");
        assert_eq!(rows[1].exit_code, Some(0));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v9_to_v10_creates_dream_log() {
        // 手工建 v9 库（无 dream_log）→ open 升级 v10 → dream_log 可写
        let dir = std::env::temp_dir().join(format!("yuwo-mig910-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0, description TEXT NOT NULL DEFAULT '');
                 CREATE TABLE label_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, hash TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE bush_allowlist(id INTEGER PRIMARY KEY AUTOINCREMENT, tokens TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
                 CREATE TABLE tool_log(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL, sender TEXT NOT NULL, tool TEXT NOT NULL, target TEXT NOT NULL DEFAULT '', allowed INTEGER NOT NULL, exit_code INTEGER, output TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
                 PRAGMA user_version = 9;",
            )
            .unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        {
            let conn = open(dir.to_str().unwrap()).unwrap();
            let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, 13, "v9 旧库应升级到 v13");
        }
        // dream_log 可写可查（倒序）
        repo.dream_insert("c2c:U1", "done", 3, 1, 2, "ok", 1000);
        repo.dream_insert("", "skipped", 0, 0, 0, "节流内跳过", 2000);
        let rows = repo.dream_list_recent(10);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].status, "skipped", "倒序：最新在前");
        assert_eq!(rows[1].status, "done");
        assert_eq!(rows[1].chat_id, "c2c:U1");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn migration_v10_to_v11_creates_token_usage() {
        // 手工建 v10 库（无 token_usage）→ open 升级 v11 → token_usage 可写可聚合
        let dir = std::env::temp_dir().join(format!("yuwo-mig1011-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE stickers(content_hash TEXT PRIMARY KEY, ext TEXT NOT NULL, bytes INTEGER NOT NULL, chat_id TEXT NOT NULL, sender TEXT NOT NULL, first_seen INTEGER NOT NULL, use_count INTEGER NOT NULL DEFAULT 0, description TEXT NOT NULL DEFAULT '');
                 CREATE TABLE label_queue(id INTEGER PRIMARY KEY AUTOINCREMENT, hash TEXT NOT NULL, status TEXT NOT NULL DEFAULT 'pending', attempts INTEGER NOT NULL DEFAULT 0, error TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE bush_allowlist(id INTEGER PRIMARY KEY AUTOINCREMENT, tokens TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
                 CREATE TABLE tool_log(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL, sender TEXT NOT NULL, tool TEXT NOT NULL, target TEXT NOT NULL DEFAULT '', allowed INTEGER NOT NULL, exit_code INTEGER, output TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
                 CREATE TABLE dream_log(id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL, status TEXT NOT NULL, kept INTEGER NOT NULL DEFAULT 0, merged INTEGER NOT NULL DEFAULT 0, dropped INTEGER NOT NULL DEFAULT 0, detail TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL);
                 PRAGMA user_version = 10;",
            )
            .unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        {
            let conn = open(dir.to_str().unwrap()).unwrap();
            let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, 13, "v10 旧库应升级到 v13");
        }
        // token_usage 可写可查（插入两天多 caller → 聚合正确）
        let day = 86400i64 * 200;
        repo.token_insert("c2c:U1", "main", "M1", 100, 200, false, day + 100);
        repo.token_insert("c2c:U1", "main", "M1", 50, 50, false, day + 200);
        repo.token_insert("c2c:U1", "dream", "M1", 0, 0, true, day + 300);
        // 次日
        repo.token_insert("group:G1", "extract", "M1", 10, 10, false, day + 86400 + 50);
        let (daily, by_caller, total) = repo.token_summary(day + 86400 + 500, 7);
        // 逐日填充含空日（7 天窗口）
        assert_eq!(daily.len(), 7, "days=7 应逐日填充");
        // 当日（最后填入日）= day+86400 区间数据
        let today = daily.last().unwrap();
        assert_eq!(today.prompt, 10, "当日仅 extract 行（10+10）");
        assert_eq!(today.calls, 1);
        let d1 = daily.get(daily.len() - 2).unwrap();
        assert_eq!(d1.prompt, 150, "前一日 main 100+50");
        assert_eq!(d1.completion, 250);
        assert_eq!(d1.calls, 3);
        assert_eq!(d1.no_usage_calls, 1, "dream 行 no_usage=1 计次");
        // caller 分组（降序：main 150+250=400 > extract 20 > dream 0）
        assert_eq!(by_caller.len(), 3);
        assert_eq!(by_caller[0].caller, "main");
        assert_eq!(by_caller[0].calls, 2);
        assert_eq!(total.calls, 4);
        assert_eq!(total.prompt, 160);
        // recent 倒序（最新在前）
        let recent = repo.token_recent(50);
        assert_eq!(recent.len(), 4);
        assert_eq!(recent[0].caller, "extract", "倒序：ts 最大的在前");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// UI3n B3：v11→v12 迁移——tool_log 增加 mode 列（NOT NULL DEFAULT 'whitelist'，旧库零回填）。
    #[test]
    fn migration_v11_to_v12_adds_tool_log_mode() {
        let dir = std::env::temp_dir().join(format!("yuwo-mig1112-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        {
            let conn = rusqlite::Connection::open(dir.join("yuwo.db")).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv(key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER NOT NULL);
                 CREATE TABLE tool_log(
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     chat_id TEXT NOT NULL, sender TEXT NOT NULL, tool TEXT NOT NULL,
                     target TEXT NOT NULL DEFAULT '', allowed INTEGER NOT NULL,
                     exit_code INTEGER, output TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL
                 );
                 INSERT INTO tool_log(chat_id, sender, tool, target, allowed, exit_code, output, created_at)
                     VALUES('c2c:O','O','bash','echo old',1,0,'old',1000);
                 PRAGMA user_version = 11;",
            )
            .unwrap();
        }
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        {
            let conn = open(dir.to_str().unwrap()).unwrap();
            let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v, 13, "v11 旧库应升级到 v13");
            // 旧行 mode 缺省 whitelist（NOT NULL DEFAULT）
            let m: String = conn
                .query_row("SELECT mode FROM tool_log WHERE target = 'echo old'", [], |r| r.get(0))
                .unwrap();
            assert_eq!(m, "whitelist", "旧行应回填默认 whitelist");
        }
        // 新写：sudo 行 mode=sudo / 普通行缺省 whitelist（经 tool_list_recent COALESCE 回读）
        repo.tool_insert("c2c:O", "O", "bash", "echo hi", true, Some(0), "hi", 1001);
        repo.tool_insert_sudo("c2c:O", "O", "bash", "ls -la /", true, Some(0), "out", 1002);
        let rows = repo.tool_list_recent(10);
        let sudo_row = rows.iter().find(|r| r.target == "ls -la /").unwrap();
        assert_eq!(sudo_row.mode, "sudo");
        let wl_row = rows.iter().find(|r| r.target == "echo hi").unwrap();
        assert_eq!(wl_row.mode, "whitelist");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn dream_count_today_and_memory_batch() {
        let dir = std::env::temp_dir().join(format!("yuwo-dream-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        // 同一天（86400 边界内）两行 → 计 2；跨日一行不计
        let day = 86400i64 * 100; // 任意整日
        repo.dream_insert("c", "done", 0, 0, 0, "", day + 100);
        repo.dream_insert("c", "done", 0, 0, 0, "", day + 200);
        repo.dream_insert("c", "done", 0, 0, 0, "", day + 86400 + 5); // 次日
        assert_eq!(repo.dream_count_today(day + 100), 2, "当日两行");
        assert_eq!(repo.dream_count_today(day + 86400 + 5), 1, "次日一行");

        // memory 批量：按 chat 取组、全表导出、批量删、keep_time 插入
        for i in 0..3 {
            assert!(repo.memory_insert(&format!("a-{i}"), "c2c:A", 1.0, 100 + i, 3000));
        }
        assert!(repo.memory_insert("b-0", "c2c:B", 1.0, 200, 3000));
        let chs = repo.memory_distinct_chats();
        assert_eq!(chs, vec!["c2c:A".to_string(), "c2c:B".to_string()]);
        let group = repo.memory_all_ids_by_chat("c2c:A", 50);
        assert_eq!(group.len(), 3, "created_at DESC 取 3");
        assert_eq!(group[0].1, "a-2", "最新在前");
        let dump = repo.memory_dump_all();
        assert_eq!(dump.len(), 4, "全表 4 行");
        // 批量删 c2c:A 全部
        let ids: Vec<i64> = repo.memory_all_ids_by_chat("c2c:A", 50).into_iter().map(|x| x.0).collect();
        assert!(repo.memory_delete_many(&ids));
        assert_eq!(repo.memory_count(), 1, "只剩 c2c:B 一行");
        // keep_time 插入（保留最旧 created_at；返回新行 id）
        let nid = repo.memory_insert_keep_time("merged", "c2c:B", 1.0, 50, 999, 3000);
        assert!(nid.is_some(), "keep_time 应成功返回新行 id");
        let (_, items) = repo.memory_search(Some("c2c:B"), None, 10, 0);
        assert!(items.iter().any(|m| m.content == "merged" && m.created_at == 50 && m.last_hit_at == 999), "keep_time 保留最旧 created_at 与最新 last_hit");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bush_crud_and_tool_log_order() {
        let dir = std::env::temp_dir().join(format!("yuwo-bush-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        assert!(repo.bush_list().is_empty());
        let id1 = repo.bush_add("free -h", "内存", 1000);
        let id2 = repo.bush_add("echo yuwo-ok", "冒烟", 1001);
        assert!(id1 < id2);
        let rules = repo.bush_list();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].tokens, "free -h", "id 升序");
        assert_eq!(rules[1].note, "冒烟");
        assert!(repo.bush_delete(id1));
        assert_eq!(repo.bush_all(), vec!["echo yuwo-ok".to_string()]);
        assert!(!repo.bush_delete(99999), "不存在 → false");
        // tool_log 倒序 + 分页
        for i in 0..5 {
            repo.tool_insert("c2c:O", "O", "bash", &format!("cmd{i}"), true, Some(0), "out", 1000 + i);
        }
        let recent = repo.tool_list_recent(3);
        assert_eq!(recent.len(), 3);
        assert_eq!(recent[0].target, "cmd4", "最新在前");
        assert_eq!(recent[2].target, "cmd2", "最近 3 条");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn label_queue_crud_and_dedup() {
        let dir = std::env::temp_dir().join(format!("yuwo-labelq-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();

        // enqueue 去重：同 hash pending 未消费 → 二次 false
        assert!(repo.label_enqueue("aaa", 100));
        assert!(!repo.label_enqueue("aaa", 101), "同 hash 已有 pending → false");

        // enqueue_many 聚合（aaa 重复 skip；bbb 新入队）
        let (q, s) = repo.label_enqueue_many(&["aaa".into(), "bbb".into(), "aaa".into()], 102);
        assert_eq!((q, s), (1, 2), "bbb 入队、aaa 两条 skip");

        // pop_next 原子：最旧 pending 先出；pop 后再 pop 跳过该行
        let t1 = repo.label_pop_next(110).expect("应出队 aaa");
        assert_eq!(t1.hash, "aaa");
        assert_eq!(t1.attempts, 0);
        let t2 = repo.label_pop_next(111).expect("第二次应出 bbb");
        assert_eq!(t2.hash, "bbb");
        assert!(repo.label_pop_next(112).is_none(), "队空 → None");

        // finish → done（aaa 被 pop 后置 running，finish 后 done；bbb 仍 running——两次 pop 各占一行）
        repo.label_finish(t1.id, 120);
        let (p, r, f, d, sk) = repo.label_stats();
        assert_eq!((p, r, f, d, sk), (0, 1, 0, 1, 0), "bbb running、aaa done、无 pending、无 skipped");

        // requeue：attempts+1 + error 记录 + 回 pending
        repo.label_requeue(t2.id, "429 退避中", 130);
        let rows = repo.label_list_recent(10);
        let bbb = rows.iter().find(|x| x.hash == "bbb").unwrap();
        assert_eq!(bbb.status, "pending");
        assert_eq!(bbb.attempts, 1);
        assert_eq!(bbb.error, "429 退避中");

        // fail：error 截断 200（attempts 不动——只由退避重试路径增长）
        repo.label_fail(t2.id, &"长".repeat(300), 140);
        let rows = repo.label_list_recent(10);
        let bbb = rows.iter().find(|x| x.hash == "bbb").unwrap();
        assert_eq!(bbb.status, "failed");
        assert_eq!(bbb.attempts, 1, "fail 终态不计尝试（尝试数只由退避路径增长）");
        assert_eq!(bbb.error.chars().count(), 200, "error 截断 200");

        // requeue_failed：attempts 归 0、error 清空
        assert_eq!(repo.label_requeue_failed(150), 1);
        let rows = repo.label_list_recent(10);
        let bbb = rows.iter().find(|x| x.hash == "bbb").unwrap();
        assert_eq!((bbb.status.as_str(), bbb.attempts, bbb.error.as_str()), ("pending", 0, ""));

        // delete 限 pending/failed：done 的 aaa 不可删、pending 的 bbb 可删
        let aaa_id = rows.iter().find(|x| x.hash == "aaa").unwrap().id;
        assert!(!repo.label_delete(aaa_id), "done 行不可删");
        assert!(repo.label_delete(t2.id), "pending 行可删");
        assert!(!repo.label_delete(t2.id), "已删再删 → false");

        // reset_running：手工插 running 行 → 复位 pending + error 追加
        let conn = open(dir.to_str().unwrap()).unwrap();
        conn.execute(
            "INSERT INTO label_queue(hash, status, attempts, error, created_at, updated_at) VALUES('ccc','running',1,'x',200,200)",
            [],
        ).unwrap();
        assert_eq!(repo.label_reset_running(210), 1);
        let rows = repo.label_list_recent(10);
        let ccc = rows.iter().find(|x| x.hash == "ccc").unwrap();
        assert_eq!(ccc.status, "pending");
        assert!(ccc.error.contains("服务重启复位"), "error 应追加复位标记: {}", ccc.error);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn label_reset_running_appends_and_truncates_200() {
        // V-a3：多次重启复位 → error 追加串恒截断 200 字符（SQLite substr 按字符计，中文不劈半）
        let dir = std::env::temp_dir().join(format!("yuwo-resettrunc-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        repo.label_enqueue("h1", 100);
        let t = repo.label_pop_next(101).unwrap();
        assert_eq!(t.hash, "h1");
        // 第一轮复位：error 空 → 追加串
        assert_eq!(repo.label_reset_running(110), 1);
        let rows = repo.label_list_recent(10);
        let r = rows.iter().find(|x| x.hash == "h1").unwrap();
        assert_eq!(r.status, "pending");
        assert_eq!(r.error, "；服务重启复位");
        // 预铺 195 字符长 error → 再置 running → 复位后仍 ≤200 且含复位标记
        let conn = open(dir.to_str().unwrap()).unwrap();
        conn.execute(
            "UPDATE label_queue SET status='running', error=?1 WHERE hash='h1'",
            [ "长".repeat(195) ],
        ).unwrap();
        assert_eq!(repo.label_reset_running(120), 1);
        let rows = repo.label_list_recent(10);
        let r = rows.iter().find(|x| x.hash == "h1").unwrap();
        assert_eq!(r.error.chars().count(), 200, "追加后应截断 200 字符: {}", r.error.chars().count());
        assert!(r.error.starts_with("长长长"), "前缀保留: {}", &r.error[..20.min(r.error.len())]);
        drop(conn);
        std::fs::remove_dir_all(&dir).ok();
    }
}