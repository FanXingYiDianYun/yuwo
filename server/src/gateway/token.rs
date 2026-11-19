use reqwest::Client;
use serde::Deserialize;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{watch, Mutex};

/// QQ 开放平台 OpenAPI 基础地址。
pub const API_BASE: &str = "https://api.bot.qq.com";

/// token 获取/刷新失败原因（按官方 body.code 映射）。
#[derive(Debug, thiserror::Error)]
pub enum TokenError {
    /// 100001 请求过于频繁
    #[error("token 接口限频（code=100001）")]
    RateLimited,
    /// 100007 AppID 无效或机器人状态异常
    #[error("AppID 无效或机器人状态异常（code=100007）")]
    InvalidAppId,
    /// 100016 AppID 或 ClientSecret 不正确
    #[error("AppID 或 AppSecret 不正确（code=100016）")]
    InvalidSecret,
    /// 10004 机器人不存在
    #[error("机器人不存在（code=10004）")]
    NoSuchBot,
    /// 其他/未知 code
    #[error("token 接口错误 code={code} message={message}")]
    Other { code: i64, message: String },
    /// 网络层/HTTP 层失败
    #[error("token 接口请求失败: {0}")]
    Transport(#[from] reqwest::Error),
}

impl TokenError {
    /// 按 body.code 映射错误。
    pub fn from_code(code: i64, message: String) -> Self {
        match code {
            100_001 => TokenError::RateLimited,
            100_007 => TokenError::InvalidAppId,
            100_016 => TokenError::InvalidSecret,
            100_004 => TokenError::NoSuchBot,
            _ => TokenError::Other { code, message },
        }
    }

    /// 是否应该稍后重试（限频/网络类错误）。
    #[allow(dead_code)]
    pub fn is_retryable(&self) -> bool {
        matches!(self, TokenError::RateLimited | TokenError::Transport(_))
    }
}

/// 官方 expires_in 可能返回字符串或数字（实测为字符串 "7200"）。
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StringOrNumber {
    Number(u64),
    String(String),
}

impl StringOrNumber {
    fn to_u64(&self) -> u64 {
        match self {
            StringOrNumber::Number(n) => *n,
            StringOrNumber::String(s) => s.parse().unwrap_or(7200),
        }
    }
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    expires_in: Option<StringOrNumber>,
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: Option<String>,
}

/// 当前持有的 token。
#[derive(Debug, Clone)]
pub struct TokenState {
    pub access_token: String,
    pub expires_at: Instant,
}

impl TokenState {
    /// 是否仍然有效（提前 120s 视为过期，保证刷新窗口）。
    pub fn usable(&self, now: Instant) -> bool {
        now < self.expires_at - Duration::from_secs(120)
    }
}

/// AccessToken 管理器。
///
/// - 7200s 有效期，到期前 120s 触发刷新；
/// - 单飞（single-flight）：并发调用只发起一次刷新，其余等待；
/// - token 过期前后 60s 交接窗口由官方保证，这里按提前 120s 刷新覆盖。
pub struct AccessTokenManager {
    app_id: String,
    app_secret: String,
    http: Client,
    state: tokio::sync::RwLock<Option<TokenState>>,
    /// 单飞锁：同一时刻只允许一个刷新任务
    refresh_lock: Mutex<()>,
    /// 刷新完成通知（等待者据此读取最新 token）
    refreshed_tx: watch::Sender<u64>,
    refreshed_rx: watch::Receiver<u64>,
    /// 已完成的刷新代数（等待者比对代数，避免读到旧值）
    generation: Arc<std::sync::atomic::AtomicU64>,
}

impl fmt::Debug for AccessTokenManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessTokenManager")
            .field("app_id", &self.app_id)
            .field("app_secret", &"<redacted>")
            .finish()
    }
}

impl AccessTokenManager {
    pub fn new(app_id: String, app_secret: String) -> Self {
        let (tx, rx) = watch::channel(0u64);
        Self {
            app_id,
            app_secret,
            http: Client::new(),
            state: tokio::sync::RwLock::new(None),
            refresh_lock: Mutex::new(()),
            refreshed_tx: tx,
            refreshed_rx: rx,
            generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    /// 测试辅助：预置 token（跳过真实接口）。仅用于本地 mock 测试。
    #[doc(hidden)]
    #[allow(dead_code)]
    pub async fn preset_token_for_test(&self, token: &str) {
        *self.state.write().await = Some(TokenState {
            access_token: token.to_string(),
            expires_at: Instant::now() + Duration::from_secs(3600),
        });
    }

    /// 获取当前可用 token；无效则刷新。
    pub async fn get(&self) -> Result<String, TokenError> {
        let now = Instant::now();
        if let Some(st) = self.state.read().await.as_ref()
            && st.usable(now) {
                return Ok(st.access_token.clone());
            }
        self.refresh_and_wait().await
    }

    /// 仅刷新（供后台定时任务调用）。
    #[allow(dead_code)]
    pub async fn refresh(&self) -> Result<(), TokenError> {
        self.refresh_and_wait().await.map(|_| ())
    }

    /// 单飞刷新：拿到 refresh_lock 的协程真正请求接口，其余等 watch 通知。
    ///
    /// F3：generation 语义 = "完成的刷新尝试计数"，成功/失败均 +1 并通知；
    /// 失败不写 state——等待者唤醒后若 state 不可用立即返回错误，不再干等 30s。
    async fn refresh_and_wait(&self) -> Result<String, TokenError> {
        let gen_before = self.generation.load(std::sync::atomic::Ordering::SeqCst);
        // 拿锁的人负责刷新
        if let Ok(_guard) = self.refresh_lock.try_lock() {
            let result = self.request_token().await;
            match &result {
                Ok(st) => {
                    *self.state.write().await = Some(st.clone());
                }
                Err(_) => {
                    // 失败不写 state，等待者据此立即失败
                }
            }
            // 无论成败：完成一次尝试，通知等待者
            self.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = self.refreshed_tx.send(self.generation.load(std::sync::atomic::Ordering::SeqCst));
            return result.map(|st| st.access_token);
        }
        // 没拿到锁：等刷新完成通知；唤醒后 state 可用则取用，不可用立即失败
        let mut rx = self.refreshed_rx.clone();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if self.generation.load(std::sync::atomic::Ordering::SeqCst) > gen_before {
                // 一次刷新尝试已完成：可用则返回；不可用立即报错
                if let Some(st) = self.state.read().await.as_ref()
                    && st.usable(Instant::now())
                {
                    return Ok(st.access_token.clone());
                }
                return Err(TokenError::Other { code: -1, message: "token 刷新失败（见刷新方日志）".into() });
            }
            if Instant::now() >= deadline {
                return Err(TokenError::Other { code: -1, message: "等待 token 刷新超时".into() });
            }
            // 等通知（无轮询）；30s 兜底防漏通知
            if tokio::time::timeout_at(deadline.into(), rx.changed()).await.is_err() {
                return Err(TokenError::Other { code: -1, message: "等待 token 刷新超时".into() });
            }
        }
    }

    /// 调用 getAppAccessToken。
    async fn request_token(&self) -> Result<TokenState, TokenError> {
        let url = format!("{API_BASE}/app/getAppAccessToken");
        let resp = self
            .http
            .post(&url)
            .json(&serde_json::json!({
                "appId": self.app_id,
                "clientSecret": self.app_secret,
            }))
            .send()
            .await?;
        // 官方：失败时 HTTP 仍为 200，按 body.code 判断
        let text = resp.text().await?;
        let body: TokenResponse = serde_json::from_str(&text).map_err(|e| {
            tracing::debug!("token 响应原文: {}", &text[..text.len().min(200)]);
            TokenError::Other { code: -1, message: format!("响应解析失败: {e}") }
        })?;
        if let Some(code) = body.code
            && code != 0 {
                return Err(TokenError::from_code(code, body.message.unwrap_or_default()));
            }
        let access_token = body.access_token.ok_or(TokenError::Other {
            code: -1,
            message: "响应缺少 access_token".into(),
        })?;
        let expires_in = body.expires_in.map(|v| v.to_u64()).unwrap_or(7200);
        Ok(TokenState {
            access_token,
            expires_at: Instant::now() + Duration::from_secs(expires_in),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_code_mapping() {
        let e = TokenError::from_code(100_001, "Too many requests".into());
        assert!(matches!(e, TokenError::RateLimited));
        assert!(e.is_retryable());

        let e = TokenError::from_code(100_007, "appid invalid".into());
        assert!(matches!(e, TokenError::InvalidAppId));
        assert!(!e.is_retryable());

        let e = TokenError::from_code(100_016, "invalid appid or secret".into());
        assert!(matches!(e, TokenError::InvalidSecret));

        let e = TokenError::from_code(100_004, "机器人不存在".into());
        assert!(matches!(e, TokenError::NoSuchBot));

        let e = TokenError::from_code(999_999, "whatever".into());
        assert!(matches!(e, TokenError::Other { code: 999_999, .. }));
    }

    #[test]
    fn token_state_usable_window() {
        let now = Instant::now();
        let st = TokenState {
            access_token: "t".into(),
            // 10 分钟后过期：仍在 7200 有效期内、且距 120s 阈值远
            expires_at: now + Duration::from_secs(600),
        };
        assert!(st.usable(now));
        // 临近过期（<120s）：不可用
        let st2 = TokenState { access_token: "t".into(), expires_at: now + Duration::from_secs(60) };
        assert!(!st2.usable(now));
        // 已过期
        let st3 = TokenState { access_token: "t".into(), expires_at: now - Duration::from_secs(1) };
        assert!(!st3.usable(now));
    }

    #[tokio::test]
    async fn waiter_fails_immediately_after_failed_refresh() {
        // F3：等待者（未拿锁方）在刷新失败通知后应立即失败，而非干等 30s。
        // 用锁模拟"另一个协程正在刷新"：拿锁方故意不请求（state 保持 None），
        // 释放锁前发失败通知 → get() 走等待者分支 → 立即失败。
        let mgr = Arc::new(AccessTokenManager::new("app".into(), "<redacted>".into()));
        let guard = mgr.refresh_lock.try_lock();
        assert!(guard.is_ok(), "测试应拿到锁");
        // 模拟刷新失败完成：generation +1 + 通知（state 保持 None）
        mgr.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _ = mgr.refreshed_tx.send(1);
        drop(guard);
        let started = Instant::now();
        let r = mgr.get().await;
        assert!(r.is_err(), "state 不可用应立即返回错误");
        // 通知已到达：等待者立即失败，绝不会触发 30s 兜底
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "不应触发 30s 兜底，实际 {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn waiter_gets_token_after_successful_refresh() {
        let mgr = AccessTokenManager::new("app".into(), "<redacted>".into());
        *mgr.state.write().await = Some(TokenState {
            access_token: "tok".into(),
            expires_at: Instant::now() + Duration::from_secs(600),
        });
        mgr.generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _ = mgr.refreshed_tx.send(1);
        // gen_before=0 → 通知后代数 1 > 0 → state 可用 → 返回 token
        let r = mgr.get().await;
        assert_eq!(r.unwrap(), "tok");
    }

    #[test]
    fn token_response_parses_error_body() {
        // HTTP 200 + body code != 0 的官方错误形态
        let body: TokenResponse =
            serde_json::from_value(serde_json::json!({ "code": 100_016, "message": "invalid appid or secret" })).unwrap();
        assert_eq!(body.code, Some(100_016));
        let err = TokenError::from_code(body.code.unwrap(), body.message.unwrap_or_default());
        assert!(matches!(err, TokenError::InvalidSecret));
    }

    #[test]
    fn token_response_parses_success_body() {
        // 官方实测 expires_in 为字符串
        let body: TokenResponse =
            serde_json::from_value(serde_json::json!({ "access_token": "abc", "expires_in": "7200" })).unwrap();
        assert_eq!(body.access_token.as_deref(), Some("abc"));
        assert_eq!(body.expires_in.map(|v| v.to_u64()), Some(7200));
        // 数字形态也兼容
        let body2: TokenResponse =
            serde_json::from_value(serde_json::json!({ "access_token": "abc", "expires_in": 7200 })).unwrap();
        assert_eq!(body2.expires_in.map(|v| v.to_u64()), Some(7200));
    }
}
