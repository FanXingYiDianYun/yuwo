//! 群聊安静时段（对外静默，移植原项目 1.3.0）：时段内群里仅主人可唤醒。
//!
//! 纯函数设计（可测性红线）：now_minutes 由调用方传入，本模块内部不读时钟。

/// "HH:MM" → 当日分钟数 0..=1439；非法格式返回 None。
/// 严格两位 HH:MM（"9:00"/"23:5"/"23:00extra" 均非法），与 put_config 校验口径一致。
pub fn parse_hhmm(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    // 数字字符 → 0..=9（非数字 → None）
    let digit = |c: u8| -> Option<u32> { c.is_ascii_digit().then_some((c - b'0') as u32) };
    let hours = digit(b[0])? * 10 + digit(b[1])?;
    let minutes = digit(b[3])? * 10 + digit(b[4])?;
    if hours > 23 || minutes > 59 {
        return None;
    }
    Some(hours * 60 + minutes)
}

/// 安静时段判定（纯函数）。
/// - start/end 任一解析失败 → false（不静默，防静默失效）；
/// - start == end → true（全天静默，显式语义）；
/// - start < end（日内）→ now >= start && now < end；
/// - start > end（跨天）→ now >= start || now < end。
pub fn quiet_active(start: &str, end: &str, now_minutes: u32) -> bool {
    let Some(s) = parse_hhmm(start) else { return false };
    let Some(e) = parse_hhmm(end) else { return false };
    if s == e {
        return true;
    }
    if s < e {
        now_minutes >= s && now_minutes < e
    } else {
        now_minutes >= s || now_minutes < e
    }
}

/// 当前本地时间的分钟数（供 hub 调用方传入，便于测试注入）。
pub fn now_local_minutes() -> u32 {
    use chrono::Timelike as _;
    let now = chrono::Local::now();
    now.hour() * 60 + now.minute()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hhmm_shapes() {
        assert_eq!(parse_hhmm("09:00"), Some(540));
        assert_eq!(parse_hhmm("23:59"), Some(1439));
        assert_eq!(parse_hhmm("00:00"), Some(0));
        assert_eq!(parse_hhmm("23:60"), None, "分钟 >59 非法");
        assert_eq!(parse_hhmm("24:00"), None, "小时 >23 非法");
        assert_eq!(parse_hhmm("9:00"), None, "必须两位小时");
        assert_eq!(parse_hhmm("23:5"), None, "必须两位分钟");
        assert_eq!(parse_hhmm("23:00extra"), None);
        assert_eq!(parse_hhmm("xx:yy"), None);
    }

    #[test]
    fn intraday_window() {
        // 09:00-12:00 @10:00 true、@13:00 false
        assert!(quiet_active("09:00", "12:00", 10 * 60));
        assert!(!quiet_active("09:00", "12:00", 13 * 60));
    }

    #[test]
    fn cross_day_window() {
        // 23:00-06:00 @23:30 true、@12:00 false、@05:59 true
        assert!(quiet_active("23:00", "06:00", 23 * 60 + 30));
        assert!(!quiet_active("23:00", "06:00", 12 * 60));
        assert!(quiet_active("23:00", "06:00", 5 * 60 + 59));
    }

    #[test]
    fn boundaries() {
        // 恰 start → true；恰 end → false（左闭右开）
        assert!(quiet_active("09:00", "12:00", 9 * 60));
        assert!(!quiet_active("09:00", "12:00", 12 * 60));
        // 跨天边界的恰 end：23:00-06:00 @06:00 → false
        assert!(!quiet_active("23:00", "06:00", 6 * 60));
    }

    #[test]
    fn same_start_end_is_all_day() {
        // start == end → 全天静默
        assert!(quiet_active("09:00", "09:00", 0));
        assert!(quiet_active("09:00", "09:00", 1439));
    }

    #[test]
    fn invalid_input_is_false() {
        // 任一非法 → false（不静默，防静默失效）
        assert!(!quiet_active("bogus", "12:00", 540));
        assert!(!quiet_active("09:00", "bogus", 540));
    }
}
