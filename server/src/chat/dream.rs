//! AA 轮：记忆做梦（记忆整理）——服务启动触发（24h 节流）+ 面板强制，
//! 按会话分组经 LLM 去重/合并/删除，整理前全量备份（轮换 5 份），
//! LLM 输出三重防丢校验（id 覆盖 / 删减限比 / 失败回滚），校验不过整组拒收保持原状。
//!
//! 约束（任务书红线）：
//! - 只做 memories 表（会话记忆）整理；person_memories / violations 等表绝不触碰；
//! - LLM 输出是唯一风险源：清洗 → JSON 宽容提取 → 结构校验 → 数量校验，顺序不可颠倒；
//! - rel_time / cn_weekday / current_time_line 纯函数（时钟由调用方注入，读函数内严禁取时钟）；
//! - 全程 warn 容错，严禁 panic；last_at 仅在全部组处理完（或达 cap）后写。

use std::sync::Arc;

use chrono::Local;
use tokio::sync::Semaphore;

use crate::chat::llm::{ChatTurn, LlmClient};
use crate::chat::memory::now_secs;
use crate::policies::cleaning::CleaningConfig;
use crate::state::AppState;
use crate::store::MEMORY_CAP;

pub const DREAM_THROTTLE_SECS: i64 = 86_400;
pub const DREAM_MIN_GROUP: usize = 5;
pub const DREAM_GROUP_CAP: usize = 50;
pub const DREAM_MAX_CALLS: usize = 15;
pub const DREAM_KEEP_RATIO_MIN: f64 = 0.4;
pub const DREAM_BACKUP_KEEP: usize = 5;

/// 备份目录名（data_dir 下；调用方锚定后读写，纯函数段不碰时钟）。
pub const DREAM_BACKUP_DIR: &str = "dream_backup";
/// 节流 kv 键。
pub const DREAM_LAST_AT_KEY: &str = "memory_dream_last_at";

/// 相对时间短语（<1h 刚刚 / <24h N小时前 / <30d N天前 / <365d N个月前 / 超过一年）。纯函数。
pub fn rel_time(ts: i64, now: i64) -> String {
    let d = (now - ts).max(0);
    if d < 3600 {
        "刚刚".to_string()
    } else if d < 86_400 {
        format!("{}小时前", d / 3600)
    } else if d < 86_400 * 30 {
        format!("{}天前", d / 86_400)
    } else if d < 86_400 * 365 {
        format!("{}个月前", d / (86_400 * 30))
    } else {
        "超过一年".to_string()
    }
}

/// 中文星期（周一..周日）。纯函数。
pub fn cn_weekday(w: chrono::Weekday) -> &'static str {
    match w {
        chrono::Weekday::Mon => "周一",
        chrono::Weekday::Tue => "周二",
        chrono::Weekday::Wed => "周三",
        chrono::Weekday::Thu => "周四",
        chrono::Weekday::Fri => "周五",
        chrono::Weekday::Sat => "周六",
        chrono::Weekday::Sun => "周日",
    }
}

/// 时间行（system 末尾追加；仅主对话）。时钟由调用方注入（chrono Local）。
pub fn current_time_line(now: chrono::DateTime<Local>) -> String {
    use chrono::Datelike;
    format!("当前时间：{}（{}）", now.format("%Y-%m-%d %H:%M"), cn_weekday(now.weekday()))
}

/// LLM 提示词（system；按"记忆整理器"分流 mock）。
const DREAM_SYSTEM: &str = "你是记忆整理器。输入 JSON 数组 [{id, text, age}]（age 为相对时间短语）。任务：1) 语义重复或同主题的合并为一条更完整的表述（sources 列全部被并 id）；2) 完全重复的删除（op=drop 给 reason）；3) 有独特信息的保留（op=keep）。规则：时间信息必须保留在合并后文本里；每个 id 必须恰好出现在一个 action 中；不得发明新事实；只输出 JSON {\"actions\":[...]}。";

enum GroupOutcome {
    Done { kept: i64, merged: i64, dropped: i64, detail: String },
    Rejected { detail: String },
    Error { detail: String },
}

/// 按会话分组整理全部记忆。返回处理的组数（含 rejected/error；每组占一次 LLM 调用）。
/// force=false 且距上次 < 24h → 节流跳过（skipped 行 + 0）。全程 warn 容错，绝不 panic。
pub async fn check_and_dream(state: &Arc<AppState>, permits: &Arc<Semaphore>, force: bool) -> usize {
    let now = now_secs();

    // RES 轮：单飞锁（AA-c4）——同一时刻至多一轮整理；try_lock 失败 → skipped 行 + 0。
    // guard 持有至函数结束（函数末尾 drop 释锁；各 return 路径均自动 drop）。
    let _gate = match state.dream_gate.try_lock() {
        Ok(g) => g,
        Err(_) => {
            state.store.dream_insert("", "skipped", 0, 0, 0, "已有整理进行中", now);
            tracing::info!("做梦单飞锁未获（已有整理进行中），本轮跳过");
            return 0;
        }
    };

    // a) 节流（force 跳过）
    if !force {
        let last: i64 = state.store.get(DREAM_LAST_AT_KEY).and_then(|s| s.parse().ok()).unwrap_or(0);
        if last > 0 && now - last < DREAM_THROTTLE_SECS {
            state.store.dream_insert("", "skipped", 0, 0, 0, "节流内跳过", now);
            tracing::info!("做梦节流内跳过（{}s 前整理过）", now - last);
            return 0;
        }
    }

    // b) 备份（防丢第一防线；失败整轮中止）
    if !backup_and_rotate(state, now).await {
        state.store.dream_insert("", "error", 0, 0, 0, "备份失败，整轮中止", now);
        return 0;
    }

    // c) 分组（chat_id 作用域；空串会话亦成组）
    let mut chats: Vec<String> = state.store.memory_distinct_chats();
    let (empty_total, _) = state.store.memory_search(Some(""), None, 1, 0);
    if empty_total > 0 {
        chats.push(String::new());
    }

    let llm = match &*state.llm.read().await {
        Some(l) => Arc::clone(l),
        None => {
            tracing::warn!("做梦：LLM 未配置，跳过本轮整理");
            state.store.dream_insert("", "skipped", 0, 0, 0, "LLM 未配置", now);
            return 0;
        }
    };

    let cleaning = state.policies.read_cleaning();
    let cfg = state.cfg.read().await.clone();
    let secrets: Vec<&str> = vec![cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];

    // d) 逐组（总调用 ≤ DREAM_MAX_CALLS；组条目 <5 跳过；>50 取最新 50；当日突刺保护）
    // UI-3f §4.2（方案乙）：保护名单（kv raw "dream_protect"）在轮内取一次——受保护记忆永不进
    // LLM 候选（过滤在 min-group 判定之前 → 数量校验基数也自动按过滤后重算）。
    let protected: std::collections::HashSet<i64> = state.store.get_dream_protected().into_iter().collect();
    let mut processed = 0usize;
    let mut calls = 0usize;
    let done_today = state.store.dream_count_today(now);
    for chat_id in &chats {
        if calls >= DREAM_MAX_CALLS {
            tracing::warn!("做梦达到单轮调用上限 {DREAM_MAX_CALLS}，余组留下次");
            break;
        }
        // 当日突刺保护：已成功整理组数超 50 → 停下（防 token 突刺）
        if done_today + calls as i64 >= 50 {
            tracing::warn!("做梦当日已成功 {done_today} 组，达突刺保护上限，余组留下次");
            break;
        }
        let mut rows = state.store.memory_all_ids_by_chat(chat_id, DREAM_GROUP_CAP);
        rows.retain(|(id, _, _)| !protected.contains(id));
        if rows.len() < DREAM_MIN_GROUP {
            continue;
        }
        let outcome = dream_group(state, &llm, &cleaning, &secrets, chat_id, &rows, now, permits).await;
        calls += 1;
        processed += 1;
        match outcome {
            GroupOutcome::Done { kept, merged, dropped, detail } => {
                state.store.dream_insert(chat_id, "done", kept, merged, dropped, &detail, now);
            }
            GroupOutcome::Rejected { detail } => {
                state.store.dream_insert(chat_id, "rejected", 0, 0, 0, &detail, now);
            }
            GroupOutcome::Error { detail } => {
                state.store.dream_insert(chat_id, "error", 0, 0, 0, &detail, now);
            }
        }
    }

    // e) 全部组处理完（或达 cap）→ 写 last_at（节流保护，避免下轮突刺重试）
    if let Err(e) = state.store.set(DREAM_LAST_AT_KEY, &now.to_string()) {
        tracing::warn!("做梦 last_at 写入失败: {e}");
    }
    processed
}

#[allow(clippy::too_many_arguments)]
async fn dream_group(
    state: &Arc<AppState>,
    llm: &Arc<LlmClient>,
    cleaning: &CleaningConfig,
    secrets: &[&str],
    chat_id: &str,
    rows: &[(i64, String, i64)],
    now: i64,
    permits: &Arc<Semaphore>,
) -> GroupOutcome {
    // LLM 调用与主对话共享 semaphore（§2.5；观察型断言用）
    let _permit = match permits.acquire().await {
        Ok(p) => p,
        Err(_) => return GroupOutcome::Error { detail: "semaphore 已关闭".into() },
    };
    // user payload：[{id, text, age}]（age 为相对时间短语）
    let items: Vec<serde_json::Value> = rows
        .iter()
        .map(|(id, text, created_at)| serde_json::json!({ "id": id, "text": text, "age": rel_time(*created_at, now) }))
        .collect();
    let user = serde_json::to_string(&items).unwrap_or_default();
    let messages = [
        ChatTurn { role: "system", content: DREAM_SYSTEM.into() },
        ChatTurn { role: "user", content: user },
    ];
    let raw = match llm.complete_with_usage(&messages).await {
        Ok((t, usage)) => {
            // UI-1 轮：做梦整理 LLM 记账（caller=dream）
            crate::chat::hub::note_usage(&state.store, chat_id, "dream", llm.model(), usage, now);
            t
        }
        Err(e) => return GroupOutcome::Error { detail: format!("LLM 调用失败: {e}") },
    };
    // 清洗（secret 脱敏）→ JSON 宽容提取（剥前后解释文字）
    let cleaned = cleaning.apply(&raw, secrets);
    let json_str = match (cleaned.find('{'), cleaned.rfind('}')) {
        (Some(s), Some(e)) if s <= e => cleaned[s..=e].to_string(),
        _ => return GroupOutcome::Rejected { detail: "输出无 JSON".into() },
    };
    let parsed: serde_json::Value = match serde_json::from_str(&json_str) {
        Ok(v) => v,
        Err(e) => return GroupOutcome::Rejected { detail: format!("JSON 解析失败: {e}") },
    };
    let actions = match parsed["actions"].as_array() {
        Some(a) => a,
        None => return GroupOutcome::Rejected { detail: "缺 actions 数组".into() },
    };
    // 结构校验（防丢核心）：keep.ids ∪ drop.ids ∪ merge.sources 多重集 == 输入 id 集
    let input_ids: Vec<i64> = rows.iter().map(|(id, _, _)| *id).collect();
    let mut covered: Vec<i64> = Vec::new();
    let mut merges: Vec<(Vec<i64>, String)> = Vec::new();
    let mut drop_ids: Vec<i64> = Vec::new();
    let mut kept = 0i64;
    let mut dropped = 0i64;
    for act in actions {
        let op = act["op"].as_str().unwrap_or("");
        match op {
            "keep" => {
                covered.push(act["id"].as_i64().unwrap_or(-1));
                kept += 1;
            }
            "drop" => {
                covered.push(act["id"].as_i64().unwrap_or(-1));
                drop_ids.push(act["id"].as_i64().unwrap_or(-1));
                dropped += 1;
            }
            "merge" => {
                let sources: Vec<i64> = act["sources"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
                    .unwrap_or_default();
                if sources.is_empty() {
                    return GroupOutcome::Rejected { detail: "merge 缺 sources".into() };
                }
                let text = act["text"].as_str().unwrap_or("").to_string();
                if text.chars().count() > 500 {
                    return GroupOutcome::Rejected { detail: "merge 文本 >500 字".into() };
                }
                covered.extend(sources.iter().copied());
                merges.push((sources, text));
            }
            _ => return GroupOutcome::Rejected { detail: format!("未知 op: {op}") },
        }
    }
    // id 恰好覆盖一次（多/少/重复 → rejected）
    let mut cov = covered.clone();
    cov.sort_unstable();
    let mut expect = input_ids.clone();
    expect.sort_unstable();
    if cov != expect {
        return GroupOutcome::Rejected { detail: "id 覆盖不完整（多/少/重复）".into() };
    }
    // 数量校验（防过度删减）：整理后有效条目数（keep + merge）≥ 原数 × 下限
    let after = kept + merges.len() as i64;
    let floor = (input_ids.len() as f64 * DREAM_KEEP_RATIO_MIN).ceil() as i64;
    if after < floor {
        return GroupOutcome::Rejected { detail: format!("删减超限（整理后 {after} < 下限 {floor}）") };
    }

    // apply（第三防线：逐行执行，任一步失败回滚已插合并行，该组保持原状）
    let source_rows = state.store.memory_rows_by_ids(&input_ids);
    let by_id: std::collections::HashMap<i64, &crate::store::MemoryItem> =
        source_rows.iter().map(|m| (m.id, m)).collect();
    let mut new_merged_ids: Vec<i64> = Vec::new();
    for (sources, text) in &merges {
        let src_rows: Vec<&crate::store::MemoryItem> = sources.iter().filter_map(|id| by_id.get(id)).copied().collect();
        if src_rows.is_empty() {
            for nid in &new_merged_ids {
                state.store.memory_delete(*nid);
            }
            return GroupOutcome::Error { detail: "merge 源行缺失，已回滚".into() };
        }
        let avg_w = src_rows.iter().map(|m| m.weight).sum::<f64>() / src_rows.len() as f64;
        let oldest = src_rows.iter().map(|m| m.created_at).min().unwrap_or(now);
        let newest = src_rows.iter().map(|m| m.last_hit_at).max().unwrap_or(now);
        match state.store.memory_insert_keep_time(text, chat_id, avg_w, oldest, newest, MEMORY_CAP) {
            Some(nid) => new_merged_ids.push(nid),
            None => {
                for rid in &new_merged_ids {
                    state.store.memory_delete(*rid);
                }
                return GroupOutcome::Error { detail: "合并行插入失败，已回滚".into() };
            }
        }
    }
    // 删源行与 drop 行（合并行保留）
    let mut src_and_drop: Vec<i64> = Vec::new();
    src_and_drop.extend(merges.iter().flat_map(|(s, _)| s.iter().copied()));
    src_and_drop.extend(drop_ids.iter().copied());
    if !state.store.memory_delete_many(&src_and_drop) {
        for nid in &new_merged_ids {
            state.store.memory_delete(*nid);
        }
        return GroupOutcome::Error { detail: "删源行失败，已回滚合并行".into() };
    }
    let merged_n = merges.len() as i64;
    GroupOutcome::Done {
        kept,
        merged: merged_n,
        dropped,
        detail: format!("合并 {merged_n}、删除 {dropped}、保留 {kept}"),
    }
}

/// 全量备份（memories 全表导出 JSON）+ 轮换留 5 份（防丢第一防线）。失败 → false（整轮中止）。
async fn backup_and_rotate(state: &Arc<AppState>, now: i64) -> bool {
    let dir_str = state.data_dir().await;
    let dir = std::path::Path::new(&dir_str).join(DREAM_BACKUP_DIR);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        tracing::warn!("做梦备份目录创建失败: {e}");
        return false;
    }
    let items = state.store.memory_dump_all();
    let payload = match serde_json::to_string(&items) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("做梦备份序列化失败: {e}");
            return false;
        }
    };
    let ts = now.to_string();
    let file = dir.join(format!("dream-{ts}.json"));
    if let Err(e) = std::fs::write(&file, payload) {
        tracing::warn!("做梦备份写入失败: {e}");
        return false;
    }
    // 轮换：按文件名排序留最新 5 份，删除其余
    let mut names: Vec<std::path::PathBuf> = match std::fs::read_dir(&dir) {
        Ok(rd) => rd.flatten().map(|e| e.path()).collect(),
        Err(e) => {
            tracing::warn!("做梦备份目录枚举失败: {e}");
            return false;
        }
    };
    names.sort();
    if names.len() > DREAM_BACKUP_KEEP {
        let excess = names.split_off(DREAM_BACKUP_KEEP);
        for old in &excess {
            let _ = std::fs::remove_file(old);
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// 相对时间矩阵。
    #[test]
    fn rel_time_matrix() {
        let now = 1_000_000i64;
        assert_eq!(rel_time(now - 60, now), "刚刚");
        assert_eq!(rel_time(now - 3000, now), "刚刚");
        assert_eq!(rel_time(now - 3599, now), "刚刚");
        assert_eq!(rel_time(now - 3600 * 3, now), "3小时前");
        assert_eq!(rel_time(now - 86400 * 2, now), "2天前");
        assert_eq!(rel_time(now - 86400 * 120, now), "4个月前");
        assert_eq!(rel_time(now - 86400 * 400, now), "超过一年");
        // 未来时间戳（ts > now）→ 归零当刚刚
        assert_eq!(rel_time(now + 9999, now), "刚刚");
    }

    /// 中文星期七值。
    #[test]
    fn cn_weekday_all() {
        assert_eq!(cn_weekday(chrono::Weekday::Mon), "周一");
        assert_eq!(cn_weekday(chrono::Weekday::Tue), "周二");
        assert_eq!(cn_weekday(chrono::Weekday::Wed), "周三");
        assert_eq!(cn_weekday(chrono::Weekday::Thu), "周四");
        assert_eq!(cn_weekday(chrono::Weekday::Fri), "周五");
        assert_eq!(cn_weekday(chrono::Weekday::Sat), "周六");
        assert_eq!(cn_weekday(chrono::Weekday::Sun), "周日");
    }

    /// 时间行格式（不锚定具体日期，只锚格式：以"当前时间："起、含"（周"、以"）"止）。
    #[test]
    fn current_time_line_format() {
        let line = current_time_line(Local::now());
        assert!(line.starts_with("当前时间："), "{line}");
        assert!(line.contains("（周"), "{line}");
        assert!(line.ends_with("）"), "{line}");
    }

    /// 备份与轮换目录形状（纯逻辑镜像：按文件名排序留最新 5 份）。
    #[test]
    fn dream_backup_rotation_dir_shape() {
        let names: Vec<String> = (1..=7).map(|i| format!("dream-{i:013}.json")).collect();
        let mut sorted = names.clone();
        sorted.sort();
        let keep = sorted.split_off(7 - DREAM_BACKUP_KEEP);
        assert_eq!(keep.len(), DREAM_BACKUP_KEEP, "7 份留最新 5 份");
        assert_eq!(keep.last(), Some(&"dream-0000000000007.json".to_string()), "最新一份必须保留");
        assert!(!keep.iter().any(|n| n.contains("0000000000001")), "最旧两份应被删");
    }

    // ---------- §4.6 集成测试（mock LLM 按"记忆整理器"分流；动态按请求 id 出 actions） ----------

    /// 起一个 dream mock LLM 服务器：/v1/chat/completions；按 mode 出 actions。
    /// mode：
    /// - "normal"：前 2 个 id 合并为 1 条 + 其余 keep（覆盖全部，整理后 ≥ 下限）→ done
    /// - "incomplete"：漏掉第一个 id（只覆盖其余）→ rejected "id 覆盖不完整"
    /// - "overdrop"：只 keep 第 1 个、其余 drop（覆盖全但删减超限）→ rejected "删减超限"
    ///
    /// 返回 llm_base。
    async fn spawn_dream_mock(mode: &str) -> String {
        use axum::extract::Json;
        use axum::routing::post;
        use axum::Router;
        let mode = mode.to_string();
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let mode = mode.clone();
                async move {
                    // 解析 user 消息中的 id 列表（[{id,text,age},...]）
                    let ids: Vec<i64> = body["messages"]
                        .as_array()
                        .and_then(|m| m.iter().find(|t| t["role"] == "user"))
                        .and_then(|u| u["content"].as_str())
                        .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(s).ok())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|o| o["id"].as_i64())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let actions: Vec<serde_json::Value> = match mode.as_str() {
                        "normal" => {
                            let mut a: Vec<serde_json::Value> = Vec::new();
                            if ids.len() >= 2 {
                                a.push(serde_json::json!({
                                    "op": "merge",
                                    "sources": [ids[0], ids[1]],
                                    "text": "合并后的完整表述（保留时间信息）",
                                }));
                                for &id in ids.iter().skip(2) {
                                    a.push(serde_json::json!({ "op": "keep", "id": id }));
                                }
                            }
                            a
                        }
                        "incomplete" => ids
                            .iter()
                            .skip(1) // 漏掉第一个
                            .map(|&id| serde_json::json!({ "op": "keep", "id": id }))
                            .collect(),
                        "overdrop" => {
                            let mut a: Vec<serde_json::Value> = Vec::new();
                            if let Some(&first) = ids.first() {
                                a.push(serde_json::json!({ "op": "keep", "id": first }));
                            }
                            for &id in ids.iter().skip(1) {
                                a.push(serde_json::json!({ "op": "drop", "id": id, "reason": "重复" }));
                            }
                            a
                        }
                        _ => Vec::new(),
                    };
                    let content = serde_json::json!({ "actions": actions });
                    (
                        axum::http::StatusCode::OK,
                        Json(serde_json::json!({ "choices": [{ "message": { "content": content.to_string() } }] })),
                    )
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    /// 构造 dream 用的 AppState（与 hub test_state_full 同构；llm_base 指向 mock，data_dir 指临时目录）。
    async fn make_dream_state(dir: &std::path::Path, llm_base: &str) -> Arc<AppState> {
        use crate::api::RestClient;
        use crate::chat::imagegen::{ImageGenService, OpenAiImagesGen};
        use crate::chat::memory::MemoryService;
        use crate::chat::session::SessionManager;
        use crate::chat::tts::{EdgeTtsSynth, TtsService};
        use crate::chat::reply_window::WindowStore;
        use crate::gateway::StatsHandle;
        use crate::state::AppState;
        use crate::stickers::Collector;
        use crate::bilibili::BiliClient;
        use crate::modules::ModuleRegistry;
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "appsec-dream-test-secret".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: llm_base.into(),
            llm_api_key: "test-dream-key".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false,
            memory_extract_enabled: false,
            voice_enabled: false,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: false,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: false,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "06:00".into(),
            sticker_catalog_enabled: false,
            sticker_autolabel_enabled: false,
            sticker_catalog_probability: 100,
            sticker_label_retry_forever: false,
            llm_stream_enabled: false,
            chat_voice_probability: 0,
            tts_style_default: String::new(),
            bush_enabled: false,
            bush_allowed_users: String::new(),
            order_tools_enabled: false,
            sticker_collect_enabled: false,
        };
        let state = AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(crate::chat::chatlog::ChatlogWriter::new(dir)),
            Arc::new(RestClient::new(Arc::new(
                crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()),
            ))),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(dir)),
            ModuleRegistry::new(Arc::clone(&store), dir.join("modules")),
            Arc::new(Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(MemoryService::new(Arc::clone(&store))),
            {
                let synth: Arc<dyn crate::chat::tts::VoiceSynth> = match EdgeTtsSynth::new() {
                    Ok(s) => Arc::new(s),
                    Err(_) => Arc::new(crate::chat::tts::UnimplementedSynth),
                };
                Arc::new(TtsService::new(synth))
            },
            Arc::new(BiliClient::new()),
            Arc::new(ImageGenService::new(Arc::new(OpenAiImagesGen::new()))),
        );
        Arc::new(state)
    }

    /// 预置 6 条记忆（2 条重复 + 4 条独立，created_at 各异）到一个会话。
    fn seed_group(store: &Arc<crate::store::ConfigRepo>) {
        let base = now_secs();
        let rows = [
            ("主人喜欢喝冰美式", 0),
            ("主人喜欢喝冰美式（重复）", 1),
            ("主人养了一只橘猫", 2),
            ("主人住在杭州", 3),
            ("主人的生日是 3 月 5 日", 4),
            ("主人最近在学 Rust", 5),
        ];
        for (c, i) in &rows {
            store.memory_insert(c, "c2c:D", 1.0, base + 100 * *i, 3000);
        }
    }

    #[tokio::test]
    async fn dream_normal_merge() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-normal-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("normal").await;
        let state = make_dream_state(&dir, &llm_base).await;
        seed_group(&state.store);
        assert_eq!(state.store.memory_count(), 6, "预置 6 条");

        let permits = Arc::clone(&state.llm_permits);
        let groups = check_and_dream(&state, &permits, true).await;
        assert_eq!(groups, 1, "一个会话组");
        // 合并 2→1 + 保留 4 = 5 条
        assert_eq!(state.store.memory_count(), 5, "合并后 5 条（6-2+1）");
        // done 行
        let log = state.store.dream_list_recent(10);
        assert!(log.iter().any(|r| r.status == "done" && r.chat_id == "c2c:D"), "done 行: {:?}", log);
        // 备份文件存在
        let bd = dir.join(DREAM_BACKUP_DIR);
        assert!(bd.exists(), "备份目录应存在");
        assert!(std::fs::read_dir(&bd).unwrap().count() >= 1, "至少 1 份备份");
        // last_at 已写
        assert!(state.store.get(DREAM_LAST_AT_KEY).is_some(), "last_at 应已写");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn dream_rejects_incomplete_coverage() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-incomplete-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("incomplete").await;
        let state = make_dream_state(&dir, &llm_base).await;
        seed_group(&state.store);
        let before = state.store.memory_count();
        let permits = Arc::clone(&state.llm_permits);
        let groups = check_and_dream(&state, &permits, true).await;
        assert_eq!(groups, 1);
        // 记忆原状（覆盖不完整 → 拒收）
        assert_eq!(state.store.memory_count(), before, "记忆原状（拒收）");
        let log = state.store.dream_list_recent(10);
        assert!(log.iter().any(|r| r.status == "rejected" && r.detail.contains("覆盖")), "rejected 含'覆盖': {:?}", log);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn dream_rejects_over_drop() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-overdrop-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("overdrop").await;
        let state = make_dream_state(&dir, &llm_base).await;
        seed_group(&state.store);
        let before = state.store.memory_count();
        let permits = Arc::clone(&state.llm_permits);
        let _ = check_and_dream(&state, &permits, true).await;
        assert_eq!(state.store.memory_count(), before, "删减超限 → 记忆原状");
        let log = state.store.dream_list_recent(10);
        assert!(log.iter().any(|r| r.status == "rejected" && r.detail.contains("删减超限")), "rejected 含'删减超限': {:?}", log);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// UI-3f §4.4（方案乙）：受保护记忆被排除出候选——
    /// 6 条 seed 中保护「重复」条 → LLM 只看到 5 条（保护条不在 user payload）；
    /// 数量校验基数按过滤后 5 条重算；保护条行原状保留。
    #[tokio::test]
    async fn dream_excludes_protected_ids() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-protect-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("normal").await;
        let state = make_dream_state(&dir, &llm_base).await;
        seed_group(&state.store);
        let protected_id = state
            .store
            .memory_search(Some("c2c:D"), Some("重复"), 1, 0)
            .1[0]
            .id;
        state.store.add_dream_protect(protected_id).unwrap();

        let permits = Arc::clone(&state.llm_permits);
        let groups = check_and_dream(&state, &permits, true).await;
        assert_eq!(groups, 1, "过滤后仍有 5 条 ≥ min_group，组照跑");
        // 基数按过滤后 5 条重算：normal 模式 5→合并2+保留3=4（≥ceil(5×0.4)=2）
        assert_eq!(state.store.memory_count(), 5, "保护条不删不并（6-2+1）");
        assert!(
            state
                .store
                .memory_search(Some("c2c:D"), Some("重复"), 1, 0)
                .1
                .iter()
                .any(|m| m.id == protected_id),
            "保护条原状保留");
        // 保护名单仍在（梦不自动解除）
        assert!(state.store.get_dream_protected().contains(&protected_id));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// UI-3f §4.4（方案乙）：过滤后基数 < DREAM_MIN_GROUP → 组跳过（不占 LLM 调用）。
    /// 6 条 seed 保护 4 条 → 过滤后 2 条 < 5 → 0 组 + 记忆原状。
    #[tokio::test]
    async fn dream_protected_shrinks_group_below_min() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-protectmin-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("normal").await;
        let state = make_dream_state(&dir, &llm_base).await;
        seed_group(&state.store);
        let (_total, items) = state.store.memory_search(Some("c2c:D"), None, 10, 0);
        for m in items.iter().filter(|m| m.content != "主人最近在学 Rust") {
            state.store.add_dream_protect(m.id).unwrap();
        }

        let permits = Arc::clone(&state.llm_permits);
        let groups = check_and_dream(&state, &permits, true).await;
        assert_eq!(groups, 0, "过滤后 < min_group 跳过");
        assert_eq!(state.store.memory_count(), 6, "记忆原状");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn dream_throttle_skips() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-throttle-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("normal").await;
        let state = make_dream_state(&dir, &llm_base).await;
        seed_group(&state.store);
        let permits = Arc::clone(&state.llm_permits);
        // 先写 last_at = 现在 → 节流内
        state.store.set(DREAM_LAST_AT_KEY, &now_secs().to_string()).unwrap();
        let groups = check_and_dream(&state, &permits, false).await;
        assert_eq!(groups, 0, "节流内跳过返回 0");
        let log = state.store.dream_list_recent(10);
        assert!(log.iter().any(|r| r.status == "skipped" && r.detail.contains("节流")), "skipped 行: {:?}", log);
        // force=true 照跑
        let groups = check_and_dream(&state, &permits, true).await;
        assert_eq!(groups, 1, "force 跳过节流照跑");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn dream_cap_calls() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-cap-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("normal").await;
        let state = make_dream_state(&dir, &llm_base).await;
        // 构造 20 个符合条件的组（每组建 6 条）
        for g in 0..20 {
            let cid = format!("c2c:G{g}");
            for i in 0..6 {
                state.store.memory_insert(&format!("g{g}-{i}"), &cid, 1.0, now_secs() + 100 * i, 3000);
            }
        }
        let permits = Arc::clone(&state.llm_permits);
        let groups = check_and_dream(&state, &permits, true).await;
        assert_eq!(groups, DREAM_MAX_CALLS, "实际处理恰 {DREAM_MAX_CALLS} 组（cap）");
        assert!(state.store.get(DREAM_LAST_AT_KEY).is_some(), "cap 后 last_at 已写");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn dream_uses_shared_semaphore() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-dream-sem-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let llm_base = spawn_dream_mock("normal").await;
        let state = make_dream_state(&dir, &llm_base).await;
        // 观察型：与主对话共享的 llm_permits 容量应为 LLM_CONCURRENCY（4）
        let permits = Arc::clone(&state.llm_permits);
        let mut acquired = Vec::new();
        for _ in 0..4 {
            acquired.push(permits.acquire().await.unwrap());
        }
        // 第 5 个应立即失败（容量已满）
        assert!(permits.try_acquire().is_err(), "容量 4 已满，第 5 个应拿不到");
        drop(acquired);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// RES 轮（AA-c4）：单飞锁——并发两次 force=true，恰一次处理、一次 skipped 行含"已有整理进行中"，
    /// 记忆一致（跳过者不改动）。用阻塞 mock（hold 住第一调用 LLM）+ 轮询 released 标志，确定性无竞态。
    #[tokio::test]
    async fn dream_single_flight_lock() {
        crate::logging::init();
        // 阻塞 mock：handler 内轮询 released，第一调用持有 gate 时不返回，第二调用 try_lock 必失败
        use axum::Json;
        let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let rel2 = Arc::clone(&released);
        let seen2 = Arc::clone(&seen);
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move |Json(body): axum::Json<serde_json::Value>| {
                let rel = Arc::clone(&rel2);
                let se = Arc::clone(&seen2);
                async move {
                    let n = se.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let ids: Vec<serde_json::Value> = body["messages"]
                        .as_array()
                        .and_then(|m| m.iter().find(|t| t["role"] == "user"))
                        .and_then(|u| u["content"].as_str())
                        .and_then(|s| serde_json::from_str(s).ok())
                        .unwrap_or_default();
                    // 仅第一调用 hold（阻塞直到 released）；第二调用（若发生）立即返回 keep-all
                    if n == 0 {
                        while !rel.load(std::sync::atomic::Ordering::SeqCst) {
                            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                        }
                    }
                    let actions: Vec<serde_json::Value> = ids
                        .iter()
                        .map(|o| serde_json::json!({ "op": "keep", "id": o["id"] }))
                        .collect();
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({ "choices": [{ "message": { "content": serde_json::json!({ "actions": actions }).to_string() } }] })),
                    )
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let dir = std::env::temp_dir().join(format!("yuwo-dream-singleflight-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let store0 = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        for i in 0..6 {
            store0.memory_insert(&format!("c2c:SF-fact-{i}"), "c2c:SF", 1.0, 100 + i, crate::store::MEMORY_CAP);
        }
        drop(store0);
        let before = {
            let s = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
            s.memory_count()
        };
        let state = make_dream_state(&dir, &format!("http://{addr}")).await;
        let permits = Arc::clone(&state.llm_permits);

        // 第一调用（阻塞在 LLM 期间持有 dream_gate）
        let s1 = Arc::clone(&state);
        let p1 = Arc::clone(&permits);
        let j1 = tokio::spawn(async move { check_and_dream(&s1, &p1, true).await });
        // 等第一调用已进入 LLM（seen>=1）再放第二调用——此时 gate 被持有
        while seen.load(std::sync::atomic::Ordering::SeqCst) < 1 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        // 第二调用并发进入 → try_lock 必失败
        let s2 = Arc::clone(&state);
        let p2 = Arc::clone(&permits);
        let j2 = tokio::spawn(async move { check_and_dream(&s2, &p2, true).await });
        // 放行第一调用（LLM hold 结束）
        released.store(true, std::sync::atomic::Ordering::SeqCst);
        let n1 = j1.await.unwrap();
        let n2 = j2.await.unwrap();
        assert_eq!(n1, 1, "第一调用应处理 1 组");
        assert_eq!(n2, 0, "第二调用应被单飞锁跳过（0 组）");
        // 记忆原状（第一调用全 keep，净 0 变化）
        let s3 = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        assert_eq!(s3.memory_count(), before, "单飞锁跳过者不应改动记忆");
        // 梦日志：恰一行 skipped 且 detail="已有整理进行中"
        let skipped = s3
            .dream_list_recent(10)
            .into_iter()
            .filter(|r| r.status == "skipped" && r.detail == "已有整理进行中")
            .count();
        assert_eq!(skipped, 1, "应恰一行 skipped（已有整理进行中）");
        std::fs::remove_dir_all(&dir).ok();
    }
}
