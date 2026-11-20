//! 心情：机器人全局单一状态（不区分会话）。
//!
//! valence ∈ [-1, 1]（愉悦度），energy ∈ [0, 1]（活跃度）。
//! 每轮对话经提取调用更新，并随时间向基线（0.0 / 0.5）回归。

/// 心情基线。
pub const MOOD_BASELINE: (f32, f32) = (0.0, 0.5);

/// 衰减后叠加增量：decay = 0.5^elapsed_days（半衰期 1 天），
/// v = clamp(old_v*decay + dv, -1, 1)；e = clamp(0.5 + (old_e-0.5)*decay + de, 0, 1)。
pub fn decay_apply(old_v: f32, old_e: f32, elapsed_days: f32, dv: f32, de: f32) -> (f32, f32) {
    let decay = 0.5f32.powf(elapsed_days.max(0.0));
    let v = (old_v * decay + dv).clamp(-1.0, 1.0);
    let e = (0.5 + (old_e - 0.5) * decay + de).clamp(0.0, 1.0);
    (v, e)
}

/// 心情描述词（五分支，边界 0.3 / -0.3 / 0.6）。
pub fn mood_descriptor(v: f32, e: f32) -> &'static str {
    if v >= 0.3 && e >= 0.6 {
        "开心且活跃"
    } else if v >= 0.3 {
        "平静愉悦"
    } else if v <= -0.3 && e >= 0.6 {
        "烦躁不安"
    } else if v <= -0.3 {
        "低落疲惫"
    } else {
        "平静"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decay_halves_offset_after_one_day() {
        // 半衰期数学：elapsed_days=1 时偏移减半
        let (v, e) = decay_apply(1.0, 1.0, 1.0, 0.0, 0.0);
        // v: 1*0.5 + 0 = 0.5；e: 0.5 + (1-0.5)*0.5 = 0.75
        assert!((v - 0.5).abs() < 1e-6);
        assert!((e - 0.75).abs() < 1e-6);
    }

    #[test]
    fn decay_clamps_bounds() {
        // clamp 边界：v 不会越 [-1,1]，e 不会越 [0,1]
        let (v, e) = decay_apply(1.0, 1.0, 0.0, 1.0, 1.0);
        assert_eq!(v, 1.0);
        assert_eq!(e, 1.0);
        let (v, e) = decay_apply(-1.0, 0.0, 0.0, -1.0, -1.0);
        assert_eq!(v, -1.0);
        assert_eq!(e, 0.0);
    }

    #[test]
    fn descriptor_five_branches() {
        assert_eq!(mood_descriptor(0.5, 0.8), "开心且活跃");
        assert_eq!(mood_descriptor(0.5, 0.4), "平静愉悦");
        assert_eq!(mood_descriptor(-0.5, 0.8), "烦躁不安");
        assert_eq!(mood_descriptor(-0.5, 0.4), "低落疲惫");
        assert_eq!(mood_descriptor(0.0, 0.5), "平静");
        // 边界值
        assert_eq!(mood_descriptor(0.3, 0.6), "开心且活跃");
        assert_eq!(mood_descriptor(0.3, 0.59), "平静愉悦");
        assert_eq!(mood_descriptor(-0.3, 0.6), "烦躁不安");
        assert_eq!(mood_descriptor(-0.3, 0.59), "低落疲惫");
    }
}
