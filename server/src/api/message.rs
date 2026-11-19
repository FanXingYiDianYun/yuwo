//! 消息发送接口骨架。本轮仅定义签名与参数结构，函数体返回"未实现"。
//! 因消息发送在后续轮接通，本模块的类型与函数暂标记 allow(dead_code)。
#![allow(dead_code)]

use serde::Serialize;

/// 消息类型（msg_type）。
#[derive(Debug, Clone, Copy)]
pub enum MsgType {
    /// 纯文本 content
    Text = 0,
    /// Markdown
    Markdown = 2,
    /// 输入中状态（仅单聊）
    InputNotify = 6,
    /// 富媒体（media，需先上传拿 file_info）
    RichMedia = 7,
    /// 图文卡片
    Card = 8,
}

/// Markdown 内容。
#[derive(Debug, Clone, Serialize)]
pub struct MarkdownBody {
    pub content: String,
}

/// 富媒体信息（file_info 来自文件上传接口）。
#[derive(Debug, Clone, Serialize)]
pub struct MediaInfo {
    pub file_info: String,
}

/// 引用回复。
#[derive(Debug, Clone, Serialize)]
pub struct MessageReference {
    pub message_id: String,
}

/// 发送消息请求体（群/单聊通用；按 msg_type 填对应字段）。
#[derive(Debug, Clone, Serialize)]
pub struct SendMessageRequest {
    #[serde(serialize_with = "serialize_msg_type")]
    pub msg_type: MsgType,
    /// msg_type=0 时的文本内容
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// msg_type=2 时的 markdown
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown: Option<MarkdownBody>,
    /// msg_type=7 时的富媒体
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaInfo>,
    /// 被动回复：消息 ID
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_id: Option<String>,
    /// 被动回复：事件 ID（与 msg_id 二选一）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    /// 回复序号（同一 msg_id 多次回复递增）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_seq: Option<u32>,
    /// 引用回复
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_reference: Option<MessageReference>,
    /// 互动召回消息
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_wakeup: Option<bool>,
}

/// 发送群消息。
///
/// `POST /v2/groups/{group_openid}/messages`（100 QPS）。
/// 被动有效期 5 分钟、每条消息最多 5 次；主动频控见任务书 02 文档第 7 节。
pub async fn send_group_message(
    _client: &crate::api::RestClient,
    _group_openid: &str,
    _req: &SendMessageRequest,
) -> Result<serde_json::Value, anyhow::Error> {
    anyhow::bail!("send_group_message 未实现（本轮仅骨架）")
}

/// 发送单聊消息。
///
/// `POST /v2/users/{user_openid}/messages`（100 QPS）。
/// 被动有效期 60 分钟、每条消息最多 4 次。
pub async fn send_c2c_message(
    _client: &crate::api::RestClient,
    _user_openid: &str,
    _req: &SendMessageRequest,
) -> Result<serde_json::Value, anyhow::Error> {
    anyhow::bail!("send_c2c_message 未实现（本轮仅骨架）")
}

/// 撤回群消息（2 分钟内）。
pub async fn delete_group_message(
    _client: &crate::api::RestClient,
    _group_openid: &str,
    _message_id: &str,
) -> Result<(), anyhow::Error> {
    anyhow::bail!("delete_group_message 未实现（本轮仅骨架）")
}

/// MsgType → 官方数字值。
fn serialize_msg_type<S: serde::Serializer>(t: &MsgType, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u8(*t as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_request_serializes_minimal_text() {
        let req = SendMessageRequest {
            msg_type: MsgType::Text,
            content: Some("你好".into()),
            markdown: None,
            media: None,
            msg_id: Some("m1".into()),
            event_id: None,
            msg_seq: Some(1),
            message_reference: None,
            is_wakeup: None,
        };
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["msg_type"], 0);
        assert_eq!(v["content"], "你好");
        assert_eq!(v["msg_id"], "m1");
        assert_eq!(v["msg_seq"], 1);
        assert!(v.get("markdown").is_none());
        assert!(v.get("media").is_none());
    }

    #[test]
    fn send_request_serializes_rich_media() {
        let req = SendMessageRequest {
            msg_type: MsgType::RichMedia,
            content: None,
            markdown: None,
            media: Some(MediaInfo { file_info: "FI".into() }),
            msg_id: None,
            event_id: None,
            msg_seq: None,
            message_reference: Some(MessageReference { message_id: "REFIDX_x".into() }),
            is_wakeup: None,
        };
        let v = serde_json::to_value(&req).unwrap();
        assert_eq!(v["msg_type"], 7);
        assert_eq!(v["media"]["file_info"], "FI");
        assert_eq!(v["message_reference"]["message_id"], "REFIDX_x");
    }

    #[test]
    fn msg_type_values_match_official() {
        assert_eq!(MsgType::Text as u8, 0);
        assert_eq!(MsgType::Markdown as u8, 2);
        assert_eq!(MsgType::InputNotify as u8, 6);
        assert_eq!(MsgType::RichMedia as u8, 7);
        assert_eq!(MsgType::Card as u8, 8);
    }
}
