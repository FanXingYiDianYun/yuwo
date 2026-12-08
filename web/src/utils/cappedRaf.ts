// UI-3e S1.1：共享限帧工具。createCappedLoop(cb, fps=60) 累积真实经过时间，
// 仅当距上一次回调 ≥ 1000/fps ms 时回调，传入 dt（秒，上限 0.05，防后台切回巨跳）。
// 所有动画一律按 dt 计算（帧率无关）。FieldBackground 与 StarMapView 均改用此循环。
export interface CappedLoop {
  start(): void
  stop(): void
  isRunning(): boolean
}

export function createCappedLoop(cb: (dt: number, now: number) => void, fps = 60): CappedLoop {
  const minMs = 1000 / fps
  let raf = 0
  let running = false
  let last = 0 // 上一次 rAF 时刻
  let lastFire = 0 // 上一次回调时刻（dt 真值来源）
  let pending = 0 // 累积未消费毫秒（跨帧余量，勿清零，否则 60Hz 显示器丢帧减半）
  function frame(now: number) {
    if (!running) return
    raf = requestAnimationFrame(frame)
    if (last === 0) { last = now; lastFire = now; return }
    pending += now - last
    last = now
    // 1ms 容差：60Hz 显示器帧间隔抖动（16.6~16.8ms）不致整帧跳发
    if (pending >= minMs - 1) {
      const dt = Math.min(0.05, (now - lastFire) / 1000)
      lastFire = now
      pending = Math.min(minMs, Math.max(0, pending - minMs)) // 余量封顶，防切后台巨跳
      cb(dt, now)
    }
  }
  return {
    start() {
      if (running) return
      running = true
      last = 0
      lastFire = 0
      pending = 0
      raf = requestAnimationFrame(frame)
    },
    stop() {
      running = false
      cancelAnimationFrame(raf)
    },
    isRunning() { return running },
  }
}
