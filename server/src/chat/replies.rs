//! 预设文案系统（R 轮）：全部不走 LLM 的固定回复模板化。
//!
//! 29 站点注册表：默认值 = 现常量逐字一致（核心约束：未自定义时一切输出与现状零漂移）。
//! kv 键即 "tpl.xxx"，经 ConfigRepo 无 cfg. 前缀的 get_raw/set_raw/delete_raw 存取，
//! 与既有 cfg.* 配置完全隔离（严禁混入 put_config 的 repo_pairs）。
//! 占位符仅 {count}（表情库张数）与 {minutes}（禁言分钟数）两个注册项，render 为字面替换纯函数
//! （无递归、无通用引擎、未知占位符原样保留）。

use crate::store::ConfigRepo;

/// 29 项注册表：(key, 面板标签, 默认文本)。顺序即面板展示顺序。
pub const DEFAULTS: &[(&str, &str, &str)] = &[
    ("tpl.help", "/help 菜单", "可用命令：\n/help 查看命令\n/ping 测试连通\n/echo 内容 原样回复\n/meme 随机发一张表情\n/about 关于鱼窝\n/remember 内容 记住一件事\n/voice 内容 语音念出来\n/draw 提示词 画一张图\n/sing 主题 围绕主题念唱一段歌词"),
    ("tpl.unknown", "未知命令提示", "未知命令，发送 /help 查看可用命令"),
    ("tpl.draw.usage", "/draw 用法", "用法：/draw 描述你想画的画面"),
    ("tpl.draw.toolong", "/draw 超长", "描述有点长，精简一点我再画"),
    ("tpl.draw.disabled", "/draw 未开启", "生图功能未开启，可在面板开启"),
    ("tpl.draw.genfail", "/draw 生成失败", "画图失败，端点可能不支持生图或暂时不可用，稍后再试"),
    ("tpl.draw.uploadfail", "/draw 上传失败", "图片发送失败，稍后再试"),
    ("tpl.voice.usage", "/voice 用法", "用法：/voice 内容"),
    ("tpl.voice.toolong", "/voice 超长", "太长了，短一点我再念"),
    ("tpl.voice.disabled", "/voice 未开启", "语音功能未开启，可在面板开启"),
    ("tpl.voice.fail", "/voice 合成失败", "语音合成失败，稍后再试"),
    ("tpl.sing.disabled", "/sing 未开启", "翻唱功能未开启，可在面板开启"),
    ("tpl.sing.lyricsfail", "/sing 歌词失败", "歌词生成失败，稍后再试"),
    ("tpl.sing.empty", "/sing 空歌词", "生成的歌词是空的，再试一次"),
    ("tpl.meme.list", "/meme list", "表情库共 {count} 张，发送 /meme 随机发一张"),
    ("tpl.meme.empty", "/meme 空库", "表情库还是空的，在会话里给我发图就有了"),
    ("tpl.about", "/about 卡片", "**yuwo · 鱼窝**\n\n以 QQ 官方 Bot API（WebSocket）为接入的模块化 AI 陪伴机器人。\n\n发送 /help 查看命令"),
    ("tpl.remember.usage", "/remember 用法", "用法：/remember 内容"),
    ("tpl.remember.ok", "/remember 成功", "已记住"),
    ("tpl.remember.dup", "/remember 重复", "这条我已经记过了"),
    ("tpl.sticker.fail", "表情发送失败", "表情发送失败，稍后再试"),
    ("tpl.mod.remind", "违禁词提醒", "请注意言辞，该内容包含违禁词。"),
    ("tpl.mod.mute", "违禁词禁言", "请注意言辞，你已被禁言 {minutes} 分钟。"),
    ("tpl.mod.mutefail", "禁言失败", "请注意言辞（禁言执行失败，请联系管理员检查机器人权限）。"),
    ("tpl.echo.usage", "/echo 用法", "用法：/echo 内容"),
    ("tpl.sing.usage", "/sing 用法", "用法：/sing 主题——我给你念唱一段"),
    ("tpl.sing.toolong", "/sing 超长", "主题有点长，精简一点"),
    ("tpl.ping", "/ping 回复", "pong"),
    ("tpl.tool.phase2fail", "工具回复生成失败", "工具已执行，但生成回复失败"),
];

/// 全部 29 个 key。
pub fn all_keys() -> Vec<&'static str> {
    DEFAULTS.iter().map(|(k, _, _)| *k).collect()
}

/// 默认文本（key 未知 → None）。
pub fn default_of(key: &str) -> Option<&'static str> {
    DEFAULTS.iter().find(|(k, _, _)| *k == key).map(|(_, _, d)| *d)
}

/// 面板标签（key 未知 → None）。
pub fn label_of(key: &str) -> Option<&'static str> {
    DEFAULTS.iter().find(|item| item.0 == key).map(|item| item.1)
}

/// 当前生效文案：repo 有非空值 → 自定义值；否则 → 默认（未设或已重置）。
pub fn effective(repo: &ConfigRepo, key: &str) -> String {
    match repo.get_raw(key) {
        Some(v) if !v.trim().is_empty() => v,
        _ => default_of(key).unwrap_or_default().to_string(),
    }
}

/// 字面替换：对 "{name}" 逐 var 做全量替换（仅 {count}/{minutes} 两个注册占位符有意义；
/// 未知占位符原样保留，不报错、不递归）。
pub fn render(tpl: &str, vars: &[(&str, &str)]) -> String {
    let mut out = tpl.to_string();
    for (name, value) in vars {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// 面板列表项。
#[derive(Debug, Clone, serde::Serialize)]
pub struct TemplateItem {
    pub key: &'static str,
    pub label: &'static str,
    /// 当前生效值（自定义值或默认值）。
    pub value: String,
    /// 默认值（重置目标）。
    pub default: &'static str,
    /// value != default。
    pub modified: bool,
}

/// 全量 29 项（value = 生效值，modified 按 value≠default 判定）。
pub fn list(repo: &ConfigRepo) -> Vec<TemplateItem> {
    all_keys()
        .iter()
        .filter_map(|key| {
            let (label, default) = (label_of(key)?, default_of(key)?);
            let value = effective(repo, key);
            Some(TemplateItem {
                key,
                label,
                modified: value != default,
                value,
                default,
            })
        })
        .collect()
}

/// 保存自定义文案：key 必须在注册表；value trim 后空 → 删 kv（重置回默认）；1..=500 → 写 kv。
pub fn set(repo: &ConfigRepo, key: &str, value: &str) -> Result<(), String> {
    if default_of(key).is_none() {
        return Err(format!("未知模板 {key}"));
    }
    let trimmed = value.trim();
    if trimmed.is_empty() {
        repo.delete_raw(key).map_err(|e| e.to_string())?;
        return Ok(());
    }
    if trimmed.chars().count() > 500 {
        return Err("文案需 1~500 字符".into());
    }
    repo.set_raw(key, trimmed).map_err(|e| e.to_string())?;
    Ok(())
}

/// 命令模块文案包（ModuleRegistry 每次命令短路现读，不缓存）。
/// 14 字段：注册表 29 项中"由命令分支消费"的文案。说明：R 轮 4.1 列 8 字段，但注册表含
/// tpl.voice.usage/toolong（为使面板自定义生效扩为 10）；S 轮再追加 /echo、/sing 用法/超长、/ping
/// 共 4 项 → 14 字段（偏差已报告：不扩则注册表对应项成死配置，违背"全部不走 LLM 的固定回复可自定义"目标）。
pub struct CommandTexts {
    pub help: String,
    pub unknown: String,
    pub draw_usage: String,
    pub draw_toolong: String,
    pub voice_usage: String,
    pub voice_toolong: String,
    pub echo_usage: String,
    pub sing_usage: String,
    pub sing_toolong: String,
    pub ping: String,
    pub meme_list_tpl: String,
    pub meme_empty: String,
    pub about: String,
    pub remember_usage: String,
}

impl CommandTexts {
    /// 全默认值（测试直接调用 handle_command 时传入；等价于"未自定义"零漂移；生产走 from_repo）。
    #[allow(dead_code)]
    pub fn defaults() -> Self {
        Self {
            help: default_of("tpl.help").unwrap().to_string(),
            unknown: default_of("tpl.unknown").unwrap().to_string(),
            draw_usage: default_of("tpl.draw.usage").unwrap().to_string(),
            draw_toolong: default_of("tpl.draw.toolong").unwrap().to_string(),
            voice_usage: default_of("tpl.voice.usage").unwrap().to_string(),
            voice_toolong: default_of("tpl.voice.toolong").unwrap().to_string(),
            echo_usage: default_of("tpl.echo.usage").unwrap().to_string(),
            sing_usage: default_of("tpl.sing.usage").unwrap().to_string(),
            sing_toolong: default_of("tpl.sing.toolong").unwrap().to_string(),
            ping: default_of("tpl.ping").unwrap().to_string(),
            meme_list_tpl: default_of("tpl.meme.list").unwrap().to_string(),
            meme_empty: default_of("tpl.meme.empty").unwrap().to_string(),
            about: default_of("tpl.about").unwrap().to_string(),
            remember_usage: default_of("tpl.remember.usage").unwrap().to_string(),
        }
    }

    /// 从 repo 现读（面板改动即时生效，无热更路径）。
    pub fn from_repo(repo: &ConfigRepo) -> Self {
        Self {
            help: effective(repo, "tpl.help"),
            unknown: effective(repo, "tpl.unknown"),
            draw_usage: effective(repo, "tpl.draw.usage"),
            draw_toolong: effective(repo, "tpl.draw.toolong"),
            voice_usage: effective(repo, "tpl.voice.usage"),
            voice_toolong: effective(repo, "tpl.voice.toolong"),
            echo_usage: effective(repo, "tpl.echo.usage"),
            sing_usage: effective(repo, "tpl.sing.usage"),
            sing_toolong: effective(repo, "tpl.sing.toolong"),
            ping: effective(repo, "tpl.ping"),
            meme_list_tpl: effective(repo, "tpl.meme.list"),
            meme_empty: effective(repo, "tpl.meme.empty"),
            about: effective(repo, "tpl.about"),
            remember_usage: effective(repo, "tpl.remember.usage"),
        }
    }
}

/// UI3p B4 §10.2：草稿校验（纯函数，单一来源——SSE 端点与测试共用）。
/// 规则：长度 1..=500（与 `set` 同口径）；禁 `[[`/`]]`/`|||`（出站格式标记，policies/cleaning 同语义）；
/// 未知占位符 `{foo}` 拒（仅 {count}/{minutes} 注册）；控制符（\x00-\x08）拒（换行保留）。
pub fn draft_validate(draft: &str) -> Result<String, String> {
    let trimmed = draft.trim();
    if trimmed.is_empty() {
        return Err("草稿为空".into());
    }
    if trimmed.chars().count() > 500 {
        return Err("草稿超 500 字（需 1~500）".into());
    }
    for marker in ["[[", "]]", "|||"] {
        if trimmed.contains(marker) {
            return Err(format!("含裸出站标记 {marker}（不得裸露）"));
        }
    }
    if trimmed.chars().any(|c| (c as u32) < 9) {
        return Err("含控制符（禁止 \\x00-\\x08）".into());
    }
    // 未知占位符：{name} 中 name ∉ {count, minutes} → 拒（防 LLM 幻觉占位符进模板后 render 不生效）
    let allowed: &[&str] = &["count", "minutes"];
    let s = trimmed;
    let mut i = 0usize;
    while let Some(pos) = s[i..].find('{') {
        let abs = i + pos;
        if let Some(end) = s[abs..].find('}') {
            let name = &s[abs + 1..abs + end];
            if !allowed.contains(&name) {
                return Err(format!("未知占位符 {{{name}}}（仅 {{count}}/{{minutes}}）"));
            }
            i = abs + end + 1;
        } else {
            return Err("未闭合的 { 占位符".into());
        }
    }
    Ok(trimmed.to_string())
}

/// UI3r G2 §2.1：槽位已注册占位符（扫描该槽位默认文本中的 {count}/{minutes}；无 → 空）。
pub fn placeholders_of(key: &str) -> Vec<&'static str> {
    let default = default_of(key).unwrap_or("");
    let mut out: Vec<&'static str> = Vec::new();
    if default.contains("{count}") {
        out.push("count");
    }
    if default.contains("{minutes}") {
        out.push("minutes");
    }
    out
}

/// UI3r G2 §2.1：人设档案要点（persona_profile.json 的 descriptor_tags / interests / values），
/// 拼为一段 ≤300 字的文本；空档案 → 空串（调用方不注入段）。
pub fn profile_points(profile: &serde_json::Value) -> String {
    let arr = |k: &str| -> Vec<String> {
        profile[k]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default()
    };
    let mut parts: Vec<String> = Vec::new();
    let tags = arr("descriptor_tags");
    if !tags.is_empty() {
        parts.push(format!("标签：{}", tags.join("、")));
    }
    let interests = arr("interests");
    if !interests.is_empty() {
        parts.push(format!("兴趣：{}", interests.join("、")));
    }
    let values = arr("values");
    if !values.is_empty() {
        parts.push(format!("价值观：{}", values.join("、")));
    }
    let s = parts.join("；");
    s.chars().take(300).collect()
}

/// UI3r G2 §2.2：校验前自动剥离出站格式标记（[[、]]、|||），返回 (结果, 剥离次数)。
pub fn strip_markers(text: &str) -> (String, usize) {
    let mut out = text.to_string();
    let mut count = 0usize;
    for marker in ["[[", "]]", "|||"] {
        let n = out.matches(marker).count();
        if n > 0 {
            out = out.replace(marker, "");
            count += n;
        }
    }
    (out, count)
}

/// UI3r G2 §2.1：该槽位默认文案长度 ±50%（1..=500 夹紧）→ (lo, hi)。
pub fn length_bounds(key: &str) -> (usize, usize) {
    let len = default_of(key).unwrap_or("").chars().count().max(1) as f32;
    let lo = ((len * 0.5).round() as usize).max(1);
    let hi = ((len * 1.5).round() as usize).min(500).max(lo);
    (lo, hi)
}

/// UI3p B4 §10.2 + UI3r G2 §2.1：单部件生成消息（system + user）——
/// 当前人格摘要（前 600 字）+ 档案要点（标签/兴趣/价值观 ≤300 字）+ 记忆前 3 条（仅口吻参考，
/// 并明确「不要把记忆内容写进文案」）+ 槽位 label/默认值/约束
/// （长度 = 默认文案长度 ±50% 且 1..=500、该槽位已注册占位符或「不得包含任何 {…} 占位符」、
/// 禁 [[ ]] / |||、不自称 AI）。纯函数可测。
pub fn gen_messages(
    key: &str,
    persona: &str,
    profile_pts: &str,
    memories: &[String],
) -> (String, String) {
    let label: String = label_of(key).unwrap_or(key).to_string();
    let default: String = default_of(key).unwrap_or("").to_string();
    let persona_clip: String = persona.chars().take(600).collect();
    let mem_clip: Vec<&String> = memories.iter().take(3).collect();
    let mem_block: String = if mem_clip.is_empty() {
        String::new()
    } else {
        format!(
            "近期记忆（仅作口吻参考，不要把记忆内容写进文案）：\n{}",
            mem_clip.iter().map(|m| format!("- {m}")).collect::<Vec<_>>().join("\n")
        )
    };
    let system = "你是 yuwo 的文案写手。下面是当前人格摘要 + 人设档案要点 + 记忆条目（仅口吻参考） + 该文案槽位的用途与约束。只输出文案正文，不要解释、不要引号包裹、不要任何前缀。语言风格贴合人格，不自称 AI。".to_string();
    let mut user = String::from("【人格摘要】\n");
    user.push_str(&persona_clip);
    if !profile_pts.is_empty() {
        user.push_str("\n\n【人设档案要点】\n");
        user.push_str(profile_pts);
    }
    if !mem_block.is_empty() {
        user.push_str("\n\n");
        user.push_str(&mem_block);
    }
    user.push_str(&format!("\n\n【槽位】{key}（{label}）\n"));
    if !default.is_empty() {
        user.push_str(&format!("【默认值（供对照，勿照抄）】{default}\n"));
    }
    // 逐槽位占位符约束（§2.1：只列该 key 已注册的占位符；无占位符槽位写明禁止任何 {…}）
    let ph = placeholders_of(key);
    let ph_rule: String = if ph.is_empty() {
        "本条不得包含任何 {…} 占位符".to_string()
    } else {
        format!(
            "仅可用占位符 {}（必须是字面写法，其余 {{…}} 一律不许）",
            ph.iter().map(|p| format!("{{{p}}}")).collect::<Vec<_>>().join("、")
        )
    };
    let (lo, hi) = length_bounds(key);
    let constraint = format!(
        "【约束】长度 {lo}~{hi} 字（默认文案长度 ±50% 且 1~500）；{ph_rule}；不得含 [[ ]] 双括号或 |||；本槽位使用场景 = "
    );
    user.push_str(&constraint);
    user.push_str(&label);
    user.push_str("。只写正文。");
    (system, user)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ConfigRepo;

    fn tmp_repo(tag: &str) -> ConfigRepo {
        let dir = std::env::temp_dir().join(format!("yuwo-replies-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        ConfigRepo::open(dir.to_str().unwrap()).unwrap()
    }

    #[test]
    fn defaults_shape_is_complete() {
        assert_eq!(DEFAULTS.len(), 29, "注册表恰 29 项");
        let keys: Vec<&str> = DEFAULTS.iter().map(|(k, _, _)| *k).collect();
        let mut set = std::collections::HashSet::new();
        for k in &keys {
            assert!(set.insert(k), "key 重复: {k}");
        }
        // default_of / label_of 全命中
        for k in &keys {
            assert!(default_of(k).is_some());
            assert!(label_of(k).is_some());
        }
        assert!(default_of("tpl.nope").is_none());
        assert_eq!(all_keys().len(), 29);
    }

    #[test]
    fn effective_three_states() {
        let repo = tmp_repo("eff");
        // 未设 → 默认
        assert_eq!(effective(&repo, "tpl.remember.ok"), "已记住");
        // 设了 → 自定义
        repo.set_raw("tpl.remember.ok", "记下了哦").unwrap();
        assert_eq!(effective(&repo, "tpl.remember.ok"), "记下了哦");
        // 空 = 重置回默认
        repo.delete_raw("tpl.remember.ok").unwrap();
        assert_eq!(effective(&repo, "tpl.remember.ok"), "已记住");
        // 空白字符串视同未设
        repo.set_raw("tpl.remember.ok", "   ").unwrap();
        assert_eq!(effective(&repo, "tpl.remember.ok"), "已记住");
    }

    #[test]
    fn render_placeholders() {
        let out = render("共 {count} 张，已禁言 {minutes} 分钟", &[("count", "7"), ("minutes", "10")]);
        assert_eq!(out, "共 7 张，已禁言 10 分钟");
        // 未知占位符原样保留
        let out = render("{bogus}", &[("count", "1")]);
        assert_eq!(out, "{bogus}");
        // 多 var 无交叉
        let out = render("{count}{count}", &[("count", "3")]);
        assert_eq!(out, "33");
    }

    #[test]
    fn set_bounds_and_unknown() {
        let repo = tmp_repo("set");
        assert_eq!(set(&repo, "tpl.nope", "x").err().unwrap(), "未知模板 tpl.nope");
        // 501 字 → Err
        let long = "字".repeat(501);
        assert_eq!(set(&repo, "tpl.remember.ok", &long).err().unwrap(), "文案需 1~500 字符");
        // 500 字整 → Ok
        let ok500 = "字".repeat(500);
        set(&repo, "tpl.remember.ok", &ok500).unwrap();
        assert_eq!(effective(&repo, "tpl.remember.ok"), ok500);
        // 空串 → 重置（删 kv）
        set(&repo, "tpl.remember.ok", "  ").unwrap();
        assert_eq!(effective(&repo, "tpl.remember.ok"), "已记住");
        assert!(repo.get_raw("tpl.remember.ok").is_none());
    }

    /// UI3p B4 §10.2：草稿校验矩阵（长度/裸标记/控制符/未知占位符/合法占位符）。
    #[test]
    fn draft_validate_matrix() {
        // 合法
        assert_eq!(draft_validate("  你好呀  ").unwrap(), "你好呀", "trim 后合法");
        assert_eq!(draft_validate("共 {count} 张").unwrap(), "共 {count} 张", "注册占位符放行");
        assert_eq!(draft_validate("禁言 {minutes} 分钟").unwrap(), "禁言 {minutes} 分钟");
        assert!(draft_validate(&"字".repeat(500)).is_ok(), "500 字边界");
        // 空 / 超长
        assert!(draft_validate("").is_err(), "空");
        assert!(draft_validate("   ").is_err(), "纯空白");
        assert!(draft_validate(&"字".repeat(501)).is_err(), "501 超长");
        // 裸出站标记
        assert!(draft_validate("hi [[bash:x]]").is_err(), "[[ 拒");
        assert!(draft_validate("hi ]] there").is_err(), "]] 拒");
        assert!(draft_validate("a ||| b").is_err(), "||| 拒");
        // 控制符
        assert!(draft_validate("a\x01b").is_err(), "\\x01 拒");
        assert!(draft_validate("a\nb").is_ok(), "换行允许");
        // 未知 / 未闭合占位符
        assert!(draft_validate("共 {foo} 张").is_err(), "未知占位符拒");
        assert!(draft_validate("未闭合 {count").is_err(), "未闭合左花括号拒");
    }

    /// UI3p B4 §10.2 + UI3r G2 §2.1：提示词含人格摘要（前 600 字截断）、档案要点、记忆前 3 条
    /// （仅口吻参考且明示不写入文案）、槽位 label/默认值/逐槽位占位符约束、长度 ±50% 约束。
    #[test]
    fn gen_messages_shape() {
        let persona = format!("{}TAIL", "人".repeat(700));
        let mems = vec![
            "喜欢猫".to_string(),
            "住在海边".to_string(),
            "爱吃鱼".to_string(),
            "第四条不该出现".to_string(),
        ];
        let profile = "标签：慵懒、话痨；兴趣：深海；价值观：慢慢来";
        let (system, user) = gen_messages("tpl.ping", &persona, profile, &mems);
        assert!(system.contains("文案写手"), "system 角色说明");
        assert!(user.contains("人格摘要"), "含人格段");
        assert!(!user.contains("TAIL"), "人格截断前 600 字");
        assert!(user.contains("人设档案要点") && user.contains("标签：慵懒"), "档案要点注入");
        assert!(user.contains("- 喜欢猫") && user.contains("- 住在海边") && user.contains("- 爱吃鱼"), "记忆前 3 条注入");
        assert!(!user.contains("第四条不该出现"), "记忆仅取前 3 条（§2.1）");
        assert!(user.contains("不要把记忆内容写进文案"), "明示记忆不写入文案");
        assert!(user.contains("tpl.ping"), "槽位 key");
        assert!(user.contains("pong"), "默认值供对照");
        // tpl.ping 无占位符 → 必须写明「本条不得包含任何 {…} 占位符」
        assert!(user.contains("本条不得包含任何") && user.contains("占位符"), "无占位符槽位明示禁止");
        assert!(!user.contains("{count}"), "无占位符槽位不得列出 count");
        // 长度约束（pong=4 字 → 2~6）
        assert!(user.contains("长度 2~6 字"), "长度 ±50% 约束: {user}");
        // 有占位符的槽位只列已注册占位符
        let (_, user_list) = gen_messages("tpl.meme.list", "P", "", &[]);
        assert!(user_list.contains("{count}"), "tpl.meme.list 允许 {{count}}");
        assert!(!user_list.contains("{minutes}"), "不得列未注册的 minutes");
        let (_, user_mute) = gen_messages("tpl.mod.mute", "P", "", &[]);
        assert!(user_mute.contains("{minutes}"), "tpl.mod.mute 允许 {{minutes}}");
        assert!(!user_mute.contains("{count}"), "不得列未注册的 count");
        // 无记忆时不出现记忆段
        let (_, user2) = gen_messages("tpl.help", "P", "", &[]);
        assert!(!user2.contains("近期记忆"), "空记忆无段");
        // 空档案不注入档案段
        assert!(!user2.contains("人设档案要点"), "空档案无段");
    }

    /// UI3r G2 §2.2：剥离出站格式标记（[[ / ]] / |||）+ 计数。
    #[test]
    fn strip_markers_matrix() {
        let (s, n) = strip_markers("你好 [[bash:x]] 世界 ||| end ]]");
        assert_eq!(s, "你好 bash:x 世界  end ");
        assert_eq!(n, 4, "[[ ×1 + ]] ×2 + ||| ×1");
        let (s, n) = strip_markers("正常文案");
        assert_eq!((s.as_str(), n), ("正常文案", 0), "无标记零改");
        let (s, n) = strip_markers("a[[b]]c");
        assert_eq!(s, "abc");
        assert_eq!(n, 2);
        // 剥离后通过校验（draft_validate 不再因标记拒绝）
        let (s, _) = strip_markers("[[x]] 文案");
        assert!(draft_validate(&s).is_ok(), "剥离后合法");
    }

    /// UI3r G2 §2.1：档案要点（标签/兴趣/价值观）拼装 + ≤300 字截断。
    #[test]
    fn profile_points_matrix() {
        let p = serde_json::json!({
            "descriptor_tags": ["慵懒", "话痨"],
            "interests": ["深海生物", "睡觉"],
            "values": ["舒服最重要"],
        });
        let s = profile_points(&p);
        assert!(s.contains("标签：慵懒、话痨"), "{s}");
        assert!(s.contains("兴趣：深海生物、睡觉"), "{s}");
        assert!(s.contains("价值观：舒服最重要"), "{s}");
        // 空档案 → 空串
        let empty = serde_json::json!({});
        assert!(profile_points(&empty).is_empty());
        // ≤300 字截断
        let big: Vec<String> = (0..200).map(|i| format!("标签{i}")).collect();
        let p2 = serde_json::json!({ "descriptor_tags": big });
        assert!(profile_points(&p2).chars().count() <= 300, "截断 ≤300 字");
    }

    /// UI3r G2 §2.1：逐槽位占位符注册表 + 长度边界（默认长度 ±50%）。
    #[test]
    fn placeholders_and_bounds_matrix() {
        assert_eq!(placeholders_of("tpl.meme.list"), vec!["count"]);
        assert_eq!(placeholders_of("tpl.mod.mute"), vec!["minutes"]);
        assert!(placeholders_of("tpl.ping").is_empty());
        assert!(placeholders_of("tpl.help").is_empty());
        // 29 项中仅 2 项带占位符
        let with_ph: Vec<&str> = DEFAULTS.iter().map(|(k, _, _)| *k).filter(|k| !placeholders_of(k).is_empty()).collect();
        assert_eq!(with_ph.len(), 2, "仅 meme.list/mod.mute 有占位符: {with_ph:?}");
        // 长度边界：pong=4 → (2,6)；500 夹紧
        assert_eq!(length_bounds("tpl.ping"), (2, 6));
        let (lo, hi) = length_bounds("tpl.help");
        let def_len = default_of("tpl.help").unwrap().chars().count();
        assert_eq!(lo, ((def_len as f32 * 0.5).round() as usize).max(1));
        assert_eq!(hi, ((def_len as f32 * 1.5).round() as usize).min(500));
        assert!(hi <= 500, "上限夹紧 500");
    }

    #[test]
    fn list_reports_modified() {
        let repo = tmp_repo("list");
        let items = list(&repo);
        assert_eq!(items.len(), 29);
        assert!(items.iter().all(|i| !i.modified && i.value == i.default));
        repo.set_raw("tpl.mod.remind", "自定义提醒").unwrap();
        let items = list(&repo);
        let it = items.iter().find(|i| i.key == "tpl.mod.remind").unwrap();
        assert!(it.modified);
        assert_eq!(it.value, "自定义提醒");
        // 其余项 modified=false
        assert_eq!(items.iter().filter(|i| i.modified).count(), 1);
    }
}
