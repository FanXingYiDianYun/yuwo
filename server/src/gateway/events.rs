use serde::{Deserialize, Serialize};

/// intents 位常量（官方文档：事件订阅）。
pub mod intents {
    /// 群聊 + 单聊事件
    pub const GROUP_AND_C2C_EVENT: u64 = 1 << 25;
    /// 互动事件（按钮回调等）
    pub const INTERACTION: u64 = 1 << 26;
    /// 群成员事件（本轮不订阅，权限未确认）
    #[allow(dead_code)]
    pub const GROUP_MEMBER_EVENT: u64 = 1 << 24;

    /// 本轮订阅的 intents 集合。
    pub const SUBSCRIBED: u64 = GROUP_AND_C2C_EVENT | INTERACTION;
}

/// WebSocket 上行/下行通用 payload。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpPayload {
    pub op: i32,
    #[serde(default)]
    pub d: Option<serde_json::Value>,
    #[serde(default)]
    pub s: Option<u64>,
    #[serde(default)]
    pub t: Option<String>,
}

/// opcode 常量。
pub mod op {
    pub const DISPATCH: i32 = 0;
    pub const HEARTBEAT: i32 = 1;
    pub const IDENTIFY: i32 = 2;
    pub const RESUME: i32 = 6;
    pub const RECONNECT: i32 = 7;
    pub const INVALID_SESSION: i32 = 9;
    pub const HELLO: i32 = 10;
    pub const HEARTBEAT_ACK: i32 = 11;
}

/// op2 Identify 的 d 字段。
#[derive(Debug, Serialize)]
pub struct Identify {
    pub token: String,
    pub intents: u64,
    pub shard: [u32; 2],
    pub properties: IdentifyProperties,
}

#[derive(Debug, Serialize)]
pub struct IdentifyProperties {
    pub os: String,
    pub browser: String,
    pub device: String,
}

/// op6 Resume 的 d 字段。
#[derive(Debug, Serialize)]
pub struct Resume {
    pub token: String,
    pub session_id: String,
    pub seq: u64,
}

/// op1 心跳的 d 字段：最近一次收到的 s（无则 null）。
/// （心跳发送直接构造 serde_json::Value，此类型保留作文档对照。）
#[allow(dead_code)]
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum HeartbeatD {
    Seq(#[serde(deserialize_with = "deserialize_u64_or_null")] Option<u64>),
}

#[allow(dead_code)]
fn deserialize_u64_or_null<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let v: Option<serde_json::Value> = Option::deserialize(deserializer)?;
    Ok(match v {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Number(n)) => n.as_u64(),
        Some(other) => {
            return Err(serde::de::Error::custom(format!(
                "unexpected heartbeat d: {other}"
            )))
        }
    })
}

/// op10 Hello 的 d 字段。
#[derive(Debug, Clone, Deserialize)]
pub struct Hello {
    #[serde(default = "default_heartbeat_interval")]
    pub heartbeat_interval: u64,
}

fn default_heartbeat_interval() -> u64 {
    45_000
}

/// op0 READY 的 d 字段。
#[derive(Debug, Clone, Deserialize)]
pub struct Ready {
    pub session_id: String,
    pub user: ReadyUser,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReadyUser {
    #[allow(dead_code)]
    pub id: String,
    #[serde(default)]
    pub username: String,
}

/// 群消息 Attachment（最小集）。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MessageAttachment {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub voice_wav_url: Option<String>,
    #[serde(default)]
    pub asr_refer_text: Option<String>,
}

/// mentions / msg_elements 本轮不展开，保留原始值。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct RawValue(pub serde_json::Value);

/// GROUP_AT_MESSAGE_CREATE 事件体（最小集）。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GroupAtMessage {
    pub id: String,
    pub author: GroupAuthor,
    #[serde(default)]
    pub content: String,
    pub group_openid: String,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub message_type: Option<i64>,
    #[serde(default)]
    pub message_scene: Option<RawValue>,
    #[serde(default)]
    pub attachments: Vec<MessageAttachment>,
    #[serde(default)]
    pub mentions: Vec<RawValue>,
    #[serde(default)]
    pub msg_elements: Vec<RawValue>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct GroupAuthor {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub member_openid: Option<String>,
    #[serde(default)]
    pub member_nickname: Option<String>,
    #[serde(default)]
    pub member_role: Option<String>,
}

/// C2C_MESSAGE_CREATE 事件体（最小集）。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct C2cMessage {
    pub id: String,
    pub author: C2cAuthor,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub message_type: Option<i64>,
    #[serde(default)]
    pub message_scene: Option<RawValue>,
    #[serde(default)]
    pub attachments: Vec<MessageAttachment>,
    #[serde(default)]
    pub msg_elements: Vec<RawValue>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct C2cAuthor {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub user_openid: Option<String>,
}

/// 已解析的分发事件（最小集）。
#[derive(Debug, Clone)]
pub enum DispatchEvent {
    GroupAtMessage(Box<GroupAtMessage>),
    C2cMessage(Box<C2cMessage>),
    /// 最小集之外的事件：仅记录原始 payload
    Other {
        event: String,
        #[allow(dead_code)]
        payload: serde_json::Value,
    },
}

impl DispatchEvent {
    /// 事件名。
    #[allow(dead_code)]
    pub fn event_name(&self) -> &'static str {
        match self {
            DispatchEvent::GroupAtMessage(_) => "GROUP_AT_MESSAGE_CREATE",
            DispatchEvent::C2cMessage(_) => "C2C_MESSAGE_CREATE",
            DispatchEvent::Other { .. } => "OTHER",
        }
    }
}

/// 按 t 事件名解析 dispatch payload；解析失败返回 None（调用方记 debug 日志继续）。
pub fn parse_dispatch(t: &str, d: &serde_json::Value) -> Option<DispatchEvent> {
    match t {
        "GROUP_AT_MESSAGE_CREATE" => {
            serde_json::from_value::<GroupAtMessage>(d.clone()).ok().map(|e| DispatchEvent::GroupAtMessage(Box::new(e)))
        }
        "C2C_MESSAGE_CREATE" => {
            serde_json::from_value::<C2cMessage>(d.clone()).ok().map(|e| DispatchEvent::C2cMessage(Box::new(e)))
        }
        other => Some(DispatchEvent::Other { event: other.to_string(), payload: d.clone() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intents_value_matches_spec() {
        // GROUP_AND_C2C_EVENT(1<<25) | INTERACTION(1<<26)
        assert_eq!(intents::GROUP_AND_C2C_EVENT, 33_554_432);
        assert_eq!(intents::INTERACTION, 67_108_864);
        assert_eq!(intents::SUBSCRIBED, 100_663_296);
    }

    #[test]
    fn parse_group_at_message_fixture() {
        let raw = serde_json::json!({
            "id": "ROBOT1.0_abcdef",
            "author": {
                "id": "A1B2C3D4E5F6A1B2C3D4E5F6A1B2C3D4",
                "member_openid": "A1B2C3D4E5F6A1B2C3D4E5F6A1B2C3D4",
                "member_nickname": "小明",
                "member_role": "member"
            },
            "content": "你好",
            "group_openid": "B2C3D4E5F6A1B2C3D4E5F6A1B2C3D4E5",
            "timestamp": "2026-11-19T10:00:00+08:00",
            "message_type": 0,
            "message_scene": { "source": "default", "ext": [] },
            "attachments": [
                { "url": "https://example.com/a.jpg", "content_type": "image/jpeg", "width": 10, "height": 10 }
            ],
            "mentions": [],
            "msg_elements": []
        });
        let ev = parse_dispatch("GROUP_AT_MESSAGE_CREATE", &raw).expect("应解析成功");
        match &ev {
            DispatchEvent::GroupAtMessage(m) => {
                assert_eq!(m.id, "ROBOT1.0_abcdef");
                assert_eq!(m.group_openid, "B2C3D4E5F6A1B2C3D4E5F6A1B2C3D4E5");
                assert_eq!(m.author.member_openid.as_deref(), Some("A1B2C3D4E5F6A1B2C3D4E5F6A1B2C3D4"));
                assert_eq!(m.author.member_nickname.as_deref(), Some("小明"));
                assert_eq!(m.content, "你好");
                assert_eq!(m.attachments.len(), 1);
                assert_eq!(m.attachments[0].content_type.as_deref(), Some("image/jpeg"));
            }
            other => panic!("事件类型不对: {other:?}"),
        }
    }

    #[test]
    fn parse_c2c_message_fixture() {
        let raw = serde_json::json!({
            "id": "ROBOT1.0_c2c01",
            "author": {
                "id": "C3D4E5F6A1B2C3D4E5F6A1B2C3D4E5F6",
                "user_openid": "C3D4E5F6A1B2C3D4E5F6A1B2C3D4E5F6"
            },
            "content": "在吗",
            "timestamp": "2026-11-19T10:05:00+08:00",
            "message_type": 0,
            "message_scene": { "source": "default", "ext": ["msg_idx=REFIDX_x"] },
            "attachments": [
                { "content_type": "voice", "voice_wav_url": "https://example.com/a.wav", "asr_refer_text": "在吗" }
            ],
            "msg_elements": []
        });
        let ev = parse_dispatch("C2C_MESSAGE_CREATE", &raw).expect("应解析成功");
        match &ev {
            DispatchEvent::C2cMessage(m) => {
                assert_eq!(m.id, "ROBOT1.0_c2c01");
                assert_eq!(m.author.user_openid.as_deref(), Some("C3D4E5F6A1B2C3D4E5F6A1B2C3D4E5F6"));
                assert_eq!(m.attachments[0].asr_refer_text.as_deref(), Some("在吗"));
                assert_eq!(m.attachments[0].voice_wav_url.as_deref(), Some("https://example.com/a.wav"));
            }
            other => panic!("事件类型不对: {other:?}"),
        }
    }

    #[test]
    fn parse_other_event_keeps_raw() {
        let raw = serde_json::json!({ "group_openid": "G1" });
        let ev = parse_dispatch("GROUP_ADD_ROBOT", &raw).expect("其他事件也应有值");
        match ev {
            DispatchEvent::Other { event, payload } => {
                assert_eq!(event, "GROUP_ADD_ROBOT");
                assert_eq!(payload["group_openid"], "G1");
            }
            other => panic!("事件类型不对: {other:?}"),
        }
    }

    #[test]
    fn parse_malformed_event_returns_none() {
        // author 缺失 → 结构化解析失败 → None（调用方 debug 继续不 panic）
        let raw = serde_json::json!({ "id": "x", "content": "hi" });
        assert!(parse_dispatch("GROUP_AT_MESSAGE_CREATE", &raw).is_none());
    }

    #[test]
    fn hello_default_interval() {
        let h: Hello = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(h.heartbeat_interval, 45_000);
        let h2: Hello = serde_json::from_value(serde_json::json!({ "heartbeat_interval": 30000 })).unwrap();
        assert_eq!(h2.heartbeat_interval, 30_000);
    }

    #[test]
    fn op_payload_parses() {
        let raw = serde_json::json!({ "op": 0, "s": 42, "t": "READY", "d": { "session_id": "s1" } });
        let p: OpPayload = serde_json::from_value(raw).unwrap();
        assert_eq!(p.op, 0);
        assert_eq!(p.s, Some(42));
        assert_eq!(p.t.as_deref(), Some("READY"));
    }
}
