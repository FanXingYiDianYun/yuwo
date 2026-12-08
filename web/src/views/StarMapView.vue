<script setup lang="ts">
// UI-3b E24 光球/粒子/轨道 + UI-3c A17 二级探索：
// 状态机 overview/focus(topicIdx)；点击主题 → 镜头动画 600ms ease（中心移到该节点、scale 1.6）；
// 该主题 samples（≤8）作为子节点环绕展开（环半径 70~90，淡入 + 从父节点飞出）；父→子细边；
// 其他主题 alpha 降至 .15；顶部面包屑「记忆中枢 / {label}」+「返回全景」按钮 + Esc + 点空白返回；
// 子节点点击 → AppDrawer 显示该条全文（来源/时间）；子节点标签截 12 字；帧预算 ≤1500；reduced-motion 直接切换。
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { getMemories, getMemoryGraph, type MemoryItem, type StarTopic } from '../api'
import AppDrawer from '../components/AppDrawer.vue'
import UiSelect from '../components/UiSelect.vue'

const router = useRouter()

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
const sampleItems = ref<Record<number, MemoryItem[]>>({}) // topicIdx → 该簇记忆条目（用于子节点来源/时间）
const empty = computed(() => total.value === 0 && !loading.value)

async function loadChats() {
  try {
    const r = await getMemories(undefined, 500, 0)
    const set = new Set<string>()
    const counts: Record<string, number> = {}
    for (const m of r.items) { set.add(m.chat_id); counts[m.chat_id] = (counts[m.chat_id] ?? 0) + 1 }
    chats.value = Array.from(set).sort()
    chatCounts.value = counts
    // 按 sample（content 前 60 字）建立 → 条目索引，供子节点抽屉取来源/时间
    const idx: Record<number, MemoryItem[]> = {}
    topics.value.forEach((t, ti) => {
      idx[ti] = []
      for (const s of t.samples) {
        const hit = r.items.find((m) => m.content.slice(0, 60) === s)
        if (hit) idx[ti].push(hit)
      }
    })
    sampleItems.value = idx
  } catch { /* toast 已提示 */ }
}

async function load() {
  loading.value = true
  try {
    const g = await getMemoryGraph(12, chatFilter.value || undefined)
    total.value = g.total
    topics.value = g.topics
    backToOverview()
    await loadChats()
    recomputeLayout()
    drawStatic()
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

// ---------- 抽屉 ----------
const drawerOpen = ref(false)
const drawerCenter = ref(false)
const drawerChild = ref<{ topicIdx: number; sampleIdx: number } | null>(null)

function openCenter() {
  drawerCenter.value = true
  drawerChild.value = null
  drawerOpen.value = true
}
function openChild(topicIdx: number, sampleIdx: number) {
  drawerCenter.value = false
  drawerChild.value = { topicIdx, sampleIdx }
  drawerOpen.value = true
}
function closeDrawer() { drawerOpen.value = false }
function viewInMemory() {
  closeDrawer()
  router.push('/persona/memory')
}
const colorOf = (i: number) => PALETTE[((i % 12) + 12) % 12]
function childSampleText(): string {
  if (!drawerChild.value) return ''
  const t = topics.value[drawerChild.value.topicIdx]
  return t?.samples[drawerChild.value.sampleIdx] ?? ''
}
function childSource(): string {
  if (!drawerChild.value) return ''
  const arr = sampleItems.value[drawerChild.value.topicIdx] ?? []
  return arr[drawerChild.value.sampleIdx]?.chat_id ?? ''
}
function childTime(): string {
  if (!drawerChild.value) return '--'
  const arr = sampleItems.value[drawerChild.value.topicIdx] ?? []
  const ts = arr[drawerChild.value.sampleIdx]?.last_hit_at
  if (!ts) return '--'
  const d = new Date(ts * 1000)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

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

function hash01(i: number, salt: number): number {
  let h = (i * 374761393 + salt * 668265263) | 0
  h = (h ^ (h >>> 13)) * 1274126177 | 0
  h = h ^ (h >>> 16)
  return (h >>> 0) / 4294967295
}

interface NodePos { x: number; y: number; r: number; angle: number; phase: number; topic: StarTopic }
interface NodeSpark { a: number; rad: number; size: number; period: number; phase: number }
interface EdgeParticle { period: number; offset: number }
interface Ring { radius: number; omega: number; angle0: number; squash: number }
interface NodeMeta { sparks: NodeSpark[]; edge: EdgeParticle[]; rings: Ring[] }
interface ChildNode { x: number; y: number; fx: number; fy: number; r: number; topicIdx: number; sampleIdx: number; label: string }

let nodes: NodePos[] = []
let nodeMeta: NodeMeta[] = []
let centerR = 30
let centerPhase = 0
let centerRings: Ring[] = []
let maxCount = 1
let hoverIdx = -1 // -1 无；-2 中心

// ---------- A17 二级探索状态机 ----------
type ViewMode = 'overview' | 'focus'
const viewMode = ref<ViewMode>('overview')
const focusIdx = ref(-1)
const focusLabel = ref('')
let childNodes: ChildNode[] = []
// 相机（世界坐标 → 屏幕）：cam.x/y = 世界中心，cam.scale = 缩放
let cam = { x: 0, y: 0, scale: 1 }
let camFrom = { x: 0, y: 0, scale: 1 }
let camTo = { x: 0, y: 0, scale: 1 }
let camAnimStart = 0
let camAnimating = false
let camP = 0 // 焦点进度（0 全景 ↔ 1 聚焦）
const CAM_ANIM_MS = 800 // R7④：聚焦过渡 800ms easeOutCubic（上轮 600ms 偏硬）

// ---------- R7 相机交互（拖拽平移 + 惯性 / 滚轮阻尼缩放 / 帧预算） ----------
const ZOOM_MIN = 0.6
const ZOOM_MAX = 2.4
const ZOOM_LERP = 0.12        // 每帧 lerp 系数（R7③）
const INERTIA_DECAY = 0.94    // 每帧速度衰减（R7②）
const INERTIA_STOP = 0.05     // <0.05 世界 px/帧 → 停止
const DRAG_SUPPRESS_PX = 4    // 拖动距离 >4px 判定拖拽（抑制误触发点击）
const PRIMITIVES_BUDGET = 1500 // R7⑦ 帧预算
let scaleTarget = 1
let dragging = false
let dragMoved = false
let dragStart = { x: 0, y: 0 }
let lastPointer = { x: 0, y: 0 }
const velHist: { t: number; x: number; y: number }[] = []
let inertVX = 0
let inertVY = 0
let inertLast = 0
let primBudget = PRIMITIVES_BUDGET // 每帧重置
function spendPrim(n: number): boolean {
  primBudget -= n
  return primBudget > 0
}
// 子节点悬浮 tooltip（R7⑤：全文浮层 div）
const tip = ref<{ x: number; y: number; text: string } | null>(null)

function onWheel(e: WheelEvent) {
  if (reduced) return
  e.preventDefault()
  const f = Math.exp(-e.deltaY * 0.0015)
  scaleTarget = Math.max(ZOOM_MIN, Math.min(ZOOM_MAX, scaleTarget * f))
  camAnimating = false // 滚轮接管：取消焦点动画/惯性
  inertVX = 0
  inertVY = 0
}
function onPointerDown(e: PointerEvent) {
  if (reduced) return
  dragging = true
  dragMoved = false
  dragStart = { x: e.clientX, y: e.clientY }
  lastPointer = { x: e.clientX, y: e.clientY }
  velHist.length = 0
  velHist.push({ t: performance.now(), x: cam.x, y: cam.y })
  inertVX = 0
  inertVY = 0
  camAnimating = false
  tip.value = null
  canvas?.setPointerCapture?.(e.pointerId)
}
function onPointerMove(e: PointerEvent) {
  if (!dragging) return
  const dx = e.clientX - lastPointer.x
  const dy = e.clientY - lastPointer.y
  cam.x -= dx / cam.scale
  cam.y -= dy / cam.scale
  lastPointer = { x: e.clientX, y: e.clientY }
  if (Math.hypot(e.clientX - dragStart.x, e.clientY - dragStart.y) > DRAG_SUPPRESS_PX) {
    dragMoved = true
    hoverIdx = -1
  }
  const now = performance.now()
  velHist.push({ t: now, x: cam.x, y: cam.y })
  if (velHist.length > 3) velHist.shift() // 近 3 帧速度采样
}
function onPointerUp(e: PointerEvent) {
  if (!dragging) return
  dragging = false
  canvas?.releasePointerCapture?.(e.pointerId)
  // 释放惯性：速度 = 采样窗口内世界位移 / 时间
  const a = velHist[0]
  const b = velHist[velHist.length - 1]
  if (a && b && b.t > a.t) {
    inertVX = (b.x - a.x) / (b.t - a.t) // 世界 px/ms
    inertVY = (b.y - a.y) / (b.t - a.t)
    inertLast = performance.now()
  }
}

function buildChildren(ti: number) {
  const p = nodes[ti]
  if (!p) { childNodes = []; return }
  const samples = p.topic.samples.slice(0, 8)
  childNodes = samples.map((s, k) => {
    const nc = samples.length
    const a = -Math.PI / 2 + (k * 2 * Math.PI) / Math.max(1, nc)
    const ringR = 70 + hash01(ti * 10 + k, 51) * 20 // 70~90
    return {
      x: p.x, y: p.y, // 起点 = 父节点（飞出）
      fx: p.x + Math.cos(a) * ringR,
      fy: p.y + Math.sin(a) * ringR,
      r: 6,
      topicIdx: ti,
      sampleIdx: k,
      label: [...s].slice(0, 12).join('') + (s.length > 12 ? '…' : ''),
    }
  })
}

function focusTopic(ti: number) {
  if (ti < 0 || ti >= nodes.length) return
  viewMode.value = 'focus'
  focusIdx.value = ti
  focusLabel.value = nodes[ti].topic.label
  buildChildren(ti)
  startCam({ x: nodes[ti].x, y: nodes[ti].y, scale: 1.6 }, true)
}
function backToOverview() {
  if (viewMode.value === 'overview' && focusIdx.value === -1) return
  viewMode.value = 'overview'
  focusIdx.value = -1
  focusLabel.value = ''
  childNodes = []
  startCam({ x: cssW / 2, y: cssH / 2, scale: 1 }, false)
}
function startCam(to: { x: number; y: number; scale: number }, isFocus: boolean) {
  camFrom = { ...cam }
  camTo = to
  scaleTarget = to.scale
  inertVX = 0
  inertVY = 0
  if (reduced) {
    cam = { ...to }
    camP = isFocus ? 1 : 0
    return
  }
  camAnimStart = performance.now()
  camAnimating = true
  // camP：focus 0→1；overview 1→0
  camP = isFocus ? 0 : 1
}
function easeOutCubic(p: number): number {
  return 1 - Math.pow(1 - p, 3)
}
function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape' && viewMode.value === 'focus') backToOverview()
}

function recomputeLayout() {
  if (!ctx || cssW === 0) return
  const cx = cssW / 2
  const cy = cssH / 2
  const minWH = Math.min(cssW, cssH)
  const r1 = minWH * 0.22
  const r2 = cssW < 900 ? cssW * 0.40 : minWH * 0.38
  maxCount = topics.value.reduce((a, t) => Math.max(a, t.count), 1)
  centerR = Math.min(48, Math.max(30, 30 + 18 * Math.sqrt(total.value / 1000)))
  centerPhase = hash01(0, 31) * Math.PI * 2
  centerRings = [
    { radius: 1.55, omega: 0.2, angle0: 0, squash: 0.45 },
    { radius: 1.95, omega: -0.15, angle0: Math.PI / 3, squash: 0.4 },
  ]
  cam = { x: cx, y: cy, scale: 1 }
  camFrom = { ...cam }
  camTo = { ...cam }

  const ts = topics.value
  const n1 = Math.min(6, ts.length)
  const inner = ts.slice(0, n1)
  const outer = ts.slice(n1)

  nodes = []
  inner.forEach((t, k) => {
    const base = -Math.PI / 2 + (k * 2 * Math.PI) / Math.max(1, n1)
    const jit = (hash01(k, 7) - 0.5) * (8 * Math.PI / 180)
    const ang = base + jit
    const r = Math.min(34, Math.max(12, 12 + 22 * Math.sqrt(t.count / maxCount)))
    nodes.push({ x: cx + r1 * Math.cos(ang), y: cy + r1 * Math.sin(ang), r, angle: ang, phase: hash01(k, 5) * Math.PI * 2, topic: t })
  })
  outer.forEach((t, k) => {
    const base = -Math.PI / 2 + Math.PI / Math.max(1, outer.length) + (k * 2 * Math.PI) / Math.max(1, outer.length)
    const jit = (hash01(k + 100, 7) - 0.5) * (8 * Math.PI / 180)
    const ang = base + jit
    const r = Math.min(34, Math.max(12, 12 + 22 * Math.sqrt(t.count / maxCount)))
    nodes.push({ x: cx + r2 * Math.cos(ang), y: cy + r2 * Math.sin(ang), r, angle: ang, phase: hash01(k + 100, 5) * Math.PI * 2, topic: t })
  })

  nodeMeta = nodes.map((n, i) => {
    const cnt = Math.round(24 + n.r)
    const sparks: NodeSpark[] = Array.from({ length: cnt }, (_, k) => ({
      a: hash01(i * 128 + k, 21) * Math.PI * 2,
      rad: 0.08 + hash01(i * 128 + k, 22) * 0.88,
      size: 1.6 + hash01(i * 128 + k, 24) * 0.8,
      period: 0.9 + hash01(i * 128 + k, 25) * 0.5,
      phase: hash01(i * 128 + k, 23) * Math.PI * 2,
    }))
    const nP = 3 + Math.floor(hash01(i, 41) * 3)
    const edge: EdgeParticle[] = Array.from({ length: nP }, (_, k) => ({
      period: 3 + hash01(i * 8 + k, 42) * 2,
      offset: hash01(i * 8 + k, 43),
    }))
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
  const C = ctx
  const t = now / 1000
  primBudget = PRIMITIVES_BUDGET // R7⑦：每帧重置图元预算

  // 相机插值（R7④ 800ms easeOutCubic）+ R7② 拖拽惯性 + R7③ 滚轮阻尼 lerp
  if (camAnimating) {
    const p = Math.min(1, (now - camAnimStart) / CAM_ANIM_MS)
    const e = easeOutCubic(p)
    cam.x = camFrom.x + (camTo.x - camFrom.x) * e
    cam.y = camFrom.y + (camTo.y - camFrom.y) * e
    cam.scale = camFrom.scale + (camTo.scale - camFrom.scale) * e
    camP = viewMode.value === 'focus' ? e : 1 - e
    if (p >= 1) camAnimating = false
  } else if (!dragging) {
    // R7② 惯性（速度 0.94/帧衰减，<0.05 停止）
    if (Math.abs(inertVX) > INERTIA_STOP || Math.abs(inertVY) > INERTIA_STOP) {
      const dt = Math.max(1, now - inertLast)
      inertVX *= INERTIA_DECAY
      inertVY *= INERTIA_DECAY
      cam.x -= inertVX * dt
      cam.y -= inertVY * dt
      inertLast = now
      if (Math.abs(inertVX) <= INERTIA_STOP && Math.abs(inertVY) <= INERTIA_STOP) { inertVX = 0; inertVY = 0 }
    }
    // R7③ 滚轮缩放阻尼（每帧 lerp 0.12 逼近目标）
    if (Math.abs(cam.scale - scaleTarget) > 0.001) {
      cam.scale += (scaleTarget - cam.scale) * ZOOM_LERP
      if (Math.abs(cam.scale - scaleTarget) <= 0.001) cam.scale = scaleTarget
    }
  }

  C.setTransform(dpr, 0, 0, dpr, 0, 0)
  C.clearRect(0, 0, cssW, cssH)
  // 相机变换：世界 → 屏幕
  C.translate(cssW / 2, cssH / 2)
  C.scale(cam.scale, cam.scale)
  C.translate(-cam.x, -cam.y)

  const focused = viewMode.value === 'focus' && focusIdx.value >= 0
  const dimAlpha = focused ? 0.15 : 1

  // 中心金球 + 双轨道环（overview 中心 / focus 时作为父节点背景）
  {
    const cx0 = cssW / 2
    const cy0 = cssH / 2
    const breath = reduced ? 1 : 1 + 0.06 * Math.sin(t * 1.2 + centerPhase)
    const rr = centerR * breath
    const ca = focused ? 0.15 : 1
    C.save()
    C.globalAlpha = ca
    C.shadowBlur = rr * 2.2 * (reduced ? 1 : 1 + 0.2 * Math.sin(t * 1.2 + centerPhase)) // R7① ≥2.2×r
    C.shadowColor = GOLD
    const cg = C.createRadialGradient(cx0, cy0, 0, cx0, cy0, rr)
    cg.addColorStop(0, hexA('#ffffff', 0.95))
    cg.addColorStop(0.3, hexA(GOLD, 0.9))
    cg.addColorStop(0.7, hexA(GOLD, 0.3))
    cg.addColorStop(1, hexA(GOLD, 0))
    C.fillStyle = cg
    C.beginPath()
    C.arc(cx0, cy0, rr, 0, Math.PI * 2)
    C.fill()
    // R7① 第二层 halo（外圈 r×1.6，alpha .12）
    const hg = C.createRadialGradient(cx0, cy0, rr * 0.6, cx0, cy0, rr * 1.6)
    hg.addColorStop(0, hexA(GOLD, 0.12))
    hg.addColorStop(1, hexA(GOLD, 0))
    C.fillStyle = hg
    C.beginPath()
    C.arc(cx0, cy0, rr * 1.6, 0, Math.PI * 2)
    C.fill()
    C.restore()
    for (const ring of centerRings) {
      const a = reduced ? ring.angle0 : ring.angle0 + t * ring.omega
      C.strokeStyle = hexA(GOLD, 0.22 * ca)
      C.lineWidth = 1
      C.beginPath()
      C.ellipse(cx0, cy0, rr * ring.radius, rr * ring.radius * ring.squash, a, 0, Math.PI * 2)
      C.stroke()
    }
    // 中心标签（overview 才显）
    if (!focused) {
      C.textAlign = 'center'
      C.textBaseline = 'top'
      const labelY = cy0 + centerR + 12
      C.font = '600 16px sans-serif'
      C.strokeStyle = hexA(INK, 0.9)
      C.lineWidth = 3
      C.strokeText('记忆中枢', cx0, labelY)
      C.fillStyle = GOLD
      C.fillText('记忆中枢', cx0, labelY)
      C.font = '12px monospace'
      C.fillStyle = TEXT2
      C.fillText(`${total.value.toLocaleString('zh-CN')} 条记忆`, cx0, labelY + 22)
    }
  }

  // 主题节点
  nodes.forEach((n, i) => {
    const col = colorOf(n.topic.color_index)
    const isFocus = i === focusIdx.value
    const isHover = i === hoverIdx
    const nodeAlpha = focused ? (isFocus ? 1 : dimAlpha) : 1
    // 中心→主题 边（focus 时仅画聚焦主题那条，其余淡出）
    if (!focused || isFocus) {
      const cx0 = cssW / 2
      const cy0 = cssH / 2
      const ea = isFocus ? 1 : dimAlpha
      const grad = C.createLinearGradient(cx0, cy0, n.x, n.y)
      grad.addColorStop(0, hexA(col, 0.35 * ea))
      grad.addColorStop(1, hexA(col, 0.08 * ea))
      C.strokeStyle = grad
      C.lineWidth = 1
      C.beginPath()
      C.moveTo(cx0, cy0)
      C.lineTo(n.x, n.y)
      C.stroke()
      if (!reduced && isFocus) {
        const dx = n.x - cx0
        const dy = n.y - cy0
        const len = Math.hypot(dx, dy) || 1
        const ux = dx / len
        const uy = dy / len
        for (const ep of nodeMeta[i].edge) {
          const prog = ((t / ep.period + ep.offset) % 1)
          const px = cx0 + dx * prog
          const py = cy0 + dy * prog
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
    }
    // 光球 + 呼吸
    const breath = reduced ? 1 : 1 + 0.06 * Math.sin(t * 1.2 + n.phase)
    const rr = n.r * breath
    const blur = n.r * 2.2 * (reduced ? 1 : 1 + 0.2 * Math.sin(t * 1.2 + n.phase)) * (isHover ? 1.6 : 1) // R7① ≥2.2×r
    C.save()
    C.globalAlpha = nodeAlpha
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
    // R7① 第二层 halo（外圈 r×1.6，alpha .12）
    const ngh = C.createRadialGradient(n.x, n.y, rr * 0.5, n.x, n.y, rr * 1.6)
    ngh.addColorStop(0, hexA(col, 0.12))
    ngh.addColorStop(1, hexA(col, 0))
    C.fillStyle = ngh
    C.beginPath()
    C.arc(n.x, n.y, rr * 1.6, 0, Math.PI * 2)
    C.fill()
    C.restore()
    // R7⑥ 聚焦态：父节点环高亮（双环金边）
    if (isFocus) {
      C.save()
      C.globalAlpha = nodeAlpha
      C.strokeStyle = hexA('#ffffff', 0.5)
      C.lineWidth = 1.5
      C.beginPath()
      C.arc(n.x, n.y, rr + 6, 0, Math.PI * 2)
      C.stroke()
      C.strokeStyle = hexA(GOLD, 0.4)
      C.lineWidth = 1
      C.beginPath()
      C.arc(n.x, n.y, rr + 11, 0, Math.PI * 2)
      C.stroke()
      C.restore()
    }
    // 椭圆轨道环
    for (const ring of nodeMeta[i].rings) {
      const a = reduced ? ring.angle0 : ring.angle0 + t * ring.omega
      C.strokeStyle = hexA(col, 0.22 * nodeAlpha)
      C.lineWidth = 1
      C.beginPath()
      C.ellipse(n.x, n.y, rr * ring.radius, rr * ring.radius * ring.squash, a, 0, Math.PI * 2)
      C.stroke()
    }
    // 内部闪烁（R7⑦ 帧预算：超限停画，视觉降级不崩帧）
    if (!reduced && !focused) {
      for (const sp of nodeMeta[i].sparks) {
        if (!spendPrim(1)) break
        const alpha = 0.3 + 0.7 * (0.5 + 0.5 * Math.sin((Math.PI * 2 * t) / sp.period + sp.phase))
        C.globalAlpha = alpha
        C.fillStyle = col
        C.beginPath()
        C.arc(n.x + Math.cos(sp.a) * rr * sp.rad, n.y + Math.sin(sp.a) * rr * sp.rad, sp.size, 0, Math.PI * 2)
        C.fill()
      }
      C.globalAlpha = 1
    }
    // 主题标签
    const col2 = col
    const cosA = Math.cos(n.angle)
    let align: CanvasTextAlign = 'center'
    let lx = n.x
    if (cosA > 0.2) { align = 'left'; lx = n.x + n.r + 10 }
    else if (cosA < -0.2) { align = 'right'; lx = n.x - n.r - 10 }
    else { lx = n.x }
    const ly = n.y + (cosA > 0.2 || cosA < -0.2 ? 4 : (Math.sin(n.angle) > 0 ? n.r + 8 : -n.r - 20))
    const size = isHover ? 14 : 13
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
    C.globalAlpha = nodeAlpha
    C.font = `500 ${size}px sans-serif`
    C.strokeStyle = hexA(INK, 0.9)
    C.lineWidth = 3
    C.strokeText(label, x0, ly)
    C.font = `${size}px monospace`
    C.strokeText(cntStr, x0 + wLabel, ly)
    C.fillStyle = col2
    C.font = `500 ${size}px sans-serif`
    C.fillText(label, x0, ly)
    C.fillStyle = TEXT2
    C.font = `${size}px monospace`
    C.fillText(cntStr, x0 + wLabel, ly)
    C.globalAlpha = 1

    // A17 子节点（聚焦主题 samples 环绕展开，淡入 + 从父节点飞出）
    // R7⑥ 入场交错 40ms/个 + 父→子二次贝塞尔；R7⑤ 标签两行折行 + pill 底 + hover tooltip
    if (isFocus && childNodes.length) {
      const parent = n
      childNodes.forEach((cn, k) => {
        // R7⑥ 交错：每个子节点入场延迟 k*40ms（easeOutCubic，起点晚 120ms 让父镜头先动）
        const localP = reduced ? 1 : Math.max(0, Math.min(1, (now - camAnimStart - 120 - k * 40) / 500))
        const cP = easeOutCubic(localP) * camP
        // 飞出插值
        const cx = parent.x + (cn.fx - parent.x) * cP
        const cy = parent.y + (cn.fy - parent.y) * cP
        // 父→子 二次贝塞尔（R7⑥；控制点向父侧外扩，弧线柔和）
        if (cP > 0.02 && spendPrim(2)) {
          const mx = (parent.x + cx) / 2 + (parent.y - cy) * 0.18
          const my = (parent.y + cy) / 2 - (parent.x - cx) * 0.18
          C.strokeStyle = hexA(col, 0.3 * cP)
          C.lineWidth = 1
          C.beginPath()
          C.moveTo(parent.x, parent.y)
          C.quadraticCurveTo(mx, my, cx, cy)
          C.stroke()
        }
        // 子节点光球（R7① 辉光 ≥2.2r + halo）
        C.save()
        C.globalAlpha = cP
        C.shadowBlur = cn.r * 2.2
        C.shadowColor = col
        const cg = C.createRadialGradient(cx, cy, 0, cx, cy, cn.r + 3)
        cg.addColorStop(0, hexA('#ffffff', 0.9))
        cg.addColorStop(0.4, hexA(col, 0.85))
        cg.addColorStop(1, hexA(col, 0))
        C.fillStyle = cg
        C.beginPath()
        C.arc(cx, cy, cn.r + 3, 0, Math.PI * 2)
        C.fill()
        C.restore()
        // 子节点标签（R7⑤：两行折行 measureText + 深色 pill 底 rgba(11,15,26,.72) 圆角 6）
        if (cP > 0.05 && spendPrim(3)) {
          drawChildLabel(C, cn, cx + cn.r + 6, cy, cP, col)
        }
        C.globalAlpha = 1
        // 命中用：缓存子节点当前位置（含交错进度，点击早于入场完成仍可命中最终位）
        childNodes[k].x = cx
        childNodes[k].y = cy
      })
    }
  })

  ;(window as unknown as Record<string, number>).__smFrames =
    ((window as unknown as Record<string, number>).__smFrames ?? 0) + 1
}

// R7⑤：子节点标签——两行折行（measureText 按 12 字上限切两行）+ 深色 pill 底（rgba(11,15,26,.72) 圆角 6）
function drawChildLabel(C: CanvasRenderingContext2D, cn: ChildNode, x: number, y: number, alpha: number, col: string) {
  const L = cn.label // 已截 12 字 + 「…」
  const mid = Math.ceil([...L].length / 2)
  const chars = [...L]
  const l1 = chars.slice(0, mid).join('')
  const l2 = chars.slice(mid).join('')
  const lines = l2 ? [l1, l2] : [l1]
  C.save()
  C.globalAlpha = alpha
  C.font = '500 11px sans-serif'
  C.textAlign = 'left'
  C.textBaseline = 'top'
  const lh = 13
  const w = Math.max(C.measureText(l1).width, l2 ? C.measureText(l2).width : 0) + 12
  const h = lines.length * lh + 8
  // 深色 pill 底
  C.fillStyle = 'rgba(11, 15, 26, 0.72)'
  roundRect(C, x - 6, y - h / 2, w, h, 6)
  C.fill()
  C.strokeStyle = hexA(col, 0.4)
  C.lineWidth = 1
  roundRect(C, x - 6, y - h / 2, w, h, 6)
  C.stroke()
  C.fillStyle = '#E5EAF2'
  lines.forEach((ln, i) => C.fillText(ln, x, y - h / 2 + 4 + i * lh))
  C.restore()
}
function roundRect(C: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  C.beginPath()
  C.moveTo(x + r, y)
  C.arcTo(x + w, y, x + w, y + h, r)
  C.arcTo(x + w, y + h, x, y + h, r)
  C.arcTo(x, y + h, x, y, r)
  C.arcTo(x, y, x + w, y, r)
  C.closePath()
}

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
  if (reduced) { drawStatic(); return }
  if (!document.hidden) draw(now)
  raf = requestAnimationFrame(loop)
}
function onVisibility() {
  if (document.hidden) cancelAnimationFrame(raf)
  else if (!reduced) raf = requestAnimationFrame(loop)
}

// ---------- 命中测试（屏幕坐标 → 世界坐标） ----------
function screenToWorld(sx: number, sy: number) {
  return { x: (sx - cssW / 2) / cam.scale + cam.x, y: (sy - cssH / 2) / cam.scale + cam.y }
}
type Hit = { type: 'child'; idx: number } | { type: 'node'; idx: number } | { type: 'center' } | { type: 'blank' }
function hitTest(e: MouseEvent): Hit {
  if (!canvas) return { type: 'blank' }
  const rect = canvas.getBoundingClientRect()
  const sx = e.clientX - rect.left
  const sy = e.clientY - rect.top
  const w = screenToWorld(sx, sy)
  // 子节点（仅聚焦时）
  if (viewMode.value === 'focus') {
    for (let i = 0; i < childNodes.length; i++) {
      const c = childNodes[i]
      if (Math.hypot(w.x - c.x, w.y - c.y) <= c.r + 8) return { type: 'child', idx: i }
    }
  }
  for (let i = 0; i < nodes.length; i++) {
    const n = nodes[i]
    if (Math.hypot(w.x - n.x, w.y - n.y) <= n.r + 6) return { type: 'node', idx: i }
  }
  if (viewMode.value === 'overview') {
    if (Math.hypot(w.x - cssW / 2, w.y - cssH / 2) <= centerR + 6) return { type: 'center' }
  }
  return { type: 'blank' }
}
function onMove(e: MouseEvent) {
  if (dragging) { tip.value = null; return } // 拖拽中不显 tooltip
  const hit = hitTest(e)
  const idx = hit.type === 'node' ? hit.idx : -1
  if (idx !== hoverIdx) {
    hoverIdx = idx
    if (canvas) canvas.style.cursor = idx === -1 && hit.type !== 'child' ? 'default' : 'pointer'
    if (reduced) drawStatic()
  }
  // R7⑤：子节点 hover → 全文 tooltip（浮层 div）
  if (hit.type === 'child') {
    const rect = canvas!.getBoundingClientRect()
    const c = childNodes[hit.idx]
    const t = topics.value[c.topicIdx]
    const full = t?.samples[c.sampleIdx] ?? ''
    tip.value = {
      x: e.clientX - rect.left,
      y: e.clientY - rect.top,
      text: full,
    }
  } else {
    tip.value = null
  }
}
function onClick(e: MouseEvent) {
  if (dragMoved) { dragMoved = false; return } // R7②：拖动 >4px 已判定拖拽，抑制误触发点击
  const hit = hitTest(e)
  if (hit.type === 'child') openChild(hit.idx >= 0 ? childNodes[hit.idx].topicIdx : 0, hit.idx)
  else if (hit.type === 'node') focusTopic(hit.idx)
  else if (hit.type === 'center') openCenter()
  else {
    if (viewMode.value === 'focus') backToOverview()
    else closeDrawer()
  }
}

function onFilter() { load() }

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
  // R7 相机交互：指针拖拽平移 + 滚轮缩放
  canvas.addEventListener('pointerdown', onPointerDown)
  canvas.addEventListener('pointermove', onPointerMove)
  canvas.addEventListener('pointerup', onPointerUp)
  canvas.addEventListener('pointercancel', onPointerUp)
  canvas.addEventListener('wheel', onWheel, { passive: false })
  document.addEventListener('visibilitychange', onVisibility)
  window.addEventListener('keydown', onKey)
  await loadChats()
  await load()
  raf = requestAnimationFrame(loop)
})
onUnmounted(() => {
  cancelAnimationFrame(raf)
  ro?.disconnect()
  document.removeEventListener('visibilitychange', onVisibility)
  window.removeEventListener('keydown', onKey)
  if (canvas) {
    canvas.removeEventListener('mousemove', onMove)
    canvas.removeEventListener('click', onClick)
    canvas.removeEventListener('pointerdown', onPointerDown)
    canvas.removeEventListener('pointermove', onPointerMove)
    canvas.removeEventListener('pointerup', onPointerUp)
    canvas.removeEventListener('pointercancel', onPointerUp)
    canvas.removeEventListener('wheel', onWheel)
  }
  canvas = null
  ctx = null
})
</script>

<template>
  <div class="starmap">
    <div class="head">
      <div class="eyebrow">MEMORY · CONSTELLATION</div>
      <h1 class="page-title">记忆星图</h1>
      <div class="hint">每个光点是一个主题，大小 = 记忆条数；点击主题放大看记忆片段，再点子节点看全文。</div>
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

    <!-- A17 面包屑（聚焦时） -->
    <div v-if="viewMode === 'focus'" class="focus-bar">
      <span class="crumb">记忆中枢 <i>/</i> <b>{{ focusLabel }}</b></span>
      <button class="btn btn-secondary back" @click="backToOverview">返回全景</button>
    </div>

    <div class="stage">
      <div ref="el" class="canvas-wrap"></div>
      <div v-if="empty" class="empty">还没有记忆，和机器人聊几句再来</div>
      <!-- R7⑤：子节点悬浮全文 tooltip（浮层 div，跟随指针，不遮挡命中） -->
      <div v-if="tip" class="sm-tip" :style="{ left: tip.x + 'px', top: tip.y + 'px' }">{{ tip.text }}</div>
    </div>

    <AppDrawer :open="drawerOpen" @close="closeDrawer">
      <!-- 子节点抽屉：单条全文 + 来源 + 时间 -->
      <div v-if="drawerChild" class="drawer-body">
        <div class="eyebrow">MEMORY · SINGLE</div>
        <h2 class="d-title" :style="{ color: colorOf(topics[drawerChild.topicIdx]?.color_index ?? 0) }">
          {{ topics[drawerChild.topicIdx]?.label }} · 片段
        </h2>
        <div class="single-text">{{ childSampleText() }}</div>
        <div class="hint">来源 / 时间</div>
        <div class="d-meta">
          <span class="tc">{{ childSource() || '（会话）' }}</span>
          <span class="d-time">{{ childTime() }}</span>
        </div>
        <div class="d-foot">
          <button class="btn btn-primary" @click="viewInMemory">在记忆中查看</button>
        </div>
      </div>

      <!-- 中心抽屉 -->
      <div v-else-if="drawerCenter" class="drawer-body">
        <div class="eyebrow">HUB</div>
        <h2 class="d-title d-title-gold">记忆中枢 · {{ total.toLocaleString('zh-CN') }}</h2>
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
/* A17 面包屑栏 */
.focus-bar {
  position: relative;
  z-index: 2;
  display: flex;
  align-items: center;
  gap: 12px;
  margin: 0 0 8px;
  animation: rise 0.4s var(--ez);
}
.crumb {
  font-size: var(--font-13);
  color: var(--text-2);
  font-family: var(--font-mono);
}
.crumb i { font-style: normal; color: var(--text-3); margin: 0 4px; }
.crumb b { color: var(--acc); font-weight: 600; }
.back { margin-left: auto; }
.stage { position: relative; flex: 1; min-height: 520px; }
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
/* R7⑤：子节点悬浮全文 tooltip（浮层 div；深色底、跟随指针、不拦截事件） */
.sm-tip {
  position: absolute;
  z-index: 3;
  transform: translate(14px, 14px);
  max-width: 260px;
  padding: 8px 10px;
  border-radius: var(--r-md);
  background: rgba(11, 15, 26, 0.86);
  border: 1px solid var(--line2);
  color: var(--text-1);
  font-size: var(--font-12);
  line-height: 1.55;
  pointer-events: none;
  backdrop-filter: blur(6px);
  word-break: break-word;
}
.drawer-body { padding-top: 6px; }
.d-title-gold { color: var(--gold); }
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
.single-text {
  background: var(--bg-2);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  padding: 10px;
  font-size: var(--font-14);
  line-height: 1.7;
  color: var(--text-1);
  margin-bottom: 12px;
}
.d-meta { display: flex; align-items: center; gap: 10px; margin: 6px 0; }
.d-time { font: var(--font-12) var(--font-mono); color: var(--text-3); }
.d-foot { margin-top: 16px; display: flex; justify-content: flex-end; }
</style>
