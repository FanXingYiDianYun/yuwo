//! 视觉识别（T 轮）：OpenAI 兼容多模态调用（图片 base64 data URI）+ 表情描述生成。
//!
//! 端点裁决哲学与 imagegen 一致（binding 是唯一真相，describe 时现读现裁决，不写 cfg）：
//! providers.binding.vision / vision_model → 命中供应商 base/key + 绑定模型（否则供应商 models 首项）；
//! 未绑定/未命中 → 回落主对话端点（cfg.llm_*）——主对话模型可能自带视觉能力，describe 失败有明确错误。
//! 描述是 LLM 输出且会注入 system（表情目录）：必须消毒（防目录投毒）。

use crate::config::Config;

/// 视觉端点三元组。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisionEndpoint {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

/// 视觉端点裁决（纯函数）。
/// 1) binding 非空且命中供应商 → base/key 取供应商；model = binding_model 非空用之，否则供应商 models 首项（可能空串）；
/// 2) 未绑定/未命中 → (cfg.llm_base_url, cfg.llm_api_key, cfg.llm_model)（回落主对话模型）。
pub fn resolve_vision_endpoint(
    cfg: &Config,
    providers: &[serde_json::Value],
    binding: Option<&str>,
    binding_model: &str,
) -> VisionEndpoint {
    if let Some(id) = binding.map(|s| s.trim()).filter(|s| !s.is_empty())
        && let Some(p) = providers.iter().find(|p| p["id"].as_str() == Some(id))
    {
        let model = if binding_model.trim().is_empty() {
            p["models"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m.as_str())
                        .find(|m| !m.trim().is_empty())
                        .unwrap_or("")
                        .to_string()
                })
                .unwrap_or_default()
        } else {
            binding_model.trim().to_string()
        };
        return VisionEndpoint {
            base_url: p["base_url"].as_str().unwrap_or("").to_string(),
            api_key: p["api_key"].as_str().unwrap_or("").to_string(),
            model,
        };
    }
    VisionEndpoint {
        base_url: cfg.llm_base_url.clone(),
        api_key: cfg.llm_api_key.clone(),
        model: cfg.llm_model.clone(),
    }
}

/// 视觉描述调用失败（错误串不含凭据）。
#[derive(Debug, thiserror::Error)]
#[error("视觉识别失败: {0}")]
pub struct VisionError(String);

/// 打标系统提示词默认值（U 轮：提为常量，内容与 T 轮逐字一致；面板可自定义覆盖）。
pub const DEFAULT_LABEL_PROMPT: &str =
    "你是表情包描述助手。用一句不超过 30 字的中文描述这张表情包的典型使用场景与情绪。只输出描述本身。";

/// 429 单点判定：错误串含 "HTTP 429"（VisionError Display 形态 "视觉识别失败: HTTP 429: ..."）。
/// 接受 &str 形态——labeler 持有的是 describe_one_sticker 返回的错误串（同 Display 形态），单点判定在此。
pub fn is_rate_limited(err: &str) -> bool {
    err.contains("HTTP 429")
}

/// 多模态描述：POST {base}/v1/chat/completions，user content 为数组
/// [text 指令, image_url(data URI)]；60s 超时；响应取 choices[0].message.content。
/// image_b64 为裸 base64（不带 data: 前缀），ext 小写（png/jpg/gif/webp）。
/// system_prompt 为打标系统提示词（默认 DEFAULT_LABEL_PROMPT，面板可自定义）。
/// note：GIF 抽帧时注明帧序（「这是 GIF 动图的 N 帧拼图…」）；非 GIF 传 "" = user 文本逐字「描述这张表情包。」零漂移。
pub async fn describe_image(
    http: &reqwest::Client,
    ep: &VisionEndpoint,
    image_b64: &str,
    ext: &str,
    system_prompt: &str,
    note: &str,
) -> Result<String, VisionError> {
    let base = ep.base_url.trim_end_matches('/');
    // base 以 /v1 结尾直拼，否则补 /v1（与 LlmClient 同约定）
    let url = if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    };
    let body = serde_json::json!({
        "model": ep.model,
        "max_tokens": 100,
        "messages": [
            { "role": "system", "content": system_prompt },
            {
                "role": "user",
                "content": user_content(ext, image_b64, note)
            }
        ]
    });
    let resp = http
        .post(&url)
        .timeout(std::time::Duration::from_secs(60))
        .header("Authorization", format!("Bearer {}", ep.api_key))
        .json(&body)
        .send()
        .await
        .map_err(|e| VisionError(e.to_string()))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| VisionError(e.to_string()))?;
    if !status.is_success() {
        return Err(VisionError(format!("HTTP {status}: {}", truncate(&text, 200))));
    }
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| VisionError(format!("响应解析失败: {e}")))?;
    let content = v["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("");
    // UI3r G1 §1.2(e)：区分「模型返回空」（HTTP 成功但 content 空/未 trim 出内容）与「请求失败」——
    // 空 → 明确哨兵（调用侧可判定是否值得重试）；请求失败 → 上方 HTTP/解析分支。
    let content = content.trim();
    if content.is_empty() {
        return Err(VisionError("模型返回空描述（模型可能不支持该图片或提示词无响应）".into()));
    }
    Ok(content.to_string())
}

/// UI3r G1 §1.2(b)：mime 规范（jpg 扩展名 → `image/jpeg` 标准 mime；网关/多模态模型按规范 mime 解析，
/// 非标 `image/jpg` 前缀可能导致部分供应商解码失败静默返回空）。png/gif/webp 保持原扩展名。
pub fn mime_of(ext: &str) -> String {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg".to_string(),
        e => format!("image/{e}"),
    }
}

/// user content 数组（UI3p B6：note 非空时插入一个 text 项注明帧序；note 空 = 原 2 项逐字零漂移）。
/// UI3r G1 §1.2(b)：mime 经 mime_of 规范（jpg→image/jpeg）。
fn user_content(ext: &str, image_b64: &str, note: &str) -> serde_json::Value {
    let mime = mime_of(ext);
    if note.is_empty() {
        serde_json::json!([
            { "type": "text", "text": "描述这张表情包。" },
            { "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{image_b64}") } }
        ])
    } else {
        serde_json::json!([
            { "type": "text", "text": "描述这张表情包。" },
            { "type": "text", "text": note },
            { "type": "image_url", "image_url": { "url": format!("data:{mime};base64,{image_b64}") } }
        ])
    }
}

fn truncate(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// 表情描述消毒（防目录投毒三件套，缺一不可）：
/// trim → 换行/\r 折空格 → 移除所有 "[[表情:" 与 "]]" 序列 → 压缩连续空格 → chars 截断 60。
pub fn sanitize_description(raw: &str) -> String {
    let s = raw.trim();
    let folded: String = s
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let stripped = folded.replace("[[表情:", "").replace("]]", "");
    // 压缩连续空格
    let mut out = String::with_capacity(stripped.len());
    let mut prev_space = false;
    for c in stripped.chars() {
        if c == ' ' {
            if !prev_space {
                out.push(c);
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out = out.trim().to_string();
    out.chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    fn mk_cfg() -> Config {
        Config {
            app_id: "a".into(),
            app_secret: "b".into(),
            listen_addr: String::new(),
            data_dir: "/tmp".into(),
            llm_base_url: "http://llm".into(),
            llm_api_key: "KEY_LLM".into(),
            llm_model: "m-chat".into(),
            owner_openid: String::new(),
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
            sticker_collect_enabled: true,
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
        }
    }

    fn prov(id: &str, base: &str, key: &str, models: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "id": id, "name": id, "base_url": base, "api_key": key,
            "context_window": 0, "vision": true, "supports_image_gen": false,
            "models": models
        })
    }

    #[test]
    fn resolve_vision_matrix() {
        let cfg = mk_cfg();
        let providers = vec![
            prov("p-vis", "http://vis", "KEY_V", &["v-model-a", "v-model-b"]),
            prov("p-empty", "http://e", "KEY_E", &[]),
        ];
        // 1) 绑定命中 + 绑定模型非空 → model 优先
        let ep = resolve_vision_endpoint(&cfg, &providers, Some("p-vis"), "v-model-b");
        assert_eq!(ep, VisionEndpoint { base_url: "http://vis".into(), api_key: "KEY_V".into(), model: "v-model-b".into() });
        // 2) 绑定命中 + 绑定模型空 → 供应商 models 首项
        let ep = resolve_vision_endpoint(&cfg, &providers, Some("p-vis"), "");
        assert_eq!(ep.model, "v-model-a");
        // 3) 绑定命中但供应商 models 空 → model 空串
        let ep = resolve_vision_endpoint(&cfg, &providers, Some("p-empty"), "");
        assert_eq!(ep.model, "");
        assert_eq!(ep.api_key, "KEY_E");
        // 4) 绑定 id 未命中 → 回落 llm
        let ep = resolve_vision_endpoint(&cfg, &providers, Some("nope"), "");
        assert_eq!(ep, VisionEndpoint { base_url: "http://llm".into(), api_key: "KEY_LLM".into(), model: "m-chat".into() });
        // 5) 未绑定 → 回落 llm
        let ep = resolve_vision_endpoint(&cfg, &providers, None, "");
        assert_eq!(ep.model, "m-chat");
    }

    #[test]
    fn sanitize_description_branches() {
        // 换行折叠
        assert_eq!(sanitize_description("第一行\n第二行\r第三行"), "第一行 第二行 第三行");
        // strip marker（目录投毒：标记结构剥离后不再可解析；数字残留无害）
        assert_eq!(sanitize_description("哈哈[[表情:1]]哇[[表情:9]]"), "哈哈1哇9");
        assert_eq!(sanitize_description("x]]y"), "xy");
        // 连续空格压缩 + trim
        assert_eq!(sanitize_description("  a   b  "), "a b");
        // 60 字截断
        let long = "字".repeat(80);
        let out = sanitize_description(&long);
        assert_eq!(out.chars().count(), 60);
        // 全空格 → 空串
        assert_eq!(sanitize_description("   "), "");
        // 恶意组合：换行 + 标记 + 超长
        let evil = "a\n[[表情:1]]\n\n".repeat(40);
        let out = sanitize_description(&evil);
        assert!(!out.contains("[[表情:"), "不应残留 [[表情: 标记");
        assert!(!out.contains('\n'), "不应残留换行");
        assert!(!out.contains("]]"), "不应残留 ]]");
        assert!(out.chars().count() <= 60, "不应超 60 字");
    }
}
