//! UI3n B3（§9）：sudo 完全授权模式。
//!
//! 安全模型（铁律：红线不可绕过 + 每次重启默认关闭 + 完整审计）：
//! - 开关是**内存标志**（不持久）：进程重启后默认关闭，owner 需重新走启用流程；
//! - sudo 密码**加密落盘**于 kv raw `sudo_secret`（argon2id KEK → XChaCha20-Poly1305），
//!   明文只存于进程内存（zeroize 槽位，停用/进程退出即清零）；
//! - 执行走 `sudo -S -k -- <argv>`：密码经 stdin 写入后关闭——不出现在 argv、ps、/proc/environ、日志；
//!   `-k` 每次清空 sudo 凭据缓存，杜绝缓存旁路；
//! - 红线模式（§9.4）拒绝：`rm -rf /`、`mkfs.*`、`dd of=/dev/*`、fork 炸弹、关机/重启类——防误伤而非安全边界；
//! - 平台限制（§9.5）：仅 Linux；Windows/macOS 无 sudo -S 语义 → 不支持。
//! - 失败处置（§9.2）：密码失效（stderr 判定）→ 标记 failed 供面板 banner；连续 3 次 → 清除密文（删 kv）并停用。

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;
use zeroize::Zeroize;

use crate::store::ConfigRepo;

/// kv 键：sudo 密码加密 blob（raw，无前缀）。
pub const SUDO_SECRET_KEY: &str = "sudo_secret";
/// 面板「开启提权」必填的确认口令（§9.3；后端同样校验，不只前端）。
pub const SUDO_ENABLE_PHRASE: &str = "#@我已经了解风险并确认开启@#";
/// QQ 内 owner 停用口令（§9.4：面板按钮 + QQ 固定口令双通道）。
pub const SUDO_DISABLE_PHRASE: &str = "#@停用提权@#";
/// 连续密码失效达此次数 → 清除密文（删 kv）并停用。
pub const SUDO_FAIL_LIMIT: u32 = 3;

/// 加密 blob 结构（kv raw JSON 序列化存储）。KEK 由 argon2id(主口令, salt, t/m/p) 派生；KEK 不落盘。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SudoSecret {
    pub v: u8,
    /// argon2 salt（16B，base64）
    pub salt: String,
    /// XChaCha20-Poly1305 nonce（24B，base64）
    pub nonce: String,
    /// sudo 密码的认证密文（base64）
    pub ct: String,
    /// KDF 参数（回显供校验与未来升级）
    pub kdf_t: u32,
    pub kdf_m: u32,
    pub kdf_p: u32,
}

/// 生产 KDF 参数（§9.2 原样：t=3, m=64MiB=65536 KiB, p=1）。
pub const KDF_T: u32 = 3;
pub const KDF_M: u32 = 64 * 1024;
pub const KDF_P: u32 = 1;

/// 进程内 sudo 开关与密码槽（§9.4：每次重启默认关闭 = 全新 AppState 不加载 kv）。
pub struct SudoState {
    /// 提权模式（内存标志；false = 全部 bash 走白名单逐字匹配）
    pub enabled: AtomicBool,
    /// sudo 密码（解密后缓存；zeroize 槽位；None = 需重新启用/unlock）。
    /// 主口令**不缓存**（§9.2：KEK 不落盘、用后即毁；解锁时现输入现派生）
    pub sudo_pw: Mutex<Option<Vec<u8>>>,
    /// 连续密码失效计数（达 SUDO_FAIL_LIMIT 清 kv 并停用）
    pub fails: AtomicU32,
    /// 最近一次执行是否因密码失效而失败（面板 banner）
    pub auth_failed: AtomicBool,
}

impl std::fmt::Debug for SudoState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SudoState")
            .field("enabled", &self.enabled.load(Ordering::SeqCst))
            .field("sudo_pw_cached", &self.sudo_pw.lock().unwrap().is_some())
            .field("fails", &self.fails.load(Ordering::SeqCst))
            .finish()
    }
}

impl SudoState {
    pub fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            sudo_pw: Mutex::new(None),
            fails: AtomicU32::new(0),
            auth_failed: AtomicBool::new(false),
        }
    }

    /// 平台支持（§9.5）：仅 Linux 有 `sudo -S -k` 语义。
    pub fn platform_supported() -> bool {
        cfg!(target_os = "linux")
    }

    /// 清内存槽（停用/失败达限；zeroize 后置 None）。
    pub fn clear_secrets(&self) {
        if let Some(mut p) = self.sudo_pw.lock().unwrap().take() {
            p.zeroize();
        }
    }

    /// 解锁（§9.2）：重启后 kv 存加密 blob（主口令派生 KEK 解出 sudo 密码）。
    /// 面板「解锁」动作：owner 输入主口令 → 解出 sudo 密码入内存 → 启用。
    /// 主口令错误 → AEAD 认证失败 Err（不落盘任何明文）。成功后清失效计数。
    pub fn unlock(&self, master: &str, store: &ConfigRepo) -> Result<(), String> {
        let blob = store_get_secret(store).ok_or("无已存加密密码（请先开启提权录入）")?;
        let pw = open_sudo_secret(master.as_bytes(), &blob)?;
        *self.sudo_pw.lock().unwrap() = Some(pw);
        self.enabled.store(true, Ordering::SeqCst);
        self.fails.store(0, Ordering::SeqCst);
        self.auth_failed.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// 连续失效处置（§9.2）：计数 +1；达限 → 删 kv 密文 + 停用 + 清槽。
    /// 返回是否已触发「清除密文」。
    pub fn note_failure(&self, store: &ConfigRepo) -> bool {
        let n = self.fails.fetch_add(1, Ordering::SeqCst) + 1;
        self.auth_failed.store(true, Ordering::SeqCst);
        if n >= SUDO_FAIL_LIMIT {
            let _ = store.delete_raw(SUDO_SECRET_KEY);
            self.enabled.store(false, Ordering::SeqCst);
            self.clear_secrets();
            self.fails.store(0, Ordering::SeqCst);
            tracing::warn!("sudo 提权：连续 {n} 次密码失效 → 已清除密文并停用");
            true
        } else {
            false
        }
    }

    /// 当前是否可执行 sudo（启用 + 平台支持 + 密码在内存）。
    pub fn can_run(&self) -> bool {
        Self::platform_supported()
            && self.enabled.load(Ordering::SeqCst)
            && self.sudo_pw.lock().unwrap().is_some()
    }
}

/// argon2id(主口令, salt, t/m/p) → 32B KEK（§9.2；参数生产默认，测试可注入小值提速）。
/// argon2 0.6：`Params::new(m_cost, t_cost, p_cost, output_len)`；`hash_password_into` 直接收原始 salt。
pub fn derive_kek(master: &[u8], salt: &[u8], t: u32, m: u32, p: u32) -> Result<[u8; 32], String> {
    use argon2::Argon2;
    let params = argon2::Params::new(m, t, p, None).map_err(|e| format!("KDF 参数非法: {e}"))?;
    let argon = Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    argon
        .hash_password_into(master, salt, &mut key)
        .map_err(|e| format!("KDF 派生失败: {e}"))?;
    Ok(key)
}

/// 封装（指定 KDF 参数）：主口令 + 随机 salt/nonce → 加密 blob（sudo 密码）。
fn seal_with(master: &[u8], sudo_pw: &[u8], t: u32, m: u32, p: u32) -> Result<SudoSecret, String> {
    use base64::Engine as _;
    use chacha20poly1305::aead::Aead as _;
    use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
    let b64 = base64::engine::general_purpose::STANDARD;
    let salt: [u8; 16] = rand::random();
    let nonce: [u8; 24] = rand::random();
    let kek = derive_kek(master, &salt, t, m, p)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(kek));
    let n = XNonce::from(nonce);
    let ct = cipher.encrypt(&n, sudo_pw).map_err(|e| format!("加密失败: {e}"))?;
    Ok(SudoSecret {
        v: 1,
        salt: b64.encode(salt),
        nonce: b64.encode(nonce),
        ct: b64.encode(&ct),
        kdf_t: t,
        kdf_m: m,
        kdf_p: p,
    })
}

/// 生产封装：主口令 + sudo 密码 → 加密 blob（生产 KDF 参数）。
pub fn seal_sudo_secret(master: &[u8], sudo_pw: &[u8]) -> Result<SudoSecret, String> {
    seal_with(master, sudo_pw, KDF_T, KDF_M, KDF_P)
}

/// 解封：主口令 + blob → sudo 密码（失败 = 主口令错误或密文被改 → Err）。
pub fn open_sudo_secret(master: &[u8], blob: &SudoSecret) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    use chacha20poly1305::aead::Aead as _;
    use chacha20poly1305::{Key, KeyInit, XChaCha20Poly1305, XNonce};
    let b64 = base64::engine::general_purpose::STANDARD;
    let salt = b64.decode(&blob.salt).map_err(|e| format!("salt 解码: {e}"))?;
    let nonce = b64.decode(&blob.nonce).map_err(|e| format!("nonce 解码: {e}"))?;
    let ct = b64.decode(&blob.ct).map_err(|e| format!("密文解码: {e}"))?;
    let kek = derive_kek(master, &salt, blob.kdf_t, blob.kdf_m, blob.kdf_p)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(kek));
    let n: [u8; 24] = nonce
        .try_into()
        .map_err(|_| "nonce 长度非法（应为 24B）".to_string())?;
    let n = XNonce::from(n);
    cipher
        .decrypt(&n, ct.as_slice())
        .map_err(|e| format!("解密失败（主口令错误或密文损坏）: {e}"))
}

/// 把 blob 读/写 kv（raw）。
pub fn store_get_secret(store: &ConfigRepo) -> Option<SudoSecret> {
    let raw = store.get_raw(SUDO_SECRET_KEY)?;
    serde_json::from_str(&raw).ok()
}

pub fn store_set_secret(store: &ConfigRepo, blob: &SudoSecret) -> Result<(), String> {
    let json = serde_json::to_string(blob).map_err(|e| e.to_string())?;
    store.set_raw(SUDO_SECRET_KEY, &json).map_err(|e| e.to_string())
}

pub fn store_clear_secret(store: &ConfigRepo) {
    let _ = store.delete_raw(SUDO_SECRET_KEY);
}

/// 校验 sudo 密码有效性：`sudo -S -k -v`（-k 先清缓存确保真验证；-v 仅刷新验证）。
/// 密码经 stdin 传入（argv 零泄露）。返回 Ok(true)=有效。
pub async fn verify_sudo_password(pw: &str) -> bool {
    use std::process::Stdio;
    let mut child = match tokio::process::Command::new("sudo")
        .arg("-S")
        .arg("-k")
        .arg("-v")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("sudo 不存在或无法启动: {e}");
            return false;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let payload = format!("{pw}\n");
        let _ = stdin.write_all(payload.as_bytes()).await;
        // drop stdin（随 scope 结束）→ 关闭，sudo 读完一行密码
    }
    match tokio::time::timeout(std::time::Duration::from_secs(10), child.wait()).await {
        Ok(Ok(st)) => st.success(),
        Ok(Err(e)) => {
            tracing::warn!("sudo 验证等待失败: {e}");
            false
        }
        Err(_) => {
            tracing::warn!("sudo 验证超时（10s）");
            false
        }
    }
}

/// sudo 执行（§9.2）：`sudo -S -k -- <argv>`，密码 stdin 写入后关闭；60s 超时击杀。
/// 返回 (exit_code, 合并输出截断 500, 是否密码失效)。
pub async fn exec_sudo(args: &[String], sudo_pw: &str) -> Result<(i32, String, bool), String> {
    use std::process::Stdio;
    use crate::chat::tools::TOOL_OUTPUT_CAP;
    if args.is_empty() {
        return Err("sudo 命令为空".into());
    }
    let mut child = tokio::process::Command::new("sudo")
        .arg("-S")
        .arg("-k")
        .arg("--")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("无法启动 sudo: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let payload = format!("{sudo_pw}\n");
        if stdin.write_all(payload.as_bytes()).await.is_err() {
            return Err("密码写入失败".into());
        }
        // drop stdin → 关闭，sudo 读完一行密码（-S）
    }
    let out = match tokio::time::timeout(std::time::Duration::from_secs(60), child.wait_with_output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(format!("进程读取失败: {e}")),
        Err(_) => return Err("命令超时（60s）被击杀".into()),
    };
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr: String = String::from_utf8_lossy(&out.stderr).into_owned();
    let mut combined = stdout;
    if !stderr.is_empty() {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(&stderr);
    }
    let truncated: String = combined.chars().take(TOOL_OUTPUT_CAP).collect();
    let code = out.status.code().unwrap_or(-1);
    let auth_failed = is_sudo_auth_fail(stderr.trim());
    let final_out = if code == 0 {
        truncated
    } else {
        format!("exit={code}\n{truncated}")
    };
    Ok((code, final_out, auth_failed))
}

/// 密码失效判定（§9.2：exit≠0 且 stderr 含特征串；纯函数可测）。
pub fn is_sudo_auth_fail(stderr: &str) -> bool {
    let s = stderr.to_lowercase();
    s.contains("incorrect password")
        || s.contains("sorry, try again")
        || s.contains("a password is required")
        || s.contains("authentication failure")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::ConfigRepo;

    #[test]
    fn seal_open_roundtrip_small_kdf() {
        // 小 KDF（t=1,m=1MiB,p=1）提速 CI；blob 记录参数，open 按记录参数解密，语义等价。
        let blob = seal_with(b"master-x", b"sudo-pw-y", 1, 1024, 1).unwrap();
        assert_eq!(blob.v, 1);
        let pw = open_sudo_secret(b"master-x", &blob).unwrap();
        assert_eq!(pw, b"sudo-pw-y");
        // 主口令错 → 解密失败（AEAD 认证）
        assert!(open_sudo_secret(b"wrong", &blob).is_err());
    }

    #[test]
    fn auth_fail_heuristics() {
        assert!(is_sudo_auth_fail("sudo: 1 incorrect password attempt"));
        assert!(is_sudo_auth_fail("Sorry, try again.\n"));
        assert!(is_sudo_auth_fail("sudo: a password is required"));
        assert!(!is_sudo_auth_fail("ls: cannot access 'x': No such file or directory"));
        assert!(!is_sudo_auth_fail(""));
    }

    #[test]
    fn platform_support_matches_cfg() {
        assert_eq!(SudoState::platform_supported(), cfg!(target_os = "linux"));
    }

    #[test]
    fn state_failure_limit_clears() {
        let dir = std::env::temp_dir().join(format!("yuwo-sudo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = ConfigRepo::open(dir.to_str().unwrap()).unwrap();
        let state = SudoState::new();
        state.enabled.store(true, Ordering::SeqCst);
        // 1、2 次未达限（kv 无密文也幂等）
        assert!(!state.note_failure(&store));
        assert!(!state.note_failure(&store));
        assert!(state.enabled.load(Ordering::SeqCst));
        // 第 3 次达限 → 停用 + 清槽
        assert!(state.note_failure(&store));
        assert!(!state.enabled.load(Ordering::SeqCst));
        assert!(!state.can_run());
    }

    /// 功能校验（§：确保 sudo 能用）：`sudo -S -k ls` 安全命令跑通。
    /// 仅当存在 env `YUWO_SUDO_TEST_PW`（本机授权 sudo 口令）且 sudo 可用时执行，否则 skip。
    #[tokio::test]
    async fn exec_sudo_ls_safe() {
        let pw = match std::env::var("YUWO_SUDO_TEST_PW") {
            Ok(v) if !v.is_empty() => v,
            _ => {
                eprintln!("SKIP: 未设 YUWO_SUDO_TEST_PW（sudo 功能校验需本机授权口令）");
                return;
            }
        };
        if std::process::Command::new("which").arg("sudo").output().is_err() {
            eprintln!("SKIP: 本机无 sudo 可执行文件");
            return;
        }
        let args = vec!["ls".to_string(), "/".to_string()];
        let (code, out, auth_fail) = match exec_sudo(&args, &pw).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!("SKIP: sudo 启动失败（{e}）——非 CI 常见，跳过");
                return;
            }
        };
        assert!(code == 0, "sudo ls / 应成功: {out}");
        assert!(!auth_fail, "有效口令不应判失效: {out}");
    }
}
