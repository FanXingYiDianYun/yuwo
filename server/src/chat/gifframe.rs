//! UI3p B6（§12）：GIF 动图抽帧打标——解码 → 等间隔取帧 → 缩放拼图 → 编码，一次视觉请求送拼图。
//!
//! 纯函数（字节进、编码产物出），零 IO / 零 LLM，可确定性单测（§12.3 测试清单）。
//! image 0.25 = MIT OR Apache-2.0（纯 Rust：gif→color_quant/weezl、jpeg→zune-jpeg、png→fdeflate，
//! 无 C 依赖 → musl 静态构建不受影响，§12.1）。

use image::codecs::gif::GifDecoder;
use image::imageops::{resize, FilterType};
use image::{
    AnimationDecoder, DynamicImage, GenericImage, RgbImage, Rgba, RgbaImage,
};
use std::io::{BufReader, Cursor};

/// 拼图帧数（§12.2：首/中/末或均匀间隔取 3 帧）。
pub const GIF_FRAME_COUNT: usize = 3;
/// 各帧缩放上限（最长边 ≤448px；vision 通用、省 token，§12.2 token 估算 1.2-1.8k）。
pub const GIF_FRAME_MAX_EDGE: u32 = 448;
/// JPEG 质量（动图表情多为彩色；q≈80 体积与清晰度折中，§12.2）。
pub const GIF_JPEG_QUALITY: u8 = 80;

/// 抽帧结果（§12.2 三模式：拼图默认 / 仅首帧 / 跳过——跳过在调用侧判定，不进本模块）。
#[derive(Debug)]
pub enum GifProbe {
    /// 拼图（横向 1×N JPEG；note 供视觉请求注明「3 帧拼图（从左到右）」，§12.2）。
    Compose { bytes: Vec<u8>, ext: &'static str, note: &'static str },
    /// 仅首帧（单张 JPEG）。
    First { bytes: Vec<u8>, ext: &'static str, note: &'static str },
}

/// 抽帧失败（错误串不含凭据；GIF 结构损坏/无帧/编码失败）。
#[derive(Debug, thiserror::Error)]
#[error("GIF 抽帧失败: {0}")]
pub struct GifProbeError(String);

impl GifProbe {
    /// 解包 (bytes, ext, note)（两种变体同形；调用侧统一用）。
    pub fn parts(&self) -> (&[u8], &'static str, &'static str) {
        match self {
            GifProbe::Compose { bytes, ext, note } => (bytes, ext, note),
            GifProbe::First { bytes, ext, note } => (bytes, ext, note),
        }
    }
}

/// 编码 Rgba 为 JPEG（q=80）。image 0.25：JpegEncoder 固有方法 encode_image（收 &GenericImageView）。
fn encode_jpeg(img: &RgbaImage) -> Result<Vec<u8>, GifProbeError> {
    let rgb: RgbImage = DynamicImage::ImageRgba8(img.clone()).to_rgb8();
    let mut out: Vec<u8> = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, GIF_JPEG_QUALITY);
    enc.encode_image(&rgb)
        .map_err(|e| GifProbeError(format!("JPEG 编码失败: {e}")))?;
    Ok(out)
}

/// §12.2：解码 GIF → 等间隔取 3 帧 → 各缩至最长边 ≤448px → 1×3 横向拼图 → JPEG（q≈80）。
/// 单帧 GIF → 1 帧拼图；解码失败 → Err（调用侧按 400 处理，不静默 skip）。
pub fn compose_gif_frames(gif_bytes: &[u8]) -> Result<GifProbe, GifProbeError> {
    let frames = decode_frames(gif_bytes)?;
    let picked = pick_evenly(&frames, GIF_FRAME_COUNT);
    let cells: Vec<RgbaImage> = picked
        .iter()
        .map(|f| scale_max_edge(f, GIF_FRAME_MAX_EDGE))
        .collect();
    let canvas = compose_horizontal(&cells);
    let bytes = encode_jpeg(&canvas)?;
    Ok(GifProbe::Compose {
        bytes,
        ext: "jpg",
        note: "这是 GIF 动图的横向 3 帧拼图（从左到右为第 1/2/3 采样帧，或更少），请按整段动图描述。",
    })
}

/// §12.2「仅首帧」模式：取第 0 帧缩至 ≤448px 编码 JPEG。
pub fn first_gif_frame(gif_bytes: &[u8]) -> Result<GifProbe, GifProbeError> {
    let frames = decode_frames(gif_bytes)?;
    let cell = scale_max_edge(&frames[0], GIF_FRAME_MAX_EDGE);
    let bytes = encode_jpeg(&cell)?;
    Ok(GifProbe::First {
        bytes,
        ext: "jpg",
        note: "这是 GIF 动图的首帧，请按整段动图描述。",
    })
}

/// 解码全部帧（§12.3：最小 1×1 GIF 不 panic；损坏 → Err）。
/// GifDecoder::into_frames 要求 Reader: BufRead+Seek → BufReader<Cursor<&[u8]>>（Cursor 提供 Seek）。
fn decode_frames(gif_bytes: &[u8]) -> Result<Vec<RgbaImage>, GifProbeError> {
    let reader = BufReader::new(Cursor::new(gif_bytes));
    let dec = GifDecoder::new(reader).map_err(|e| GifProbeError(format!("GIF 解码器初始化: {e}")))?;
    let frames: Vec<RgbaImage> = dec
        .into_frames()
        .collect_frames()
        .map_err(|e| GifProbeError(format!("GIF 帧读取: {e}")))?
        .into_iter()
        .map(|f| f.buffer().clone())
        .collect();
    if frames.is_empty() {
        return Err(GifProbeError("GIF 无帧".into()));
    }
    Ok(frames)
}

/// §12.2 等间隔取 N 帧（首/中/末；帧数 < N 时全取，不重复不越界）。
pub fn pick_evenly(frames: &[RgbaImage], n: usize) -> Vec<RgbaImage> {
    if n == 0 || frames.is_empty() {
        return Vec::new();
    }
    if frames.len() <= n {
        return frames.to_vec();
    }
    let count = frames.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        // 等间隔索引（i=0 首、i=n-1 末；n=3 时 0, mid, last）
        let idx = if n == 1 {
            0
        } else if i == n - 1 {
            count - 1
        } else {
            i * (count - 1) / (n - 1)
        };
        out.push(frames[idx].clone());
    }
    out
}

/// 各帧独立等比缩至最长边 ≤ max_edge（Lanczos3；不放大，只缩小）。
fn scale_max_edge(frame: &RgbaImage, max_edge: u32) -> RgbaImage {
    let (w, h) = (frame.width(), frame.height());
    let longest = w.max(h);
    if longest <= max_edge || w == 0 || h == 0 {
        return frame.clone();
    }
    let ratio = max_edge as f32 / longest as f32;
    let nw = (w as f32 * ratio).max(1.0).round() as u32;
    let nh = (h as f32 * ratio).max(1.0).round() as u32;
    resize(frame, nw, nh, FilterType::Lanczos3)
}

/// 1×N 横向拼图（高度取最大帧高；左侧对齐；背景白）。image 0.25：copy_from（替代 copy_from_region）。
fn compose_horizontal(cells: &[RgbaImage]) -> RgbaImage {
    let total_w: u32 = cells.iter().map(|c| c.width()).sum();
    let max_h = cells.iter().map(|c| c.height()).max().unwrap_or(0);
    if total_w == 0 || max_h == 0 {
        return RgbaImage::from_pixel(1, 1, Rgba::from([255u8; 4]));
    }
    let mut canvas = RgbaImage::from_pixel(total_w, max_h, Rgba::from([255u8; 4]));
    let mut x = 0u32;
    for c in cells {
        canvas.copy_from(c, x, 0).ok();
        x += c.width();
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::Frame;

    /// 最小 N 帧 GIF 构造（各帧纯色 2×2）。image 0.25 GifEncoder::new 无 Result；
    /// 编码器借用 buf 须在块内 drop，否则 E0505。
    fn gif_bytes(frames: &[[u8; 4]]) -> Vec<u8> {
        let mut buf: Vec<u8> = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut buf);
            let _ = enc.set_repeat(Repeat::Infinite);
            for px in frames {
                let mut img = RgbaImage::new(2, 2);
                for p in img.pixels_mut() {
                    *p = Rgba::from(*px);
                }
                let f = Frame::new(img);
                let _ = enc.encode_frame(f);
            }
        }
        buf
    }

    /// 解码 JPEG 字节回 RGB（image 0.25：load_from_memory → DynamicImage::to_rgb8，替代旧版 into_rgb8）。
    fn decode_jpeg(bytes: &[u8]) -> RgbImage {
        image::load_from_memory(bytes).expect("JPEG 解码器初始化").to_rgb8()
    }

    /// §12.3：最小 1×1 GIF → 抽帧 1 帧、不 panic。
    #[test]
    fn tiny_gif_single_frame() {
        // 1×1 单帧 GIF（经 GifEncoder 构造，保证 LZW 合法；§12.3 原手工常量 LZW 最小码长非法已被 gif 库拒）
        let tiny = gif_bytes(&[[255, 255, 255, 255]]);
        let frames = decode_frames(&tiny).unwrap();
        assert_eq!(frames.len(), 1, "单帧 GIF 抽 1 帧");
        let probe = compose_gif_frames(&tiny).unwrap();
        match probe {
            GifProbe::Compose { ext, .. } => assert_eq!(ext, "jpg"),
            _ => panic!("应返回拼图"),
        }
    }

    /// §12.3：多帧 GIF（3 帧 + 7 帧）→ 等间隔取 3 帧、拼图尺寸断言。
    #[test]
    fn multi_frame_even_pick_and_compose() {
        let f3 = gif_bytes(&[[1, 2, 3, 255], [9, 9, 9, 255], [200, 10, 10, 255]]);
        let probe = compose_gif_frames(&f3).unwrap();
        let bytes = match &probe {
            GifProbe::Compose { bytes, .. } => bytes.clone(),
            _ => panic!("应拼图"),
        };
        let img = decode_jpeg(&bytes);
        // 3 帧各 2×2 → 1×3 横向 = 6×2（最长边 ≤448 未触发缩放）
        assert_eq!((img.width(), img.height()), (6, 2), "1×3 拼图");
        assert!(!bytes.is_empty());
        // 7 帧取 3：索引应为 0, 3, 6（等间隔 i*(count-1)/(n-1)）
        let f7 = {
            let frames: Vec<[u8; 4]> = (0..7).map(|i| [(i * 30) as u8, 0, 0, 255]).collect();
            gif_bytes(&frames)
        };
        let picked = pick_evenly(&decode_frames(&f7).unwrap(), GIF_FRAME_COUNT);
        assert_eq!(picked.len(), 3, "7 帧取 3");
        let p = |f: &RgbaImage| f.get_pixel(0, 0)[0];
        assert_eq!(p(&picked[0]), 0, "首帧");
        assert_eq!(p(&picked[1]), 90, "中帧（3×30）");
        assert_eq!(p(&picked[2]), 180, "末帧（6×30）");
        // first 模式
        let fp = first_gif_frame(&f3).unwrap();
        match fp {
            GifProbe::First { bytes, ext, .. } => {
                assert_eq!(ext, "jpg");
                assert!(!bytes.is_empty());
            }
            _ => panic!("应首帧"),
        }
    }

    /// 缩放上限：>448 帧缩至 448（拼图 ≤ 448×3 宽 × 448 高断言）。
    #[test]
    fn scale_max_edge_clamp() {
        let big = RgbaImage::from_pixel(900, 400, Rgba::from([5u8; 4]));
        let scaled = scale_max_edge(&big, GIF_FRAME_MAX_EDGE);
        assert_eq!(scaled.width(), 448, "最长边 900 → 448");
        assert!(scaled.height() < 400);
        let small = scale_max_edge(&RgbaImage::new(10, 10), GIF_FRAME_MAX_EDGE);
        assert_eq!((small.width(), small.height()), (10, 10), "不放大");
    }

    /// §12.3 图像编码 round-trip（拼图解码校验宽高 + 帧色保留）。
    #[test]
    fn compose_roundtrip_decode() {
        let f3 = gif_bytes(&[[250, 0, 0, 255], [0, 250, 0, 255], [0, 0, 250, 255]]);
        let probe = compose_gif_frames(&f3).unwrap();
        let bytes = match probe {
            GifProbe::Compose { bytes, .. } => bytes,
            _ => panic!("应拼图"),
        };
        let img = decode_jpeg(&bytes);
        assert_eq!((img.width(), img.height()), (6, 2));
        let left = img.get_pixel(0, 0).0;
        let mid = img.get_pixel(3, 0).0;
        let right = img.get_pixel(5, 0).0;
        assert!(left[0] > 200, "帧1 红: {left:?}");
        assert!(mid[1] > 200, "帧2 绿: {mid:?}");
        assert!(right[2] > 200, "帧3 蓝: {right:?}");
    }

    /// 损坏输入 → Err（不 panic，§12.3 边界）。
    #[test]
    fn corrupt_gif_err() {
        let bad = b"not-a-gif-bytes-xxxxxxxxxx";
        assert!(compose_gif_frames(bad).is_err());
        assert!(first_gif_frame(bad).is_err());
    }

    #[test]
    fn pick_evenly_edge_cases() {
        let one = vec![RgbaImage::new(1, 1)];
        assert_eq!(pick_evenly(&one, 3).len(), 1, "1 帧取 3 → 全取");
        let five = (0..5).map(|_| RgbaImage::new(1, 1)).collect::<Vec<_>>();
        assert_eq!(pick_evenly(&five, 3).len(), 3);
        assert!(pick_evenly(&Vec::new(), 3).is_empty(), "空帧集");
        assert!(pick_evenly(&one, 0).is_empty(), "n=0 不取");
    }
}
