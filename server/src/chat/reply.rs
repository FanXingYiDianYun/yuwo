//! 出站拆条（最小集）：按 "|||" 分割、trim、滤空、单条 2000 字符截断。

const MAX_BUBBLE_CHARS: usize = 2000;

pub fn parse_reply(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in text.split("|||") {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        if t.chars().count() > MAX_BUBBLE_CHARS {
            out.push(t.chars().take(MAX_BUBBLE_CHARS).collect());
        } else {
            out.push(t.to_string());
        }
    }
    out
}

/// W 轮：单段截断，与 parse_reply 的 2000 字符气泡上限逐字一致（流式早发路径复用；非流式路径不动）。
pub fn truncate_bubble(seg: &str) -> String {
    if seg.chars().count() > MAX_BUBBLE_CHARS {
        seg.chars().take(MAX_BUBBLE_CHARS).collect()
    } else {
        seg.to_string()
    }
}

/// W 轮：从 pending 抽走所有「完整段」（段后含 `|||`）；未完成尾部留在 pending（就地改）。
/// 段语义与 parse_reply 逐一对齐：每个 `|||` 切分、trim、滤空、单条 2000 截断。
/// 流式早发与等价哨兵测试（stream_split_matches_parse_reply）共用此单一来源。
pub fn drain_complete_segments(pending: &mut String) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(pos) = pending.find("|||") {
        let seg = pending[..pos].to_string();
        *pending = pending[pos + 3..].to_string();
        let t = seg.trim();
        if t.is_empty() {
            continue;
        }
        out.push(truncate_bubble(t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_multiple_segments() {
        assert_eq!(parse_reply("a|||b|||c"), vec!["a", "b", "c"]);
    }

    #[test]
    fn drops_empty_segments() {
        // 常规：a + 6 个 | + b → split("|||") 得 ["a","","b"] → 空段滤掉
        assert_eq!(parse_reply("a||||||b"), vec!["a", "b"]);
        // 空白段滤掉
        assert_eq!(parse_reply("a||| |||b"), vec!["a", "b"]);
        // 奇数个 | 会残留单个 | 在气泡内（模型侧约定只用 |||，此处保持宽容）
        assert_eq!(parse_reply("a|||||||b"), vec!["a", "|b"]);
    }

    #[test]
    fn no_separator_returns_single() {
        assert_eq!(parse_reply("hello"), vec!["hello"]);
    }

    #[test]
    fn trims_segments() {
        assert_eq!(parse_reply("  a  |||  b "), vec!["a", "b"]);
    }

    #[test]
    fn truncates_overlong_bubble() {
        let long = "x".repeat(2500);
        let out = parse_reply(&long);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].chars().count(), 2000);
    }
}
