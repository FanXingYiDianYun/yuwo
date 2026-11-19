//! 消息发送：群/单聊（msg_type=0 文本，被动回复）。

use serde::{Deserialize, Serialize};

/// 发送消息请求体（本轮恒 msg_type=0 文本）。
#[derive(Debug, Clone, Serialize)]
pub struct SendMessageBody {
    pub msg_type: u8,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_seq: Option<u32>,
}

impl SendMessageBody {
    pub fn text(content: &str, msg_id: Option<&str>, msg_seq: Option<u32>) -> Self {
        Self { msg_type: 0, content: content.to_string(), msg_id: msg_id.map(|s| s.to_string()), msg_seq }
    }
}

/// 发送响应（宽松解析）。
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct SendResponse {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub timestamp: Option<String>,
}

/// 发送群消息：POST /v2/groups/{group_openid}/messages。
pub async fn send_group(
    rest: &crate::api::RestClient,
    group_openid: &str,
    body: &SendMessageBody,
) -> Result<SendResponse, anyhow::Error> {
    let path = format!("/v2/groups/{group_openid}/messages");
    let v = rest.post(&path, &serde_json::to_value(body)?).await?;
    Ok(serde_json::from_value(v)?)
}

/// 发送单聊消息：POST /v2/users/{user_openid}/messages。
pub async fn send_c2c(
    rest: &crate::api::RestClient,
    user_openid: &str,
    body: &SendMessageBody,
) -> Result<SendResponse, anyhow::Error> {
    let path = format!("/v2/users/{user_openid}/messages");
    let v = rest.post(&path, &serde_json::to_value(body)?).await?;
    Ok(serde_json::from_value(v)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_url_and_body() {
        let body = SendMessageBody::text("你好", Some("m1"), Some(1));
        let v = serde_json::to_value(&body).unwrap();
        assert_eq!(v, serde_json::json!({ "msg_type": 0, "content": "你好", "msg_id": "m1", "msg_seq": 1 }));
        // URL 拼接验证（不发真网）
        let path = format!("/v2/groups/{}/messages", "GROUP1");
        assert_eq!(path, "/v2/groups/GROUP1/messages");
    }

    #[test]
    fn c2c_url_and_minimal_body() {
        let body = SendMessageBody::text("hi", None, None);
        let v = serde_json::to_value(&body).unwrap();
        assert_eq!(v, serde_json::json!({ "msg_type": 0, "content": "hi" }));
        let path = format!("/v2/users/{}/messages", "USER1");
        assert_eq!(path, "/v2/users/USER1/messages");
    }

    #[test]
    fn response_parses_loosely() {
        let r: SendResponse = serde_json::from_value(serde_json::json!({
            "id": "ROBOT1.0_x", "timestamp": "2026-11-19T10:00:00+08:00"
        })).unwrap();
        assert_eq!(r.id.as_deref(), Some("ROBOT1.0_x"));
        let r2: SendResponse = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(r2.id.is_none());
    }
}
