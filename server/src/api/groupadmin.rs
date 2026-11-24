//! 群管 API：群成员禁言（官方 restrict_chat_setting，60 QPM——调用方冷却兜底）。
//!
//! 约束：机器人需群管理员；最大禁言 30 天；仅可操作普通成员（官方层面防误禁高层）。

use crate::api::RestClient;
use crate::chat::session::ChatId;

/// 禁言群成员（duration_secs 上限 2592000=30 天由调用方 clamp）。
/// mute_expire_at 用 RFC3339 带时区（Local）。2xx → Ok；错误原样上抛（含官方 code）。
pub async fn mute_group_member(
    rest: &RestClient,
    group_openid: &str,
    member_openid: &str,
    duration_secs: i64,
) -> Result<(), anyhow::Error> {
    let expire = (chrono::Local::now() + chrono::Duration::seconds(duration_secs)).to_rfc3339();
    let body = serde_json::json!({
        "members": [
            { "op": "add", "member_openid": member_openid, "mute_expire_at": expire }
        ]
    });
    let _ = rest
        .post(&format!("/v2/groups/{group_openid}/restrict_chat_setting"), &body)
        .await?;
    Ok(())
}

/// 从 ChatId 取 group_openid（非 Group 返回 None）。
pub fn group_id_of(chat: &ChatId) -> Option<String> {
    match chat {
        ChatId::Group(g) => Some(g.clone()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::post;
    use axum::{Json, Router};
    use std::sync::Arc;

    #[tokio::test]
    async fn mute_body_shape_and_future_expire() {
        // mock：断言 body op/member_openid/mute_expire_at（可解析且在未来）
        let seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let seen2 = Arc::clone(&seen);
        let app = Router::new().route(
            "/v2/groups/{openid}/restrict_chat_setting",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({}))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let rest = RestClient::with_base(&format!("http://{addr}"), tokens);
        mute_group_member(&rest, "G1", "MEM1", 600).await.expect("应成功");
        let body = seen.lock().unwrap().last().unwrap().clone();
        let member = &body["members"][0];
        assert_eq!(member["op"], "add");
        assert_eq!(member["member_openid"], "MEM1");
        let expire = member["mute_expire_at"].as_str().unwrap();
        let parsed = chrono::DateTime::parse_from_rfc3339(expire).expect("mute_expire_at 应为 RFC3339");
        assert!(parsed > chrono::Local::now(), "禁言到期应在未来");
    }

    #[tokio::test]
    async fn mute_server_error_is_err() {
        let app = Router::new().route(
            "/v2/groups/{openid}/restrict_chat_setting",
            post(|| async { (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "boom") }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let rest = RestClient::with_base(&format!("http://{addr}"), tokens);
        assert!(mute_group_member(&rest, "G1", "MEM1", 600).await.is_err(), "500 应上抛 Err");
    }
}
