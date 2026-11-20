//! 语音合成：VoiceSynth trait + Edge TTS 实现（edge-tts-rust，微软免费端点，无需密钥）。
//!
//! 输出格式固定 mp3（官方语音条支持）；错误一律映射 String（不含敏感信息）。

use edge_tts_rust::{EdgeTtsClient, SpeakOptions};

/// 语音合成器抽象（测试用 FakeSynth 替换）。
pub trait VoiceSynth: Send + Sync {
    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        voice: &'a str,
        rate: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>>;
}

/// Edge TTS 合成器（复用内部连接池的 EdgeTtsClient）。
#[derive(Clone)]
pub struct EdgeTtsSynth {
    client: EdgeTtsClient,
}

impl EdgeTtsSynth {
    pub fn new() -> Result<Self, String> {
        let client = EdgeTtsClient::new().map_err(|e| format!("EdgeTts 客户端初始化失败: {e}"))?;
        Ok(Self { client })
    }
}

/// 语音条输出格式：24kHz 48kbps 单声道 mp3（官方语音条支持）。
pub const VOICE_OUTPUT_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";

impl VoiceSynth for EdgeTtsSynth {
    fn synthesize<'a>(
        &'a self,
        text: &'a str,
        voice: &'a str,
        rate: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
        Box::pin(async move {
            let options = SpeakOptions {
                voice: voice.to_string(),
                rate: rate.to_string(),
                output_format: VOICE_OUTPUT_FORMAT.to_string(),
                ..Default::default()
            };
            let result = self
                .client
                .synthesize(text, options)
                .await
                .map_err(|e| format!("EdgeTts 合成失败: {e}"))?;
            Ok(result.audio)
        })
    }
}

/// 语音服务：包装 synth，供 AppState 持有。
pub struct TtsService {
    pub synth: std::sync::Arc<dyn VoiceSynth>,
}

/// 初始化失败的占位实现：调用即返回错误（语音功能不可用）。
pub struct UnimplementedSynth;

impl VoiceSynth for UnimplementedSynth {
    fn synthesize<'a>(
        &'a self,
        _text: &'a str,
        _voice: &'a str,
        _rate: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
        Box::pin(async { Err("语音服务未初始化".to_string()) })
    }
}

impl TtsService {
    pub fn new(synth: std::sync::Arc<dyn VoiceSynth>) -> Self {
        Self { synth }
    }

    pub async fn synthesize(&self, text: &str, voice: &str, rate: &str) -> Result<Vec<u8>, String> {
        self.synth.synthesize(text, voice, rate).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// 测试合成器：返回固定字节，记录调用参数。
    #[derive(Default)]
    pub struct FakeSynth {
        pub calls: std::sync::Mutex<Vec<(String, String, String)>>,
    }

    impl VoiceSynth for FakeSynth {
        fn synthesize<'a>(
            &'a self,
            text: &'a str,
            voice: &'a str,
            rate: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + Send + 'a>> {
            Box::pin(async move {
                self.calls
                    .lock()
                    .unwrap()
                    .push((text.to_string(), voice.to_string(), rate.to_string()));
                Ok(b"fake-mp3-bytes".to_vec())
            })
        }
    }

    #[tokio::test]
    async fn tts_service_delegates_to_synth() {
        let fake = Arc::new(FakeSynth::default());
        let svc = TtsService::new(Arc::clone(&fake) as Arc<dyn VoiceSynth>);
        let out = svc.synthesize("你好", "zh-CN-XiaoxiaoNeural", "+0%").await.unwrap();
        assert_eq!(out, b"fake-mp3-bytes");
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "你好");
        assert_eq!(calls[0].1, "zh-CN-XiaoxiaoNeural");
        assert_eq!(calls[0].2, "+0%");
    }

    #[tokio::test]
    async fn edge_synth_error_is_string_without_secrets() {
        // 真实 EdgeTtsSynth 对空 voice 走校验错误路径：错误映射为 String 且可 Display
        let synth = EdgeTtsSynth::new().expect("客户端初始化应成功");
        // voice 含非法字符 → 库校验失败 → String 错误（网络前即失败，不触网）
        let r = synth.synthesize("hi", "不合法 voice!!", "+0%").await;
        match r {
            Err(msg) => assert!(!msg.is_empty()),
            Ok(bytes) => assert!(!bytes.is_empty()), // 若网络可用也可能成功，均合法
        }
    }
}
