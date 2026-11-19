use std::collections::HashSet;
use std::fmt;

/// 服务端配置。
///
/// 来源优先级：环境变量（.env 经 dotenvy 加载）> 默认值。
#[derive(Clone)]
pub struct Config {
    /// QQ 开放平台机器人 AppID
    pub app_id: String,
    /// QQ 开放平台机器人 AppSecret（敏感，日志/Debug 一律脱敏）
    pub app_secret: String,
    /// HTTP 面板监听地址
    pub listen_addr: String,
    /// 本地数据目录
    pub data_dir: String,
    /// OpenAI 兼容端点
    pub llm_base_url: String,
    /// LLM api key（空 = LLM 关闭；敏感，脱敏）
    pub llm_api_key: String,
    /// 模型名
    pub llm_model: String,
    /// 主人 openid（空 = 权限闸全拒）
    pub owner_openid: String,
    /// 群白名单（group_openid）
    pub allow_groups: String,
    /// 私聊白名单（user_openid）
    pub allow_private: String,
}

impl Config {
    /// 从环境变量读取配置；未设置的项回退默认值。
    pub fn from_env() -> Self {
        let get = |k: &str| -> Option<String> {
            std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
        };
        Self {
            app_id: get("YUWO_APP_ID").unwrap_or_default(),
            app_secret: get("YUWO_APP_SECRET").unwrap_or_default(),
            listen_addr: get("YUWO_LISTEN").unwrap_or_else(|| "127.0.0.1:8787".into()),
            data_dir: get("YUWO_DATA_DIR").unwrap_or_else(|| "./data".into()),
            llm_base_url: get("YUWO_LLM_BASE_URL").unwrap_or_else(|| "https://api.deepseek.com".into()),
            llm_api_key: get("YUWO_LLM_API_KEY").unwrap_or_default(),
            llm_model: get("YUWO_LLM_MODEL").unwrap_or_else(|| "deepseek-chat".into()),
            owner_openid: get("YUWO_OWNER_OPENID").unwrap_or_default(),
            allow_groups: get("YUWO_ALLOW_GROUPS").unwrap_or_default(),
            allow_private: get("YUWO_ALLOW_PRIVATE").unwrap_or_default(),
        }
    }

    /// QQ 凭据是否齐备（齐备才启动网关）。
    pub fn has_credentials(&self) -> bool {
        !self.app_id.is_empty() && !self.app_secret.is_empty()
    }

    /// LLM 是否已配置。
    pub fn has_llm(&self) -> bool {
        !self.llm_api_key.is_empty()
    }

    /// 逗号分隔 → 集合（trim + 滤空）。
    pub fn parse_set(s: &str) -> HashSet<String> {
        s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
    }

    pub fn allow_groups_set(&self) -> HashSet<String> {
        Self::parse_set(&self.allow_groups)
    }

    pub fn allow_private_set(&self) -> HashSet<String> {
        Self::parse_set(&self.allow_private)
    }
}

impl fmt::Debug for Config {
    /// 脱敏输出：secret/key 只显示长度。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("app_id", &self.app_id)
            .field("app_secret", &format!("<redacted len={}>", self.app_secret.len()))
            .field("listen_addr", &self.listen_addr)
            .field("data_dir", &self.data_dir)
            .field("llm_base_url", &self.llm_base_url)
            .field("llm_api_key", &format!("<redacted len={}>", self.llm_api_key.len()))
            .field("llm_model", &self.llm_model)
            .field("owner_openid", &self.owner_openid)
            .field("allow_groups", &self.allow_groups)
            .field("allow_private", &self.allow_private)
            .finish()
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Config {{ app_id: {}, app_secret: <redacted len={}>, listen_addr: {}, data_dir: {}, llm_base_url: {}, llm_api_key: <redacted len={}>, llm_model: {}, owner_openid: {}, allow_groups: {}, allow_private: {} }}",
            self.app_id,
            self.app_secret.len(),
            self.listen_addr,
            self.data_dir,
            self.llm_base_url,
            self.llm_api_key.len(),
            self.llm_model,
            self.owner_openid,
            self.allow_groups,
            self.allow_private
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_secrets() {
        let cfg = Config {
            app_id: "123".into(),
            app_secret: "super-secret-value".into(),
            listen_addr: "127.0.0.1:1".into(),
            data_dir: "./data".into(),
            llm_base_url: "http://x".into(),
            llm_api_key: "sk-abc123".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
        };
        let s = format!("{cfg:?}");
        assert!(!s.contains("super-secret-value"), "debug 不应含明文 secret: {s}");
        assert!(!s.contains("sk-abc123"), "debug 不应含明文 llm key: {s}");
        assert!(s.contains("<redacted len=18>"));
        assert!(s.contains("<redacted len=9>"));
        let s2 = format!("{cfg}");
        assert!(!s2.contains("super-secret-value") && !s2.contains("sk-abc123"));
    }

    #[test]
    fn has_credentials_and_llm() {
        let mk = |sec: &str, key: &str| Config {
            app_id: "id".into(),
            app_secret: sec.into(),
            listen_addr: String::new(),
            data_dir: String::new(),
            llm_base_url: String::new(),
            llm_api_key: key.into(),
            llm_model: String::new(),
            owner_openid: String::new(),
            allow_groups: String::new(),
            allow_private: String::new(),
        };
        assert!(!mk("", "k").has_credentials());
        assert!(mk("s", "k").has_credentials());
        assert!(!mk("s", "").has_llm());
        assert!(mk("s", "k").has_llm());
    }

    #[test]
    fn parse_set_trims_and_filters() {
        let set = Config::parse_set(" a , b ,, c,");
        assert_eq!(set, HashSet::from(["a".into(), "b".into(), "c".into()]));
        assert!(Config::parse_set("").is_empty());
    }
}
