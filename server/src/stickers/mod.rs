//! 表情收集器：会话图片 → 下载（≤5MB）→ sha256 指纹 → 落盘 + SQLite 入库。
//!
//! 尽力而为：任何一步失败仅 warn，绝不阻塞消息流。

use std::path::PathBuf;
use std::sync::Arc;

use sha2::Digest;

use crate::gateway::events::MessageAttachment;
use crate::store::ConfigRepo;

pub const MAX_STICKER_BYTES: usize = 5 * 1024 * 1024;

/// §2 格式嗅探（magic bytes）：按头部判定扩展名。
/// gif = GIF87a(47 49 46 38 37 61)/GIF89a(47 49 46 38 39 61)；png = 89 50 4E 47…；
/// jpg = FF D8 FF；webp = RIFF????WEBP；其余 → None（未知字节不落盘）。
pub fn sniff_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif");
    }
    if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("jpg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

pub struct Collector {
    store: Arc<ConfigRepo>,
    stickers_dir: PathBuf,
    http: reqwest::Client,
}

impl Collector {
    pub fn new(store: Arc<ConfigRepo>, data_dir: &str) -> Self {
        Self {
            store,
            stickers_dir: PathBuf::from(data_dir).join("stickers"),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .expect("reqwest client"),
        }
    }

    /// 遍历附件收集图片（异步执行，hub 不等待）。
    pub fn collect(&self, chat: &str, sender: &str, attachments: &[MessageAttachment]) {
        for att in attachments {
            tracing::debug!(
                "sticker collect: url={:?} content_type={:?}",
                att.url.as_deref().map(|u| u.chars().take(60).collect::<String>()),
                att.content_type
            );
            let Some(url) = att.url.as_deref() else { continue };
            if !url.starts_with("http://") && !url.starts_with("https://") {
                continue;
            }
            if !att.content_type.as_deref().unwrap_or("").starts_with("image/") {
                continue;
            }
            let store = Arc::clone(&self.store);
            let dir = self.stickers_dir.clone();
            let http = self.http.clone();
            let chat = chat.to_string();
            let sender = sender.to_string();
            let url = url.to_string();
            let content_type = att.content_type.clone().unwrap_or_default();
            tokio::spawn(async move {
                if let Err(e) = collect_one(&store, &dir, &http, &chat, &sender, &url, &content_type).await {
                    tracing::warn!("表情收集失败（放弃该附件）: {e}");
                }
            });
        }
    }
}

async fn collect_one(
    store: &Arc<ConfigRepo>,
    dir: &PathBuf,
    http: &reqwest::Client,
    chat: &str,
    sender: &str,
    url: &str,
    content_type: &str,
) -> Result<(), String> {
    let ext = match content_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        other => return Err(format!("不支持的图片类型 {other}")),
    };
    // 流式下载，累计 >5MB 中止（不信 Content-Length）
    let resp = http.get(url).send().await.map_err(|e| format!("下载失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败: HTTP {}", resp.status()));
    }
    let mut bytes: Vec<u8> = Vec::new();
    let mut resp = resp;
    loop {
        let chunk = resp.chunk().await.map_err(|e| format!("下载中断: {e}"))?;
        match chunk {
            Some(c) => {
                if bytes.len() + c.len() > MAX_STICKER_BYTES {
                    return Err(format!("图片超过 5MB 上限（已读 {} 字节）", bytes.len() + c.len()));
                }
                bytes.extend_from_slice(&c);
            }
            None => break,
        }
    }
    if bytes.is_empty() {
        return Err("图片为空".into());
    }
    // §2 格式嗅探（magic bytes 兜底）：头部字节不匹配任一已知图片魔数 → 拒收（防 content-type 谎报落盘垃圾）
    if sniff_image_ext(&bytes).is_none() {
        return Err("格式嗅探失败（magic bytes 不匹配已知图片）".into());
    }
    // sha256 指纹（hex 小写）
    let mut hasher = sha2::Sha256::new();
    hasher.update(&bytes);
    let hash: String = {
        let out = hasher.finalize();
        out.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    // 落盘（幂等：已存在跳过写入）
    std::fs::create_dir_all(dir).map_err(|e| format!("建目录失败: {e}"))?;
    let path = dir.join(format!("{hash}.{ext}"));
    if !path.exists() {
        std::fs::write(&path, &bytes).map_err(|e| format!("写文件失败: {e}"))?;
    }
    // 入库（冲突 = 已存在 → debug 跳过）
    let inserted = store.sticker_insert(&hash, ext, bytes.len() as i64, chat, sender, now_millis());
    if inserted {
        tracing::info!(
            "表情入库 {}… 来源 {} 大小 {}B",
            &hash[..12.min(hash.len())],
            chat.chars().take(20).collect::<String>(),
            bytes.len()
        );
        // V 轮：自动入队（每次 collect 读一次 flag；去重由队列自身保证；新插入行 description 恒空）
        // §2：GIF 动图入队即终态 skipped（原因「动图暂不支持自动打标」，不耗配额不计失败）
        if store.get("sticker_autolabel_enabled").as_deref() == Some("true") {
            crate::chat::labeler::label_enqueue_or_skip_gif(store, &hash, crate::chat::memory::now_secs());
        }
    } else {
        tracing::debug!("表情已存在（跳过）{}…", &hash[..12.min(hash.len())]);
    }
    Ok(())
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;

    const TINY_PNG: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
        0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
        0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
        0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
        0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];

    /// §2：1×1 最小 GIF（GIF89a 魔数 47 49 46 38 39 61；图形控制扩展透明色 0；帧 1×1；终止块）。
    const TINY_GIF: &[u8] = &[
        0x47, 0x49, 0x46, 0x38, 0x39, 0x61, // "GIF89a"
        0x01, 0x00, 0x01, 0x00, // 宽 1 高 1
        0x80, 0x00, 0x00, // GCT 标志 + 色表大小 0
        0x21, 0xF9, 0x04, 0x01, 0x00, 0x00, 0x00, // 图形控制扩展
        0x2C, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x02, 0x4C, 0x01, 0x00,
        0x3B, // 图像描述 + LZW 数据 + 终止
    ];


    fn test_collector(tag: &str) -> (Arc<ConfigRepo>, Collector, PathBuf) {
        let data = std::env::temp_dir().join(format!("yuwo-coll-{tag}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()));
        std::fs::remove_dir_all(&data).ok();
        let store = Arc::new(ConfigRepo::open(data.to_str().unwrap()).unwrap());
        let coll = Collector::new(Arc::clone(&store), data.to_str().unwrap());
        (store, coll, data)
    }

    #[tokio::test]
    async fn collect_dedup_and_ext_mapping() {
        let (store, coll, data) = test_collector("dedup");
        // mock 图片服务器
        let app = axum::Router::new().route(
            "/img.png",
            get(|| async { ([(axum::http::header::CONTENT_TYPE, "image/png")], TINY_PNG.to_vec()) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let atts = vec![MessageAttachment {
            url: Some(format!("http://{addr}/img.png")),
            content_type: Some("image/png".into()),
            voice_wav_url: None,
            asr_refer_text: None,
        }];
        coll.collect("c2c:U1", "U1", &atts);
        // 等异步完成
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert_eq!(store.sticker_count(), 1, "首次收集应入库");
        // 同图第二次 → 去重
        coll.collect("c2c:U1", "U1", &atts);
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert_eq!(store.sticker_count(), 1, "同图不应重复入库");
        // 文件存在
        let meta = store.sticker_list(10, 0).1[0].clone();
        assert!(data.join("stickers").join(format!("{}.png", meta.content_hash)).exists());
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn oversized_image_rejected() {
        let (store, coll, data) = test_collector("big");
        // >5MB 的假图片（随机字节 + png content-type）
        let big = vec![0u8; MAX_STICKER_BYTES + 1];
        let app = axum::Router::new().route(
            "/big.png",
            get(move || {
                let big = big.clone();
                async move { ([(axum::http::header::CONTENT_TYPE, "image/png")], big) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let atts = vec![MessageAttachment {
            url: Some(format!("http://{addr}/big.png")),
            content_type: Some("image/png".into()),
            voice_wav_url: None,
            asr_refer_text: None,
        }];
        coll.collect("c2c:U1", "U1", &atts);
        tokio::time::sleep(std::time::Duration::from_millis(800)).await;
        assert_eq!(store.sticker_count(), 0, "超 5MB 应拒存");
        std::fs::remove_dir_all(&data).ok();
    }

    #[tokio::test]
    async fn unsupported_ext_skipped() {
        let (store, coll, data) = test_collector("ext");
        let app = axum::Router::new().route(
            "/f.bin",
            get(|| async { ([(axum::http::header::CONTENT_TYPE, "image/x-custom")], vec![1u8, 2, 3]) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let atts = vec![MessageAttachment {
            url: Some(format!("http://{addr}/f.bin")),
            content_type: Some("image/x-custom".into()),
            voice_wav_url: None,
            asr_refer_text: None,
        }];
        coll.collect("c2c:U1", "U1", &atts);
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(store.sticker_count(), 0, "未映射的 image/* 应跳过");
        std::fs::remove_dir_all(&data).ok();
    }

    /// §2 格式嗅探单测：GIF89a/GIF87a/gif 正例；png/jpg/webp 正例；未知字节负例。
    #[test]
    fn sniff_magic_bytes_positive_and_negative() {
        // gif 正例（GIF89a 完整头 / GIF87a）
        assert_eq!(sniff_image_ext(b"GIF89a\x01\x00\x01\x00"), Some("gif"));
        assert_eq!(sniff_image_ext(b"GIF87a\x01\x00\x01\x00"), Some("gif"));
        // png / jpg / webp 正例
        assert_eq!(sniff_image_ext(&TINY_PNG[..8]), Some("png"));
        assert_eq!(sniff_image_ext(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]), Some("jpg"));
        let webp: Vec<u8> = b"RIFF\x00\x00\x00\x00WEBP".to_vec();
        assert_eq!(sniff_image_ext(&webp), Some("webp"));
        // 负例：未知字节 / 短字节 / GIF8 非 7a9a
        assert_eq!(sniff_image_ext(&[0x01, 0x02, 0x03, 0x04]), None);
        assert_eq!(sniff_image_ext(b"GIF80a"), None, "GIF80 非 7a/9a → 未知");
        assert_eq!(sniff_image_ext(b"RIFFxxxx"), None, "RIFF 但非 WEBP 魔数 → 未知");
        assert_eq!(sniff_image_ext(&[]), None);
    }

    /// §2 GIF 收集入库单测：1×1 最小 GIF 字节跑 收集→落盘+入库→autolabel 入队即 skipped
    /// （逐字原因「动图暂不支持自动打标」），worker 永不发起 vision（skipped 行非 pending，label_pop_next 取不到）。
    #[tokio::test]
    async fn gif_collect_stores_and_skips_autolabel() {
        use crate::chat::labeler::GIF_SKIP_REASON;
        let (store, coll, data) = test_collector("gif");
        let app = axum::Router::new().route(
            "/a.gif",
            get(|| async {
                ([(axum::http::header::CONTENT_TYPE, "image/gif")], TINY_GIF.to_vec())
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        store.set("sticker_autolabel_enabled", "true").unwrap();
        // UI3p B6：默认 gif 模式已改 compose（抽帧打标）；本测试验「skip 语义」→ 显式设 skip 保留原断言
        store.set("sticker_gif_label_mode", "skip").unwrap();
        let atts = vec![MessageAttachment {
            url: Some(format!("http://{addr}/a.gif")),
            content_type: Some("image/gif".into()),
            voice_wav_url: None,
            asr_refer_text: None,
        }];
        coll.collect("c2c:U1", "U1", &atts);
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert_eq!(store.sticker_count(), 1, "GIF 应入库");
        let meta = store.sticker_list(10, 0).1[0].clone();
        assert_eq!(meta.ext, "gif");
        assert!(data.join("stickers").join(format!("{}.gif", meta.content_hash)).exists(), "GIF 文件应落盘");
        // autolabel 入队即 skipped（终态），error 列逐字文案；worker 取不到（非 pending）
        let (p, r, f, d, sk) = store.label_stats();
        assert_eq!((p, r, f, d, sk), (0, 0, 0, 0, 1), "gif 行应 skipped、不 pending 不 failed");
        let row = store.label_list_recent(10).into_iter().find(|x| x.hash == meta.content_hash).unwrap();
        assert_eq!(row.status, "skipped");
        assert_eq!(row.error, GIF_SKIP_REASON, "逐字文案「动图暂不支持自动打标」");
        assert!(store.label_pop_next(crate::chat::memory::now_secs()).is_none(), "worker 不应取到 skipped 行");
        assert_eq!(store.sticker_get(&meta.content_hash).unwrap().description, "", "gif 描述保持空");
        std::fs::remove_dir_all(&data).ok();
    }

    /// §2 格式嗅探兜底：content-type 谎报 image/png 但字节未知 → 拒收不落盘不入库。
    #[tokio::test]
    async fn unknown_magic_bytes_rejected_even_with_image_content_type() {
        let (store, coll, data) = test_collector("magic");
        let unknown: Vec<u8> = vec![0x01, 0x02, 0x03, 0x04, 0x05];
        let app = axum::Router::new().route(
            "/x.png",
            get(move || {
                let unknown = unknown.clone();
                async move {
                    let mut u = unknown.clone();
                    u.extend_from_slice(&unknown);
                    u.extend_from_slice(&unknown);
                    u.extend_from_slice(&unknown);
                    ([("content-type", "image/png")], u)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let atts = vec![MessageAttachment {
            url: Some(format!("http://{addr}/x.png")),
            content_type: Some("image/png".into()),
            voice_wav_url: None,
            asr_refer_text: None,
        }];
        coll.collect("c2c:U1", "U1", &atts);
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert_eq!(store.sticker_count(), 0, "magic bytes 不匹配应拒收");
        assert!(!data.join("stickers").exists() || data.join("stickers").read_dir().unwrap().next().is_none(), "不得落盘垃圾文件");
        std::fs::remove_dir_all(&data).ok();
    }
}
