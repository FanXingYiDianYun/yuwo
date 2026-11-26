//! 命令动作：内置模块命令的返回形态。

/// 命令动作（F-G2/G：文本、发表情、发 markdown）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandAction {
    /// 纯文本回复（走既有 send_reply 拆条路径）
    Text(String),
    /// 记住一条内容（/remember；写入当前会话作用域记忆）
    Remember(String),
    /// 随机发一张表情库图片（/meme）
    SendSticker,
    /// 发送 markdown（/about；权限不足时 hub 降级纯文本）
    SendMarkdown(String),
    /// 语音合成并发送语音条（/voice；Edge TTS 合成 mp3）
    Speak(String),
    /// 生图并发送（/draw；OpenAI 兼容 images 端点）
    GenerateImage(String),
    /// 翻唱念唱并发送（/sing；LLM 生成改编歌词，Edge TTS 分行念唱成语音条逐条发送，失败行降级文本）
    Sing(String),
}
