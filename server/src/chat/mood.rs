//! 心情：机器人全局单一状态（不区分会话）。
//!
//! UI-3d M1/M2（决策 3 锁定：非对称）：
//! - 语义（M0）：提取 LLM 输出的 valence/energy 是「本轮对话情绪的评估值（目标值）」，非增量。
//!   旧实现当增量直接叠加 → 正面对话恒上修、钉死上限（B5 实测 v=1/e=1）。M1 起按目标拉扯处理。
//! - 读取侧结算（只读不写回，防多读者竞态）：
//!   settled = baseline + (stored - baseline) × 0.5^(elapsed_hours / half_hours)
//!   half 非对称：valence < 0 时 HALF_NEGATIVE_H（负面缠绵消退慢）、≥0 时 HALF_POSITIVE_H；
//!   energy 统一 HALF_ENERGY_H（基线 0.5）。
//! - 写入侧（目标拉扯 + 步长钳制）：
//!   new = clamp(settled + clamp(target - settled, step_min, step_max), axis_min, axis_max)
//!   valence 步长 ∈ [-0.25, +0.15]（负面冲击更大）、energy 步长 ∈ [-0.15, +0.15]。
//! - 标签滞回（M2）：「开心且活跃」双阈值——进入需 v≥ENTER 且 e≥ENTER，退出需 v<EXIT 或 e<EXIT；
//!   其余标签单阈值。prev_label 由调用方从 kv cfg.mood.label 读入（读取侧只做滞回记忆、不写回；
//!   仅随 mood 写入更新）。
//!
//! 常量表集中于此，owner 可调。

/// 心情基线（valence 0 = 中性，energy 0.5 = 中等活跃）。
pub const MOOD_BASELINE: (f32, f32) = (0.0, 0.5);

/// M1：正向（valence ≥ 0）半衰期（小时）——消退较快。
pub const HALF_POSITIVE_H: f32 = 3.0;
/// M1：负向（valence < 0）半衰期（小时）——负面缠绵，消退更慢（决策 3：非对称）。
pub const HALF_NEGATIVE_H: f32 = 8.0;
/// M1：energy 半衰期（小时），统一。
pub const HALF_ENERGY_H: f32 = 4.0;

/// M1：valence 单轮步长下限（负面冲击更大：一轮差评最多拉低 0.25）。
pub const STEP_V_MIN: f32 = -0.25;
/// M1：valence 单轮步长上限（一轮好评最多拉高 0.15）。
pub const STEP_V_MAX: f32 = 0.15;
/// M1：energy 单轮步长区间（对称）。
pub const STEP_E_MIN: f32 = -0.15;
/// M1：energy 单轮步长上限。
pub const STEP_E_MAX: f32 = 0.15;

/// M2：「开心且活跃」进入阈值（双条件需同时满足）。
pub const HAPPY_ENTER_V: f32 = 0.35;
pub const HAPPY_ENTER_E: f32 = 0.65;
/// M2：「开心且活跃」退出阈值（v < 此值 或 e < 此值 才退出滞回）。
pub const HAPPY_EXIT_V: f32 = 0.25;
pub const HAPPY_EXIT_E: f32 = 0.55;
/// M2：其余标签的边界（保持单阈值）。
pub const CALM_UP_V: f32 = 0.3;
pub const CALM_DOWN_V: f32 = -0.3;
pub const ACTIVE_E: f32 = 0.6;

/// 标签字面量（kv cfg.mood.label 存储值）。
pub const LABEL_HAPPY: &str = "开心且活跃";
pub const LABEL_PLEASANT: &str = "平静愉悦";
pub const LABEL_IRRITABLE: &str = "烦躁不安";
pub const LABEL_LOW: &str = "低落疲惫";
pub const LABEL_CALM: &str = "平静";

/// M1：读取侧结算——按距上次写入的小时数向基线回归（纯函数、只读不写回）。
/// valence 半衰期非对称：stored < 0 用 HALF_NEGATIVE_H（负面缠绵），否则 HALF_POSITIVE_H。
pub fn settle_mood(stored_v: f32, stored_e: f32, elapsed_hours: f32) -> (f32, f32) {
    let t = elapsed_hours.max(0.0);
    // 按基线偏移的非对称半衰期：valence 轴基线为 0，偏移为负（stored<0）即负面缠绵
    let half_v = if stored_v < MOOD_BASELINE.0 { HALF_NEGATIVE_H } else { HALF_POSITIVE_H };
    let v = stored_v * 0.5f32.powf(t / half_v);
    let e = MOOD_BASELINE.1 + (stored_e - MOOD_BASELINE.1) * 0.5f32.powf(t / HALF_ENERGY_H);
    (v, e)
}

/// M1：写入侧更新——先结算旧值，再向本轮评估值（target）拉扯，步长钳制。
/// 语义（M0 确认）：target 是「评估值 = 目标值」，不是增量；钳制保证单轮温和变化、永不钉上限。
/// elapsed_hours < 0 按 0 处理（时钟回拨容错）。
pub fn apply_mood_update(
    stored_v: f32,
    stored_e: f32,
    elapsed_hours: f32,
    target_v: f32,
    target_e: f32,
) -> (f32, f32) {
    let (sv, se) = settle_mood(stored_v, stored_e, elapsed_hours);
    let dv = (target_v - sv).clamp(STEP_V_MIN, STEP_V_MAX);
    let de = (target_e - se).clamp(STEP_E_MIN, STEP_E_MAX);
    (
        (sv + dv).clamp(-1.0, 1.0),
        (se + de).clamp(0.0, 1.0),
    )
}

/// M2：心情描述词（五分支，「开心且活跃」双阈值滞回）。
/// prev_label = 上次落库标签（Some(LABEL_HAPPY) 时启用滞回：未越退出线则保持，防边界抖动）。
/// 读取侧只做滞回记忆（展示/注入用），不写回；标签仅在 mood 写入时更新。
pub fn mood_descriptor(v: f32, e: f32, prev_label: Option<&str>) -> &'static str {
    // 滞回：已在「开心且活跃」且未达退出线（v<0.25 或 e<0.55）→ 保持
    if prev_label == Some(LABEL_HAPPY) && v >= HAPPY_EXIT_V && e >= HAPPY_EXIT_E {
        return LABEL_HAPPY;
    }
    if v >= HAPPY_ENTER_V && e >= HAPPY_ENTER_E {
        LABEL_HAPPY
    } else if v >= CALM_UP_V {
        LABEL_PLEASANT
    } else if v <= CALM_DOWN_V && e >= ACTIVE_E {
        LABEL_IRRITABLE
    } else if v <= CALM_DOWN_V {
        LABEL_LOW
    } else {
        LABEL_CALM
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- M1：非对称衰减数学 ----

    #[test]
    fn settle_positive_half_life_3h() {
        // v=1（正向）：3h 后偏移减半 → 0.5；6h → 0.25
        let (v, _) = settle_mood(1.0, 0.5, 3.0);
        assert!((v - 0.5).abs() < 1e-6, "正向半衰期 3h: {v}");
        let (v, _) = settle_mood(1.0, 0.5, 6.0);
        assert!((v - 0.25).abs() < 1e-6, "6h 两次减半: {v}");
    }

    #[test]
    fn settle_negative_half_life_8h() {
        // v=-1（负面缠绵）：3h 只衰减到 0.5^(3/8)≈0.771，远慢于正向
        let (v, _) = settle_mood(-1.0, 0.5, 3.0);
        assert!((v - (-0.5f32.powf(3.0 / 8.0))).abs() < 1e-6, "负向半衰期 8h: {v}");
        assert!(v < -0.5, "3h 时负面应仍强于正向同elapsed: {v}");
        // 8h 后 → -0.5
        let (v, _) = settle_mood(-1.0, 0.5, 8.0);
        assert!((v - (-0.5)).abs() < 1e-6, "负向 8h 减半: {v}");
    }

    #[test]
    fn settle_energy_half_life_4h_baseline_05() {
        // e=1（偏移 +0.5）：4h → 0.75；e=0 向 0.5 回升
        let (_, e) = settle_mood(0.0, 1.0, 4.0);
        assert!((e - 0.75).abs() < 1e-6, "energy 半衰期 4h: {e}");
        let (_, e) = settle_mood(0.0, 0.0, 4.0);
        assert!((e - 0.25).abs() < 1e-6, "低 energy 回升: {e}");
    }

    #[test]
    fn settle_zero_elapsed_identity_and_clock_rollback() {
        let (v, e) = settle_mood(0.8, 0.9, 0.0);
        assert!((v - 0.8).abs() < 1e-6 && (e - 0.9).abs() < 1e-6);
        // 时钟回拨（elapsed<0）按 0 处理
        let (v2, e2) = settle_mood(0.8, 0.9, -5.0);
        assert_eq!((v, e), (v2, e2));
    }

    // ---- M1：步长钳制（目标拉扯，钉上限复现）----

    #[test]
    fn update_clamps_step_toward_target() {
        // 基线起步 + 好评 target=1：只能上修 +0.15（旧实现直接钉 1.0——B5 事故路径）
        let (v, e) = apply_mood_update(0.0, 0.5, 0.0, 1.0, 1.0);
        assert!((v - 0.15).abs() < 1e-6, "正面步长上限 0.15: {v}");
        assert!((e - 0.65).abs() < 1e-6, "energy 步长上限 0.15: {e}");
        // 差评 target=-1：负面冲击更大 → -0.25
        let (v, _) = apply_mood_update(0.0, 0.5, 0.0, -1.0, 0.0);
        assert!((v - (-0.25)).abs() < 1e-6, "负面步长下限 -0.25: {v}");
    }

    #[test]
    fn update_negative_settles_slowly() {
        // 已处负面 -0.25，一轮中性评价（target 0）：结算后向 0 拉扯但负面残留仍在
        let (v, _) = apply_mood_update(-0.25, 0.5, 3.0, 0.0, 0.5);
        // settled: -0.25 * 0.5^(3/8) ≈ -0.193；dv = clamp(0.193, -0.25, 0.15) = 0.15 → -0.043
        assert!(v < 0.0, "3h 后负面应仍有残留: {v}");
        // 同 elapsed 正向对照：正面衰减更快
        let (pv, _) = apply_mood_update(0.25, 0.5, 3.0, 0.0, 0.5);
        assert!(pv.abs() < v.abs(), "负面对照应更缠绵: v={v} pv={pv}");
    }

    #[test]
    fn update_no_target_move_keeps_settled() {
        // target == settled → 纯衰减（拉扯步 0）
        let (sv, se) = settle_mood(0.6, 0.8, 3.0);
        let (v, e) = apply_mood_update(0.6, 0.8, 3.0, sv, se);
        assert!((v - sv).abs() < 1e-6 && (e - se).abs() < 1e-6);
    }

    #[test]
    fn update_clamps_axis_bounds() {
        // 极值叠加不越轴：v ∈ [-1,1]、e ∈ [0,1]
        let (v, e) = apply_mood_update(-1.0, 0.0, 0.0, -1.0, 0.0);
        assert!(v >= -1.0 && v <= 1.0 && e >= 0.0 && e <= 1.0);
        let (v, e) = apply_mood_update(1.0, 1.0, 0.0, 1.0, 1.0);
        assert!(v >= -1.0 && v <= 1.0 && e >= 0.0 && e <= 1.0);
    }

    // ---- M2：标签滞回（进入-退出-不抖）----

    #[test]
    fn descriptor_hysteresis_enter_exit() {
        // 进入需 v≥0.35 且 e≥0.65
        assert_eq!(mood_descriptor(0.35, 0.65, None), LABEL_HAPPY);
        assert_eq!(mood_descriptor(0.34, 0.9, None), LABEL_PLEASANT, "0.34 未达进入线");
        assert_eq!(mood_descriptor(0.9, 0.64, None), LABEL_PLEASANT, "e 未达进入线");
        // 已在开心且活跃：0.3~0.35 区间（旧单阈值会掉出）滞回保持
        assert_eq!(mood_descriptor(0.3, 0.6, Some(LABEL_HAPPY)), LABEL_HAPPY);
        // 退出：v<0.25 或 e<0.55 → 不再保持
        assert_eq!(mood_descriptor(0.24, 0.9, Some(LABEL_HAPPY)), LABEL_CALM, "v 越退出线");
        // 0.9/0.54：e 越退出线 → 不再滞回，落入平静愉悦（v≥0.3 分支）
        assert_eq!(mood_descriptor(0.9, 0.54, Some(LABEL_HAPPY)), LABEL_PLEASANT, "e 越退出线");
        // 退出行内：0.25~0.3 之间且 e≥0.55 保持；prev 非开心且活跃则不享受滞回
        assert_eq!(mood_descriptor(0.26, 0.6, None), LABEL_CALM);
    }

    #[test]
    fn descriptor_no_flapping_at_boundary() {
        // 不抖：v 在 0.32~0.34 抖动（进入线下、退出线上），若已处于开心且活跃则全程保持
        let mut label = Some(LABEL_HAPPY);
        for v in [0.34f32, 0.32, 0.33, 0.31] {
            let l = mood_descriptor(v, 0.62, label);
            assert_eq!(l, LABEL_HAPPY, "v={v} 应滞回保持");
            label = Some(l);
        }
        // 未进入前同区间 → 平静愉悦（不误入）
        assert_eq!(mood_descriptor(0.34, 0.62, None), LABEL_PLEASANT);
    }

    #[test]
    fn descriptor_other_branches() {
        assert_eq!(mood_descriptor(0.5, 0.4, None), LABEL_PLEASANT);
        assert_eq!(mood_descriptor(0.5, 0.5, None), LABEL_PLEASANT, "e<0.65 未进开心且活跃");
        assert_eq!(mood_descriptor(-0.5, 0.8, None), LABEL_IRRITABLE);
        assert_eq!(mood_descriptor(-0.5, 0.4, None), LABEL_LOW);
        assert_eq!(mood_descriptor(0.0, 0.5, None), LABEL_CALM);
        // 边界（单阈值分支不变）
        assert_eq!(mood_descriptor(-0.3, 0.6, None), LABEL_IRRITABLE);
        assert_eq!(mood_descriptor(-0.3, 0.59, None), LABEL_LOW);
    }
}
