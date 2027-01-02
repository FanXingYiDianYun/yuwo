//! 管线编排：gateway 事件 → 权限闸 → 会话 → LLM → 拆条 → 被动回复 → chatlog。

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use crate::api::message::{send_c2c, send_group, SendMessageBody};
use crate::chat::access::Decision;
use crate::chat::llm::{ChatTurn, LlmClient, LlmError};
use crate::chat::reply::parse_reply;
use crate::chat::memory::{build_system, mood_line};
use crate::chat::session::{ChatId, ChatMessage, Role};
use crate::chat::tools::{PendingMedia, ToolRequest};
use crate::gateway::events::DispatchEvent;
use crate::modules::{CommandAction, ModuleRegistry};
use crate::state::{AccessLogEntry, AppState};

/// 全局 LLM 并发上限（主对话 / 后台记忆提取 / 做梦整理共享同一信号量；AA 轮提入 AppState）。
pub const LLM_CONCURRENCY: usize = 4;

/// /sing 念唱最大语音条数（被动窗口每事件 5 条，留 1 条余量给降级提示；红线不突破）。
pub(crate) const SING_MAX_LINES: usize = 4;

pub struct Hub {
    state: Arc<AppState>,
    modules: Arc<ModuleRegistry>,
}

impl Hub {
    pub fn new(state: Arc<AppState>, modules: Arc<ModuleRegistry>) -> Self {
        Self { state, modules }
    }

    /// 主循环：消费 gateway 广播事件。
    pub async fn run(self, mut rx: broadcast::Receiver<DispatchEvent>) {
        loop {
            match rx.recv().await {
                Ok(ev) => self.handle(ev).await,
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("hub 落后 {n} 个事件，跳过（继续）");
                }
                Err(broadcast::error::RecvError::Closed) => {
                    tracing::info!("事件通道关闭，hub 退出");
                    return;
                }
            }
        }
    }

    async fn handle(&self, ev: DispatchEvent) {
        tracing::debug!(
            "hub 收到事件: {} attachments={}",
            ev.event_name(),
            match &ev {
                DispatchEvent::GroupAtMessage(m) => m.attachments.len(),
                DispatchEvent::C2cMessage(m) => m.attachments.len(),
                DispatchEvent::Other { .. } => 0,
            }
        );
        // 表情收集附件（match 消耗 ev 前先取）
        let ev_attachments: Vec<crate::gateway::events::MessageAttachment> = match &ev {
            DispatchEvent::GroupAtMessage(m) => m.attachments.clone(),
            DispatchEvent::C2cMessage(m) => m.attachments.clone(),
            DispatchEvent::Other { .. } => Vec::new(),
        };
        // UI-3e C1 自动规则：群事件取 author.member_nickname（match 消耗 ev 前先取）
        let group_nickname: Option<String> = match &ev {
            DispatchEvent::GroupAtMessage(m) => m.author.member_nickname.clone(),
            _ => None,
        };
        let (chat, sender_openid, msg_id, text) = match ev {
            DispatchEvent::GroupAtMessage(m) => (
                ChatId::Group(m.group_openid.clone()),
                m.author.member_openid.clone().unwrap_or_default(),
                m.id.clone(),
                m.content.clone(),
            ),
            DispatchEvent::C2cMessage(m) => (
                ChatId::C2c(m.author.user_openid.clone().unwrap_or_default()),
                m.author.user_openid.clone().unwrap_or_default(),
                m.id.clone(),
                m.content.clone(),
            ),
            DispatchEvent::Other { event, .. } => {
                tracing::debug!("hub 跳过非消息事件: {event}");
                return;
            }
        };
        // 语音消息（content 为空）：取官方 ASR 转写文本作为消息内容，进入正常对话流程
        let text = if text.trim().is_empty() {
            ev_attachments
                .iter()
                .find_map(|a| a.asr_refer_text.as_deref())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .unwrap_or(text)
        } else {
            text
        };
        // 2) 权限闸（先于总开关：绑定流程需要 deny 日志里的完整 openid）
        let access = self.state.access.read().await.clone();
        let decision = access.decide(&chat, &sender_openid);
        // 访问日志（Allow/Deny 都记；绑定流程需要完整 openid）
        self.state.push_access_log(AccessLogEntry {
            t: chrono::Local::now().to_rfc3339(),
            decision: match &decision {
                Decision::Allow => "allow".to_string(),
                Decision::Deny(_) => "deny".to_string(),
            },
            chat_id: chat.to_string(),
            sender: sender_openid.clone(),
            reason: match &decision {
                Decision::Allow => String::new(),
                Decision::Deny(r) => (*r).to_string(),
            },
        }).await;
        if let Decision::Deny(reason) = decision {
            // 绑定流程需要完整 openid：这里允许完整打印
            tracing::info!("access deny: chat_id={chat} sender={sender_openid} reason={reason}");
            return;
        }

        // UI-3e C1 自动规则（4.3）：群事件带 nickname → 写 source=auto（manual 存在则不覆盖）。
        if let Some(nick) = group_nickname.filter(|s| !s.trim().is_empty()) {
            let cid = chat.to_string();
            match self.state.store.record_group_alias(&cid, &nick) {
                Ok(true) => tracing::debug!("别名自动更新: {cid} <- {nick}"),
                Ok(false) => {}
                Err(e) => tracing::warn!("别名自动写入失败: {e}"),
            }
        }

        // 1.5) 总开关：关闭时跳过（不 chatlog、不记历史；访问日志已记，绑定流程可用）
        if !self.state.master_enabled() {
            tracing::debug!("总开关关闭，跳过");
            return;
        }

        // 1.6) 群聊安静时段（对外静默，移植 1.3.0）：仅主人可唤醒。
        // 非主人群消息在收集之前即被静默（不回复/不收集/不触发关键词与违禁词处置）。
        {
            let cfg = self.state.cfg.read().await.clone();
            let is_group = matches!(chat, ChatId::Group(_));
            let in_window = crate::chat::quiet::quiet_active(
                &cfg.quiet_start,
                &cfg.quiet_end,
                crate::chat::quiet::now_local_minutes(),
            );
            if is_group && cfg.quiet_enabled && in_window && sender_openid != cfg.owner_openid {
                tracing::info!("安静时段：群内非主人消息静默 chat_id={chat} sender={sender_openid}");
                self.state
                    .push_access_log(AccessLogEntry {
                        t: chrono::Local::now().to_rfc3339(),
                        decision: "deny".to_string(),
                        chat_id: chat.to_string(),
                        sender: sender_openid.clone(),
                        reason: "安静时段（仅主人可唤醒）".to_string(),
                    })
                    .await;
                return;
            }
        }

        // 2.5) 表情收集：仅在权限闸与总开关之后执行——未授权用户与停机状态的图片一律不收集。
        // 置于空文本检查之前以覆盖纯图片消息。
        if self.state.cfg.read().await.sticker_collect_enabled {
            self.state.stickers.collect(&chat.to_string(), &sender_openid, &ev_attachments);
        }

        // 2.6) 空文本检查：纯文本流程维持不回复；纯图片消息（content 空）已在上面收集步骤处理。
        if text.trim().is_empty() {
            return;
        }

        // 3) 用户侧 chatlog
        self.state.chatlog.record(&chat.to_string(), &sender_openid, "user", &text).await;

        // 4) 模块旁路通知（on_message；错误仅 warn）
        let ctx = crate::modules::MsgCtx {
            chat_id: chat.to_string(),
            sender: sender_openid.clone(),
            text: text.clone(),
        };
        self.modules.notify_message(&ctx).await;

        // 4.5) 新事件开窗
        self.state.windows.record(&chat, &msg_id).await;

        // 5) 会话：追加用户消息
        let session = self.state.sessions.get_or_create(&chat).await;
        session.push_history(ChatMessage { role: Role::User, content: text.clone() }).await;

        // 6) 同会话串行 + 全局 LLM 并发上限
        let _turn = session.turn_lock().await;

        // 6.5) 命令短路：命中则直接发送回复（不走 LLM）。
        // F-G2 留痕：命令是元操作，回复记 chatlog（assistant 行）但【不入会话历史】（避免污染 LLM 上下文）。
        // 试运行：不真实发送，chatlog 照记（trial=true）。
        if let Some(action) = self.modules.handle_command(&ctx).await {
            let log_line = self.execute_action(&chat, &action).await;
            let trial = self.state.trial_enabled();
            self.state.chatlog.record_trial(&chat.to_string(), "yuwo", "assistant", &log_line, trial).await;
            return;
        }

        // 6.55) 违禁词检测与处置（群管 v1；主人豁免/冷却/官方普通成员限制三层防误禁）。
        if self.handle_forbidden(&chat, &sender_openid, &text).await {
            return; // 处罚即本次回复，不走关键词/B站/LLM
        }

        // 6.56) 关键词规则回应（owner 面板配置的显式规则面；id 升序第一个命中生效）。
        if self.handle_keyword_rules(&chat, &text).await {
            return;
        }

        // 6.565) UI3n B3 §9.4：owner QQ 停用口令——sudo 提权开启时 owner 发固定口令立即停用
        // （与面板「停用」按钮双通道；停用=内存关 + 清槽，kv 密文保留）。
        if self.handle_sudo_disable_phrase(&chat, &sender_openid, &text).await {
            return;
        }

        // 6.6) 链接自动解析（内置模块专属；触发面白名单见 docs/policies.md）
        // BI 轮：调用点读 store kv 现值注入可选 Cookie（binding-is-truth；未配置 → with_cookie(None) 零漂移）
        // 凭据 kv 由 web 端 set_raw 无前缀写入，此处必须 get_raw 对称读取（get 带 cfg. 前缀将读不到）。
        let bili_cookie = self.state.store.get_raw("bili_cookie");
        let bili_client = self.state.bili.with_cookie(bili_cookie.as_deref());
        if let Some(action) = self.modules.handle_auto(&bili_client, &ctx).await {
            self.execute_action_log(&chat, &action).await;
            let trial = self.state.trial_enabled();
            self.state.chatlog.record_trial(&chat.to_string(), "yuwo", "assistant", "[bilibili]", trial).await;
            // UI3q B5（§11.1 方案 A）：视频链接分享 → 限额内自动点赞/评论（fire-and-forget，不阻塞信息卡）。
            // 开关缺省关闭 → maybe_act 内部只读 kv 即返回（零触网/零 LLM，零漂移）；试运行（trial）跳过——
            // 写操作是 B 站外部副作用，与「试运行不实际发送」语义一致。风控 412/-352/-101 自动停写（§11.4）。
            if !trial {
                let state = std::sync::Arc::clone(&self.state);
                let client = bili_client.clone();
                let text = ctx.text.clone();
                let chat_id = chat.to_string();
                tokio::spawn(async move {
                    let now = crate::chat::memory::now_secs();
                    let o = crate::bili_write::maybe_act(&state, &client, &text, &chat_id, now).await;
                    match o.status {
                        crate::bili_write::WriteStatus::Executed => {
                            tracing::info!("B5 写操作：{action}（chat={chat_id}）", action = o.action);
                        }
                        crate::bili_write::WriteStatus::Skipped => {
                            if o.action != "none" {
                                tracing::debug!("B5 写操作跳过：{action}（{reason}）", action = o.action, reason = o.reason);
                            }
                        }
                    }
                });
            }
            return;
        }
        let llm = match &*self.state.llm.read().await {
            Some(l) => l.clone(),
            None => {
                tracing::warn!("LLM 未配置，忽略该消息（不回复）");
                return;
            }
        };
        let _permit = self.state.llm_permits.acquire().await;

        // 7) 组装 messages（UI-1 轮：提取为 build_main_messages 同源函数——主路径与调试对话台共用，
        // 严禁第二实现；函数体与原内联代码逐段等价，零漂移）
        let recent = session.recent(12).await;
        let (messages, tool_active, catalog) =
            crate::chat::hub::build_main_messages(&self.state, &self.modules, &chat, &sender_openid, &ctx, &recent).await;
        let is_group_chat = matches!(chat, ChatId::Group(_));

        // 12) LLM 调用与发送（X 轮三态：语音气泡优先 → W 轮流式 → 既有非流式；
        //     trial 下既不语音也不流式，走既有非流式零漂移）
        let trial = self.state.trial_enabled();
        let stream_on = self.state.cfg.read().await.llm_stream_enabled;
        // X 轮：语音气泡掷签（LLM 调用前；与 catalog_roll 同型；0 恒假=零漂移生命线）
        let voice_mode = {
            let c = self.state.cfg.read().await;
            !trial && c.voice_enabled && chat_voice_roll(c.chat_voice_probability, now_entropy())
        };
        let (marker_num, reply_full, sent_count, voice_sent, tool_sent) = if voice_mode {
            // ===== X 轮：语音气泡（整条回复合成一条语音；失败降级文字；见 handle_voice_reply）=====
            // voice 指令行追加 system 末尾（引导 LLM 首行输出语气标记）
            let mut voice_messages = messages.clone();
            if let Some(sys) = voice_messages.first_mut() {
                sys.content.push_str("\n\n本轮以语音条回复：第一行只写 [[语气:中文短语]]（如 [[语气:轻快，带点小得意]]），换行后写你要说的话——口语化、短句，像发语音一样自然；不要用 ||| 分条，不要写表情标记。");
            }
            let (n, full, sent, voice_ok) = self.handle_voice_reply(&chat, &llm, &voice_messages).await;
            (n, full, sent, voice_ok, false)
        } else if tool_active {
            // ===== Y 轮：工具两段式（trial 时零执行零发送；非 trial 执行 + phase2 回注 + 文字后发媒体）=====
            let (n, full, sent, t) =
                self.handle_tool_two_phase(&chat, &llm, &messages, &sender_openid, trial, is_group_chat)
                    .await;
            (n, full, sent, false, t)
        } else if trial || !stream_on {
            // ===== 既有非流式路径（W 轮起逐字保留为关闭分支；H-G1 清洗先于拆条红线在此路径不变）=====
            // UI-1 轮：Token 记账（caller=main；complete_with_usage 与 complete 同源实现，零漂移）
            let reply_text = match llm.complete_with_usage(&messages).await {
                Ok((t, usage)) => {
                    note_usage(&self.state.store, &chat.to_string(), "main", llm.model(), usage, crate::chat::memory::now_secs());
                    t
                }
                Err(e) => {
                    match &e {
                        LlmError::NotConfigured => tracing::warn!("LLM 未配置，不回复"),
                        other => tracing::warn!("LLM 调用失败: {other}"),
                    }
                    return; // user 消息已留 history，允许连续两条 user
                }
            };
            // Y 轮：剥离全部工具标记（防幻觉泄漏；对无标记回复零操作，保既有零漂移锚）
            let reply_text = crate::chat::tools::strip_all_tool_markers(&reply_text);
            // 8.5) 出站清洗（泄漏防护 + 自定义规则），先于拆条一次性执行
            let cfg_view = self.state.cfg.read().await.clone();
            let secrets = [cfg_view.app_secret.as_str(), cfg_view.llm_api_key.as_str()];
            let cleaned = self.state.policies.read_cleaning().apply(&reply_text, &secrets);
            // T) 表情标记解析（清洗之后、拆条之前）：取第一个 N，剥离全部标记（无目录时防泄漏）
            let (marker_num, marker_stripped) = extract_sticker_marker(&cleaned);
            // 9) 拆条 → 逐条被动回复（试运行：只记录不发送；发送统一走 send_reply）
            let bubbles = parse_reply(&marker_stripped);
            if trial {
                tracing::info!("[试运行] 拦截 {} 条气泡", bubbles.len());
            }
            let sent_count = if trial { 0 } else { self.send_reply(&chat, &bubbles).await };
            (marker_num, marker_stripped, sent_count, false, false)
        } else {
            // ===== W 轮：SSE 流式早发（首气泡随分条完成即时送达；失败回落边界见方法注释）=====
            let (n, full, sent) = self.stream_early_send(&chat, &llm, &messages).await;
            (n, full, sent, false, false)
        };

        // T) 表情发送：第 N 项目录表情（与文字共用窗口预算；trial 跳过；窗口不足跳过表情不报错）
        let mut sticker_sent = false;
        if !trial
            && let Some(n) = marker_num
            && n >= 1
            && n <= catalog.len() as u32
            && sent_count < 5
        {
            let hash = catalog[(n - 1) as usize].0.clone();
            if let Some(meta) = self.state.store.sticker_get(&hash) {
                let data_dir = self.state.cfg.read().await.data_dir.clone();
                let file_name = format!("{}.{}", meta.content_hash, meta.ext);
                let path = std::path::Path::new(&data_dir).join("stickers").join(&file_name);
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        if let Some((msg_id, seq)) = self.state.windows.acquire(&chat).await {
                            match crate::api::media::upload_media(&self.state.rest, &chat, 1, &bytes, &file_name).await
                                {
                                Ok(file_info) => match crate::api::media::send_media(&self.state.rest, &chat, &file_info, &msg_id, seq).await {
                                    Ok(_) => {
                                        self.state.store.sticker_bump_use(&meta.content_hash);
                                        self.state.stats.set(|s| s.messages_sent += 1);
                                        sticker_sent = true;
                                    }
                                    Err(e) => tracing::warn!("表情发送失败（文字已送达，不降级）: {e}"),
                                },
                                Err(e) => tracing::warn!("表情上传失败: {e}"),
                            }
                        } else {
                            tracing::warn!("被动回复窗口耗尽，跳过表情");
                        }
                    }
                    Err(e) => tracing::warn!("表情文件读取失败: {e}"),
                }
            } else {
                tracing::warn!("表情标记指向不存在项，丢弃");
            }
        }

        // 16) 试运行或发送成功：记 assistant 历史；chatlog 标记 trial
        if trial || sent_count > 0 {
            // history 存剥离标记后全文（模型下轮不见过期索引）；chatlog 若发了表情追加 [sticker]
            let mut log_line = reply_full.clone();
            if sticker_sent {
                log_line.push_str("\n[sticker]");
            }
            // X 轮：语音成功时 chatlog 追加 [voice]（降级路径不含，保达为文本）
            if voice_sent {
                log_line.push_str("\n[voice]");
            }
            // Y 轮：工具执行（trial 模拟或放行成功）时 chatlog 追加 [tool]
            if tool_sent {
                log_line.push_str("\n[tool]");
            }
            session.push_history(ChatMessage { role: Role::Assistant, content: reply_full.clone() }).await;
            self.state.chatlog.record_trial(&chat.to_string(), "yuwo", "assistant", &log_line, trial).await;
        }

        // 17) 后台提取记忆 + 更新心情（fire-and-forget；试运行不跑；开关可关）
        // UI-2 轮：提取作用域 gate——kv "memory_extract_scope"（raw 家族，铁律 16）=
        // "owner_only" 时仅主人提取；sender != owner → 跳过（不调 LLM 不记账）。
        // 默认空串 = 现状零漂移。
        let extract_scope = self.state.store.get_raw("memory_extract_scope").unwrap_or_default();
        let owner_openid_view = self.state.cfg.read().await.owner_openid.clone();
        let scope_allow = extract_scope != "owner_only" || sender_openid.as_str() == owner_openid_view.as_str();
        if !trial && sent_count > 0 && scope_allow && self.state.cfg.read().await.memory_extract_enabled
            && let Some(llm) = &*self.state.llm.read().await {
                let llm = Arc::clone(llm);
                let memory = Arc::clone(&self.state.memory);
                let permits = Arc::clone(&self.state.llm_permits);
                let chat_id = chat.to_string();
                let user_openid = sender_openid.clone();
                let user_text = text;
                let assistant_text = reply_full;
                let cleaning = self.state.policies.read_cleaning();
                let cfg_view = self.state.cfg.read().await.clone();
                let secrets: Vec<String> = vec![cfg_view.app_secret.clone(), cfg_view.llm_api_key.clone()];
                let now = crate::chat::memory::now_secs();
                tokio::spawn(async move {
                    memory
                        .extract_and_update(&llm, permits, &chat_id, &user_openid, &user_text, &assistant_text, &cleaning, &secrets, now)
                        .await;
                });
            }
    }

    /// 执行命令动作（trial 判定/发送/降级/留痕），返回 chatlog 用的 log_line。
    /// 行为与原命令短路分支逐位一致（M 轮从内联提取为共用方法，供命令与 auto 解析共用）。
    async fn execute_action(&self, chat: &ChatId, action: &CommandAction) -> String {
        let log_line = match action {
            CommandAction::Text(t) => t.clone(),
            CommandAction::Remember(_) => "[remember]".into(),
            CommandAction::SendSticker => "[sticker]".into(),
            CommandAction::SendMarkdown(_) => "[markdown]".into(),
            CommandAction::Speak(_) => "[voice]".into(),
            CommandAction::GenerateImage(_) => "[draw]".into(),
            CommandAction::Sing(_) => "[sing]".into(),
        };
        self.execute_action_log(chat, action).await;
        log_line
    }

    /// execute_action 的执行体（trial 判定/发送/降级）。
    async fn execute_action_log(&self, chat: &ChatId, action: &CommandAction) {
        let trial = self.state.trial_enabled();
        if trial {
            tracing::info!("[试运行] 拦截命令回复 1 条");
            return;
        }
        match action {
            CommandAction::Text(t) => {
                let _ = self.send_reply(chat, std::slice::from_ref(t)).await;
            }
            CommandAction::Remember(content) => {
                // /remember：先过清洗（防密钥落库），写入当前会话作用域
                let cfg_view = self.state.cfg.read().await.clone();
                let secrets = [cfg_view.app_secret.as_str(), cfg_view.llm_api_key.as_str()];
                let cleaned = self.state.policies.read_cleaning().apply(content, &secrets);
                let ok = self
                    .state
                    .memory
                    .insert_scoped(&cleaned, &chat.to_string(), crate::store::MEMORY_CAP);
                let reply = if ok {
                    crate::chat::replies::effective(&self.state.store, "tpl.remember.ok")
                } else {
                    crate::chat::replies::effective(&self.state.store, "tpl.remember.dup")
                };
                let _ = self.send_reply(chat, std::slice::from_ref(&reply)).await;
            }
            CommandAction::SendSticker => {
                // 随机取一张 → 上传 → 发送；任一步失败降级为文字提示
                let sent = self.send_random_sticker(chat).await;
                if !sent {
                    let msg = crate::chat::replies::effective(&self.state.store, "tpl.sticker.fail");
                    let _ = self.send_reply(chat, &[msg]).await;
                }
            }
            CommandAction::SendMarkdown(md) => {
                match self.state.windows.acquire(chat).await {
                    Some((window_msg_id, seq)) => {
                        let r = crate::api::message::send_markdown(
                            &self.state.rest,
                            chat,
                            md,
                            Some(&window_msg_id),
                            Some(seq),
                        )
                        .await;
                        if let Err(e) = r {
                            tracing::warn!("markdown 发送失败，降级纯文本: {e}");
                            let _ = self.send_reply(chat, std::slice::from_ref(md)).await;
                        }
                    }
                    None => {
                        tracing::warn!("被动回复窗口耗尽/过期，markdown 未发");
                    }
                }
            }
            CommandAction::Speak(arg) => {
                self.handle_speak(chat, arg).await;
            }
            CommandAction::GenerateImage(arg) => {
                self.handle_draw(chat, arg).await;
            }
            CommandAction::Sing(arg) => {
                self.handle_sing(chat, arg).await;
            }
        }
    }

    /// 6.55 违禁词检测与处置。返回 true = 已处置（本次消息终止，不走关键词/B站/LLM）。
    /// 三层防误禁：owner 豁免 → 本地冷却（violation_log 近窗查询）→ 官方普通成员限制。
    async fn handle_forbidden(&self, chat: &ChatId, sender_openid: &str, text: &str) -> bool {
        let cfg = self.state.cfg.read().await.clone();
        if !cfg.group_admin_enabled || cfg.forbidden_words.trim().is_empty() {
            return false;
        }
        let hit = cfg
            .forbidden_words
            .split(',')
            .map(|w| w.trim())
            .filter(|w| !w.is_empty())
            .find(|w| text.contains(w));
        let Some(matched) = hit else { return false };
        // 主人豁免：不处罚、不记违规，继续走后续流程
        if sender_openid == cfg.owner_openid {
            tracing::info!("违禁词命中但为 owner，豁免: {matched}");
            return false;
        }
        let now = crate::chat::memory::now_secs();
        // 预设文案（面板可自定义；默认值与现常量逐字一致）
        let remind = crate::chat::replies::effective(&self.state.store, "tpl.mod.remind");
        let mute_tpl = crate::chat::replies::effective(&self.state.store, "tpl.mod.mute");
        let mutefail = crate::chat::replies::effective(&self.state.store, "tpl.mod.mutefail");
        let minutes = (cfg.mute_duration_secs / 60).to_string();
        let (action, reply): (&str, String) = if cfg.group_punish_mode == "mute" {
            match crate::api::groupadmin::group_id_of(chat) {
                Some(gid) => {
                    // 冷却：同一 sender 冷却期内不再重复禁言（降级为提醒）
                    if self
                        .state
                        .store
                        .violation_in_cooldown(sender_openid, "mute", cfg.mute_duration_secs, cfg.mute_cooldown_secs, now)
                    {
                        ("remind", remind.clone())
                    } else {
                        match crate::api::groupadmin::mute_group_member(
                            &self.state.rest,
                            &gid,
                            sender_openid,
                            cfg.mute_duration_secs,
                        )
                        .await
                        {
                            Ok(_) => (
                                "mute",
                                crate::chat::replies::render(&mute_tpl, &[("minutes", &minutes)]),
                            ),
                            Err(e) => {
                                tracing::warn!("禁言执行失败（权限/参数）: {e}");
                                ("mute_failed", mutefail)
                            }
                        }
                    }
                }
                None => ("remind", remind.clone()),
            }
        } else {
            ("remind", remind)
        };
        self.state.store.violation_insert(
            &chat.to_string(),
            sender_openid,
            matched,
            action,
            now,
        );
        let _ = self.execute_action(chat, &CommandAction::Text(reply)).await;
        let trial = self.state.trial_enabled();
        self.state.chatlog.record_trial(&chat.to_string(), "yuwo", "assistant", "[moderation]", trial).await;
        true
    }

    /// 6.56 关键词规则回应。返回 true = 命中已回复（终止后续流程）。
    /// 匹配纯函数 match_keyword_rule：id 升序第一个 enabled 且 text.contains(pattern)；空 pattern 跳过。
    async fn handle_keyword_rules(&self, chat: &ChatId, text: &str) -> bool {
        let cfg = self.state.cfg.read().await.clone();
        if !cfg.group_admin_enabled {
            return false;
        }
        let (_, rules) = self.state.store.keyword_list(200, 0);
        let Some(rule) = match_keyword_rule(&rules, text) else { return false };
        let _ = self
            .execute_action(chat, &CommandAction::Text(rule.reply.clone()))
            .await;
        let trial = self.state.trial_enabled();
        self.state.chatlog.record_trial(&chat.to_string(), "yuwo", "assistant", "[keyword]", trial).await;
        true
    }

    /// UI3n B3 §9.4：owner 在私聊发送停用口令 → 立即停用 sudo 提权（内存关 + 清槽，kv 密文保留）。
    /// 命中返回 true（回复即本次处置，不走 LLM）；口令逐字匹配、仅 owner、仅私聊（群聊永不提权故永不在此命中）。
    async fn handle_sudo_disable_phrase(&self, chat: &ChatId, sender_openid: &str, text: &str) -> bool {
        let is_group = matches!(chat, ChatId::Group(_));
        if is_group {
            return false;
        }
        let s = &self.state.sudo;
        if !s.enabled.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        let owner = self.state.cfg.read().await.owner_openid.clone();
        if sender_openid != owner {
            return false;
        }
        if text.trim() != crate::sudo::SUDO_DISABLE_PHRASE {
            return false;
        }
        s.enabled.store(false, std::sync::atomic::Ordering::SeqCst);
        s.clear_secrets();
        let _ = self
            .execute_action(chat, &CommandAction::Text("sudo 提权已停用（白名单模式恢复；重启后默认关闭）".into()))
            .await;
        let trial = self.state.trial_enabled();
        self.state
            .chatlog
            .record_trial(&chat.to_string(), "yuwo", "assistant", "[sudo停用]", trial)
            .await;
        tracing::warn!("sudo 提权已被 owner QQ 口令停用");
        true
    }

    /// /draw：提示词清洗 → 生图 → upload_media(file_type=1) → msg_type=7 发送。
    /// 未开启/生成失败/上传失败 → 文字提示降级；窗口耗尽仅 warn（同 voice）。
    /// 安全边界：清洗对象是提示词（出站到第三方绘图端点前防密钥泄漏）；生成图片是二进制，不过文本清洗。
    async fn handle_draw(&self, chat: &ChatId, arg: &str) {
        if !self.state.cfg.read().await.image_gen_enabled {
            let msg = crate::chat::replies::effective(&self.state.store, "tpl.draw.disabled");
            let _ = self.send_reply(chat, &[msg]).await;
            return;
        }
        let cfg = self.state.cfg.read().await.clone();
        let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
        let prompt_cleaned = self.state.policies.read_cleaning().apply(arg, &secrets);
        // 端点裁决统一走 resolve_image_endpoint（绑定优先序；单一来源）
        let binding = self.state.store.get("providers.binding.image");
        let binding_image_model = self.state.store.get("providers.binding.image_model").unwrap_or_default();
        let ep = crate::chat::imagegen::resolve_image_endpoint(&cfg, &self.state.store.providers_get(), binding.as_deref(), &binding_image_model);
        let bytes = match self
            .state
            .imagegen
            .generate(&ep.base_url, &ep.api_key, &ep.model, &prompt_cleaned, &cfg.image_gen_size)
            .await
        {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("生图失败: {e}");
                let msg = crate::chat::replies::effective(&self.state.store, "tpl.draw.genfail");
                let _ = self.send_reply(chat, &[msg]).await;
                return;
            }
        };
        let uploadfail = crate::chat::replies::effective(&self.state.store, "tpl.draw.uploadfail");
        let file_info = match crate::api::media::upload_media(&self.state.rest, chat, 1, &bytes, "draw.png").await {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("生图上传失败: {e}");
                let _ = self.send_reply(chat, std::slice::from_ref(&uploadfail)).await;
                return;
            }
        };
        let Some((msg_id, seq)) = self.state.windows.acquire(chat).await else {
            tracing::warn!("被动回复窗口耗尽/过期，图片未发");
            return;
        };
        match crate::api::media::send_media(&self.state.rest, chat, &file_info, &msg_id, seq).await {
            Ok(_) => {
                self.state.stats.set(|s| s.messages_sent += 1);
            }
            Err(e) => {
                tracing::warn!("图片发送失败: {e}");
                let _ = self.send_reply(chat, &[uploadfail]).await;
            }
        }
    }

    /// /voice：TTS 合成 → upload_media(file_type=3) → msg_type=7 发送语音条。
    /// 未开启/合成失败/上传失败 → 文字提示降级；窗口耗尽仅 warn（无窗口可降级）。
    async fn handle_speak(&self, chat: &ChatId, arg: &str) {
        if !self.state.cfg.read().await.voice_enabled {
            let msg = crate::chat::replies::effective(&self.state.store, "tpl.voice.disabled");
            let _ = self.send_reply(chat, &[msg]).await;
            return;
        }
        let cfg = self.state.cfg.read().await.clone();
        let fail = crate::chat::replies::effective(&self.state.store, "tpl.voice.fail");
        // V 轮：按绑定路由合成（binding 空/builtin → Edge 原路径零漂移；第三方 → breezeblue）
        let bytes = match crate::chat::tts_route::synthesize_routed(&self.state, arg, &cfg.voice_rate).await {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("语音合成失败: {e}");
                let _ = self.send_reply(chat, std::slice::from_ref(&fail)).await;
                return;
            }
        };
        let file_info = match crate::api::media::upload_media(
            &self.state.rest,
            chat,
            3,
            &bytes,
            "voice.mp3",
        )
        .await
        {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("语音上传失败: {e}");
                let _ = self.send_reply(chat, &[fail]).await;
                return;
            }
        };
        let Some((msg_id, seq)) = self.state.windows.acquire(chat).await else {
            tracing::warn!("被动回复窗口耗尽/过期，语音未发");
            return;
        };
        match crate::api::media::send_media(&self.state.rest, chat, &file_info, &msg_id, seq).await {
            Ok(_) => {
                self.state.stats.set(|s| s.messages_sent += 1);
            }
            Err(e) => {
                tracing::warn!("语音发送失败: {e}");
            }
        }
    }

    /// /sing：翻唱念唱 v1（LLM 改编歌词 → 分行 Edge TTS → 语音条逐条发送）。
    /// 安全边界：歌词是 LLM 输出，出站（送 TTS）前必须过 cleaning（泄漏防护要害；与 /draw prompt 同型）；
    /// 主题 arg 是 owner 手写输入，不过清洗。逐行降级保达：synth/upload 失败发该行文本。
    async fn handle_sing(&self, chat: &ChatId, arg: &str) {
        let cfg = self.state.cfg.read().await.clone();
        if !cfg.voice_enabled {
            let msg = crate::chat::replies::effective(&self.state.store, "tpl.sing.disabled");
            let _ = self.send_reply(chat, &[msg]).await;
            return;
        }
        let lyricsfail = crate::chat::replies::effective(&self.state.store, "tpl.sing.lyricsfail");
        // 歌词生成（必须 acquire llm 并发许可；与主对话共享上限）
        let llm = match &*self.state.llm.read().await {
            Some(l) => l.clone(),
            None => {
                let _ = self.send_reply(chat, std::slice::from_ref(&lyricsfail)).await;
                return;
            }
        };
        let _permit = self.state.llm_permits.acquire().await;
        let messages = [
            ChatTurn {
                role: "system",
                content: "你是歌词作者。根据用户给的主题写一段中文歌词：6 到 10 行，每行一句，不要标题、不要序号、不要任何解释，只输出歌词正文。".into(),
            },
            ChatTurn { role: "user", content: arg.to_string() },
        ];
        let lyrics = match llm.complete_with_usage(&messages).await {
            Ok((t, usage)) => {
                note_usage(&self.state.store, &chat.to_string(), "sing", llm.model(), usage, crate::chat::memory::now_secs());
                t
            }
            Err(e) => {
                tracing::warn!("歌词生成失败: {e}");
                let _ = self.send_reply(chat, &[lyricsfail]).await;
                return;
            }
        };
        // 出站清洗：歌词是 LLM 输出，送 TTS 前防密钥泄漏
        let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
        let cleaned = self.state.policies.read_cleaning().apply(&lyrics, &secrets);
        let lines: Vec<&str> = cleaned
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .take(SING_MAX_LINES)
            .collect();
        if lines.is_empty() {
            let msg = crate::chat::replies::effective(&self.state.store, "tpl.sing.empty");
            let _ = self.send_reply(chat, &[msg]).await;
            return;
        }
        // 语速微变模拟节奏感：四档循环
        const RATES: [&str; 4] = ["+0%", "+10%", "-5%", "+15%"];
        for (i, line) in lines.iter().enumerate() {
            let rate = RATES[i % RATES.len()];
            // V 轮：按绑定路由（四档 rate 语义不变；breezeblue 下经 rate_to_speed 映射）
            let bytes = match crate::chat::tts_route::synthesize_routed(&self.state, line, rate).await {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!("翻唱第 {i} 行合成失败，降级文本: {e}");
                    let _ = self.send_reply(chat, &[line.to_string()]).await;
                    continue;
                }
            };
            let file_info = match crate::api::media::upload_media(&self.state.rest, chat, 3, &bytes, "sing.mp3").await {
                Ok(f) => f,
                Err(e) => {
                    tracing::warn!("翻唱第 {i} 行上传失败，降级文本: {e}");
                    let _ = self.send_reply(chat, &[line.to_string()]).await;
                    continue;
                }
            };
            let Some((msg_id, seq)) = self.state.windows.acquire(chat).await else {
                tracing::warn!("被动回复窗口耗尽/过期，翻唱余下行停止");
                break; // 窗口红线：停止而非报错刷屏
            };
            match crate::api::media::send_media(&self.state.rest, chat, &file_info, &msg_id, seq).await {
                Ok(_) => self.state.stats.set(|s| s.messages_sent += 1),
                Err(e) => tracing::warn!("翻唱第 {i} 行发送失败（丢弃）: {e}"),
            }
        }
    }

    /// /meme：随机取表情 → 上传（现传现用）→ msg_type=7 发送。
    /// 返回是否成功；失败由调用方降级为文字提示。
    async fn send_random_sticker(&self, chat: &ChatId) -> bool {        let Some(meta) = self.state.store.sticker_random() else { return false };
        let file_name = format!("{}.{}", meta.content_hash, meta.ext);
        let path = std::path::Path::new(&self.state.cfg.read().await.data_dir)
            .join("stickers")
            .join(&file_name);
        let file_info = match crate::api::media::upload_image(&self.state.rest, chat, &path, &file_name).await {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("表情上传失败: {e}");
                return false;
            }
        };
        let Some((msg_id, seq)) = self.state.windows.acquire(chat).await else {
            tracing::warn!("被动回复窗口耗尽/过期，表情未发");
            return false;
        };
        match crate::api::media::send_media(&self.state.rest, chat, &file_info, &msg_id, seq).await {
            Ok(_) => {
                self.state.store.sticker_bump_use(&meta.content_hash);
                self.state.stats.set(|s| s.messages_sent += 1);
                true
            }
            Err(e) => {
                tracing::warn!("表情发送失败: {e}");
                false
            }
        }
    }

    /// 发送拆条气泡（LLM 路径与命令路径共用）：循环 acquire 窗口→发送→气泡间随机延迟→失败 break。
    /// 返回成功条数；messages_sent 在此计数。trial 判断由调用方负责。
    /// 人质感（T 轮）：仅气泡之间插 300..=1200ms 随机延迟（最后一个气泡后不睡）；单气泡零延迟。
    async fn send_reply(&self, chat: &ChatId, bubbles: &[String]) -> usize {
        // UI-1 轮：委托 send_replies 自由函数（调试对话台真实发送同源复用，单一实现）
        send_replies(&self.state, chat, bubbles).await
    }

    /// W 轮：发送单条气泡（send_reply 的单条体，行为零漂移）。
    /// 窗口耗尽 → warn 不报错（返回 false）；发送失败 → warn 并返回 false（与 send_reply 终止语义一致）。
    async fn send_bubble(&self, chat: &ChatId, bubble: &str) -> bool {
        let Some((window_msg_id, seq)) = self.state.windows.acquire(chat).await else {
            tracing::warn!("被动回复窗口耗尽/过期，停止余下气泡");
            return false;
        };
        let body = SendMessageBody::text(bubble, Some(&window_msg_id), Some(seq));
        let r = match chat {
            ChatId::Group(gid) => send_group(&self.state.rest, gid, &body).await,
            ChatId::C2c(uid) => send_c2c(&self.state.rest, uid, &body).await,
        };
        match r {
            Ok(_) => {
                self.state.stats.set(|s| s.messages_sent += 1);
                true
            }
            Err(e) => {
                tracing::warn!("发送失败（{chat} seq={seq}），终止余下气泡: {e}");
                false
            }
        }
    }

    /// X 轮：语音气泡回复（§5.3）。整条回复经非流式 complete 一次性生成 → 提取 [[语气:...]] 指令
    /// （优先标记、其次 cfg.tts_style_default、否则空）→ 剥离语气标记 → cleaning → 合成为一条语音
    /// （file_type=3 chat.mp3），upload/send 成功 → stats+1；任一步失败 → 降级把 cleaned 文本按
    /// parse_reply 拆条发送（保达，同 /sing）。history/chatlog 用剥离语气后的**文字**（严禁存语气标记）。
    /// 返回值：(marker_num, 剥离语气后的文字, 已发气泡数, 语音是否成功)。
    async fn handle_voice_reply(
        &self,
        chat: &ChatId,
        llm: &LlmClient,
        messages: &[ChatTurn],
    ) -> (Option<u32>, String, usize, bool) {
        // a) 一次性非流式 complete（语音模式严禁走流式）
        let reply_text = match llm.complete_with_usage(messages).await {
            Ok((t, usage)) => {
                note_usage(&self.state.store, &chat.to_string(), "main", llm.model(), usage, crate::chat::memory::now_secs());
                t
            }
            Err(e) => {
                match &e {
                    LlmError::NotConfigured => tracing::warn!("LLM 未配置，不回复"),
                    other => tracing::warn!("LLM 调用失败: {other}"),
                }
                return (None, String::new(), 0, false); // user 已留 history，与既有 LLM Err 语义一致
            }
        };
        let cfg_view = self.state.cfg.read().await.clone();
        // b) 语气提取：第一个 [[语气:...]]（1..=40 字符）→ instructions 优先级 标记 > 默认 > 空
        let marker_instr = extract_voice_tone(&reply_text);
        let instructions = marker_instr
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| cfg_view.tts_style_default.trim().to_string());
        // 全文剥离语气标记 → 再剥工具标记（Z 轮 Y 收尾：语音模式下 LLM 幻觉 [[tool:…]]/[[bash:…]]
        // 同样不得进入 TTS/降级文本）→ cleaning（语音文本与降级文本共用同一 cleaned 源）
        let stripped_tone = crate::chat::tools::strip_all_tool_markers(&strip_voice_tone(&reply_text));
        let secrets = [cfg_view.app_secret.as_str(), cfg_view.llm_api_key.as_str()];
        let cleaned = self.state.policies.read_cleaning().apply(&stripped_tone, &secrets);
        // c) 表情标记若 LLM 违规写了仍按既有机制处理（从 cleaned 取）
        let (marker_num, spoken_stripped) = extract_sticker_marker(&cleaned);
        let spoken = spoken_stripped.trim().to_string();

        // d) 空 → 降级（cleaned 原文，但为空则不发送）
        // e) 合成语音 → upload → 窗口 → send；任一步 Err → 降级文字保达
        if !spoken.is_empty() {
            let synth = crate::chat::tts_route::synthesize_routed_styled(
                &self.state,
                &spoken,
                &cfg_view.voice_rate,
                &instructions,
            )
            .await;
            if let Ok(bytes) = synth {
                match crate::api::media::upload_media(&self.state.rest, chat, 3, &bytes, "chat.mp3").await {
                    Ok(file_info) => {
                        if let Some((msg_id, seq)) = self.state.windows.acquire(chat).await {
                            match crate::api::media::send_media(&self.state.rest, chat, &file_info, &msg_id, seq).await {
                                Ok(_) => {
                                    self.state.stats.set(|s| s.messages_sent += 1);
                                    return (marker_num, spoken, 1, true);
                                }
                                Err(e) => tracing::warn!("语音气泡发送失败，降级文字: {e}"),
                            }
                        } else {
                            tracing::warn!("被动回复窗口耗尽，语音降级文字");
                        }
                    }
                    Err(e) => tracing::warn!("语音气泡上传失败，降级文字: {e}"),
                }
            } else if let Err(e) = synth {
                tracing::warn!("语音合成失败，降级文字: {e}");
            }
        }

        // 降级保达：cleaned 全文按 parse_reply 拆条发送（不再二次合成/重试）
        let bubbles = parse_reply(&spoken);
        let sent = self.send_reply(chat, &bubbles).await;
        (marker_num, spoken, sent, false)
    }

    /// Y 轮：工具执行（权限判定 + 白名单逐字匹配 + Order 工具产出待发媒体；试运行零执行）。
    /// 返回 (tool_result 回注 phase2 的字符串, 待发媒体列表, allowed 权限标志)。
    /// 所有路径（含拒绝/trial）都写 tool_log 审计（单一来源 = tools::deny_check 双保险）。
    async fn run_tool(
        &self,
        chat: &ChatId,
        req: &ToolRequest,
        llm: &LlmClient,
        sender_openid: &str,
        trial: bool,
        is_group: bool,
    ) -> (String, Vec<PendingMedia>, bool) {
        let cfg = self.state.cfg.read().await.clone();
        let now = crate::chat::memory::now_secs();
        let chat_str = chat.to_string();
        let (tool_name, target) = match req {
            ToolRequest::Bash(cmd) => ("bash", cmd.clone()),
            ToolRequest::Draw(d) => ("draw", d.clone()),
            ToolRequest::Sing(s) => ("sing", s.clone()),
            ToolRequest::Meme => ("meme", String::new()),
        };
        let target: String = target.chars().take(200).collect();

        // trial：一律不执行（机器副作用 + 计费双防护）；tool_log 记 allowed=0
        if trial {
            self.state.store.tool_insert(&chat_str, sender_openid, tool_name, &target, false, None, "试运行模式，工具未执行", now);
            return ("试运行模式，工具未执行".to_string(), Vec::new(), false);
        }

        // 权限判定
        // UI3n B3：bash 双模式——sudo 提权开启（can_run = 内存开关 + 密码在内存 + Linux）时
        // owner/白名单用户私聊走「完全授权」（任意命令免白名单逐字匹配；红线 redline_check 不可绕过，§9.4）；
        // 未开启回落白名单 + deny_check（原语义零漂移）。群聊永不提权（is_group 先行拒绝，§9.4）。
        let sudo_mode = self.state.sudo.can_run();
        let (allowed, perm_reason) = match req {
            ToolRequest::Bash(cmd) => {
                if !cfg.bush_enabled {
                    (false, "bash 工具未开启".into())
                } else if is_group {
                    (false, "群聊不可用 bash".into())
                } else {
                    let owner = cfg.owner_openid.clone();
                    let allowed_users: Vec<String> = cfg
                        .bush_allowed_users
                        .split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if owner.as_str() == sender_openid || allowed_users.iter().any(|u| u.as_str() == sender_openid) {
                        if sudo_mode {
                            // 完全授权：免白名单逐字匹配；红线仍硬拒（防误伤，非安全边界）
                            match crate::chat::tools::redline_check(cmd) {
                                Ok(()) => (true, String::new()),
                                Err(e) => (false, e),
                            }
                        } else {
                            // 白名单逐字相等 + deny_check 双保险（原路径）
                            let whitelist = self.state.store.bush_all();
                            if whitelist.iter().any(|w| w == cmd) && crate::chat::tools::deny_check(cmd).is_ok() {
                                (true, String::new())
                            } else {
                                (false, format!("不在白名单内: {cmd}"))
                            }
                        }
                    } else {
                        (false, "无 bash 权限".into())
                    }
                }
            }
            _ => {
                if cfg.order_tools_enabled {
                    (true, String::new())
                } else {
                    (false, "Order 工具未开启".into())
                }
            }
        };

        if !allowed {
            // UI3n B3：sudo 模式下的 bash 拒绝（含红线拒）记 mode=sudo 审计；其余路径记 whitelist
            if sudo_mode && matches!(req, ToolRequest::Bash(_)) {
                self.state.store.tool_insert_sudo(&chat_str, sender_openid, tool_name, &target, false, None, &perm_reason, now);
            } else {
                self.state.store.tool_insert(&chat_str, sender_openid, tool_name, &target, false, None, &perm_reason, now);
            }
            return ("该工具未开启或无权限".to_string(), Vec::new(), false);
        }

        // 执行（allowed=true）
        // UI3n B3：sudo 分支自行写 mode=sudo 审计（sudo_audited=true），尾部统一审计点跳过防双写
        let mut sudo_audited = false;
        let (result, pendings, exit_code) = match req {
            ToolRequest::Bash(cmd) => {
                if sudo_mode {
                    // UI3n B3：sudo -S -k -- <argv>（密码经 stdin；argv 零泄露；-k 清空凭据缓存）
                    let tokens: Vec<String> = cmd.split_whitespace().map(|s| s.to_string()).collect();
                    let pw = self
                        .state
                        .sudo
                        .sudo_pw
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|v| String::from_utf8_lossy(v).into_owned())
                        .unwrap_or_default();
                    let (result, pendings, exit_code, sudo_ok) = match crate::sudo::exec_sudo(&tokens, &pw).await {
                        Ok((code, out, auth_fail)) => {
                            if auth_fail {
                                self.state.sudo.note_failure(&self.state.store);
                            }
                            (format!("sudo 执行完成：\n{out}"), Vec::new(), Some(code), true)
                        }
                        Err(e) => (format!("工具执行失败: {e}"), Vec::new(), Some(-1), false),
                    };
                    let out_brief: String = result.chars().take(500).collect();
                    self.state
                        .store
                        .tool_insert_sudo(&chat_str, sender_openid, tool_name, &target, sudo_ok, exit_code, &out_brief, now);
                    sudo_audited = true;
                    (result, pendings, exit_code)
                } else {
                    match crate::chat::tools::exec_bash(cmd).await {
                        Ok((code, out)) => (format!("bash 执行完成：\n{out}"), Vec::new(), Some(code)),
                        Err(e) => (format!("工具执行失败: {e}"), Vec::new(), Some(-1)),
                    }
                }
            }
            ToolRequest::Draw(desc) => {
                let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
                let prompt = self.state.policies.read_cleaning().apply(desc, &secrets);
                let binding = self.state.store.get("providers.binding.image");
                let binding_image_model = self.state.store.get("providers.binding.image_model").unwrap_or_default();
                let ep = crate::chat::imagegen::resolve_image_endpoint(
                    &cfg,
                    &self.state.store.providers_get(),
                    binding.as_deref(),
                    &binding_image_model,
                );
                match self
                    .state
                    .imagegen
                    .generate(&ep.base_url, &ep.api_key, &ep.model, &prompt, &cfg.image_gen_size)
                    .await
                {
                    Ok(bytes) => (
                        "生图成功，图片将在回复后发送".to_string(),
                        vec![PendingMedia { file_type: 1, bytes, filename: "draw.png".into() }],
                        None,
                    ),
                    Err(e) => (
                        format!("生图失败: {}", e.chars().take(200).collect::<String>()),
                        Vec::new(),
                        None,
                    ),
                }
            }
            ToolRequest::Sing(theme) => {
                // 歌词生成（在主路径 LLM permit 下，不重复 acquire；计入调用计数）
                let ly_messages = [
                    ChatTurn {
                        role: "system",
                        content: "你是歌词作者。根据用户给的主题写一段中文歌词：6 到 10 行，每行一句，不要标题、不要序号、不要任何解释，只输出歌词正文。".into(),
                    },
                    ChatTurn { role: "user", content: theme.to_string() },
                ];
                let lyrics = match llm.complete_with_usage(&ly_messages).await {
                    Ok((t, usage)) => {
                        // UI-1 轮：工具内 sing 歌词记账（caller=sing；now/chat_str 由 run_tool 作用域提供）
                        note_usage(&self.state.store, &chat_str, "sing", llm.model(), usage, now);
                        t
                    }
                    Err(_) => {
                        self.state
                            .store
                            .tool_insert(&chat_str, sender_openid, tool_name, &target, true, None, "歌词生成失败，无法念唱", now);
                        return ("歌词生成失败，无法念唱".to_string(), Vec::new(), true);
                    }
                };
                let secrets = [cfg.app_secret.as_str(), cfg.llm_api_key.as_str()];
                let cleaned = self.state.policies.read_cleaning().apply(&lyrics, &secrets);
                let lines: Vec<&str> = cleaned
                    .lines()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty())
                    .take(SING_MAX_LINES)
                    .collect();
                const RATES: [&str; 4] = ["+0%", "+10%", "-5%", "+15%"];
                let mut pendings = Vec::new();
                for (i, line) in lines.iter().enumerate() {
                    let rate = RATES[i % RATES.len()];
                    if let Ok(bytes) = crate::chat::tts_route::synthesize_routed(&self.state, line, rate).await {
                        pendings.push(PendingMedia { file_type: 3, bytes, filename: "sing.mp3".into() });
                    }
                }
                if pendings.is_empty() {
                    ("念唱生成失败，无音频".to_string(), Vec::new(), None)
                } else {
                    ("念唱就绪，音频将在回复后发送".to_string(), pendings, None)
                }
            }
            ToolRequest::Meme => {
                let Some(meta) = self.state.store.sticker_random() else {
                    self.state
                        .store
                        .tool_insert(&chat_str, sender_openid, tool_name, &target, true, None, "没有可用表情包", now);
                    return ("没有可用表情包".to_string(), Vec::new(), true);
                };
                let data_dir = cfg.data_dir.clone();
                let file_name = format!("{}.{}", meta.content_hash, meta.ext);
                let path = std::path::Path::new(&data_dir).join("stickers").join(&file_name);
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        self.state.store.sticker_bump_use(&meta.content_hash);
                        (
                            "随机选了一张表情包，将在回复后发送".to_string(),
                            vec![PendingMedia { file_type: 1, bytes, filename: file_name }],
                            None,
                        )
                    }
                    Err(e) => {
                        self.state
                            .store
                            .tool_insert(&chat_str, sender_openid, tool_name, &target, true, None, "表情包读取失败", now);
                        return (format!("表情包读取失败: {e}"), Vec::new(), true);
                    }
                }
            }
        };

        if !sudo_audited {
            let out_brief: String = result.chars().take(500).collect();
            self.state
                .store
                .tool_insert(&chat_str, sender_openid, tool_name, &target, true, exit_code, &out_brief, now);
        }
        (result, pendings, true)
    }

    /// Y 轮：发送单个待发媒体（upload + 窗口 + send；窗口耗尽 warn 跳过不报错）。
    async fn send_one_media(&self, chat: &ChatId, pm: &PendingMedia) -> bool {
        match crate::api::media::upload_media(&self.state.rest, chat, pm.file_type, &pm.bytes, &pm.filename).await {
            Ok(file_info) => {
                if let Some((msg_id, seq)) = self.state.windows.acquire(chat).await {
                    match crate::api::media::send_media(&self.state.rest, chat, &file_info, &msg_id, seq).await {
                        Ok(_) => true,
                        Err(e) => {
                            tracing::warn!("工具媒体发送失败: {e}");
                            false
                        }
                    }
                } else {
                    tracing::warn!("被动回复窗口耗尽，跳过工具媒体");
                    false
                }
            }
            Err(e) => {
                tracing::warn!("工具媒体上传失败: {e}");
                false
            }
        }
    }

    /// Y 轮：工具两段式（phase1 取标记 → run_tool → 结果回注 → phase2 生成最终回复 → 文字后发媒体）。
    /// 无标记时回落既有单段路径（零漂移锚）；返回 (marker_num, reply_full, sent_count, tool_sent)。
    async fn handle_tool_two_phase(
        &self,
        chat: &ChatId,
        llm: &LlmClient,
        messages: &[ChatTurn],
        sender_openid: &str,
        trial: bool,
        is_group: bool,
    ) -> (Option<u32>, String, usize, bool) {
        let phase1 = match llm.complete_with_usage(messages).await {
            Ok((t, usage)) => {
                // UI-1 轮：工具两段式 phase1 记账（caller=tool）
                note_usage(&self.state.store, &chat.to_string(), "tool", llm.model(), usage, crate::chat::memory::now_secs());
                t
            }
            Err(e) => {
                match &e {
                    LlmError::NotConfigured => tracing::warn!("LLM 未配置，不回复"),
                    other => tracing::warn!("LLM 调用失败: {other}"),
                }
                return (None, String::new(), 0, false);
            }
        };

        let cfg_view = self.state.cfg.read().await.clone();
        let secrets = [cfg_view.app_secret.as_str(), cfg_view.llm_api_key.as_str()];
        let cleaning = self.state.policies.read_cleaning();

        let marker = crate::chat::tools::extract_tool_marker(&phase1);
        let Some(req) = marker else {
            // 无工具标记：回落既有单段（剥标记 → 清洗 → 表情标记 → 拆条 → 发送；LLM 恰 1 次）
            let cleaned = cleaning.apply(&crate::chat::tools::strip_all_tool_markers(&phase1), &secrets);
            let (mn, stripped) = extract_sticker_marker(&cleaned);
            let bubbles = parse_reply(&stripped);
            let sent = if trial { 0 } else { self.send_reply(chat, &bubbles).await };
            return (mn, stripped, sent, false);
        };

        // 有标记：执行（或 trial 模拟）→ 结果回注 → phase2
        let (tool_result, pendings, allowed) =
            self.run_tool(chat, &req, llm, sender_openid, trial, is_group).await;

        let mut p2: Vec<ChatTurn> = messages.to_vec();
        p2.push(ChatTurn { role: "assistant", content: phase1.clone() });
        p2.push(ChatTurn {
            role: "user",
            content: format!(
                "工具执行结果：\n{tool_result}\n\n请基于以上结果给出最终回复；不要再输出任何工具标记。"
            ),
        });

        // phase2：再出现任何工具标记一律剥离（无递归）；Err → 固定文案 + 照发 pending 媒体
        let final_text = match llm.complete_with_usage(&p2).await {
            Ok((t, usage)) => {
                // UI-1 轮：工具两段式 phase2 记账（caller=tool）
                note_usage(&self.state.store, &chat.to_string(), "tool", llm.model(), usage, crate::chat::memory::now_secs());
                let cleaned = cleaning.apply(&crate::chat::tools::strip_all_tool_markers(&t), &secrets);
                let (_, stripped) = extract_sticker_marker(&cleaned);
                stripped
            }
            Err(e) => {
                tracing::warn!("工具 phase2 LLM 失败，固定文案降级: {e}");
                // Z 轮 Y 收尾：改取模板注册表（tpl.tool.phase2fail，29 站点；默认值逐字一致零漂移）
                crate::chat::replies::effective(&self.state.store, "tpl.tool.phase2fail")
            }
        };

        let sent_count = if trial {
            0 // 试运行不真实发送（文本与媒体都不发）
        } else {
            let bubbles = parse_reply(&final_text);
            let n = self.send_reply(chat, &bubbles).await;
            // 媒体永远在全部文字之后（与表情同型；共享窗口；耗尽 warn 跳过）
            for pm in &pendings {
                if self.send_one_media(chat, pm).await {
                    self.state.stats.set(|s| s.messages_sent += 1);
                }
            }
            n
        };

        // [tool]：trial 标记模拟（行含 [tool]）；非 trial 仅 allowed=1 追加
        let tool_sent = if trial { true } else { allowed };
        (None, final_text, sent_count, tool_sent)
    }

    /// W 轮：SSE 流式早发（§5.2）。
    /// 早发证明：气泡随 `|||` 分条完成即时送达（首条从"全文生成完"提前到"第一分条完成"）。
    /// 回落边界：complete_stream 前置失败（Err / 首帧超时）且尚未发出任何气泡 → 回落既有非流式 complete 一次；
    ///   已发出后中途失败 → 只 warn 收尾，严禁回落（防重复内容）。
    /// 表情 marker：全局只取第一个有效 N（extract_sticker_marker 全 raw）；表情永远在全部文字气泡之后（既有块）。
    /// 返回值：(marker_num, 剥离标记后的全 raw, 已发文字气泡数)。
    async fn stream_early_send(
        &self,
        chat: &ChatId,
        llm: &LlmClient,
        messages: &[ChatTurn],
    ) -> (Option<u32>, String, usize) {
        let cfg_view = self.state.cfg.read().await.clone();
        let secrets = [cfg_view.app_secret.as_str(), cfg_view.llm_api_key.as_str()];
        let cleaning = self.state.policies.read_cleaning();

        let mut rx = match llm.complete_stream(messages).await {
            Ok(rx) => rx,
            Err(e) => {
                tracing::warn!("流式建立失败，回落非流式: {e}");
                let cleaned = self.fallback_legacy_nonstream(chat, llm, messages, &cleaning, &secrets).await;
                return match cleaned {
                    Some((marker_num, full, sent)) => (marker_num, full, sent),
                    None => (None, String::new(), 0),
                };
            }
        };

        let mut raw = String::new();
        let mut pending = String::new();
        let mut sent_count = 0usize;
        let mut stream_failed = false;
        // 全局 marker：只记第一个有效 N（跨段；段内解析后从发送内容剥离——"先剥后发"）
        let mut marker_num: Option<u32> = None;

        loop {
            let next = tokio::time::timeout(std::time::Duration::from_secs(120), rx.recv()).await;
            match next {
                Ok(Some(Ok(delta))) => {
                    raw.push_str(&delta);
                    pending.push_str(&delta);
                    // 取出所有完整段（段后含 |||），逐段早发
                    for seg in crate::chat::reply::drain_complete_segments(&mut pending) {
                        let (n, stripped) = extract_sticker_marker(&seg);
                        if marker_num.is_none() {
                            marker_num = n;
                        }
                        let cleaned = cleaning.apply(&stripped, &secrets);
                        let bubble = cleaned.trim().to_string();
                        if bubble.is_empty() {
                            continue;
                        }
                        if sent_count > 0 {
                            tokio::time::sleep(Duration::from_millis(bubble_delay_ms(now_entropy()))).await;
                        }
                        if !self.send_bubble(chat, &bubble).await {
                            break; // 发送失败终止余下（与 send_reply 语义一致）
                        }
                        sent_count += 1;
                    }
                }
                Ok(Some(Err(e))) => {
                    tracing::warn!("流式读取失败: {e}");
                    stream_failed = true;
                    break;
                }
                Ok(None) => break,
                Err(_) => {
                    tracing::warn!("流式帧超时（120s），按失败收尾");
                    stream_failed = true;
                    break;
                }
            }
        }

        // 收尾：未完成的 remainder 按段处理（trim 非空才发；空跳过；marker 全局只取第一个有效）
        if !stream_failed {
            let remainder = pending.trim().to_string();
            if !remainder.is_empty() {
                let (n, stripped) = extract_sticker_marker(&remainder);
                if marker_num.is_none() {
                    marker_num = n;
                }
                let cleaned = cleaning.apply(&stripped, &secrets);
                // 收尾段与非流式 parse_reply 同语义：2000 字符截断
                let bubble = crate::chat::reply::truncate_bubble(cleaned.trim()).to_string();
                if !bubble.is_empty()
                    && self.send_bubble(chat, &bubble).await
                {
                    sent_count += 1;
                }
            }
        }

        // 回落：前置失败且尚未发出任何气泡 → 回落既有非流式一次（已发出后严禁回落，防重复内容）
        if stream_failed && sent_count == 0 {
            let cleaned = self.fallback_legacy_nonstream(chat, llm, messages, &cleaning, &secrets).await;
            return match cleaned {
                Some((marker_num, full, sent)) => (marker_num, full, sent),
                None => (None, String::new(), 0),
            };
        }
        if stream_failed && sent_count > 0 {
            tracing::warn!("流式中途失败，已发 {sent_count} 条，不回落（防重复内容）");
        }
        // UI-1 轮：流式路径记账（T0 实测当前端点流式帧不回 usage → 记 0 + no_usage=1；
        // 回落分支 sent_count==0 不在此记，由 fallback_legacy_nonstream 记非流式真值）
        if !stream_failed || sent_count > 0 {
            let stream_usage = crate::chat::llm::UsageInfo { prompt_tokens: 0, completion_tokens: 0, no_usage: true };
            note_usage(&self.state.store, &chat.to_string(), "main", llm.model(), stream_usage, crate::chat::memory::now_secs());
        }

        // 全 raw 剥离表情标记（history/chatlog 用；与非流式 extract_sticker_marker(全文) 语义一致）
        let reply_full = extract_sticker_marker(&raw).1;
        (marker_num, reply_full, sent_count)
    }

    /// W 轮：流式前置失败回落——走既有非流式 complete 一次，复用既有管线（清洗→拆条→send_reply）。
    /// 返回 (marker_num, 剥离标记后全 raw, 已发文字气泡数)；complete 失败 → None（user 已留 history，允许连续两条 user）。
    async fn fallback_legacy_nonstream(
        &self,
        chat: &ChatId,
        llm: &LlmClient,
        messages: &[ChatTurn],
        cleaning: &crate::policies::cleaning::CleaningConfig,
        secrets: &[&str],
    ) -> Option<(Option<u32>, String, usize)> {
        let (reply_text, usage) = llm.complete_with_usage(messages).await.ok()?;
        // UI-1 轮：流式回落非流式记账（caller=main，真值）
        note_usage(&self.state.store, &chat.to_string(), "main", llm.model(), usage, crate::chat::memory::now_secs());
        let cleaned = cleaning.apply(&reply_text, secrets);
        let (marker_num, marker_stripped) = extract_sticker_marker(&cleaned);
        let bubbles = parse_reply(&marker_stripped);
        let sent_count = self.send_reply(chat, &bubbles).await;
        Some((marker_num, marker_stripped, sent_count))
    }

}

/// UI-1 轮：Token 记账落库辅助（store 写失败静默——记账是旁路，不得影响主流程）。
pub(crate) fn note_usage(
    store: &crate::store::ConfigRepo,
    chat_id: &str,
    caller: &str,
    model: &str,
    u: crate::chat::llm::UsageInfo,
    now: i64,
) {
    store.token_insert(chat_id, caller, model, u.prompt_tokens, u.completion_tokens, u.no_usage, now);
}

/// 人质感（T 轮）：气泡间隔 300..=1200ms（纯函数，seed 由调用方注入；300 + seed%901）。
pub(crate) fn bubble_delay_ms(seed: u32) -> u64 {
    300 + (seed % 901) as u64
}

/// V 轮：表情目录注入概率掷签（纯函数；>=100 恒真=默认零漂移生命线，0 恒假）。
pub(crate) fn catalog_roll(probability: i64, entropy: u32) -> bool {
    probability >= 100 || (entropy % 100) < probability as u32
}

/// X 轮：聊天语音气泡掷签（纯函数；0 恒假=零漂移生命线；100 恒真；介于其间按 entropy%100 掷签）。
pub(crate) fn chat_voice_roll(probability: i64, entropy: u32) -> bool {
    probability > 0 && (entropy % 100) < probability as u32
}

/// UI-1 轮：主对话 system 组装同源函数（§2.3：调试对话台预览与真实对话**必须**共用此函数，
/// 严禁复制粘贴第二实现）。段序与既有内联代码逐段等价：
/// 心情行 → 会话记忆块（含模块注入）→ 人物记忆块 → 表情包目录（掷签）→ 工具段 → 人格 → 行为边界，
/// 末尾追加当前时间行（AA 轮），history 追加 recent。返回 (messages, tool_active, catalog)
/// ——catalog 与 system 段同一掷签结果（表情发送校验用第 N 项，须与注入目录一致）。
pub(crate) async fn build_main_messages(
    state: &crate::state::AppState,
    modules: &crate::modules::ModuleRegistry,
    chat: &ChatId,
    sender_openid: &str,
    ctx: &crate::modules::MsgCtx,
    recent: &[ChatMessage],
) -> (Vec<ChatTurn>, bool, Vec<(String, String)>) {
    // 7) 组装 messages：system = 心情行 → 会话记忆块 → 人物记忆块 → 表情包目录 → 人格 → 行为边界（边界最后=最高遵从显著性）
    let persona = state.policies.read_persona();
    let boundary = state.policies.read_boundary();
    // M1/M2：注入共用结算视图（面板与注入同函数保证一致）；prev_label 做滞回（读取侧不写回）
    let (mv, me) = state.get_mood().await;
    let prev_label = state.store.get_mood_label();
    let mood_text = if state.has_mood_record().await { mood_line(mv, me, prev_label.as_deref()) } else { String::new() };
    let mut memory_block = state.memory.inject_context(chat).await;
    let injects = modules.collect_injections(ctx).await;
    if !injects.is_empty() {
        if !memory_block.is_empty() {
            memory_block.push_str("\n\n");
        }
        memory_block.push_str(&injects.join("\n\n"));
    }
    let person_block = state.memory.inject_person_context(sender_openid).await;
    // T 轮：表情包目录注入（仅已标注表情；开关关或无已标注 → 空串，system 与旧逐字一致）
    // V 轮：叠加目录注入概率掷签（probability>=100 恒注入零漂移；调低则按 entropy 掷签）
    let (catalog_on, catalog_prob) = {
        let c = state.cfg.read().await;
        (c.sticker_catalog_enabled, c.sticker_catalog_probability)
    };
    let catalog: Vec<(String, String)> =
        if catalog_on && catalog_roll(catalog_prob, now_entropy()) {
            state.store.sticker_catalog(30)
        } else {
            Vec::new()
        };
    let sticker_block = if catalog.is_empty() {
        String::new()
    } else {
        let mut b = String::from(
            "可用的表情包目录（如想发表情包，可在回复文本中写 [[表情:编号]]，至多一张；没有合适的就不要写）：",
        );
        for (i, (_hash, desc)) in catalog.iter().enumerate() {
            b.push_str(&format!("\n{}. {}", i + 1, desc));
        }
        b
    };
    // Y 轮：工具总线——按 eligibility 组装工具说明段（默认全关 → 空串零漂移；
    // 拼到 sticker_block 末尾 = build_system 段序 sticker→persona 之间，零改 build_system）。
    let is_group_chat = matches!(chat, ChatId::Group(_));
    let (tool_section, tool_active) = {
        let c = state.cfg.read().await.clone();
        let bush_on = c.bush_enabled;
        let order_on = c.order_tools_enabled;
        // bash 仅 c2c 且 sender ∈ allowed∪{owner}（群聊永远无 bash）
        let owner = c.owner_openid.clone();
        let allowed: Vec<String> = c.bush_allowed_users.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        let sender_allowed = !is_group_chat && (sender_openid == owner || allowed.iter().any(|a| a == sender_openid));
        let whitelist = if bush_on { state.store.bush_all() } else { Vec::new() };
        let section = crate::chat::tools::tools_system_section(bush_on, sender_allowed, &whitelist, order_on);
        // 有任一工具可用 → 激活两段式（关闭时零追加零漂移）
        let active = !section.is_empty();
        (section, active)
    };
    let sticker_block_with_tools = if tool_section.is_empty() {
        sticker_block
    } else {
        let mut b = sticker_block;
        if !b.is_empty() {
            b.push_str("\n\n");
        }
        b.push_str(&tool_section);
        b
    };
    let mut messages: Vec<ChatTurn> = vec![ChatTurn { role: "system", content: build_system(&persona, &boundary, &mood_text, &memory_block, &person_block, &sticker_block_with_tools) }];
    // AA 轮：时间感知——主对话 system 末尾追加当前时间行（位置在一切指令段之后）
    messages[0].content.push_str(&format!("\n\n{}", crate::chat::dream::current_time_line(chrono::Local::now())));
    for m in recent {
        messages.push(ChatTurn {
            role: match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            },
            content: m.content.clone(),
        });
    }
    (messages, tool_active, catalog)
}

/// UI-1 轮：发送拆条气泡（自由函数形态——Hub::send_reply 与调试对话台真实发送同源复用，单一实现）。
/// 循环 acquire 窗口→发送→气泡间 300..=1200ms 随机延迟→失败 break；messages_sent 在此计数。
pub(crate) async fn send_replies(state: &crate::state::AppState, chat: &ChatId, bubbles: &[String]) -> usize {
    let mut sent = 0;
    for (i, bubble) in bubbles.iter().enumerate() {
        if i > 0 {
            tokio::time::sleep(Duration::from_millis(bubble_delay_ms(now_entropy()))).await;
        }
        let Some((window_msg_id, seq)) = state.windows.acquire(chat).await else {
            tracing::warn!("被动回复窗口耗尽/过期，停止余下气泡（{} 条未发）", bubbles.len() - i);
            break;
        };
        let body = SendMessageBody::text(bubble, Some(&window_msg_id), Some(seq));
        let r = match chat {
            ChatId::Group(gid) => send_group(&state.rest, gid, &body).await,
            ChatId::C2c(uid) => send_c2c(&state.rest, uid, &body).await,
        };
        if let Err(e) = r {
            tracing::warn!("发送失败（{chat} seq={seq}），终止余下气泡: {e}");
            break;
        }
        sent += 1;
        state.stats.set(|s| s.messages_sent += 1);
    }
    sent
}

/// 延迟随机源（SystemTime 亚秒纳秒；纯函数拿不到时钟，由调用方注入）。
fn now_entropy() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0)
}

/// 表情标记解析（T 轮）：取第一个 `[[表情:N]]` 的 N，并从全文剥离全部标记（无目录时防泄漏）。
/// 返回 (first_n, 剥离后文本)。N 的目录有效性由调用方校验（越界丢弃）。
pub(crate) fn extract_sticker_marker(text: &str) -> (Option<u32>, String) {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\[\[表情:(\d{1,3})\]\]").unwrap());
    let first = re
        .captures(text)
        .and_then(|c| c[1].parse::<u32>().ok());
    let stripped = re.replace_all(text, "").to_string();
    (first, stripped)
}

/// X 轮：语气标记 `[[语气:...]]`（1..=40 字符）取第一个；无则 None。
/// UI-1 轮：提为 pub(crate)——调试对话台标记命中展示同源复用（严禁第二实现）。
pub(crate) fn extract_voice_tone(text: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\[\[语气:([^\]]{1,40})\]\]").unwrap());
    re.captures(text).map(|c| c[1].to_string())
}

/// X 轮：剥离全文所有 `[[语气:...]]` 标记（语音文本与降级文本、history 均不得含）。
pub(crate) fn strip_voice_tone(text: &str) -> String {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"\[\[语气:[^\]]{1,40}\]\]").unwrap());
    re.replace_all(text, "").to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use axum::{Json, Router};
    use axum::extract::Query;
    use base64::Engine as _;
    use crate::api::RestClient;
    use crate::modules::BuiltinModule;
    use crate::chat::chatlog::ChatlogWriter;
    use crate::chat::reply_window::WindowStore;
    use crate::chat::session::SessionManager;
    use crate::gateway::StatsHandle;
    use super::*;

    fn test_state(owner: Option<&str>, llm: bool) -> (Arc<AppState>, Arc<ModuleRegistry>) {
        let dir = std::env::temp_dir().join(format!("yuwo-hub-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: "http://127.0.0.1:1".into(),
            llm_api_key: if llm { "k".into() } else { String::new() },
            llm_model: "m".into(),
            owner_openid: owner.unwrap_or("").into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false,
            memory_extract_enabled: true,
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
        sticker_collect_enabled: true,
        };
        // V 轮实质修复：modules_dir 原为共享 /tmp/yuwo-hub-modules-dir（父目录 /tmp），
        // ModuleRegistry::new 会对父目录再开一个 ConfigRepo → 全部 hub 测试共享 /tmp/yuwo.db，
        // 并发迁移竞态损坏后 8 个测试恒炸（duplicate column name: description）。
        // 改为各自唯一目录的子目录，与共享 DB 脱钩。
        let mods_dir = std::env::temp_dir().join(format!("yuwo-hub-mods-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        std::fs::create_dir_all(&mods_dir).unwrap();
        let modules = ModuleRegistry::new(
            Arc::new(crate::store::ConfigRepo::open(mods_dir.to_str().unwrap()).unwrap()),
            {
                let m = mods_dir.join("modules");
                std::fs::create_dir_all(&m).unwrap();
                m
            },
        );
        let state = Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::new(Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into())))),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
            Arc::new(crate::stickers::Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(crate::chat::memory::MemoryService::new(Arc::clone(&store))),
            Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
            Arc::new(crate::bilibili::BiliClient::new()),
            Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ));
        (state, modules)
    }

    #[tokio::test]
    async fn hub_skips_empty_text_and_other_events() {
        // 冒烟级：Other 事件与空文本不 panic、不发送
        let (tx, rx) = broadcast::channel(8);
        let (state, modules) = test_state(Some("O"), false);
        let hub = Hub::new(state, modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::Other { event: "GROUP_ADD_ROBOT".into(), payload: serde_json::json!({}) });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "   "
            }))
            .unwrap(),
        )));
        // 关闭通道让 run 退出
        drop(tx);
        tokio::time::timeout(Duration::from_secs(3), h).await.expect("hub 应正常退出").unwrap();
    }

    #[tokio::test]
    async fn hub_time_line_in_system() {
        // AA 轮：主对话 system 末尾含时间行（"当前时间：" + "（周"）；提取/歌词调用不追加（语义隔离）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-time-line-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, _sent) = spawn_llm_and_send_mocks(serde_json::json!({ "memories": [], "person": [], "mood": {} }), "好嘞", None, false).await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(c2c_event("m1", "在吗"));
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if !llm_seen.lock().unwrap().is_empty() {
                break;
            }
        }
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let seen = llm_seen.lock().unwrap();
        let main_calls = seen
            .iter()
            .filter(|b| {
                let sys = b["messages"].as_array().and_then(|m| m.first()).and_then(|s| s["content"].as_str()).unwrap_or("");
                sys.contains("当前时间：")
            })
            .count();
        assert!(main_calls >= 1, "主对话 system 应含时间行: {main_calls}");
        // 主对话 system 的完整格式锚（"（周" 在时间行内）
        let first_main = seen.iter().find(|b| {
            let sys = b["messages"].as_array().and_then(|m| m.first()).and_then(|s| s["content"].as_str()).unwrap_or("");
            sys.contains("当前时间：")
        }).unwrap();
        let sys = first_main["messages"].as_array().and_then(|m| m.first()).and_then(|s| s["content"].as_str()).unwrap();
        assert!(sys.contains("（周"), "时间行应含中文星期: {sys}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_master_off_skips_message() {
        // GATE-D3：总开关关 → 不 chatlog、不记历史、不发送
        let (state, modules) = test_state(Some("O"), false);
        state.master.store(false, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "你好"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.sessions.len().await, 0, "总开关关不应建会话");
        // 8.2 绑定流程：总开关关时访问日志仍要记录（owner 已绑定场景为 allow）
        let log = state.access_log_snapshot().await;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].decision, "allow");
    }

    #[tokio::test]
    async fn hub_trial_on_blocks_send_but_records() {
        // GATE-D3：试运行开 → 不调用发送 API（LLM 未配置路径），assistant 入史、chatlog 带 trial
        let (state, modules) = test_state(Some("O"), false);
        state.trial.store(true, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "你好"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        // LLM 未配置 → 不回复；此处仅验证不 panic 且 access log 有 allow
        let log = state.access_log_snapshot().await;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].decision, "allow");
        assert_eq!(log[0].sender, "O");
    }

    #[tokio::test]
    async fn hub_trial_with_mock_llm() {
        // 遗留补测：mock LLM 返回 "咕|||咕"；trial on → 发送端请求数 0，assistant 入史 1 条
        use axum::routing::post;

        // mock LLM
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                Json(serde_json::json!({ "choices": [{ "message": { "content": "咕|||咕" } }] }))
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        // mock 发送端（QQ OpenAPI 替身）：记录 POST
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent_clone = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent_clone);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, send_app).await.unwrap() });

        // state：LLM 指向 mock；RestClient with_base 指向 mock 发送端
        let dir = std::env::temp_dir().join(format!("yuwo-hub-trial-{}", std::process::id()));
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: format!("http://{llm_addr}"),
            llm_api_key: "test-key-0123456789abcdef".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: true, // 试运行开
            memory_extract_enabled: true,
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
        sticker_collect_enabled: true,
        };
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("test-token").await;
        let modules = ModuleRegistry::new(
            Arc::new(crate::store::ConfigRepo::open(dir.join("mods").to_str().unwrap()).unwrap()),
            dir.join("modules"),
        );
        let state = Arc::new(AppState::new(
            cfg.clone(),
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::with_base(&format!("http://{send_addr}"), tokens)),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
            Arc::new(crate::stickers::Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(crate::chat::memory::MemoryService::new(Arc::clone(&store))),
            Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
            Arc::new(crate::bilibili::BiliClient::new()),
            Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ));

        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "说两句"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        // 断言：发送端 0 请求
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应真实发送");
        // assistant 已入 history（LLM 全文 1 条）
        let sess = state.sessions.get_or_create(&ChatId::C2c("O".into())).await;
        let history = sess.recent(10).await;
        assert_eq!(history.iter().filter(|m| m.role == Role::Assistant).count(), 1);
        // chatlog assistant 行带 trial:true
        let log = std::fs::read_to_string(dir.join("chatlog").join(chrono::Local::now().format("%Y-%m-%d").to_string() + ".jsonl")).unwrap();
        assert!(log.contains("\"trial\":true") || log.contains("\"trial\": true"), "chatlog 应含 trial 标记: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_cleaning_end_to_end() {
        // GATE-E3：mock LLM 返回含规则命中文本 → 发送端收到替换后文本
        use axum::routing::post;

        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(|| async {
                Json(serde_json::json!({ "choices": [{ "message": { "content": "咕咕来啦" } }] }))
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent_clone = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent_clone);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, send_app).await.unwrap() });

        let dir = std::env::temp_dir().join(format!("yuwo-hub-clean-{}", std::process::id()));
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: format!("http://{llm_addr}"),
            llm_api_key: "test-key-0123456789abcdef".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false, // 试运行关：真实走发送
            memory_extract_enabled: true,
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
        sticker_collect_enabled: true,
        };
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("test-token").await;
        let modules = ModuleRegistry::new(
            Arc::new(crate::store::ConfigRepo::open(dir.join("mods").to_str().unwrap()).unwrap()),
            dir.join("modules"),
        );
        let state = Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::with_base(&format!("http://{send_addr}"), tokens)),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
            Arc::new(crate::stickers::Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(crate::chat::memory::MemoryService::new(Arc::clone(&store))),
            Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
            Arc::new(crate::bilibili::BiliClient::new()),
            Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ));
        // 预置清洗规则：咕 → 呱（写文件即真相）
        state.policies.write_cleaning(r#"{"leak_guard":true,"replacements":[{"from":"咕","to":"呱","regex":false}]}"#).unwrap();

        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "说话"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let sends = sent.lock().unwrap();
        assert!(!sends.is_empty(), "应至少发送 1 条气泡");
        assert_eq!(sends[0]["content"], "呱呱来啦", "发送内容应为清洗后文本");
        assert_eq!(sends[0]["msg_seq"], 1);
        assert_eq!(sends[0]["msg_id"], "m1");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_command_short_circuit_e2e() {
        // GATE-G1/F-G3：/help 命令短路——发送端收到文本、LLM 请求数 0、chatlog 含 assistant 行
        use axum::routing::post;

        // mock 发送端
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent2 = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent2);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, send_app).await.unwrap() });

        // mock LLM：计数请求
        let llm_hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let llm_hits2 = Arc::clone(&llm_hits);
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(move || async move {
                llm_hits2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Json(serde_json::json!({
                    "choices": [{"message": {"content": "不应出现"}}]
                }))
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        let dir = std::env::temp_dir().join(format!("yuwo-cmd-e2e-{}", std::process::id()));
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: format!("http://{llm_addr}"),
            llm_api_key: "test-key-0123456789abcdef".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false,
            memory_extract_enabled: true,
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
            sticker_collect_enabled: true,
        };
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let modules = ModuleRegistry::new(Arc::clone(&store), dir.join("modules"));
        modules.register_builtin(BuiltinModule::PrefixCommand).await;
        let state = Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::with_base(&format!("http://{send_addr}"), tokens)),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
            Arc::new(crate::stickers::Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(crate::chat::memory::MemoryService::new(Arc::clone(&store))),
            Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
            Arc::new(crate::bilibili::BiliClient::new()),
            Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ));

        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "/help"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        // 断言：发送端收到 /help 文本
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1, "应发送 1 条命令回复");
        assert!(sends[0]["content"].as_str().unwrap().contains("可用命令"));
        // LLM 请求数 0
        assert_eq!(llm_hits.load(std::sync::atomic::Ordering::SeqCst), 0, "命令不应走 LLM");
        // chatlog 含 assistant 行
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap();
        assert!(log.contains("assistant") && log.contains("可用命令"), "chatlog 应有命令 assistant 行: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_injection_e2e_first_system() {
        // GATE-G1/F-G3：echo 插件注入 → mock LLM 收到的 messages 末条为 system 且含注入文本
        crate::logging::init();
        use axum::routing::post;

        let llm_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let llm_seen2 = Arc::clone(&llm_seen);
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| async move {
                llm_seen2.lock().unwrap().push(body);
                Json(serde_json::json!({
                    "choices": [{"message": {"content": "ok"}}]
                }))
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(|| async { Json(serde_json::json!({ "id": "x" })) }),
        );
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, send_app).await.unwrap() });

        let dir = std::env::temp_dir().join(format!("yuwo-inject-e2e-{}", std::process::id()));
        let modules_dir = dir.join("modules").join("echo");
        std::fs::create_dir_all(&modules_dir).unwrap();
        std::fs::write(modules_dir.join("module.json"), serde_json::json!({
            "id": "echo", "name": "echo", "version": "0.1.0", "entry": "echo_plugin", "enabled_by_default": true
        }).to_string()).unwrap();
        std::fs::copy(env!("CARGO_MANIFEST_DIR").to_string() + "/target/debug/echo_plugin", modules_dir.join("echo_plugin")).unwrap();

        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: format!("http://{llm_addr}"),
            llm_api_key: "test-key-0123456789abcdef".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false,
            memory_extract_enabled: true,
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
            sticker_collect_enabled: true,
        };
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let modules = ModuleRegistry::new(Arc::clone(&store), dir.join("modules"));
        modules.register_builtin(BuiltinModule::PrefixCommand).await;
        modules.scan_plugins().await;
        assert!(modules.is_enabled("echo").await, "scan 后 echo 应启用");
        let state = Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::with_base(&format!("http://{send_addr}"), tokens)),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
            Arc::new(crate::stickers::Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(crate::chat::memory::MemoryService::new(Arc::clone(&store))),
            Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
            Arc::new(crate::bilibili::BiliClient::new()),
            Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ));

        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        // 等 hub.run 进入 recv（广播无滞留重放：订阅前 send 会丢）
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "hello"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let probe = modules.collect_injections(&crate::modules::MsgCtx {
            chat_id: "c2c:O".into(), sender: "O".into(), text: "hello".into(),
        }).await;
        assert!(!probe.is_empty(), "直接探测 collect_injections 应有注入");
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let seen = llm_seen.lock().unwrap().clone();
        assert!(!seen.is_empty(), "LLM 应被调用");
        eprintln!("LLM SEEN: {seen:?}");
        // 找到主 exchange 的调用（system 含人格/边界；提取调用的 system 是"你是记忆提取器"）
        let main_call = seen
            .iter()
            .find(|b| {
                b["messages"].as_array().unwrap().first().unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .contains("鱼窝")
            })
            .expect("应有一轮主 exchange 调用");
        let msgs = main_call["messages"].as_array().unwrap();
        // I 轮：注入并入首条 system（build_system：心情→记忆→人格→边界）
        let first_system = msgs.first().unwrap();
        assert_eq!(first_system["role"], "system");
        assert!(first_system["content"].as_str().unwrap().contains("[echo-plugin 在场]"));
        // 边界文案必须在注入之后（遵从显著性顺序）
        let content = first_system["content"].as_str().unwrap();
        let inject_i = content.find("[echo-plugin 在场]").unwrap();
        let boundary_i = content.find("边界").unwrap_or(usize::MAX);
        assert!(inject_i < boundary_i, "注入应先于行为边界");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn slow_plugin_pre_llm_times_out() {
        // GATE-G1/F-G3：slow_plugin 10s 不应答 → collect_injections 3s 超时返回空，总耗时 <5s
        let dir = std::env::temp_dir().join(format!("yuwo-slow-e2e-{}", std::process::id()));
        let modules_dir = dir.join("modules").join("slow");
        std::fs::create_dir_all(&modules_dir).unwrap();
        std::fs::write(modules_dir.join("module.json"), serde_json::json!({
            "id": "slow", "name": "slow", "version": "0.1.0", "entry": "slow_plugin", "enabled_by_default": true
        }).to_string()).unwrap();
        std::fs::copy(env!("CARGO_MANIFEST_DIR").to_string() + "/target/debug/slow_plugin", modules_dir.join("slow_plugin")).unwrap();

        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let modules = ModuleRegistry::new(Arc::clone(&store), dir.join("modules"));
        modules.scan_plugins().await;
        modules.set_enabled("slow", true).await.unwrap();

        let started = std::time::Instant::now();
        let msg_ctx = crate::modules::MsgCtx { chat_id: "c2c:U1".into(), sender: "U1".into(), text: "hi".into() };
        let injects = modules.collect_injections(&msg_ctx).await;
        let elapsed = started.elapsed();
        assert!(injects.is_empty(), "超时应返回空");
        assert!(elapsed < Duration::from_secs(5), "3s 超时应生效，实际 {elapsed:?}");
        // 清理：kill 插件
        modules.set_enabled("slow", false).await.unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 构造纯图片 C2C 事件（content 空、附件指向 mock 图片服务器）。
    fn image_event(msg_id: &str, url: &str) -> DispatchEvent {
        DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": msg_id,
                "author": { "user_openid": "O" },
                "content": "",
                "attachments": [ { "url": url, "content_type": "image/png" } ]
            }))
            .unwrap(),
        ))
    }

    /// 启动 mock 图片服务器，返回基地址。
    async fn spawn_image_server() -> String {
        const TINY_PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let app = Router::new().route(
            "/img.png",
            axum::routing::get(|| async {
                ([(axum::http::header::CONTENT_TYPE, "image/png")], TINY_PNG.to_vec())
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}/img.png")
    }

    #[tokio::test]
    async fn hub_deny_user_image_not_collected() {
        // H-G1：未绑定（陌生人）私聊纯图 → 不收集（sticker_count==0），访问日志含 deny
        let img_url = spawn_image_server().await;
        let (state, modules) = test_state(None, false); // owner 未绑定
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(image_event("m1", &img_url));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.store.sticker_count(), 0, "未授权用户图片不应收集");
        let log = state.access_log_snapshot().await;
        assert!(log.iter().any(|e| e.decision == "deny"), "应有 deny 条目");
    }

    #[tokio::test]
    async fn hub_allow_user_pure_image_collected() {
        // H-G1：owner 私聊纯图 → 收集 1 张；空文本消息不落 chatlog（既有语义）
        let img_url = spawn_image_server().await;
        let (state, modules) = test_state(Some("O"), false);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(image_event("m1", &img_url));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.store.sticker_count(), 1, "owner 纯图应收集");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir_of(&state).await.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(!log.contains("m1"), "空文本消息不应落 chatlog");
    }

    #[tokio::test]
    async fn hub_master_off_image_not_collected() {
        // H-G1：master off + owner 纯图 → 不收集
        let img_url = spawn_image_server().await;
        let (state, modules) = test_state(Some("O"), false);
        state.master.store(false, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(image_event("m1", &img_url));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.store.sticker_count(), 0, "停机状态不应收集");
    }

    async fn dir_of(state: &Arc<AppState>) -> std::path::PathBuf {
        std::path::PathBuf::from(state.cfg.read().await.data_dir.clone())
    }

    #[tokio::test]
    async fn hub_meme_send_e2e() {
        // H-G2：/meme 富媒体端到端——files 上传（file_type=1/base64/srv_send_msg=false）
        // → messages 发送（msg_type=7、file_info 透传、msg_id/msg_seq），messages_sent +1
        use axum::routing::post;

        // 1) mock files 端点：记录请求并返回 file_info
        let files_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let files_seen2 = Arc::clone(&files_seen);
        let files_app = Router::new().route(
            "/v2/users/{openid}/files",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&files_seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({ "file_info": "FI123", "file_uuid": "u1", "ttl": 3600 }))
                }
            }),
        );

        // 2) mock messages 端点：记录发送
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent2 = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent2);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        // 3) 合并 mock（files + messages 同 server）
        let combined = Router::new().merge(files_app).merge(send_app);
        let combined_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let combined_addr = combined_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(combined_listener, combined).await.unwrap() });
        let dir = std::env::temp_dir().join(format!("yuwo-meme-e2e-{}", std::process::id()));
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: "http://127.0.0.1:1".into(),
            llm_api_key: "test-key-0123456789abcdef".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false,
            memory_extract_enabled: true,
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
            sticker_collect_enabled: true,
        };
        let modules = ModuleRegistry::new(Arc::clone(&store), dir.join("modules"));
        modules.register_builtin(BuiltinModule::PrefixCommand).await;
        let state = Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::with_base(&format!("http://{combined_addr}"), tokens)),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
            Arc::new(crate::stickers::Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(crate::chat::memory::MemoryService::new(Arc::clone(&store))),
            Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
            Arc::new(crate::bilibili::BiliClient::new()),
            Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ));
        // 预置表情：真实 PNG 字节写入 stickers/ + 入库
        const TINY_PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        use sha2::Digest as _;
        let mut hasher = sha2::Sha256::default();
        hasher.update(TINY_PNG);
        let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let sdir = dir.join("stickers");
        std::fs::create_dir_all(&sdir).unwrap();
        std::fs::write(sdir.join(format!("{hash}.png")), TINY_PNG).unwrap();
        store.sticker_insert(&hash, "png", TINY_PNG.len() as i64, "c2c:O", "O", 1);

        // 4) 投递 /meme
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "O" }, "content": "/meme"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        // 5) 断言：files 上传 1 次（file_type=1/base64 可解码/srv_send_msg=false）
        let files = files_seen.lock().unwrap();
        assert_eq!(files.len(), 1, "应上传一次");
        assert_eq!(files[0]["file_type"], 1);
        assert_eq!(files[0]["srv_send_msg"], false);
        let b64 = files[0]["file_data"].as_str().unwrap();
        use base64::Engine as _;
        let decoded = base64::engine::general_purpose::STANDARD.decode(b64).expect("file_data 应为合法 base64");
        assert!(!decoded.is_empty());
        // 6) messages 发送 1 次：msg_type=7、file_info 透传、msg_id/msg_seq
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1, "应发送 1 条富媒体");
        assert_eq!(sends[0]["msg_type"], 7);
        assert_eq!(sends[0]["media"]["file_info"], "FI123", "file_info 应透传");
        assert_eq!(sends[0]["msg_id"], "m1");
        assert_eq!(sends[0]["msg_seq"], 1);
        // messages_sent +1
        assert_eq!(state.stats.get().messages_sent, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_deny_logs_access_entry() {
        // 访问日志：deny 后含完整 openid
        let (state, modules) = test_state(Some("O"), false);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), modules);
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1", "author": { "user_openid": "STRANGER123" }, "content": "你好"
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let log = state.access_log_snapshot().await;
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].decision, "deny");
        assert_eq!(log[0].sender, "STRANGER123");
        assert_eq!(log[0].chat_id, "c2c:STRANGER123");
    }

    /// 语音/提取 e2e 公共装配：mock LLM（按 system 内容分流：含"记忆提取器"→提取 JSON；
    /// 含"歌词作者"且 lyric 有预设 → 预设歌词（lyric_fail 时返回 500 模拟生成失败）；否则对话文本）
    /// mock 发送端（记录 POST）。返回 (llm_base, send_base, llm_seen, sent)。
    /// lyric 参数为 Q 轮翻唱测试扩展（既有用法一律传 None，语义零漂移）。
    pub(crate) async fn spawn_llm_and_send_mocks(
        extract_json: serde_json::Value,
        chat_content: &str,
        lyric: Option<&str>,
        lyric_fail: bool,
    ) -> (String, String, Arc<std::sync::Mutex<Vec<serde_json::Value>>>, Arc<std::sync::Mutex<Vec<serde_json::Value>>>) {
        use axum::routing::post;
        let llm_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let llm_seen2 = Arc::clone(&llm_seen);
        let extract = extract_json.clone();
        let content = chat_content.to_string();
        let lyric = lyric.map(str::to_string);
        let lyric_fail2 = lyric_fail;
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&llm_seen2);
                let extract = extract.clone();
                let content = content.clone();
                let lyric = lyric.clone();
                let lyric_fail = lyric_fail2;
                async move {
                    let sys = body["messages"]
                        .as_array()
                        .and_then(|m| m.first())
                        .and_then(|s| s["content"].as_str())
                        .unwrap_or("")
                        .to_string();
                    let is_extractor = sys.contains("记忆提取器");
                    seen.lock().unwrap().push(body);
                    if sys.contains("歌词作者") {
                        if lyric_fail {
                            return (
                                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                                Json(serde_json::json!({ "error": { "message": "mock lyric fail" } })),
                            );
                        }
                        let text = lyric.clone().unwrap_or_default();
                        return (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({ "choices": [{ "message": { "content": text } }] })),
                        );
                    }
                    let reply = if is_extractor { extract.to_string() } else { content.clone() };
                    (
                        axum::http::StatusCode::OK,
                        Json(serde_json::json!({ "choices": [{ "message": { "content": reply } }] })),
                    )
                }
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent_users = Arc::clone(&sent);
        let sent_groups = Arc::clone(&sent);
        let send_app = Router::new()
            .route(
                "/v2/users/{openid}/messages",
                post(move |Json(body): Json<serde_json::Value>| {
                    let sent = Arc::clone(&sent_users);
                    async move {
                        sent.lock().unwrap().push(body);
                        Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            )
            .route(
                "/v2/groups/{openid}/messages",
                post(move |Json(body): Json<serde_json::Value>| {
                    let sent = Arc::clone(&sent_groups);
                    async move {
                        sent.lock().unwrap().push(body);
                        Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            );
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, send_app).await.unwrap() });
        (format!("http://{llm_addr}"), format!("http://{send_addr}"), llm_seen, sent)
    }

    /// 完整 AppState（自定义 cfg 覆盖），与 test_state 同构但 llm_base/send_base 可指向 mock。
    /// app_secret 固定为长随机测试值（泄漏防护/清洗断言用）。
    /// files 端点 mock 合并进 send_base server（语音/表情上传断言用），返回 files_seen 记录。
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn test_state_full(
        dir: std::path::PathBuf,
        llm_base: String,
        send_base: String,
        trial: bool,
        voice: Option<Arc<dyn crate::chat::tts::VoiceSynth>>,
    ) -> (Arc<AppState>, Arc<ModuleRegistry>) {
        let store = Arc::new(crate::store::ConfigRepo::open(dir.to_str().unwrap()).unwrap());
        let cfg = crate::config::Config {
            app_id: "a".into(),
            app_secret: "appsec-Qq7Xk9Lm2Vb8Nz4Rt6Yw1Pd3Fg5Hj0Aa".into(),
            listen_addr: String::new(),
            data_dir: dir.to_str().unwrap().into(),
            llm_base_url: llm_base,
            llm_api_key: "test-key-0123456789abcdef".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: trial,
            memory_extract_enabled: true,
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
            sticker_collect_enabled: true,
        };
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let modules = ModuleRegistry::new(Arc::clone(&store), dir.join("modules"));
        modules.register_builtin(BuiltinModule::PrefixCommand).await;
        let voice_svc: Arc<crate::chat::tts::TtsService> = match voice {
            Some(s) => Arc::new(crate::chat::tts::TtsService::new(s)),
            None => Arc::new(crate::chat::tts::TtsService::new(std::sync::Arc::new(crate::chat::tts::UnimplementedSynth))),
        };
        let state = Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::with_base(&send_base, tokens)),
            Arc::clone(&store),
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
            Arc::new(crate::stickers::Collector::new(Arc::clone(&store), dir.to_str().unwrap())),
            Arc::new(crate::chat::memory::MemoryService::new(Arc::clone(&store))),
            voice_svc,
            Arc::new(crate::bilibili::BiliClient::new()),
            Arc::new(crate::chat::imagegen::ImageGenService::new(std::sync::Arc::new(crate::chat::imagegen::OpenAiImagesGen::new()))),
        ));
        (state, modules)
    }

    pub(crate) fn c2c_event(msg_id: &str, content: &str) -> DispatchEvent {
        DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": msg_id, "author": { "user_openid": "O" }, "content": content
            }))
            .unwrap(),
        ))
    }

    #[tokio::test]
    async fn hub_memory_extraction_e2e() {
        // I 轮补测：正常 exchange（trial off）→ 后台提取跑 → memory_count==1 且内容命中、mood valence > 0
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-extract-e2e-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, _sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":["主人喜欢喝冰美式"],"mood":{"valence":0.6,"energy":0.8}}),
            "好嘞",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "我今天喝了冰美式"));
        // 轮询 ≤1.5s 等后台提取落库
        let mut ok = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if state.store.memory_count() == 1 {
                ok = true;
                break;
            }
        }
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(ok, "1.5s 内应提取入库 1 条");
        let (_, items) = state.store.memory_search(Some("c2c:O"), None, 10, 0);
        assert_eq!(items.len(), 1);
        assert!(items[0].content.contains("冰美式"), "内容应含 冰美式: {}", items[0].content);
        let (v, _e) = state.get_mood().await;
        assert!(v > 0.0, "mood valence 应 > 0，实际 {v}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_extraction_cleansing() {
        // 提取返回的 memory 含 app_secret 字面量 → 入库内容应为 [已脱敏]
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-extract-clean-{}", std::process::id()));
        let secret = "appsec-Qq7Xk9Lm2Vb8Nz4Rt6Yw1Pd3Fg5Hj0Aa";
        let (llm_base, send_base, _llm_seen, _sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[format!("密钥是{secret}")],"mood":{"valence":0.0,"energy":0.5}}),
            "好",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        assert_eq!(state.cfg.read().await.app_secret, secret, "预置 app_secret 应为测试值");
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "记一下"));
        let mut ok = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if state.store.memory_count() == 1 {
                ok = true;
                break;
            }
        }
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(ok, "提取应入库 1 条");
        let (_, items) = state.store.memory_search(Some("c2c:O"), None, 10, 0);
        assert!(!items[0].content.contains(secret), "入库内容不得含明文 secret: {}", items[0].content);
        assert!(items[0].content.contains("[已脱敏]"), "应替换为 [已脱敏]: {}", items[0].content);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_trial_no_extraction() {
        // trial on → 不真实发送、不跑提取 → memory_count 不变（0）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-extract-trial-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":["不该出现"],"mood":{"valence":0.9,"energy":0.9}}),
            "好",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, true, None).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "试试试运行"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.store.memory_count(), 0, "试运行不应提取记忆");
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应真实发送");
        // assistant 已入史（trial 分支）
        let sess = state.sessions.get_or_create(&ChatId::C2c("O".into())).await;
        assert_eq!(sess.recent(10).await.iter().filter(|m| m.role == Role::Assistant).count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 轮询等待 extractor_calls 达到目标次数（≤3s；正路径 fire-and-forget 需等触发，消除固定 sleep 的 flaky）。
    async fn wait_extractor_calls(seen: &std::sync::Mutex<Vec<serde_json::Value>>, target: usize) -> bool {
        for _ in 0..60 {
            if extractor_calls(seen) >= target {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        extractor_calls(seen) >= target
    }

    /// 统计 llm_seen 中「记忆提取器」调用次数（gate 跳过后不调 LLM，此为最干净观测量）。
    fn extractor_calls(seen: &std::sync::Mutex<Vec<serde_json::Value>>) -> usize {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|b| {
                b["messages"]
                    .as_array()
                    .and_then(|m| m.first())
                    .and_then(|s| s["content"].as_str())
                    .unwrap_or("")
                    .contains("记忆提取器")
            })
            .count()
    }

    /// 群放行 + 驱动一条群消息 + 等提取窗口，返回 state。
    async fn drive_group_message(
        dir: &std::path::Path,
        llm_base: &str,
        send_base: &str,
    ) -> (Arc<AppState>, Arc<ModuleRegistry>, tokio::task::JoinHandle<()>, tokio::sync::broadcast::Sender<DispatchEvent>) {
        let (state, modules) = test_state_full(dir.to_path_buf(), llm_base.into(), send_base.into(), false, None).await;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        (state, modules, h, tx)
    }

    #[tokio::test]
    async fn hub_extract_scope_default_zero_drift() {
        // 默认空串（零漂移锚）：群成员非 owner → 提取照常跑（extractor LLM 被调用 1 次）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-scope-default-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, _sent) =
            crate::chat::hub::tests::spawn_llm_and_send_mocks(serde_json::json!({"memories":[],"mood":{"valence":0.0,"energy":0.0}}), "好", None, false).await;
        let (state, _m, h, tx) = drive_group_message(&dir, &llm_base, &send_base).await;
        assert_eq!(state.store.get_raw("memory_extract_scope"), None, "默认未设 scope");
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "MEM1", "你好"));
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(wait_extractor_calls(&llm_seen, 1).await, "默认 scope：群成员提取应照常（extractor 调 1 次），实际 {}", extractor_calls(&llm_seen));
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 轮询等待 llm_seen 出现「主对话」LLM 调用（system 不含「记忆提取器」，证明管线已跑到 LLM 主调用）。
    async fn wait_main_call(seen: &std::sync::Mutex<Vec<serde_json::Value>>) -> bool {
        for _ in 0..60 {
            let main = seen.lock().unwrap().iter().filter(|b| {
                let sys = b["messages"].as_array().and_then(|m| m.first()).and_then(|s| s["content"].as_str()).unwrap_or("");
                !sys.is_empty() && !sys.contains("记忆提取器")
            }).count();
            if main >= 1 {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    #[tokio::test]
    async fn hub_extract_scope_owner_only_group_skip() {
        // owner_only + 群成员非 owner → 跳过提取。先证明管线跑通（主 LLM 被调 1 次），
        // 再断言 extractor 0 次（gate 在 LLM 前阻断 spawn）——"提取被跳"而非"消息未处理"。
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-scope-owneronly-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, _sent) =
            crate::chat::hub::tests::spawn_llm_and_send_mocks(serde_json::json!({"memories":["该跳过"],"mood":{"valence":0.0,"energy":0.0}}), "好", None, false).await;
        let (state, _m, h, tx) = drive_group_message(&dir, &llm_base, &send_base).await;
        state.store.set_raw("memory_extract_scope", "owner_only").unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "MEM1", "你好"));
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(wait_main_call(&llm_seen).await, "管线应跑到主 LLM 调用（消息被处理）");
        assert_eq!(extractor_calls(&llm_seen), 0, "owner_only 下群成员应跳过提取（extractor 0 次）");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_extract_scope_owner_only_owner_allows() {
        // owner_only + 群内 owner 发言（sender==owner）→ 提取照常跑（extractor 1 次）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-scope-ownerok-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, _sent) =
            crate::chat::hub::tests::spawn_llm_and_send_mocks(serde_json::json!({"memories":[],"mood":{"valence":0.0,"energy":0.0}}), "好", None, false).await;
        let (state, _m, h, tx) = drive_group_message(&dir, &llm_base, &send_base).await;
        state.store.set_raw("memory_extract_scope", "owner_only").unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "O", "你好"));
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(wait_extractor_calls(&llm_seen, 1).await, "owner_only 下 owner 群发言提取应照常（extractor 调 1 次），实际 {}", extractor_calls(&llm_seen));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_remember_command() {        // /remember：收到"已记住"、count==1、LLM 0 请求；重复 → "这条我已经记过了"、count 仍 1
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-remember-e2e-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/remember 今天吃了火锅"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(sent.lock().unwrap().len(), 1, "第一次应回复 1 条");
        assert_eq!(sent.lock().unwrap()[0]["content"], "已记住");
        assert_eq!(state.store.memory_count(), 1);
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "命令不应走 LLM");
        // 重复投递同内容
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m2", "/remember 今天吃了火锅"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 2, "第二次应再回复 1 条");
        assert_eq!(sends[1]["content"], "这条我已经记过了");
        assert_eq!(state.store.memory_count(), 1, "重复不新增");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_person_extraction_e2e() {
        // L 轮：提取返回 person 数组 → 按 user_openid 入库；LLM 调用次数不变（仍一次提取调用）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-person-extract-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, _sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({
                "memories":[],
                "person":["主人自称大肥鱼", "长".repeat(250)],
                "mood":{"valence":0.3,"energy":0.6}
            }),
            "知道啦",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "我叫大肥鱼，最喜欢吃虾"));
        let mut ok = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if state.store.person_count() == 2 {
                ok = true;
                break;
            }
        }
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(ok, "person 应入库 2 条");
        let (total, items) = state.store.person_search(Some("O"), None, 10, 0);
        assert_eq!(total, 2);
        assert!(items.iter().any(|x| x.content.contains("大肥鱼")));
        // 250 字超长元素 → 截断 ≤200（L-c1 迁移自 tolerant 测试）
        assert!(items.iter().any(|x| x.content.starts_with("长长长") && x.content.chars().count() == 200), "超长应截断为 200 字");
        // 提取调用次数不变：主 exchange 1 次 + 提取 1 次 = 2 次（person 合并进同一次提取）
        let calls = llm_seen.lock().unwrap().len();
        assert_eq!(calls, 2, "LLM 应恰好 2 次调用（1 主 exchange + 1 提取），实际 {calls}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_person_extraction_tolerant() {
        // person 缺失 → 跳过；非字符串元素（123）→ 跳过；含 secret → 清洗为 [已脱敏]（L-c1：恰好入库 1 条）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-person-tol-{}", std::process::id()));
        let secret = "appsec-Qq7Xk9Lm2Vb8Nz4Rt6Yw1Pd3Fg5Hj0Aa";
        let (llm_base, send_base, _llm_seen, _sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({
                "memories":[],
                "person":[123, format!("密钥{secret}")],
                "mood":{"valence":0.0,"energy":0.5}
            }),
            "好",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        assert_eq!(state.cfg.read().await.app_secret, secret);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "说点个人信息"));
        let mut ok = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if state.store.person_count() >= 1 {
                ok = true;
                break;
            }
        }
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(ok, "清洗后的 person 应入库");
        let (_, items) = state.store.person_search(Some("O"), None, 10, 0);
        // 恰好 1 条：123 非字符串被跳过，仅 secret 条目经清洗入库
        assert_eq!(items.len(), 1, "非字符串跳过 + secret 清洗后应恰好 1 条: {:?}", items);
        assert!(!items[0].content.contains(secret), "不得含明文 secret: {}", items[0].content);
        assert!(items[0].content.contains("[已脱敏]"), "secret 应脱敏: {}", items[0].content);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_person_injection_e2e() {
        // 注入顺序：person 块在 system 中出现且含"关于当前用户的记忆"标记；位置在人格之前
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-person-inject-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, _sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "好的",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        // 预置该用户人物记忆
        state.store.person_insert("主人自称大肥鱼", "O", 1.0, crate::chat::memory::now_secs());
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "你还记得我吗"));
        tokio::time::sleep(Duration::from_millis(1000)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let seen = llm_seen.lock().unwrap();
        let main_call = seen
            .iter()
            .find(|b| {
                b["messages"].as_array().unwrap().first().unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .contains("鱼窝")
            })
            .expect("应有主 exchange 调用");
        let sys = main_call["messages"][0]["content"].as_str().unwrap();
        assert!(sys.contains("关于当前用户的记忆"), "system 应含人物记忆块: {sys}");
        assert!(sys.contains("大肥鱼"), "应含人物事实: {sys}");
        // 顺序：person 标记在 人格（鱼窝）之前
        let person_i = sys.find("关于当前用户的记忆").unwrap();
        let persona_i = sys.find("鱼窝").unwrap();
        assert!(person_i < persona_i, "人物记忆应在人格之前");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 语音 e2e 公共装配：files+messages 合并 mock server；返回 (send_base, files_seen, sent)。
    async fn spawn_files_and_send_mocks() -> (String, Arc<std::sync::Mutex<Vec<serde_json::Value>>>, Arc<std::sync::Mutex<Vec<serde_json::Value>>>) {
        use axum::routing::post;
        let files_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let files_seen2 = Arc::clone(&files_seen);
        let files_app = Router::new().route(
            "/v2/users/{openid}/files",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&files_seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({ "file_info": "VFI1", "file_uuid": "u1", "ttl": 3600 }))
                }
            }),
        );
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent2 = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent2);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        let combined = Router::new().merge(files_app).merge(send_app);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, combined).await.unwrap() });
        (format!("http://{addr}"), files_seen, sent)
    }

    /// 测试合成器：返回固定 mp3 字节，记录调用。
    struct VoiceFakeSynth {
        calls: std::sync::Mutex<Vec<(String, String, String)>>,
        fail: bool,
    }

    impl VoiceFakeSynth {
        fn new(fail: bool) -> Self {
            Self { calls: std::sync::Mutex::new(Vec::new()), fail }
        }
    }

    impl crate::chat::tts::VoiceSynth for VoiceFakeSynth {
        fn synthesize<'a>(
            &'a self,
            text: &'a str,
            voice: &'a str,
            rate: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
            Box::pin(async move {
                self.calls.lock().unwrap().push((text.to_string(), voice.to_string(), rate.to_string()));
                if self.fail {
                    Err("合成失败（测试注入）".to_string())
                } else {
                    Ok(b"fake-voice-mp3".to_vec())
                }
            })
        }
    }

    #[tokio::test]
    async fn hub_voice_e2e() {
        // /voice 你好 → files 上传 file_type=3/voice.mp3/base64 可解码 → messages msg_type=7/file_info 透传
        crate::logging::init();
        let (send_base, files_seen, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-e2e-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, Some(Arc::new(VoiceFakeSynth::new(false)))).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/voice 你好呀鱼窝"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        // files 断言：file_type=3、file_name=voice.mp3、base64 可解码回固定字节
        let files = files_seen.lock().unwrap();
        assert_eq!(files.len(), 1, "应上传一次语音");
        assert_eq!(files[0]["file_type"], 3, "file_type 应为 3（语音）");
        assert_eq!(files[0]["file_name"], "voice.mp3");
        assert_eq!(files[0]["srv_send_msg"], false);
        use base64::Engine as _;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(files[0]["file_data"].as_str().unwrap())
            .expect("file_data 应为合法 base64");
        assert_eq!(decoded, b"fake-voice-mp3");
        // messages 断言：msg_type=7、file_info 透传、msg_id/msg_seq
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1, "应发送 1 条语音条");
        assert_eq!(sends[0]["msg_type"], 7);
        assert_eq!(sends[0]["media"]["file_info"], "VFI1");
        assert_eq!(sends[0]["msg_id"], "m1");
        assert_eq!(sends[0]["msg_seq"], 1);
        assert_eq!(state.stats.get().messages_sent, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_too_long_no_tts() {
        // /voice + 301 字 → 文本提示，不走 TTS（synth 0 调用）
        crate::logging::init();
        let (send_base, files_seen, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-long-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, Some(Arc::new(VoiceFakeSynth::new(false)))).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let long = "字".repeat(301);
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", &format!("/voice {long}")));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(files_seen.lock().unwrap().len(), 0, "超长不应走 TTS/上传");
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "太长了，短一点我再念");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_disabled_hint() {
        // voice_enabled=false → "语音功能未开启"，不合成不上传
        crate::logging::init();
        let (send_base, files_seen, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-off-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, Some(Arc::new(VoiceFakeSynth::new(false)))).await;
        state.cfg.write().await.voice_enabled = false;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/voice 你好"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(files_seen.lock().unwrap().len(), 0, "未开启不应上传");
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "语音功能未开启，可在面板开启");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_synth_fail_fallback_text() {
        // 合成失败 → 降级文字 "语音合成失败，稍后再试"，无 files/messages 富媒体
        crate::logging::init();
        let (send_base, files_seen, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-fail-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, Some(Arc::new(VoiceFakeSynth::new(true)))).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/voice 你好"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(files_seen.lock().unwrap().len(), 0, "合成失败不应上传");
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "语音合成失败，稍后再试");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_trial_blocked() {
        // trial on → /voice 被拦截：0 请求（无 files 无 messages），chatlog trial 行 [voice]
        crate::logging::init();
        let (send_base, files_seen, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-trial-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, true, Some(Arc::new(VoiceFakeSynth::new(false)))).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/voice 你好"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(files_seen.lock().unwrap().len(), 0, "试运行不应上传");
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应发送");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[voice]") && log.contains("\"trial\":true"), "chatlog 应有 trial [voice] 行: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- X 轮：概率语音气泡 ----------

    #[test]
    fn chat_voice_roll_matrix() {
        // GATE-X2：0 恒假（零漂移生命线）；100 恒真；50/1 定点
        for e in [0u32, 1, 49, 50, 99, 100, 137, u32::MAX] {
            assert!(!super::chat_voice_roll(0, e), "probability=0 应恒假 entropy={e}");
            assert!(super::chat_voice_roll(100, e), "probability=100 应恒真 entropy={e}");
        }
        assert!(super::chat_voice_roll(50, 49), "49%100=49 < 50 → 命中");
        assert!(!super::chat_voice_roll(50, 50), "50%100=50 !< 50 → 不命中");
        assert!(super::chat_voice_roll(50, 137), "137%100=37 < 50 → 命中");
        assert!(!super::chat_voice_roll(50, 150), "150%100=50 → 不命中");
        assert!(super::chat_voice_roll(1, 0), "probability=1 时 entropy%100==0 命中");
        assert!(!super::chat_voice_roll(1, 99), "probability=1 时 99 不命中");
    }

    /// X 轮：LLM 固定回 reply（记录 seen）+ files/messages 合并 mock。
    /// 返回 (llm_base, send_base, llm_seen, files_seen, sent)。
    async fn spawn_chat_voice_mocks(
        reply: &str,
    ) -> (
        String,
        String,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
    ) {
        use axum::routing::post;
        let reply = reply.to_string();
        let llm_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let llm_seen2 = Arc::clone(&llm_seen);
        let reply2 = reply.clone();
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&llm_seen2);
                let reply = reply2.clone();
                async move {
                    let sys = body["messages"]
                        .as_array()
                        .and_then(|m| m.first())
                        .and_then(|s| s["content"].as_str())
                        .unwrap_or("");
                    seen.lock().unwrap().push(body.clone());
                    if sys.contains("记忆提取器") {
                        return Json(serde_json::json!({ "choices": [{ "message": { "content": "{\"memories\":[],\"person\":[],\"mood\":{\"valence\":0.0,\"energy\":0.5}}" } }] }));
                    }
                    Json(serde_json::json!({ "choices": [{ "message": { "content": reply } }] }))
                }
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        let files_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let files_seen2 = Arc::clone(&files_seen);
        let files_app = Router::new().route(
            "/v2/users/{openid}/files",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&files_seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({ "file_info": "VFI1", "file_uuid": "u1", "ttl": 3600 }))
                }
            }),
        );
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent2 = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent2);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        let combined = Router::new().merge(files_app).merge(send_app);
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, combined).await.unwrap() });
        (
            format!("http://{llm_addr}"),
            format!("http://{send_addr}"),
            llm_seen,
            files_seen,
            sent,
        )
    }

    #[tokio::test]
    async fn hub_voice_bubble_e2e() {
        // GATE-X2：prob=100 → system 含语音指令行；LLM 回 "[[语气:轻快]]\n晚安啦鱼窝" →
        // VoiceFakeSynth 恰 1 次 text=="晚安啦鱼窝"（标记剥离）rate==voice_rate；files 1×file_type=3/chat.mp3；
        // messages 1×msg_type=7；stats 1；history=="晚安啦鱼窝"；chatlog 含 [voice]；无任何发送含 [[语气。
        crate::logging::init();
        let (llm_base, send_base, llm_seen, files_seen, sent) =
            spawn_chat_voice_mocks("[[语气:轻快]]\n晚安啦鱼窝").await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-bubble-{}", std::process::id()));
        let synth = Arc::new(VoiceFakeSynth::new(false));
        let (state, modules) =
            test_state_full(dir.clone(), llm_base, send_base, false, Some(Arc::clone(&synth) as _)).await;
        state.cfg.write().await.chat_voice_probability = 100;
        let expected_rate = state.cfg.read().await.voice_rate.clone();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "晚安"));
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        // history == "晚安啦鱼窝"（不存语气标记）——先做 await，再锁 guard 断言（避免跨 await 持锁）
        let sess = state.sessions.get_or_create(&ChatId::C2c("O".into())).await;
        let hist = sess.recent(10).await;
        let last = hist
            .iter()
            .rev()
            .find(|m| m.role == Role::Assistant)
            .map(|m| m.content.clone())
            .expect("应有 assistant 历史");
        // system 含指令行
        {
            let seen = llm_seen.lock().unwrap();
            let main_call = seen
                .iter()
                .find(|b| {
                    b["messages"].as_array().unwrap().first().unwrap()["content"]
                        .as_str()
                        .unwrap()
                        .contains("鱼窝")
                })
                .expect("应有主对话调用");
            assert!(
                main_call["messages"][0]["content"].as_str().unwrap().contains("本轮以语音条回复"),
                "voice_mode system 应含语音指令行"
            );
        }
        // synth 恰 1 次（text 剥离语气标记、rate 传 voice_rate）
        {
            let calls = synth.calls.lock().unwrap();
            assert_eq!(calls.len(), 1, "应恰合成 1 次");
            assert_eq!(calls[0].0, "晚安啦鱼窝", "语气标记应剥离: {:?}", calls[0].0);
            assert_eq!(calls[0].2, expected_rate, "rate 应为 cfg.voice_rate");
        }
        // files 1× file_type=3 chat.mp3
        {
            let files = files_seen.lock().unwrap();
            assert_eq!(files.len(), 1, "应上传 1 条语音");
            assert_eq!(files[0]["file_type"], 3);
            assert_eq!(files[0]["file_name"], "chat.mp3");
        }
        // messages 1× msg_type=7，无 [[语气
        {
            let sends = sent.lock().unwrap();
            assert_eq!(sends.len(), 1, "应发 1 条语音条");
            assert_eq!(sends[0]["msg_type"], 7);
            for s in sends.iter() {
                assert!(!s.to_string().contains("[[语气"), "任何发送不得含 [[语气: {s}");
            }
        }
        assert_eq!(state.stats.get().messages_sent, 1);
        assert_eq!(last, "晚安啦鱼窝", "history 应为剥离语气后文字");
        // chatlog 含 [voice]
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[voice]"), "chatlog 应含 [voice]: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_strips_hallucinated_tool_markers() {
        // Z 轮 Y 收尾（4.2）：voice 模式 prob=100 + LLM 回 "[[语气:轻快]]\n[[tool:meme]]哈哈" →
        // TTS 文本恰 "哈哈"（语气 + 幻觉工具标记全剥）；任何发送无 [[tool / [[语气；history 亦无标记。
        crate::logging::init();
        let (llm_base, send_base, _llm_seen, _files_seen, sent) =
            spawn_chat_voice_mocks("[[语气:轻快]]\n[[tool:meme]]哈哈").await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-tool-strip-{}", std::process::id()));
        let synth = Arc::new(VoiceFakeSynth::new(false));
        let (state, modules) =
            test_state_full(dir.clone(), llm_base, send_base, false, Some(Arc::clone(&synth) as _)).await;
        state.cfg.write().await.chat_voice_probability = 100;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "你好"));
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        // TTS 恰 1 次且文本 = "哈哈"（语气与工具标记均剥离）
        let calls = synth.calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "应恰合成 1 次: {calls:?}");
        assert_eq!(calls[0].0, "哈哈", "TTS 文本应只余纯文字: {:?}", calls[0].0);
        drop(calls);
        // 任何发送无工具/语气标记
        let sends = sent.lock().unwrap();
        assert!(!sends.is_empty(), "应发出语音条");
        for s in sends.iter() {
            assert!(!s.to_string().contains("[[tool"), "发送不得含 [[tool: {s}");
            assert!(!s.to_string().contains("[[语气"), "发送不得含 [[语气: {s}");
        }
        drop(sends);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_degrade_on_synth_fail() {
        // GATE-X2：prob=100 + FakeSynth fail → 0 files、文本气泡 2 条（"晚安啦|||吃了吗"）、
        // chatlog 无 [voice]、history 全文。
        crate::logging::init();
        let (llm_base, send_base, _llm_seen, files_seen, sent) =
            spawn_chat_voice_mocks("晚安啦|||吃了吗").await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-degrade-{}", std::process::id()));
        let synth = Arc::new(VoiceFakeSynth::new(true));
        let (state, modules) =
            test_state_full(dir.clone(), llm_base, send_base, false, Some(Arc::clone(&synth) as _)).await;
        state.cfg.write().await.chat_voice_probability = 100;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "晚安"));
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if sent.lock().unwrap().len() >= 2 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(synth.calls.lock().unwrap().len(), 1, "降级前应尝试合成 1 次（不重试）");
        assert_eq!(files_seen.lock().unwrap().len(), 0, "合成失败不应上传");
        {
            let sends = sent.lock().unwrap();
            assert_eq!(sends.len(), 2, "降级应为 2 条文本气泡");
            assert_eq!(sends[0]["content"], "晚安啦");
            assert_eq!(sends[1]["content"], "吃了吗");
        }
        // history 全文（先做 await）
        let sess = state.sessions.get_or_create(&ChatId::C2c("O".into())).await;
        let hist = sess.recent(10).await;
        let last = hist
            .iter()
            .rev()
            .find(|m| m.role == Role::Assistant)
            .map(|m| m.content.clone())
            .expect("应有 assistant 历史");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(!log.contains("[voice]"), "降级路径 chatlog 不应含 [voice]: {log}");
        assert_eq!(last, "晚安啦|||吃了吗", "降级 history 应为全文");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_zero_prob_zero_drift() {
        // GATE-X2 零漂移锚：prob=0 → system 不含语音指令行、synth 0、文本路径正常（2 条）。
        crate::logging::init();
        let (llm_base, send_base, llm_seen, _files_seen, sent) =
            spawn_chat_voice_mocks("咕|||咕").await;
        let dir = std::env::temp_dir().join(format!("yuwo-voice-zero-{}", std::process::id()));
        let synth = Arc::new(VoiceFakeSynth::new(false));
        let (state, modules) =
            test_state_full(dir.clone(), llm_base, send_base, false, Some(Arc::clone(&synth) as _)).await;
        // chat_voice_probability 默认 0（test_state_full），显式确保
        state.cfg.write().await.chat_voice_probability = 0;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "聊天"));
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if sent.lock().unwrap().len() >= 2 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let seen = llm_seen.lock().unwrap();
        let main_call = seen
            .iter()
            .find(|b| {
                b["messages"].as_array().unwrap().first().unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .contains("鱼窝")
            })
            .expect("应有主对话调用");
        assert!(
            !main_call["messages"][0]["content"].as_str().unwrap().contains("本轮以语音条回复"),
            "prob=0 时 system 不应含语音指令行"
        );
        assert_eq!(synth.calls.lock().unwrap().len(), 0, "prob=0 不应合成");
        assert_eq!(sent.lock().unwrap().len(), 2, "文本路径正常（2 条）");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_voice_style_priority() {
        // GATE-X2 风格优先级三态（breezeblue 路由 mock 断言 body.instructions）：
        //   ① LLM 有语气标记 → ==标记；② 无标记 + tts_style_default → ==默认；③ 均无 → 无 instructions 键。
        crate::logging::init();
        struct Case {
            reply: &'static str,
            default_style: &'static str,
            expect: Option<&'static str>,
        }
        let cases = [
            Case { reply: "[[语气:俏皮]]\n你好呀", default_style: "温柔一点", expect: Some("俏皮") },
            Case { reply: "你好呀", default_style: "温柔一点", expect: Some("温柔一点") },
            Case { reply: "你好呀", default_style: "", expect: None },
        ];
        for (i, c) in cases.iter().enumerate() {
            let (tts_base, cap) = spawn_tts_capture().await;
            let (llm_base, send_base, _llm_seen, _files, _sent) = spawn_chat_voice_mocks(c.reply).await;
            let dir = std::env::temp_dir().join(format!("yuwo-voice-style-{i}-{}", std::process::id()));
            let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
            seed_bz_provider(&state, "bz", &tts_base);
            state.store.set("providers.binding.tts", "bz").unwrap();
            {
                let mut cfg = state.cfg.write().await;
                cfg.chat_voice_probability = 100;
                cfg.tts_style_default = c.default_style.to_string();
            }
            let (tx, rx) = broadcast::channel(8);
            let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
            let h = tokio::spawn(async move { hub.run(rx).await });
            tokio::time::sleep(Duration::from_millis(100)).await;
            let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "你好"));
            tokio::time::sleep(Duration::from_millis(900)).await;
            drop(tx);
            let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
            let calls = cap.lock().unwrap();
            assert_eq!(calls.len(), 1, "case {i}: 应恰 1 次 breezeblue 合成");
            let body = &calls[0].3;
            match c.expect {
                Some(want) => assert_eq!(body["instructions"], want, "case {i}: body.instructions 应为 {want}, got {body:?}"),
                None => assert!(body.get("instructions").is_none(), "case {i}: 均无 → body 不应含 instructions: {body:?}"),
            }
            drop(calls);
            std::fs::remove_dir_all(&dir).ok();
        }
    }

    #[tokio::test]
    async fn hub_template_mod_remind_custom() {
        // GATE-R3：自定义 tpl.mod.remind → 违禁词命中发自定义文案（violation/action 逻辑不变）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-tpl-mod-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, _i, _s, _l) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        state.cfg.write().await.group_punish_mode = "remind".into();
        state.store.set_raw("tpl.mod.remind", "主人自定义提醒：注意发言").unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "MEM1", "你是垃圾"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "主人自定义提醒：注意发言", "应发自定义提醒文案");
        // violation/action 逻辑不变
        let (total, items) = state.store.violation_list(10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].action, "remind");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_template_voice_fail_custom() {
        // GATE-R3：自定义 tpl.voice.fail → FakeSynth 失败 → 发自定义降级文本
        crate::logging::init();
        let (send_base, _files, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-tpl-voicefail-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, Some(Arc::new(VoiceFakeSynth::new(true)))).await;
        state.store.set_raw("tpl.voice.fail", "声音合成罢工了，稍后再试").unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/voice 你好"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "声音合成罢工了，稍后再试", "应发自定义合成失败文案");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_template_meme_list_placeholder() {
        // GATE-R3：预置 2 张表情 + tpl.meme.list 设"库存 {count} 张哦" → /meme list 发"库存 2 张哦"
        crate::logging::init();
        let (send_base, _files, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-tpl-meme-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, None).await;
        let now = crate::chat::memory::now_secs();
        state.store.sticker_insert("h1", "png", 10, "c2c:O", "O", now);
        state.store.sticker_insert("h2", "png", 10, "c2c:O", "O", now);
        state.store.set_raw("tpl.meme.list", "库存 {count} 张哦").unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/meme list"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "库存 2 张哦", "占位符 count 应替换为张数");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_template_defaults_zero_drift() {
        // GATE-R3：不设任何模板 → /draw 空参、/voice 超长、/remember 成功 三场景回复与现常量逐字一致（零漂移哨兵）
        crate::logging::init();
        let (send_base, _files, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-tpl-drift-{}", std::process::id()));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, None).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/draw"));
        let long = "长".repeat(301);
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m2", &format!("/voice {long}")));
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m3", "/remember 鱼窝爱虾"));
        tokio::time::sleep(Duration::from_millis(1400)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        let contents: Vec<&str> = sends.iter().map(|m| m["content"].as_str().unwrap_or("")).collect();
        assert!(contents.contains(&"用法：/draw 描述你想画的画面"), "draw 空参应默认文案: {contents:?}");
        assert!(contents.contains(&"太长了，短一点我再念"), "voice 超长应默认文案: {contents:?}");
        assert!(contents.contains(&"已记住"), "remember 成功应默认文案: {contents:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_asr_voice_input_e2e() {
        // 语音消息（content 空 + asr_refer_text）→ 按转写文本进管线：chatlog user 行、LLM 调用、回复
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-asr-e2e-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"mood":{"valence":0.0,"energy":0.5}}),
            "听到啦，你说：你好呀",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        // c2c 语音事件：content 空 + attachments 带 asr_refer_text
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1",
                "author": { "user_openid": "O" },
                "content": "",
                "attachments": [ { "content_type": "voice", "voice_wav_url": "http://x/v.wav", "asr_refer_text": "你好呀" } ]
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        // chatlog user 行含转写文本
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("你好呀"), "chatlog user 行应含转写文本: {log}");
        // LLM 被调用（主 exchange 的 messages 含转写文本）
        let seen = llm_seen.lock().unwrap();
        assert!(!seen.is_empty(), "LLM 应被调用");
        assert!(
            serde_json::to_string(&*seen).unwrap().contains("你好呀"),
            "LLM 输入应含转写文本"
        );
        // 回复正常发送
        let sends = sent.lock().unwrap();
        assert!(!sends.is_empty());
        assert_eq!(sends[0]["content"], "听到啦，你说：你好呀");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_asr_master_off_no_reply() {
        // 总开关关 + 语音消息 → 不回复、不 chatlog（转写文本也不进）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-asr-off-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        state.master.store(false, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(DispatchEvent::C2cMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": "m1",
                "author": { "user_openid": "O" },
                "content": "",
                "attachments": [ { "content_type": "voice", "asr_refer_text": "你好呀" } ]
            }))
            .unwrap(),
        )));
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "总开关关不应走 LLM");
        assert_eq!(sent.lock().unwrap().len(), 0, "总开关关不应回复");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(!log.contains("你好呀"), "总开关关不应落 chatlog: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// B站 e2e：注册 BilibiliLink 模块并把 AppState.bili 指向 mock base。
    async fn make_bili_state(dir: std::path::PathBuf, llm_base: String, send_base: String, bili_base: &str) -> (Arc<AppState>, Arc<ModuleRegistry>) {
        let (state, modules) = test_state_full(dir, llm_base, send_base, false, None).await;
        modules.register_builtin(BuiltinModule::BilibiliLink).await;
        let bili = Arc::new(crate::bilibili::BiliClient::with_base(bili_base));
        let state = {
            let mut s = state;
            let inner = Arc::get_mut(&mut s).expect("单引用可变");
            inner.bili = bili;
            s
        };
        (state, modules)
    }

    #[tokio::test]
    async fn bilibili_view_e2e() {
        // 消息含 BV URL → mock view（断言 UA 含 Mozilla、无 Cookie）→ 标题卡片、LLM 0 请求、chatlog [bilibili]
        crate::logging::init();
        let seen_headers = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen_headers2 = Arc::clone(&seen_headers);
        let view_app = Router::new().route(
            "/x/web-interface/view",
            axum::routing::get(move |headers: axum::http::HeaderMap, Query(q): Query<std::collections::HashMap<String, String>>| {
                let seen = Arc::clone(&seen_headers2);
                async move {
                    seen.lock().unwrap().push(format!(
                        "ua={:?} cookie={:?} bvid={}",
                        headers.get("user-agent").map(|v| v.to_str().unwrap_or("")),
                        headers.get("cookie").map(|v| v.to_str().unwrap_or("")),
                        q.get("bvid").map(|s| s.as_str()).unwrap_or("")
                    ));
                    axum::Json(serde_json::json!({
                        "code": 0,
                        "data": {
                            "title": "测试视频标题",
                            "desc": "视频简介",
                            "duration": 61,
                            "owner": { "name": "测试UP" },
                            "stat": { "view": 100, "danmaku": 20, "reply": 5, "like": 7 }
                        }
                    }))
                }
            }),
        );
        let view_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let view_addr = view_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(view_listener, view_app).await.unwrap() });
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let dir = std::env::temp_dir().join(format!("yuwo-bili-view-{}", std::process::id()));
        let (state, modules) = make_bili_state(dir.clone(), llm_base, send_base, &format!("http://{view_addr}")).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "https://www.bilibili.com/video/BV1GJ411x7h7"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let headers = seen_headers.lock().unwrap();
        assert_eq!(headers.len(), 1, "view 应被调用 1 次");
        assert!(headers[0].contains("cookie=None"), "不得携带 Cookie: {}", headers[0]);
        assert!(headers[0].contains("bvid=BV1GJ411x7h7"));
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1, "应回复 1 条卡片");
        assert!(sends[0]["content"].as_str().unwrap().contains("【B站视频】测试视频标题"));
        assert!(sends[0]["content"].as_str().unwrap().contains("时长 01:01"));
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "auto 解析不应走 LLM");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[bilibili]"), "chatlog 应含 [bilibili] 行: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn bilibili_live_e2e() {
        // live URL → mock room_init + getInfoByRoom → 状态文本
        crate::logging::init();
        let live_app = Router::new()
            .route(
                "/room/v1/Room/room_init",
                axum::routing::get(|| async {
                    axum::Json(serde_json::json!({ "code": 0, "data": { "room_id": 21452505, "live_status": 1 } }))
                }),
            )
            .route(
                "/xlive/web-room/v1/index/getInfoByRoom",
                axum::routing::get(|| async {
                    axum::Json(serde_json::json!({
                        "code": 0,
                        "data": { "roominfo": { "title": "测试直播标题" }, "anchorinfo": { "base_info": { "uname": "测试主播" } } }
                    }))
                }),
            );
        let live_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live_addr = live_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(live_listener, live_app).await.unwrap() });
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let dir = std::env::temp_dir().join(format!("yuwo-bili-live-{}", std::process::id()));
        let (state, modules) = make_bili_state(dir.clone(), llm_base, send_base, &format!("http://{live_addr}")).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "https://live.bilibili.com/999999"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        let content = sends[0]["content"].as_str().unwrap();
        assert!(content.contains("【B站直播】测试直播标题"), "{content}");
        assert!(content.contains("状态：直播中"), "{content}");
        assert_eq!(llm_seen.lock().unwrap().len(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn bilibili_b23_redirect_e2e() {
        // b23 mock 302 → 最终 URL 含 BV → view mock → 卡片（验证 resolve→二次 parse 链路）
        crate::logging::init();
        let view_app = Router::new().route(
            "/x/web-interface/view",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({
                    "code": 0,
                    "data": { "title": "短链视频", "duration": 30, "owner": { "name": "UP" }, "stat": {} }
                }))
            }),
        );
        let view_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let view_addr = view_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(view_listener, view_app).await.unwrap() });
        // 302 目标：指向同 mock 服务器的 view 路径 + bv 参数（parse_targets 从 URL 提取 BV）
        let redirect_target = format!("http://{view_addr}/video/BV1GJ411x7h7");
        let b23_app = Router::new().route(
            "/{code}",
            axum::routing::get(move || {
                let t = redirect_target.clone();
                async move { axum::response::Redirect::temporary(&t) }
            }),
        );
        let b23_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let b23_addr = b23_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(b23_listener, b23_app).await.unwrap() });
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let dir = std::env::temp_dir().join(format!("yuwo-bili-b23-{}", std::process::id()));
        // with_base 只覆盖 api；这里需要 api=view mock、b23=redirect mock → 用 with_parts 形态的 with_base 变体不可行，
        // 直接构造：api=view，b23=redirect。BiliClient::with_base 把两者设为同值，因此再手工覆盖 bili.b23_base（pub(crate) 不可行）→
        // 简化：with_base(view) 后 b23 也指向 view——redirect 路径不存在 → resolve 失败 → 降级文案。
        // 为验证成功链路，改用双基址构造函数 with_parts（pub(crate) 测试可见）。
        let bili = Arc::new(crate::bilibili::BiliClient::with_parts(
            &format!("http://{view_addr}"),
            &format!("http://{view_addr}"),
            &format!("http://{b23_addr}"),
        ));
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        modules.register_builtin(BuiltinModule::BilibiliLink).await;
        let state = {
            let mut s = state;
            let inner = Arc::get_mut(&mut s).expect("单引用可变");
            inner.bili = bili;
            s
        };
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "https://b23.tv/abc123"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert!(sends[0]["content"].as_str().unwrap().contains("【B站视频】短链视频"), "{:?}", sends[0]["content"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn bilibili_not_found() {
        // code=-404 → "视频不存在或已删除"、LLM 0 请求
        crate::logging::init();
        let view_app = Router::new().route(
            "/x/web-interface/view",
            axum::routing::get(|| async { axum::Json(serde_json::json!({ "code": -404, "message": "啥都木有" })) }),
        );
        let view_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let view_addr = view_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(view_listener, view_app).await.unwrap() });
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let dir = std::env::temp_dir().join(format!("yuwo-bili-404-{}", std::process::id()));
        let (state, modules) = make_bili_state(dir.clone(), llm_base, send_base, &format!("http://{view_addr}")).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "BV1GJ411x7h7 这个视频"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "视频不存在或已删除");
        assert_eq!(llm_seen.lock().unwrap().len(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn bilibili_risk_control() {
        // code=-352 → "B站接口暂时不可用，稍后再试"、LLM 0 请求
        crate::logging::init();
        let view_app = Router::new().route(
            "/x/web-interface/view",
            axum::routing::get(|| async { axum::Json(serde_json::json!({ "code": -352, "message": "风控" })) }),
        );
        let view_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let view_addr = view_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(view_listener, view_app).await.unwrap() });
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let dir = std::env::temp_dir().join(format!("yuwo-bili-risk-{}", std::process::id()));
        let (state, modules) = make_bili_state(dir.clone(), llm_base, send_base, &format!("http://{view_addr}")).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "https://www.bilibili.com/video/BV1GJ411x7h7"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "B站接口暂时不可用，稍后再试");
        assert_eq!(llm_seen.lock().unwrap().len(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn bilibili_disabled_falls_to_llm() {
        // 模块关闭 → 不出卡片 → LLM 正常被调用
        crate::logging::init();
        let view_app = Router::new().route(
            "/x/web-interface/view",
            axum::routing::get(|| async { axum::Json(serde_json::json!({ "code": 0, "data": { "title": "不该出现" } })) }),
        );
        let view_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let view_addr = view_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(view_listener, view_app).await.unwrap() });
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "这是 LLM 回复",
            None,
            false,
        )
        .await;
        let dir = std::env::temp_dir().join(format!("yuwo-bili-off-{}", std::process::id()));
        let (state, modules) = make_bili_state(dir.clone(), llm_base, send_base, &format!("http://{view_addr}")).await;
        modules.set_enabled("builtin.bilibili", false).await.unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "https://www.bilibili.com/video/BV1GJ411x7h7"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "这是 LLM 回复", "模块关 → 走 LLM");
        assert!(!llm_seen.lock().unwrap().is_empty(), "LLM 应被调用（含提取）");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn bilibili_trial_blocked() {
        // trial → 0 真实发送 + chatlog trial 行 [bilibili]
        crate::logging::init();
        let view_app = Router::new().route(
            "/x/web-interface/view",
            axum::routing::get(|| async {
                axum::Json(serde_json::json!({ "code": 0, "data": { "title": "试运行视频", "duration": 10, "owner": {"name":"u"}, "stat": {} } }))
            }),
        );
        let view_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let view_addr = view_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(view_listener, view_app).await.unwrap() });
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let dir = std::env::temp_dir().join(format!("yuwo-bili-trial-{}", std::process::id()));
        let (state, modules) = make_bili_state(dir.clone(), llm_base, send_base, &format!("http://{view_addr}")).await;
        state.trial.store(true, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "https://www.bilibili.com/video/BV1GJ411x7h7"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应真实发送");
        assert_eq!(llm_seen.lock().unwrap().len(), 0);
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[bilibili]") && log.contains("\"trial\":true"), "chatlog 应有 trial [bilibili] 行: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// /draw e2e 公共装配：注册 PrefixCommand；imagegen 指向 mock base；
    /// images mock 可编程返回（b64/url）。返回 (state, modules, images_seen, sent, llm_seen)。
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn make_draw_state(
        dir: std::path::PathBuf,
        llm_base: String,
        send_base: String,
        images_mode: &str,
        sent: Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        llm_seen: Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
    ) -> (
        Arc<AppState>,
        Arc<ModuleRegistry>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,  // images_seen
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,  // sent
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,  // llm_seen
    ) {
        use axum::routing::post;
        let images_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let images_seen2 = Arc::clone(&images_seen);
        let mode = images_mode.to_string();
        let images_app = Router::new().route(
            "/v1/images/generations",
            post(move |headers: axum::http::HeaderMap, Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&images_seen2);
                let mode = mode.clone();
                async move {
                    seen.lock().unwrap().push(serde_json::json!({
                        "auth": headers.get("authorization").map(|v| v.to_str().unwrap_or("")).unwrap_or(""),
                        "body": body,
                    }));
                    match mode.as_str() {
                        "b64" => Json(serde_json::json!({
                            "data": [ { "b64_json": base64::engine::general_purpose::STANDARD.encode(b"fake-draw-png") } ]
                        })),
                        "url" => Json(serde_json::json!({ "data": [ { "url": "http://localhost:1/draw.png" } ] })),
                        _ => Json(serde_json::json!({ "error": { "message": "no image support" } })),
                    }
                }
            }),
        );
        let images_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let images_addr = images_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(images_listener, images_app).await.unwrap() });
        // url 下载目标（url 模式用；实际不会到达——url 指向不可达地址时 generate 走下载失败路径）
        let (state, modules) = test_state_full(dir, llm_base, send_base, false, None).await;
        modules.register_builtin(BuiltinModule::PrefixCommand).await;
        // 覆盖 imagegen 与 base_url：cfg.image_gen_base_url 指向 mock；imagegen 客户端无 base 概念（URL 由 cfg 决定）——
        // generate 的 base_url 参数来自 cfg，因此只需设置 cfg 即可；imagegen 服务保持真实 OpenAiImagesGen。
        state.cfg.write().await.image_gen_base_url = format!("http://{images_addr}");
        // llm/send mock 由 spawn_llm_and_send_mocks 在调用方创建后经 cfg 不可变——这里直接把外部传入的
        // llm_base/send_base 已含 mock；返回空的占位（调用方自行持有 sent/llm_seen）。
        (state, modules, images_seen, sent, llm_seen)
    }

    #[tokio::test]
    async fn hub_draw_e2e_b64() {
        // /draw → prompt 清洗（secret → [已脱敏]）→ images b64 → msg_type=7/file_info 透传 → stats+1、chatlog [draw]、LLM 0 请求
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-draw-b64-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, images_seen, sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), llm_seen.clone()).await;
        // app_secret 已是测试值；发送的 prompt 含 secret 字面量 → 出站应脱敏
        let secret = state.cfg.read().await.app_secret.clone();
        use base64::Engine as _;
        use axum::routing::post;
        // 富媒体 files mock（upload_media 走 send_base 的 /v2/users/{openid}/files）
        // spawn_llm_and_send_mocks 的 send mock 只有 messages 路由 → 需补 files 路由：
        // 直接用 test_state_full 的 send_base 不可加路由，改为独立 files mock 并把 rest 指过去——
        // 简化：upload_media 走 state.rest（send_base mock）→ 404 → 降级"图片发送失败"。
        // 为验证成功路径，这里单独起 files+messages 合并 mock 再重建 state。
        let files_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let files_seen2 = Arc::clone(&files_seen);
        let sent2 = Arc::clone(&sent);
        let files_app = Router::new()
            .route(
                "/v2/users/{openid}/files",
                post(move |Json(body): Json<serde_json::Value>| {
                    let seen = Arc::clone(&files_seen2);
                    async move {
                        seen.lock().unwrap().push(body);
                        Json(serde_json::json!({ "file_info": "DFI1" }))
                    }
                }),
            )
            .route(
                "/v2/users/{openid}/messages",
                post(move |Json(body): Json<serde_json::Value>| {
                    let sent = Arc::clone(&sent2);
                    async move {
                        sent.lock().unwrap().push(body);
                        Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            );
        let files_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let files_addr = files_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(files_listener, files_app).await.unwrap() });
        // 重建 state：rest 指向 files mock
        let store = Arc::new(crate::store::ConfigRepo::open(dir.join("store2").to_str().unwrap()).unwrap());
        let cfg = state.cfg.read().await.clone();
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let state2 = Arc::new(AppState::new(
            cfg,
            state.stats.clone(),
            Arc::clone(&state.sessions),
            Arc::clone(&state.windows),
            Arc::clone(&state.chatlog),
            Arc::new(RestClient::with_base(&format!("http://{files_addr}"), tokens)),
            Arc::clone(&store),
            Arc::clone(&state.policies),
            Arc::clone(&modules),
            Arc::clone(&state.stickers),
            Arc::clone(&state.memory),
            Arc::clone(&state.voice),
            Arc::clone(&state.bili),
            Arc::clone(&state.imagegen),
        ));
        let state = state2;

        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", &format!("/draw 画一只猫 {secret}")));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;

        // images 请求断言：prompt 含 [已脱敏] 不含明文 secret；model 省略；size/response_format 正确
        let imgs = images_seen.lock().unwrap();
        assert_eq!(imgs.len(), 1, "images 应被调用 1 次");
        let prompt = imgs[0]["body"]["prompt"].as_str().unwrap();
        assert!(prompt.contains("[已脱敏]"), "出站 prompt 应脱敏: {prompt}");
        assert!(!prompt.contains(&secret), "出站 prompt 不得含明文 secret: {prompt}");
        assert!(imgs[0]["body"].get("model").is_none(), "model 空串应省略");
        assert_eq!(imgs[0]["body"]["size"], "1024x1024");
        assert_eq!(imgs[0]["body"]["response_format"], "b64_json");
        // files 上传断言：file_type=1、base64 可解码为 fake-draw-png
        let files = files_seen.lock().unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0]["file_type"], 1);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(files[0]["file_data"].as_str().unwrap())
            .unwrap();
        assert_eq!(decoded, b"fake-draw-png");
        // messages 断言：msg_type=7、file_info 透传、msg_seq=1
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["msg_type"], 7);
        assert_eq!(sends[0]["media"]["file_info"], "DFI1");
        assert_eq!(sends[0]["msg_seq"], 1);
        assert_eq!(state.stats.get().messages_sent, 1);
        // LLM 0 请求
        assert_eq!(llm_seen.lock().unwrap().len(), 0);
        // 鉴权断言（O-F1）：无绑定 → 用 llm_api_key（test-key-0123456789abcdef）
        assert_eq!(imgs[0]["auth"], "Bearer test-key-0123456789abcdef", "无绑定时应带 llm key: {}", imgs[0]["auth"]);
        // chatlog 含 [draw]
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[draw]"), "chatlog 应含 [draw] 行: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_draw_bound_provider_key() {
        // O-F1：绑定生图供应商（key 与 llm 不同）→ images 请求应带供应商的 key
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-draw-bind-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, images_seen, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        // 预置两个供应商（llm key 与 image key 不同值）+ 绑定 image=prov-img
        state.store.providers_set(&[
            serde_json::json!({"id":"prov-llm","name":"LLM","base_url":"http://llm-prov","api_key":"KEY_LLM","context_window":0,"vision":false,"supports_image_gen":false,"models":[]}),
            serde_json::json!({"id":"prov-img","name":"IMG","base_url": state.cfg.read().await.image_gen_base_url,"api_key":"KEY_IMG","context_window":0,"vision":false,"supports_image_gen":true,"models":["img-model-x"]}),
        ]);
        let _ = state.store.set("providers.binding.image", "prov-img");
        // cfg.image_gen_base_url 必须为空（binding 是唯一真相；N 轮曾把 base 写进 cfg——O-F1 修复后不再写）
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/draw 一只猫"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        let imgs = images_seen.lock().unwrap();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0]["auth"], "Bearer KEY_IMG", "绑定后应带供应商 key: {}", imgs[0]["auth"]);
        assert_eq!(imgs[0]["body"]["model"], "img-model-x", "绑定后 model 应取供应商 models 首项");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_draw_url_fallback() {
        // images 返回 url → 下载（本测试 url 指向不可达 → 失败降级；成功下载路径由 imagegen 单测覆盖）
        // 这里验证：url 形态时若下载失败 → "画图失败" 降级文案（不 panic、不发送图片）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-draw-url-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, _images_seen, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "url", sent.clone(), llm_seen.clone()).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/draw 一只猫"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        // url 指向 http://localhost:1（不可达）→ 下载失败 → 降级"画图失败"
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "画图失败，端点可能不支持生图或暂时不可用，稍后再试");
        assert_eq!(llm_seen.lock().unwrap().len(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_draw_disabled_hint() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-draw-off-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, images_seen, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        state.cfg.write().await.image_gen_enabled = false;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/draw 测试"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(images_seen.lock().unwrap().len(), 0, "未开启不应请求生图");
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "生图功能未开启，可在面板开启");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_draw_no_arg_and_too_long() {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-draw-args-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, images_seen, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/draw"));
        tokio::time::sleep(Duration::from_millis(500)).await;
        let long = "画".repeat(201);
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m2", &format!("/draw {long}")));
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(images_seen.lock().unwrap().len(), 0, "空参/超长不应请求生图");
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 2);
        assert_eq!(sends[0]["content"], "用法：/draw 描述你想画的画面");
        assert_eq!(sends[1]["content"], "描述有点长，精简一点我再画");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_draw_gen_fail_fallback() {
        // images 端点返回错误（无 data）→ "画图失败" 降级
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-draw-fail-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, _images_seen, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "fail", sent.clone(), llm_seen.clone()).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/draw 测试"));
        tokio::time::sleep(Duration::from_millis(900)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "画图失败，端点可能不支持生图或暂时不可用，稍后再试");
        assert_eq!(llm_seen.lock().unwrap().len(), 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_draw_trial_blocked() {
        // trial → 0 请求 0 发送 + chatlog trial 行 [draw]
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-draw-trial-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, images_seen, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), llm_seen.clone()).await;
        state.trial.store(true, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/draw 测试"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(images_seen.lock().unwrap().len(), 0, "试运行不应请求生图");
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应发送");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[draw]") && log.contains("\"trial\":true"), "chatlog 应有 trial [draw] 行: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 翻唱 e2e 公共装配：LLM mock（system 含"歌词作者"→预设歌词 / lyric_fail 时 500）
    /// + files+messages 合并 mock。返回 (state, modules, files_seen, sent, llm_seen, synth, dir)。
    #[allow(clippy::type_complexity)]
    async fn spawn_sing_mocks(
        tag: &str,
        lyric: Option<&str>,
        lyric_fail: bool,
        synth_fail: bool,
        trial: bool,
    ) -> (
        Arc<AppState>,
        Arc<ModuleRegistry>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<VoiceFakeSynth>,
        std::path::PathBuf,
    ) {
        use axum::routing::post;
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-sing-{tag}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);

        // LLM mock：歌词作者分流 + 记忆提取兜底
        let llm_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let llm_seen2 = Arc::clone(&llm_seen);
        let lyric = lyric.map(str::to_string);
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&llm_seen2);
                let lyric = lyric.clone();
                let lyric_fail = lyric_fail;
                async move {
                    let sys = body["messages"]
                        .as_array()
                        .and_then(|m| m.first())
                        .and_then(|s| s["content"].as_str())
                        .unwrap_or("");
                    seen.lock().unwrap().push(body.clone());
                    if sys.contains("歌词作者") {
                        if lyric_fail {
                            return (
                                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                                Json(serde_json::json!({ "error": { "message": "mock lyric fail" } })),
                            );
                        }
                        return (
                            axum::http::StatusCode::OK,
                            Json(serde_json::json!({ "choices": [{ "message": { "content": lyric.clone().unwrap_or_default() } }] })),
                        );
                    }
                    // 非歌词调用（不应出现于 /sing 命令路径）
                    (
                        axum::http::StatusCode::OK,
                        Json(serde_json::json!({ "choices": [{ "message": { "content": "ok" } }] })),
                    )
                }
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        // files + messages 合并 mock
        let files_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let files_seen2 = Arc::clone(&files_seen);
        let files_app = Router::new().route(
            "/v2/users/{openid}/files",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&files_seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({ "file_info": "SFI1", "file_uuid": "s1", "ttl": 3600 }))
                }
            }),
        );
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent2 = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent2);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        let combined = Router::new().merge(files_app).merge(send_app);
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, combined).await.unwrap() });

        let synth = Arc::new(VoiceFakeSynth::new(synth_fail));
        let synth_dyn: Arc<dyn crate::chat::tts::VoiceSynth> = synth.clone() as Arc<dyn crate::chat::tts::VoiceSynth>;
        let (state, modules) =
            test_state_full(dir.clone(), format!("http://{llm_addr}"), format!("http://{send_addr}"), trial, Some(synth_dyn)).await;
        (state, modules, files_seen, sent, llm_seen, synth, dir)
    }

    #[tokio::test]
    async fn hub_sing_e2e() {
        // 4.4：lyric 4 行（第 2 行含 app_secret）→ /sing 下雨的猫
        //   → FakeSynth 4 次、rate 依序、第 2 次 text 脱敏、files 4×file_type=3/sing.mp3、
        //     messages 4×msg_seq 1..=4/msg_type=7、stats 4、chatlog [sing]、歌词 LLM 恰 1 次
        let secret = "appsec-Qq7Xk9Lm2Vb8Nz4Rt6Yw1Pd3Fg5Hj0Aa".to_string();
        let lyric = format!("第一行雨落屋檐\n月光洒在 {secret} 的窗台\n第三行风过街角\n第四行猫在打盹");
        let (state, modules, files, sent, llm_seen, synth, dir) =
            spawn_sing_mocks("e2e", Some(&lyric), false, false, false).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/sing 下雨的猫"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;

        // FakeSynth 4 次调用，rate 依序
        let calls = synth.calls.lock().unwrap();
        assert_eq!(calls.len(), 4, "应合成 4 行");
        assert_eq!(calls[0].2, "+0%");
        assert_eq!(calls[1].2, "+10%");
        assert_eq!(calls[2].2, "-5%");
        assert_eq!(calls[3].2, "+15%");
        // 第 2 行含 secret → 出站脱敏（清洗在送 TTS 前）
        assert!(calls[1].0.contains("[已脱敏]"), "第 2 行应脱敏: {}", calls[1].0);
        assert!(!calls[1].0.contains(&secret), "第 2 行不得含明文 secret: {}", calls[1].0);

        // files 4 次 file_type=3/sing.mp3
        let files = files.lock().unwrap();
        assert_eq!(files.len(), 4);
        for f in files.iter() {
            assert_eq!(f["file_type"], 3);
            assert_eq!(f["file_name"], "sing.mp3");
        }
        // messages 4 次 msg_seq 1..=4 / msg_type=7
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 4);
        for (i, m) in sent.iter().enumerate() {
            assert_eq!(m["msg_type"], 7);
            assert_eq!(m["msg_seq"], i as u32 + 1);
        }
        assert_eq!(state.stats.get().messages_sent, 4);
        // 歌词 LLM 生成恰 1 次（命令路径不触发记忆提取）
        let lyric_calls = llm_seen.lock().unwrap().iter()
            .filter(|b| b["messages"].as_array().and_then(|m| m.first())
                .and_then(|s| s["content"].as_str()).map(|s| s.contains("歌词作者")).unwrap_or(false)).count();
        assert_eq!(lyric_calls, 1, "歌词生成应恰 1 次");
        // chatlog [sing]
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[sing]"), "chatlog 应含 [sing]: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sing_line_cap() {
        // 4.4：lyric 10 行 → 行数上限 SING_MAX_LINES=4 → FakeSynth 恰 4 次、messages 恰 4 条
        let lines: Vec<String> = (1..=10).map(|i| format!("第 {i} 行歌词")).collect();
        let lyric = lines.join("\n");
        let (state, modules, files, sent, _llm_seen, synth, dir) =
            spawn_sing_mocks("cap", Some(&lyric), false, false, false).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/sing 一首歌"));
        tokio::time::sleep(Duration::from_millis(1400)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(synth.calls.lock().unwrap().len(), 4, "10 行应截断为 4 次合成");
        assert_eq!(files.lock().unwrap().len(), 4, "应上传 4 条语音");
        assert_eq!(sent.lock().unwrap().len(), 4, "应发送 4 条语音条");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sing_tts_fail_degrade() {
        // 4.4：FakeSynth fail=true → files 0、messages 4 条且 content 为四行歌词文本（保达降级）
        let lyric = "一\n二\n三\n四";
        let (state, modules, files, sent, _llm_seen, synth, dir) =
            spawn_sing_mocks("fail", Some(lyric), false, true, false).await;
        let _ = synth;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/sing 下雨"));
        tokio::time::sleep(Duration::from_millis(1600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(files.lock().unwrap().len(), 0, "合成失败不应上传");
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 4, "四行应逐行降级为文本");
        let contents: Vec<&str> = sent.iter().map(|m| m["content"].as_str().unwrap_or("")).collect();
        assert_eq!(contents, vec!["一", "二", "三", "四"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sing_no_arg_and_too_long() {
        // 4.4：空参 → 用法文案；51 字 → 精简提示；两场景 synth 0 调用（命令层短路，不进 handle_sing）
        let (state, modules, _files, sent, _llm_seen, synth, dir) =
            spawn_sing_mocks("narg", None, false, false, false).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/sing"));
        tokio::time::sleep(Duration::from_millis(400)).await;
        let long51 = "主".repeat(51);
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m2", &format!("/sing {long51}")));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(synth.calls.lock().unwrap().len(), 0, "命令层短路不应合成");
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 2, "两场景各发 1 条提示");
        let c1 = sent[0]["content"].as_str().unwrap_or("");
        let c2 = sent[1]["content"].as_str().unwrap_or("");
        assert!(c1.contains("用法：/sing 主题"), "空参应提示用法: {c1}");
        assert!(c2.contains("主题有点长，精简一点"), "超长应提示精简: {c2}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sing_voice_off() {
        // 4.4：voice_enabled=false → "翻唱功能未开启，可在面板开启"，synth/LLM 0 调用
        let (state, modules, _files, _sent, llm_seen, synth, dir) =
            spawn_sing_mocks("off", Some("一\n二"), false, false, false).await;
        state.cfg.write().await.voice_enabled = false;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/sing 雨"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(synth.calls.lock().unwrap().len(), 0, "未开启不应合成");
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "未开启不应调 LLM");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sing_trial() {
        // 4.4：trial → 0 files 0 messages 0 LLM + chatlog trial [sing] 行
        let (state, modules, files, sent, llm_seen, _synth, dir) =
            spawn_sing_mocks("trial", Some("一\n二\n三\n四"), false, false, true).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/sing 雨"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        assert_eq!(files.lock().unwrap().len(), 0, "试运行不应上传");
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应发送");
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "试运行不应调 LLM");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[sing]") && (log.contains("\"trial\":true") || log.contains("\"trial\": true")), "chatlog 应含 trial [sing]: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 安静时段群测公共装配：make_draw_state（LLM/files mock）+ 群白名单 G1 + 当前时间全天静默窗口
    /// （start==end → quiet_active 恒 true，跨天/任意时刻均确定性静默，避免 now=1439 溢出）。
    /// 返回 (state, modules, sent, llm_seen, dir)。
    async fn quiet_state(tag: &str) -> (
        Arc<AppState>,
        Arc<ModuleRegistry>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        std::path::PathBuf,
    ) {
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-quiet-{tag}-{}", std::process::id()));
        let (llm_base, send_base, llm_seen, sent) =
            crate::chat::hub::tests::spawn_llm_and_send_mocks(
                serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
                "正常回复",
                None,
                false,
            )
            .await;
        let (state, modules, _i, _s, _l) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), llm_seen.clone()).await;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            next.allow_private = "O".into();
            state.apply_config(next, &prev).await;
        }
        // 当前时间全天静默窗口（start==end 显式语义；now_local_minutes 由调用侧注入，gate 内现读）
        let now = crate::chat::quiet::now_local_minutes();
        let s = format!("{:02}:{:02}", now / 60, now % 60);
        state.cfg.write().await.quiet_enabled = true;
        state.cfg.write().await.quiet_start = s.clone();
        state.cfg.write().await.quiet_end = s;
        (state, modules, sent, llm_seen, dir)
    }

    #[tokio::test]
    async fn hub_quiet_group_nonowner_blocked() {
        // GATE-S2：安静时段内群非 owner → LLM 0 / 发送 0 / 不收集 + 访问日志 deny(安静时段)
        let (state, modules, sent, llm_seen, dir) = quiet_state("block").await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "MEM1", "你好"));
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(sent.lock().unwrap().len(), 0, "安静时段非主人不应发送");
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "安静时段非主人不应走 LLM");
        assert_eq!(state.store.sticker_count(), 0, "安静时段非主人不应收集");
        let log = state.access_log_snapshot().await;
        assert!(log.iter().any(|e| e.decision == "deny" && e.reason.contains("安静时段")), "访问日志应记 deny(安静时段): {log:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_quiet_owner_exempt() {
        // GATE-S2：同窗口 owner 群消息 → 放行正常 LLM 回复（owner 豁免在 gate 内完成）
        let (state, modules, sent, llm_seen, dir) = quiet_state("owner").await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "O", "你好"));
        tokio::time::sleep(Duration::from_millis(1000)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        // owner 群消息：主对话 1 次 + 后台记忆提取 1 次（群消息也跑提取）；主对话按 system 含"鱼窝"判定
        let main_calls = llm_seen.lock().unwrap().iter().filter(|b| {
            b["messages"].as_array().unwrap().first().unwrap()["content"].as_str().unwrap().contains("鱼窝")
        }).count();
        assert_eq!(main_calls, 1, "owner 主对话应恰 1 次 LLM");
        assert!(sent.lock().unwrap().iter().any(|x| x["content"] == "正常回复"), "owner 应正常回复");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_quiet_disabled_or_c2c() {
        // GATE-S2：开关关 → 群非 owner 正常；开关开但 c2c 非群 → 正常（安静仅群聊）
        let (state, modules, sent, llm_seen, dir) = quiet_state("off").await;
        // 场景1：开关关 → 群非 owner 放行
        state.cfg.write().await.quiet_enabled = false;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "MEM1", "你好"));
        tokio::time::sleep(Duration::from_millis(1000)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(llm_seen.lock().unwrap().iter().any(|b| {
            b["messages"].as_array().unwrap().first().unwrap()["content"].as_str().unwrap().contains("鱼窝")
        }), "开关关时群非 owner 应正常走 LLM");

        // 场景2：开关开但 c2c（非群）→ 不受安静时段影响
        state.cfg.write().await.quiet_enabled = true;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m2", "你好"));
        tokio::time::sleep(Duration::from_millis(1000)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(sent.lock().unwrap().iter().any(|x| x["content"] == "正常回复"), "c2c 不受安静时段影响");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 表情标记 e2e 公共装配：LLM mock（主对话回 `reply`，提取器回空 JSON）+ files+messages 合并 mock
    /// + 可选预置已描述表情（写盘 + 入库 + 设描述）。返回 (state, modules, files, sent, llm_seen, dir)。
    #[allow(clippy::type_complexity)]
    async fn spawn_marker_mocks(
        tag: &str,
        reply: &str,
        catalog_disabled: bool,
        stickers: &[(/*hash*/ &str, /*ext*/ &str, /*desc*/ &str, /*bytes*/ Vec<u8>)],
    ) -> (
        Arc<AppState>,
        Arc<ModuleRegistry>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        std::path::PathBuf,
    ) {
        use axum::routing::post;
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-marker-{tag}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let reply = reply.to_string();

        // LLM mock：主对话回 reply；记忆提取器回空 JSON
        let llm_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let llm_seen2 = Arc::clone(&llm_seen);
        let reply2 = reply.clone();
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&llm_seen2);
                let reply = reply2.clone();
                async move {
                    let sys = body["messages"]
                        .as_array()
                        .and_then(|m| m.first())
                        .and_then(|s| s["content"].as_str())
                        .unwrap_or("");
                    seen.lock().unwrap().push(body.clone());
                    if sys.contains("记忆提取器") {
                        return Json(serde_json::json!({ "choices": [{ "message": { "content": "{\"memories\":[],\"person\":[],\"mood\":{\"valence\":0.0,\"energy\":0.5}}" } }] }));
                    }
                    Json(serde_json::json!({ "choices": [{ "message": { "content": reply } }] }))
                }
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        // files + messages 合并 mock
        let files_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let files_seen2 = Arc::clone(&files_seen);
        let files_app = Router::new().route(
            "/v2/users/{openid}/files",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&files_seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({ "file_info": "MKI1", "file_uuid": "k1", "ttl": 3600 }))
                }
            }),
        );
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent2 = Arc::clone(&sent);
        let send_app = Router::new().route(
            "/v2/users/{openid}/messages",
            post(move |Json(body): Json<serde_json::Value>| {
                let sent = Arc::clone(&sent2);
                async move {
                    sent.lock().unwrap().push(body);
                    Json(serde_json::json!({ "id": "x" }))
                }
            }),
        );
        let combined = Router::new().merge(files_app).merge(send_app);
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, combined).await.unwrap() });

        let (state, modules) =
            test_state_full(dir.clone(), format!("http://{llm_addr}"), format!("http://{send_addr}"), false, None).await;

        // 预置已描述表情：写盘 + 入库 + 设描述
        if !stickers.is_empty() {
            let sdir = dir.join("stickers");
            std::fs::create_dir_all(&sdir).ok();
            let now = crate::chat::memory::now_secs();
            for (i, (hash, ext, desc, bytes)) in stickers.iter().enumerate() {
                let _ = std::fs::write(sdir.join(format!("{hash}.{ext}")), bytes);
                state.store.sticker_insert(hash, ext, bytes.len() as i64, "c2c:O", "O", now + i as i64);
                if !desc.is_empty() {
                    state.store.sticker_set_description(hash, desc);
                }
            }
            if catalog_disabled {
                state.cfg.write().await.sticker_catalog_enabled = false;
            }
        }
        (state, modules, files_seen, sent, llm_seen, dir)
    }

    #[tokio::test]
    async fn hub_sticker_marker_e2e() {
        // 5.4：3 张表情（h2 已描述）→ LLM 回 "好呀[[表情:2]]"
        //   → 发 1 条文本"好呀"（无标记）+ 1 条 msg_type=7（file_data 解码==第 2 张文件字节）；
        //     history 不含 [[表情；chatlog 含 [sticker]；use_count 第二张 +1；窗口 seq 连续（文本 1、表情 2）
        let h1 = "a".repeat(64);
        let h2 = "b".repeat(64);
        let h3 = "c".repeat(64);
        let b2 = b"CAT-BYTES-2".to_vec();
        let stickers = [
            (h1.as_str(), "png", "一只猫", b"CAT-BYTES-1".to_vec()),
            (h2.as_str(), "gif", "一只狗", b2.clone()),
            (h3.as_str(), "webp", "", b"CAT-BYTES-3".to_vec()),
        ];
        // 目录按 first_seen DESC：h2(now+1) 排第 1 → [[表情:1]] 命中 h2（h3 无描述被滤除）
        let (state, modules, files, sent, _llm_seen, dir) =
            spawn_marker_mocks("e2e", "好呀[[表情:1]]", false, &stickers).await;
        let use_before = state.store.sticker_get(&h2).unwrap().use_count;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "发个表情包"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;

        // 文本：仅 1 条，content == "好呀"（标记已剥离）
        let text_msgs: Vec<_> = sent.lock().unwrap()
            .iter().filter(|b| b["msg_type"].as_i64() != Some(7)).cloned().collect();
        assert_eq!(text_msgs.len(), 1, "应发 1 条文本");
        assert_eq!(text_msgs[0]["content"], "好呀", "标记应剥离: {}", text_msgs[0]["content"]);

        // 表情：1 条 msg_type=7，file_info 透传，file_data 解码 == 第 2 张文件字节
        use base64::Engine as _;
        let media_msgs: Vec<_> = sent.lock().unwrap()
            .iter().filter(|b| b["msg_type"].as_i64() == Some(7)).cloned().collect();
        assert_eq!(media_msgs.len(), 1, "应发 1 条表情");
        // 独立作用域释放锁（后续有 await，守卫不得跨 await 点）
        {
            let files = files.lock().unwrap();
            assert_eq!(files.len(), 1, "应上传 1 次");
            assert_eq!(files[0]["file_type"], 1, "表情走图片上传 file_type=1");
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(files[0]["file_data"].as_str().unwrap()).unwrap();
            assert_eq!(decoded, b2, "上传字节应==第 2 张表情文件");
        }
        // 窗口 seq 连续：文本 seq=1、表情 seq=2（同一被动窗口 msg_id=m1）
        let text_seq = text_msgs[0]["msg_seq"].as_u64().unwrap();
        let media_seq = media_msgs[0]["msg_seq"].as_u64().unwrap();
        assert_eq!(text_seq, 1, "文本应取窗口第 1 个 seq");
        assert_eq!(media_seq, 2, "表情应取窗口第 2 个 seq");

        // use_count 第二张 +1
        assert_eq!(state.store.sticker_get(&h2).unwrap().use_count, use_before + 1, "命中表情的 use_count 应 +1");

        // history 不含标记；chatlog 含 [sticker]
        let sess = state.sessions.get_or_create(&ChatId::C2c("O".into())).await;
        let hist = sess.recent(10).await;
        let assistant_lines: Vec<&str> = hist.iter().filter(|m| m.role == Role::Assistant).map(|m| m.content.as_str()).collect();
        assert!(assistant_lines.iter().all(|l| !l.contains("[[表情")), "history 应存剥离后文本: {assistant_lines:?}");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[sticker]"), "chatlog 应含 [sticker] 后缀: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sticker_marker_invalid_dropped() {
        // 5.4：LLM 回 "嗯[[表情:99]]"（越界）→ 文本"嗯"、无表情发送、无 panic
        let h1 = "a".repeat(64);
        let stickers = [(h1.as_str(), "png", "一只猫", b"X1".to_vec())];
        let (state, modules, files, sent, _llm_seen, dir) =
            spawn_marker_mocks("invalid", "嗯[[表情:99]]", false, &stickers).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "来表情"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        let media_msgs: Vec<_> = sent.lock().unwrap()
            .iter().filter(|b| b["msg_type"].as_i64() == Some(7)).cloned().collect();
        assert!(media_msgs.is_empty(), "越界标记不应发表情");
        let files = files.lock().unwrap();
        assert!(files.is_empty(), "越界标记不应上传");
        let text_msgs: Vec<_> = sent.lock().unwrap()
            .iter().filter(|b| b["msg_type"].as_i64() != Some(7)).cloned().collect();
        assert_eq!(text_msgs.len(), 1);
        assert_eq!(text_msgs[0]["content"], "嗯", "标记应剥离: {}", text_msgs[0]["content"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sticker_no_catalog_strips_leak() {
        // 5.4：无已描述表情 → system 不含"表情包目录"；恶意 LLM 回 "哈[[表情:1]]" → 发"哈"（标记剥离防泄漏）、无表情
        let h1 = "a".repeat(64);
        // 仅入库不描述 → 目录为空（sticker_catalog 过滤 description != ''）
        let stickers = [(h1.as_str(), "png", "", b"X1".to_vec())];
        let (state, modules, files, sent, llm_seen, dir) =
            spawn_marker_mocks("nocat", "哈[[表情:1]]", false, &stickers).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "哈哈"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        // system 不含目录
        let main_call = llm_seen.lock().unwrap().iter().find(|b| {
            b["messages"].as_array().unwrap().first().unwrap()["content"].as_str().unwrap().contains("鱼窝")
        }).cloned().unwrap();
        assert!(!main_call["messages"][0]["content"].as_str().unwrap().contains("表情包目录"), "无已描述表情时 system 不应含目录");
        // 标记剥离、无表情
        let media_msgs: Vec<_> = sent.lock().unwrap().iter().filter(|b| b["msg_type"].as_i64() == Some(7)).cloned().collect();
        assert!(media_msgs.is_empty(), "无目录时标记应被剥离，不发表情");
        assert!(files.lock().unwrap().is_empty());
        let text_msgs: Vec<_> = sent.lock().unwrap().iter().filter(|b| b["msg_type"].as_i64() != Some(7)).cloned().collect();
        assert_eq!(text_msgs[0]["content"], "哈", "标记应剥离防泄漏: {}", text_msgs[0]["content"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sticker_catalog_disabled() {
        // 5.4：sticker_catalog_enabled=false → system 不含目录、标记剥离、无表情（防泄漏语义同无目录）
        let h1 = "a".repeat(64);
        let stickers = [(h1.as_str(), "png", "一只猫", b"X1".to_vec())];
        let (state, modules, files, sent, llm_seen, dir) =
            spawn_marker_mocks("disabled", "哈[[表情:1]]", true, &stickers).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "来表情"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        let main_call = llm_seen.lock().unwrap().iter().find(|b| {
            b["messages"].as_array().unwrap().first().unwrap()["content"].as_str().unwrap().contains("鱼窝")
        }).cloned().unwrap();
        assert!(!main_call["messages"][0]["content"].as_str().unwrap().contains("表情包目录"), "开关关时 system 不应含目录");
        let media_msgs: Vec<_> = sent.lock().unwrap().iter().filter(|b| b["msg_type"].as_i64() == Some(7)).cloned().collect();
        assert!(media_msgs.is_empty(), "开关关时标记应被剥离，不发表情");
        assert!(files.lock().unwrap().is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sticker_catalog_order_in_system() {
        // 5.4：预置已描述表情 + 人物记忆 → 主对话 system 中：人物记忆 < 表情包目录 < 人格（顺序断言）
        let h1 = "a".repeat(64);
        let stickers = [(h1.as_str(), "png", "一只猫", b"X1".to_vec())];
        let (state, modules, _files, _sent, llm_seen, dir) =
            spawn_marker_mocks("order", "好呀", false, &stickers).await;
        // 人物记忆块（注入 system 的"关于当前用户的记忆"标记）
        state.store.person_insert("主人自称大肥鱼", "O", 1.0, crate::chat::memory::now_secs());
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "聊天"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        let main_call = llm_seen.lock().unwrap().iter().find(|b| {
            b["messages"].as_array().unwrap().first().unwrap()["content"].as_str().unwrap().contains("鱼窝")
        }).cloned().expect("应有主对话调用");
        let sys = main_call["messages"][0]["content"].as_str().unwrap().to_string();
        let person_i = sys.find("关于当前用户的记忆").expect("system 应含人物记忆块");
        let sticker_i = sys.find("表情包目录").expect("system 应含表情包目录");
        let persona_i = sys.find("鱼窝").expect("system 应含人格");
        assert!(person_i < sticker_i, "目录应在人物记忆之后: {sys}");
        assert!(sticker_i < persona_i, "目录应在人格之前: {sys}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bubble_delay_ms_range() {
        // 5.3：bubble_delay_ms 采样恒在 300..=1200（纯函数 300 + seed%901）
        for seed in [0u32, 1, 7, 899, 900, 123456, u32::MAX] {
            let d = super::bubble_delay_ms(seed);
            assert!((300..=1200).contains(&d), "seed={seed} → {d} 越界");
        }
        assert_eq!(super::bubble_delay_ms(0), 300);
        assert_eq!(super::bubble_delay_ms(900), 1200);
    }

    // ---------- Y 轮：工具总线两段式 e2e ----------

    /// Y 轮：内容感知 LLM mock（phase1/phase2/歌词 分流）+ files/messages/images 合并。
    /// 返回 (llm_base, send_base, images_addr, llm_seen, files_seen, sent)。
    async fn spawn_two_phase_mocks(
        phase1: &str,
        phase2: &str,
        lyric: Option<&str>,
    ) -> (
        String,
        String,
        String,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
        Arc<std::sync::Mutex<Vec<serde_json::Value>>>,
    ) {
        use axum::routing::post;
        let phase1 = phase1.to_string();
        let phase2 = phase2.to_string();
        let lyric = lyric.map(str::to_string);
        let llm_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let llm_seen2 = Arc::clone(&llm_seen);
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&llm_seen2);
                let p1 = phase1.clone();
                let p2 = phase2.clone();
                let ly = lyric.clone();
                async move {
                    let sys = body["messages"]
                        .as_array()
                        .and_then(|m| m.first())
                        .and_then(|s| s["content"].as_str())
                        .unwrap_or("");
                    seen.lock().unwrap().push(body.clone());
                    if sys.contains("记忆提取器") {
                        return Json(serde_json::json!({ "choices": [{ "message": { "content": "{\"memories\":[],\"person\":[],\"mood\":{\"valence\":0.0,\"energy\":0.5}}" } }] }));
                    }
                    if sys.contains("歌词作者") {
                        return Json(serde_json::json!({ "choices": [{ "message": { "content": ly.unwrap_or_default() } }] }));
                    }
                    let last = body["messages"]
                        .as_array()
                        .and_then(|m| m.last())
                        .and_then(|x| x["content"].as_str())
                        .unwrap_or("");
                    let reply = if last.contains("工具执行结果") { p2 } else { p1 };
                    Json(serde_json::json!({ "choices": [{ "message": { "content": reply } }] }))
                }
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });

        let files_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let sent = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let fu = Arc::clone(&files_seen);
        let mu = Arc::clone(&sent);
        let mg = Arc::clone(&sent);
        let fg = Arc::clone(&files_seen);
        let send_app = Router::new()
            .route(
                "/v2/users/{openid}/files",
                post(move |Json(body): Json<serde_json::Value>| {
                    let s = fu;
                    async move {
                        s.lock().unwrap().push(body);
                        Json(serde_json::json!({ "file_info": "VFI1", "file_uuid": "u1", "ttl": 3600 }))
                    }
                }),
            )
            .route(
                "/v2/users/{openid}/messages",
                post(move |Json(body): Json<serde_json::Value>| {
                    let s = mu;
                    async move {
                        s.lock().unwrap().push(body);
                        Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            )
            .route(
                "/v2/groups/{openid}/messages",
                post(move |Json(body): Json<serde_json::Value>| {
                    let s = mg;
                    async move {
                        s.lock().unwrap().push(body);
                        Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            )
            .route(
                "/v2/groups/{openid}/files",
                post(move |Json(body): Json<serde_json::Value>| {
                    let s = fg;
                    async move {
                        s.lock().unwrap().push(body);
                        Json(serde_json::json!({ "file_info": "VFI1", "file_uuid": "u1", "ttl": 3600 }))
                    }
                }),
            );
        let send_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let send_addr = send_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(send_listener, send_app).await.unwrap() });

        // images mock：b64 固定字节（draw 工具产出）
        let images_app = Router::new().route(
            "/v1/images/generations",
            post(move |Json(_body): Json<serde_json::Value>| {
                async move {
                    Json(serde_json::json!({
                        "data": [ { "b64_json": base64::engine::general_purpose::STANDARD.encode(b"fake-draw-png") } ]
                    }))
                }
            }),
        );
        let images_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let images_addr = images_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(images_listener, images_app).await.unwrap() });

        (
            format!("http://{llm_addr}"),
            format!("http://{send_addr}"),
            format!("http://{images_addr}"),
            llm_seen,
            files_seen,
            sent,
        )
    }

    /// 过滤 LLM 调用（排除记忆提取器与歌词作者），用于计数主对话调用。
    fn main_llm_calls(seen: &std::sync::MutexGuard<'_, Vec<serde_json::Value>>) -> Vec<serde_json::Value> {
        seen
            .iter()
            .filter(|b| {
                let sys = b["messages"]
                    .as_array()
                    .and_then(|m| m.first())
                    .and_then(|s| s["content"].as_str())
                    .unwrap_or("");
                !sys.contains("记忆提取器") && !sys.contains("歌词作者")
            })
            .cloned()
            .collect()
    }

    #[tokio::test]
    async fn hub_bash_two_phase_e2e() {
        // GATE-Y2/Y3：bush_enabled + 白名单 "echo yuwo-ok" → owner c2c →
        // phase1 [[bash:echo yuwo-ok]] → 执行 exit=0 → 结果回注 → phase2 引结果 → 1 条含 yuwo-ok；
        // tool_log 1 行 allowed=1 exit=0 output 含 yuwo-ok；chatlog [tool]；主 LLM 恰 2 次。
        crate::logging::init();
        let (llm_base, send_base, _img, llm_seen, _files, sent) =
            spawn_two_phase_mocks("[[bash:echo yuwo-ok]]", "结果来了：yuwo-ok", None).await;
        let dir = std::env::temp_dir().join(format!("yuwo-tool-bash-{}", std::process::id()));
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        {
            let mut c = state.cfg.write().await;
            c.bush_enabled = true;
            c.memory_extract_enabled = false; // 排除后台提取干扰调用计数
        }
        state.store.bush_add("echo yuwo-ok", "冒烟", 1000);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "帮我跑 echo yuwo-ok"));
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1, "恰 1 条文字气泡: {sends:?}");
        assert!(sends[0]["content"].as_str().unwrap().contains("yuwo-ok"), "phase2 引用结果: {sends:?}");
        drop(sends);
        let calls = main_llm_calls(&llm_seen.lock().unwrap());
        assert_eq!(calls.len(), 2, "主对话 LLM 恰 phase1+phase2 共 2 次");
        let log = state.store.tool_list_recent(10);
        assert_eq!(log.len(), 1, "tool_log 1 行");
        assert_eq!(log[0].tool, "bash");
        assert!(log[0].allowed, "allowed=1");
        assert_eq!(log[0].exit_code, Some(0), "echo exit 0");
        assert!(log[0].output.contains("yuwo-ok"), "output 含结果: {:?}", log[0].output);
        // chatlog [tool]
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let chatlog = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(chatlog.contains("[tool]"), "chatlog 应含 [tool]: {chatlog}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_bash_not_in_whitelist_denied() {
        // 白名单无 "ls -la" → allowed=0、无进程执行；phase2 照常 → 发 1 条。
        crate::logging::init();
        let (llm_base, send_base, _img, _llm_seen, _files, sent) =
            spawn_two_phase_mocks("[[bash:ls -la]]", "没有权限执行这个命令", None).await;
        let dir = std::env::temp_dir().join(format!("yuwo-tool-bash-deny-{}", std::process::id()));
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        {
            let mut c = state.cfg.write().await;
            c.bush_enabled = true;
            c.memory_extract_enabled = false;
        }
        state.store.bush_add("echo yuwo-ok", "x", 1000); // 故意不加 ls -la
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "列出目录"));
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1, "拒绝也 phase2 回注 → 发 1 条");
        let log = state.store.tool_list_recent(10);
        assert_eq!(log.len(), 1);
        assert!(!log[0].allowed, "白名单外 allowed=0");
        assert!(log[0].exit_code.is_none(), "拒绝无 exit_code");
        assert!(log[0].output.contains("白名单"), "output 说明原因: {:?}", log[0].output);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_sudo_mode_decision_paths() {
        // UI3n B3：sudo 提权模式决策层（直调 run_tool，不 spawn 真实 sudo，CI 确定性）：
        // ① sudo 模式 + 红线命令（rm -rf /）→ 早拒「红线」，审计 mode=sudo；
        // ② sudo 模式 + 群聊 → 群聊禁令，审计 mode=sudo（sudo_mode 拒绝路径归属提权审计）；
        // ③ 白名单模式（sudo 关）+ 白名单外 → 原语义「不在白名单内」，审计 mode=whitelist。
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-sudo-deny-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), "http://127.0.0.1:1".into(), false, None).await;
        {
            let mut c = state.cfg.write().await;
            c.bush_enabled = true;
        }
        let llm = LlmClient::new("http://127.0.0.1:1", "k", "m"); // 决策早拒，llm 不被调用
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let chat_c2c = ChatId::C2c("O".into()); // owner = O（test_state_full 固定）
        let chat_group = ChatId::Group("G1".into());

        // 开启 sudo 模式（内存开关 + 密码槽；密码内容无关——拒绝路径不执行）
        *state.sudo.sudo_pw.lock().unwrap() = Some(b"unused".to_vec());
        state.sudo.enabled.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(state.sudo.can_run() || !crate::sudo::SudoState::platform_supported(), "平台支持时 can_run 应为真");

        // ① 红线早拒
        let (_r, _p, executed) = hub
            .run_tool(&chat_c2c, &ToolRequest::Bash("rm -rf /".into()), &llm, "O", false, false)
            .await;
        assert!(!executed, "红线早拒不进入执行");
        let log = state.store.tool_list_recent(10);
        assert_eq!(log[0].mode, "sudo", "sudo 模式拒绝记 mode=sudo");
        assert!(!log[0].allowed);
        assert!(log[0].output.contains("红线"), "{:?}", log[0].output);

        // ② 群聊禁令（群内永不提权，§9.4）
        let (_r, _p, executed) = hub
            .run_tool(&chat_group, &ToolRequest::Bash("ls -la /".into()), &llm, "O", false, true)
            .await;
        assert!(!executed);
        let log = state.store.tool_list_recent(10);
        assert_eq!(log[0].mode, "sudo");
        assert!(log[0].output.contains("群聊"), "{:?}", log[0].output);

        // ③ 关闭 sudo → 白名单原语义（ls -la 未放行）
        state.sudo.enabled.store(false, std::sync::atomic::Ordering::SeqCst);
        let (_r, _p, executed) = hub
            .run_tool(&chat_c2c, &ToolRequest::Bash("ls -la /".into()), &llm, "O", false, false)
            .await;
        assert!(!executed);
        let log = state.store.tool_list_recent(10);
        assert_eq!(log[0].mode, "whitelist", "白名单路径审计回落 whitelist");
        assert!(log[0].output.contains("白名单"), "{:?}", log[0].output);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_bash_group_denied() {
        // 群聊永远无 bash：order 开（使 tool_active）+ 白名单有命令，群内 [[bash:…]] → allowed=0。
        crate::logging::init();
        let (llm_base, send_base, _img, _llm_seen, _files, sent) =
            spawn_two_phase_mocks("[[bash:echo yuwo-ok]]", "群里不能跑命令", None).await;
        let dir = std::env::temp_dir().join(format!("yuwo-tool-bash-group-{}", std::process::id()));
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        {
            // apply_config 同步 access 策略（群放行须进 AccessPolicy，光写 cfg 不同步）
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.bush_enabled = true;
            next.order_tools_enabled = true; // 使 section 非空 → tool_active（群内 bash 仍被拒）
            next.allow_groups = "G1".into();
            next.memory_extract_enabled = false;
            state.apply_config(next, &prev).await;
        }
        state.store.bush_add("echo yuwo-ok", "x", 1000);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::group_tests::group_event("m1", "G1", "O", "跑一下命令"));
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let log = state.store.tool_list_recent(10);
        assert_eq!(log.len(), 1, "tool_log 1 行");
        assert_eq!(log[0].tool, "bash");
        assert!(!log[0].allowed, "群聊 bash allowed=0");
        assert!(log[0].output.contains("群聊"), "原因含群聊: {:?}", log[0].output);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_tool_draw_e2e() {
        // order on + images mock → phase1 [[tool:draw:一只猫]] → 生图 → phase2 "画好啦" →
        // 文字 1 条 + 图片 1 条（msg_type=7，file_data 为 mock 字节）；prompt 出站脱敏锚。
        crate::logging::init();
        let (llm_base, send_base, img_addr, _llm_seen, files_seen, sent) =
            spawn_two_phase_mocks("[[tool:draw:一只猫]]", "画好啦", None).await;
        let dir = std::env::temp_dir().join(format!("yuwo-tool-draw-{}", std::process::id()));
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        {
            let mut c = state.cfg.write().await;
            c.order_tools_enabled = true;
            c.image_gen_base_url = img_addr;
            c.memory_extract_enabled = false;
        }
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "画一只在雨里的猫"));
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if sent.lock().unwrap().len() >= 2 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let sends = sent.lock().unwrap();
        let text_sends: Vec<_> = sends.iter().filter(|b| b["msg_type"] == 0).collect();
        let media_sends: Vec<_> = sends.iter().filter(|b| b["msg_type"] == 7).collect();
        assert_eq!(text_sends.len(), 1, "文字气泡 1 条");
        assert_eq!(media_sends.len(), 1, "图片媒体 1 条");
        assert_eq!(text_sends[0]["content"], "画好啦");
        // 顺序：文字先（seq 小）媒体后；且图片文件数据为 mock 字节
        let up = files_seen.lock().unwrap();
        assert_eq!(up.len(), 1, "1 次图片上传");
        assert_eq!(up[0]["file_type"], 1, "图片 file_type=1");
        let b64 = up[0]["file_data"].as_str().unwrap();
        let decoded = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        assert_eq!(decoded, b"fake-draw-png".to_vec(), "图片出站为 mock 字节");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_tool_sing_e2e() {
        // phase1 [[tool:sing:雨]] → 歌词 mock 2 行 → 文字 1 条 + 语音 2 条（file_type=3）；主 LLM = phase1+歌词+phase2 = 3。
        crate::logging::init();
        let (llm_base, send_base, _img, llm_seen, _files, sent) =
            spawn_two_phase_mocks("[[tool:sing:雨]]", "唱好啦", Some("第一行歌词\n第二行歌词")).await;
        let dir = std::env::temp_dir().join(format!("yuwo-tool-sing-{}", std::process::id()));
        let synth = Arc::new(VoiceFakeSynth::new(false));
        let (state, modules) =
            test_state_full(dir.clone(), llm_base, send_base, false, Some(Arc::clone(&synth) as _)).await;
        {
            let mut c = state.cfg.write().await;
            c.order_tools_enabled = true;
            c.memory_extract_enabled = false;
        }
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "唱一首雨的歌"));
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if sent.lock().unwrap().len() >= 3 {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let sends = sent.lock().unwrap();
        let text_sends: Vec<_> = sends.iter().filter(|b| b["msg_type"] == 0).collect();
        let media_sends: Vec<_> = sends.iter().filter(|b| b["msg_type"] == 7).collect();
        assert_eq!(text_sends.len(), 1, "文字气泡 1 条");
        assert_eq!(media_sends.len(), 2, "语音 2 条（歌词 2 行）");
        for m in &media_sends {
            assert_eq!(m["msg_type"], 7);
        }
        // 语音合成恰 2 次
        let synth_calls = synth.calls.lock().unwrap();
        assert_eq!(synth_calls.len(), 2, "TTS 合成 2 次: {synth_calls:?}");
        // LLM 总调用 = phase1 + 歌词 + phase2 = 3（任务书 §5.4）
        let all = {
            let guard = llm_seen.lock().unwrap();
            guard
                .iter()
                .filter(|b| {
                    let sys = b["messages"]
                        .as_array()
                        .and_then(|m| m.first())
                        .and_then(|s| s["content"].as_str())
                        .unwrap_or("");
                    !sys.contains("记忆提取器")
                })
                .count()
        };
        assert_eq!(all, 3, "LLM 总调用 = phase1 + 歌词 + phase2 = 3");
        // 主对话（不含歌词生成）= phase1 + phase2 = 2
        let main = main_llm_calls(&llm_seen.lock().unwrap());
        assert_eq!(main.len(), 2, "主对话 LLM 恰 2 次");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_tools_off_strips_marker() {
        // 全关（bush/order 默认 false）+ LLM 幻觉输出 [[bash:…]] → 单段路径剥离标记、发"你好"；
        // 无 tool_log；主 LLM 1 次（零漂移锚）。
        crate::logging::init();
        let (llm_base, send_base, _img, llm_seen, _files, sent) =
            spawn_two_phase_mocks("[[bash:echo x]]你好", "不应出现", None).await;
        let dir = std::env::temp_dir().join(format!("yuwo-tool-off-{}", std::process::id()));
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, false, None).await;
        {
            let mut c = state.cfg.write().await;
            c.memory_extract_enabled = false;
        }
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "你好"));
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1, "单段发 1 条");
        assert_eq!(sends[0]["content"].as_str().unwrap(), "你好", "幻觉标记被剥离: {sends:?}");
        drop(sends);
        assert!(state.store.tool_list_recent(10).is_empty(), "全关无 tool_log");
        let calls = main_llm_calls(&llm_seen.lock().unwrap());
        assert_eq!(calls.len(), 1, "零漂移：主 LLM 恰 1 次");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_tools_trial_no_exec() {
        // trial + 白名单 → 工具零执行（0 进程）0 发送；tool_log allowed=0 output 含"试运行"；chatlog trial [tool]。
        crate::logging::init();
        let (llm_base, send_base, _img, _llm_seen, _files, sent) =
            spawn_two_phase_mocks("[[bash:echo yuwo-ok]]", "结果来了：yuwo-ok", None).await;
        let dir = std::env::temp_dir().join(format!("yuwo-tool-trial-{}", std::process::id()));
        let (state, modules) = test_state_full(dir.clone(), llm_base, send_base, true, None).await; // trial=true
        {
            let mut c = state.cfg.write().await;
            c.bush_enabled = true;
            c.memory_extract_enabled = false;
        }
        state.store.bush_add("echo yuwo-ok", "x", 1000);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "跑一下"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        assert!(sent.lock().unwrap().is_empty(), "trial 零发送");
        let log = state.store.tool_list_recent(10);
        assert_eq!(log.len(), 1, "trial 也写 tool_log");
        assert!(!log[0].allowed, "trial allowed=0");
        assert!(log[0].output.contains("试运行"), "output 含试运行: {:?}", log[0].output);
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let chatlog = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(chatlog.contains("[tool]") && chatlog.contains("\"trial\":true"), "chatlog trial [tool]: {chatlog}");
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- V 轮：目录注入概率 + TTS 多供应商路由 ----------

    #[test]
    fn catalog_roll_matrix() {
        // GATE-V4：>=100 短路恒真（零漂移生命线：默认 100 与 U 轮行为逐位等价）；0 恒假；50 定点（entropy%100 < 50）
        for e in [0u32, 1, 49, 50, 99, 100, 137, u32::MAX] {
            assert!(super::catalog_roll(100, e), "probability=100 应恒真 entropy={e}");
            assert!(!super::catalog_roll(0, e), "probability=0 应恒假 entropy={e}");
        }
        assert!(super::catalog_roll(50, 49), "49%100=49 < 50 → 命中");
        assert!(!super::catalog_roll(50, 50), "50%100=50 !< 50 → 不命中");
        assert!(super::catalog_roll(50, 137), "137%100=37 < 50 → 命中");
        assert!(!super::catalog_roll(50, 150), "150%100=50 → 不命中");
        // >100 恒真（面板/effective 双侧 clamp 0..=100，负数不可达——公式按任务书字面保留）
        assert!(super::catalog_roll(120, 99));
        assert!(!super::catalog_roll(1, 99), "probability=1 时仅 entropy%100==0 命中");
        assert!(super::catalog_roll(1, 0));
    }

    /// V 轮 TTS e2e mock：捕获 POST /v1/text-to-speech/{vid} 的 vid/xi-api-key/query/body 四元组。
    /// query 直接取原始 uri（含路径后 ? 串）——speed 位置以 T0 实测为准（query 非 body）。
    async fn spawn_tts_capture() -> (String, Arc<std::sync::Mutex<Vec<(String, String, String, serde_json::Value)>>>) {
        use axum::body::Bytes;
        use axum::http::HeaderMap;
        let cap = Arc::new(std::sync::Mutex::new(Vec::<(String, String, String, serde_json::Value)>::new()));
        let cap2 = Arc::clone(&cap);
        let app = Router::new().route(
            "/v1/text-to-speech/{voice_id}",
            axum::routing::post(
                move |vid: axum::extract::Path<String>,
                      parts: axum::extract::OriginalUri,
                      headers: HeaderMap,
                      body: Bytes| {
                    let cap = Arc::clone(&cap2);
                    async move {
                        let query = parts.0.query().unwrap_or("").to_string();
                        let key = headers.get("xi-api-key").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
                        let json: serde_json::Value =
                            serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
                        cap.lock().unwrap().push((vid.0, key, query, json));
                        ([(axum::http::header::CONTENT_TYPE, "audio/mpeg")], b"bz-mp3".to_vec())
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), cap)
    }

    /// 向 state 播种 breezeblue 形态供应商（supports_tts=true，指向给定 base）。
    fn seed_bz_provider(state: &Arc<AppState>, id: &str, base: &str) {
        state.store.providers_set(&[serde_json::json!({
            "id": id, "name": "BZ", "base_url": base, "api_key": "BZKEY",
            "context_window": 0, "vision": false, "supports_image_gen": false,
            "supports_tts": true, "models": []
        })]);
    }

    #[tokio::test]
    async fn tts_route_e2e() {
        // GATE-V1：binding tts=bz → /voice 走 breezeblue：mock 收 POST，
        //   断言 vid=BZVOICE、xi-api-key 头、query 含 speed=1（T0 修正：+0% → 1.0 → "1" 在 query）、
        //   body 仅 {text}（无 speed 键——422 教训）、语音条 file_type=3；
        //   随后切回 builtin → 下一发 /voice 走 VoiceFakeSynth（binding 现读现裁决，不写 cfg）。
        crate::logging::init();
        let (tts_base, cap) = spawn_tts_capture().await;
        let (send_base, files_seen, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-ttsroute-e2e-{}", std::process::id()));
        let fake = Arc::new(VoiceFakeSynth::new(false));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, Some(Arc::clone(&fake) as _)).await;
        seed_bz_provider(&state, "bz", &tts_base);
        state.store.set("providers.binding.tts", "bz").unwrap();
        state.store.set("providers.binding.tts_voice", "BZVOICE").unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/voice 你好呀鱼窝"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        // 切回内置 → 第二发应走 Edge 假合成（不写 cfg，仅 binding kv）
        state.store.set("providers.binding.tts", "").unwrap();
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m2", "/voice 第二发"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;

        let calls = cap.lock().unwrap();
        assert_eq!(calls.len(), 1, "仅第一发走第三方: {calls:?}");
        assert_eq!(calls[0].0, "BZVOICE", "音色应取 binding.tts_voice");
        assert_eq!(calls[0].1, "BZKEY", "应带 xi-api-key 头");
        assert!(calls[0].2.contains("speed=1"), "query 应含 speed=1（T0：+0%→1.0）: {}", calls[0].2);
        assert!(calls[0].2.contains("output_format=mp3"), "query 应含 output_format=mp3: {}", calls[0].2);
        assert_eq!(calls[0].3, serde_json::json!({ "text": "你好呀鱼窝" }), "body 严格仅 text（speed 禁入 body）");
        drop(calls);
        // builtin 路径：fake 恰 1 次（第二发）
        let fakes = fake.calls.lock().unwrap();
        assert_eq!(fakes.len(), 1, "切回 builtin 后应走 VoiceFakeSynth");
        assert_eq!(fakes[0].0, "第二发");
        // 两发都应成语音条 file_type=3
        let files = files_seen.lock().unwrap();
        assert_eq!(files.len(), 2, "两发都应上传语音");
        assert!(files.iter().all(|f| f["file_type"] == 3));
        drop(files);
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 2);
        assert!(sends.iter().all(|m| m["msg_type"] == 7));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn tts_route_sing_speeds() {
        // GATE-V2：/sing 4 行歌词（RATES 四档 +0/+10/-5/+15）→ breezeblue mock query speed 依序 1/1.1/0.95/1.15
        crate::logging::init();
        let (tts_base, cap) = spawn_tts_capture().await;
        // LLM mock：歌词作者 → 固定四行
        let llm_app = Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(|| async {
                Json(serde_json::json!({ "choices": [{ "message": { "content": "一\n二\n三\n四" } }] }))
            }),
        );
        let llm_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let llm_addr = llm_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(llm_listener, llm_app).await.unwrap() });
        let (send_base, files_seen, sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-ttssing-{}", std::process::id()));
        let fake = Arc::new(VoiceFakeSynth::new(false));
        let (state, modules) = test_state_full(
            dir.clone(),
            format!("http://{llm_addr}"),
            send_base,
            false,
            Some(Arc::clone(&fake) as _),
        )
        .await;
        seed_bz_provider(&state, "bz", &tts_base);
        state.store.set("providers.binding.tts", "bz").unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/sing 一首歌"));
        tokio::time::sleep(Duration::from_millis(1400)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;

        let calls = cap.lock().unwrap();
        assert_eq!(calls.len(), 4, "四行应四次合成: {calls:?}");
        for (i, want) in ["1", "1.1", "0.95", "1.15"].iter().enumerate() {
            assert_eq!(calls[i].2, format!("output_format=mp3&speed={want}"), "第 {} 行 query 语速映射", i + 1);
        }
        let texts: Vec<&str> = calls.iter().map(|c| c.3["text"].as_str().unwrap_or("")).collect();
        assert_eq!(texts, vec!["一", "二", "三", "四"]);
        drop(calls);
        assert_eq!(fake.calls.lock().unwrap().len(), 0, "绑定第三方时不应走 Edge 路径");
        assert_eq!(files_seen.lock().unwrap().len(), 4, "四行都应上传");
        assert_eq!(sent.lock().unwrap().len(), 4);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn tts_route_unbound_provider_falls_back() {
        // GATE-V1 边界：binding 指向不存在 id → 回落 VoiceFakeSynth（路由红线：内置永远可用）
        crate::logging::init();
        let (send_base, files_seen, _sent) = spawn_files_and_send_mocks().await;
        let dir = std::env::temp_dir().join(format!("yuwo-ttsfallback-{}", std::process::id()));
        let fake = Arc::new(VoiceFakeSynth::new(false));
        let (state, modules) =
            test_state_full(dir.clone(), "http://127.0.0.1:1".into(), send_base, false, Some(Arc::clone(&fake) as _)).await;
        state.store.set("providers.binding.tts", "ghost-not-here").unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "/voice 回落测试"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(fake.calls.lock().unwrap().len(), 1, "幽灵 id 应回落内置");
        assert_eq!(files_seen.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn collect_autolabel_enqueues() {
        // GATE-V3：sticker_autolabel_enabled=true → owner 纯图收集后自动入队（pending=1）；
        //   同图重发不重复入队（insert 冲突 → skipped 零动作）；flag=false 对照组不入队。
        crate::logging::init();
        let img_url = spawn_image_server().await;
        // 开：收集 1 张 → 队列 pending 1；重复收集 → 仍 1（去重双保险：insert 冲突 + 队列 dedup）
        let (state, modules) = test_state(Some("O"), false);
        state.store.set("sticker_autolabel_enabled", "true").unwrap();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        let _ = tx.send(image_event("m1", &img_url));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let _ = tx.send(image_event("m2", &img_url));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.store.sticker_count(), 1, "同图去重收集 1 张");
        let (p, r, f, d, _sk) = state.store.label_stats();
        assert_eq!((p, r, f, d), (1, 0, 0, 0), "自动入队且去重后 pending=1");
        // 关（test_state 默认 false）：新数据目录收集 → 不入队
        let (state2, modules2) = test_state(Some("O"), false);
        assert_eq!(state2.store.get("sticker_autolabel_enabled").as_deref(), None, "默认未写入 kv");
        let (tx2, rx2) = broadcast::channel(8);
        let hub2 = Hub::new(Arc::clone(&state2), Arc::clone(&modules2));
        let h2 = tokio::spawn(async move { hub2.run(rx2).await });
        let _ = tx2.send(image_event("m1", &img_url));
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(tx2);
        let _ = tokio::time::timeout(Duration::from_secs(3), h2).await;
        assert_eq!(state2.store.sticker_count(), 1, "对照组仍应收集");
        assert_eq!(
            state2.store.label_stats(),
            (0, 0, 0, 0, 0),
            "flag 关闭不应入队"
        );
    }

    #[tokio::test]
    async fn hub_catalog_probability_zero() {
        // GATE-V4 e2e：probability=0 + 已标注表情 + LLM 回 "好呀[[表情:1]]"
        //   → system 不含"表情包目录"、标记剥离、无表情上传/发送（复用 spawn_marker_mocks，cfg 直改 probability）
        let h1 = "a".repeat(64);
        let stickers = [(h1.as_str(), "png", "一只猫", b"X1".to_vec())];
        let (state, modules, files, sent, llm_seen, dir) =
            spawn_marker_mocks("prob0", "好呀[[表情:1]]", false, &stickers).await;
        state.cfg.write().await.sticker_catalog_probability = 0;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "来表情"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        let main_call = llm_seen.lock().unwrap().iter().find(|b| {
            b["messages"].as_array().unwrap().first().unwrap()["content"].as_str().unwrap().contains("鱼窝")
        }).cloned().expect("应有主对话调用");
        assert!(!main_call["messages"][0]["content"].as_str().unwrap().contains("表情包目录"), "probability=0 不应注入目录");
        let media_msgs: Vec<_> = sent.lock().unwrap().iter().filter(|b| b["msg_type"].as_i64() == Some(7)).cloned().collect();
        assert!(media_msgs.is_empty(), "无目录时标记应剥离、不发表情");
        assert!(files.lock().unwrap().is_empty(), "不应上传表情文件");
        let text_msgs: Vec<_> = sent.lock().unwrap().iter().filter(|b| b["msg_type"].as_i64() != Some(7)).cloned().collect();
        assert_eq!(text_msgs[0]["content"], "好呀", "标记剥离后发正文");
        std::fs::remove_dir_all(&dir).ok();
    }

    // ---------- W 轮：流式早发（LLM mock 用 axum + Body::from_stream 支持延迟分块/SSE 自然结束；send mock 合并 files 端点）----------

    /// 流式 LLM mock 模式。
    #[derive(Clone)]
    enum SseMode {
        /// 逐块投递 SSE：(块前延迟 ms, 帧 payload JSON)；全部投完流自然结束（None 收尾）。
        Deltas(Vec<(u64, String)>),
        /// stream:true → 500（回落测试）；stream:false → 正常 JSON（fallback 文本）。
        Stream500 { fallback: &'static str },
    }

    /// axum LLM mock：/v1/chat/completions 按 stream 标志分流；记录 (stream 请求数, 非流式请求数)。
    async fn spawn_stream_llm_mock(
        mode: SseMode,
    ) -> (String, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicUsize>) {
        use axum::routing::post;
        let stream_reqs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let json_reqs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let stream_reqs2 = Arc::clone(&stream_reqs);
        let json_reqs2 = Arc::clone(&json_reqs);
        let mode2 = mode.clone();
        let app = Router::new().route(
            "/v1/chat/completions",
            post(move |Json(body): Json<serde_json::Value>| {
                let stream_reqs = Arc::clone(&stream_reqs2);
                let json_reqs = Arc::clone(&json_reqs2);
                let mode = mode2.clone();
                async move {
                    use axum::response::IntoResponse as _;
                    let stream = body["stream"] == true;
                    let sys = body["messages"]
                        .as_array()
                        .and_then(|m| m.first())
                        .map(|s| s["content"].as_str().unwrap_or(""))
                        .unwrap_or("");
                    // 记忆提取器（非流式）→ 空 JSON（不计数主对话请求）
                    if sys.contains("记忆提取器") {
                        return Json(serde_json::json!({ "choices": [{ "message": { "content": "{\"memories\":[],\"person\":[],\"mood\":{\"valence\":0.0,\"energy\":0.5}}" } }] })).into_response();
                    }
                    if stream {
                        stream_reqs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        match &mode {
                            SseMode::Stream500 { .. } => {
                                return (
                                    axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                                    Json(serde_json::json!({ "error": { "message": "stream not supported" } })),
                                )
                                    .into_response();
                            }
                            SseMode::Deltas(deltas) => {
                                // 分块经 unfold 逐块 sleep 后投递（制造早发窗口），流耗尽即自然结束
                                use futures_util::stream::unfold;
                                let sse_body = axum::body::Body::from_stream(
                                    unfold(deltas.clone(), |items: Vec<(u64, String)>| async move {
                                        let (first, rest) = items.split_first()?;
                                        let (delay, payload) = first;
                                        tokio::time::sleep(std::time::Duration::from_millis(*delay)).await;
                                        let frame = axum::body::Bytes::from(format!("data: {payload}\n\n"));
                                        Some((
                                            Ok::<axum::body::Bytes, std::io::Error>(frame),
                                            rest.to_vec(),
                                        ))
                                    }),
                                );
                                return axum::response::Response::builder()
                                    .header(axum::http::header::CONTENT_TYPE, "text/event-stream")
                                    .body(sse_body)
                                    .expect("sse response");
                            }
                        }
                    }
                    // 非流式 JSON
                    json_reqs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let content = match &mode {
                        SseMode::Stream500 { fallback } => *fallback,
                        SseMode::Deltas(_) => "咕|||咕",
                    };
                    Json(serde_json::json!({ "choices": [{ "message": { "content": content } }] })).into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), stream_reqs, json_reqs)
    }

    /// 发送端 + files 端点 mock：messages 记录 (body, 相对启动 ms)；files 回 file_info（表情上传用）。
    async fn stream_send_mock() -> (String, Arc<std::sync::Mutex<Vec<(serde_json::Value, u64)>>>) {
        let sent = Arc::new(std::sync::Mutex::new(Vec::<(serde_json::Value, u64)>::new()));
        let sent2 = Arc::clone(&sent);
        let t0 = std::time::Instant::now();
        let app = Router::new()
            .route(
                "/v2/users/{openid}/messages",
                axum::routing::post(move |Json(body): Json<serde_json::Value>| {
                    let sent = Arc::clone(&sent2);
                    let t0 = t0;
                    async move {
                        sent.lock().unwrap().push((body, t0.elapsed().as_millis() as u64));
                        Json(serde_json::json!({ "id": "x" }))
                    }
                }),
            )
            .route(
                "/v2/users/{openid}/files",
                axum::routing::post(move |Json(_body): Json<serde_json::Value>| async move {
                    Json(serde_json::json!({ "file_info": "VFI1", "file_uuid": "u1", "ttl": 3600 }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), sent)
    }

    /// SSE 帧 payload（delta.content JSON；mock 侧包 data: 前缀）。
    fn sse(content: &str) -> String {
        format!(
            "{{\"choices\":[{{\"delta\":{{\"content\":{}}}}}]}}",
            serde_json::json!(content)
        )
    }

    /// 启动流式 e2e 状态（flag/trial 由调用方开）。
    async fn stream_state(
        tag: &str,
        llm_base: &str,
        send_base: &str,
    ) -> (Arc<AppState>, Arc<ModuleRegistry>) {
        let dir = std::env::temp_dir().join(format!("yuwo-stream-{tag}-{}", std::process::id()));
        test_state_full(dir.clone(), llm_base.into(), send_base.into(), false, None).await
    }

    /// GATE-W2：早发时序证明——chunk1 "好呀|||" 立即投递，chunk2 "咕咕" 延迟 1.2s 才来；
    /// 首条气泡在 chunk1 后（≤1s 内）即已送达，第二条须等 chunk2（≥1.2s 后）→ 早发成立。
    #[tokio::test]
    async fn hub_stream_early_send_e2e() {
        crate::logging::init();
        let d1 = sse("好呀|||");
        let d2 = sse("咕咕");
        // chunk1 快速（50ms），chunk2 延迟 1200ms → 早发窗口
        let (llm_base, stream_reqs, _json_reqs) =
            spawn_stream_llm_mock(SseMode::Deltas(vec![(50, d1), (1200, d2)])).await;
        let (send_base, sent) = stream_send_mock().await;
        let (state, modules) = stream_state("early", &llm_base, &send_base).await;
        state.cfg.write().await.llm_stream_enabled = true;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "聊天"));
        // 轮询：等到首条出现（此时第二条必未出现——chunk2 1.2s 后才到）
        let mut first_seen_ms = u64::MAX;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let n = sent.lock().unwrap().len();
            if n >= 1 {
                first_seen_ms = sent.lock().unwrap()[0].1;
                break;
            }
        }
        assert!(first_seen_ms < u64::MAX, "首条气泡应送达");
        // 早发核心证明：首条在 chunk2（1200ms）到达前即已送达（chunk1 仅 50ms）
        assert!(first_seen_ms < 1200, "首条应在 chunk2 前早发（<1200ms），实际 {first_seen_ms}ms");
        // 等第二条（chunk2 于 t≈1.2s 到达）
        let mut all = Vec::new();
        for _ in 0..60 {
            let n = {
                let guard = sent.lock().unwrap();
                all = guard.clone();
                guard.len()
            };
            if n >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        drop(sent);
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(all.len(), 2, "最终 2 条");
        assert_eq!(all[0].0["content"], "好呀", "顺序正确");
        assert_eq!(all[1].0["content"], "咕咕");
        assert!(all[1].1 >= 1200, "第二条须等 chunk2（≥1.2s）: {}ms < 1200ms", all[1].1);
        assert!(all[1].1 > all[0].1, "第二条应晚于第一条");
        assert_eq!(stream_reqs.load(std::sync::atomic::Ordering::SeqCst), 1, "应恰好 1 次 stream:true 请求");
        assert_eq!(state.stats.get().messages_sent, 2, "stats 2");
        // history 为含分隔符全文（剥离后）
        let sess = state.sessions.get_or_create(&ChatId::C2c("O".into())).await;
        let history = sess.recent(10).await;
        let last_assist = history.iter().rev().find(|m| m.role == Role::Assistant).map(|m| m.content.clone()).expect("应有 assistant 历史");
        assert_eq!(last_assist, "好呀|||咕咕", "history 应为含分隔符全文: {last_assist:?}");
    }

    /// GATE-W2：stream:true 返回 500、非流式返回 "好" → 回落成功、恰 1 条"好"、无重复。
    #[tokio::test]
    async fn hub_stream_fallback_on_start_failure() {
        crate::logging::init();
        let (llm_base, stream_reqs, json_reqs) =
            spawn_stream_llm_mock(SseMode::Stream500 { fallback: "好" }).await;
        let (send_base, sent) = stream_send_mock().await;
        let (state, modules) = stream_state("fb-start", &llm_base, &send_base).await;
        state.cfg.write().await.llm_stream_enabled = true;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "聊天"));
        let mut ok = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                ok = true;
                break;
            }
        }
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let all = sent.lock().unwrap().clone();
        assert!(ok, "回落应发出 1 条");
        assert_eq!(all.len(), 1, "恰 1 条（无重复）");
        assert_eq!(all[0].0["content"], "好");
        assert_eq!(stream_reqs.load(std::sync::atomic::Ordering::SeqCst), 1, "1 次 stream 尝试");
        assert_eq!(json_reqs.load(std::sync::atomic::Ordering::SeqCst), 1, "回落非流式恰 1 次");
    }

    /// GATE-W2：流式只收到 "第一句|||" 即连接结束（SSE 流断开与「投完自然结束」在 recv 侧同型：
    /// 部分段已发、余下未达）→ 恰 1 条"第一句"、history 含"第一句"、无回落重复。
    #[tokio::test]
    async fn hub_stream_mid_failure_partial() {
        crate::logging::init();
        let d1 = sse("第一句|||");
        let (llm_base, _stream_reqs, json_reqs) =
            spawn_stream_llm_mock(SseMode::Deltas(vec![(50, d1)])).await;
        let (send_base, sent) = stream_send_mock().await;
        let (state, modules) = stream_state("mid", &llm_base, &send_base).await;
        state.cfg.write().await.llm_stream_enabled = true;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "聊天"));
        let mut ok = false;
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if !sent.lock().unwrap().is_empty() {
                ok = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let all = sent.lock().unwrap().clone();
        assert!(ok, "部分段应已送达");
        assert_eq!(all.len(), 1, "恰 1 条（已发出后不回落）");
        assert_eq!(all[0].0["content"], "第一句");
        assert_eq!(json_reqs.load(std::sync::atomic::Ordering::SeqCst), 0, "已发出 1 条 → 严禁回落（非流式 0 次）");
        // history 含"第一句"
        let sess = state.sessions.get_or_create(&ChatId::C2c("O".into())).await;
        let history = sess.recent(10).await;
        let last_assist = history.iter().rev().find(|m| m.role == Role::Assistant).map(|m| m.content.clone()).expect("应有 assistant 历史");
        assert!(last_assist.contains("第一句"), "history 应含已收文本: {last_assist:?}");
    }

    /// GATE-W2：流式 "看这个[[表情:1]]|||哈哈" + 已描述表情 → 气泡 1 "看这个"（标记先剥后发）、
    /// 任何发送内容不含 [[表情、表情末尾发送（目录在、N 有效）、chatlog [sticker]。
    #[tokio::test]
    async fn hub_stream_marker_in_early_bubble() {
        crate::logging::init();
        let d1 = sse("看这个[[表情:1]]|||哈哈");
        let (llm_base, _stream_reqs, _json_reqs) =
            spawn_stream_llm_mock(SseMode::Deltas(vec![(50, d1)])).await;
        let (send_base, sent) = stream_send_mock().await;
        let (state, modules) = stream_state("marker", &llm_base, &send_base).await;
        state.cfg.write().await.llm_stream_enabled = true;
        // 预置已描述表情（目录 1 项 → [[表情:1]] 有效）
        let h1 = "a".repeat(64);
        {
            let sdir = std::path::Path::new(&state.cfg.read().await.data_dir).join("stickers");
            std::fs::create_dir_all(&sdir).ok();
            let now = crate::chat::memory::now_secs();
            std::fs::write(sdir.join(format!("{h1}.png")), b"X1").ok();
            state.store.sticker_insert(&h1, "png", 2, "c2c:O", "O", now);
            state.store.sticker_set_description(&h1, "一只猫");
        }
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "来表情"));
        let mut ok = false;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let guard = sent.lock().unwrap();
            if guard.iter().filter(|(b, _)| b["msg_type"].as_i64() == Some(7)).count() >= 1 {
                ok = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let all = sent.lock().unwrap().clone();
        assert!(ok, "表情应在文字气泡之后发送");
        let texts: Vec<&str> = all.iter().filter(|(b, _)| b["msg_type"].as_i64() != Some(7)).map(|(b, _)| b["content"].as_str().unwrap()).collect();
        assert_eq!(texts, vec!["看这个", "哈哈"], "气泡 1 文本应为剥离后的「看这个」: {texts:?}");
        for (b, _) in &all {
            let raw = b.to_string();
            assert!(!raw.contains("[[表情"), "任何发送内容不得含 [[表情: {raw}");
        }
        // 表情为最后一条（msg_type=7）
        assert_eq!(all.last().unwrap().0["msg_type"], 7, "表情永远在全部文字气泡之后");
        // chatlog [sticker]
        let dir = state.cfg.read().await.data_dir.clone();
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(std::path::Path::new(&dir).join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[sticker]"), "chatlog 应含 [sticker]: {log}");
    }

    /// GATE-W2：trial + flag on → 走旧路径（stream:true 请求 0 次）、0 发送、chatlog trial 行。
    #[tokio::test]
    async fn hub_stream_trial_uses_legacy() {
        crate::logging::init();
        let d1 = sse("咕|||咕");
        let (llm_base, stream_reqs, _json_reqs) =
            spawn_stream_llm_mock(SseMode::Deltas(vec![(50, d1)])).await;
        let (send_base, sent) = stream_send_mock().await;
        let (state, modules) = stream_state("trial", &llm_base, &send_base).await;
        state.cfg.write().await.llm_stream_enabled = true;
        // trial_mode 置 true（test_state_full 构造时 trial 参数为 false，这里经 apply_config 热更）。
        // 两个配置先落独立局部变量——若写成 &state.cfg.read().await.clone() 内联实参，
        // ReadGuard 临时值会存活到整个 apply_config().await 结束，与末尾 cfg.write() 自死锁（语句级临时值规则）。
        let next_cfg = {
            let mut c = state.cfg.read().await.clone();
            c.trial_mode = true;
            c
        };
        let prev_cfg = state.cfg.read().await.clone();
        state.apply_config(next_cfg, &prev_cfg).await;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "聊天"));
        tokio::time::sleep(Duration::from_millis(1000)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(stream_reqs.load(std::sync::atomic::Ordering::SeqCst), 0, "trial 下不应发 stream:true 请求");
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应真实发送");
        let dir = state.cfg.read().await.data_dir.clone();
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(std::path::Path::new(&dir).join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("\"trial\":true") || log.contains("\"trial\": true"), "chatlog 应含 trial 行: {log}");
        let _ = modules;
    }

    /// GATE-W2：等价哨兵——样本文本集逐块喂入 drain_complete_segments，最终气泡序列与 parse_reply 全量结果逐一相等。
    #[test]
    fn stream_split_matches_parse_reply() {
        use crate::chat::reply::{drain_complete_segments, parse_reply, truncate_bubble};
        // 样本文本集：无分隔 / 首尾分隔 / 连续分隔 / 空段 / 超长段
        let samples: Vec<String> = vec![
            "单段无分隔".into(),
            "a|||b|||c".into(),
            "前导|||空段|||尾部|||".into(),
            "a||||||b".into(),
            " ||| ||| ".into(),
            "x".repeat(2500),
        ];
        for text in &samples {
            // 逐字符增量喂入（模拟最碎的分帧；覆盖任意 chunk 边界）
            let mut pending = String::new();
            let mut got: Vec<String> = Vec::new();
            for ch in text.chars() {
                pending.push(ch);
                got.extend(drain_complete_segments(&mut pending));
            }
            // 收尾段（与非流式 parse_reply 同语义：trim + 截断）
            let remainder = pending.trim();
            if !remainder.is_empty() {
                got.push(truncate_bubble(remainder));
            }
            let expected = parse_reply(text);
            assert_eq!(got, expected, "样本 {text} 增量切分应与全量 parse_reply 一致");
        }
    }
}

/// 关键词匹配纯函数：id 升序第一个 enabled 且 text.contains(pattern)；空 pattern 跳过。
/// chat_id 作用域留 v2（本轮规则全作用于全部白名单会话）。
fn match_keyword_rule(
    rules: &[crate::store::KeywordRule],
    text: &str,
) -> Option<crate::store::KeywordRule> {
    rules
        .iter()
        .filter(|r| r.enabled && !r.pattern.trim().is_empty() && text.contains(&r.pattern))
        .min_by_key(|r| r.id)
        .cloned()
}

#[cfg(test)]
mod group_tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::broadcast;
    use axum::{Json, Router};
    use axum::routing::post;
    use crate::api::RestClient;

    pub(crate) fn group_event(msg_id: &str, group_openid: &str, member_openid: &str, content: &str) -> DispatchEvent {
        DispatchEvent::GroupAtMessage(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": msg_id,
                "group_openid": group_openid,
                "author": { "member_openid": member_openid },
                "content": content
            }))
            .unwrap(),
        ))
    }

    #[tokio::test]
    async fn hub_keyword_hit_e2e() {
        // 规则命中 → 回复设定内容、LLM 0 请求、chatlog [keyword]
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-kw-hit-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, images_seen, _sent, llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        state.store.keyword_insert("", "早安", "早上好呀", crate::chat::memory::now_secs());
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "大家早安"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "早上好呀");
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "关键词命中不应走 LLM");
        assert_eq!(images_seen.lock().unwrap().len(), 0);
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[keyword]"), "chatlog 应含 [keyword]: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_keyword_miss_falls_to_llm() {
        // 无命中 → LLM 正常（提取 ≥1）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-kw-miss-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "正常回复",
            None,
            false,
        )
        .await;
        let (state, modules, _images, _sent, llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        state.store.keyword_insert("", "早安", "早上好呀", crate::chat::memory::now_secs());
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "今天天气不错"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert!(!llm_seen.lock().unwrap().is_empty(), "无命中应走 LLM");
        let sends = sent.lock().unwrap();
        assert!(sends.iter().any(|x| x["content"] == "正常回复"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_forbidden_remind_e2e() {
        //违禁词 remind：提醒文案 + violation_log 1 行 remind + LLM 0
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-remind-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, _images, _sent, llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(group_event("m1", "G1", "MEM1", "你就是个垃圾"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let sends = sent.lock().unwrap();
        assert_eq!(sends.len(), 1);
        assert_eq!(sends[0]["content"], "请注意言辞，该内容包含违禁词。");
        assert_eq!(llm_seen.lock().unwrap().len(), 0, "命中违禁词不应走 LLM");
        let (total, items) = state.store.violation_list(10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].action, "remind");
        assert_eq!(items[0].matched, "垃圾");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_forbidden_mute_e2e() {
        // mute + Group：mock restrict_chat_setting 断言 body → 提醒（禁言版）+ action=mute
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-mute-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        // mock restrict 端点（合并进 send mock：用独立 server 再覆盖 rest）
        let mute_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let mute_seen2 = Arc::clone(&mute_seen);
        let mute_app = Router::new().route(
            "/v2/groups/{openid}/restrict_chat_setting",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&mute_seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({}))
                }
            }),
        );
        let mute_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mute_addr = mute_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(mute_listener, mute_app).await.unwrap() });
        let (state, modules, _images, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        // 覆盖 rest 指向 mute mock（messages 也走这里——mute mock 无 messages 路由 → 提醒发送 404 忽略）
        let store2 = Arc::new(crate::store::ConfigRepo::open(dir.join("s2").to_str().unwrap()).unwrap());
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let state = {
            let mut s2 = state;
            let inner = Arc::get_mut(&mut s2).expect("单引用");
            inner.rest = Arc::new(RestClient::with_base(&format!("http://{mute_addr}"), tokens));
            s2
        };
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        state.cfg.write().await.group_punish_mode = "mute".into();
        let _ = store2;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(group_event("m1", "G1", "MEM1", "你就是个垃圾"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        // mute 调用断言
        let mutes = mute_seen.lock().unwrap();
        assert_eq!(mutes.len(), 1, "应调用一次禁言");
        let member = &mutes[0]["members"][0];
        assert_eq!(member["op"], "add");
        assert_eq!(member["member_openid"], "MEM1");
        let expire = chrono::DateTime::parse_from_rfc3339(member["mute_expire_at"].as_str().unwrap()).unwrap();
        assert!(expire > chrono::Local::now());
        // 违规记录 action=mute
        let (total, items) = state.store.violation_list(10, 0);
        assert_eq!(total, 1);
        assert_eq!(items[0].action, "mute");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_forbidden_owner_exempt() {
        // owner 发违禁词 → 无违规记录、无发送、LLM 正常
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-owner-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "主人说什么都对",
            None,
            false,
        )
        .await;
        let (state, modules, _images, _sent, llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "垃圾测试"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.store.violation_list(10, 0).0, 0, "owner 豁免不应记违规");
        assert!(!llm_seen.lock().unwrap().is_empty(), "owner 应走正常 LLM");
        assert!(sent.lock().unwrap().iter().any(|x| x["content"] == "主人说什么都对"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_forbidden_cooldown() {
        // 同 sender 连续两条 → 第二条不重复禁言（mock 计数 1）+ action=remind
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-cool-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let mute_seen = Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let mute_seen2 = Arc::clone(&mute_seen);
        let mute_app = Router::new().route(
            "/v2/groups/{openid}/restrict_chat_setting",
            post(move |Json(body): Json<serde_json::Value>| {
                let seen = Arc::clone(&mute_seen2);
                async move {
                    seen.lock().unwrap().push(body);
                    Json(serde_json::json!({}))
                }
            }),
        );
        let mute_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mute_addr = mute_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(mute_listener, mute_app).await.unwrap() });
        let (state, modules, _images, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let state = {
            let mut s2 = state;
            let inner = Arc::get_mut(&mut s2).expect("单引用");
            inner.rest = Arc::new(RestClient::with_base(&format!("http://{mute_addr}"), tokens));
            s2
        };
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        state.cfg.write().await.group_punish_mode = "mute".into();
        state.cfg.write().await.mute_cooldown_secs = 300;
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(group_event("m1", "G1", "MEM1", "垃圾一"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        let _ = tx.send(group_event("m2", "G1", "MEM1", "垃圾二"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(mute_seen.lock().unwrap().len(), 1, "冷却期内不应第二次禁言");
        let (_, items) = state.store.violation_list(10, 0);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].action, "remind", "第二条应为提醒（冷却）");
        assert_eq!(items[1].action, "mute");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_forbidden_mute_fail_degrade() {
        // mute API 500 → 降级提醒 + action=mute_failed
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-fail-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let fail_app = Router::new().route(
            "/v2/groups/{openid}/restrict_chat_setting",
            post(|| async { (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "no perm") }),
        );
        let fail_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fail_addr = fail_listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(fail_listener, fail_app).await.unwrap() });
        let (state, modules, _images, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        let tokens = Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into()));
        tokens.preset_token_for_test("t").await;
        let state = {
            let mut s2 = state;
            let inner = Arc::get_mut(&mut s2).expect("单引用");
            inner.rest = Arc::new(RestClient::with_base(&format!("http://{fail_addr}"), tokens));
            s2
        };
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        state.cfg.write().await.group_punish_mode = "mute".into();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(group_event("m1", "G1", "MEM1", "垃圾话"));
        tokio::time::sleep(Duration::from_millis(800)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let (_, items) = state.store.violation_list(10, 0);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].action, "mute_failed");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_forbidden_c2c_remind() {
        // c2c + mode=mute → remind 路径（非群聊不可禁言）
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-c2c-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, _images, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        state.cfg.write().await.group_punish_mode = "mute".into();
        state.cfg.write().await.owner_openid = "OWNER".into();
        state.cfg.write().await.allow_private = "O".into();
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "垃圾话"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        let (_, items) = state.store.violation_list(10, 0);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].action, "remind", "c2c 应走提醒");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_moderation_trial() {
        // trial → 0 发送 + chatlog trial 行 [moderation]
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-trial-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "不应出现",
            None,
            false,
        )
        .await;
        let (state, modules, _images, _sent, _llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        state.cfg.write().await.owner_openid = "OWNER".into();
        state.cfg.write().await.allow_private = "O".into();
        state.trial.store(true, std::sync::atomic::Ordering::SeqCst);
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "垃圾话"));
        tokio::time::sleep(Duration::from_millis(600)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(sent.lock().unwrap().len(), 0, "试运行不应发送");
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let log = std::fs::read_to_string(dir.join("chatlog").join(format!("{day}.jsonl"))).unwrap_or_default();
        assert!(log.contains("[moderation]") && log.contains("\"trial\":true"), "chatlog 应有 trial [moderation] 行: {log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn hub_group_admin_off() {
        // enabled=false → 完全旁路：关键词与违禁词均不触发，LLM 正常
        crate::logging::init();
        let dir = std::env::temp_dir().join(format!("yuwo-fb-off-{}", std::process::id()));
        let (llm_base, send_base, _llm_seen, sent) = crate::chat::hub::tests::spawn_llm_and_send_mocks(
            serde_json::json!({"memories":[],"person":[],"mood":{"valence":0.0,"energy":0.5}}),
            "正常回复",
            None,
            false,
        )
        .await;
        let (state, modules, _images, _sent, llm_seen) =
            crate::chat::hub::tests::make_draw_state(dir.clone(), llm_base, send_base, "b64", sent.clone(), _llm_seen).await;
        state.cfg.write().await.group_admin_enabled = false;
        {
            let prev = state.cfg.read().await.clone();
            let mut next = prev.clone();
            next.allow_groups = "G1".into();
            state.apply_config(next, &prev).await;
        }
        state.cfg.write().await.forbidden_words = "垃圾".into();
        state.store.keyword_insert("", "垃圾", "不应触发", crate::chat::memory::now_secs());
        let (tx, rx) = broadcast::channel(8);
        let hub = Hub::new(Arc::clone(&state), Arc::clone(&modules));
        let h = tokio::spawn(async move { hub.run(rx).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _ = tx.send(crate::chat::hub::tests::c2c_event("m1", "垃圾话测试"));
        tokio::time::sleep(Duration::from_millis(1200)).await;
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
        assert_eq!(state.store.violation_list(10, 0).0, 0, "关闭后不应记违规");
        assert!(!llm_seen.lock().unwrap().is_empty(), "关闭后应走 LLM");
        assert!(sent.lock().unwrap().iter().any(|x| x["content"] == "正常回复"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn match_keyword_rule_pure() {
        use crate::store::KeywordRule;
        let mk = |id: i64, pattern: &str, enabled: bool| KeywordRule {
            id,
            chat_id: String::new(),
            pattern: pattern.into(),
            reply: format!("reply-{id}"),
            enabled,
            created_at: 0,
        };
        // 多规则取 id 最小
        let rules = vec![mk(2, "早安", true), mk(1, "大家", true)];
        let hit = match_keyword_rule(&rules, "大家早安");
        assert_eq!(hit.unwrap().id, 1, "应取 id 最小的命中规则");
        // 空 pattern 不命中
        let rules = vec![mk(1, "  ", true)];
        assert!(match_keyword_rule(&rules, "任意").is_none());
        // disabled 不命中
        let rules = vec![mk(1, "早安", false)];
        assert!(match_keyword_rule(&rules, "早安").is_none());
        // 无命中 → None
        let rules = vec![mk(1, "晚安", true)];
        assert!(match_keyword_rule(&rules, "早安").is_none());
    }
}
