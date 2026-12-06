<script setup lang="ts">
// UI-3b 阶段3 §4.5 星图重制（E24）：光球呼吸（6%）+ 高速粒子流（带拖尾）+ 椭圆轨道环旋转 + 内部闪烁。
// 背景层 = 全局 FieldBackground 点阵（E1/E12）+ 径向暗角；确定性径向布局；DPR；hidden 暂停；reduced 单帧。
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { getMemories, getMemoryGraph, type StarTopic } from '../api'
import AppDrawer from '../components/AppDrawer.vue'
import UiSelect from '../components/UiSelect.vue'

const router = useRouter()

// 簇色板（回退值与 tokens.css --palette-1..12 同值；mounted 经 getComputedStyle 读主题覆盖）
const PALETTE_FALLBACK = [
  '#f472b6', '#a78bfa', '#22d3ee', '#fbbf24', '#34d399', '#fb7185',
  '#818cf8', '#2dd4bf', '#f97316', '#e879f9', '#94a3b8', '#facc15',
]
let PALETTE = [...PALETTE_FALLBACK]
let GOLD = '#f5c26b'
let INK = '#0a0b0d'
let TEXT2 = '#9aa1a8'

function readColors() {
  const cs = getComputedStyle(document.documentElement)
  PALETTE = Array.from({ length: 12 }, (_, i) =>
    (cs.getPropertyValue(`--palette-${i + 1}`).trim() || PALETTE_FALLBACK[i]))
  GOLD = cs.getPropertyValue('--gold').trim() || '#f5c26b'
  INK = cs.getPropertyValue('--bg-0').trim() || '#0a0b0d'
  TEXT2 = cs.getPropertyValue('--text-2').trim() || '#9aa1a8'
}

// ---------- 数据态 ----------
const total = ref(0)
const topics = ref<StarTopic[]>([])
const loading = ref(false)
const chatFilter = ref('')
const chats = ref<string[]>([])
const chatCounts = ref<Record<string, number>>({})

const empty = computed(() => total.value === 0 && !loading.value)

async function loadChats() {
  try {
    const r = await getMemories(undefined, 500, 0)
    const set = new Set<string>()
    const counts: Record<string, number> = {}
    for (const m of r.items) { set.add(m.chat_id); counts[m.chat_id] = (counts[m.chat_id] ?? 0) + 1 }
    chats.value = Array.from(set).sort()
    chatCounts.value = counts
  } catch { /* toast 已提示 */ }
}

async function load() {
  loading.value = true
  try {
    const g = await getMemoryGraph(12, chatFilter.value || undefined)
    total.value = g.total
    topics.value = g.topics
    recomputeLayout()
    drawStatic()
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

// ---------- 抽屉 ----------
const drawerOpen = ref(false)
const drawerTopic = ref<StarTopic | null>(null)
const drawerCenter = ref(false)

function openTopic(t: StarTopic) {
  drawerCenter.value = false
  drawerTopic.value = t
  drawerOpen.value = true
}
function openCenter() {
  drawerTopic.value = null
  drawerCenter.value = true
  drawerOpen.value = true
}
function closeDrawer() { drawerOpen.value = false }
function viewInMemory() {
  // MemoryView 已迁移（UI-3b 阶段3）：跳转三标签记忆页
  closeDrawer()
  router.push('/persona/memory')
}
const colorOf = (i: number) => PALETTE[((i % 12) + 12) % 12]

// ---------- canvas 几何（确定性径向布局） ----------
const el = ref<HTMLDivElement | null>(null)
let canvas: HTMLCanvasElement | null = null
let ctx: CanvasRenderingContext2D | null = null
let cssW = 0
let cssH = 0
let dpr = 1
let raf = 0
let ro: ResizeObserver | null = null

const reduced =
  typeof window !== 'undefined' &&
  !!window.matchMedia &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches

// 确定性伪随机（整数种子 → [0,1)）
function hash01(i: number, salt: number): number {
  let h = (i * 374761393 + salt * 668265263) | 0
  h = (h ^ (h >>> 13)) * 1274126177 | 0
  h = h ^ (h >>> 16)
  return (h >>> 0) / 4294967295
}

interface NodePos { x: number; y: number; r: number; angle: number; phase: number; topic: StarTopic }
// 内部闪烁粒子：r 1.6~2.4px（§4.5），周期 .9~1.4s 独立相位
interface NodeSpark { a: number; rad: number; size: number; period: number; phase: number }
// 边粒子：每边 3~5 颗（§4.5），穿越周期 3~5s，带 8px 拖尾
interface EdgeParticle { period: number; offset: number }
// 椭圆轨道环：count ≥ .4*max 节点 1~2 个，角速度 ±.15~.3 rad/s（§4.5）
interface Ring { radius: number; omega: number; angle0: number; squash: number }
interface NodeMeta { sparks: NodeSpark[]; edge: EdgeParticle[]; rings: Ring[] }

let nodes: NodePos[] = []
let nodeMeta: NodeMeta[] = []
let centerR = 30
let centerPhase = 0
let centerRings: Ring[] = []
let maxCount = 1
let hoverIdx = -1 // -1 无；-2 中心

function recomputeLayout() {
  if (!ctx || cssW === 0) return
  const cx = cssW / 2
  const cy = cssH / 2
  const minWH = Math.min(cssW, cssH)
  const r1 = minWH * 0.22
  const r2 = cssW < 900 ? cssW * 0.40 : minWH * 0.38
  maxCount = topics.value.reduce((a, t) => Math.max(a, t.count), 1)
  // §4.5：中心 r 30~48
  centerR = Math.min(48, Math.max(30, 30 + 18 * Math.sqrt(total.value / 1000)))
  centerPhase = hash01(0, 31) * Math.PI * 2
  centerRings = [
    { radius: 1.55, omega: 0.2, angle0: 0, squash: 0.45 },
    { radius: 1.95, omega: -0.15, angle0: Math.PI / 3, squash: 0.4 },
  ]

  const ts = topics.value
  const n1 = Math.min(6, ts.length)
  const inner = ts.slice(0, n1)
  const outer = ts.slice(n1)

  nodes = []
  // 内环等角
  inner.forEach((t, k) => {
    const base = -Math.PI / 2 + (k * 2 * Math.PI) / Math.max(1, n1)
    const jit = (hash01(k, 7) - 0.5) * (8 * Math.PI / 180) // ±4°
    const ang = base + jit
    // §4.5：节点 r = 12 + 22·sqrt(count/max)，夹 12~34
    const r = Math.min(34, Math.max(12, 12 + 22 * Math.sqrt(t.count / maxCount)))
    nodes.push({ x: cx + r1 * Math.cos(ang), y: cy + r1 * Math.sin(ang), r, angle: ang, phase: hash01(k, 5) * Math.PI * 2, topic: t })
  })
  // 外环等角（起点偏移半步）
  outer.forEach((t, k) => {
    const base = -Math.PI / 2 + Math.PI / Math.max(1, outer.length) + (k * 2 * Math.PI) / Math.max(1, outer.length)
    const jit = (hash01(k + 100, 7) - 0.5) * (8 * Math.PI / 180)
    const ang = base + jit
    const r = Math.min(34, Math.max(12, 12 + 22 * Math.sqrt(t.count / maxCount)))
    nodes.push({ x: cx + r2 * Math.cos(ang), y: cy + r2 * Math.sin(ang), r, angle: ang, phase: hash01(k + 100, 5) * Math.PI * 2, topic: t })
  })

  nodeMeta = nodes.map((n, i) => {
    // 内部闪烁：n = 24 + r（§4.5）
    const cnt = Math.round(24 + n.r)
    const sparks: NodeSpark[] = Array.from({ length: cnt }, (_, k) => ({
      a: hash01(i * 128 + k, 21) * Math.PI * 2,
      rad: 0.08 + hash01(i * 128 + k, 22) * 0.88,
      size: 1.6 + hash01(i * 128 + k, 24) * 0.8, // 1.6~2.4px
      period: 0.9 + hash01(i * 128 + k, 25) * 0.5, // 0.9~1.4s
      phase: hash01(i * 128 + k, 23) * Math.PI * 2,
    }))
    // 边粒子：3~5 颗；穿越周期 3~5s（速度 ≥ 边长/5s）
    const nP = 3 + Math.floor(hash01(i, 41) * 3)
    const edge: EdgeParticle[] = Array.from({ length: nP }, (_, k) => ({
      period: 3 + hash01(i * 8 + k, 42) * 2,
      offset: hash01(i * 8 + k, 43),
    }))
    // 椭圆轨道环：count ≥ .4·max → 1~2 个，角速度 ±(.15~.3) rad/s
    const rings: Ring[] = []
    if (n.topic.count >= 0.4 * maxCount) {
      const nR = hash01(i, 44) > 0.5 ? 2 : 1
      rings.push({ radius: 1.5, omega: (0.15 + hash01(i, 45) * 0.15) * (hash01(i, 46) > 0.5 ? 1 : -1), angle0: 0, squash: 0.45 })
      if (nR === 2) rings.push({ radius: 1.9, omega: (0.15 + hash01(i, 47) * 0.15) * (hash01(i, 48) > 0.5 ? 1 : -1), angle0: Math.PI / 2, squash: 0.4 })
    }
    return { sparks, edge, rings }
  })
}

function resize() {
  if (!el.value || !canvas || !ctx) return
  const rect = el.value.getBoundingClientRect()
  cssW = Math.max(1, Math.floor(rect.width))
  cssH = Math.max(1, Math.floor(rect.height))
  dpr = window.devicePixelRatio || 1
  canvas.width = Math.floor(cssW * dpr)
  canvas.height = Math.floor(cssH * dpr)
  canvas.style.width = cssW + 'px'
  canvas.style.height = cssH + 'px'
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  recomputeLayout()
  drawStatic()
}

// ---------- 绘制 ----------
function draw(now: number) {
  if (!ctx) return
  const C = ctx // 非空局部引用（闭包内保留窄化）
  const t = now / 1000
  C.clearRect(0, 0, cssW, cssH)
  const cx = cssW / 2
  const cy = cssH / 2

  // 边：中心 → 主题（渐变线 + 3~5 高速粒子 + 8px 拖尾）
  nodes.forEach((n, i) => {
    const col = colorOf(n.topic.color_index)
    const grad = C.createLinearGradient(cx, cy, n.x, n.y)
    grad.addColorStop(0, hexA(col, 0.35))
    grad.addColorStop(1, hexA(col, 0.08))
    C.strokeStyle = grad
    C.lineWidth = 1
    C.beginPath()
    C.moveTo(cx, cy)
    C.lineTo(n.x, n.y)
    C.stroke()
    if (!reduced) {
      const dx = n.x - cx
      const dy = n.y - cy
      const len = Math.hypot(dx, dy) || 1
      const ux = dx / len
      const uy = dy / len
      for (const ep of nodeMeta[i].edge) {
        const prog = ((t / ep.period + ep.offset) % 1)
        const px = cx + dx * prog
        const py = cy + dy * prog
        // 8px 拖尾（渐变线段，尾端透明）
        const tg = C.createLinearGradient(px - ux * 8, py - uy * 8, px, py)
        tg.addColorStop(0, hexA(col, 0))
        tg.addColorStop(1, hexA(col, 0.55))
        C.strokeStyle = tg
        C.lineWidth = 1.6
        C.beginPath()
        C.moveTo(px - ux * 8, py - uy * 8)
        C.lineTo(px, py)
        C.stroke()
        C.fillStyle = col
        C.beginPath()
        C.arc(px, py, 2, 0, Math.PI * 2)
        C.fill()
      }
      C.lineWidth = 1
    }
  })

  // 节点：光球 + 呼吸（r ×(1+.06·sin(1.2t+φ))；shadowBlur = r·1.8 ×(1+.25·sin)）
  nodes.forEach((n, i) => {
    const col = colorOf(n.topic.color_index)
    const isHover = i === hoverIdx
    const breath = reduced ? 1 : 1 + 0.06 * Math.sin(t * 1.2 + n.phase)
    const rr = n.r * breath
    const blur = n.r * 1.8 * (reduced ? 1 : 1 + 0.25 * Math.sin(t * 1.2 + n.phase)) * (isHover ? 1.6 : 1)
    C.save()
    C.shadowBlur = blur
    C.shadowColor = col
    const g = C.createRadialGradient(n.x, n.y, 0, n.x, n.y, rr)
    g.addColorStop(0, hexA('#ffffff', 0.95))
    g.addColorStop(0.3, hexA(col, 0.9))
    g.addColorStop(0.7, hexA(col, 0.3))
    g.addColorStop(1, hexA(col, 0))
    C.fillStyle = g
    C.beginPath()
    C.arc(n.x, n.y, rr, 0, Math.PI * 2)
    C.fill()
    C.restore()

    // 椭圆轨道环（旋转：每环角速度 ±.15~.3 rad/s）
    for (const ring of nodeMeta[i].rings) {
      const a = reduced ? ring.angle0 : ring.angle0 + t * ring.omega
      C.strokeStyle = hexA(col, 0.22)
      C.lineWidth = 1
      C.beginPath()
      C.ellipse(n.x, n.y, rr * ring.radius, rr * ring.radius * ring.squash, a, 0, Math.PI * 2)
      C.stroke()
    }

    // 内部闪烁粒子（n = 24 + r；alpha .3~1 正弦，周期 .9~1.4s）
    if (!reduced) {
      for (const sp of nodeMeta[i].sparks) {
        const alpha = 0.3 + 0.7 * (0.5 + 0.5 * Math.sin((Math.PI * 2 * t) / sp.period + sp.phase))
        C.globalAlpha = alpha
        C.fillStyle = col
        C.beginPath()
        C.arc(n.x + Math.cos(sp.a) * rr * sp.rad, n.y + Math.sin(sp.a) * rr * sp.rad, sp.size, 0, Math.PI * 2)
        C.fill()
      }
      C.globalAlpha = 1
    }
  })

  // 中心金球（30~48 + 双椭圆轨道环 + 呼吸）
  {
    const breath = reduced ? 1 : 1 + 0.06 * Math.sin(t * 1.2 + centerPhase)
    const rr = centerR * breath
    C.save()
    C.shadowBlur = rr * 1.8 * (reduced ? 1 : 1 + 0.25 * Math.sin(t * 1.2 + centerPhase))
    C.shadowColor = GOLD
    const cg = C.createRadialGradient(cx, cy, 0, cx, cy, rr)
    cg.addColorStop(0, hexA('#ffffff', 0.95))
    cg.addColorStop(0.3, hexA(GOLD, 0.9))
    cg.addColorStop(0.7, hexA(GOLD, 0.3))
    cg.addColorStop(1, hexA(GOLD, 0))
    C.fillStyle = cg
    C.beginPath()
    C.arc(cx, cy, rr, 0, Math.PI * 2)
    C.fill()
    C.restore()
    for (const ring of centerRings) {
      const a = reduced ? ring.angle0 : ring.angle0 + t * ring.omega
      C.strokeStyle = hexA(GOLD, 0.22)
      C.lineWidth = 1
      C.beginPath()
      C.ellipse(cx, cy, rr * ring.radius, rr * ring.radius * ring.squash, a, 0, Math.PI * 2)
      C.stroke()
    }
  }

  // 中心标签
  C.textAlign = 'center'
  C.textBaseline = 'top'
  const labelY = cy + centerR + 12
  C.font = '600 16px sans-serif'
  C.strokeStyle = hexA(INK, 0.9)
  C.lineWidth = 3
  C.strokeText('记忆中枢', cx, labelY)
  C.fillStyle = GOLD
  C.fillText('记忆中枢', cx, labelY)
  C.font = '12px monospace'
  C.fillStyle = TEXT2
  C.fillText(`${total.value.toLocaleString('zh-CN')} 条记忆`, cx, labelY + 22)

  // 主题标签（节点外侧 13px/500 簇色 + mono count；hover 14px；深色描边晕）
  nodes.forEach((n, i) => {
    const col = colorOf(n.topic.color_index)
    const cosA = Math.cos(n.angle)
    let align: CanvasTextAlign = 'center'
    let lx = n.x
    if (cosA > 0.2) { align = 'left'; lx = n.x + n.r + 10 }
    else if (cosA < -0.2) { align = 'right'; lx = n.x - n.r - 10 }
    else { lx = n.x }
    const ly = n.y + (cosA > 0.2 || cosA < -0.2 ? 4 : (Math.sin(n.angle) > 0 ? n.r + 8 : -n.r - 20))
    const size = i === hoverIdx ? 14 : 13
    C.textBaseline = 'middle'
    const label = n.topic.label
    const cntStr = ` · ${n.topic.count.toLocaleString('zh-CN')}`
    C.font = `500 ${size}px sans-serif`
    const wLabel = C.measureText(label).width
    C.font = `${size}px monospace`
    const wCount = C.measureText(cntStr).width
    const total2 = wLabel + wCount
    let x0 = lx
    if (align === 'center') x0 = lx - total2 / 2
    else if (align === 'right') x0 = lx - total2
    C.textAlign = 'left'
    C.font = `500 ${size}px sans-serif`
    C.strokeStyle = hexA(INK, 0.9)
    C.lineWidth = 3
    C.strokeText(label, x0, ly)
    C.font = `${size}px monospace`
    C.strokeText(cntStr, x0 + wLabel, ly)
    C.fillStyle = col
    C.font = `500 ${size}px sans-serif`
    C.fillText(label, x0, ly)
    C.fillStyle = TEXT2
    C.font = `${size}px monospace`
    C.fillText(cntStr, x0 + wLabel, ly)
  })

  // U3b-4 交付自证：帧计数（探针）
  ;(window as unknown as Record<string, number>).__smFrames =
    ((window as unknown as Record<string, number>).__smFrames ?? 0) + 1
}

// 十六进制色 + alpha → rgba()
function hexA(hex: string, a: number): string {
  if (hex.startsWith('rgb')) return hex.replace(/rgba?\(([^)]+)\)/, (_m, p) => {
    const parts = p.split(',').map((x: string) => x.trim())
    return `rgba(${parts[0]},${parts[1]},${parts[2]},${a})`
  })
  let h = hex.replace('#', '')
  if (h.length === 3) h = h.split('').map((c) => c + c).join('')
  const r = parseInt(h.slice(0, 2), 16)
  const g = parseInt(h.slice(2, 4), 16)
  const b = parseInt(h.slice(4, 6), 16)
  return `rgba(${r},${g},${b},${a})`
}

function drawStatic() { draw(performance.now()) }

function loop(now: number) {
  if (reduced) { drawStatic(); return } // 单帧静态，不循环
  if (!document.hidden) draw(now)
  raf = requestAnimationFrame(loop)
}
function onVisibility() {
  if (document.hidden) cancelAnimationFrame(raf)
  else if (!reduced) raf = requestAnimationFrame(loop)
}

// 命中测试（canvas 坐标）
function hitTest(e: MouseEvent): number {
  if (!canvas) return -1
  const rect = canvas.getBoundingClientRect()
  const x = e.clientX - rect.left
  const y = e.clientY - rect.top
  for (let i = 0; i < nodes.length; i++) {
    const n = nodes[i]
    if (Math.hypot(x - n.x, y - n.y) <= n.r + 6) return i
  }
  if (Math.hypot(x - cssW / 2, y - cssH / 2) <= centerR + 6) return -2
  return -1
}
function onMove(e: MouseEvent) {
  const idx = hitTest(e)
  if (idx !== hoverIdx) {
    hoverIdx = idx
    if (canvas) canvas.style.cursor = idx === -1 ? 'default' : 'pointer'
    if (reduced) drawStatic()
  }
}
function onClick(e: MouseEvent) {
  const idx = hitTest(e)
  if (idx >= 0) openTopic(nodes[idx].topic)
  else if (idx === -2) openCenter()
  else closeDrawer()
}

function onFilter() { load() }
function onThemeChange() { readColors(); drawStatic() }

onMounted(async () => {
  if (!el.value) return
  canvas = document.createElement('canvas')
  el.value.appendChild(canvas)
  ctx = canvas.getContext('2d')
  readColors()
  ro = new ResizeObserver(resize)
  ro.observe(el.value)
  resize()
  canvas.addEventListener('mousemove', onMove)
  canvas.addEventListener('click', onClick)
  document.addEventListener('visibilitychange', onVisibility)
  window.addEventListener('yuwo-theme', onThemeChange)
  await loadChats()
  await load()
  raf = requestAnimationFrame(loop)
})
onUnmounted(() => {
  cancelAnimationFrame(raf)
  ro?.disconnect()
  document.removeEventListener('visibilitychange', onVisibility)
  window.removeEventListener('yuwo-theme', onThemeChange)
  if (canvas) {
    canvas.removeEventListener('mousemove', onMove)
    canvas.removeEventListener('click', onClick)
  }
  canvas = null
  ctx = null
})
</script>

<template>
  <div class="starmap">
    <div class="head">
      <div class="eyebrow">MEMORY · CONSTELLATION</div>
      <h1 class="page-title">记忆<span class="title-gradient">星图</span></h1>
      <div class="hint">每个光点是一个主题，大小 = 记忆条数；点击查看该主题的记忆片段。</div>
    </div>

    <div class="toolbar">
      <UiSelect
        v-model="chatFilter"
        class="sel"
        :items="[{ label: '全部会话', value: '' }, ...chats.map((c) => ({ label: c, value: c }))]"
        @change="onFilter"
      />
      <button class="btn btn-secondary" :disabled="loading" @click="onFilter">刷新</button>
      <span class="count">{{ loading ? '加载中…' : `${total} 条记忆 · ${topics.length} 个主题` }}</span>
    </div>

    <div class="stage">
      <div ref="el" class="canvas-wrap"></div>
      <div v-if="empty" class="empty">还没有记忆，和机器人聊几句再来</div>
    </div>

    <AppDrawer :open="drawerOpen" @close="closeDrawer">
      <div v-if="drawerTopic" class="drawer-body">
        <div class="eyebrow">THEME</div>
        <h2 class="d-title" :style="{ color: colorOf(drawerTopic.color_index) }">
          {{ drawerTopic.label }} · {{ drawerTopic.count.toLocaleString('zh-CN') }}
        </h2>
        <div class="hint">来源会话</div>
        <div class="d-chips">
          <span v-for="c in drawerTopic.chats" :key="c" class="tc">{{ c }}</span>
        </div>
        <div class="hint">记忆片段</div>
        <ul class="d-samples">
          <li v-for="(s, i) in drawerTopic.samples" :key="i">{{ s }}</li>
        </ul>
        <div class="d-foot">
          <button class="btn btn-primary" @click="viewInMemory">在记忆中查看</button>
        </div>
      </div>

      <div v-else-if="drawerCenter" class="drawer-body">
        <div class="eyebrow">HUB</div>
        <h2 class="d-title" style="color: var(--gold)">记忆中枢 · {{ total.toLocaleString('zh-CN') }}</h2>
        <div class="hint">各会话记忆条数</div>
        <ul class="d-samples">
          <li v-for="(n, c) in chatCounts" :key="c">
            <span class="cc-chat">{{ c }}</span><span class="cc-num">{{ n }}</span>
          </li>
        </ul>
      </div>
    </AppDrawer>
  </div>
</template>

<style scoped>
.starmap { display: flex; flex-direction: column; height: 100%; min-height: 0; }
.head { margin-bottom: 12px; }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 6px; }
.hint { font-size: var(--font-13); color: var(--text-2); }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.toolbar { display: flex; align-items: center; gap: 10px; margin-bottom: 12px; }
.toolbar .sel { width: 220px; }
.count { font-size: var(--font-13); color: var(--text-2); }
.stage { position: relative; flex: 1; min-height: 520px; }
/* §4.5 背景层：全局点阵（FieldBackground E1/E12）透入 + 径向暗角 */
.canvas-wrap {
  position: absolute;
  inset: 0;
  border-radius: var(--r-lg);
  overflow: hidden;
  background: radial-gradient(ellipse at 50% 42%, transparent 40%, rgba(0, 0, 0, 0.42) 100%);
}
.empty {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  font-size: var(--font-13);
  color: var(--text-3);
  pointer-events: none;
}
.drawer-body { padding-top: 6px; }
.d-title { font-size: 18px; font-weight: 600; margin: 4px 0 14px; }
.d-chips { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 4px; }
.d-samples { list-style: none; margin: 6px 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
.d-samples li {
  font-size: var(--font-13);
  color: var(--text-1);
  background: var(--bg-2);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  padding: 8px 10px;
  line-height: 1.6;
}
.d-samples li .cc-chat { color: var(--text-2); }
.d-samples li .cc-num { float: right; font-family: var(--font-mono); color: var(--accent); }
.d-foot { margin-top: 16px; display: flex; justify-content: flex-end; }
</style>
