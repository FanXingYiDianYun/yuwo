//! 模块内核 v1：内置模块（进程内）+ 用户/社区插件（子进程 stdio JSON-RPC）。
//!
//! 挂点（hub 调用顺序，见任务书 4.4）：
//! notify_message（旁路）→ handle_command（命令短路）→ collect_injections（pre_llm 注入）。
//! enabled 持久化于 ConfigRepo（键 module.enabled.<id>），无记录时用 enabled_by_default。

pub mod command;
pub mod plugin;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use std::time::Duration;
use tokio::sync::{Mutex, RwLock};

pub use crate::modules::command::CommandAction;
pub use crate::modules::plugin::PluginProcess;

/// 消息上下文（hub 构造，模块只读）。
#[derive(Debug, Clone)]
pub struct MsgCtx {
    pub chat_id: String,
    pub sender: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKind {
    Builtin,
    Plugin,
}

impl ModuleKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ModuleKind::Builtin => "builtin",
            ModuleKind::Plugin => "plugin",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModuleManifest {
    /// 内置如 "builtin.prefix_command"；插件为 module.json 的 id（=目录名）
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub kind: ModuleKind,
    pub enabled_by_default: bool,
}

/// 内置模块（进程内编译）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinModule {
    PrefixCommand,
    BilibiliLink,
}

impl BuiltinModule {
    pub fn manifest(&self) -> ModuleManifest {
        match self {
            BuiltinModule::PrefixCommand => ModuleManifest {
                id: "builtin.prefix_command".into(),
                name: "前缀命令".into(),
                version: "0.1.0".into(),
                description: "处理 /help、/ping、/echo、/meme、/about、/remember、/voice、/sing、/draw 等以 / 开头的命令，命中即短路不走 LLM".into(),
                kind: ModuleKind::Builtin,
                enabled_by_default: true,
            },
            BuiltinModule::BilibiliLink => ModuleManifest {
                id: "builtin.bilibili".into(),
                name: "B站链接解析".into(),
                version: "0.1.0".into(),
                description: "识别消息中的 B站视频/直播链接，自动回复信息卡片（仅公开只读访问）".into(),
                kind: ModuleKind::Builtin,
                enabled_by_default: true,
            },
        }
    }

    /// 命令短路：Some(action) = 该消息由命令处理、不走 LLM。
    /// sticker_count：表情库张数（/meme list 与空库提示用）；texts：预设文案包（面板可自定义，默认零漂移）。
    pub async fn handle_command(
        &self,
        ctx: &MsgCtx,
        sticker_count: i64,
        texts: &crate::chat::replies::CommandTexts,
    ) -> Option<CommandAction> {
        use crate::chat::replies::render;
        let text = ctx.text.trim();
        if !text.starts_with('/') {
            return None;
        }
        let mut parts = text.splitn(2, char::is_whitespace);
        let cmd = parts.next().unwrap_or("").to_lowercase();
        let arg = parts.next().unwrap_or("").trim();
        match cmd.as_str() {
            "/help" => Some(CommandAction::Text(texts.help.clone())),
            "/sing" => {
                if arg.is_empty() {
                    Some(CommandAction::Text(texts.sing_usage.clone()))
                } else if arg.chars().count() > 50 {
                    Some(CommandAction::Text(texts.sing_toolong.clone()))
                } else {
                    Some(CommandAction::Sing(arg.to_string()))
                }
            }
            "/draw" => {
                if arg.is_empty() {
                    Some(CommandAction::Text(texts.draw_usage.clone()))
                } else if arg.chars().count() > 200 {
                    Some(CommandAction::Text(texts.draw_toolong.clone()))
                } else {
                    Some(CommandAction::GenerateImage(arg.to_string()))
                }
            }
            "/voice" => {
                if arg.is_empty() {
                    Some(CommandAction::Text(texts.voice_usage.clone()))
                } else if arg.chars().count() > 300 {
                    Some(CommandAction::Text(texts.voice_toolong.clone()))
                } else {
                    Some(CommandAction::Speak(arg.to_string()))
                }
            }
            "/ping" => Some(CommandAction::Text(texts.ping.clone())),
            "/echo" => {
                if arg.is_empty() {
                    Some(CommandAction::Text(texts.echo_usage.clone()))
                } else {
                    Some(CommandAction::Text(arg.to_string()))
                }
            }
            "/meme" if arg == "list" => Some(CommandAction::Text(render(
                &texts.meme_list_tpl,
                &[("count", &sticker_count.to_string())],
            ))),
            "/meme" => {
                if sticker_count == 0 {
                    Some(CommandAction::Text(texts.meme_empty.clone()))
                } else {
                    Some(CommandAction::SendSticker)
                }
            }
            "/about" => Some(CommandAction::SendMarkdown(texts.about.clone())),
            "/remember" => {
                if arg.is_empty() {
                    Some(CommandAction::Text(texts.remember_usage.clone()))
                } else {
                    Some(CommandAction::Remember(arg.to_string()))
                }
            }
            _ => Some(CommandAction::Text(texts.unknown.clone())),
        }
    }

    /// 上下文注入：本轮内置模块返回 None（扩展点预留）。
    pub async fn pre_llm(&self, _ctx: &MsgCtx) -> Option<String> {
        None
    }

    /// 链接自动解析（仅 BilibiliLink 实现）：消息含 B站链接 → 生成信息卡文本动作。
    /// 无链接/模块未实现 → None。风控/不存在 → 对应降级文案（单次失败即止，不重试）。
    pub async fn handle_auto(&self, client: &crate::bilibili::BiliClient, ctx: &MsgCtx) -> Option<CommandAction> {
        match self {
            BuiltinModule::BilibiliLink => {
                let text = &ctx.text;
                // b23 短链：先 resolve 再二次 parse
                if let Some(code) = crate::bilibili::extract_b23(text) {
                    match client.resolve_b23(&code).await {
                        Ok(final_url) => {
                            if let Some(target) = crate::bilibili::parse_targets(&final_url) {
                                return Some(self.auto_action(client, target).await);
                            }
                        }
                        Err(_) => {
                            return Some(CommandAction::Text("B站查询失败，稍后再试".into()));
                        }
                    }
                }
                let target = crate::bilibili::parse_targets(text)?;
                Some(self.auto_action(client, target).await)
            }
            _ => None,
        }
    }

    async fn auto_action(&self, client: &crate::bilibili::BiliClient, target: crate::bilibili::BiliTarget) -> CommandAction {
        match target {
            crate::bilibili::BiliTarget::Video { id, is_aid } => match client.fetch_video(&id, is_aid).await {
                Ok(card) => CommandAction::Text(crate::bilibili::format_video(&card)),
                Err(crate::bilibili::BiliError::NotFound) => CommandAction::Text("视频不存在或已删除".into()),
                Err(crate::bilibili::BiliError::RiskControl) => CommandAction::Text("B站接口暂时不可用，稍后再试".into()),
                Err(crate::bilibili::BiliError::Network(_)) => CommandAction::Text("B站查询失败，稍后再试".into()),
            },
            crate::bilibili::BiliTarget::Live { room_id } => match client.fetch_live(&room_id).await {
                Ok(card) => CommandAction::Text(crate::bilibili::format_live(&card)),
                Err(crate::bilibili::BiliError::NotFound) => CommandAction::Text("直播间不存在".into()),
                Err(crate::bilibili::BiliError::RiskControl) => CommandAction::Text("B站接口暂时不可用，稍后再试".into()),
                Err(crate::bilibili::BiliError::Network(_)) => CommandAction::Text("B站查询失败，稍后再试".into()),
            },
        }
    }
}

/// 插件进程句柄（见 plugin.rs）。
/// 模块注册表。
pub struct ModuleRegistry {
    manifests: RwLock<HashMap<String, ModuleManifest>>,
    enabled: RwLock<HashMap<String, bool>>,
    plugins: RwLock<HashMap<String, Arc<Mutex<PluginProcess>>>>,
    repo: Arc<ConfigRepoInner>,
    store: Arc<ConfigRepoInner>,
    modules_dir: PathBuf,
}

type ConfigRepoInner = crate::store::ConfigRepo;

impl ModuleRegistry {
    pub fn new(repo: Arc<ConfigRepoInner>, modules_dir: PathBuf) -> Arc<Self> {
        let store = Arc::new(ConfigRepoInner::open(
            // 与 repo 同目录（data_dir 之下）：从 repo 无法反推路径，直接以 repo 打开时的目录为准——
            // 这里用 modules_dir 的父目录（modules/ 的上级即 data_dir）。
            modules_dir
                .parent()
                .and_then(|p| p.to_str())
                .unwrap_or("./data"),
        ).expect("ConfigRepo 打开失败"));
        Self::with_store(repo, store, modules_dir)
    }

    pub fn with_store(repo: Arc<ConfigRepoInner>, store: Arc<ConfigRepoInner>, modules_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            manifests: RwLock::new(HashMap::new()),
            enabled: RwLock::new(HashMap::new()),
            plugins: RwLock::new(HashMap::new()),
            repo,
            store,
            modules_dir,
        })
    }

    /// 注册内置模块（编译期固定）。
    pub async fn register_builtin(&self, m: BuiltinModule) {
        let manifest = m.manifest();
        let enabled_default = manifest.enabled_by_default;
        let id = manifest.id.clone();
        self.manifests.write().await.insert(manifest.id.clone(), manifest);
        // enabled 初始化：repo 有值用 repo 值，无值用 enabled_by_default
        let enabled = self
            .repo
            .get(&format!("module.enabled.{id}"))
            .and_then(|v| v.parse::<bool>().ok())
            .unwrap_or(enabled_default);
        self.enabled.write().await.insert(id, enabled);
    }

    /// 扫描插件目录：新目录加入清单并按需 spawn；已消失的插件 kill + 移除。
    pub async fn scan_plugins(&self) {
        let entries = match std::fs::read_dir(&self.modules_dir) {
            Ok(rd) => rd.flatten().collect::<Vec<_>>(),
            Err(e) => {
                tracing::debug!("插件目录读取失败（忽略）: {e}");
                return;
            }
        };
        let mut found: Vec<String> = Vec::new();
        for entry in entries {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let manifest = match plugin::read_manifest(&dir) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!("跳过插件目录 {}: {e}", dir.display());
                    continue;
                }
            };
            found.push(manifest.id.clone());
            let known = self.manifests.read().await.contains_key(&manifest.id);
            if !known {
                tracing::info!("发现插件 {} v{}（{}）", manifest.id, manifest.version, manifest.name);
                let enabled = self
                    .repo
                    .get(&format!("module.enabled.{}", manifest.id))
                    .and_then(|v| v.parse::<bool>().ok())
                    .unwrap_or(manifest.enabled_by_default);
                let id_clone = manifest.id.clone();
                self.manifests.write().await.insert(id_clone.clone(), manifest);
                self.enabled.write().await.insert(id_clone.clone(), enabled);
                if enabled
                    && let Err(e) = self.spawn_plugin(&id_clone).await {
                        tracing::warn!("插件 {} 启动失败: {e}", id_clone);
                    }
            }
        }
        // 已消失的插件：kill + 移除
        let removed: Vec<String> = {
            let manifests = self.manifests.read().await;
            manifests
                .iter()
                .filter(|(id, m)| m.kind == ModuleKind::Plugin && !found.contains(&id.to_string()))
                .map(|(id, _)| id.clone())
                .collect()
        };
        for id in removed {
            tracing::info!("插件目录已消失，卸载插件 {id}");
            self.kill_plugin(&id).await;
            self.manifests.write().await.remove(&id);
            self.plugins.write().await.remove(&id);
        }
    }

    /// spawn 插件进程并握手（失败时保留 Error 状态供面板展示）。
    async fn spawn_plugin(&self, id: &str) -> Result<(), String> {
        let dir = self.modules_dir.join(id);
        match plugin::spawn(id, &dir).await {
            Ok(proc) => {
                self.plugins.write().await.insert(id.to_string(), proc);
                Ok(())
            }
            Err(e) => {
                // 无句柄也记录错误态：面板可见 error_msg
                self.plugins.write().await.insert(
                    id.to_string(),
                    Arc::new(Mutex::new(plugin::PluginProcess::error_placeholder(&e))),
                );
                Err(e)
            }
        }
    }

    /// kill 插件进程（不存在则忽略）。
    async fn kill_plugin(&self, id: &str) {
        if let Some(p) = self.plugins.read().await.get(id) {
            p.lock().await.kill().await;
        }
    }

    pub async fn is_enabled(&self, id: &str) -> bool {
        *self.enabled.read().await.get(id).unwrap_or(&false)
    }

    /// 设置开关：写 repo 持久化；插件 true→spawn+握手、false→kill。
    pub async fn set_enabled(&self, id: &str, on: bool) -> Result<(), String> {
        {
            let manifests = self.manifests.read().await;
            if !manifests.contains_key(id) {
                return Err(format!("未知模块 {id}"));
            }
        }
        // 持久化
        self.repo
            .set(&format!("module.enabled.{id}"), if on { "true" } else { "false" })
            .map_err(|e| e.to_string())?;
        self.enabled.write().await.insert(id.to_string(), on);
        let kind = self.manifests.read().await.get(id).map(|m| m.kind);
        if let Some(ModuleKind::Plugin) = kind {
            if on {
                self.spawn_plugin(id).await?;
            } else {
                self.kill_plugin(id).await;
                if let Some(p) = self.plugins.read().await.get(id) {
                    let mut st = p.lock().await;
                    // Error 态保留错误信息供面板展示，不覆盖为 Exited
                    if !matches!(st.state, plugin::PluginState::Error(_)) {
                        st.state = plugin::PluginState::Exited;
                    }
                }
            }
        }
        Ok(())
    }

    /// 命令短路：遍历 enabled 内置模块，第一个命中的动作生效。
    /// 文案现读（面板"预设文案"页改动即时生效，无需重启/热更）。
    pub async fn handle_command(&self, ctx: &MsgCtx) -> Option<CommandAction> {
        let texts = crate::chat::replies::CommandTexts::from_repo(&self.store);
        let entries: Vec<(ModuleManifest, ModuleKind)> = {
            let manifests = self.manifests.read().await;
            manifests.values().map(|m| (m.clone(), m.kind)).collect()
        };
        for (manifest, kind) in entries {
            if kind != ModuleKind::Builtin || !self.is_enabled(&manifest.id).await {
                continue;
            }
            if let Ok(builtin) = BuiltinModule::try_from_id(&manifest.id) {
                let sticker_count = self.sticker_count().await;
                if let Some(action) = builtin.handle_command(ctx, sticker_count, &texts).await {
                    return Some(action);
                }
            }
        }
        None
    }

    /// 表情库张数（/meme list、/about 文案用）。
    pub async fn sticker_count(&self) -> i64 {
        self.store.sticker_count()
    }

    /// 链接自动解析：遍历 enabled 内置模块的 handle_auto（插件不参与——插件协议零改动，
    /// 自动回复触发面为内置专属，结构性等价的延续）。第一个命中生效。
    pub async fn handle_auto(&self, client: &crate::bilibili::BiliClient, ctx: &MsgCtx) -> Option<CommandAction> {
        let entries: Vec<(ModuleManifest, ModuleKind)> = {
            let manifests = self.manifests.read().await;
            manifests.values().map(|m| (m.clone(), m.kind)).collect()
        };
        for (manifest, kind) in entries {
            if kind != ModuleKind::Builtin || !self.is_enabled(&manifest.id).await {
                continue;
            }
            if let Ok(builtin) = BuiltinModule::try_from_id(&manifest.id)
                && let Some(action) = builtin.handle_auto(client, ctx).await {
                    return Some(action);
                }
        }
        None
    }

    /// 旁路通知：内置 pre 钩子预留 + 插件 on_message（错误仅 warn，绝不 fail 消息流）。
    pub async fn notify_message(&self, ctx: &MsgCtx) {
        let entries: Vec<(ModuleManifest, ModuleKind)> = {
            let manifests = self.manifests.read().await;
            manifests.values().map(|m| (m.clone(), m.kind)).collect()
        };
        for (manifest, kind) in entries {
            if !self.is_enabled(&manifest.id).await {
                continue;
            }
            match kind {
                ModuleKind::Builtin => {
                    if let Ok(builtin) = BuiltinModule::try_from_id(&manifest.id) {
                        let _ = builtin.pre_llm(ctx).await; // 预留
                    }
                }
                ModuleKind::Plugin => {
                    let p = self.plugins.read().await.get(&manifest.id).cloned();
                    if let Some(p) = p
                        && let Err(e) = plugin::notify_on_message(&p, ctx).await {
                            tracing::warn!("插件 {} on_message 失败: {e}", manifest.id);
                        }
                }
            }
        }
    }

    /// pre_llm 注入：内置 + 插件，单模块 3s 超时。
    pub async fn collect_injections(&self, ctx: &MsgCtx) -> Vec<String> {
        let entries: Vec<(ModuleManifest, ModuleKind)> = {
            let manifests = self.manifests.read().await;
            manifests.values().map(|m| (m.clone(), m.kind)).collect()
        };
        let mut out = Vec::new();
        for (manifest, kind) in entries {
            if !self.is_enabled(&manifest.id).await {
                continue;
            }
            match kind {
                ModuleKind::Builtin => {
                    if let Ok(builtin) = BuiltinModule::try_from_id(&manifest.id)
                        && let Some(inject) = builtin.pre_llm(ctx).await
                    {
                        out.push(inject);
                    }
                }
                ModuleKind::Plugin => {
                    let p = self.plugins.read().await.get(&manifest.id).cloned();
                    if let Some(p) = p {
                        let fut = plugin::request_pre_llm(&p, ctx);
                        match tokio::time::timeout(Duration::from_secs(3), fut).await {
                            Ok(Some(inject)) => out.push(inject),
                            Ok(None) => {}
                            Err(_) => {
                                // F-G4：超时后清掉该次请求的 pending 项，防泄漏
                                plugin::cancel_pending(&p).await;
                                tracing::warn!("插件 {} pre_llm 超时（3s），跳过", manifest.id);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// 面板视图。
    pub async fn list(&self) -> Vec<ModuleView> {
        let manifests = self.manifests.read().await;
        let enabled = self.enabled.read().await;
        let plugins = self.plugins.read().await;
        let mut out: Vec<ModuleView> = manifests
            .iter()
            .map(|(id, m)| {
                let on = enabled.get(id).copied().unwrap_or(false);
                let (state, error_msg) = match m.kind {
                    ModuleKind::Builtin => ("enabled".to_string(), None),
                    ModuleKind::Plugin => {
                        // list 为 async：直接锁读状态
                        let st = match plugins.get(id) {
                            Some(p) => match p.try_lock() {
                                Ok(pp) => pp.state.clone(),
                                Err(_) => plugin::PluginState::Handshaking, // 正忙（如握手中）
                            },
                            None => plugin::PluginState::Exited,
                        };
                        match st {
                            plugin::PluginState::Running => ("running".to_string(), None),
                            plugin::PluginState::Handshaking => ("handshaking".to_string(), None),
                            plugin::PluginState::Exited => ("exited".to_string(), None),
                            plugin::PluginState::Error(msg) => ("error".to_string(), Some(msg)),
                        }
                    }
                };
                ModuleView {
                    id: id.clone(),
                    name: m.name.clone(),
                    version: m.version.clone(),
                    description: m.description.clone(),
                    kind: m.kind.as_str().to_string(),
                    enabled: on,
                    state,
                    error_msg,
                }
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// 重载插件：kill + respawn + 握手；builtin → Err。
    pub async fn reload_plugin(&self, id: &str) -> Result<(), String> {
        let kind = self
            .manifests
            .read()
            .await
            .get(id)
            .map(|m| m.kind)
            .ok_or_else(|| format!("未知模块 {id}"))?;
        if kind != ModuleKind::Plugin {
            return Err("内置模块不支持重载".into());
        }
        self.kill_plugin(id).await;
        self.spawn_plugin(id).await
    }
}

/// 面板模块视图。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ModuleView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub kind: String,
    pub enabled: bool,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_msg: Option<String>,
}

impl BuiltinModule {
    pub fn try_from_id(id: &str) -> Result<BuiltinModule, String> {
        match id {
            "builtin.prefix_command" => Ok(BuiltinModule::PrefixCommand),
            "builtin.bilibili" => Ok(BuiltinModule::BilibiliLink),
            other => Err(format!("未知内置模块 {other}")),
        }
    }
}


#[cfg(test)]
mod tests {
    use std::path::Path;
    use super::*;

    fn ctx(text: &str) -> MsgCtx {
        MsgCtx { chat_id: "c2c:U1".into(), sender: "U1".into(), text: text.into() }
    }

    #[tokio::test]
    async fn prefix_command_spec() {
        let m = BuiltinModule::PrefixCommand;
        let texts = crate::chat::replies::CommandTexts::defaults();
        assert_eq!(
            m.handle_command(&ctx("/help"), 0, &texts).await,
            Some(CommandAction::Text(
                "可用命令：\n/help 查看命令\n/ping 测试连通\n/echo 内容 原样回复\n/meme 随机发一张表情\n/about 关于鱼窝\n/remember 内容 记住一件事\n/voice 内容 语音念出来\n/draw 提示词 画一张图\n/sing 主题 围绕主题念唱一段歌词".into(),
            ))
        );
        // /sing：空参用法、超长拒绝（>50）、正常 → Sing
        assert_eq!(
            m.handle_command(&ctx("/sing"), 0, &texts).await,
            Some(CommandAction::Text("用法：/sing 主题——我给你念唱一段".into()))
        );
        let long51 = "主".repeat(51);
        assert_eq!(
            m.handle_command(&ctx(&format!("/sing {long51}")), 0, &texts).await,
            Some(CommandAction::Text("主题有点长，精简一点".into()))
        );
        let ok50 = "主".repeat(50);
        assert!(matches!(
            m.handle_command(&ctx(&format!("/sing {ok50}")), 0, &texts).await,
            Some(CommandAction::Sing(_))
        ));
        assert_eq!(m.handle_command(&ctx("/ping"), 0, &texts).await, Some(CommandAction::Text("pong".into())));
        assert_eq!(
            m.handle_command(&ctx("/echo 你好"), 0, &texts).await,
            Some(CommandAction::Text("你好".into()))
        );
        assert_eq!(
            m.handle_command(&ctx("/echo"), 0, &texts).await,
            Some(CommandAction::Text("用法：/echo 内容".into()))
        );
        assert_eq!(
            m.handle_command(&ctx("/nope"), 0, &texts).await,
            Some(CommandAction::Text("未知命令，发送 /help 查看可用命令".into()))
        );
        assert_eq!(m.handle_command(&ctx("普通消息"), 0, &texts).await, None);
        assert_eq!(m.handle_command(&ctx("  /ping"), 0, &texts).await, Some(CommandAction::Text("pong".into())));
        // /meme：空库提示、list 文案、非空 → SendSticker
        assert_eq!(
            m.handle_command(&ctx("/meme"), 0, &texts).await,
            Some(CommandAction::Text("表情库还是空的，在会话里给我发图就有了".into()))
        );
        assert_eq!(
            m.handle_command(&ctx("/meme list"), 7, &texts).await,
            Some(CommandAction::Text("表情库共 7 张，发送 /meme 随机发一张".into()))
        );
        assert_eq!(m.handle_command(&ctx("/meme"), 3, &texts).await, Some(CommandAction::SendSticker));
        // /about → markdown
        assert!(matches!(
            m.handle_command(&ctx("/about"), 0, &texts).await,
            Some(CommandAction::SendMarkdown(_))
        ));
        // /voice：空参用法、超长拒绝、正常 → Speak
        assert_eq!(
            m.handle_command(&ctx("/voice"), 0, &texts).await,
            Some(CommandAction::Text("用法：/voice 内容".into()))
        );
        let long = "长".repeat(301);
        assert_eq!(
            m.handle_command(&ctx(&format!("/voice {long}")), 0, &texts).await,
            Some(CommandAction::Text("太长了，短一点我再念".into()))
        );
        assert_eq!(
            m.handle_command(&ctx("/voice 你好呀"), 0, &texts).await,
            Some(CommandAction::Speak("你好呀".into()))
        );
        // 300 字整 → 允许
        let ok300 = "字".repeat(300);
        assert!(matches!(
            m.handle_command(&ctx(&format!("/voice {ok300}")), 0, &texts).await,
            Some(CommandAction::Speak(_))
        ));
    }

    async fn test_registry(tag: &str) -> (Arc<ModuleRegistry>, PathBuf, PathBuf) {
        let data = std::env::temp_dir().join(format!("yuwo-mod-{tag}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        std::fs::remove_dir_all(&data).ok();
        std::fs::create_dir_all(data.join("modules")).unwrap();
        let repo = Arc::new(crate::store::ConfigRepo::open(data.to_str().unwrap()).unwrap());
        let reg = ModuleRegistry::new(repo, data.join("modules"));
        reg.register_builtin(BuiltinModule::PrefixCommand).await;
        (reg, data.join("modules"), data)
    }

    fn write_plugin(modules_dir: &Path, id: &str, entry: &str, enabled_by_default: bool) {
        let dir = modules_dir.join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("module.json"), serde_json::json!({
            "id": id, "name": id, "version": "0.1.0", "description": "测试插件",
            "entry": entry, "enabled_by_default": enabled_by_default
        }).to_string()).unwrap();
    }

    /// 把 echo_plugin 二进制复制进插件目录（entry 不允许 ../ 逃逸）。
    fn copy_plugin_binary(modules_dir: &Path, id: &str) {
        write_plugin(modules_dir, id, "echo_plugin", false);
        // 单元测试拿不到 CARGO_BIN_EXE：从 target/debug 找（cargo test 与构建同目录树）
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/echo_plugin");
        std::fs::copy(src, modules_dir.join(id).join("echo_plugin")).unwrap();
    }

    #[tokio::test]
    async fn scan_plugins_good_bad_and_missing_id() {
        let (reg, modules_dir, data) = test_registry("scan").await;
        // 好插件
        copy_plugin_binary(&modules_dir, "good");
        // id 与目录名不一致 → 跳过
        copy_plugin_binary(&modules_dir, "mismatch");
        let dir = modules_dir.join("mismatch");
        std::fs::write(dir.join("module.json"), serde_json::json!({
            "id": "other", "name": "x", "version": "0.1.0", "entry": "e"
        }).to_string()).unwrap();
        // 坏 JSON → 跳过
        let dir = modules_dir.join("badjson");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("module.json"), "not-json").unwrap();

        reg.scan_plugins().await;
        let list = reg.list().await;
        assert!(list.iter().any(|m| m.id == "good"));
        assert!(!list.iter().any(|m| m.id == "mismatch"));
        assert!(!list.iter().any(|m| m.id == "badjson"));
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn enabled_persist_roundtrip() {
        let (reg, _modules_dir, data) = test_registry("persist").await;
        assert!(reg.is_enabled("builtin.prefix_command").await);
        reg.set_enabled("builtin.prefix_command", false).await.unwrap();
        assert!(!reg.is_enabled("builtin.prefix_command").await);
        // 新 registry 从 repo 恢复
        let reg2 = ModuleRegistry::new(
            Arc::new(crate::store::ConfigRepo::open(data.to_str().unwrap()).unwrap()),
            data.join("modules"),
        );
        reg2.register_builtin(BuiltinModule::PrefixCommand).await;
        assert!(!reg2.is_enabled("builtin.prefix_command").await);
        // 未知 id → Err
        assert!(reg.set_enabled("nope", true).await.is_err());
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn echo_plugin_full_lifecycle() {
        let (reg, modules_dir, data) = test_registry("lifecycle").await;
        copy_plugin_binary(&modules_dir, "echo");
        reg.scan_plugins().await;
        // enable → spawn+握手 → running
        reg.set_enabled("echo", true).await.unwrap();
        let list = reg.list().await;
        let echo = list.iter().find(|m| m.id == "echo").unwrap();
        assert_eq!(echo.state, "running", "握手后应 running");
        // pre_llm 注入
        let injects = reg.collect_injections(&ctx("hi")).await;
        assert_eq!(injects, vec!["[echo-plugin 在场]".to_string()]);
        // reload → 仍 running
        reg.reload_plugin("echo").await.unwrap();
        assert_eq!(reg.list().await.iter().find(|m| m.id == "echo").unwrap().state, "running");
        // disable → kill → exited
        reg.set_enabled("echo", false).await.unwrap();
        assert_eq!(reg.list().await.iter().find(|m| m.id == "echo").unwrap().state, "exited");
        // disabled 不参与注入
        assert!(reg.collect_injections(&ctx("hi")).await.is_empty());
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn rescan_adds_and_removes() {
        let (reg, modules_dir, data) = test_registry("rescan").await;
        copy_plugin_binary(&modules_dir, "temp");
        reg.scan_plugins().await;
        assert!(reg.list().await.iter().any(|m| m.id == "temp"));
        // 目录消失 → rescan 后移除
        std::fs::remove_dir_all(modules_dir.join("temp")).unwrap();
        reg.scan_plugins().await;
        assert!(!reg.list().await.iter().any(|m| m.id == "temp"));
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn reload_builtin_rejected() {
        let (reg, _m, data) = test_registry("reloadbi").await;
        assert!(reg.reload_plugin("builtin.prefix_command").await.is_err());
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn plugin_spawn_failure_sets_error() {
        let (reg, modules_dir, data) = test_registry("spawnfail").await;
        // entry 不存在
        write_plugin(&modules_dir, "broken", "no_such_binary", false);
        reg.scan_plugins().await;
        reg.set_enabled("broken", true).await.unwrap_err();
        let list = reg.list().await;
        let b = list.iter().find(|m| m.id == "broken").unwrap();
        assert_eq!(b.state, "error");
        assert!(b.error_msg.is_some());
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn disable_failed_plugin_keeps_error_state() {
        let (reg, modules_dir, data) = test_registry("disableerr").await;
        // entry 不存在 → spawn 失败 → Error 态
        write_plugin(&modules_dir, "broken", "no_such_binary", false);
        reg.scan_plugins().await;
        reg.set_enabled("broken", true).await.unwrap_err();
        assert_eq!(reg.list().await.iter().find(|m| m.id == "broken").unwrap().state, "error");
        // 关闭：kill 后仍保留 Error 态与错误信息（不被覆盖为 Exited）
        reg.set_enabled("broken", false).await.unwrap();
        let b = reg.list().await.iter().find(|m| m.id == "broken").unwrap().clone();
        assert_eq!(b.state, "error", "Error 态不应被 set_enabled(false) 覆盖");
        assert!(b.error_msg.is_some(), "错误信息应保留");
        // 再开启（仍失败）→ 仍是 error
        reg.set_enabled("broken", true).await.unwrap_err();
        assert_eq!(reg.list().await.iter().find(|m| m.id == "broken").unwrap().state, "error");
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn disabled_builtin_command_ignored() {
        let (reg, _m, data) = test_registry("disablecmd").await;
        reg.set_enabled("builtin.prefix_command", false).await.unwrap();
        assert_eq!(reg.handle_command(&ctx("/ping")).await, None);
        std::fs::remove_dir_all(&data).ok();
    }

    #[test]
    fn manifest_ids() {
        assert_eq!(BuiltinModule::PrefixCommand.manifest().id, "builtin.prefix_command");
        assert!(BuiltinModule::try_from_id("builtin.prefix_command").is_ok());
        assert!(BuiltinModule::try_from_id("nope").is_err());
    }
}
