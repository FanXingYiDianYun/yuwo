//! UI3q B5（§11）：B 站写操作（分享视频链接 → 限额内自动点赞/评论）。
//!
//! 触发面 = §11.1 方案 A（群内分享链接即时反应，复用 hub 6.6 既有 BilibiliLink 路径，
//! 不新增调度器/轮询）。判定 §11.2：全局开关 kv `bili_write_enabled` + 参数
//! `bili_write_caps_json`；当日 0 点（本机）起 bili_write_log（status='ok'）聚合——
//! 评论 ≤3/天、点赞 ≤10/天、任两写操作间隔 ≥30min（查最近一条 ts）；超限 → 跳过 + 审计（不报错）。
//! 凭据 §11.3：写操作需 CSRF `bili_jct`（完整 Cookie 解析；缺失 → 跳过 + 面板禁用提示）。
//! 风控 §11.4：412 / code -352/-500 / -101 → 自动停写（关开关 + 记原因，面板可恢复）。
//!
//! 单事件至多一条写（优先评论、评论不可用/失败退点赞）——与「任两写间隔 ≥30min」一致。
//! 零漂移红线：开关缺省关闭时，本模块在 4 道廉价 kv 门（开关/jct/写间隔/当日额度）任一不过即
//! 返回，**不触网、不调 LLM、不 fetch 视频**；仅当全门通过才解析目标并写。

use crate::bilibili::{BiliClient, BiliTarget, BiliWriteError};
use crate::chat::llm::ChatTurn;
use crate::state::AppState;
use crate::store::ConfigRepo;

/// kv 键（raw 无前缀，与 bili_cookie 同族；B2 多实例后随数据根隔离）。
pub const WRITE_ENABLED_KEY: &str = "bili_write_enabled";
pub const WRITE_CAPS_KEY: &str = "bili_write_caps_json";
/// §11.4 自动停写标记（原因摘要；面板 GET 端点回显 banner，owner 可恢复）。
pub const WRITE_AUTO_STOP_KEY: &str = "bili_write_auto_stopped";

/// 限额参数（§11.2 默认：3 评/天、10 赞/天、写间隔 30min）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Caps {
    pub comment: i64,
    pub like: i64,
    pub min_interval_secs: i64,
}

pub const DEFAULT_CAPS: Caps = Caps { comment: 3, like: 10, min_interval_secs: 1800 };

/// 写动作结果（审计/面板共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteStatus {
    /// 未执行（未启用/缺凭据/限满/间隔/风控/失败/非视频目标）。
    Skipped,
    /// 已执行成功。
    Executed,
}

#[derive(Debug, Clone)]
pub struct WriteOutcome {
    /// 目标动作（like/comment；none = 无动作可做的跳过）。
    pub action: &'static str,
    pub status: WriteStatus,
    /// 跳过/失败原因（入审计 error 列；不含 cookie/csrf 明文）。
    pub reason: String,
}

impl WriteOutcome {
    fn skipped(action: &'static str, reason: impl Into<String>) -> Self {
        Self { action, status: WriteStatus::Skipped, reason: reason.into() }
    }
    fn executed(action: &'static str) -> Self {
        Self { action, status: WriteStatus::Executed, reason: String::new() }
    }
}

/// 开关现值（"1"/"true" 视为开；缺失 = 关——写操作默认关闭）。
pub fn is_enabled(store: &ConfigRepo) -> bool {
    matches!(store.get_raw(WRITE_ENABLED_KEY).as_deref(), Some("1") | Some("true"))
}

/// 限额参数现值（kv 缺失/损坏 → 默认；各字段越界逐个回落默认）。
pub fn caps_of(store: &ConfigRepo) -> Caps {
    let Some(raw) = store.get_raw(WRITE_CAPS_KEY) else {
        return DEFAULT_CAPS;
    };
    let v: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return DEFAULT_CAPS,
    };
    let clamp = |x: &serde_json::Value, d: i64, lo: i64, hi: i64| -> i64 {
        x.as_i64().filter(|n| *n >= lo && *n <= hi).unwrap_or(d)
    };
    Caps {
        comment: clamp(&v["comment"], DEFAULT_CAPS.comment, 0, 20),
        like: clamp(&v["like"], DEFAULT_CAPS.like, 0, 100),
        min_interval_secs: clamp(&v["min_interval_secs"], DEFAULT_CAPS.min_interval_secs, 0, 86400),
    }
}

/// 当日 0 点（本机时区）unix 秒；解析失败 → 86400 对齐兜底（与 token_usage 日边界同口径）。
pub fn midnight_ts(now: i64) -> i64 {
    use chrono::TimeZone;
    let fallback = now - now % 86400;
    let Some(local) = chrono::Local.timestamp_opt(now, 0).single() else {
        return fallback;
    };
    let Some(naive_mid) = local.date_naive().and_hms_opt(0, 0, 0) else {
        return fallback;
    };
    chrono::Local.from_local_datetime(&naive_mid).single().map(|d| d.timestamp()).unwrap_or(fallback)
}

/// 解析后 owned 目标（fetch_video 结果持有；供审计与写调用）。
struct OwnedTarget {
    aid: i64,
    uid: i64,
    label: String,
    title: String,
    up: String,
}

impl OwnedTarget {
    fn placeholder() -> Self {
        Self { aid: 0, uid: 0, label: "（无目标）".into(), title: String::new(), up: String::new() }
    }
}

/// §11.2 判定位置：hub 6.6 BilibiliLink 分支返回信息卡**之前**调用。
/// 纯静默面——任何跳过/失败都不影响信息卡与消息流。text = 原始消息文本（含 B 站链接/b23 短链）。
pub async fn maybe_act(
    state: &AppState,
    client: &BiliClient,
    text: &str,
    chat_id: &str,
    now: i64,
) -> WriteOutcome {
    let store = &state.store;
    // 0) 开关（缺省关闭 → 只读 kv 即返回，零触网零 LLM）
    if !is_enabled(store) {
        return WriteOutcome::skipped("none", "未启用");
    }
    // 1) 凭据（§11.3：完整 Cookie 需含 bili_jct；缺失 → 跳过 + 审计）
    let cookie = store.get_raw("bili_cookie");
    let Some(csrf) = cookie.as_deref().and_then(crate::bilibili::extract_bili_jct) else {
        audit(store, &OwnedTarget::placeholder(), chat_id, now, "none", "limited", "缺少 bili_jct（需完整 Cookie）");
        return WriteOutcome::skipped("none", "缺少 bili_jct");
    };
    // 2) 写间隔（§11.2：任两写 ≥ caps.min_interval_secs；查最近一条 ok 记录）
    let caps = caps_of(store);
    if caps.min_interval_secs > 0 {
        let last = store.bili_write_last_ts();
        if last > 0 && now.saturating_sub(last) < caps.min_interval_secs {
            audit(store, &OwnedTarget::placeholder(), chat_id, now, "none", "limited", "写间隔不足");
            return WriteOutcome::skipped("none", "写间隔不足");
        }
    }
    // 3) 当日计数（0 点起 status='ok'）——全满 → 跳过（仍零触网）
    let since = midnight_ts(now);
    let comment_room = store.bili_write_today_count("comment", since) < caps.comment;
    let like_room = store.bili_write_today_count("like", since) < caps.like;
    if !comment_room && !like_room {
        audit(store, &OwnedTarget::placeholder(), chat_id, now, "none", "limited", "当日限额已满");
        return WriteOutcome::skipped("none", "限额已满");
    }
    // 4) 解析目标（b23 短链先 resolve 再二次 parse；非视频/失败 → 跳过，不写）
    let Some(t) = resolve_target(client, text).await else {
        return WriteOutcome::skipped("none", "非视频目标");
    };
    // 5) 评论优先（§11.2 生成链）；不可用/非风控失败退点赞兜底（同事件单写）
    if comment_room {
        let txt = gen_comment(state, &t, chat_id, now).await;
        if let Some(txt) = txt {
            match client.comment_video(t.aid, csrf.as_str(), &txt).await {
                Ok(()) => {
                    audit(store, &t, chat_id, now, "comment", "ok", "");
                    return WriteOutcome::executed("comment");
                }
                Err(e) => {
                    let risk = is_risk(&e);
                    audit(store, &t, chat_id, now, "comment", "failed", &e.to_string());
                    if risk {
                        auto_stop(store, &e);
                        return WriteOutcome::skipped("comment", "风控停写");
                    }
                    // 非风控失败 → 退点赞（同事件一条写）
                }
            }
        }
    }
    // 点赞（评论未尝试 / LLM 缺 / 非风控失败退路）
    if !like_room {
        audit(store, &t, chat_id, now, "none", "limited", "点赞限额已满");
        return WriteOutcome::skipped("none", "限额已满");
    }
    match client.like_video(t.aid, csrf.as_str()).await {
        Ok(()) => {
            audit(store, &t, chat_id, now, "like", "ok", "");
            WriteOutcome::executed("like")
        }
        Err(e) => {
            let risk = is_risk(&e);
            audit(store, &t, chat_id, now, "like", "failed", &e.to_string());
            if risk {
                auto_stop(store, &e);
                WriteOutcome::skipped("like", "风控停写")
            } else {
                WriteOutcome::skipped("like", "发送失败")
            }
        }
    }
}

/// 解析文本中的视频目标并 fetch 元数据（b23 → resolve → 二次 parse；非视频/失败 → None）。
async fn resolve_target(client: &BiliClient, text: &str) -> Option<OwnedTarget> {
    let final_text = if let Some(code) = crate::bilibili::extract_b23(text) {
        client.resolve_b23(&code).await.ok()?
    } else {
        text.to_string()
    };
    let (id, is_aid) = match crate::bilibili::parse_targets(&final_text)? {
        BiliTarget::Video { id, is_aid } => (id, is_aid),
        BiliTarget::Live { .. } => return None, // 写操作仅视频（§11.1 场景）
    };
    let card = client.fetch_video(&id, is_aid).await.ok()?;
    Some(OwnedTarget {
        aid: card.aid,
        uid: card.uid,
        label: id,
        title: card.title,
        up: card.up,
    })
}

/// §11.4 风控码判定（412/-352/-500 → RiskControl；-101 → AuthExpired）。
fn is_risk(e: &BiliWriteError) -> bool {
    matches!(e, BiliWriteError::RiskControl(_) | BiliWriteError::AuthExpired(_))
}

/// §11.4 自动停写：关开关 + 记原因（面板 GET 端点回显 banner，owner 可恢复）。
fn auto_stop(store: &ConfigRepo, e: &BiliWriteError) {
    let _ = store.set_raw(WRITE_ENABLED_KEY, "0");
    let _ = store.set_raw(WRITE_AUTO_STOP_KEY, &e.to_string());
    tracing::warn!("B5 风控停写：{e}（bili_write_enabled 已自动关闭，面板可恢复）");
}

/// 审计落库（§11.2 字段：ts/action/bvid/uid/chat_id/status/error ≤120 字摘要；chat_id 截 24 字脱敏，不含凭据）。
fn audit(store: &ConfigRepo, t: &OwnedTarget, chat_id: &str, now: i64, action: &str, status: &str, error: &str) {
    let err: String = error.chars().take(120).collect();
    let cid: String = chat_id.chars().take(24).collect();
    let uid = t.uid.to_string();
    store.bili_write_insert(now, action, &t.label, &uid, &cid, status, &err);
}

/// 评论生成（§11.2 链）：人格摘要（前 300 字）+ 心情 → 当前对话 LLM（llm_permits 共享容量）
/// → 出站清洗脱敏 → 截断 80 字。LLM 未配置/失败/清洗后空 → None（调用方退化点赞）。
async fn gen_comment(state: &AppState, t: &OwnedTarget, chat_id: &str, now: i64) -> Option<String> {
    let llm = state.llm.read().await.clone()?;
    let _permit = state.llm_permits.acquire().await;
    let persona: String = state.policies.read_persona().chars().take(300).collect();
    let (_, _, mood) = state.mood_view().await;
    let messages = [
        ChatTurn {
            role: "system",
            content: format!(
                "你是 yuwo 的 B 站用户（人格：{persona}），当前心情：{mood}。给刚在群里被分享的 B 站视频写一条口语化短评。只输出评论正文（40 字内），不要引号、不要解释、不自称 AI。",
            ),
        },
        ChatTurn {
            role: "user",
            content: format!("视频：《{}》 UP：{}", t.title, t.up),
        },
    ];
    let (raw, usage) = llm.complete_with_usage(&messages).await.ok()?;
    let cfg = state.cfg.read().await.clone();
    let cleaned = state
        .policies
        .read_cleaning()
        .apply(&raw, &[cfg.app_secret.as_str(), cfg.llm_api_key.as_str()])
        .trim()
        .to_string();
    state.store.token_insert(
        chat_id,
        "bili_write",
        &cfg.llm_model,
        usage.prompt_tokens,
        usage.completion_tokens,
        usage.no_usage,
        now,
    );
    if cleaned.is_empty() {
        return None;
    }
    Some(cleaned.chars().take(80).collect())
}

/// GET /api/bili/write 视图（面板 B 站卡写操作区；§11.3 缺 jct 禁用提示面）。
#[derive(serde::Serialize)]
pub struct WriteView {
    pub enabled: bool,
    /// §11.3：当前凭据是否含 bili_jct（写操作可用面）。
    pub jct_present: bool,
    /// §11.4 自动停写标记 + 原因（None = 未停写）。
    pub auto_stopped: Option<String>,
    pub caps: Caps,
    pub today_like: i64,
    pub today_comment: i64,
    pub last_ts: i64,
}

pub fn write_view(store: &ConfigRepo, now: i64) -> WriteView {
    let since = midnight_ts(now);
    WriteView {
        enabled: is_enabled(store),
        jct_present: store
            .get_raw("bili_cookie")
            .and_then(|c| crate::bilibili::extract_bili_jct(&c))
            .is_some(),
        auto_stopped: store.get_raw(WRITE_AUTO_STOP_KEY),
        caps: caps_of(store),
        today_like: store.bili_write_today_count("like", since),
        today_comment: store.bili_write_today_count("comment", since),
        last_ts: store.bili_write_last_ts(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每测试独立目录（并行测试互不干扰；含纳秒戳防同 pid 并发）。
    fn tmp_store(tag: &str) -> ConfigRepo {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir()
            .join(format!("yuwo-biliwrite-{}-{}-{}", tag, std::process::id(), nanos));
        std::fs::create_dir_all(&dir).unwrap();
        ConfigRepo::open(dir.to_str().unwrap()).unwrap()
    }

    /// §11.2 判定面（纯函数，不触网）：midnight 对齐 / caps 越界回落 / 开关三态。
    #[test]
    fn caps_and_midnight_matrix() {
        let store = tmp_store("caps");
        assert!(!is_enabled(&store), "缺省关");
        store.set_raw(WRITE_ENABLED_KEY, "1").unwrap();
        assert!(is_enabled(&store));
        store.set_raw(WRITE_ENABLED_KEY, "true").unwrap();
        assert!(is_enabled(&store));
        store.delete_raw(WRITE_ENABLED_KEY).unwrap();
        assert!(!is_enabled(&store));
        // caps 缺省
        assert_eq!(caps_of(&store), DEFAULT_CAPS);
        // 自定义
        store.set_raw(WRITE_CAPS_KEY, r#"{"comment":5,"like":20,"min_interval_secs":900}"#).unwrap();
        assert_eq!(caps_of(&store), Caps { comment: 5, like: 20, min_interval_secs: 900 });
        // 越界逐个回落
        store.set_raw(WRITE_CAPS_KEY, r#"{"comment":99,"like":-1}"#).unwrap();
        assert_eq!(caps_of(&store), DEFAULT_CAPS, "越界字段回落默认");
        // 损坏 JSON → 默认
        store.set_raw(WRITE_CAPS_KEY, "not-json").unwrap();
        assert_eq!(caps_of(&store), DEFAULT_CAPS);
        // midnight：≤ now 且差 < 86400（本地零点）；幂等（本地零点 = 自身）
        let now = 1_760_000_000_i64;
        let m = midnight_ts(now);
        assert!(m <= now && now - m < 86400, "midnight {m} now {now}");
        assert_eq!(midnight_ts(m), m, "幂等");
    }

    /// §11.3：缺 jct 面（write_view.jct_present 三态）。
    #[test]
    fn jct_present_gate() {
        let store = tmp_store("jct");
        assert!(!write_view(&store, 1_760_000_000).jct_present, "无 cookie → 缺 jct");
        store.set_raw("bili_cookie", "SESSDATA=abc; DedeUserID=1").unwrap();
        assert!(!write_view(&store, 1_760_000_000).jct_present, "无 bili_jct → 缺 jct");
        store.set_raw("bili_cookie", "SESSDATA=abc; bili_jct=JCT").unwrap();
        assert!(write_view(&store, 1_760_000_000).jct_present, "含 bili_jct → 可用");
    }
}
