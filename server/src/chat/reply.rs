//! 出站拆条（最小集）：按 "|||" 分割、trim、滤空、单条 2000 字符截断。
//! UI-3c A6 → UI-3d R9 修正：无 "|||" 且全文 >60 字时，回退按句末标点（。！？!?\n）贪心切分为
//! 最多 5 条——前 4 条每条 ≤80 字，第 5 条收全部余量（永不丢内容，保证「各气泡拼接 = 原文」）；
//! 切不出（无断点）则原样返回。标记剥离与清洗发生在调用方，顺序不变。

const MAX_BUBBLE_CHARS: usize = 2000;
/// A6：回退切分的最小全文长度（>60 字才尝试切分）
const FALLBACK_MIN_CHARS: usize = 60;
/// A6：回退切分「受约束区」（前 4 条）单条上限
const FALLBACK_MAX_CHUNK: usize = 80;
/// R9：回退切分最多条数（前 4 条受 80 字约束 + 第 5 条收余量）
const FALLBACK_MAX_PARTS: usize = 5;
/// R9：受约束条数（前 N 条每条 ≤80 字，第 N+1 条起为余量桶）
const FALLBACK_CAPPED_PARTS: usize = FALLBACK_MAX_PARTS - 1;

pub fn parse_reply(text: &str) -> Vec<String> {
    // A6：无 "|||" 的长文本回退切分（>60 字）；含 "|||" 或短文走原路径
    let trimmed = text.trim();
    if !text.contains("|||") && trimmed.chars().count() > FALLBACK_MIN_CHARS
        && let Some(parts) = fallback_split(trimmed)
    {
        return parts;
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

/// A6/R9：贪心切分——按句末标点（含标点本身）断句，最多 FALLBACK_MAX_PARTS(5) 条：
/// 前 FALLBACK_CAPPED_PARTS(4) 条每条 ≤80 字（单句超 80 → 按 80 字硬切、内容不丢），
/// 第 5 条收全部余量（不再限长，仅受 2000 字气泡上限约束——同 parse_reply 原路径语义）。
/// 切不出（无断点，pieces<2）→ None（原样返回）。R9 修正点：旧实现溢出 3 条即整体放弃，
/// 长文本退化为单条被 2000 截断丢内容；新实现余量桶保证「各条拼接 = 原文」不变量（≤2000 字全文内）。
/// 纯函数、确定性。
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
        return None; // 无可用断点 → 切不出（原路径单条，≤2000 时拼接不变量天然成立）
    }
    // 受约束区贪心合并（前 4 条、每条 ≤80）；溢出部分全部进余量桶（第 5 条）
    let mut out: Vec<String> = Vec::new();
    let mut buf = String::new();
    for p in &pieces {
        if out.len() >= FALLBACK_CAPPED_PARTS {
            // 余量桶：直接续拼，不再断条
            buf.push_str(p);
            continue;
        }
        if p.chars().count() > FALLBACK_MAX_CHUNK {
            // 单句超 80：先收尾当前桶，再按 80 字硬切（逐字符搬运、内容不丢）
            if !buf.is_empty() {
                out.push(std::mem::take(&mut buf));
            }
            if out.len() >= FALLBACK_CAPPED_PARTS {
                buf = p.clone();
                continue;
            }
            let mut chars: Vec<char> = p.chars().collect();
            while chars.len() > FALLBACK_MAX_CHUNK && out.len() < FALLBACK_CAPPED_PARTS {
                let head: String = chars.drain(..FALLBACK_MAX_CHUNK).collect();
                out.push(head);
            }
            buf = chars.into_iter().collect();
            continue;
        }
        if buf.is_empty() {
            buf = p.clone();
        } else if buf.chars().count() + p.chars().count() > FALLBACK_MAX_CHUNK {
            out.push(std::mem::take(&mut buf));
            buf = p.clone();
        } else {
            buf.push_str(p);
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    if out.len() < 2 {
        None
    } else {
        // 气泡上限同 parse_reply 原路径（2000 截断是系统侧硬限，非切分丢失）
        Some(out.into_iter().map(|s| truncate_bubble(&s)).collect())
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

    // A6/R9：无 "|||" 且 >60 字 → 回退贪心切分 ≤5 条（前 4 条 ≤80 字）
    #[test]
    fn fallback_splits_long_text_no_separator() {
        // 3 个句末断点，总长 >80 字（保证至少 2 桶），每段 ≤80 字（保证可切分）
        let text = ["甲".repeat(35), "。".to_string(), "乙".repeat(35), "。".to_string(), "丙".repeat(35), "。".to_string()].concat();
        assert!(text.chars().count() > FALLBACK_MAX_CHUNK, "总长应 >80 以保证多桶: {}", text.chars().count());
        let out = parse_reply(&text);
        assert!(out.len() >= 2 && out.len() <= FALLBACK_MAX_PARTS, "应切为 2~5 条，实际 {out:?}");
        // 前 4 条受 80 字约束；第 5 条（若存在）为余量桶
        for (i, c) in out.iter().enumerate() {
            if i < FALLBACK_CAPPED_PARTS {
                assert!(c.chars().count() <= FALLBACK_MAX_CHUNK, "前 4 条每条 ≤80 字，实际第 {i} 条 {c:?}");
            }
        }
        let joined: String = out.concat();
        assert_eq!(joined, text, "贪心切分应无字符丢失: {joined}");
    }

    // R9②：拼接不变量——300/800/1500 字无分隔长文本，各气泡拼接 = 原文（内容永不丢）
    #[test]
    fn fallback_concat_invariant_long_texts() {
        for total in [300usize, 800, 1500] {
            // 构造：每 30 字一个「。」断句，共 total 字（无空格、无 "|||"）
            let mut s = String::new();
            let mut n = 0;
            while n < total {
                let seg = (total - n).min(29);
                s.push_str(&"字".repeat(seg));
                s.push('。');
                n += seg + 1;
            }
            // 末尾若超出 total（句号进位），裁到精确 total
            while s.chars().count() > total {
                s.pop();
            }
            assert_eq!(s.chars().count(), total);
            let out = parse_reply(&s);
            assert!(out.len() >= 2, "{total} 字应切多条，实际 {out:?}");
            assert!(out.len() <= FALLBACK_MAX_PARTS, "{total} 字至多 5 条，实际 {}", out.len());
            // 前 4 条 ≤80 字
            for c in out.iter().take(FALLBACK_CAPPED_PARTS) {
                assert!(c.chars().count() <= FALLBACK_MAX_CHUNK, "{total} 字前 4 条每条 ≤80: 实际 {c:?}");
            }
            // 核心不变量：拼接 == 原文（≤2000 字全文内，任何字符不丢）
            let joined: String = out.concat();
            assert_eq!(joined.chars().count(), total, "{total} 字拼接长度应守恒");
            assert_eq!(joined, s, "{total} 字拼接应逐字等于原文");
        }
    }

    // R9②：单句超 80 字（无任何句末断点的超长句夹正常句）→ 硬切保内容，拼接不变量成立
    #[test]
    fn fallback_oversized_sentence_hard_split() {
        // 第一段 120 字无断点 + 第二段正常：旧实现直接 None（整段单条），新实现 80 硬切
        let long = "甲".repeat(119) + "。";
        let short = "乙".repeat(40) + "。";
        let text = format!("{long}{short}");
        assert!(text.chars().count() > FALLBACK_MIN_CHARS);
        let out = parse_reply(&text);
        // 甲120 硬切为 甲80 + 甲39。；乙段与甲余段 40+41=81>80 → 独立成条：共 3 条
        assert_eq!(out.len(), 3, "应切成 3 条，实际 {out:?}");
        assert_eq!(out.concat(), text, "硬切不得丢字符");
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
