//! Y 轮：工具总线——bash 安全壳（白名单逐字匹配 + 危险模式黑名单）与 Order 应用工具的
//! 标记解析 / 执行 / 系统段组装。
//!
//! 安全模型（铁律 14）：
//! - 白名单条目与请求命令**逐字相等**才放行（结构防线：注入在结构上不可能）；
//! - deny 黑名单（shell 元字符 + 特权命令名）在保存时与执行时**双重校验**（单一来源 = 本模块 deny_check）；
//! - 执行永不经 shell（tokio::process::Command 预分词 args）、永不继承 stdin；
//! - 试运行模式一律不执行（机器副作用与计费双防护）。

use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;
use tokio::process::Command;

/// 输出截断上限（字符，中文友好）。
pub const TOOL_OUTPUT_CAP: usize = 500;
/// bash 执行超时（秒）。
pub const BASH_TIMEOUT_SECS: u64 = 10;
/// 白名单条目 token 上限。
pub const BASH_MAX_TOKENS: usize = 8;

/// 结构防线元字符集（任一出现 → 拒）。
const METACHARS: &[char] = &[
    ';', '|', '&', '>', '<', '`', '(', ')', '\n', '"', '\'',
];

/// 特权命令名集合（任一 token 恰等于 → 拒）。
const PRIVILEGED: &[&str] = &[
    "sudo", "su", "rm", "dd", "mkfs", "shutdown", "reboot", "halt", "poweroff",
    "chmod", "chown", "kill", "pkill", "mount", "umount", "useradd", "passwd",
];

/// 危险模式黑名单校验（保存与执行共用单一来源）。
/// 通过 → Ok(())；否则 Err(原因)。纯函数。
pub fn deny_check(raw: &str) -> Result<(), String> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() {
        return Err("空命令".into());
    }
    if tokens.len() > BASH_MAX_TOKENS {
        return Err(format!("命令超过 {BASH_MAX_TOKENS} 个 token"));
    }
    // 任一 token 含引号 → 拒（元字符集已含引号，此处显式双保险）
    for tok in &tokens {
        if tok.contains('"') || tok.contains('\'') {
            return Err(format!("禁止引号: {tok}"));
        }
        // 特权命令名（任一 token 恰好等于）
        if PRIVILEGED.iter().any(|p| *tok == *p || tok.split_whitespace().any(|w| w == *p)) {
            return Err(format!("禁止特权命令: {tok}"));
        }
    }
    // 元字符逐字符
    for c in raw.chars() {
        if METACHARS.contains(&c) {
            return Err(format!("含禁止的 shell 元字符 {c:?}"));
        }
        if c.is_whitespace() && c != ' ' {
            return Err(format!("含非法空白 {c:?}"));
        }
    }
    Ok(())
}

/// 工具产生的待发送媒体（文字气泡全部发送之后逐个 upload+send；与表情标记同型）。
#[derive(Debug, Clone)]
pub struct PendingMedia {
    /// QQ 媒体类型（1=图片，3=语音/音频）。
    pub file_type: u8,
    pub bytes: Vec<u8>,
    pub filename: String,
}

/// 执行 bash 命令（永不经 shell；预分词 args；10s 超时击杀；合并 stdout+stderr 截断 500 字符）。
/// 返回 (exit_code, output)；非 0 exit 的 output 前缀 "exit={code}"。
pub async fn exec_bash(tokens_str: &str) -> Result<(i32, String), String> {
    // 双保险：执行前再跑一次 deny_check
    deny_check(tokens_str)?;
    let tokens: Vec<String> = tokens_str
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    let (bin, args) = (tokens[0].clone(), tokens[1..].to_vec());

    let mut cmd = Command::new(&bin);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = cmd
        .spawn()
        .map_err(|e| format!("无法启动 {bin}: {e}"))?;

    let fut = child.wait_with_output();
    let out = match tokio::time::timeout(Duration::from_secs(BASH_TIMEOUT_SECS), fut).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(format!("进程读取失败: {e}")),
        Err(_) => {
            // 超时：drop fut 触发 kill_on_drop → 子进程被击杀
            return Err(format!("命令超时（{BASH_TIMEOUT_SECS}s）被击杀"));
        }
    };

    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let mut combined = stdout;
    if !stderr.is_empty() {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(&stderr);
    }
    let truncated: String = combined.chars().take(TOOL_OUTPUT_CAP).collect();
    let code = out.status.code().unwrap_or(-1);
    let final_out = if code == 0 {
        truncated
    } else {
        format!("exit={code}\n{truncated}")
    };
    Ok((code, final_out))
}

/// 工具请求（phase1 解析出的首个标记）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolRequest {
    /// 白名单内 bash 命令（原始命令字符串，执行前再分词 + 逐字匹配）。
    Bash(String),
    /// 生图描述。
    Draw(String),
    /// 翻唱主题。
    Sing(String),
    /// 随机表情包（无参）。
    Meme,
}

/// 标记正则：[[bash:cmd]] / [[tool:draw:desc]] / [[tool:sing:theme]] / [[tool:meme]]。
/// 内容 1..=200 字符。取**第一个**匹配。用于**执行触发**（严格：仅标准形态放行）。
fn tool_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"\[\[(bash|tool):([^\]]{1,200})\]\]").unwrap()
    })
}

/// 出站防泄漏剥离正则（**宽**）：命中任何「含工具关键词 meme/draw/sing/bash/tool（大小写不敏感）
/// 的 [[…]] 双括号标记」——既覆盖标准形态 [[tool:meme]]/[[bash:…]，也兜住 LLM 幻觉变体
/// （如 owner 冒烟发现的 [[meme已发]]）。仅英文工具关键词触发，故合法的中文表情目录
/// [[表情:N]] 与语气标记 [[语气:…]] 不含这些 ASCII 关键词、绝不会被误剥。
fn strip_re() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\[\[[^\]]*(?:meme|draw|sing|bash|tool)[^\]]*\]\]").unwrap()
    })
}

/// 剥离全文所有工具标记（phase2 与关闭路径防泄漏用；含幻觉变体，双保险见 strip_re 注释）。
pub fn strip_all_tool_markers(text: &str) -> String {
    strip_re().replace_all(text, "").to_string()
}

/// UI-1 轮：调试对话台工具标记**展示**用（仅报告命中种类，不执行——同源 extract_tool_marker 包装）。
/// 返回首个工具标记短名（"bash"/"draw"/"sing"/"meme"）；无标记或畸形 → None。
pub fn extract_tool_display(text: &str) -> Option<String> {
    let name = match extract_tool_marker(text)? {
        ToolRequest::Bash(_) => "bash",
        ToolRequest::Draw(_) => "draw",
        ToolRequest::Sing(_) => "sing",
        ToolRequest::Meme => "meme",
    };
    Some(name.to_string())
}

/// 解析 LLM 回复中的**第一个**工具标记。无标记或畸形 → None。
/// 说明：[[tool:meme]] 无参形态由正则 `[^\]]{1,200}` 捕获 "meme"（tool: 后紧跟 meme）。
pub fn extract_tool_marker(text: &str) -> Option<ToolRequest> {
    let caps = tool_re().captures(text)?;
    let kind = &caps[1];
    let rest = caps[2].trim();
    if kind == "bash" {
        return Some(ToolRequest::Bash(rest.to_string()));
    }
    if kind != "tool" {
        return None;
    }
    // rest 形如 "draw:desc" / "sing:theme" / "meme"
    if rest == "meme" {
        return Some(ToolRequest::Meme);
    }
    if let Some(desc) = rest.strip_prefix("draw:") {
        return Some(ToolRequest::Draw(desc.trim().to_string()));
    }
    if let Some(theme) = rest.strip_prefix("sing:") {
        return Some(ToolRequest::Sing(theme.trim().to_string()));
    }
    None // 未知 tool:xxx → 不识别（由调用方剥理）
}

/// 按 eligibility 组装 system 工具说明段（关闭时零追加零漂移）。
/// 仅列实际可用工具；bush 与 order 独立判定。
pub fn tools_system_section(
    bush_on: bool,
    is_owner_private_bush: bool,
    whitelist: &[String],
    order_on: bool,
) -> String {
    let bash_eligible = bush_on && is_owner_private_bush;
    if !bash_eligible && !order_on {
        return String::new();
    }
    let mut s = String::from("你可以使用以下工具（每轮至多一个，写在回复中）：");
    if bash_eligible {
        s.push_str("\n- [[bash:命令]]：执行白名单内命令并返回结果（可用：");
        s.push_str(&whitelist.join("；"));
        s.push('）');
    }
    if order_on {
        s.push_str(
            "\n- [[tool:draw:描述]]：画一张图\n- [[tool:sing:主题]]：念唱一段\n- [[tool:meme]]：随机发一张表情包",
        );
    }
    s.push_str("\n工具结果会在你回复后提供，请基于结果作答。");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deny_check_matrix() {
        // 正常命令
        assert!(deny_check("echo yuwo-ok").is_ok());
        assert!(deny_check("free -h").is_ok());
        assert!(deny_check("uptime").is_ok());
        // 元字符
        assert!(deny_check("a;b").is_err(), "分号");
        assert!(deny_check("a|b").is_err(), "管道");
        assert!(deny_check("a&b").is_err(), "&");
        assert!(deny_check("a>b").is_err(), ">");
        assert!(deny_check("a<b").is_err(), "<");
        assert!(deny_check("a`b`").is_err(), "反引号");
        assert!(deny_check("a$(b)").is_err(), "命令替换");
        assert!(deny_check("a\nb").is_err(), "换行");
        assert!(deny_check(r#"echo "quoted""#).is_err(), "双引号");
        assert!(deny_check("echo 'x'").is_err(), "单引号");
        // 特权命令
        assert!(deny_check("sudo ls").is_err(), "sudo");
        assert!(deny_check("rm -rf /").is_err(), "rm");
        assert!(deny_check("dd if=/dev/zero").is_err(), "dd");
        assert!(deny_check("shutdown now").is_err(), "shutdown");
        // 空
        assert!(deny_check("").is_err(), "空");
        assert!(deny_check("   ").is_err(), "纯空白");
        // 超 8 token
        let too_long = (0..10).map(|i| format!("a{i}")).collect::<Vec<_>>().join(" ");
        assert!(deny_check(&too_long).is_err(), "10 token 超上限");
        // 恰好 8 token 通过
        let eight = (0..8).map(|i| format!("a{i}")).collect::<Vec<_>>().join(" ");
        assert!(deny_check(&eight).is_ok(), "8 token 边界通过");
    }

    #[test]
    fn extract_marker_four_forms() {
        assert_eq!(
            extract_tool_marker("x [[bash:echo hi]] y"),
            Some(ToolRequest::Bash("echo hi".into()))
        );
        assert_eq!(
            extract_tool_marker("[[tool:draw:一只猫]]"),
            Some(ToolRequest::Draw("一只猫".into()))
        );
        assert_eq!(
            extract_tool_marker("[[tool:sing:雨]]"),
            Some(ToolRequest::Sing("雨".into()))
        );
        assert_eq!(extract_tool_marker("[[tool:meme]]"), Some(ToolRequest::Meme));
        assert_eq!(extract_tool_marker("没有工具"), None);
        // 未知 tool:xxx → None
        assert_eq!(extract_tool_marker("[[tool:bogus:x]]"), None);
    }

    #[test]
    fn extract_marker_first_of_many() {
        let t = "[[tool:meme]] 再来 [[bash:echo z]]";
        assert_eq!(extract_tool_marker(t), Some(ToolRequest::Meme), "取第一个");
    }

    #[test]
    fn extract_marker_oversize_201() {
        let big = "a".repeat(201);
        let t = format!("[[tool:draw:{big}]]");
        assert_eq!(extract_tool_marker(&t), None, "内容 >200 不匹配");
    }

    #[test]
    fn strip_all_markers() {
        let t = "前 [[bash:echo a]] 中 [[tool:meme]] 后";
        assert_eq!(strip_all_tool_markers(t), "前  中  后");
        assert_eq!(strip_all_tool_markers("无标记"), "无标记");
    }

    #[test]
    fn strip_hallucinated_variant_markers() {
        // owner 冒烟 T3 发现：LLM 幻觉出非标标记 [[meme已发]]（模仿 [[tool:meme]] 风格）混入最终文字。
        // 出站剥离须兜住此类幻觉变体，同时不误伤合法的表情目录/语气标记。
        assert_eq!(strip_all_tool_markers("发好啦[[meme已发]]"), "发好啦");
        assert_eq!(strip_all_tool_markers("画好了[[draw 完成]]"), "画好了");
        assert_eq!(strip_all_tool_markers("唱完了[[sing ok]]"), "唱完了");
        // 合法的中文表情目录 / 语气标记不含英文工具关键词 → 绝不误剥
        assert_eq!(strip_all_tool_markers("看图 [[表情:3]]"), "看图 [[表情:3]]");
        assert_eq!(strip_all_tool_markers("[[语气:轻快]]\n你好"), "[[语气:轻快]]\n你好");
        // 纯文字零影响
        assert_eq!(strip_all_tool_markers("你好呀"), "你好呀");
    }

    #[test]
    fn section_all_off_empty() {
        assert_eq!(tools_system_section(false, false, &[], false), "");
    }

    #[test]
    fn section_bush_only() {
        let wl = vec!["echo hi".to_string(), "free -h".to_string()];
        let s = tools_system_section(true, true, &wl, false);
        assert!(s.contains("[[bash:命令]]"), "含 bash 段: {s}");
        assert!(s.contains("echo hi"), "列出白名单: {s}");
        assert!(s.contains("free -h"), "列出白名单: {s}");
        assert!(!s.contains("[[tool:"), "不含 order 段: {s}");
    }

    #[test]
    fn section_order_only() {
        let s = tools_system_section(true, false, &["echo hi".to_string()], true);
        assert!(s.contains("[[tool:draw"), "含 draw: {s}");
        assert!(s.contains("[[tool:sing"), "含 sing: {s}");
        assert!(s.contains("[[tool:meme]]"), "含 meme: {s}");
        assert!(!s.contains("[[bash"), "bush 无资格不含 bash: {s}");
    }

    #[test]
    fn section_all_on() {
        let wl = vec!["echo hi".to_string()];
        let s = tools_system_section(true, true, &wl, true);
        assert!(s.contains("[[bash") && s.contains("[[tool:draw") && s.contains("[[tool:meme]]"));
        assert!(s.contains("工具结果会在你回复后提供"));
    }

    #[tokio::test]
    async fn exec_bash_echo_ok() {
        let (code, out) = exec_bash("echo yuwo-ok").await.unwrap();
        assert_eq!(code, 0);
        assert!(out.contains("yuwo-ok"), "输出含标记: {out}");
    }

    #[tokio::test]
    async fn exec_bash_denied_no_exec() {
        assert!(exec_bash("rm -rf /").await.is_err(), "特权命令拒执行");
        assert!(exec_bash("a|b").await.is_err(), "元字符拒执行");
    }

    #[tokio::test]
    async fn exec_bash_nonzero_exit_prefix() {
        // `false` 退出码 1 且无输出 → 输出前缀 "exit=1"（非 0 仍取输出并加前缀）
        let (code, out) = exec_bash("false").await.unwrap();
        assert_eq!(code, 1, "false 退出码 1");
        assert!(out.starts_with("exit=1"), "非 0 exit 应前缀 exit=1: {out}");
    }

    #[tokio::test]
    async fn exec_bash_missing_binary_err() {
        // 不存在的可执行文件 → Err（结构上仍经 deny_check 通过，spawn 失败）
        let out = exec_bash("yuwo-no-such-cmd-xyz").await;
        assert!(out.is_err(), "不可执行文件应 Err: {out:?}");
    }
}
