//! UI-2 轮：星图共现图谱（零 token 启发式，纯函数零 LLM 零 IO）。
//!
//! 算法（owner 决策 §2.1）：中文字符 2-gram（bigram）共现。
//! - 每条记忆取字符 bigram 集合（过滤含标点/空白的 bigram，单条上限 200 个）；
//! - 两条记忆共享 bigram 数 ≥ 2 → 建边，weight = shared × 时间衰减
//!   （1 / (1 + 距较新条 created_at 天数 / 30)）；
//! - 节点 = 记忆条目，label 截 16 字，size = (weight + hit_count/50) 归一到 8..=28；
//! - 来源分组着色：chat_id 前缀 c2c:/group:，其余 = manual；
//! - 上限：按 score = weight / (1 + 距 last_hit 天数) 取最近 limit 条参与计算。
//!
//! 纯读：build_graph 不写库、不取时钟（now 由调用方注入）。

use std::collections::HashSet;

use crate::store::MemoryItem;

/// 图谱节点。content 随节点返回（面板点击 toast 全文用）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct GraphNode {
    pub id: i64,
    pub label: String,
    pub group: String,
    pub size: f64,
    pub content: String,
}

/// 图谱边。
#[derive(Debug, Clone, serde::Serialize)]
pub struct GraphLink {
    pub source: i64,
    pub target: i64,
    pub weight: f64,
    pub shared: usize,
}

/// 来源分组：c2c / group / manual（chat_id 前缀判定）。
fn group_of(chat_id: &str) -> &'static str {
    if chat_id.starts_with("c2c:") {
        "c2c"
    } else if chat_id.starts_with("group:") {
        "group"
    } else {
        "manual"
    }
}

/// 字符 bigram 集合（过滤含标点/空白的二元组；单条上限 200 个 distinct bigram）。
/// 判定「有意义」= is_alphanumeric()：CJK 表意文字、拉丁字母、数字皆保留，
/// 标点/空白（ASCII 与 CJK 全角）皆剔除——std-only，零依赖。
fn bigram_set(content: &str) -> HashSet<String> {
    let chars: Vec<char> = content.chars().collect();
    let mut set = HashSet::new();
    let mut i = 0usize;
    while i + 1 < chars.len() {
        let a = chars[i];
        let b = chars[i + 1];
        if a.is_alphanumeric() && b.is_alphanumeric() {
            let bg: String = [a, b].iter().collect();
            let _ = set.insert(bg);
            i += 1;
            if set.len() >= 200 {
                break;
            }
            continue;
        }
        i += 1;
    }
    set
}

/// 构建图谱。返回 (nodes, links)。
/// - `items`：候选记忆（调用方已按 chat 过滤）；
/// - `limit`：参与计算的节点数上限（调用方已 clamp 10..=120）；
/// - `now`：当前 unix 秒（注入，build_graph 内部不取时钟）。
pub fn build_graph(items: &[MemoryItem], limit: usize, now: i64) -> (Vec<GraphNode>, Vec<GraphLink>) {
    if items.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // 1) 按 score 排序取前 limit 条（score = weight / (1 + 距 last_hit 天数)）
    let mut scored: Vec<(i64, f64)> = items
        .iter()
        .map(|it| {
            let days_since_hit = ((now - it.last_hit_at).max(0)) / 86400;
            let score = it.weight / (1.0 + days_since_hit as f64);
            (it.id, score)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let pick: Vec<&MemoryItem> = scored
        .iter()
        .take(limit)
        .map(|(id, _)| items.iter().find(|it| &it.id == id).unwrap())
        .collect();

    // 2) 逐条 bigram 集
    let grams: Vec<HashSet<String>> = pick.iter().map(|it| bigram_set(&it.content)).collect();

    // 3) 两两求交集（≥2 建边）
    let mut links: Vec<GraphLink> = Vec::new();
    for (i, a) in pick.iter().enumerate() {
        for (j, b) in pick.iter().enumerate() {
            if i >= j {
                continue;
            }
            let shared = grams[i].intersection(&grams[j]).count();
            if shared < 2 {
                continue;
            }
            let newer = a.created_at.max(b.created_at);
            let days_newer = ((now - newer).max(0)) / 86400;
            let decay = 1.0 / (1.0 + days_newer as f64 / 30.0);
            let weight = shared as f64 * decay;
            links.push(GraphLink {
                source: a.id,
                target: b.id,
                weight: (weight * 1000.0).round() / 1000.0,
                shared,
            });
        }
    }

    // 4) 节点 size = (weight + hit_count/50) 归一到 8..=28
    let raw: Vec<f64> = pick.iter().map(|it| it.weight + it.hit_count as f64 / 50.0).collect();
    let (lo, hi) = raw.iter().cloned().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), v| (l.min(v), h.max(v)));
    let span = if hi.is_finite() && lo.is_finite() && hi > lo {
        Some(hi - lo)
    } else {
        None
    };
    let size_of = |v: f64| -> f64 {
        match span {
            Some(s) => 8.0 + ((v - lo) / s * 20.0).clamp(0.0, 1.0) * 20.0,
            None => 18.0, // 无跨度（全同值/单节点）→ 中值
        }
    };

    let nodes: Vec<GraphNode> = pick
        .iter()
        .enumerate()
        .map(|(idx, it)| {
            // label 截 16 字（字符计数）
            let label: String = it.content.chars().take(16).collect();
            GraphNode {
                id: it.id,
                label,
                group: group_of(&it.chat_id).to_string(),
                size: size_of(raw[idx]),
                content: it.content.clone(),
            }
        })
        .collect();

    (nodes, links)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, content: &str, chat: &str, created: i64, last_hit: i64, hit: i64, weight: f64) -> MemoryItem {
        MemoryItem {
            id,
            content: content.into(),
            chat_id: chat.into(),
            weight,
            created_at: created,
            last_hit_at: last_hit,
            hit_count: hit,
        }
    }

    const NOW: i64 = 1_700_000_000;

    #[test]
    fn shared_words_form_edge() {
        // 三条含「冰美式」共享词 → 两两共享 ≥2 建边
        let items = vec![
            item(1, "喜欢冰美式", "c2c:U1", NOW - 86400 * 2, NOW, 0, 1.0),
            item(2, "冰箱里还有冰美式", "c2c:U1", NOW - 86400 * 2, NOW, 0, 1.0),
            item(3, "冰美式配炸鸡", "c2c:U1", NOW, NOW, 0, 1.0),
        ];
        let (nodes, links) = build_graph(&items, 120, NOW);
        assert_eq!(nodes.len(), 3);
        // 3 条两两共享 → C(3,2)=3 条边
        assert_eq!(links.len(), 3, "三条共享词记忆两两建边");
        // 每边 weight 含时间衰减（>0）
        for l in &links {
            assert!(l.weight > 0.0, "weight 应为正");
            assert!(l.shared >= 2, "共享 ≥2 才建边");
        }
        // group 标注
        assert!(nodes.iter().all(|n| n.group == "c2c"));
    }

    #[test]
    fn unrelated_zero_edges() {
        let items = vec![
            item(1, "今天天气晴朗", "c2c:U1", NOW, NOW, 0, 1.0),
            item(2, "服务器部署失败", "group:G1", NOW, NOW, 0, 1.0),
        ];
        let (_, links) = build_graph(&items, 120, NOW);
        assert_eq!(links.len(), 0, "无关两条记忆零边");
    }

    #[test]
    fn bigram_filter_punctuation() {
        // 纯标点 bigram 不入集：「a。」相邻对 (a,。) 被过滤
        let set = bigram_set("a。");
        assert_eq!(set.len(), 0, "标点二元组不入集");
        let set = bigram_set("ab");
        assert!(set.contains("ab"));
    }

    #[test]
    fn limit_truncation() {
        // 4 条互不相关，limit=2 只取 2 节点
        let items = vec![
            item(1, "苹果香蕉", "c2c:U1", NOW, NOW, 0, 1.0),
            item(2, "海洋河流", "c2c:U1", NOW, NOW, 0, 1.0),
            item(3, "钢琴吉他", "c2c:U1", NOW, NOW, 0, 1.0),
            item(4, "月亮星星", "c2c:U1", NOW, NOW, 0, 1.0),
        ];
        let (nodes, _) = build_graph(&items, 2, NOW);
        assert_eq!(nodes.len(), 2, "limit=2 截断为 2 节点");
    }

    #[test]
    fn empty_items() {
        let (n, l) = build_graph(&[], 120, NOW);
        assert!(n.is_empty() && l.is_empty(), "空表 → 空图谱");
    }
}
