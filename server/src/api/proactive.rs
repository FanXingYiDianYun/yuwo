//! 主动消息：月度区间计算 + 无 msg_id/msg_seq 的主动发送。
//!
//! 官方约束：主动消息与被动消息同端点，但 body 严禁携带 msg_id / msg_seq
//!（连带 null 都不行，键必须缺席）；每会话每自然月 4 条，超限返回 code=40073001。

use crate::api::RestClient;
use crate::chat::session::ChatId;
use chrono::{Datelike, Local, TimeZone};

/// 本地时区当月区间：[月初 0 点, 下月初 0 点) 的 unix 秒 + "YYYY-MM" 标签。
/// 纯函数（now 决定一切）；12 月跨年分支显式处理。
pub fn month_range(now_secs: i64) -> (i64, i64, String) {
    let now_local = match Local.timestamp_opt(now_secs, 0) {
        chrono::LocalResult::Single(t) => t,
        _ => Local::now(),
    };
    let (year, month) = (now_local.year(), now_local.month());
    let start = Local
        .with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .map(|t| t.timestamp())
        .unwrap_or(0);
    // 下个月：12 月 → 次年 1 月
    let (next_year, next_month) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    let end = Local
        .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
        .single()
        .map(|t| t.timestamp())
        .unwrap_or(start);
    let label = format!("{year:04}-{month:02}");
    (start, end, label)
}

/// 主动发送：msg_type=0 纯文本；body 严禁 msg_id/msg_seq 键（主动消息不占被动窗口）。
pub async fn send_proactive(rest: &RestClient, chat: &ChatId, content: &str) -> Result<(), anyhow::Error> {
    let (path, _openid) = match chat {
        ChatId::Group(gid) => (format!("/v2/groups/{gid}/messages"), gid.clone()),
        ChatId::C2c(uid) => (format!("/v2/users/{uid}/messages"), uid.clone()),
    };
    // 注意：这里刻意不写 "msg_id"/"msg_seq" 键——序列化后两键必须缺席（连 null 都违规）
    let body = serde_json::json!({
        "msg_type": 0,
        "content": content,
    });
    rest.post(&path, &body).await.map(|_| ())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_range_contains_now_and_label_matches() {
        // 时区无关断言：now 必落在 [start, end)；label 与 Local 对 now 的 %Y-%m 一致
        let now = chrono::Local::now().timestamp();
        let (start, end, label) = month_range(now);
        assert!(start <= now && now < end, "now 应在 [start,end) 内");
        let expect = Local.timestamp_opt(now, 0).single().map(|t| t.format("%Y-%m").to_string()).unwrap();
        assert_eq!(label, expect);
    }

    #[test]
    fn month_range_length_is_one_calendar_month() {
        // 区间长度天数 ∈ 28..=31（不同月份/时区下都应如此）
        let now = chrono::Local::now().timestamp();
        let (start, end, _) = month_range(now);
        let days = (end - start) / 86400;
        assert!((28..=31).contains(&days), "月长应为 28~31 天，实际 {days}");
    }

    #[test]
    fn month_range_december_crosses_year() {
        // 12 月跨年：构造一个 12 月中的时间戳（2026-12-15T00:00:00Z = 1797244800）
        let dec_ts = 1797244800i64;
        let (start, end, label) = month_range(dec_ts);
        assert_eq!(label, "2026-12", "12 月标签");
        // start 应为 2026-12-01 本地 0 点（与 UTC 基准差不超过 1 天，容纳任意时区偏移）
        // 2026-12-01T00:00:00Z = 1796083200
        let dec1_utc = 1796083200i64;
        assert!((start - dec1_utc).abs() < 86400, "start 应在 12 月 1 日附近：{start} vs {dec1_utc}");
        // end 应为 2027-01-01 本地 0 点（2027-01-01T00:00:00Z = 1798761600）
        let jan1_utc = 1798761600i64;
        assert!((end - jan1_utc).abs() < 86400, "end 应在次年 1 月 1 日附近：{end} vs {jan1_utc}");
        assert!(end > start);
        // 跨年断言：end 所在年 = start 所在年 + 1（用 Local 反查）
        let start_y = Local.timestamp_opt(start, 0).single().map(|t| t.year()).unwrap();
        let end_y = Local.timestamp_opt(end, 0).single().map(|t| t.year()).unwrap();
        assert_eq!(end_y, start_y + 1, "12 月的 end 应跨年");
    }

    #[tokio::test]
    async fn send_proactive_body_has_no_msg_id_keys() {
        // mock messages 端点：断言 body 无 msg_id/msg_seq 键（连 null 都不许）、msg_type=0、content 原样
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen_users = std::sync::Arc::clone(&seen);
        let seen_groups = std::sync::Arc::clone(&seen);
        let app = axum::Router::new()
            .route(
                "/v2/users/{openid}/messages",
                axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                    let seen = std::sync::Arc::clone(&seen_users);
                    async move {
                        seen.lock().unwrap().push(body);
                        axum::Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            )
            .route(
                "/v2/groups/{openid}/messages",
                axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                    let seen = std::sync::Arc::clone(&seen_groups);
                    async move {
                        seen.lock().unwrap().push(body);
                        axum::Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let tokens = std::sync::Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let rest = RestClient::with_base(&format!("http://{addr}"), tokens);

        send_proactive(&rest, &ChatId::C2c("U123".into()), "主动问好").await.expect("c2c 发送应成功");
        send_proactive(&rest, &ChatId::Group("G123".into()), "群里冒个泡").await.expect("群发送应成功");

        let sends = seen.lock().unwrap();
        assert_eq!(sends.len(), 2);
        for (i, body) in sends.iter().enumerate() {
            assert!(body.get("msg_id").is_none(), "body[{i}] 不得含 msg_id 键: {body}");
            assert!(body.get("msg_seq").is_none(), "body[{i}] 不得含 msg_seq 键: {body}");
            let raw = serde_json::to_string(body).unwrap();
            assert!(!raw.contains("msg_id"), "序列化串不得出现 msg_id: {raw}");
            assert!(!raw.contains("msg_seq"), "序列化串不得出现 msg_seq: {raw}");
            assert_eq!(body["msg_type"], 0);
        }
        assert_eq!(sends[0]["content"], "主动问好");
        assert_eq!(sends[1]["content"], "群里冒个泡");
    }
}
