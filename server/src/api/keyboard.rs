//! keyboard 自定义按钮数据结构（官方 2.4 结构）。
//!
//! 本轮仅定义与序列化测试——keyboard 属内邀权限，不接入发送。
#![allow(dead_code)]

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Keyboard {
    pub content: KeyboardContent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeyboardContent {
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Row {
    pub buttons: Vec<Button>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Button {
    pub id: String,
    pub render_data: RenderData,
    pub action: Action,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RenderData {
    pub label: String,
    pub visited_label: String,
    /// 0 灰色线框 / 1 蓝色线框
    pub style: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Action {
    /// 0 跳转 / 1 回调 / 2 指令
    #[serde(rename = "type")]
    pub action_type: u8,
    pub data: String,
    pub permission: Permission,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupport_tips: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Permission {
    /// 0 指定用户 / 1 管理员 / 2 所有人
    #[serde(rename = "type")]
    pub permission_type: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_serializes_official_shape() {
        let kb = Keyboard {
            content: KeyboardContent {
                rows: vec![Row {
                    buttons: vec![Button {
                        id: "btn1".into(),
                        render_data: RenderData {
                            label: "签到".into(),
                            visited_label: "已签到".into(),
                            style: 1,
                        },
                        action: Action {
                            action_type: 2,
                            data: "/签到".into(),
                            permission: Permission { permission_type: 2 },
                            unsupport_tips: None,
                        },
                    }],
                }],
            },
        };
        let v = serde_json::to_value(&kb).unwrap();
        let btn = &v["content"]["rows"][0]["buttons"][0];
        assert_eq!(btn["id"], "btn1");
        assert_eq!(btn["render_data"]["label"], "签到");
        assert_eq!(btn["render_data"]["style"], 1);
        assert_eq!(btn["action"]["type"], 2);
        assert_eq!(btn["action"]["data"], "/签到");
        assert_eq!(btn["action"]["permission"]["type"], 2);
        // 反序列化回读一致
        let back: Keyboard = serde_json::from_value(v).unwrap();
        assert_eq!(back, kb);
    }
}
