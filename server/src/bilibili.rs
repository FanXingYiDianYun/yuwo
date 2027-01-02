//! B站只读客户端：视频信息（web-interface/view）与直播状态（room_init/getInfoByRoom）。
//!
//! 合规边界：仅浏览器样 UA + Referer 的公开只读访问；严禁代理伪装、严禁重试轰炸
//! （单次解析失败即降级文案）。不做动态/弹幕流。
//!
//! BI 轮凭据托管：默认无凭据（`cookie=None`，出站与既往逐字节一致，零漂移）。可选
//! B 站 Cookie 仅由面板托管于 kv（bili_cookie），调用点读现值经 `with_cookie` 注入；
//! 出站请求头 `Cookie: <原文>`，未配置则完全不加该头。健康检查 `check_credential` 校验 nav 端点。

use serde::Deserialize;

/// B 站账号身份（健康检查成功时返回；不含 cookie）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct BiliIdentity {
    pub mid: String,
    pub uname: String,
}

/// 解析目标。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BiliTarget {
    Video { id: String, is_aid: bool },
    Live { room_id: String },
}

/// 客户端错误（Display 不含敏感信息）。
#[derive(Debug, thiserror::Error)]
pub enum BiliError {
    #[error("视频不存在或已删除")]
    NotFound,
    #[error("B站接口暂时不可用，稍后再试")]
    RiskControl,
    #[error("B站查询失败，稍后再试")]
    Network(String),
}

/// UI3q B5（§11 B站写操作）：写操作错误（Display 可入审计 error 列，不含 cookie/csrf 明文）。
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum BiliWriteError {
    /// 风控（HTTP 412 / code -352/-500）→ §11.4 自动停写。
    #[error("风控停写: {0}")]
    RiskControl(String),
    /// 凭据失效（code -101 未登录）→ §11.4 自动停写。
    #[error("凭据失效: {0}")]
    AuthExpired(String),
    /// 其它失败（网络/解析/未知 code）→ 审计 failed，不停写。
    #[error("写操作失败: {0}")]
    Failed(String),
}

#[derive(Clone)]
pub struct BiliClient {
    http: reqwest::Client,
    /// API 基址（测试可指向本地 mock；生产 https://api.bilibili.com）
    api_base: String,
    /// 直播 API 基址（生产 https://api.live.bilibili.com，与视频 API 不同域）
    live_base: String,
    /// b23 短链基址（测试可指向本地 mock；生产 https://b23.tv）
    b23_base: String,
    /// BI 轮：可选 B 站 Cookie（None = 无凭据，零漂移；Some = 出站加 Cookie 头）
    cookie: Option<String>,
}

impl BiliClient {
    pub fn new() -> Self {
        Self::with_parts("https://api.bilibili.com", "https://api.live.bilibili.com", "https://b23.tv")
    }

    /// 测试专用：自定义 api/b23 基址（指向本地 mock；live 同 api）。
    #[allow(dead_code)]
    pub fn with_base(api_base: &str) -> Self {
        Self::with_parts(api_base, api_base, api_base)
    }

    pub fn with_parts(api_base: &str, live_base: &str, b23_base: &str) -> Self {
        // 实测（2026-11-21，本机出口）：view 端点对 Chrome 样 UA + 无 Cookie 返回 412 风控页，
        // 对空/非浏览器 UA 放行 200——与常见文档"需浏览器样 UA"相反。此处不设 UA（reqwest 默认），
        // 仅保留 Referer；严禁 Cookie/伪装登录。
        let http = reqwest::Client::builder()
            .default_headers({
                use reqwest::header::{HeaderMap, HeaderValue};
                let mut h = HeaderMap::new();
                h.insert("Referer", HeaderValue::from_static("https://www.bilibili.com/"));
                h
            })
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .expect("bili client");
        Self {
            http,
            api_base: api_base.trim_end_matches('/').into(),
            live_base: live_base.trim_end_matches('/').into(),
            b23_base: b23_base.trim_end_matches('/').into(),
            cookie: None,
        }
    }

    /// BI 轮：以现 cookie 派生新 client（调用点读 store kv 现值传入；None/空 = 无凭据，零漂移）。
    pub fn with_cookie(&self, cookie: Option<&str>) -> Self {
        let mut c = self.clone();
        c.cookie = cookie.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        c
    }

    /// 出站 GET：有 cookie → 加 `Cookie` 头；无 → 与既往逐字节一致（零漂移）。
    fn get_req(&self, url: &str) -> reqwest::RequestBuilder {
        let rb = self.http.get(url);
        match &self.cookie {
            Some(c) => rb.header("Cookie", c.clone()),
            None => rb,
        }
    }

    /// b23.tv 短链解析：跟随 302 重定向，返回最终 URL 字符串。
    pub async fn resolve_b23(&self, code: &str) -> Result<String, BiliError> {
        let resp = self
            .get_req(&format!("{}/{}", self.b23_base, code))
            .send()
            .await
            .map_err(|e| BiliError::Network(e.to_string()))?;
        Ok(resp.url().to_string())
    }

    /// 视频信息（bvid 或 aid）。
    pub async fn fetch_video(&self, id: &str, is_aid: bool) -> Result<VideoCard, BiliError> {
        let url = if is_aid {
            format!("{}/x/web-interface/view?aid={id}", self.api_base)
        } else {
            format!("{}/x/web-interface/view?bvid={id}", self.api_base)
        };
        let resp = self
            .get_req(&url)
            .send()
            .await
            .map_err(|e| BiliError::Network(e.to_string()))?;
        let v: serde_json::Value = resp.json().await.map_err(|e| BiliError::Network(e.to_string()))?;
        let code = v["code"].as_i64().unwrap_or(-1);
        if code == -404 {
            return Err(BiliError::NotFound);
        }
        if code != 0 {
            // -352（缺 WBI/疑似自动化）、-412（IP 风控）等一律容忍降级
            return Err(BiliError::RiskControl);
        }
        let data = &v["data"];
        // code=0 但 data 为空/缺 title = 静默风控，容忍降级
        let title = data["title"].as_str().unwrap_or("");
        if title.is_empty() {
            return Err(BiliError::RiskControl);
        }
        Ok(VideoCard {
            title: title.to_string(),
            up: data["owner"]["name"].as_str().unwrap_or("").to_string(),
            duration_secs: data["duration"].as_i64().unwrap_or(0),
            view: data["stat"]["view"].as_i64().unwrap_or(0),
            danmaku: data["stat"]["danmaku"].as_i64().unwrap_or(0),
            reply: data["stat"]["reply"].as_i64().unwrap_or(0),
            desc: data["desc"].as_str().unwrap_or("").to_string(),
            aid: data["aid"].as_i64().unwrap_or(0),
            uid: data["owner"]["mid"].as_i64().unwrap_or(0),
        })
    }

    /// UI3q B5（§11.2/§11.3）：点赞写操作。oid=aid，csrf=bili_jct（cookie 解析）；无 csrf → NoCsrf。
    /// 风控 412/-352/-101 → RiskControl/AuthExpired（§11.4 停写面）；其它 code → Failed（不停写）。
    pub async fn like_video(&self, oid: i64, csrf: &str) -> Result<(), BiliWriteError> {
        let url = format!(
            "{}/x/web-interface/archive/like?oid={oid}&csrf={}",
            self.api_base,
            urlencode_csrf(csrf)
        );
        let aid = oid.to_string();
        self.write_post(&url, &[("aid", aid.as_str()), ("bvid", "")])
            .await
            .map(|_| ())
    }

    /// UI3q B5（§11.2）：评论写操作（reply 端点，oid=aid，rpid=0 = 主评；mode=0 不置顶）。
    pub async fn comment_video(&self, oid: i64, csrf: &str, msg: &str) -> Result<(), BiliWriteError> {
        let url = format!("{}/x/v2/reply", self.api_base);
        let oid_s = oid.to_string();
        let csrf_s = urlencode_csrf(csrf);
        let msg_s = msg.trim().to_string();
        self.write_post(
            &url,
            &[
                ("oid", oid_s.as_str()),
                ("mode", "0"),
                ("csrf", csrf_s.as_str()),
                ("rpid", "0"),
                ("message", msg_s.as_str()),
            ],
        )
        .await
        .map(|_| ())
    }

    /// 写操作共用 POST：带 Cookie（cookie 非 None）；返回 code（>=0 = 业务成功）。
    async fn write_post(&self, url: &str, form: &[(&str, &str)]) -> Result<i64, BiliWriteError> {
        let pair: Vec<(String, String)> = form.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect();
        let mut rb = self.http.post(url);
        if let Some(c) = &self.cookie {
            rb = rb.header("Cookie", c.clone());
        }
        let resp = rb
            .form(&pair)
            .send()
            .await
            .map_err(|e| BiliWriteError::Failed(e.to_string()))?;
        let status = resp.status();
        if status.as_u16() == 412 {
            return Err(BiliWriteError::RiskControl("HTTP 412".into()));
        }
        let v: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| BiliWriteError::Failed(e.to_string()))?;
        let code = v["code"].as_i64().unwrap_or(-1);
        match code {
            0 => Ok(0),
            -352 | -500 => Err(BiliWriteError::RiskControl(format!("code {code}"))),
            -101 => Err(BiliWriteError::AuthExpired("code -101".into())),
            _ => Err(BiliWriteError::Failed(format!("code {code}"))),
        }
    }
    /// 直播状态（room_init 解析真实 room_id 与 live_status；getInfoByRoom 取标题/主播名）。
    pub async fn fetch_live(&self, room_id: &str) -> Result<LiveCard, BiliError> {
        let init_url = format!("{}/room/v1/Room/room_init?id={room_id}", self.live_base);
        let resp = self
            .get_req(&init_url)
            .send()
            .await
            .map_err(|e| BiliError::Network(e.to_string()))?;
        let v: serde_json::Value = resp.json().await.map_err(|e| BiliError::Network(e.to_string()))?;
        let code = v["code"].as_i64().unwrap_or(-1);
        if code != 0 {
            // 房间不存在（code=60005 等）→ NotFound；其他按风控/失败容忍
            return Err(BiliError::NotFound);
        }
        let real_room = v["data"]["room_id"].as_i64().unwrap_or(0);
        let status = v["data"]["live_status"].as_i64().unwrap_or(0);
        let init_uid = v["data"]["uid"].as_i64().unwrap_or(0);
        if real_room == 0 {
            return Err(BiliError::NotFound);
        }
        let info_url = format!(
            "{}/xlive/web-room/v1/index/getInfoByRoom?room_id={real_room}",
            self.live_base
        );
        let resp = self.get_req(&info_url).send().await.map_err(|e| BiliError::Network(e.to_string()))?;
        let v: serde_json::Value = resp.json().await.map_err(|e| BiliError::Network(e.to_string()))?;
        // getInfoByRoom 可能整体风控（-352，无 Cookie 场景实测）：标题/主播名全部容错；
        // 主播名从 room_init 的 uid + live_user/v1/Master/info 兜底。
        let mut title = v["data"]["roominfo"]["title"].as_str().unwrap_or("").to_string();
        let mut uname = v["data"]["anchorinfo"]["base_info"]["uname"].as_str().unwrap_or("").to_string();
        if uname.is_empty() && init_uid != 0 {
            let master_url = format!("{}/live_user/v1/Master/info?uid={init_uid}", self.live_base);
            if let Ok(resp) = self.get_req(&master_url).send().await
                && let Ok(mv) = resp.json::<serde_json::Value>().await {
                    uname = mv["data"]["info"]["uname"].as_str().unwrap_or("").to_string();
                }
        }
        if title.is_empty() {
            title = format!("房间 {real_room}");
        }
        Ok(LiveCard { status, title, uname })
    }
}

/// UI3q B5：CSRF 值转义（bili_jct 为 URL 安全字符，防御性 replace）。
fn urlencode_csrf(csrf: &str) -> String {
    csrf.replace('+', "%2B")
        .replace(' ', "%20")
        .replace('#', "%23")
        .replace('&', "%26")
}

/// UI3q B5（§11.3）：从完整 Cookie 字符串解析 bili_jct（写操作 CSRF）；缺失 → None。
pub fn extract_bili_jct(cookie: &str) -> Option<String> {
    for part in cookie.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix("bili_jct=") {
            let v = v.trim().to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// nav 健康检查基址（测试可指向本地 mock；通过 `_CHECK_BASE` 环境变量覆盖）。
const NAV_URL: &str = "https://api.bilibili.com/x/web-interface/nav";

/// BI 轮健康检查：GET nav（带 Cookie），校验凭据有效。
/// 成功 → Ok(BiliIdentity)；凭据失效（code -101 / isLogin=false）→ Err("凭据失效或未登录")；
/// 其他非 0 code → Err("B 站返回 code {code}")；网络/非 200 → Err 摘要。响应体不落日志全文。
pub async fn check_credential(cookie: &str) -> Result<BiliIdentity, String> {
    check_credential_at(NAV_URL, cookie).await
}

/// 可注入基址的检查实现（测试指向本地 mock）。
pub async fn check_credential_at(url: &str, cookie: &str) -> Result<BiliIdentity, String> {
    let cookie = cookie.trim();
    if cookie.is_empty() {
        return Err("未配置 Cookie".to_string());
    }
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .default_headers({
            use reqwest::header::{HeaderMap, HeaderValue};
            let mut h = HeaderMap::new();
            h.insert(
                "User-Agent",
                HeaderValue::from_static("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36"),
            );
            h.insert("Referer", HeaderValue::from_static("https://www.bilibili.com/"));
            h
        })
        .build()
        .map_err(|e| format!("客户端构造失败: {e}"))?;
    let resp = http
        .get(url)
        .header("Cookie", cookie)
        .send()
        .await
        .map_err(|e| format!("网络错误: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let v: serde_json::Value = resp.json().await.map_err(|e| format!("响应解析失败: {e}"))?;
    let code = v["code"].as_i64().unwrap_or(-1);
    let is_login = v["data"]["isLogin"].as_bool().unwrap_or(false);
    if code == 0 && is_login {
        let mid = v["data"]["mid"].as_i64().map(|n| n.to_string()).unwrap_or_default();
        let uname = v["data"]["uname"].as_str().unwrap_or("").to_string();
        return Ok(BiliIdentity { mid, uname });
    }
    if code == -101 || !is_login {
        return Err("凭据失效或未登录".to_string());
    }
    Err(format!("B 站返回 code {code}"))
}

/// 视频信息卡。
#[derive(Debug, Clone, Deserialize)]
pub struct VideoCard {
    pub title: String,
    pub up: String,
    pub duration_secs: i64,
    pub view: i64,
    pub danmaku: i64,
    pub reply: i64,
    pub desc: String,
    /// UI3q B5：视频 aid（评论写操作 oid）。
    pub aid: i64,
    /// UI3q B5：UP 主 uid。
    pub uid: i64,
}

/// 直播信息卡。status: 1=直播中 2=轮播中 0=未开播。
#[derive(Debug, Clone, Deserialize)]
pub struct LiveCard {
    pub status: i64,
    pub title: String,
    pub uname: String,
}

/// 从文本提取第一个 B站目标（优先级：live > b23 > BV > av）。
pub fn parse_targets(text: &str) -> Option<BiliTarget> {
    // 直播：live.bilibili.com/ 后的数字（含 /h5/ 形态）
    if let Some(idx) = text.find("live.bilibili.com/") {
        let rest = &text[idx + "live.bilibili.com/".len()..];
        let rest = rest.strip_prefix("h5/").unwrap_or(rest);
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return Some(BiliTarget::Live { room_id: digits });
        }
    }
    // b23.tv 短链：返回码由调用方 resolve 后二次 parse（这里提取 code）
    if let Some(code) = extract_b23(text) {
        let _ = code; // 哨兵：调用方应先 resolve_b23 再二次 parse；此处不直接返回目标
    }
    // BV：带边界（防普通文本误命中）
    if let Some(id) = extract_bv(text) {
        return Some(BiliTarget::Video { id, is_aid: false });
    }
    // av：带边界
    if let Some(id) = extract_av(text) {
        return Some(BiliTarget::Video { id, is_aid: true });
    }
    None
}

/// 提取 b23.tv 短链码。
pub fn extract_b23(text: &str) -> Option<String> {
    let idx = text.find("b23.tv/")?;
    let rest = &text[idx + "b23.tv/".len()..];
    let code: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if code.is_empty() {
        None
    } else {
        Some(code)
    }
}

/// 提取 BV 号（带边界）。
pub fn extract_bv(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("BV") {
        let start = search_from + rel;
        let end = start + 2 + 10;
        if end > text.len() {
            break;
        }
        let candidate = &text[start + 2..end];
        if !candidate.chars().all(|c| c.is_ascii_alphanumeric()) {
            search_from = start + 2;
            continue;
        }
        // 边界：前一个字符与后一个字符都不是字母数字
        let prev_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let next_ok = end == text.len() || !bytes[end].is_ascii_alphanumeric();
        if prev_ok && next_ok {
            return Some(format!("BV{candidate}"));
        }
        search_from = start + 2;
    }
    None
}

/// 提取 av 号（带边界，3~15 位数字）。
pub fn extract_av(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find("av") {
        let start = search_from + rel;
        let digits: String = lower[start + 2..].chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() < 3 || digits.len() > 15 {
            search_from = start + 2;
            continue;
        }
        let end = start + 2 + digits.len();
        let prev_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let next_ok = end >= text.len() || !bytes[end].is_ascii_alphanumeric();
        if prev_ok && next_ok {
            return Some(digits);
        }
        search_from = start + 2;
    }
    None
}

/// 视频卡 → 回复文本（逐字模板）。
pub fn format_video(card: &VideoCard) -> String {
    let mut s = format!(
        "【B站视频】{}\nUP：{}\n时长 {}｜播放 {}｜弹幕 {}｜评论 {}",
        card.title,
        card.up,
        fmt_duration(card.duration_secs),
        card.view,
        card.danmaku,
        card.reply,
    );
    let desc: String = card.desc.chars().take(80).collect();
    if !desc.trim().is_empty() {
        s.push('\n');
        s.push_str(&desc);
    }
    s
}

/// 直播卡 → 回复文本（逐字模板）。
pub fn format_live(card: &LiveCard) -> String {
    let status = match card.status {
        1 => "直播中",
        2 => "轮播中",
        _ => "未开播",
    };
    format!("【B站直播】{}\n主播：{}\n状态：{}", card.title, card.uname, status)
}

/// 秒 → "mm:ss"；≥3600 → "h:mm:ss"。
fn fmt_duration(secs: i64) -> String {
    let s = secs.max(0);
    let h = s / 3600;
    let m = (s % 3600) / 60;
    let sec = s % 60;
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m:02}:{sec:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;

    #[test]
    fn parse_targets_matrix() {
        // 裸 BV
        assert_eq!(
            parse_targets("看看这个 BV1GJ411x7h7"),
            Some(BiliTarget::Video { id: "BV1GJ411x7h7".into(), is_aid: false })
        );
        // URL 包裹
        assert_eq!(
            parse_targets("https://www.bilibili.com/video/BV1xx411c7mD?spm=x"),
            Some(BiliTarget::Video { id: "BV1xx411c7mD".into(), is_aid: false })
        );
        // av 号
        assert_eq!(parse_targets("av170001"), Some(BiliTarget::Video { id: "170001".into(), is_aid: true }));
        // live URL
        assert_eq!(
            parse_targets("https://live.bilibili.com/21452505"),
            Some(BiliTarget::Live { room_id: "21452505".into() })
        );
        // live h5 形态
        assert_eq!(
            parse_targets("https://live.bilibili.com/h5/21452505"),
            Some(BiliTarget::Live { room_id: "21452505".into() })
        );
        // 无链接 → None
        assert_eq!(parse_targets("今天天气不错"), None);
        // B 后不足 10 位不误命中（BV 需恰好 10 位字母数字且带边界）
        assert_eq!(parse_targets("BV123"), None);
        // 超过 10 位（11 位）→ 边界破坏 → 不命中
        assert_eq!(parse_targets("BV1GJ411x7h7X"), None);
        // b23 短链：parse_targets 不直接处理（哨兵），extract_b23 提取码
        assert_eq!(extract_b23("https://b23.tv/abc123"), Some("abc123".into()));
        assert_eq!(parse_targets("https://b23.tv/abc123"), None, "b23 由调用方 resolve 后二次 parse");
        // 优先级：live > BV
        assert_eq!(
            parse_targets("live.bilibili.com/1 和 BV1GJ411x7h7"),
            Some(BiliTarget::Live { room_id: "1".into() })
        );
    }

    #[test]
    fn format_video_template() {
        let card = VideoCard {
            title: "测试视频".into(),
            up: "测试UP".into(),
            duration_secs: 61,
            view: 12345,
            danmaku: 678,
            reply: 90,
            desc: String::new(),
            aid: 123,
            uid: 456,
        };
        let s = format_video(&card);
        assert!(s.starts_with("【B站视频】测试视频\nUP：测试UP\n"), "{s}");
        assert!(s.contains("时长 01:01｜播放 12345｜弹幕 678｜评论 90"), "{s}");
        assert_eq!(s.lines().count(), 3, "desc 空不应有第 4 行: {s}");
        // desc 非空 → 追加前 80 字
        let mut long_desc = String::new();
        for i in 0..100 {
            long_desc.push_str(&format!("描{i}"));
        }
        let card2 = VideoCard { desc: long_desc, duration_secs: 3661, ..card };
        let s2 = format_video(&card2);
        assert!(s2.contains("时长 1:01:01"), "≥3600 → h:mm:ss: {s2}");
        let desc_line = s2.lines().last().unwrap();
        assert_eq!(desc_line.chars().count(), 80, "desc 截前 80 字");
    }

    #[test]
    fn format_live_template() {
        let card = LiveCard { status: 1, title: "测试直播".into(), uname: "测试主播".into() };
        assert_eq!(format_live(&card), "【B站直播】测试直播\n主播：测试主播\n状态：直播中");
        let off = LiveCard { status: 0, title: card.title.clone(), uname: card.uname.clone() };
        assert!(format_live(&off).ends_with("状态：未开播"));
        let replay = LiveCard { status: 2, title: card.title.clone(), uname: card.uname.clone() };
        assert!(format_live(&replay).ends_with("状态：轮播中"));
    }

    /// BI 轮零漂移：无 cookie → 出站无 Cookie 头；有 cookie → 头正确。mock view 端点收头记录。
    #[tokio::test]
    async fn bili_client_cookie_injection_zero_drift() {
        use std::sync::Mutex;
        // 记录每次请求的 Cookie 头（None 表示无该头）
        let seen: std::sync::Arc<Mutex<Vec<Option<String>>>> = std::sync::Arc::new(Mutex::new(Vec::new()));
        let seen2 = std::sync::Arc::clone(&seen);
        let app = axum::Router::new().route(
            "/x/web-interface/view",
            axum::routing::get(move |headers: axum::http::HeaderMap| {
                let s = std::sync::Arc::clone(&seen2);
                async move {
                    let c = headers.get("cookie").and_then(|v| v.to_str().ok()).map(|x| x.to_string());
                    s.lock().unwrap().push(c);
                    axum::Json(serde_json::json!({
                        "code": 0,
                        "data": { "title": "T", "owner": { "name": "U" }, "duration": 1,
                                  "stat": { "view": 1, "danmaku": 0, "reply": 0 }, "desc": "" }
                    }))
                }
            }),
        );
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let base = format!("http://{addr}");

        // 无 cookie：零漂移——请求无 Cookie 头
        let c_none = BiliClient::with_base(&base);
        c_none.fetch_video("BV1xx411c7mD", false).await.unwrap();
        // 有 cookie：注入头部
        let c_some = BiliClient::with_base(&base).with_cookie(Some("SESSDATA=abc; bili_jct=def"));
        c_some.fetch_video("BV1xx411c7mD", false).await.unwrap();

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], None, "无 cookie → 请求不得带 Cookie 头（零漂移）");
        assert_eq!(got[1].as_deref(), Some("SESSDATA=abc; bili_jct=def"), "有 cookie → 头正确注入");
    }

    /// UI3q B5 §11.3：从完整 Cookie 串解析 bili_jct（CSRF）。
    #[test]
    fn extract_bili_jct_matrix() {
        assert_eq!(extract_bili_jct("SESSDATA=abc; bili_jct=XYZ"), Some("XYZ".into()));
        assert_eq!(extract_bili_jct("bili_jct=  Q7 "), Some("Q7".into()), "trim 前后空白");
        assert_eq!(extract_bili_jct("SESSDATA=abc; DedeUserID=1"), None, "无 bili_jct → None");
        assert_eq!(extract_bili_jct("bili_jct="), None, "空值 → None");
        assert_eq!(extract_bili_jct(""), None, "空 cookie → None");
        // 多段取第一段命中
        assert_eq!(extract_bili_jct("a=1; bili_jct=first; bili_jct=second"), Some("first".into()));
    }

    /// UI3q B5 §11.2/§11.4：写操作 code 路径（0=ok / -352·-500=风控 / -101=失效 / 其它=failed，
    /// HTTP 412=风控）。mock 端点收 form（oid/csrf/message）与 Cookie 头；三台 mock 分别回
    /// -352（风控停写面）/ -101（凭据失效面）/ 412（HTTP 级风控面），reply 恒 0（成功面）。
    #[tokio::test]
    async fn bili_write_code_paths() {
        use std::sync::Arc;
        use std::sync::Mutex;

        /// 写操作 mock：like 回 like_code（或 412 状态）；reply 恒 0；seen 记录 form 体 + Cookie 在否。
        async fn write_mock(like_code: i64, http_412: bool) -> (String, Arc<Mutex<Vec<String>>>)  {
            
            let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
            let s_like = Arc::clone(&seen);
            let s_reply = Arc::clone(&seen);
            let like412 = http_412;
            let app = axum::Router::new()
                .route(
                    "/x/web-interface/archive/like",
                    axum::routing::post(move |req: axum::extract::Request| {
                        let s = Arc::clone(&s_like);
                        async move {
                            let (parts, body) = req.into_parts();
                            let b = axum::body::to_bytes(body, 65536).await.unwrap();
                            let form = String::from_utf8(b.to_vec()).unwrap();
                            s.lock().unwrap().push(format!("like|cookie={}|{form}", parts.headers.get("cookie").is_some()));
                            let resp: axum::response::Response = if like412 {
                                axum::http::StatusCode::from_u16(412).unwrap().into_response()
                            } else {
                                axum::Json(serde_json::json!({ "code": like_code, "data": {} })).into_response()
                            };
                            resp
                        }
                    }),
                )
                .route(
                    "/x/v2/reply",
                    axum::routing::post(move |req: axum::extract::Request| {
                        let s = Arc::clone(&s_reply);
                        async move {
                            let (parts, body) = req.into_parts();
                            let b = axum::body::to_bytes(body, 65536).await.unwrap();
                            let form = String::from_utf8(b.to_vec()).unwrap();
                            s.lock().unwrap().push(format!("reply|cookie={}|{form}", parts.headers.get("cookie").is_some()));
                            axum::Json(serde_json::json!({ "code": 0, "data": {} }))
                        }
                    }),
                );
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = l.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
            (format!("http://{addr}"), seen)
        }

        // 风控停写面：like 回 -352 → RiskControl；comment 回 0 → 成功（form 全字段断言）
        let (base1, seen1) = write_mock(-352, false).await;
        let c1 = BiliClient::with_base(&base1).with_cookie(Some("SESSDATA=x; bili_jct=CSRFV"));
        let e = c1.like_video(123, "CSRFV").await.unwrap_err();
        assert!(matches!(e, BiliWriteError::RiskControl(_)), "like -352 → 风控: {e:?}");
        c1.comment_video(789, "CSRFV", " 不错呀 ").await.unwrap();
        {
            let s = seen1.lock().unwrap();
            assert_eq!(s.len(), 2);
            assert!(s[0].starts_with("like|cookie=true"), "like 带 Cookie: {}", s[0]);
            let lk = &s[0];
            assert!(lk.contains("aid=123"), "like form 含 aid（oid 经 URL query）: {lk}");
            let rp = &s[1];
            assert!(rp.starts_with("reply|cookie=true"), "comment 带 Cookie: {rp}");
            assert!(rp.contains("oid=789") && rp.contains("csrf=CSRFV"), "comment 目标与 csrf: {rp}");
            assert!(rp.contains("message=") && rp.contains("rpid=0") && rp.contains("mode=0"), "正文/主评/非置顶: {rp}");
        }

        // 凭据失效面：like 回 -101 → AuthExpired（§11.4 停写面）
        let (base2, _seen2) = write_mock(-101, false).await;
        let c2 = BiliClient::with_base(&base2).with_cookie(Some("SESSDATA=x; bili_jct=CSRFV"));
        let e2 = c2.like_video(1, "CSRFV").await.unwrap_err();
        assert!(matches!(e2, BiliWriteError::AuthExpired(_)), "-101 → 凭据失效: {e2:?}");

        // HTTP 级风控面：412 → RiskControl（§11.4 停写面）
        let (base3, _seen3) = write_mock(0, true).await;
        let c3 = BiliClient::with_base(&base3).with_cookie(Some("SESSDATA=x; bili_jct=CSRFV"));
        let e3 = c3.like_video(1, "CSRFV").await.unwrap_err();
        assert!(matches!(e3, BiliWriteError::RiskControl(ref m) if m.contains("412")), "412 → 风控: {e3:?}");

        // 非风控 code（如 -500 外的未知码 → Failed 不停写）；comment 传 0 目标亦不 panic
        let (base4, _seen4) = write_mock(-403, false).await;
        let c4 = BiliClient::with_base(&base4).with_cookie(Some("SESSDATA=x; bili_jct=CSRFV"));
        let e4 = c4.like_video(1, "CSRFV").await.unwrap_err();
        assert!(matches!(e4, BiliWriteError::Failed(_)), "未知 code → Failed（不停写）: {e4:?}");
    }
}
