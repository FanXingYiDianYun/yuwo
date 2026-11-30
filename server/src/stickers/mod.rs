//! 表情收集器：会话图片 → 下载（≤5MB）→ sha256 指纹 → 落盘 + SQLite 入库。
//!
//! 尽力而为：任何一步失败仅 warn，绝不阻塞消息流。

use std::path::PathBuf;
use std::sync::Arc;

use sha2::Digest;

use crate::gateway::events::MessageAttachment;
use crate::store::ConfigRepo;

pub const MAX_STICKER_BYTES: usize = 5 * 1024 * 1024;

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
        if store.get("sticker_autolabel_enabled").as_deref() == Some("true") {
            store.label_enqueue(&hash, crate::chat::memory::now_secs());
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
}
