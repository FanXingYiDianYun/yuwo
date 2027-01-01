//! 运行时共享状态（AppState）：配置热生效 + 访问日志 + 各管理器句柄。

use crate::chat::access::AccessPolicy;
use crate::chat::chatlog::ChatlogWriter;
use crate::chat::llm::LlmClient;
use crate::chat::memory::MemoryService;
use crate::chat::mood::MOOD_BASELINE as MOOD_BASE;
use crate::chat::reply_window::WindowStore;
use crate::chat::session::SessionManager;
use crate::gateway::StatsHandle;
use crate::policies::PolicyStore;
use crate::modules::ModuleRegistry;
use crate::api::RestClient;
use crate::stickers::Collector;
use crate::store::ConfigRepo;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock, Semaphore};

/// 访问日志条目（权限闸每条消息记录）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct AccessLogEntry {
    pub t: String,
    pub decision: String,
    pub chat_id: String,
    pub sender: String,
    pub reason: String,
}

const ACCESS_LOG_CAP: usize = 50;

/// 全局共享状态。
pub struct AppState {
    /// 生效配置（面板保存后热更新）
    pub cfg: RwLock<crate::config::Config>,
    /// 权限策略（随 cfg 热更新）
    pub access: RwLock<AccessPolicy>,
    /// LLM 客户端（None = 未配置）
    pub llm: RwLock<Option<Arc<LlmClient>>>,
    /// 总开关（false = 不回复任何消息）
    pub master: AtomicBool,
    /// 试运行（true = 不实际发送）
    pub trial: AtomicBool,
    /// 凭据已变更，需重启生效
    pub needs_restart: AtomicBool,
    pub stats: StatsHandle,
    pub sessions: Arc<SessionManager>,
    pub windows: Arc<WindowStore>,
    /// 访问日志（新在前，上限 50）
    pub access_log: Mutex<VecDeque<AccessLogEntry>>,
    pub chatlog: Arc<ChatlogWriter>,
    pub rest: Arc<RestClient>,
    pub store: Arc<ConfigRepo>,
    pub policies: Arc<PolicyStore>,
    pub modules: Arc<ModuleRegistry>,
    pub stickers: Arc<Collector>,
    pub memory: Arc<MemoryService>,
    /// 语音合成服务
    pub voice: Arc<crate::chat::tts::TtsService>,
    /// B站只读客户端
    pub bili: Arc<crate::bilibili::BiliClient>,
    /// 生图服务
    pub imagegen: Arc<crate::chat::imagegen::ImageGenService>,
    /// AA 轮：LLM 并发信号量（主对话/后台提取/做梦整理共享；容量 LLM_CONCURRENCY）
    pub llm_permits: Arc<Semaphore>,
    /// RES 轮：做梦单飞锁（同一时刻至多一轮整理；入口 try_lock 失败即跳过）
    pub dream_gate: Arc<Mutex<()>>,
    /// UI-1 轮：调试对话台单飞忙旗标（同一时刻至多一条调试管线，防多标签页并发烧 token）。
    /// AtomicBool（swap 置位 = 占用；spawn 任务结束时 Release 复位）——等价 dream_gate 单飞语义，
    /// 且无跨 await 持有 MutexGuard 的借用作用域陷阱（guard 借自 handler 栈变量无法随任务移动）。
    pub debug_busy: std::sync::atomic::AtomicBool,
    /// UI3p B4：文案一键生成单飞忙旗标（同一时刻至多一条生成管线，防多标签页并发烧 token）。
    pub texts_gen_busy: std::sync::atomic::AtomicBool,
    /// UI-1 轮：进程启动时刻（/api/metrics uptime）
    pub started_at: std::time::Instant,
    /// UI-1 轮：启动时解析的日志目录（kv log_dir 或默认 data_dir/logs；/api/logs* 端点据此读取）
    pub log_dir: std::path::PathBuf,
    /// UI3n B3：sudo 完全授权模式（内存标志 + 零化密码槽；每次重启默认关闭）
    pub sudo: Arc<crate::sudo::SudoState>,
    /// UI3o B2：人格多实例 base 目录（env YUWO_DATA_DIR；/api/personas* 端点据此操作 personas/）。
    /// 注意：cfg.data_dir 已被 main 覆写为激活人格根（personas/<id>），本字段保留 env 层 base。
    /// 测试构造 = 空串（面板人格端点仅在 main 启动路径使用）。
    pub persona_base: String,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cfg: crate::config::Config,
        stats: StatsHandle,
        sessions: Arc<SessionManager>,
        windows: Arc<WindowStore>,
        chatlog: Arc<ChatlogWriter>,
        rest: Arc<RestClient>,
        store: Arc<ConfigRepo>,
        policies: Arc<PolicyStore>,
        modules: Arc<ModuleRegistry>,
        stickers: Arc<Collector>,
        memory: Arc<MemoryService>,
        voice: Arc<crate::chat::tts::TtsService>,
        bili: Arc<crate::bilibili::BiliClient>,
        imagegen: Arc<crate::chat::imagegen::ImageGenService>,
    ) -> Self {
        let access = AccessPolicy {
            owner_openid: if cfg.owner_openid.is_empty() { None } else { Some(cfg.owner_openid.clone()) },
            allow_groups: cfg.allow_groups_set(),
            allow_private: cfg.allow_private_set(),
        };
        let llm = if cfg.has_llm() {
            Some(Arc::new(LlmClient::new(&cfg.llm_base_url, &cfg.llm_api_key, &cfg.llm_model)))
        } else {
            None
        };
        Self {
            cfg: RwLock::new(cfg.clone()),
            access: RwLock::new(access),
            llm: RwLock::new(llm),
            master: AtomicBool::new(cfg.master_enabled),
            trial: AtomicBool::new(cfg.trial_mode),
            needs_restart: AtomicBool::new(false),
            stats,
            sessions,
            windows,
            access_log: Mutex::new(VecDeque::new()),
            chatlog,
            rest,
            store,
            policies,
            modules,
            stickers,
            memory,
            voice,
            bili,
            imagegen,
            llm_permits: Arc::new(Semaphore::new(crate::chat::hub::LLM_CONCURRENCY)),
            dream_gate: Arc::new(Mutex::new(())),
            debug_busy: std::sync::atomic::AtomicBool::new(false),
            texts_gen_busy: std::sync::atomic::AtomicBool::new(false),
            started_at: std::time::Instant::now(),
            // 默认值（kv log_dir 未设 = data_dir/logs）；main.rs 启动时按 resolve_log_dir 现值覆写
            log_dir: std::path::Path::new(&cfg.data_dir).join("logs"),
            // UI3n B3：sudo 槽每次进程启动全新（重启默认关闭；不读 kv 恢复开关）
            sudo: Arc::new(crate::sudo::SudoState::new()),
            // UI3o B2：main.rs 启动时按 env 层 YUWO_DATA_DIR 覆写（测试构造保持空）
            persona_base: String::new(),
        }
    }

    /// 当前心情（M1：读取侧结算，只读不写回；无记录 → baseline）。
    /// hub 注入与面板读取共用此结算逻辑，保证两处一致。
    pub async fn get_mood(&self) -> (f32, f32) {
        let (v, e, at) = self.store.get_mood();
        if at == 0 {
            return (MOOD_BASE.0, MOOD_BASE.1);
        }
        let elapsed_hours = (crate::chat::memory::now_secs() - at).max(0) as f32 / 3600.0;
        crate::chat::mood::settle_mood(v, e, elapsed_hours)
    }

    /// M1/M2：面板共用视图——结算值 + 滞回标签（prev_label 取存储标签做滞回记忆，读取侧不写回）。
    pub async fn mood_view(&self) -> (f32, f32, &'static str) {
        let (v, e) = self.get_mood().await;
        let prev = self.store.get_mood_label();
        let descriptor = crate::chat::mood::mood_descriptor(v, e, prev.as_deref());
        (v, e, descriptor)
    }

    /// 是否存在心情记录。
    pub async fn has_mood_record(&self) -> bool {
        self.store.get_mood().2 != 0
    }

    /// 总开关是否开启。
    pub fn master_enabled(&self) -> bool {
        self.master.load(Ordering::SeqCst)
    }

    /// 数据目录（备份/文件型存储锚点；配置热更新可能覆盖，每次现读）。
    pub async fn data_dir(&self) -> String {
        self.cfg.read().await.data_dir.clone()
    }

    /// 是否试运行。
    pub fn trial_enabled(&self) -> bool {
        self.trial.load(Ordering::SeqCst)
    }

    /// 凭据是否待重启生效。
    pub fn needs_restart(&self) -> bool {
        self.needs_restart.load(Ordering::SeqCst)
    }

    /// 追加访问日志（新在前，超 50 淘汰最旧）。
    pub async fn push_access_log(&self, entry: AccessLogEntry) {
        let mut log = self.access_log.lock().await;
        log.push_front(entry);
        while log.len() > ACCESS_LOG_CAP {
            log.pop_back();
        }
    }

    /// 访问日志快照（新在前）。
    pub async fn access_log_snapshot(&self) -> Vec<AccessLogEntry> {
        self.access_log.lock().await.iter().cloned().collect()
    }

    /// 面板保存配置后的热更新：重算 access/llm/master/trial；凭据变更置 needs_restart。
    pub async fn apply_config(&self, cfg: crate::config::Config, prev: &crate::config::Config) {
        let credentials_changed = cfg.app_id != prev.app_id || cfg.app_secret != prev.app_secret;
        let access = AccessPolicy {
            owner_openid: if cfg.owner_openid.is_empty() { None } else { Some(cfg.owner_openid.clone()) },
            allow_groups: cfg.allow_groups_set(),
            allow_private: cfg.allow_private_set(),
        };
        *self.access.write().await = access;
        let llm = if cfg.has_llm() {
            Some(Arc::new(LlmClient::new(&cfg.llm_base_url, &cfg.llm_api_key, &cfg.llm_model)))
        } else {
            None
        };
        *self.llm.write().await = llm;
        self.master.store(cfg.master_enabled, Ordering::SeqCst);
        self.trial.store(cfg.trial_mode, Ordering::SeqCst);
        if credentials_changed {
            self.needs_restart.store(true, Ordering::SeqCst);
        }
        *self.cfg.write().await = cfg;
    }

    /// UI-3k §1：运行时 LLM 路线重载（单一来源；put_bindings / save_providers 成功后共用）。
    /// base：LLM 直连字段（llm_base_url/key/model）与其余非绑定字段取 base；
    /// 绑定按 store 现值重算（apply_llm_binding：providers.binding.llm/llm_model 命中供应商 →
    /// 覆盖 base/key/model；绑定空/供应商不存在 → 保持 base 直连——与 main.rs 启动语义同一来源）。
    /// 重建 state.llm + 重算 access + 写回 cfg（经 apply_config；prev 仅供凭据热重启旗标作底）。
    /// image/vision/tts 路线为每次调用现读 store（binding 是唯一真相），不经此重载。
    /// 无跨 await 持锁：base/prev 均由调用方克隆传入（guard 不跨 .await 内联——本环境并发红线）。
    pub async fn reload_routes(&self, base: &crate::config::Config, prev: &crate::config::Config) {
        let mut next = base.clone();
        crate::chat::imagegen::apply_llm_binding(&mut next, &self.store);
        self.apply_config(next, prev).await;
    }
}
