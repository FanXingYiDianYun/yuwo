//! 策略文件存储：人格卡 / 行为边界 / 清洗规则。
//!
//! 文件即真相：hub 每事件现读（KB 级小文件，同步 fs 调用可接受，不引入缓存）。
//! 启动时 seeding：文件缺失才写默认内容，已存在不覆盖（用户可能已清空——空文件=用户意图）。

pub mod cleaning;

use std::path::{Path, PathBuf};

pub const DEFAULT_PERSONA: &str = include_str!("defaults/persona.md");
pub const DEFAULT_BOUNDARY: &str = include_str!("defaults/boundary.md");
pub const DEFAULT_CLEANING: &str = include_str!("defaults/cleaning.json");

pub struct PolicyStore {
    data_dir: PathBuf,
}

impl PolicyStore {
    pub fn new(data_dir: &Path) -> Self {
        Self { data_dir: data_dir.to_path_buf() }
    }

    fn persona_path(&self) -> PathBuf {
        self.data_dir.join("persona.md")
    }

    fn boundary_path(&self) -> PathBuf {
        self.data_dir.join("policies").join("boundary.md")
    }

    fn cleaning_path(&self) -> PathBuf {
        self.data_dir.join("policies").join("cleaning.json")
    }

    /// Z 轮：AI 娘人设档案（persona_profile.json；损坏回默认空档，不 panic）。
    fn persona_profile_path(&self) -> PathBuf {
        self.data_dir.join("persona_profile.json")
    }

    /// 启动时补种默认文件；已存在不覆盖。
    pub fn ensure_seeded(&self) {
        seed(&self.persona_path(), DEFAULT_PERSONA);
        seed(&self.boundary_path(), DEFAULT_BOUNDARY);
        seed(&self.cleaning_path(), DEFAULT_CLEANING);
        // Z 轮：persona_profile.json 不预设种子文件（首次读回默认空档）
    }

    /// 人设档案 JSON（Z 轮：缺失/损坏 → 默认空档并 warn，不 panic）。
    pub fn read_persona_profile_json(&self) -> serde_json::Value {
        match std::fs::read_to_string(self.persona_profile_path()) {
            Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("persona_profile.json 解析失败，回退默认空档: {e}");
                    serde_json::json!({
                        "version": "1.0",
                        "entry_point": "persona",
                        "descriptor_tags": [],
                        "preset_persona": null,
                        "big_five": { "openness": 50, "conscientiousness": 50, "extraversion": 50, "agreeableness": 50, "neuroticism": 50 },
                        "interests": [],
                        "values": [],
                        "persona_card": { "backstory": "", "speech_style": "", "catchphrase": [], "first_message": "" },
                        "mood_baseline": null,
                        "visuals": null
                    })
                }
            },
            Err(_) => serde_json::json!({
                "version": "1.0",
                "entry_point": "persona",
                "descriptor_tags": [],
                "preset_persona": null,
                "big_five": { "openness": 50, "conscientiousness": 50, "extraversion": 50, "agreeableness": 50, "neuroticism": 50 },
                "interests": [],
                "values": [],
                "persona_card": { "backstory": "", "speech_style": "", "catchphrase": [], "first_message": "" },
                "mood_baseline": null,
                "visuals": null
            }),
        }
    }

    /// 人设档案 JSON 写盘（apply/load 链路；调用方已校验）。
    pub fn write_persona_profile_json(&self, profile: &serde_json::Value) -> Result<(), anyhow::Error> {
        write_file(&self.persona_profile_path(), &serde_json::to_string_pretty(profile)?)
    }

    /// Z 轮：persona.md 路径（apply 前 .bak 备份用；防丢生命线）。
    pub fn persona_path_for_bak(&self) -> PathBuf {
        self.persona_path()
    }

    /// 人格卡全文；文件缺失/读失败 → 回退默认并 warn。
    pub fn read_persona(&self) -> String {
        self.read_or_default(&self.persona_path(), DEFAULT_PERSONA, "persona.md")
    }

    /// 行为边界全文；同上回退。
    pub fn read_boundary(&self) -> String {
        self.read_or_default(&self.boundary_path(), DEFAULT_BOUNDARY, "boundary.md")
    }

    /// 清洗配置；解析失败 → 回退默认 + warn，不 panic。
    pub fn read_cleaning(&self) -> cleaning::CleaningConfig {
        let path = self.cleaning_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(cfg) => cfg,
                Err(e) => {
                    tracing::warn!("cleaning.json 解析失败，回退默认: {e}");
                    serde_json::from_str(DEFAULT_CLEANING).expect("内置默认 JSON 必然合法")
                }
            },
            Err(e) => {
                tracing::warn!("cleaning.json 读取失败，回退默认: {e}");
                serde_json::from_str(DEFAULT_CLEANING).expect("内置默认 JSON 必然合法")
            }
        }
    }

    /// 清洗配置原文（面板编辑用）。
    pub fn read_cleaning_raw(&self) -> String {
        std::fs::read_to_string(self.cleaning_path()).unwrap_or_else(|_| DEFAULT_CLEANING.to_string())
    }

    pub fn write_persona(&self, content: &str) -> Result<(), anyhow::Error> {
        write_file(&self.persona_path(), content)
    }

    pub fn write_boundary(&self, content: &str) -> Result<(), anyhow::Error> {
        write_file(&self.boundary_path(), content)
    }

    /// 写清洗配置前必须先 validate（调用方负责）。
    pub fn write_cleaning(&self, content: &str) -> Result<(), anyhow::Error> {
        write_file(&self.cleaning_path(), content)
    }

    fn read_or_default(&self, path: &Path, default: &str, name: &str) -> String {
        match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                tracing::warn!("{name} 读取失败，回退默认: {e}");
                default.to_string()
            }
        }
    }
}

fn seed(path: &Path, default: &str) {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        if let Err(e) = std::fs::write(path, default) {
            tracing::warn!("策略文件补种失败 {}: {e}", path.display());
        }
    }
}

fn write_file(path: &Path, content: &str) -> Result<(), anyhow::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    Ok(())
}

/// system 提示词组装（纯函数）：人格卡在前、行为边界在后；均 trim；全空返回空串。
#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("yuwo-policy-{tag}-{}", std::process::id()));
        std::fs::remove_dir_all(&d).ok();
        d
    }

    #[test]
    fn seeds_missing_files_only() {
        let dir = temp_dir("seed");
        let store = PolicyStore::new(&dir);
        store.ensure_seeded();
        // 首次：写入默认
        assert_eq!(std::fs::read_to_string(store.persona_path()).unwrap(), DEFAULT_PERSONA);
        assert_eq!(std::fs::read_to_string(store.boundary_path()).unwrap(), DEFAULT_BOUNDARY);
        assert_eq!(std::fs::read_to_string(store.cleaning_path()).unwrap(), DEFAULT_CLEANING);
        // 已存在不覆盖：改成用户内容后再 seed
        store.write_persona("用户自定义人格").unwrap();
        store.ensure_seeded();
        assert_eq!(std::fs::read_to_string(store.persona_path()).unwrap(), "用户自定义人格");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn default_persona_has_rhythm_and_not_overwrite_existing() {
        // T 轮：默认人格卡含聊天节奏段（||| 分隔语义）；既有用户人格文件不被 seed 覆盖
        assert!(DEFAULT_PERSONA.contains("|||"), "默认人格卡应含聊天节奏段（||| 分隔）: {DEFAULT_PERSONA}");
        let dir = temp_dir("rhythm");
        let store = PolicyStore::new(&dir);
        store.ensure_seeded();
        assert_eq!(std::fs::read_to_string(store.persona_path()).unwrap(), DEFAULT_PERSONA);
        // 老用户既有文件：手动改成旧版（无节奏段）→ ensure_seeded 不得覆盖
        store.write_persona("旧版人格（无节奏段）").unwrap();
        store.ensure_seeded();
        assert_eq!(
            std::fs::read_to_string(store.persona_path()).unwrap(),
            "旧版人格（无节奏段）",
            "既有 persona 文件不被 seed 覆盖（老用户需手动追加节奏段，README 已注明）"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_falls_back_to_default_when_missing() {
        let dir = temp_dir("fallback");
        let store = PolicyStore::new(&dir);
        // 未 seed：文件缺失 → 回退默认 + warn
        assert_eq!(store.read_persona(), DEFAULT_PERSONA);
        assert_eq!(store.read_boundary(), DEFAULT_BOUNDARY);
        assert!(store.read_cleaning().leak_guard);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn read_cleaning_invalid_json_falls_back() {
        let dir = temp_dir("badjson");
        let store = PolicyStore::new(&dir);
        store.ensure_seeded();
        store.write_cleaning("not-json").unwrap();
        let cfg = store.read_cleaning();
        assert!(cfg.leak_guard);
        assert!(cfg.replacements.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_read_roundtrip() {
        let dir = temp_dir("roundtrip");
        let store = PolicyStore::new(&dir);
        store.write_persona("P").unwrap();
        store.write_boundary("B").unwrap();
        assert_eq!(store.read_persona(), "P");
        assert_eq!(store.read_boundary(), "B");
        std::fs::remove_dir_all(&dir).ok();
    }

}
