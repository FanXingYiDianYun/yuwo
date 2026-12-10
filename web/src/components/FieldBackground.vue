<script setup lang="ts">
// UI-3b E1+E2：全站固定背景层（mockup 已批准效果手写复刻）。
// 点阵 canvas（驻波 + 鼠标斥力）+ orb 漂移 + vignette 暗角 + 噪点 overlay + glowcursor 追光。
import { onMounted, onUnmounted, ref } from 'vue'
import { createCappedLoop } from '../utils/cappedRaf' // UI-3e S1.1：与星图共享限帧循环（60 帧，dt 驱动）

const wrap = ref<HTMLDivElement | null>(null)
const glow = ref<HTMLDivElement | null>(null)
let canvas: HTMLCanvasElement | null = null
let ctx: CanvasRenderingContext2D | null = null
let W = 0
let H = 0
let pts: Array<{ x: number; y: number }> = []
let mx = -1e4
let my = -1e4
let tmx = -1e4
let tmy = -1e4
let gx = 0
let gy = 0
let clock = 0 // dt 累积（驻波相位帧率无关）

const reduced =
  typeof window !== 'undefined' &&
  !!window.matchMedia &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches

function build() {
  if (!canvas) return
  W = canvas.width = window.innerWidth
  H = canvas.height = window.innerHeight
  pts = []
  const gap = 26
  for (let y = gap; y < H; y += gap) {
    for (let x = gap; x < W; x += gap) pts.push({ x, y })
  }
}

// S1.1：限帧 60 + dt 驱动（lerp 系数按帧数折算，帧率无关；reduced 静态一帧不跑）
const capped = createCappedLoop((dt) => {
  if (!ctx || !glow.value) return
  clock += dt
  const k = 1 - Math.pow(1 - 0.08, dt * 60)
  const kg = 1 - Math.pow(1 - 0.05, dt * 60)
  mx += (tmx - mx) * k
  my += (tmy - my) * k
  gx += (tmx - gx) * kg
  gy += (tmy - gy) * kg
  glow.value.style.left = gx + 'px'
  glow.value.style.top = gy + 'px'
  ctx.clearRect(0, 0, W, H)
  const tt = clock * 0.6
  for (const p of pts) {
    const dx = p.x - mx
    const dy = p.y - my
    const d2 = dx * dx + dy * dy
    const R = 150
    let ox = 0
    let oy = 0
    let a = 0.05 + 0.02 * Math.sin((p.x + p.y) * 0.012 + tt)
    if (d2 < R * R) {
      const d = Math.sqrt(d2) || 1
      const f = 1 - d / R
      ox = (dx / d) * f * 7
      oy = (dy / d) * f * 7
      a += f * 0.42
    }
    ctx.fillStyle = `rgba(158, 238, 224, ${a})`
    ctx.fillRect(p.x + ox - 1, p.y + oy - 1, 2, 2)
  }
}, 60)

onMounted(() => {
  if (!wrap.value) return
  canvas = document.createElement('canvas')
  canvas.style.cssText = 'position:fixed;inset:0;z-index:0;pointer-events:none'
  wrap.value.appendChild(canvas)
  ctx = canvas.getContext('2d')
  build()
  window.addEventListener('resize', build)
  window.addEventListener('mousemove', (e: MouseEvent) => { tmx = e.clientX; tmy = e.clientY })
  if (reduced) {
    // reduced-motion：静态点阵一帧
    build()
    if (ctx) {
      for (const p of pts) {
        ctx.fillStyle = 'rgba(158, 238, 224, 0.07)'
        ctx.fillRect(p.x - 1, p.y - 1, 2, 2)
      }
    }
  } else {
    gx = window.innerWidth / 2
    gy = window.innerHeight * 0.3
    capped.start()
  }
})

onUnmounted(() => {
  capped.stop()
  window.removeEventListener('resize', build)
  if (canvas) canvas.remove()
  canvas = null
  ctx = null
})
</script>

<template>
  <div ref="wrap" class="fb-root">
    <div class="orb" aria-hidden="true"></div>
    <div ref="glow" class="glowcursor" aria-hidden="true"></div>
    <div class="vig" aria-hidden="true"></div>
    <div class="noise" aria-hidden="true"></div>
  </div>
</template>

<style scoped>
/* UI-3f §1 P0 修复：wrapper 自身必须脱离流。
   .shell 是 display:grid（单列，grid-template-rows:48px 1fr）；wrapper 若为 static 流内盒子，
   会占据一条 grid 轨道并把 .body（含 sticky 侧栏）顶下去——星图页访问后该轨道被撑到 78.41px，
   侧栏 top 48→126.41 且不随路由复位。子层（orb/glow/vig/noise/canvas）本就是 position:fixed，
   把 wrapper 设为 fixed 后脱离 grid 流，视觉零变化。pointer-events:none 防整屏拦截点击。 */
.fb-root {
  position: fixed;
  inset: 0;
  z-index: 0;
  pointer-events: none;
}
.orb {
  position: fixed;
  width: 640px;
  height: 640px;
  border-radius: 50%;
  filter: blur(110px);
  z-index: 0;
  pointer-events: none;
  background: radial-gradient(circle, var(--acc-soft), transparent 65%);
  top: -220px;
  right: -200px;
  animation: drift 34s ease-in-out infinite alternate;
}
@keyframes drift { to { transform: translate3d(-70px, 60px, 0) scale(1.12); } }
.glowcursor {
  position: fixed;
  width: 520px;
  height: 520px;
  border-radius: 50%;
  z-index: 0;
  pointer-events: none;
  background: radial-gradient(circle, var(--acc-soft), transparent 62%);
  transform: translate(-50%, -50%);
  opacity: 0.75;
  will-change: left, top;
}
.vig {
  position: fixed;
  inset: 0;
  z-index: 1;
  pointer-events: none;
  background: radial-gradient(ellipse 120% 90% at 50% 40%, transparent 55%, rgba(0, 0, 0, 0.5) 100%);
}
/* E2：噪点 overlay（body::after 语义——fixed 层，opacity .05，pointer-events none） */
.noise {
  position: fixed;
  inset: 0;
  z-index: 2;
  pointer-events: none;
  opacity: 0.05;
  background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='120' height='120'%3E%3Cfilter id='n'%3E%3CfeTurbulence type='fractalNoise' baseFrequency='0.9' numOctaves='2'/%3E%3C/filter%3E%3Crect width='120' height='120' filter='url(%23n)'/%3E%3C/svg%3E");
}
@media (prefers-reduced-motion: reduce) {
  .orb, .glowcursor { animation: none !important; }
}
</style>