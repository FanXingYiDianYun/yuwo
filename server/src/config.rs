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
        }
    }

    /// 凭据是否齐备（齐备才启动网关）。
    pub fn has_credentials(&self) -> bool {
        !self.app_id.is_empty() && !self.app_secret.is_empty()
    }
}

impl fmt::Debug for Config {
    /// 脱敏输出：secret 只显示长度。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("app_id", &self.app_id)
            .field("app_secret", &format!("<redacted len={}>", self.app_secret.len()))
            .field("listen_addr", &self.listen_addr)
            .field("data_dir", &self.data_dir)
            .finish()
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Config {{ app_id: {}, app_secret: <redacted len={}>, listen_addr: {}, data_dir: {} }}",
            self.app_id,
            self.app_secret.len(),
            self.listen_addr,
            self.data_dir
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_secret() {
        let cfg = Config {
            app_id: "123".into(),
            app_secret: "super-secret-value".into(),
            listen_addr: "127.0.0.1:1".into(),
            data_dir: "./data".into(),
        };
        let s = format!("{cfg:?}");
        assert!(!s.contains("super-secret-value"), "debug 不应包含明文 secret: {s}");
        assert!(s.contains("<redacted len=18>"));

        let s2 = format!("{cfg}");
        assert!(!s2.contains("super-secret-value"), "display 不应包含明文 secret: {s2}");
    }

    #[test]
    fn has_credentials_checks_both() {
        let mk = |id: &str, sec: &str| Config {
            app_id: id.into(),
            app_secret: sec.into(),
            listen_addr: String::new(),
            data_dir: String::new(),
        };
        assert!(!mk("", "s").has_credentials());
        assert!(!mk("id", "").has_credentials());
        assert!(mk("id", "s").has_credentials());
    }
}
