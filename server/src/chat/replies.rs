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
