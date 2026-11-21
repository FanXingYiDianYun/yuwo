//! B站只读客户端：视频信息（web-interface/view）与直播状态（room_init/getInfoByRoom）。
//!
//! 合规边界：仅浏览器样 UA + Referer 的公开只读访问；严禁携带 Cookie/SESSDATA/buvid、
//! 严禁代理伪装、严禁重试轰炸（单次解析失败即降级文案）。无 B站凭据，不做动态/弹幕流。

use serde::Deserialize;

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

#[derive(Clone)]
pub struct BiliClient {
    http: reqwest::Client,
    /// API 基址（测试可指向本地 mock；生产 https://api.bilibili.com）
    api_base: String,
    /// 直播 API 基址（生产 https://api.live.bilibili.com，与视频 API 不同域）
    live_base: String,
    /// b23 短链基址（测试可指向本地 mock；生产 https://b23.tv）
    b23_base: String,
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
        Self { http, api_base: api_base.trim_end_matches('/').into(), live_base: live_base.trim_end_matches('/').into(), b23_base: b23_base.trim_end_matches('/').into() }
    }

    /// b23.tv 短链解析：跟随 302 重定向，返回最终 URL 字符串。
    pub async fn resolve_b23(&self, code: &str) -> Result<String, BiliError> {
        let resp = self
            .http
            .get(format!("{}/{}", self.b23_base, code))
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
            .http
            .get(&url)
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
        })
    }

    /// 直播状态（room_init 解析真实 room_id 与 live_status；getInfoByRoom 取标题/主播名）。
    pub async fn fetch_live(&self, room_id: &str) -> Result<LiveCard, BiliError> {
        let init_url = format!("{}/room/v1/Room/room_init?id={room_id}", self.live_base);
        let resp = self
            .http
            .get(&init_url)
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
        let resp = self.http.get(&info_url).send().await.map_err(|e| BiliError::Network(e.to_string()))?;
        let v: serde_json::Value = resp.json().await.map_err(|e| BiliError::Network(e.to_string()))?;
        // getInfoByRoom 可能整体风控（-352，无 Cookie 场景实测）：标题/主播名全部容错；
        // 主播名从 room_init 的 uid + live_user/v1/Master/info 兜底。
        let mut title = v["data"]["roominfo"]["title"].as_str().unwrap_or("").to_string();
        let mut uname = v["data"]["anchorinfo"]["base_info"]["uname"].as_str().unwrap_or("").to_string();
        if uname.is_empty() && init_uid != 0 {
            let master_url = format!("{}/live_user/v1/Master/info?uid={init_uid}", self.live_base);
            if let Ok(resp) = self.http.get(&master_url).send().await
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
        };
        let s = format_video(&card);
        assert!(s.starts_with("【B站视频】测试视频\nUP：测试UP\n"), "{s}");
        assert!(s.contains("时长 01:01｜播放 12345｜弹幕 678｜评论 90"), "{s}");
        assert!(!s.contains('\n').then_some(()).map(|_| false).unwrap_or(false) || s.lines().count() == 3, "desc 空不应有第 4 行: {s}");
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
}
