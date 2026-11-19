//! 出站清洗配置：泄漏防护 + 自定义替换规则（字面量/正则）。
//!
//! 语义：对 LLM 回复全文在拆条前一次性执行（不承诺跨分隔符规则）；
//! 会话历史与 chatlog 记录清洗后文本。

use regex::Regex;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CleaningConfig {
    #[serde(default = "default_true")]
    pub leak_guard: bool,
    #[serde(default)]
    pub replacements: Vec<Replacement>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Replacement {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub regex: bool,
}

impl CleaningConfig {
    /// 保存前校验：规则数 ≤ 100、from 非空、正则可编译、序列化总大小 ≤ 64KB。
    pub fn validate(&self) -> Result<(), String> {
        if self.replacements.len() > 100 {
            return Err(format!("替换规则过多：{} 条，上限 100", self.replacements.len()));
        }
        for (i, r) in self.replacements.iter().enumerate() {
            if r.from.is_empty() {
                return Err(format!("第 {} 条规则的 from 不能为空", i + 1));
            }
            if r.regex {
                Regex::new(&r.from).map_err(|e| format!("第 {} 条规则的正则非法：{e}", i + 1))?;
            }
        }
        let size = serde_json::to_vec(self).map_err(|e| format!("序列化失败: {e}"))?.len();
        if size > 64 * 1024 {
            return Err(format!("配置过大（{size} 字节），上限 64KB"));
        }
        Ok(())
    }

    /// 按固定顺序应用：1) leak_guard 替换 secrets；2) replacements 顺序执行。
    pub fn apply(&self, text: &str, secrets: &[&str]) -> String {
        let mut out = text.to_string();
        if self.leak_guard {
            for secret in secrets {
                if !secret.is_empty() {
                    out = out.replace(secret, "[已脱敏]");
                }
            }
        }
        for r in &self.replacements {
            if r.regex {
                if let Ok(re) = Regex::new(&r.from) {
                    out = re.replace_all(&out, r.to.as_str()).to_string();
                } else {
                    // 保存时已校验，运行时理论上不可能；防御性跳过
                    tracing::warn!("清洗正则编译失败，跳过该条: {}", r.from);
                }
            } else {
                out = out.replace(&r.from, &r.to);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(from: &str, to: &str) -> Replacement {
        Replacement { from: from.into(), to: to.into(), regex: false }
    }

    fn rex(from: &str, to: &str) -> Replacement {
        Replacement { from: from.into(), to: to.into(), regex: true }
    }

    #[test]
    fn literal_replaces_all_occurrences() {
        let cfg = CleaningConfig { leak_guard: false, replacements: vec![lit("咕", "呱")] };
        assert_eq!(cfg.apply("咕咕|||咕", &[]), "呱呱|||呱");
    }

    #[test]
    fn regex_replaces_pattern() {
        let cfg = CleaningConfig { leak_guard: false, replacements: vec![rex("咕+", "呱")] };
        assert_eq!(cfg.apply("咕咕咕", &[]), "呱");
    }

    #[test]
    fn multiple_rules_apply_in_order() {
        let cfg = CleaningConfig {
            leak_guard: false,
            replacements: vec![lit("AAA", "BBB"), lit("BBB", "CCC")],
        };
        // 顺序执行：第一条的输出会被第二条继续处理
        assert_eq!(cfg.apply("AAA", &[]), "CCC");
    }

    #[test]
    fn leak_guard_replaces_secrets() {
        let cfg = CleaningConfig { leak_guard: true, replacements: vec![] };
        assert_eq!(cfg.apply("key=abc 和 pwd=xyz", &["abc", "xyz"]), "key=[已脱敏] 和 pwd=[已脱敏]");
    }

    #[test]
    fn leak_guard_skips_empty_secrets() {
        let cfg = CleaningConfig { leak_guard: true, replacements: vec![] };
        // 空串 secret 必须跳过（否则 replace("") 会把所有字符间插入标记）
        assert_eq!(cfg.apply("a,b c", &["", ""]), "a,b c");
    }

    #[test]
    fn leak_guard_disabled_keeps_secrets() {
        let cfg = CleaningConfig { leak_guard: false, replacements: vec![] };
        assert_eq!(cfg.apply("abc", &["abc"]), "abc");
    }

    #[test]
    fn validate_rejects_too_many_rules() {
        let cfg = CleaningConfig {
            leak_guard: false,
            replacements: (0..101).map(|i| lit(&format!("f{i}"), "t")).collect(),
        };
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn validate_rejects_empty_from() {
        let cfg = CleaningConfig { leak_guard: false, replacements: vec![lit("", "t")] };
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn validate_rejects_invalid_regex() {
        let cfg = CleaningConfig { leak_guard: false, replacements: vec![rex("( unclosed", "t")] };
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn validate_accepts_valid_config() {
        let cfg = CleaningConfig { leak_guard: true, replacements: vec![lit("咕", "呱"), rex("咕+", "呱")] };
        assert!(cfg.validate().is_ok());
    }
}
