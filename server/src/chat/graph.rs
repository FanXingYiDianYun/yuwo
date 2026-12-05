//! UI-3a 轮：星图主题聚合（零 token 短语 DF 签名聚类，纯函数、确定性、零 LLM 零 IO）。
//!
//! 替换 UI-2 轮的 bigram 共现 `build_graph`（owner 决策 §4.1；报告注明替换）：
//! - a) 规整：content trim、折叠空白、ASCII 字母小写；
//! - b) 候选短语：每条记忆取所有连续 CJK 段的 2/3/4 字子串 + 长度 ≥3 的拉丁单词；每条去重为集合；
//! - c) DF 统计：短语出现在多少条记忆中。DF < 2 丢弃；DF > max(3, 60% 条数) 泛词丢弃；
//!   内置停用表（用户/主人/喜欢/今天/知道/觉得/这个/那个/一个/我们/他们）直接丢弃；
//! - d) 签名：每条记忆在剩余短语中按 (DF 降序, 长度降序, 字典序) 取首个；无 → 归「杂项」；
//! - e) 聚合：label = 签名（≤8 字）；chats = 簇内 chat_id 去重排序；
//!   samples = 簇内按 created_at 降序前 8 条（截 60 字）；
//! - f) 排序与上限：非杂项簇按 (count 降序, label)；簇数 > max_topics 时第 max_topics+1 起
//!   合并为「其他」；「杂项」恒保留不受上限影响；color_index 按最终顺序赋值
//!   （常规簇 0..9 循环取色，杂项固定 10 灰、其他固定 11 黄）；
//! - g) total = items.len()。

use std::collections::{HashMap, HashSet};

use crate::store::MemoryItem;

/// 兜底簇标签（「杂项」= 无可签名短语；「其他」= 超出 max_topics 的合并簇）。
pub const MISC_LABEL: &str = "杂项";
pub const OTHER_LABEL: &str = "其他";

/// 杂项/其他固定色位（对应 --palette-11 灰 / --palette-12 黄，0 基索引 10/11）。
const MISC_COLOR: usize = 10;
const OTHER_COLOR: usize = 11;

/// 停用表（owner 规格 §4.1c 逐字）。
const STOPWORDS: &[&str] = &[
    "用户", "主人", "喜欢", "今天", "知道", "觉得", "这个", "那个", "一个", "我们", "他们",
];

/// 主题簇（API 序列化形状 {label, count, chats, samples, color_index}）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct StarTopic {
    pub label: String,
    pub count: usize,
    pub chats: Vec<String>,
    pub samples: Vec<String>,
    pub color_index: usize,
}

/// 星图（中心枢纽 = total，主题簇 = topics）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct StarMap {
    pub total: usize,
    pub topics: Vec<StarTopic>,
}

/// CJK 判定（基本区 + 扩展 A；std-only 零依赖）。
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
}

/// a) 规整：trim、折叠空白、ASCII 字母小写。
fn normalize(content: &str) -> String {
    content
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .map(|c| if c.is_ascii_uppercase() { c.to_ascii_lowercase() } else { c })
        .collect()
}

/// 字符计数截断（≤n 字符）。
fn truncate_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// b) 候选短语：CJK 连续段的 2/3/4 字子串 + 长度 ≥3 的拉丁单词（连续 ASCII 字母）。
/// 每条去重为集合；上限防御：单条 600 个 distinct 短语。
fn candidates(norm: &str) -> HashSet<String> {
    let mut set: HashSet<String> = HashSet::new();
    let chars: Vec<char> = norm.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if is_cjk(chars[i]) {
            let start = i;
            while i < chars.len() && is_cjk(chars[i]) {
                i += 1;
            }
            let run = &chars[start..i];
            for k in 2..=4usize {
                if run.len() >= k {
                    for s in 0..=(run.len() - k) {
                        let _ = set.insert(run[s..s + k].iter().collect::<String>());
                    }
                }
            }
        } else {
            i += 1;
        }
    }
    // 拉丁单词：连续 ASCII 字母段，长度 ≥3（数字段不算词）
    let mut word = String::new();
    for c in norm.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphabetic() {
            word.push(c);
        } else {
            if word.chars().count() >= 3 {
                let _ = set.insert(word.clone());
            }
            word.clear();
        }
    }
    if set.len() > 600 {
        // 防御截断须确定性：排序后取前 600（HashSet 迭代序不定）
        let mut v: Vec<String> = set.into_iter().collect();
        v.sort();
        v.truncate(600);
        v.into_iter().collect()
    } else {
        set
    }
}

/// 构建主题星图。纯函数、确定性：`build_star_map` 不写库、不取时钟、零 LLM。
/// - `items`：候选记忆（调用方已按 chat 过滤并限量）；
/// - `max_topics`：主题簇上限（调用方已 clamp 5..=16）。
pub fn build_star_map(items: &[MemoryItem], max_topics: usize) -> StarMap {
    let total = items.len();
    if total == 0 {
        return StarMap { total, topics: Vec::new() };
    }

    // b) 每条候选短语集
    let cand: Vec<HashSet<String>> = items.iter().map(|it| candidates(&normalize(&it.content))).collect();

    // c) DF 统计 + 过滤（停用表 / DF<2 / 泛词）
    let mut df: HashMap<&str, usize> = HashMap::new();
    for set in &cand {
        for p in set {
            *df.entry(p.as_str()).or_insert(0) += 1;
        }
    }
    let generic_max = 3usize.max(total * 6 / 10);
    let usable: Vec<HashSet<String>> = cand
        .iter()
        .map(|set| {
            set.iter()
                .filter(|p| {
                    let d = df[p.as_str()];
                    !STOPWORDS.contains(&p.as_str()) && d >= 2 && d <= generic_max
                })
                .cloned()
                .collect()
        })
        .collect();

    // d) 签名 → 分组（HashSet 迭代序不定，min_by 三键全序 → 确定性）
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, set) in usable.iter().enumerate() {
        let sig = set.iter().min_by(|a, b| {
            df[b.as_str()]
                .cmp(&df[a.as_str()])
                .then(b.chars().count().cmp(&a.chars().count()))
                .then_with(|| a.cmp(b))
        });
        let label = match sig {
            Some(p) => truncate_chars(p, 8),
            None => MISC_LABEL.to_string(),
        };
        groups.entry(label).or_default().push(idx);
    }

    // e) 聚合：count / chats 去重排序 / samples 按 created_at 降序前 8 截 60 字
    let mut plain: Vec<StarTopic> = Vec::new();
    let mut misc: Option<StarTopic> = None;
    for (label, idxs) in groups.into_iter() {
        let mut members: Vec<&MemoryItem> = idxs.iter().map(|&i| &items[i]).collect();
        // created_at 降序，id 降序兜底（确定性）
        members.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        let mut chats: Vec<String> = members.iter().map(|m| m.chat_id.clone()).collect();
        chats.sort();
        chats.dedup();
        let samples = members
            .iter()
            .take(8)
            .map(|m| truncate_chars(&normalize(&m.content), 60))
            .collect();
        let topic = StarTopic { label, count: members.len(), chats, samples, color_index: 0 };
        if topic.label == MISC_LABEL {
            misc = Some(topic);
        } else {
            plain.push(topic);
        }
    }

    // f) 排序：非杂项按 (count 降序, label)；上限合并「其他」（杂项恒保留）
    plain.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
    if plain.len() > max_topics {
        let rest: Vec<StarTopic> = plain.split_off(max_topics);
        let count = rest.iter().map(|t| t.count).sum();
        let mut chats: Vec<String> = rest.iter().flat_map(|t| t.chats.clone()).collect();
        chats.sort();
        chats.dedup();
        // samples：取各簇首条共 ≤8
        let samples: Vec<String> = rest.iter().filter_map(|t| t.samples.first().cloned()).take(8).collect();
        plain.push(StarTopic { label: OTHER_LABEL.into(), count, chats, samples, color_index: OTHER_COLOR });
    }
    if let Some(m) = misc {
        plain.push(m);
    }

    // 色位：常规簇按最终顺序 0..9 循环（杂项 10 / 其他 11 固定位不占用）
    let mut seq = 0usize;
    for t in plain.iter_mut() {
        t.color_index = match t.label.as_str() {
            MISC_LABEL => MISC_COLOR,
            OTHER_LABEL => OTHER_COLOR,
            _ => {
                let c = seq % 10;
                seq += 1;
                c
            }
        };
    }

    StarMap { total, topics: plain }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, content: &str, chat: &str, created: i64) -> MemoryItem {
        MemoryItem {
            id,
            content: content.into(),
            chat_id: chat.into(),
            weight: 1.0,
            created_at: created,
            last_hit_at: created,
            hit_count: 0,
        }
    }

    const T0: i64 = 1_700_000_000;

    #[test]
    fn shared_phrase_groups() {
        // 两条含「冰美式」+ 一条无关 → 冰美式簇 2 / 杂项 1 / total 3
        let items = vec![
            item(1, "喜欢冰美式", "c2c:U1", T0 - 2),
            item(2, "冰箱里还有冰美式", "c2c:U1", T0 - 1),
            item(3, "今天天气晴朗", "c2c:U1", T0),
        ];
        let m = build_star_map(&items, 12);
        assert_eq!(m.total, 3);
        assert_eq!(m.topics.len(), 2, "冰美式 + 杂项");
        let ice = &m.topics[0];
        assert_eq!(ice.label, "冰美式", "三键排序下最长共享短语胜出");
        assert_eq!(ice.count, 2);
        assert_eq!(ice.color_index, 0);
        assert_eq!(ice.samples.len(), 2);
        assert_eq!(ice.samples[0], "冰箱里还有冰美式", "samples 按 created_at 降序");
        let misc = &m.topics[1];
        assert_eq!(misc.label, MISC_LABEL);
        assert_eq!(misc.count, 1);
        assert_eq!(misc.color_index, MISC_COLOR);
    }

    #[test]
    fn generic_filtered() {
        // 5 条均含停用词「用户」+「用户」DF 超限双重出局；专有短语成簇
        let items = vec![
            item(1, "用户去看樱花", "c2c:U1", T0),
            item(2, "用户说樱花好看", "c2c:U1", T0),
            item(3, "用户遇到雷暴", "group:G1", T0),
            item(4, "用户预报雷暴", "group:G1", T0),
            item(5, "用户写代码", "c2c:U1", T0),
        ];
        let m = build_star_map(&items, 12);
        assert_eq!(m.total, 5);
        assert!(m.topics.iter().all(|t| !t.label.contains('用') && !t.label.contains('户')), "停用词不成簇");
        let by: HashMap<&str, usize> = m.topics.iter().map(|t| (t.label.as_str(), t.count)).collect();
        assert_eq!(by.get("樱花"), Some(&2));
        assert_eq!(by.get("雷暴"), Some(&2));
        assert_eq!(by.get(MISC_LABEL), Some(&1), "无共享短语的第 5 条入杂项");
        // 雷暴簇 chats 去重排序
        let storm = m.topics.iter().find(|t| t.label == "雷暴").unwrap();
        assert_eq!(storm.chats, vec!["group:G1".to_string()]);
    }

    #[test]
    fn deterministic() {
        // 输入乱序 → label/count 集合与顺序均相同（排序三键全序 + min_by 全序）
        let a = vec![
            item(1, "喜欢冰美式", "c2c:U1", T0),
            item(2, "冰箱里还有冰美式", "c2c:U1", T0),
            item(3, "用户去看樱花", "c2c:U2", T0),
            item(4, "用户说樱花好看", "c2c:U2", T0),
            item(5, "今天下大雨", "group:G1", T0),
        ];
        let mut b = a.clone();
        b.reverse();
        let ma = build_star_map(&a, 12);
        let mb = build_star_map(&b, 12);
        let la: Vec<(&str, usize)> = ma.topics.iter().map(|t| (t.label.as_str(), t.count)).collect();
        let lb: Vec<(&str, usize)> = mb.topics.iter().map(|t| (t.label.as_str(), t.count)).collect();
        assert_eq!(la, lb, "乱序输入 → 相同 label/count（含顺序）");
    }

    #[test]
    fn cap_and_other() {
        // 30 条 = 15 簇（每簇 2 条共享唯一 4 字拉丁词；CJK 逐条唯一字符 → 无共享子串），
        // max_topics=12 → 12 簇 + 「其他」合并尾 3 簇
        let mut items: Vec<MemoryItem> = Vec::new();
        let mut id = 0i64;
        for k in 0..15usize {
            let w = format!("{}lph", (b'a' + k as u8) as char);
            let c1 = char::from_u32(0x4e00 + k as u32).unwrap();
            let c2 = char::from_u32(0x4f50 + k as u32).unwrap();
            items.push(item({ id += 1; id }, &format!("{} {}", c1, w), "c2c:U1", T0 + id));
            items.push(item({ id += 1; id }, &format!("{} {}", c2, w), "c2c:U1", T0 + id));
        }
        assert_eq!(items.len(), 30);
        let m = build_star_map(&items, 12);
        assert_eq!(m.total, 30);
        assert_eq!(m.topics.len(), 13, "12 簇 + 其他");
        let other = &m.topics[12];
        assert_eq!(other.label, OTHER_LABEL);
        assert_eq!(other.count, 6, "尾部 3 簇合并");
        assert_eq!(other.color_index, OTHER_COLOR);
        // 前 12 簇均 count=2，按 label 字典序（count 全同）
        assert!(m.topics[..12].iter().all(|t| t.count == 2));
        let labels: Vec<&str> = m.topics[..12].iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels[0], "alph");
        // samples 取各簇首条共 ≤8
        assert!(other.samples.len() <= 8);
    }

    #[test]
    fn misc_only() {
        // 全部互不共享 → 仅杂项（恒保留）
        let items = vec![
            item(1, "红苹果", "c2c:U1", T0),
            item(2, "蓝海洋", "group:G1", T0),
            item(3, "紫钢琴", "manual", T0),
        ];
        let m = build_star_map(&items, 12);
        assert_eq!(m.total, 3);
        assert_eq!(m.topics.len(), 1);
        assert_eq!(m.topics[0].label, MISC_LABEL);
        assert_eq!(m.topics[0].count, 3);
        assert_eq!(m.topics[0].color_index, MISC_COLOR);
    }

    #[test]
    fn empty() {
        let m = build_star_map(&[], 12);
        assert_eq!(m.total, 0);
        assert!(m.topics.is_empty(), "空表 → 空星图");
    }
}
