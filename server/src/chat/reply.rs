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
