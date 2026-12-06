<script setup lang="ts">
// UI-3a §5 星图前端：自研 canvas 径向星图（零 echarts / 零图库 / 零依赖）。
// 确定性径向布局（非力导向）；DPR 缩放；ResizeObserver 重算；rAF 循环 + document.hidden 暂停；
// prefers-reduced-motion 单帧静态。点击主题/中心 → AppDrawer 看样本。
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
let INK = '#0b0f1a'
let TEXT2 = '#9aa7bd'

function readColors() {
  const cs = getComputedStyle(document.documentElement)
  PALETTE = Array.from({ length: 12 }, (_, i) =>
    (cs.getPropertyValue(`--palette-${i + 1}`).trim() || PALETTE_FALLBACK[i]))
  GOLD = cs.getPropertyValue('--gold').trim() || '#f5c26b'
  INK = cs.getPropertyValue('--bg-0').trim() || '#0b0f1a'
  TEXT2 = cs.getPropertyValue('--text-2').trim() || '#9aa7bd'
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
  // MemoryView 属未迁移页（铁律 6 零结构改动），暂不预填搜索 → 仅跳转；预填归 UI-3b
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

interface Star { x01: number; y01: number; r: number; phase: number }
const stars: Star[] = Array.from({ length: 160 }, (_, i) => ({
  x01: hash01(i, 1), y01: hash01(i, 2), r: 0.3 + hash01(i, 3) * 0.8, phase: hash01(i, 4) * Math.PI * 2,
}))

interface NodePos { x: number; y: number; r: number; angle: number; topic: StarTopic }
interface EdgeParticle { period: number; offset: number; phase: number }
interface NodeSpark { a: number; rad: number; phase: number }
let nodes: NodePos[] = []
let centerR = 30
let maxCount = 1
let edgeParts: EdgeParticle[] = []
let nodeSparks: NodeSpark[][] = []
let hoverIdx = -1 // -1 无；-2 中心

function recomputeLayout() {
  if (!ctx || cssW === 0) return
  const cx = cssW / 2
  const cy = cssH / 2
  const minWH = Math.min(cssW, cssH)
  const r1 = minWH * 0.22
  const r2 = cssW < 900 ? cssW * 0.40 : minWH * 0.38
  maxCount = topics.value.reduce((a, t) => Math.max(a, t.count), 1)
  centerR = Math.min(44, Math.max(26, 26 + 10 * Math.sqrt(total.value / 1000)))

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
    nodes.push({ x: cx + r1 * Math.cos(ang), y: cy + r1 * Math.sin(ang), r: nodeR(t.count), angle: ang, topic: t })
  })
  // 外环等角（起点偏移半步）
  outer.forEach((t, k) => {
    const base = -Math.PI / 2 + Math.PI / Math.max(1, outer.length) + (k * 2 * Math.PI) / Math.max(1, outer.length)
    const jit = (hash01(k + 100, 7) - 0.5) * (8 * Math.PI / 180)
    const ang = base + jit
    nodes.push({ x: cx + r2 * Math.cos(ang), y: cy + r2 * Math.sin(ang), r: nodeR(t.count), angle: ang, topic: t })
  })

  // 边粒子（每主题 1 个）
  edgeParts = nodes.map((_, i) => ({
    period: 8 + hash01(i, 11) * 6,
    offset: hash01(i, 12),
    phase: hash01(i, 13) * Math.PI * 2,
  }))
  // 节点内闪烁粒子（n = 10 + r）
  nodeSparks = nodes.map((n, i) => {
    const cnt = Math.round(10 + n.r)
    return Array.from({ length: cnt }, (_, k) => ({
      a: hash01(i * 64 + k, 21) * Math.PI * 2,
      rad: 0.1 + hash01(i * 64 + k, 22) * 0.8,
      phase: hash01(i * 64 + k, 23) * Math.PI * 2,
    }))
  })
}

function nodeR(count: number): number {
  return Math.min(26, Math.max(9, 9 + 16 * Math.sqrt(count / maxCount)))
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
  const C = ctx // 非空局部引用（forEach 闭包内保留窄化）
  const t = now / 1000
  C.clearRect(0, 0, cssW, cssH)
  const cx = cssW / 2
  const cy = cssH / 2

  // 背景星闪烁
  for (const s of stars) {
    const alpha = reduced ? 0.3 : 0.15 + 0.18 * (1 + Math.sin(t * 0.8 + s.phase))
    C.globalAlpha = Math.max(0.05, alpha)
    C.fillStyle = TEXT2
    C.beginPath()
    C.arc(s.x01 * cssW, s.y01 * cssH, s.r, 0, Math.PI * 2)
    C.fill()
  }
  C.globalAlpha = 1

  // 边：中心 → 主题（线性渐变 + 运动粒子）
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
    // 每边 1 粒子沿边运动
    if (!reduced) {
      const ep = edgeParts[i]
      const prog = ((t / ep.period + ep.offset) % 1)
      const px = cx + (n.x - cx) * prog
      const py = cy + (n.y - cy) * prog
      C.globalAlpha = 0.6
      C.fillStyle = col
      C.beginPath()
      C.arc(px, py, 1.5, 0, Math.PI * 2)
      C.fill()
      C.globalAlpha = 1
    }
  })

  // 节点
  nodes.forEach((n, i) => {
    const col = colorOf(n.topic.color_index)
    const isHover = i === hoverIdx
    const blur = n.r * 1.2 * (isHover ? 1.6 : 1)
    C.save()
    C.shadowBlur = blur
    C.shadowColor = col
    const g = C.createRadialGradient(n.x, n.y, 0, n.x, n.y, n.r)
    g.addColorStop(0, hexA('#ffffff', 0.95))
    g.addColorStop(0.25, hexA(col, 0.85))
    g.addColorStop(0.6, hexA(col, 0.25))
    g.addColorStop(1, hexA(col, 0))
    C.fillStyle = g
    C.beginPath()
    C.arc(n.x, n.y, n.r, 0, Math.PI * 2)
    C.fill()
    C.restore()

    // 大簇轨道环
    if (n.topic.count >= 0.4 * maxCount) {
      C.strokeStyle = hexA(col, 0.18)
      C.lineWidth = 1
      C.beginPath()
      C.arc(n.x, n.y, n.r * 1.5, 0, Math.PI * 2)
      C.stroke()
    }

    // 节点内闪烁粒子
    if (!reduced) {
      for (const sp of nodeSparks[i]) {
        const a = 0.3 + 0.7 * (0.5 + 0.5 * Math.sin(t * 1.3 + sp.phase))
        C.globalAlpha = a
        C.fillStyle = col
        C.beginPath()
        C.arc(n.x + Math.cos(sp.a) * n.r * sp.rad, n.y + Math.sin(sp.a) * n.r * sp.rad, 0.8, 0, Math.PI * 2)
        C.fill()
      }
      C.globalAlpha = 1
    }
  })

  // 中心金球
  C.save()
  C.shadowBlur = centerR * 1.4
  C.shadowColor = GOLD
  const cg = C.createRadialGradient(cx, cy, 0, cx, cy, centerR)
  cg.addColorStop(0, hexA('#ffffff', 0.95))
  cg.addColorStop(0.3, hexA(GOLD, 0.9))
  cg.addColorStop(0.7, hexA(GOLD, 0.35))
  cg.addColorStop(1, hexA(GOLD, 0))
  C.fillStyle = cg
  C.beginPath()
  C.arc(cx, cy, centerR, 0, Math.PI * 2)
  C.fill()
  C.restore()
  // 中心轨道环
  C.strokeStyle = hexA(GOLD, 0.22)
  C.lineWidth = 1
  C.beginPath()
  C.arc(cx, cy, centerR * 1.6, 0, Math.PI * 2)
  C.stroke()

  // 中心标签
  C.textAlign = 'center'
  C.textBaseline = 'top'
  const labelY = cy + centerR + 10
  C.font = '600 16px sans-serif'
  C.strokeStyle = hexA(INK, 0.9)
  C.lineWidth = 3
  C.strokeText('记忆中枢', cx, labelY)
  C.fillStyle = GOLD
  C.fillText('记忆中枢', cx, labelY)
  C.font = '12px monospace'
  C.fillStyle = TEXT2
  C.fillText(`${total.value.toLocaleString('zh-CN')} 条记忆`, cx, labelY + 22)

  // 主题标签（节点外侧，按角度对齐）
  nodes.forEach((n, i) => {
    const col = colorOf(n.topic.color_index)
    const cosA = Math.cos(n.angle)
    let align: CanvasTextAlign = 'center'
    let lx = n.x
    if (cosA > 0.2) { align = 'left'; lx = n.x + n.r + 10 }
    else if (cosA < -0.2) { align = 'right'; lx = n.x - n.r - 10 }
    else { lx = n.x; }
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
    // 按对齐锚点换算左基准（统一以 textAlign='left' 分段绘制）
    let x0 = lx
    if (align === 'center') x0 = lx - total2 / 2
    else if (align === 'right') x0 = lx - total2
    C.textAlign = 'left'
    // 先整串深色晕（strokeText halo）再分段填色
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
      <UiSelect v-model="chatFilter" class="sel" :items="[
        { label: '全部会话', value: '' },
        ...chats.map((c) => ({ label: c, value: c })),
      ]" @change="onFilter" />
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
          <span v-for="c in drawerTopic.chats" :key="c" class="chip">{{ c }}</span>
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
.toolbar { display: flex; align-items: center; gap: 10px; margin-bottom: 12px; }
.count { font-size: var(--font-13); color: var(--text-2); }
.stage { position: relative; flex: 1; min-height: 520px; }
.canvas-wrap { position: absolute; inset: 0; border-radius: var(--r-lg); overflow: hidden;
  background: radial-gradient(ellipse at 50% 42%, #131a2b 0%, var(--bg-0) 72%); }
.empty {
  position: absolute; inset: 0; display: grid; place-items: center;
  font-size: var(--font-13); color: var(--text-3); pointer-events: none;
}
.drawer-body { padding-top: 6px; }
.d-title { font-size: 18px; font-weight: 600; margin: 4px 0 14px; }
.d-chips { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 4px; }
.d-samples { list-style: none; margin: 6px 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
.d-samples li {
  font-size: var(--font-13); color: var(--text-1); background: var(--bg-2);
  border: 1px solid var(--border); border-radius: var(--r-md); padding: 8px 10px; line-height: 1.6;
}
.d-samples li .cc-chat { color: var(--text-2); }
.d-samples li .cc-num { float: right; font-family: var(--font-mono); color: var(--accent); }
.d-foot { margin-top: 16px; display: flex; justify-content: flex-end; }
</style>
