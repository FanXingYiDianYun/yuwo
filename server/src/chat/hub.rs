//! 管线编排：gateway 事件 → 权限闸 → 会话 → LLM → 拆条 → 被动回复 → chatlog。

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, Semaphore};
use crate::api::message::{send_c2c, send_group, SendMessageBody};
use crate::chat::access::Decision;
use crate::chat::llm::{ChatTurn, LlmError};
use crate::chat::reply::parse_reply;
use crate::policies::compose_system;
use crate::chat::session::{ChatId, ChatMessage, Role};
use crate::gateway::events::DispatchEvent;
use crate::modules::ModuleRegistry;
use crate::state::{AccessLogEntry, AppState};

/// 全局 LLM 并发上限。
const LLM_CONCURRENCY: usize = 4;

pub struct Hub {
    state: Arc<AppState>,
    modules: Arc<ModuleRegistry>,
    llm_permits: Arc<Semaphore>,
}

impl Hub {
    pub fn new(state: Arc<AppState>, modules: Arc<ModuleRegistry>) -> Self {
        Self { state, modules, llm_permits: Arc::new(Semaphore::new(LLM_CONCURRENCY)) }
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
        if text.trim().is_empty() {
            return;
        }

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

        // 1.5) 总开关：关闭时跳过（不 chatlog、不记历史；访问日志已记，绑定流程可用）
        if !self.state.master_enabled() {
            tracing::debug!("总开关关闭，跳过");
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

        // 6.5) 命令短路：命中则直接发送回复（不走 LLM），入史 + chatlog。
        // 试运行：不真实发送，仅记录。
        if let Some(reply) = self.modules.handle_command(&ctx).await {
            if self.state.trial_enabled() {
                tracing::info!("[试运行] 拦截命令回复 1 条");
            } else {
                let _ = self.send_reply(&chat, &[reply]).await;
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
        let _permit = self.llm_permits.acquire().await;

        // 7) 组装 messages：system（人格卡+行为边界，文件即真相每事件现读）+ 最近 12 条
        let persona = self.state.policies.read_persona();
        let boundary = self.state.policies.read_boundary();
        let recent = session.recent(12).await;
        let mut messages: Vec<ChatTurn> = vec![ChatTurn { role: "system", content: compose_system(&persona, &boundary) }];
        for m in recent {
            messages.push(ChatTurn {
                role: match m.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                },
                content: m.content,
            });
        }

        // 11) pre_llm 注入（模块）：非空时作为第二条 system
        let injects = self.modules.collect_injections(&ctx).await;
        if !injects.is_empty() {
            messages.push(ChatTurn { role: "system", content: injects.join("\n\n") });
        }

        // 12) LLM 调用
        let reply_text = match llm.complete(&messages).await {
            Ok(t) => t,
            Err(e) => {
                match &e {
                    LlmError::NotConfigured => tracing::warn!("LLM 未配置，不回复"),
                    other => tracing::warn!("LLM 调用失败: {other}"),
                }
                return; // user 消息已留 history，允许连续两条 user
            }
        };

        // 8.5) 出站清洗（泄漏防护 + 自定义规则），先于拆条一次性执行
        let cfg_view = self.state.cfg.read().await.clone();
        let secrets = [cfg_view.app_secret.as_str(), cfg_view.llm_api_key.as_str()];
        let cleaned = self.state.policies.read_cleaning().apply(&reply_text, &secrets);

        // 9) 拆条 → 逐条被动回复（试运行：只记录不发送；发送统一走 send_reply）
        let bubbles = parse_reply(&cleaned);
        let reply_full = cleaned.clone();
        let trial = self.state.trial_enabled();
        if trial {
            tracing::info!("[试运行] 拦截 {} 条气泡", bubbles.len());
        }
        let sent_count = if trial { 0 } else { self.send_reply(&chat, &bubbles).await };

        // 16) 试运行或发送成功：记 assistant 历史；chatlog 标记 trial
        if trial || sent_count > 0 {
            session.push_history(ChatMessage { role: Role::Assistant, content: reply_full.clone() }).await;
            self.state.chatlog.record_trial(&chat.to_string(), "yuwo", "assistant", &reply_full, trial).await;
        }
    }

    /// 发送拆条气泡（LLM 路径与命令路径共用）：循环 acquire 窗口→发送→200ms→失败 break。
    /// 返回成功条数；messages_sent 在此计数。trial 判断由调用方负责。
    async fn send_reply(&self, chat: &ChatId, bubbles: &[String]) -> usize {
        let mut sent = 0;
        for (i, bubble) in bubbles.iter().enumerate() {
            let Some((window_msg_id, seq)) = self.state.windows.acquire(chat).await else {
                tracing::warn!("被动回复窗口耗尽/过期，停止余下气泡（{} 条未发）", bubbles.len() - i);
                break;
            };
            let body = SendMessageBody::text(bubble, Some(&window_msg_id), Some(seq));
            let r = match chat {
                ChatId::Group(gid) => send_group(&self.state.rest, gid, &body).await,
                ChatId::C2c(uid) => send_c2c(&self.state.rest, uid, &body).await,
            };
            if let Err(e) = r {
                tracing::warn!("发送失败（{chat} seq={seq}），终止余下气泡: {e}");
                break;
            }
            sent += 1;
            self.state.stats.set(|s| s.messages_sent += 1);
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        sent
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use axum::{Json, Router};
    use crate::api::RestClient;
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
        };
        let modules = ModuleRegistry::new(
            {
                let dir2 = std::env::temp_dir().join(format!("yuwo-hub-mods-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
                std::fs::create_dir_all(&dir2).unwrap();
                Arc::new(crate::store::ConfigRepo::open(dir2.to_str().unwrap()).unwrap())
            },
            std::env::temp_dir().join("yuwo-hub-modules-dir"),
        );
        let state = Arc::new(AppState::new(
            cfg,
            StatsHandle::new(),
            Arc::new(SessionManager::new()),
            Arc::new(WindowStore::new()),
            Arc::new(ChatlogWriter::new(&dir)),
            Arc::new(RestClient::new(Arc::new(crate::gateway::token::AccessTokenManager::new("a".into(), "b".into())))),
            store,
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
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
            llm_api_key: "k".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: true, // 试运行开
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
            store,
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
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
            llm_api_key: "k".into(),
            llm_model: "m".into(),
            owner_openid: "O".into(),
            allow_groups: String::new(),
            allow_private: String::new(),
            master_enabled: true,
            trial_mode: false, // 试运行关：真实走发送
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
            store,
            Arc::new(crate::policies::PolicyStore::new(&dir)),
            Arc::clone(&modules),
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
        assert!(sends.len() >= 1, "应至少发送 1 条气泡");
        assert_eq!(sends[0]["content"], "呱呱来啦", "发送内容应为清洗后文本");
        assert_eq!(sends[0]["msg_seq"], 1);
        assert_eq!(sends[0]["msg_id"], "m1");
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
}
