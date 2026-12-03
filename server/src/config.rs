use std::collections::HashSet;
use std::fmt;

/// 服务端配置。
///
/// 来源优先级：环境变量（.env 经 dotenvy 加载）> 默认值。
#[derive(Clone)]
pub struct Config {
    /// QQ 开放平台机器人 AppID
    pub app_id: String,
    /// QQ 开放平台机器人 AppSecret（敏感，日志/Debug 一律脱敏）
    pub app_secret: String,
    /// HTTP 面板监听地址
    pub listen_addr: String,
    /// 本地数据目录
    pub data_dir: String,
    /// OpenAI 兼容端点
    pub llm_base_url: String,
    /// LLM api key（空 = LLM 关闭；敏感，脱敏）
    pub llm_api_key: String,
    /// 模型名
    pub llm_model: String,
    /// 主人 openid（空 = 权限闸全拒）
    pub owner_openid: String,
    /// 群白名单（group_openid）
    pub allow_groups: String,
    /// 私聊白名单（user_openid）
    pub allow_private: String,
    /// 总开关（默认 false：不开一句话都不发）
    pub master_enabled: bool,
    /// 试运行（默认 true：不实际发送仅记录）
    pub trial_mode: bool,
    /// 表情收集开关（默认 true）
    pub sticker_collect_enabled: bool,
    /// 记忆自动提取开关（默认 true）
    pub memory_extract_enabled: bool,
    /// /voice 命令开关（默认 true；仅命令触发，无主动打扰）
    pub voice_enabled: bool,
    /// Edge TTS 音色名（默认 zh-CN-XiaoxiaoNeural）
    pub voice_voice: String,
    /// Edge TTS 语速（默认 "+0%"；如 "+20%" 加快、"-30%" 减慢）
    pub voice_rate: String,
    /// /draw 开关（默认 true）
    pub image_gen_enabled: bool,
    /// 生图端点基址（空 = 运行时跟随 llm_base_url）
    pub image_gen_base_url: String,
    /// 生图模型名（空 = 请求省略 model）
    pub image_gen_model: String,
    /// 生图尺寸（默认 1024x1024）
    pub image_gen_size: String,
    /// 群管总开关（关键词 + 违禁词，默认 true）
    pub group_admin_enabled: bool,
    /// 违禁词（逗号分隔，默认空 = 关闭）
    pub forbidden_words: String,
    /// 处罚方式：remind | mute（默认 remind）
    pub group_punish_mode: String,
    /// 禁言时长秒（默认 600，上限 2592000=30 天，effective 时 clamp）
    pub mute_duration_secs: i64,
    /// 同一成员两次禁言最小间隔秒（默认 300）
    pub mute_cooldown_secs: i64,
    /// 群聊安静时段开关（默认 false；仅群聊生效，时段内非主人消息不回复/不收集/不触发处置）
    pub quiet_enabled: bool,
    /// 安静时段起始 HH:MM（默认 "23:00"）
    pub quiet_start: String,
    /// 安静时段结束 HH:MM（默认 "06:00"；可跨天）
    pub quiet_end: String,
    /// 表情包目录注入总开关（默认 true；关则 system 不注入目录，[[表情:N]] 标记仍剥离防泄漏）
    pub sticker_catalog_enabled: bool,
    /// V 轮：收集/导入的新表情自动入打标队列（默认 false）
    pub sticker_autolabel_enabled: bool,
    /// V 轮：表情目录注入概率 0..=100（默认 100=恒注入零漂移；调低省目录 token 且更像真人偶尔不发）
    pub sticker_catalog_probability: i64,
    /// V 轮：打标 429 永不放弃（默认 false；true 时退避重试直到成功，不受 5 次上限约束）
    pub sticker_label_retry_forever: bool,
    /// W 轮：LLM SSE 流式早发（默认 false；true 时第一气泡随流式增量提前送达，失败自动回落）
    pub llm_stream_enabled: bool,
    /// X 轮：聊天语音气泡概率 0..=100（默认 0=关闭零漂移；命中时整条回复合成为一条语音）
    pub chat_voice_probability: i64,
    /// X 轮：语音风格指令默认值（/voice、面板测试、聊天语音的兜底；空 = 无）
    pub tts_style_default: String,
    /// Y 轮：bash 安全壳（bush）工具总开关（默认 false；true 时白名单内命令可经 [[bash:…]] 执行）
    pub bush_enabled: bool,
    /// Y 轮：允许使用 bash 工具的成员 openid（逗号分隔；空 = 仅 owner；群聊永远无 bash）
    pub bush_allowed_users: String,
    /// Y 轮：Order 应用工具（draw/sing/meme）总开关（默认 false；true 时可经 [[tool:…]] 调用）
    pub order_tools_enabled: bool,
}

impl Config {
    /// 从环境变量读取配置；未设置的项回退默认值。
    pub fn from_env() -> Self {
        let get = |k: &str| -> Option<String> {
            std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
        };
        Self {
            app_id: get("YUWO_APP_ID").unwrap_or_default(),
            app_secret: get("YUWO_APP_SECRET").unwrap_or_default(),
            listen_addr: get("YUWO_LISTEN").unwrap_or_else(|| "127.0.0.1:8787".into()),
            data_dir: get("YUWO_DATA_DIR").unwrap_or_else(|| "./data".into()),
            llm_base_url: get("YUWO_LLM_BASE_URL").unwrap_or_else(|| "https://api.deepseek.com".into()),
            llm_api_key: get("YUWO_LLM_API_KEY").unwrap_or_default(),
            llm_model: get("YUWO_LLM_MODEL").unwrap_or_else(|| "deepseek-chat".into()),
            owner_openid: get("YUWO_OWNER_OPENID").unwrap_or_default(),
            allow_groups: get("YUWO_ALLOW_GROUPS").unwrap_or_default(),
            allow_private: get("YUWO_ALLOW_PRIVATE").unwrap_or_default(),
            master_enabled: false,
            trial_mode: true,
            memory_extract_enabled: true,
            sticker_collect_enabled: true,
            voice_enabled: true,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: true,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: std::env::var("YUWO_QUIET_ENABLED").ok().map(|v| v == "true").unwrap_or(false),
            quiet_start: get("YUWO_QUIET_START").unwrap_or_else(|| "23:00".into()),
            quiet_end: get("YUWO_QUIET_END").unwrap_or_else(|| "06:00".into()),
            sticker_catalog_enabled: std::env::var("YUWO_STICKER_CATALOG_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(true),
            sticker_autolabel_enabled: std::env::var("YUWO_STICKER_AUTOLABEL")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(false),
            sticker_catalog_probability: std::env::var("YUWO_STICKER_CATALOG_PROB")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(100),
            sticker_label_retry_forever: std::env::var("YUWO_STICKER_LABEL_RETRY_FOREVER")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(false),
            llm_stream_enabled: std::env::var("YUWO_LLM_STREAM_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(false),
            chat_voice_probability: std::env::var("YUWO_CHAT_VOICE_PROB")
                .ok()
                .and_then(|v| v.trim().parse::<i64>().ok())
                .unwrap_or(0)
                .clamp(0, 100),
            tts_style_default: std::env::var("YUWO_TTS_STYLE").unwrap_or_default(),
            bush_enabled: std::env::var("YUWO_BUSH_ENABLED").ok().map(|v| v == "true").unwrap_or(false),
            bush_allowed_users: std::env::var("YUWO_BUSH_USERS").unwrap_or_default(),
            order_tools_enabled: std::env::var("YUWO_ORDER_TOOLS").ok().map(|v| v == "true").unwrap_or(false),
        }
    }

    /// QQ 凭据是否齐备（齐备才启动网关）。
    pub fn has_credentials(&self) -> bool {
        !self.app_id.is_empty() && !self.app_secret.is_empty()
    }

    /// LLM 是否已配置。
    pub fn has_llm(&self) -> bool {
        !self.llm_api_key.is_empty()
    }

    /// 逗号分隔 → 集合（trim + 滤空）。
    pub fn parse_set(s: &str) -> HashSet<String> {
        s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
    }

    /// 生效配置：SQLite repo（面板保存）> 环境变量 > 默认值。
    /// master_enabled/trial_mode 解析 "true"/"false"（其余视为默认：false/true）。
    pub fn effective(repo: &crate::store::ConfigRepo, env: &Config) -> Config {
        let pick = |key: &str, env_val: &str, default: &str| -> String {
            if let Some(v) = repo.get(key) { return v; }
            if !env_val.is_empty() { return env_val.to_string(); }
            default.to_string()
        };
        let parse_bool = |key: &str, default: bool| -> bool {
            match repo.get(key).as_deref() {
                Some("true") => true,
                Some("false") => false,
                _ => default,
            }
        };
        let sticker_collect_enabled = match repo.get("sticker_collect_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_STICKER_COLLECT")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(true),
        };
        let memory_extract_enabled = match repo.get("memory_extract_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_MEMORY_EXTRACT")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(true),
        };
        let voice_enabled = match repo.get("voice_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_VOICE_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(true),
        };
        // 语音配置：repo > env > 默认；空串视为未设置（回退默认值）
        let voice_voice = {
            let repo_v = repo.get("voice_voice").filter(|s| !s.is_empty());
            let env_v = std::env::var("YUWO_VOICE_VOICE").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            repo_v.or(env_v).unwrap_or_else(|| "zh-CN-XiaoxiaoNeural".into())
        };
        let voice_rate = {
            let repo_v = repo.get("voice_rate").filter(|s| !s.is_empty());
            let env_v = std::env::var("YUWO_VOICE_RATE").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            repo_v.or(env_v).unwrap_or_else(|| "+0%".into())
        };
        let image_gen_enabled = match repo.get("image_gen_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_IMAGE_GEN_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(true),
        };
        let image_gen_base_url = repo
            .get("image_gen_base_url")
            .or_else(|| std::env::var("YUWO_IMAGE_GEN_BASE_URL").ok())
            .unwrap_or_default();
        let image_gen_model = repo
            .get("image_gen_model")
            .or_else(|| std::env::var("YUWO_IMAGE_GEN_MODEL").ok())
            .unwrap_or_default();
        let image_gen_size = {
            let v = repo
                .get("image_gen_size")
                .or_else(|| std::env::var("YUWO_IMAGE_GEN_SIZE").ok())
                .unwrap_or_default();
            if v.trim().is_empty() { "1024x1024".into() } else { v }
        };
        let group_admin_enabled = match repo.get("group_admin_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_GROUP_ADMIN_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(true),
        };
        let forbidden_words = repo
            .get("forbidden_words")
            .or_else(|| std::env::var("YUWO_FORBIDDEN_WORDS").ok())
            .unwrap_or_default();
        let group_punish_mode = {
            let v = repo
                .get("group_punish_mode")
                .or_else(|| std::env::var("YUWO_GROUP_PUNISH_MODE").ok())
                .unwrap_or_default();
            if v.trim() == "mute" { "mute".into() } else { "remind".into() }
        };
        let mute_duration_secs = repo
            .get("mute_duration_secs")
            .or_else(|| std::env::var("YUWO_MUTE_DURATION").ok())
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(600)
            .clamp(1, 2_592_000);
        let mute_cooldown_secs = repo
            .get("mute_cooldown_secs")
            .or_else(|| std::env::var("YUWO_MUTE_COOLDOWN").ok())
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(300)
            .clamp(0, 86_400);
        let quiet_enabled = match repo.get("quiet_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_QUIET_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(false),
        };
        // 安静时段起止：repo > env > 默认；非法 HH:MM 由 put_config 在写入侧拦截（防静默失效）
        let quiet_start = repo
            .get("quiet_start")
            .or_else(|| std::env::var("YUWO_QUIET_START").ok())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "23:00".into());
        let quiet_end = repo
            .get("quiet_end")
            .or_else(|| std::env::var("YUWO_QUIET_END").ok())
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "06:00".into());
        // T 轮：表情包目录注入总开关（默认 true）
        let sticker_catalog_enabled = match repo.get("sticker_catalog_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_STICKER_CATALOG_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(true),
        };
        // V 轮：收集/导入自动入队（默认 false）
        let sticker_autolabel_enabled = match repo.get("sticker_autolabel_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_STICKER_AUTOLABEL")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(false),
        };
        // V 轮：目录注入概率（repo > env > 默认 100；非数字回退默认；clamp 0..=100）
        let sticker_catalog_probability = repo
            .get("sticker_catalog_probability")
            .or_else(|| std::env::var("YUWO_STICKER_CATALOG_PROB").ok())
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(100)
            .clamp(0, 100);
        // V 轮：打标 429 永不放弃（默认 false）
        let sticker_label_retry_forever = match repo.get("sticker_label_retry_forever").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_STICKER_LABEL_RETRY_FOREVER")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(false),
        };
        // W 轮：流式早发开关（默认 false）
        let llm_stream_enabled = match repo.get("llm_stream_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_LLM_STREAM_ENABLED")
                .ok()
                .map(|v| v == "true")
                .unwrap_or(false),
        };
        // X 轮：聊天语音概率（repo > env > 默认 0；clamp 0..=100；非数字回退 0）
        let chat_voice_probability = repo
            .get("chat_voice_probability")
            .or_else(|| std::env::var("YUWO_CHAT_VOICE_PROB").ok())
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(0)
            .clamp(0, 100);
        // X 轮：语音风格指令默认（repo > env > 默认空串）
        let tts_style_default = repo
            .get("tts_style_default")
            .or_else(|| std::env::var("YUWO_TTS_STYLE").ok())
            .unwrap_or_default();
        // Y 轮：bash 安全壳总开关（repo > env > 默认 false）
        let bush_enabled = match repo.get("bush_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_BUSH_ENABLED").ok().map(|v| v == "true").unwrap_or(false),
        };
        // Y 轮：bash 允许用户（repo > env > 默认空；逗号分隔）
        let bush_allowed_users = repo
            .get("bush_allowed_users")
            .or_else(|| std::env::var("YUWO_BUSH_USERS").ok())
            .unwrap_or_default();
        // Y 轮：Order 工具总开关（repo > env > 默认 false）
        let order_tools_enabled = match repo.get("order_tools_enabled").as_deref() {
            Some("true") => true,
            Some("false") => false,
            _ => std::env::var("YUWO_ORDER_TOOLS").ok().map(|v| v == "true").unwrap_or(false),
        };
        Config {
            app_id: pick("app_id", &env.app_id, ""),
            app_secret: pick("app_secret", &env.app_secret, ""),
            listen_addr: pick("listen_addr", &env.listen_addr, "127.0.0.1:8787"),
            data_dir: pick("data_dir", &env.data_dir, "./data"),
            llm_base_url: pick("llm_base_url", &env.llm_base_url, "https://api.deepseek.com"),
            llm_api_key: pick("llm_api_key", &env.llm_api_key, ""),
            llm_model: pick("llm_model", &env.llm_model, "deepseek-chat"),
            owner_openid: pick("owner_openid", &env.owner_openid, ""),
            allow_groups: pick("allow_groups", &env.allow_groups, ""),
            allow_private: pick("allow_private", &env.allow_private, ""),
            master_enabled: parse_bool("master_enabled", false),
            trial_mode: parse_bool("trial_mode", true),
            sticker_collect_enabled,
            memory_extract_enabled,
            voice_enabled,
            voice_voice,
            voice_rate,
            image_gen_enabled,
            image_gen_base_url,
            image_gen_model,
            image_gen_size,
            group_admin_enabled,
            forbidden_words,
            group_punish_mode,
            mute_duration_secs,
            mute_cooldown_secs,
            quiet_enabled,
            quiet_start,
            quiet_end,
            sticker_catalog_enabled,
            sticker_autolabel_enabled,
            sticker_catalog_probability,
            sticker_label_retry_forever,
            llm_stream_enabled,
            chat_voice_probability,
            tts_style_default,
            bush_enabled,
            bush_allowed_users,
            order_tools_enabled,
        }
    }

    pub fn allow_groups_set(&self) -> HashSet<String> {
        Self::parse_set(&self.allow_groups)
    }

    pub fn allow_private_set(&self) -> HashSet<String> {
        Self::parse_set(&self.allow_private)
    }
}

impl fmt::Debug for Config {
    /// 脱敏输出：secret/key 只显示长度。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("app_id", &self.app_id)
            .field("app_secret", &format!("<redacted len={}>", self.app_secret.len()))
            .field("listen_addr", &self.listen_addr)
            .field("data_dir", &self.data_dir)
            .field("llm_base_url", &self.llm_base_url)
            .field("llm_api_key", &format!("<redacted len={}>", self.llm_api_key.len()))
            .field("llm_model", &self.llm_model)
            .field("owner_openid", &self.owner_openid)
            .field("allow_groups", &self.allow_groups)
            .field("allow_private", &self.allow_private)
            .field("master_enabled", &self.master_enabled)
            .field("trial_mode", &self.trial_mode)
            .field("sticker_collect_enabled", &self.sticker_collect_enabled)
            .field("memory_extract_enabled", &self.memory_extract_enabled)
            .field("voice_enabled", &self.voice_enabled)
            .field("voice_voice", &self.voice_voice)
            .field("voice_rate", &self.voice_rate)
            .field("image_gen_enabled", &self.image_gen_enabled)
            .field("image_gen_base_url", &self.image_gen_base_url)
            .field("image_gen_model", &self.image_gen_model)
            .field("image_gen_size", &self.image_gen_size)
            .field("group_admin_enabled", &self.group_admin_enabled)
            .field("forbidden_words", &self.forbidden_words)
            .field("group_punish_mode", &self.group_punish_mode)
            .field("mute_duration_secs", &self.mute_duration_secs)
            .field("mute_cooldown_secs", &self.mute_cooldown_secs)
            .field("quiet_enabled", &self.quiet_enabled)
            .field("quiet_start", &self.quiet_start)
            .field("quiet_end", &self.quiet_end)
            .field("sticker_catalog_enabled", &self.sticker_catalog_enabled)
            .field("sticker_autolabel_enabled", &self.sticker_autolabel_enabled)
            .field("sticker_catalog_probability", &self.sticker_catalog_probability)
            .field("sticker_label_retry_forever", &self.sticker_label_retry_forever)
            .field("llm_stream_enabled", &self.llm_stream_enabled)
            .field("chat_voice_probability", &self.chat_voice_probability)
            .field("tts_style_default", &self.tts_style_default)
            .field("bush_enabled", &self.bush_enabled)
            .field("bush_allowed_users", &self.bush_allowed_users)
            .field("order_tools_enabled", &self.order_tools_enabled)
            .finish()
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Config {{ app_id: {}, app_secret: <redacted len={}>, listen_addr: {}, data_dir: {}, llm_base_url: {}, llm_api_key: <redacted len={}>, llm_model: {}, owner_openid: {}, allow_groups: {}, allow_private: {}, master_enabled: {}, trial_mode: {}, sticker_collect_enabled: {}, memory_extract_enabled: {}, voice_enabled: {}, voice_voice: {}, voice_rate: {}, image_gen_enabled: {}, image_gen_base_url: {}, image_gen_model: {}, image_gen_size: {}, group_admin_enabled: {}, forbidden_words: <redacted len={}>, group_punish_mode: {}, mute_duration_secs: {}, mute_cooldown_secs: {}, quiet_enabled: {}, quiet_start: {}, quiet_end: {}, sticker_catalog_enabled: {}, sticker_autolabel_enabled: {}, sticker_catalog_probability: {}, sticker_label_retry_forever: {}, llm_stream_enabled: {}, chat_voice_probability: {}, tts_style_default: {}, bush_enabled: {}, bush_allowed_users: {}, order_tools_enabled: {} }}",
            self.app_id,
            self.app_secret.len(),
            self.listen_addr,
            self.data_dir,
            self.llm_base_url,
            self.llm_api_key.len(),
            self.llm_model,
            self.owner_openid,
            self.allow_groups,
            self.allow_private,
            self.master_enabled,
            self.trial_mode,
            self.sticker_collect_enabled,
            self.memory_extract_enabled,
            self.voice_enabled,
            self.voice_voice,
            self.voice_rate,
            self.image_gen_enabled,
            self.image_gen_base_url,
            self.image_gen_model,
            self.image_gen_size,
            self.group_admin_enabled,
            self.forbidden_words.len(),
            self.group_punish_mode,
            self.mute_duration_secs,
            self.mute_cooldown_secs,
            self.quiet_enabled,
            self.quiet_start,
            self.quiet_end,
            self.sticker_catalog_enabled,
            self.sticker_autolabel_enabled,
            self.sticker_catalog_probability,
            self.sticker_label_retry_forever,
            self.llm_stream_enabled,
            self.chat_voice_probability,
            self.tts_style_default,
            self.bush_enabled,
            self.bush_allowed_users,
            self.order_tools_enabled
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试用 env 基线（全默认值；供 effective 层测试复用）。
    fn default_env_cfg() -> Config {
        Config {
            app_id: "id".into(),
            app_secret: "sec".into(),
            listen_addr: String::new(),
            data_dir: "./data".into(),
            llm_base_url: String::new(),
            llm_api_key: "key".into(),
            llm_model: String::new(),
            owner_openid: String::new(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: false,
            trial_mode: true,
            memory_extract_enabled: true,
            sticker_collect_enabled: true,
            voice_enabled: true,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: true,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "06:00".into(),
            sticker_catalog_enabled: true,
            sticker_autolabel_enabled: false,
            sticker_catalog_probability: 100,
            sticker_label_retry_forever: false,
            llm_stream_enabled: false,
            chat_voice_probability: 0,
            tts_style_default: String::new(),
            bush_enabled: false,
            bush_allowed_users: String::new(),
            order_tools_enabled: false,
        }
    }

    #[test]
    fn debug_redacts_secrets() {
        let cfg = Config {
            app_id: "123".into(),
            app_secret: "super-secret-value".into(),
            listen_addr: "127.0.0.1:1".into(),
            data_dir: "./data".into(),
            llm_base_url: "http://x".into(),
            llm_api_key: "sk-abc123".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: false,
            trial_mode: true,
            memory_extract_enabled: true,
            sticker_collect_enabled: true,
            voice_enabled: true,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: true,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "06:00".into(),
            sticker_catalog_enabled: true,
            sticker_autolabel_enabled: false,
            sticker_catalog_probability: 100,
            sticker_label_retry_forever: false,
            llm_stream_enabled: false,
            chat_voice_probability: 0,
            tts_style_default: String::new(),
            bush_enabled: false,
            bush_allowed_users: String::new(),
            order_tools_enabled: false,
        };
        let s = format!("{cfg:?}");
        assert!(!s.contains("super-secret-value"), "debug 不应含明文 secret: {s}");
        assert!(!s.contains("sk-abc123"), "debug 不应含明文 llm key: {s}");
        assert!(s.contains("<redacted len=18>"));
        assert!(s.contains("<redacted len=9>"));
        let s2 = cfg.to_string(); // Display（脱敏格式串）；to_string 等价且避免 useless_format lint
        assert!(!s2.contains("super-secret-value") && !s2.contains("sk-abc123"));
    }

    #[test]
    fn has_credentials_and_llm() {
        let mk = |sec: &str, key: &str| Config {
            app_id: "id".into(),
            app_secret: sec.into(),
            listen_addr: String::new(),
            data_dir: String::new(),
            llm_base_url: String::new(),
            llm_api_key: key.into(),
            llm_model: String::new(),
            owner_openid: String::new(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: false,
            trial_mode: true,
            memory_extract_enabled: true,
            sticker_collect_enabled: true,
            voice_enabled: true,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: true,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "06:00".into(),
            sticker_catalog_enabled: true,
            sticker_autolabel_enabled: false,
            sticker_catalog_probability: 100,
            sticker_label_retry_forever: false,
            llm_stream_enabled: false,
            chat_voice_probability: 0,
            tts_style_default: String::new(),
            bush_enabled: false,
            bush_allowed_users: String::new(),
            order_tools_enabled: false,
        };
        assert!(!mk("", "k").has_credentials());
        assert!(mk("s", "k").has_credentials());
        assert!(!mk("s", "").has_llm());
        assert!(mk("s", "k").has_llm());
    }

    #[test]
    fn effective_prefers_repo_over_env() {
        // repo 有 → 覆盖 env；repo 无 → 回退 env/默认
        let dir = std::env::temp_dir().join(format!("yuwo-eff-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let env = Config {
            app_id: "env-app".into(),
            app_secret: "env-sec".into(),
            listen_addr: "127.0.0.1:1".into(),
            data_dir: "./data".into(),
            llm_base_url: "http://env-llm".into(),
            llm_api_key: "env-key".into(),
            llm_model: "env-model".into(),
            owner_openid: String::new(),
            allow_groups: "G1".into(),
            allow_private: String::new(),
            master_enabled: false,
            trial_mode: true,
            memory_extract_enabled: true,
            sticker_collect_enabled: true,
            voice_enabled: true,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: true,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "06:00".into(),
            sticker_catalog_enabled: true,
            sticker_autolabel_enabled: false,
            sticker_catalog_probability: 100,
            sticker_label_retry_forever: false,
            llm_stream_enabled: false,
            chat_voice_probability: 0,
            tts_style_default: String::new(),
            bush_enabled: false,
            bush_allowed_users: String::new(),
            order_tools_enabled: false,
        };
        // repo 为空：全部回退 env
        let c = Config::effective(&repo, &env);
        assert_eq!(c.app_id, "env-app");
        assert_eq!(c.llm_model, "env-model");
        assert_eq!(c.allow_groups, "G1");
        assert!(!c.master_enabled);
        assert!(c.trial_mode);
        // repo 写入 owner/llm_model/master_enabled → 覆盖 env
        repo.set("owner_openid", "OWNER1").unwrap();
        repo.set("llm_model", "repo-model").unwrap();
        repo.set("master_enabled", "true").unwrap();
        repo.set("trial_mode", "false").unwrap();
        let c = Config::effective(&repo, &env);
        assert_eq!(c.owner_openid, "OWNER1");
        assert_eq!(c.llm_model, "repo-model");
        assert!(c.master_enabled);
        assert!(!c.trial_mode);
        // app_secret：repo 未写 → 回退 env
        assert_eq!(c.app_secret, "env-sec");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parse_set_trims_and_filters() {
        let set = Config::parse_set(" a , b ,, c,");
        assert_eq!(set, HashSet::from(["a".into(), "b".into(), "c".into()]));
        assert!(Config::parse_set("").is_empty());
    }

    #[test]
    fn effective_sticker_v_three_fields() {
        // GATE-V6：三字段全链——repo 空回退默认、概率 clamp 0..=100、非数字回退 100、布尔仅认 true/false
        let dir = std::env::temp_dir().join(format!("yuwo-eff-v3-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let env = Config {
            app_id: "id".into(),
            app_secret: "sec".into(),
            listen_addr: String::new(),
            data_dir: "./data".into(),
            llm_base_url: String::new(),
            llm_api_key: "key".into(),
            llm_model: String::new(),
            owner_openid: String::new(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: false,
            trial_mode: true,
            memory_extract_enabled: true,
            sticker_collect_enabled: true,
            voice_enabled: true,
            voice_voice: "zh-CN-XiaoxiaoNeural".into(),
            voice_rate: "+0%".into(),
            image_gen_enabled: true,
            image_gen_base_url: String::new(),
            image_gen_model: String::new(),
            image_gen_size: "1024x1024".into(),
            group_admin_enabled: true,
            forbidden_words: String::new(),
            group_punish_mode: "remind".into(),
            mute_duration_secs: 600,
            mute_cooldown_secs: 300,
            quiet_enabled: false,
            quiet_start: "23:00".into(),
            quiet_end: "06:00".into(),
            sticker_catalog_enabled: true,
            sticker_autolabel_enabled: false,
            sticker_catalog_probability: 100,
            sticker_label_retry_forever: false,
            llm_stream_enabled: false,
            chat_voice_probability: 0,
            tts_style_default: String::new(),
            bush_enabled: false,
            bush_allowed_users: String::new(),
            order_tools_enabled: false,
        };
        // repo 未写 → 默认（autolabel/retry_forever 默认 false；probability 默认 100）
        let c = Config::effective(&repo, &env);
        assert!(!c.sticker_autolabel_enabled);
        assert_eq!(c.sticker_catalog_probability, 100);
        assert!(!c.sticker_label_retry_forever);
        // 布尔 repo 覆盖
        repo.set("sticker_autolabel_enabled", "true").unwrap();
        repo.set("sticker_label_retry_forever", "true").unwrap();
        let c = Config::effective(&repo, &env);
        assert!(c.sticker_autolabel_enabled);
        assert!(c.sticker_label_retry_forever);
        // 垃圾值 → 回退 false（不炸）
        repo.set("sticker_autolabel_enabled", "yes").unwrap();
        assert!(!Config::effective(&repo, &env).sticker_autolabel_enabled);
        repo.set("sticker_autolabel_enabled", "false").unwrap();
        // 概率：合法/越界 clamp/非数字回退
        repo.set("sticker_catalog_probability", "42").unwrap();
        assert_eq!(Config::effective(&repo, &env).sticker_catalog_probability, 42);
        repo.set("sticker_catalog_probability", "150").unwrap();
        assert_eq!(Config::effective(&repo, &env).sticker_catalog_probability, 100, "上越界 clamp 100");
        repo.set("sticker_catalog_probability", "-5").unwrap();
        assert_eq!(Config::effective(&repo, &env).sticker_catalog_probability, 0, "下越界 clamp 0");
        repo.set("sticker_catalog_probability", "abc").unwrap();
        assert_eq!(Config::effective(&repo, &env).sticker_catalog_probability, 100, "非数字回退 100");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn effective_chat_voice_probability_clamp() {
        // RES 轮（X-c1 收尾）：chat_voice_probability effective 层独立 clamp 0..=100、非数字回退 0
        let dir = std::env::temp_dir().join(format!("yuwo-eff-cvp-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let repo = crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let env = default_env_cfg();
        // repo 未写 → 回退 env（0）
        assert_eq!(Config::effective(&repo, &env).chat_voice_probability, 0);
        // 合法值
        repo.set("chat_voice_probability", "42").unwrap();
        assert_eq!(Config::effective(&repo, &env).chat_voice_probability, 42);
        // 上越界 clamp 100
        repo.set("chat_voice_probability", "150").unwrap();
        assert_eq!(Config::effective(&repo, &env).chat_voice_probability, 100, "上越界 clamp 100");
        // 下越界 clamp 0
        repo.set("chat_voice_probability", "-5").unwrap();
        assert_eq!(Config::effective(&repo, &env).chat_voice_probability, 0, "下越界 clamp 0");
        // 非数字回退 0
        repo.set("chat_voice_probability", "abc").unwrap();
        assert_eq!(Config::effective(&repo, &env).chat_voice_probability, 0, "非数字回退 0");
        std::fs::remove_dir_all(&dir).ok();
    }
}
