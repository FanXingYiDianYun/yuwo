//! Z 轮：AI 娘人设编译器——Big Five 五维数值 → 自然语言人格卡（纯函数，零 LLM）。
//!
//! 用途：向导滑条（路线2 形容词卡 / 微调层）实时预览与应用时，把 PersonaProfile
//! JSON（Big Five 0..=100 五维）编译成与既有 persona.md 文风一致的【性格画像】+
//! 【背景与表达】两段文本，再由调用方写入 persona.md。
//!
//! 约束：
//! - 纯函数：不读时钟、不读随机、不碰 LlmClient（LlmClient 会变，编译结果不可变）；
//! - 滑条不变 → 输出逐字相同（可缓存、可测）；
//! - 分档 5 档（<20 / 20~39 / 40~59 / 60~79 / >=80），25 句模板常量；
//! - 段落结构固定：【性格画像】五维句→标签句→兴趣句→价值观句；
//!   【背景与表达】personaCard 四字段逐条（空字段跳过）。

use serde_json::Value;

/// 分档函数（纯函数，单测锚定边界）。
pub fn trait_band(v: i64) -> usize {
    if v < 20 { 0 } else if v < 40 { 1 } else if v < 60 { 2 } else if v < 80 { 3 } else { 4 }
}

/// 25 句模板（5 维 × 5 档）：每句一句话、第二人称视角省略主语、档间差异明确。
/// 初稿由协调者给出句式要求，agent 撰写后全文列报告附录供 owner 审阅。
const TRAIT_BANDS: [[&str; 5]; 5] = [
    // 开放性（低→高）：从保守到好奇
    [
        "对新事物没什么兴趣，按熟悉的方式度过每一天就好。",
        "愿意接受一点新鲜感，但更偏爱稳妥的老办法。",
        "对没见过的东西会多看两眼，不急着下判断。",
        "看到新点子会眼睛发亮，总想先试一步再说。",
        "对世界充满好奇，奇怪的、反常规的都值得探索一番。",
    ],
    // 尽责性（低→高）：从随性到严谨
    [
        "想到什么就做，不喜欢被计划框住自己。",
        "该做的事会做，但喜欢拖到最后一刻。",
        "事情排得差不多就行，细节上留点余地。",
        "提前把该准备的事情安排好，做完才安心。",
        "每一件事都要弄清楚、做到位，条理是生活的基础。",
    ],
    // 外向性（低→高）：从安静到热情
    [
        "话不多，安安静静地待在自己舒服的位置上。",
        "熟起来能聊两句，不熟就先让一让。",
        "和谁都能聊上几句，聊聊就熟了。",
        "人群里话最多那一个，消息一响就手痒。",
        "天生爱热闹，一天的电量从打招呼开始算起。",
    ],
    // 宜人性（低→高）：从直率到温柔
    [
        "直来直去，不合适的事情会说，不合适的人也会说。",
        "有话直说，但注意方式，不会故意伤谁。",
        "谁的话都愿意听，尽量让每个人都舒服一点。",
        "体贴为先，宁可自己退一步，不让别人为难。",
        "温柔是本能，看不得别人难过，会第一时间伸手。",
    ],
    // 神经质（低→高）：从稳到敏感
    [
        "心大得出奇，天塌下来也先睡一觉再说。",
        "偶尔有情绪，但很快能自己缓过来。",
        "情绪来去都比较平稳，不轻易大喜大悲。",
        "事情一多就有点慌，需要一点时间平复自己。",
        "想得太多、感受太细，一点小事都能翻来覆去。",
    ],
];

/// 把 PersonaProfile JSON 编译成人格卡文本。
/// 段落：【性格画像】（五维句 + 标签句 + 兴趣句 + 价值观句）→【背景与表达】（personaCard 逐条）。
/// 空字段跳过（不输出空段落）；同输入同输出（纯函数）。
pub fn compile_profile(profile: &Value) -> String {
    let mut out = String::new();
    out.push_str("【性格画像】\n");
    // 五维句（值 0..=100，越界 clamp 到分域；缺字段按 50 均值处理）
    let get_dim = |key: &str| -> i64 {
        profile["big_five"][key].as_i64().unwrap_or(50).clamp(0, 100)
    };
    let (ok, c, e, a, n) = (
        get_dim("openness"),
        get_dim("conscientiousness"),
        get_dim("extraversion"),
        get_dim("agreeableness"),
        get_dim("neuroticism"),
    );
    out.push_str(&format!("开放性：{}\n", TRAIT_BANDS[0][trait_band(ok)]));
    out.push_str(&format!("尽责性：{}\n", TRAIT_BANDS[1][trait_band(c)]));
    out.push_str(&format!("外向性：{}\n", TRAIT_BANDS[2][trait_band(e)]));
    out.push_str(&format!("宜人性：{}\n", TRAIT_BANDS[3][trait_band(a)]));
    out.push_str(&format!("神经质：{}\n", TRAIT_BANDS[4][trait_band(n)]));

    // 标签句（关键词：…）
    let tags: Vec<String> = profile["descriptor_tags"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if !tags.is_empty() {
        out.push_str(&format!("关键词：{}。\n", tags.join("、")));
    }

    // 兴趣句
    let interests: Vec<String> = profile["interests"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if !interests.is_empty() {
        out.push_str(&format!("喜欢：{}。\n", interests.join("、")));
    }

    // 价值观句
    let values: Vec<String> = profile["values"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    if !values.is_empty() {
        out.push_str(&format!("信奉：{}。\n", values.join("、")));
    }

    // 【背景与表达】personaCard 四字段逐条（空字段跳过）
    out.push_str("\n【背景与表达】\n");
    let card = &profile["persona_card"];
    if let Some(bs) = card["backstory"].as_str().filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("背景故事：{bs}\n"));
    }
    if let Some(ss) = card["speech_style"].as_str().filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("说话方式：{ss}\n"));
    }
    if let Some(cps) = card["catchphrase"].as_array() {
        let cps: Vec<String> = cps.iter().filter_map(|v| v.as_str().map(String::from)).collect();
        if !cps.is_empty() {
            out.push_str(&format!("口头禅：{}。\n", cps.join(" / ")));
        }
    }
    if let Some(fm) = card["first_message"].as_str().filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("开场白：{fm}\n"));
    }
    // 清理尾部多余换行
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(openness: i64, conscientiousness: i64, extraversion: i64, agreeableness: i64, neuroticism: i64) -> Value {
        serde_json::json!({
            "version": "1.0",
            "entry_point": "quiz",
            "descriptor_tags": ["话痨", "淡定"],
            "preset_persona": null,
            "big_five": { "openness": openness, "conscientiousness": conscientiousness, "extraversion": extraversion, "agreeableness": agreeableness, "neuroticism": neuroticism },
            "interests": ["深海生物", "睡觉"],
            "values": ["舒服最重要"],
            "persona_card": {
                "backstory": "深海里游了不知多少年的一条鲸鱼娘。",
                "speech_style": "口语化、爱拖长音。",
                "catchphrase": ["不要催我", "别碰脑子"],
                "first_message": "嗷……谁把我捞上来的？"
            },
            "mood_baseline": null,
            "visuals": null
        })
    }

    #[test]
    fn high_e_low_n() {
        let out = compile_profile(&profile(70, 30, 90, 60, 10));
        assert!(out.contains("【性格画像】"));
        assert!(out.contains("开放性："), "五维句: {out}");
        assert!(out.contains("外向性：看到新点子会眼睛发亮") || out.contains("外向性：人群里话最多那一个") || out.contains("外向性：天生爱热闹"), "高 E 档: {out}");
        assert!(out.contains("神经质：心大得出奇"), "低 N 档: {out}");
        assert!(out.contains("关键词：话痨、淡定。"), "标签句: {out}");
        assert!(out.contains("喜欢：深海生物、睡觉。"), "兴趣句: {out}");
        assert!(out.contains("信奉：舒服最重要。"), "价值观句: {out}");
        assert!(out.contains("【背景与表达】"), "第二段: {out}");
        assert!(out.contains("背景故事：深海里游了不知多少年的一条鲸鱼娘。"), "card: {out}");
        assert!(out.contains("口头禅：不要催我 / 别碰脑子。"), "card catchphrase: {out}");
    }

    #[test]
    fn mid_all() {
        let out = compile_profile(&profile(50, 50, 50, 50, 50));
        assert!(out.contains("开放性：对没见过的东西会多看两眼"), "均值档: {out}");
        assert!(out.contains("神经质：情绪来去都比较平稳"), "均值档 N: {out}");
    }

    #[test]
    fn extreme_combo() {
        let out = compile_profile(&profile(99, 99, 99, 99, 99));
        assert!(out.contains("开放性：对世界充满好奇"), "高 O: {out}");
        assert!(out.contains("尽责性：每一件事都要弄清楚"), "高 C: {out}");
        assert!(out.contains("外向性：天生爱热闹"), "高 E: {out}");
        assert!(out.contains("宜人性：温柔是本能"), "高 A: {out}");
        assert!(out.contains("神经质：想得太多"), "高 N: {out}");
    }

    #[test]
    fn band_boundaries() {
        // 分档边界：0/19/20/40/59/60/80/100 档位正确
        assert_eq!(trait_band(0), 0);
        assert_eq!(trait_band(19), 0);
        assert_eq!(trait_band(20), 1);
        assert_eq!(trait_band(39), 1);
        assert_eq!(trait_band(40), 2);
        assert_eq!(trait_band(59), 2);
        assert_eq!(trait_band(60), 3);
        assert_eq!(trait_band(79), 3);
        assert_eq!(trait_band(80), 4);
        assert_eq!(trait_band(100), 4);
        // clamp：越界不 panic
        assert_eq!(trait_band(-5), 0);
        assert_eq!(trait_band(150), 4);
    }

    #[test]
    fn empty_card_skips() {
        // personaCard 全空 → 第二段只剩标题（背景与表达 后无内容）
        let p = profile(50, 50, 50, 50, 50);
        let mut p2 = p.clone();
        p2["persona_card"] = serde_json::json!({ "backstory": "", "speech_style": "", "catchphrase": [], "first_message": "" });
        let out = compile_profile(&p2);
        assert!(!out.contains("背景故事："), "空字段跳过: {out}");
        assert!(!out.contains("口头禅："), "空 catchphrase 跳过: {out}");
        assert!(out.contains("【背景与表达】"), "第二段标题仍在: {out}");
    }

    #[test]
    fn pure_function_deterministic() {
        let p = profile(62, 38, 71, 80, 45);
        let a = compile_profile(&p);
        let b = compile_profile(&p);
        assert_eq!(a, b, "纯函数：同输入同输出");
    }
}