//! 权限闸（最小集）：owner 绑定 + 群/私聊白名单。

use std::collections::HashSet;
use crate::chat::session::ChatId;

#[derive(Debug, Clone, Default)]
pub struct AccessPolicy {
    /// 未配置（None）= 一律拒绝（安全默认：不绑定一句都不回）
    pub owner_openid: Option<String>,
    pub allow_groups: HashSet<String>,
    pub allow_private: HashSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(&'static str),
}

impl AccessPolicy {
    pub fn decide(&self, chat: &ChatId, sender_openid: &str) -> Decision {
        // 1) owner 未绑定 → 全拒
        let owner = match &self.owner_openid {
            Some(o) if !o.is_empty() => o,
            _ => return Decision::Deny("owner 未绑定"),
        };
        match chat {
            // 2) 群聊：owner 说话不代表群在白名单，仍需群在 allow_groups
            ChatId::Group(gid) => {
                if self.allow_groups.contains(gid) {
                    return Decision::Allow;
                }
                Decision::Deny("群不在白名单")
            }
            // 3) 单聊：owner 或私聊白名单
            ChatId::C2c(_) => {
                if sender_openid == owner {
                    return Decision::Allow;
                }
                if self.allow_private.contains(sender_openid) {
                    return Decision::Allow;
                }
                Decision::Deny("不在私聊白名单")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> AccessPolicy {
        AccessPolicy {
            owner_openid: Some("OWNER".into()),
            allow_groups: ["GOK".into()].into_iter().collect(),
            allow_private: ["FRIEND".into()].into_iter().collect(),
        }
    }

    #[test]
    fn unbound_owner_denies_everything() {
        let p = AccessPolicy { owner_openid: None, ..Default::default() };
        assert_eq!(p.decide(&ChatId::C2c("OWNER".into()), "OWNER"), Decision::Deny("owner 未绑定"));
        assert_eq!(p.decide(&ChatId::Group("GOK".into()), "OWNER"), Decision::Deny("owner 未绑定"));
    }

    #[test]
    fn owner_private_allowed() {
        assert_eq!(policy().decide(&ChatId::C2c("OWNER".into()), "OWNER"), Decision::Allow);
    }

    #[test]
    fn stranger_private_denied_when_allow_empty() {
        assert_eq!(policy().decide(&ChatId::C2c("STRANGER".into()), "STRANGER"), Decision::Deny("不在私聊白名单"));
    }

    #[test]
    fn whitelisted_group_member_allowed() {
        assert_eq!(policy().decide(&ChatId::Group("GOK".into()), "MEMBER1"), Decision::Allow);
    }

    #[test]
    fn non_whitelisted_group_denied_even_for_owner() {
        // 群里 owner 说话不代表群在白名单
        assert_eq!(policy().decide(&ChatId::Group("GBAD".into()), "OWNER"), Decision::Deny("群不在白名单"));
    }

    #[test]
    fn owner_in_whitelisted_group_allowed() {
        assert_eq!(policy().decide(&ChatId::Group("GOK".into()), "OWNER"), Decision::Allow);
    }
}
