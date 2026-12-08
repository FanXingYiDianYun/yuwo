// UI-3e S1.2：星图弹簧物理（纯函数，无 DOM / 无 canvas 依赖 → 可单测）。
// 常量表集中在顶部，owner 可调。目标手感：拖一颗，邻居被丝线带着阻尼跟随；松手回弹带惯性。
//
// 模型：
//  节点：home(x,y) 静息位、pos 当前位、vel 速度。
//  链路：中心→主题（overview）；聚焦态含父→子。rest = home[b] − home[a]（静息相对向量）。
//  每子步（n = dt × 60）：
//    每条链路 delta = (pos[b] − pos[a]) − rest；f = delta × LINK_K；
//      vel[a] += f × 0.5n；vel[b] −= f × 0.5n
//    每节点：vel += (home − pos) × HOME_K × n；vel ×= DAMPING^n；pos += vel × n
//  拖拽中的节点：pos 以 lerp 0.35 跟随指针，vel = 指针速度（世界 px/帧）。
//  hover：指针在 60px 内受 MAGNET_K 轻微吸引。

/** 链路劲度系数。 */
export const LINK_K = 0.06
/** 节点回 home 劲度系数。 */
export const HOME_K = 0.012
/** 每子步速度阻尼（0~1）。 */
export const DAMPING = 0.9
/** hover 磁吸系数。 */
export const MAGNET_K = 0.004
/** hover 磁吸半径（世界 px）。 */
export const MAGNET_R = 60
/** 拖拽节点 pos 跟随指针的 lerp 系数（每子步）。 */
export const DRAG_LERP = 0.35
/** 单帧子步基准：dt × 该值 = 物理子步数 n（锁定 60Hz 物理）。 */
export const SIM_FPS = 60
/** dt 上限（与 cappedRaf 一致，防巨跳）。 */
export const DT_CAP = 0.05

export interface SimNode {
  x: number
  y: number
  vx: number
  vy: number
  homeX: number
  homeY: number
}
export interface SimLink { a: number; b: number }

/** 单步推进：n = round(dt × SIM_FPS) 个单位子步（每子步系数恒定 → 轨迹对 dt 不敏感，
 *  dt 0.016/0.033 末位置差仅为取整差，满足帧率无关）。
 *  dragging: 正被拖拽的节点下标（其 pos 由调用方设好，这里不参与力积分）。
 *  magnet: hover 磁吸目标（世界坐标），无则 null。 */
export function step(
  nodes: SimNode[],
  links: SimLink[],
  dt: number,
  dragging: number | null = null,
  magnet: { x: number; y: number } | null = null,
): void {
  const n = Math.min(DT_CAP, Math.max(0, dt)) * SIM_FPS
  const sub = Math.max(1, Math.round(n))
  for (let s = 0; s < sub; s++) {
    // 1) 链路力（每子步恒定系数）
    for (const l of links) {
      const a = nodes[l.a]
      const b = nodes[l.b]
      if (!a || !b) continue
      const restX = b.homeX - a.homeX
      const restY = b.homeY - a.homeY
      const dx = (b.x - a.x) - restX
      const dy = (b.y - a.y) - restY
      const fx = dx * LINK_K * 0.5
      const fy = dy * LINK_K * 0.5
      a.vx += fx
      a.vy += fy
      b.vx -= fx
      b.vy -= fy
    }
    // 2) 节点力 + 积分
    for (let i = 0; i < nodes.length; i++) {
      const p = nodes[i]
      if (dragging === i) continue // 拖拽位由外部控制
      // home 吸引
      p.vx += (p.homeX - p.x) * HOME_K
      p.vy += (p.homeY - p.y) * HOME_K
      // hover 磁吸（MAGNET_R 内轻微吸引：力 = MAGNET_K × 距离 × 衰减，弹簧式）
      if (magnet) {
        const mdx = magnet.x - p.x
        const mdy = magnet.y - p.y
        const d2 = mdx * mdx + mdy * mdy
        if (d2 < MAGNET_R * MAGNET_R && d2 > 1) {
          const d = Math.sqrt(d2)
          const decay = 1 - d / MAGNET_R
          p.vx += mdx * MAGNET_K * decay
          p.vy += mdy * MAGNET_K * decay
        }
      }
      // 阻尼 + 积分（单位子步）
      p.vx *= DAMPING
      p.vy *= DAMPING
      p.x += p.vx
      p.y += p.vy
    }
  }
}

/** 拖拽节点位置更新：pos 以 DRAG_LERP 跟随指针（子步循环），vel = 末子步位移（供释放惯性）。
 *  调用方在 step 前调用（先跟随、后演化，拖拽节点不被力积分覆盖）。 */
export function dragFollow(p: SimNode, targetX: number, targetY: number, dt: number): void {
  const n = Math.min(DT_CAP, Math.max(1 / 120, dt)) * SIM_FPS
  const sub = Math.max(1, Math.round(n))
  for (let s = 0; s < sub; s++) {
    const dx = (targetX - p.x) * DRAG_LERP
    const dy = (targetY - p.y) * DRAG_LERP
    p.x += dx
    p.y += dy
    p.vx = dx
    p.vy = dy
  }
}

/** 节点距 home 的位移（供测试与调试）。 */
export function distToHome(p: SimNode): number {
  return Math.hypot(p.x - p.homeX, p.y - p.homeY)
}
