//! 出站拆条（最小集）：按 "|||" 分割、trim、滤空、单条 2000 字符截断。
//! UI-3c A6：无 "|||" 且全文 >60 字时，回退按句末标点（。！？!?\n）贪心切分为 ≤3 条、每条 ≤80 字；
//! 切不出则原样返回。标记剥离与清洗发生在调用方，顺序不变。

const MAX_BUBBLE_CHARS: usize = 2000;
/// A6：回退切分的最小全文长度（>60 字才尝试切分）
const FALLBACK_MIN_CHARS: usize = 60;
/// A6：回退切分单条上限
const FALLBACK_MAX_CHUNK: usize = 80;
/// A6：回退切分最多条数
const FALLBACK_MAX_PARTS: usize = 3;

pub fn parse_reply(text: &str) -> Vec<String> {
    // A6：无 "|||" 的长文本回退切分（>60 字）；含 "|||" 或短文走原路径
    if !text.contains("|||") {
        let trimmed = text.trim();
        if trimmed.chars().count() > FALLBACK_MIN_CHARS {
            if let Some(parts) = fallback_split(trimmed) {
                return parts;
            }
        }
    }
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

/// A6：贪心切分——按句末标点（含标点本身）断句，合并为 ≤FALLBACK_MAX_PARTS 条、每条 ≤FALLBACK_MAX_CHUNK 字。
/// 切不出（无断点 / 单句超长 / 溢出）→ None（原样返回）。纯函数、确定性。
fn fallback_split(text: &str) -> Option<Vec<String>> {
    // 断点：句末标点之后（标点保留在前一段内）
    let pieces: Vec<String> = {
        let mut out = Vec::new();
        let mut cur = String::new();
        for c in text.chars() {
            cur.push(c);
            if matches!(c, '。' | '.' | '！' | '!' | '？' | '?' | '\n') {
                let t = cur.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
                cur = String::new();
            }
        }
        let rest = cur.trim();
        if !rest.is_empty() {
            out.push(rest.to_string());
        }
        out
    };
    if pieces.len() < 2 {
        return None; // 无可用断点 → 切不出
    }
    // 贪心合并：同段拼接不超 80 字；单句本身超 80 字 → 切不出
    let mut out: Vec<String> = Vec::new();
    let mut buf = String::new();
    for p in &pieces {
        if p.chars().count() > FALLBACK_MAX_CHUNK {
            return None;
        }
        if buf.is_empty() {
            buf = p.clone();
        } else {
            let len = buf.chars().count() + p.chars().count();
            if len > FALLBACK_MAX_CHUNK {
                out.push(std::mem::take(&mut buf));
                buf = p.clone();
            } else {
                buf.push_str(p);
            }
        }
        if out.len() >= FALLBACK_MAX_PARTS {
            return None; // 溢出 3 条 → 切不出
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    if out.len() < 2 {
        None
    } else {
        Some(out)
    }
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

    // A6：无 "|||" 且 >60 字 → 回退贪心切分 ≤3 条、每条 ≤80 字
    #[test]
    fn fallback_splits_long_text_no_separator() {
        // 3 个句末断点，总长 >80 字（保证至少 2 桶），每段 ≤80 字（保证可切分）
        let text = ["甲".repeat(35), "。".to_string(), "乙".repeat(35), "。".to_string(), "丙".repeat(35), "。".to_string()].concat();
        assert!(text.chars().count() > FALLBACK_MAX_CHUNK, "总长应 >80 以保证多桶: {}", text.chars().count());
        let out = parse_reply(&text);
        assert!(out.len() >= 2 && out.len() <= FALLBACK_MAX_PARTS, "应切为 2~3 条，实际 {out:?}");
        for c in &out {
            assert!(c.chars().count() <= FALLBACK_MAX_CHUNK, "每条 ≤80 字，实际 {c:?}");
        }
        let joined: String = out.concat();
        assert_eq!(joined, text, "贪心切分应无字符丢失: {joined}");
    }

    // A6：短文（≤60 字）不切分
    #[test]
    fn fallback_short_text_single() {
        assert_eq!(parse_reply("一句短话而已。"), vec!["一句短话而已。"]);
    }

    // A6：含 "|||" 走原路径（不走回退切分）
    #[test]
    fn separator_path_unchanged() {
        assert_eq!(parse_reply("甲。|||乙。|||丙。"), vec!["甲。", "乙。", "丙。"]);
    }

    // A6：无断点（单段无句末标点）的长文本切不出 → 原样单条
    #[test]
    fn fallback_no_breakpoint_returns_single() {
        let no_break = "甲".repeat(65); // >60 字、无任何句末断点
        assert!(no_break.chars().count() > FALLBACK_MIN_CHARS);
        let out = parse_reply(&no_break);
        assert_eq!(out, vec![no_break], "无断点应原样单条: {out:?}");
    }

    // A6：标记（[[...]]）作为普通字符不影响 "|||" 切分（标记剥离在调用方，顺序不变）
    #[test]
    fn marker_with_separator_unchanged() {
        assert_eq!(
            parse_reply("[[TOOL:x]]甲。|||[[VOICE]]乙。"),
            vec!["[[TOOL:x]]甲。", "[[VOICE]]乙。"],
            "标记应保留、||| 照常切分"
        );
    }
}
