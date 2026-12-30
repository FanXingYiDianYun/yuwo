//! UI3o B2（§8 路线 C，阶段 1）：人格多实例——每人格一个数据根，物理隔离。
//!
//! 布局（§8.3/§8.5）：
//! ```text
//! <base>/                       # base = env data_dir（YUWO_DATA_DIR，默认 ./data）
//!   yuwo.db …（旧单实例布局；迁移后清空）
//!   personas/
//!     active                    # 单行 persona id（在打开任何人格 DB 之前读取）
//!     .migrated                 # 旧布局迁移清单（审计；幂等）
//!     default/                  # 数据根 = yuwo.db + persona.md + policies/ + chatlog/ + …
//!     <id>/
//! ```
//!
//! 语义（§8.5 迁移 + §8.3 激活/切换）：
//! - **零丢失迁移**：旧布局文件**移动**（同目录 rename，原子）进 `personas/default/`；
//!   回滚 = 删 `personas/`（原布局即旧数据，本模块只在源文件存在时移动，绝不覆盖已存在的目标）。
//! - 激活指针缺失/非法 → 回落 `default`（warn）；`default` 也缺 → 自动创建空 default（等价首装）。
//! - 切换 = 写指针 + 既有重启端点 `POST /api/system/restart`（新进程按指针重开数据根；内存会话清空）。
//! - 创建：fresh（空目录，应用首次开库自动种子）/ fork（整目录复制 = §8.1 C「cp -r 人格目录」）。

use std::path::{Path, PathBuf};
use std::fs;

/// 默认人格 id。
pub const DEFAULT_ID: &str = "default";
/// 激活指针文件名（`personas/active`，单行 id 文本）。
pub const ACTIVE_POINTER: &str = "active";
/// 迁移审计标记（`personas/.migrated`，JSON 清单）。
pub const MIGRATED_MARKER: &str = ".migrated";

/// 旧单实例布局的迁移项（data_dir 根 → personas/default/；目录与文件混合，均相对名）。
const LEGACY_ITEMS: &[&str] = &[
    "yuwo.db",
    "yuwo.db-wal",
    "yuwo.db-shm",
    "persona.md",
    "persona.md.bak",
    "persona_profile.json",
    "policies",
    "chatlog",
    "mood_history.jsonl",
    "dream_backup",
    "stickers",
    "modules",
    "logs",
];

/// 人格 id 校验（§：路径组件安全；小写字母/数字/_/-，1..=32）。
pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > 32 {
        return Err("人格 id 长度 1..=32".into());
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err("人格 id 仅允许小写字母/数字/_/-".into());
    }
    if id == ACTIVE_POINTER || id == MIGRATED_MARKER || id == "active" {
        return Err("人格 id 与保留名冲突".into());
    }
    Ok(())
}

pub fn personas_dir(base: &str) -> PathBuf {
    Path::new(base).join("personas")
}

fn active_file(base: &str) -> PathBuf {
    personas_dir(base).join(ACTIVE_POINTER)
}

/// 创建结果（供启动日志/面板提示）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonaPlan {
    /// 实际解析出的数据根（store/policies/chatlog 等全部以此为准）
    pub root: String,
    pub active_id: String,
    /// 本次是否发生了旧布局迁移
    pub migrated: bool,
    /// 告警（指针回落等；不阻断启动）
    pub warnings: Vec<String>,
}

/// 人格清单项（GET /api/personas）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PersonaMeta {
    pub id: String,
    pub active: bool,
    /// 该人格库是否已初始化（yuwo.db 存在）
    pub has_db: bool,
    /// 人格目录 mtime（epoch 秒；面板展示用，可能 None）
    pub modified: Option<i64>,
}

/// §8.3：启动时解析激活数据根。必须在打开任何人格 DB **之前**调用。
/// 永不 Err（最坏 = 建空 default + 告警；启动必须可达）。
pub fn resolve_active(base: &str) -> PersonaPlan {
    let mut warnings: Vec<String> = Vec::new();
    let pdir = personas_dir(base);
    let _ = fs::create_dir_all(&pdir);

    // 1) 读指针（缺失/空 = default；非法 id 或目标目录缺失 = 回落 default 并告警）
    let mut active_id = fs::read_to_string(active_file(base))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_ID.to_string());
    let active_dir = pdir.join(&active_id);
    let id_ok = validate_id(&active_id).is_ok() && active_dir.is_dir();
    if !id_ok {
        if active_id != DEFAULT_ID {
            warnings.push(format!("激活指针「{active_id}」缺失或非法 → 回落 default"));
        }
        active_id = DEFAULT_ID.to_string();
    }
    // default 也缺（首装或指针指向的目录从未建过）→ 建空数据根
    let root_dir = pdir.join(&active_id);
    let mk = if root_dir.is_dir() { Ok(()) } else { fs::create_dir_all(&root_dir) };
    if let Err(e) = mk {
        warnings.push(format!("创建人格数据根失败: {e}"));
    }

    // 2) 旧布局迁移（§8.5 步骤 2：move 语义；目标已存在则跳过并告警，绝不覆盖）
    let mut migrated = false;
    let mut moved: Vec<String> = Vec::new();
    for item in LEGACY_ITEMS {
        let src = Path::new(base).join(item);
        if !src.exists() {
            continue;
        }
        let dst = pdir.join(DEFAULT_ID).join(item);
        if dst.exists() {
            warnings.push(format!("旧布局「{item}」与 personas/default 同名项冲突，保留两者（未迁移 {item}）"));
            continue;
        }
        if fs::rename(&src, &dst).is_ok() {
            migrated = true;
            moved.push(item.to_string());
        } else {
            warnings.push(format!("迁移「{item}」失败（保留原位）"));
        }
    }
    if migrated {
        let manifest = serde_json::json!({ "migrated": moved, "to": DEFAULT_ID });
        let _ = fs::write(pdir.join(MIGRATED_MARKER), manifest.to_string());
        warnings.push("检测到旧单实例布局 → 已零丢失迁入 personas/default（回滚：删除 personas/ 目录）".into());
    }
    // 迁移可能刚把内容放进 default 目录 → 指针若曾回落但 default 现已有数据，保持回落结果即可

    // 3) 写回指针（规范化；首次运行 = 创建 default 指针）
    let _ = fs::write(active_file(base), format!("{active_id}\n"));

    PersonaPlan {
        root: root_dir.to_string_lossy().into_owned(),
        active_id,
        migrated,
        warnings,
    }
}

/// §8.3 启动校验结果（告警非空 = 指针回落过；面板顶栏 banner 用）。
pub fn list(base: &str) -> (String, Vec<PersonaMeta>) {
    let pdir = personas_dir(base);
    let active = fs::read_to_string(active_file(base))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_ID.to_string());
    let mut items = Vec::new();
    if let Ok(rd) = fs::read_dir(&pdir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == ACTIVE_POINTER {
                continue;
            }
            if validate_id(&name).is_err() {
                continue; // 非人格目录（遗留文件等）
            }
            let root = entry.path();
            let modified = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);
            items.push(PersonaMeta {
                active: name == active,
                id: name,
                has_db: root.join("yuwo.db").exists(),
                modified,
            });
        }
    }
    items.sort_by(|a, b| a.id.cmp(&b.id));
    (active, items)
}

/// 创建人格：fresh（空数据根，应用首启自动种子）/ fork（整目录复制，§8.1 C：cp -r 人格目录）。
pub fn create(base: &str, id: &str, mode: &str, fork_from: Option<&str>) -> Result<(), String> {
    validate_id(id)?;
    let pdir = personas_dir(base);
    let _ = fs::create_dir_all(&pdir);
    let target = pdir.join(id);
    if target.exists() {
        return Err(format!("人格 {id} 已存在"));
    }
    match mode {
        "fresh" => {
            fs::create_dir_all(&target).map_err(|e| format!("创建人格目录失败: {e}"))?;
        }
        "fork" => {
            let from = fork_from.ok_or("fork 模式需指定来源人格")?;
            validate_id(from)?;
            let src = pdir.join(from);
            if !src.is_dir() {
                return Err(format!("来源人格 {from} 不存在"));
            }
            copy_dir_recursive(&src, &target).map_err(|e| format!("fork 复制失败: {e}"))?;
        }
        other => return Err(format!("未知创建模式: {other}（支持 fresh/fork）")),
    }
    Ok(())
}

/// 切换激活人格（§8.3：写指针；调用方随后走既有重启端点生效）。
pub fn set_active(base: &str, id: &str) -> Result<(), String> {
    validate_id(id)?;
    let pdir = personas_dir(base);
    let _ = fs::create_dir_all(&pdir);
    if !pdir.join(id).is_dir() {
        return Err(format!("人格 {id} 不存在"));
    }
    fs::write(active_file(base), format!("{id}\n")).map_err(|e| format!("写激活指针失败: {e}"))?;
    Ok(())
}

/// 删除人格（§8.4 数据根 = 备份单元：整目录删；激活中的人格拒绝删）。
pub fn remove(base: &str, id: &str) -> Result<(), String> {
    validate_id(id)?;
    let pdir = personas_dir(base);
    let target = pdir.join(id);
    if !target.is_dir() {
        return Err(format!("人格 {id} 不存在"));
    }
    let (active, _) = list(base);
    if active == id {
        return Err("不能删除激活中的人格（请先切换到其他人格）".into());
    }
    fs::remove_dir_all(&target).map_err(|e| format!("删除人格失败: {e}"))
}

/// 整目录递归复制（fork；std::fs 零依赖；复制后目录权限沿用默认）。
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_base(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!("yuwo-persona-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.to_string_lossy().to_string()
    }

    #[test]
    fn resolve_migrates_legacy_layout_and_idempotent() {
        let base = tmp_base("mig");
        // 旧布局：db + persona.md + policies/ + chatlog/ + stickers/ + mood_history
        fs::write(Path::new(&base).join("yuwo.db"), b"fake-db").unwrap();
        fs::write(Path::new(&base).join("persona.md"), b"# persona").unwrap();
        fs::create_dir_all(Path::new(&base).join("policies")).unwrap();
        fs::write(Path::new(&base).join("policies/boundary.md"), b"boundary").unwrap();
        fs::create_dir_all(Path::new(&base).join("chatlog")).unwrap();
        fs::write(Path::new(&base).join("mood_history.jsonl"), b"{}\n").unwrap();
        let plan = resolve_active(&base);
        assert_eq!(plan.active_id, DEFAULT_ID);
        assert!(plan.migrated, "首次应迁移");
        assert!(Path::new(&plan.root).join("yuwo.db").exists(), "db 应迁入人格根");
        assert!(Path::new(&plan.root).join("persona.md").exists());
        assert!(Path::new(&plan.root).join("policies/boundary.md").exists());
        assert!(Path::new(&plan.root).join("mood_history.jsonl").exists());
        assert!(!Path::new(&base).join("yuwo.db").exists(), "move 语义：原位不再存在");
        assert!(personas_dir(&base).join(MIGRATED_MARKER).exists(), "迁移审计标记（personas/.migrated）");
        // 幂等：二次 resolve 零迁移零告警
        let plan2 = resolve_active(&base);
        assert!(!plan2.migrated);
        assert_eq!(plan2.active_id, DEFAULT_ID);
        assert_eq!(plan2.root, plan.root);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_fresh_base_creates_default() {
        let base = tmp_base("fresh");
        let plan = resolve_active(&base);
        assert_eq!(plan.active_id, DEFAULT_ID);
        assert!(Path::new(&plan.root).is_dir());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_invalid_pointer_falls_back() {
        let base = tmp_base("fallback");
        resolve_active(&base); // 建 default + active
        fs::write(personas_dir(&base).join(ACTIVE_POINTER), "ghost\n").unwrap();
        let plan = resolve_active(&base);
        assert_eq!(plan.active_id, DEFAULT_ID, "指向不存在人格 → 回落 default");
        assert!(!plan.warnings.is_empty(), "回落应留告警");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn create_fresh_fork_and_duplicate() {
        let base = tmp_base("fork");
        resolve_active(&base);
        // 向 default 写一条 kv（模拟有数据）
        {
            let repo = crate::store::ConfigRepo::open(&resolve_active(&base).root).unwrap();
            repo.set_raw("tpl.help", "hi").unwrap();
        }
        // fork：新人格拿到同库快照
        create(&base, "alice", "fork", Some(DEFAULT_ID)).unwrap();
        let alice_root = personas_dir(&base).join("alice");
        let repo = crate::store::ConfigRepo::open(alice_root.to_str().unwrap()).unwrap();
        assert_eq!(repo.get_raw("tpl.help").as_deref(), Some("hi"), "fork 应含来源数据");
        // fork 后互不影响（B 改写不回写 A，§8.2 单向规则）
        repo.set_raw("tpl.help", "alice-edited").unwrap();
        let def = crate::store::ConfigRepo::open(resolve_active(&base).root.as_str()).unwrap();
        assert_eq!(def.get_raw("tpl.help").as_deref(), Some("hi"), "原人格不受 fork 后改动影响");
        // fresh：空白（无库 = 未初始化）
        create(&base, "bob", "fresh", None).unwrap();
        assert!(!personas_dir(&base).join("bob/yuwo.db").exists(), "fresh 不复制数据");
        // 重复 + 非法 id
        assert!(create(&base, "alice", "fresh", None).is_err());
        assert!(create(&base, "Bad Id", "fresh", None).is_err());
        assert!(create(&base, "c", "fork", None).is_err(), "fork 缺来源");
        assert!(create(&base, "c", "fork", Some("nope")).is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn set_active_and_remove_guards() {
        let base = tmp_base("switch");
        resolve_active(&base);
        create(&base, "eve", "fresh", None).unwrap();
        set_active(&base, "eve").unwrap();
        assert_eq!(list(&base).0, "eve");
        // 删除激活人格 → 拒
        assert!(remove(&base, "eve").is_err(), "激活中不可删");
        set_active(&base, DEFAULT_ID).unwrap();
        remove(&base, "eve").unwrap();
        assert!(!personas_dir(&base).join("eve").is_dir(), "删除后目录应不存在");
        // 删除不存在 → 拒
        assert!(remove(&base, "eve").is_err());
        // 未知 id 切换 → 拒
        assert!(set_active(&base, "nope").is_err());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn validate_id_matrix() {
        assert!(validate_id("default").is_ok());
        assert!(validate_id("a-1_b").is_ok());
        assert!(validate_id("").is_err());
        assert!(validate_id("UPPER").is_err());
        assert!(validate_id("中文").is_err());
        assert!(validate_id("../etc").is_err());
        assert!(validate_id(&"a".repeat(33)).is_err());
        assert!(validate_id("active").is_err(), "保留名");
    }

    /// §8.4 一致性往返（每资源一条）：A 写记忆 → 切 B 不可见 → 切回 A 可见。
    #[test]
    fn cross_persona_memory_roundtrip() {
        let base = tmp_base("roundtrip");
        resolve_active(&base);
        create(&base, "zoe", "fresh", None).unwrap();
        // A=default：写 1 条记忆
        {
            let repo = crate::store::ConfigRepo::open(resolve_active(&base).root.as_str()).unwrap();
            repo.memory_insert("记住 zoe 不存在", "c2c:U1", 1.0, 1000, 3000);
        }
        // 切 B（写指针；开 B 的库 = 切换语义）
        set_active(&base, "zoe").unwrap();
        {
            let root = resolve_active(&base);
            assert_eq!(root.active_id, "zoe");
            let repo = crate::store::ConfigRepo::open(&root.root).unwrap();
            assert_eq!(repo.memory_count(), 0, "B 人格应看不到 A 的记忆");
            // B 写自己的 → 不串到 A
            repo.memory_insert("zoe 专属", "c2c:U1", 1.0, 2000, 3000);
        }
        // 切回 A
        set_active(&base, DEFAULT_ID).unwrap();
        {
            let root = resolve_active(&base);
            let repo = crate::store::ConfigRepo::open(&root.root).unwrap();
            assert_eq!(repo.memory_count(), 1, "A 应只有自己的 1 条（B 未串入）");
        }
        let _ = fs::remove_dir_all(&base);
    }
}
