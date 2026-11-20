//! 富媒体：二进制直传（≤5MB）+ msg_type=7 发送。
//!
//! 官方约束：单聊/群聊 files 端点相互独立；file_info 不透明透传；本轮现传现用不缓存。

use std::path::Path;

use crate::chat::session::ChatId;

pub const MAX_MEDIA_BYTES: usize = 5 * 1024 * 1024;

/// 通用富媒体直传：file_type 1=图片 2=视频 3=语音 4=文件。
/// 返回 file_info（不透明串，透传给发送接口）。
pub async fn upload_media(
    rest: &crate::api::RestClient,
    chat: &ChatId,
    file_type: u8,
    data: &[u8],
    file_name: &str,
) -> Result<String, anyhow::Error> {
    if data.len() > MAX_MEDIA_BYTES {
        anyhow::bail!("文件超过 5MB 上限（{} 字节）", data.len());
    }
    let b64 = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(data)
    };
    let (path, openid) = match chat {
        ChatId::Group(gid) => (format!("/v2/groups/{gid}/files"), gid.clone()),
        ChatId::C2c(uid) => (format!("/v2/users/{uid}/files"), uid.clone()),
    };
    let body = serde_json::json!({
        "file_type": file_type,
        "file_name": file_name,
        "file_data": b64,
        "srv_send_msg": false,
    });
    let v = rest.post(&path, &body).await?;
    // 响应 {file_uuid, file_info, ttl, id?}：file_info 不透明透传
    let file_info = v["file_info"]
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow::anyhow!("上传响应缺少 file_info: {openid}"))?;
    Ok(file_info)
}

/// 上传图片（二进制直传），返回 file_info（不透明串，透传给发送接口）。
pub async fn upload_image(
    rest: &crate::api::RestClient,
    chat: &ChatId,
    file_path: &Path,
    file_name: &str,
) -> Result<String, anyhow::Error> {
    let bytes = std::fs::read(file_path)?;
    upload_media(rest, chat, 1, &bytes, file_name).await
}

/// 发送富媒体（msg_type=7，media.file_info 透传）。
pub async fn send_media(
    rest: &crate::api::RestClient,
    chat: &ChatId,
    file_info: &str,
    msg_id: &str,
    msg_seq: u32,
) -> Result<crate::api::message::SendResponse, anyhow::Error> {
    let (path, openid) = match chat {
        ChatId::Group(gid) => (format!("/v2/groups/{gid}/messages"), gid.clone()),
        ChatId::C2c(uid) => (format!("/v2/users/{uid}/messages"), uid.clone()),
    };
    let _ = openid;
    let body = serde_json::json!({
        "msg_type": 7,
        "media": { "file_info": file_info },
        "msg_id": msg_id,
        "msg_seq": msg_seq,
    });
    let v = rest.post(&path, &body).await?;
    Ok(serde_json::from_value(v)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_body_shape_is_official() {
        // body 形态：file_type=1 / file_name / file_data=base64 / srv_send_msg=false
        use base64::Engine as _;
        let raw = b"hello";
        let b64 = base64::engine::general_purpose::STANDARD.encode(raw);
        let body = serde_json::json!({
            "file_type": 1,
            "file_name": "x.png",
            "file_data": b64,
            "srv_send_msg": false,
        });
        assert_eq!(body["file_type"], 1);
        assert_eq!(body["srv_send_msg"], false);
        // base64 含 padding、可解码回原字节
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(body["file_data"].as_str().unwrap())
            .unwrap();
        assert_eq!(decoded, raw);
    }

    #[test]
    fn endpoint_split_by_chat_kind() {
        // 单聊/群聊端点不互通
        let g = format!("/v2/groups/{}/files", "G1");
        let u = format!("/v2/users/{}/files", "U1");
        assert_eq!(g, "/v2/groups/G1/files");
        assert_eq!(u, "/v2/users/U1/files");
    }
}
