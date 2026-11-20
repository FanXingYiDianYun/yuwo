//! 子进程插件：spawn / 握手 / stdout 读任务 / stderr 转发 / on_message / pre_llm / kill。

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, Mutex};

use super::{MsgCtx, ModuleManifest};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);

/// 插件清单（module.json）。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct PluginManifestFile {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub entry: String,
    #[serde(default)]
    pub enabled_by_default: bool,
}

/// 读取并校验目录下 module.json；id 必须与目录名一致。
pub fn read_manifest(dir: &Path) -> Result<ModuleManifest, String> {
    let file = dir.join("module.json");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("读 module.json 失败: {e}"))?;
    let m: PluginManifestFile =
        serde_json::from_str(&text).map_err(|e| format!("module.json 解析失败: {e}"))?;
    let dir_name = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if m.id != dir_name {
        return Err(format!("module.json id「{}」与目录名「{dir_name}」不一致", m.id));
    }
    if m.entry.trim().is_empty() {
        return Err("entry 不能为空".into());
    }
    Ok(ModuleManifest {
        id: m.id,
        name: m.name,
        version: m.version,
        description: m.description,
        kind: super::ModuleKind::Plugin,
        enabled_by_default: m.enabled_by_default,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    Handshaking,
    Running,
    Exited,
    Error(String),
}

/// 插件进程句柄。
pub struct PluginProcess {
    pub child: tokio::process::Child,
    pub stdin: tokio::process::ChildStdin,
    pub state: PluginState,
    pub next_id: AtomicU64,
    pub pending: Mutex<HashMap<u64, oneshot::Sender<serde_json::Value>>>,
}

impl PluginProcess {
    /// spawn 失败占位：无进程，仅记录错误（面板 error_msg 用）。
    pub fn error_placeholder(msg: &str) -> Self {
        Self {
            child: tokio::process::Command::new("true")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("true 命令必然可 spawn"),
            stdin: tokio::process::Command::new("true")
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("true 命令必然可 spawn")
                .stdin
                .take()
                .expect("piped stdin"),
            state: PluginState::Error(msg.to_string()),
            next_id: AtomicU64::new(0),
            pending: Mutex::new(HashMap::new()),
        }
    }

    /// kill：子进程终止 + stdin 关闭 + pending 全部回递错误。
    /// 状态保护：当前已是 Error（spawn 失败占位/握手失败）时不覆写为 Exited。
    pub async fn kill(&mut self) {
        let _ = self.child.kill().await;
        // stdin 随 self 释放关闭
        let mut pending = self.pending.lock().await;
        for (_, tx) in pending.drain() {
            let _ = tx.send(serde_json::json!({ "error": "plugin killed" }));
        }
        if !matches!(self.state, PluginState::Error(_)) {
            self.state = PluginState::Exited;
        }
    }

}

/// spawn 插件并完成 3s 握手。失败时子进程已被 kill。
pub async fn spawn(id: &str, dir: &Path) -> Result<Arc<Mutex<PluginProcess>>, String> {
    // entry 为相对插件目录的路径。current_dir + 相对 entry 在 std 的 exec 语义下
    // 会按"调用方 cwd"解析导致 ENOENT（实测），因此这里先把 dir/entry 规范化为绝对路径。
    // F-G1：entry canonicalize 后必须仍在插件目录内（防绝对路径/../../ 上跳穿越）。
    let manifest_file: PluginManifestFile = serde_json::from_str(
        &std::fs::read_to_string(dir.join("module.json")).map_err(|e| format!("读 module.json 失败: {e}"))?,
    )
    .map_err(|e| format!("module.json 解析失败: {e}"))?;
    let abs_dir = std::fs::canonicalize(dir).map_err(|e| format!("插件目录不可用: {e}"))?;
    let entry_path = abs_dir.join(&manifest_file.entry);
    let entry_canon = entry_path
        .canonicalize()
        .map_err(|e| format!("entry 不可用: {e}"))?;
    if !entry_canon.starts_with(&abs_dir) {
        return Err("entry 越界插件目录".into());
    }

    let mut child = tokio::process::Command::new(&entry_canon)
        .current_dir(&abs_dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn 失败: {e}"))?;
    let stdin = child.stdin.take().ok_or("stdin 不可用")?;
    let stdout = child.stdout.take().ok_or("stdout 不可用")?;
    let stderr = child.stderr.take().ok_or("stderr 不可用")?;

    let proc = Arc::new(Mutex::new(PluginProcess {
        child,
        stdin,
        state: PluginState::Handshaking,
        next_id: AtomicU64::new(2),
        pending: Mutex::new(HashMap::new()),
    }));

    // stderr 转发
    let id_for_err = id.to_string();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::info!("[plugin:{id_for_err}] {line}");
        }
    });

    // stdout 读任务：解析失败 warn 丢弃；带 id 且 pending → 回递；流结束 → Exited
    let pending_ref = Arc::clone(&proc);
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        loop {
            let line = match lines.next_line().await {
                Ok(Some(l)) => l,
                _ => break,
            };
            let v: serde_json::Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("插件 stdout 解析失败（丢弃）: {e}; raw={}", truncate(&line, 200));
                    continue;
                }
            };
            let Some(resp_id) = v.get("id").and_then(|x| x.as_u64()) else { continue };
            let tx = pending_ref.lock().await.pending.lock().await.remove(&resp_id);
            if let Some(tx) = tx {
                let _ = tx.send(v);
            }
        }
        let mut p = pending_ref.lock().await;
        if !matches!(p.state, PluginState::Error(_)) {
            p.state = PluginState::Exited;
        }
        let mut pending = p.pending.lock().await;
        for (_, tx) in pending.drain() {
            let _ = tx.send(serde_json::json!({ "error": "plugin exited" }));
        }
    });

    // 握手（3s 超时）
    let req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": { "protocol_version": 1 }
    });
    let (tx, rx) = oneshot::channel();
    proc.lock().await.pending.lock().await.insert(1, tx);
    write_line(&proc, &req).await?;
    match tokio::time::timeout(HANDSHAKE_TIMEOUT, rx).await {
        Ok(Ok(v)) if v.get("ok").and_then(|x| x.as_bool()).unwrap_or(false) => {
            proc.lock().await.state = PluginState::Running;
            Ok(proc) // Arc<Mutex<PluginProcess>>
        }
        Ok(_) => {
            proc.lock().await.kill().await;
            let msg = "握手响应不合法".to_string();
            proc.lock().await.state = PluginState::Error(msg.clone());
            Err(msg)
        }
        Err(_) => {
            proc.lock().await.kill().await;
            let msg = "握手超时".to_string();
            proc.lock().await.state = PluginState::Error(msg.clone());
            Err(msg)
        }
    }
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

async fn write_line(proc: &Arc<Mutex<PluginProcess>>, v: &serde_json::Value) -> Result<(), String> {
    let mut p = proc.lock().await;
    if let PluginState::Exited = p.state {
        return Err("插件已退出".into());
    }
    p.stdin
        .write_all(format!("{v}\n").as_bytes())
        .await
        .map_err(|e| format!("写 stdin 失败: {e}"))?;
    p.stdin.flush().await.map_err(|e| format!("flush 失败: {e}"))?;
    Ok(())
}

/// F-G4：超时后清空 pending（防泄漏；oneshot 已被调用方丢弃，响应到达时找不到即忽略）。
pub async fn cancel_pending(proc: &Arc<Mutex<PluginProcess>>) {
    proc.lock().await.pending.lock().await.clear();
}

/// on_message 通知（无 id；写失败 → state=Exited）。
pub async fn notify_on_message(proc: &Arc<Mutex<PluginProcess>>, ctx: &MsgCtx) -> Result<(), String> {
    let req = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "on_message",
        "params": { "chat_id": ctx.chat_id, "sender": ctx.sender, "text": ctx.text }
    });
    let mut p = proc.lock().await;
    if let PluginState::Exited = p.state {
        return Err("插件已退出".into());
    }
    let r = p
        .stdin
        .write_all(format!("{req}\n").as_bytes())
        .await;
    if let Err(e) = r {
        p.state = PluginState::Exited;
        return Err(format!("写 stdin 失败: {e}"));
    }
    p.stdin.flush().await.map_err(|e| {
        p.state = PluginState::Exited;
        format!("写 stdin 失败: {e}")
    })
}

/// pre_llm 请求：返回 result.inject（必须 string）；调用方施加 3s 超时。
pub async fn request_pre_llm(proc: &Arc<Mutex<PluginProcess>>, ctx: &MsgCtx) -> Option<String> {
    let id = {
        let p = proc.lock().await;
        p.next_id.fetch_add(1, Ordering::SeqCst)
    };
    let req = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "pre_llm",
        "params": { "chat_id": ctx.chat_id, "sender": ctx.sender, "text": ctx.text }
    });
    let (tx, rx) = oneshot::channel();
    {
        let p = proc.lock().await;
        if let PluginState::Exited = p.state {
            return None;
        }
        p.pending.lock().await.insert(id, tx);
    }
    if let Err(e) = write_line(proc, &req).await {
        tracing::warn!("pre_llm 写失败: {e}");
        proc.lock().await.pending.lock().await.remove(&id);
        return None;
    }
    match rx.await {
        Ok(v) => v["result"]["inject"].as_str().map(|s| s.to_string()),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn spawn_rejects_absolute_entry_traversal() {
        // F-G1：entry 为绝对路径（/bin/true）→ 拒绝（不允许越出插件目录）
        let dir = std::env::temp_dir().join(format!("yuwo-trav-abs-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("module.json"),
            serde_json::json!({ "id": "t", "name": "t", "version": "0.1.0", "entry": "/bin/true" }).to_string(),
        )
        .unwrap();
        let r = spawn("t", &dir).await;
        let err = match r {
            Err(e) => e,
            Ok(_) => panic!("绝对路径 entry 应被拒"),
        };
        assert!(err.contains("越界") || err.contains("不可用"), "实际错误: {err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn spawn_rejects_relative_upward_traversal() {
        // F-G1：entry 相对上跳（../../）→ canonicalize 后不在插件目录内 → 拒绝
        let dir = std::env::temp_dir().join(format!("yuwo-trav-rel-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("module.json"),
            serde_json::json!({ "id": "t", "name": "t", "version": "0.1.0", "entry": "../../echo_plugin" }).to_string(),
        )
        .unwrap();
        let r = spawn("t", &dir).await;
        assert!(r.is_err(), "上跳 entry 应被拒");
        std::fs::remove_dir_all(&dir).ok();
    }
}
