<script setup lang="ts">
// UI-3b E24 光球/粒子/轨道 + UI-3c A17 二级探索 + UI-3d R7 相机质感 + UI-3e S1 物理/丝线/锁60帧：
// 状态机 overview/focus(topicIdx)；点击主题 → 镜头动画 800ms easeOutCubic；子节点 samples（≤8）聚焦展开。
// S1：createCappedLoop 锁 60 帧（dt 驱动，探针 __smFps）；springSim 物理（中心/主题/父→子链路，
// 拖一颗邻居被丝线带着阻尼跟随、松手回弹带惯性、hover 磁吸）；链路二次贝塞尔丝线（垂摆 sin(t*0.8+phase)*8、
// 渐变描边、每链 2~3 颗粒子带 8px 彗尾流动）。辉光/轨道环/标签/聚焦/面包屑沿用 R7。
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { getMemories, getMemoryGraph, type MemoryItem, type StarTopic } from '../api'
import AppDrawer from '../components/AppDrawer.vue'
import UiSelect from '../components/UiSelect.vue'
import { createCappedLoop } from '../utils/cappedRaf'
import { step as simStep, dragFollow, type SimLink, type SimNode } from '../utils/springSim'
import { useChatName } from '../composables/useChatName'

// UI-3e C1 4.4：会话过滤下拉——manual/auto 别名命中显示「别名 · 原始 ID」，其余仅原始 ID
const { chats: chatNames, refresh: refreshChats } = useChatName()
function chatLabel(cid: string): string {
  const hit = chatNames.value.find((c) => c.chat_id === cid)
  return hit && hit.source !== 'default' ? `${hit.alias} · ${cid}` : cid
}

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

interface NodePos { x: number; y: number; hx: number; hy: number; r: number; angle: number; phase: number; topic: StarTopic }
interface NodeSpark { a: number; rad: number; size: number; period: number; phase: number }
interface EdgeParticle { period: number; offset: number }
interface Ring { radius: number; omega: number; angle0: number; squash: number }
interface NodeMeta { sparks: NodeSpark[]; edge: EdgeParticle[]; rings: Ring[] }
interface ChildNode { x: number; y: number; hx: number; hy: number; r: number; topicIdx: number; sampleIdx: number; label: string; phase: number }

let nodes: NodePos[] = []
let nodeMeta: NodeMeta[] = []
// ---------- S1.2 物理状态（sim 索引：0 = 中心，1..n = 主题；focus 时追加子节点） ----------
let sim: SimNode[] = []
let simLinks: SimLink[] = []
let simChildBase = 0 // 子节点在 sim 中的起始下标（focus 时）
let dragIdx = -1 // sim 中被拖拽节点下标（-1 无）
let dragTarget = { x: 0, y: 0 } // 指针世界坐标（拖拽跟随目标）
let magnetPos: { x: number; y: number } | null = null // hover 磁吸目标（世界坐标，60px 内生效）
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
// S1.2 指针 → sim 下标：0 = 中心，1..n = 主题，>=simChildBase = 子节点（仅 focus）
function simIndexOfHit(hit: Hit): number {
  if (hit.type === 'center') return 0
  if (hit.type === 'node') return hit.idx + 1
  if (hit.type === 'child') return simChildBase + hit.idx
  return -1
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
  // S1.2：命中节点 → 拖该节点（邻居被丝线带动）；空白 → 相机平移（原行为）
  const hit = hitTest(e)
  dragIdx = simIndexOfHit(hit)
  if (dragIdx >= 0) {
    const w = screenToWorld(...canvasLocal(e))
    dragTarget = { x: w.x, y: w.y }
  }
  canvas?.setPointerCapture?.(e.pointerId)
}
function canvasLocal(e: PointerEvent | MouseEvent): [number, number] {
  const rect = canvas!.getBoundingClientRect()
  return [e.clientX - rect.left, e.clientY - rect.top]
}
function onPointerMove(e: PointerEvent) {
  // S1.2 hover 磁吸目标（世界坐标；step 内 MAGNET_R 生效，无需额外开关）
  if (!dragging) {
    const w = screenToWorld(...canvasLocal(e))
    magnetPos = { x: w.x, y: w.y }
  }
  if (!dragging) return
  const dx = e.clientX - lastPointer.x
  const dy = e.clientY - lastPointer.y
  if (dragIdx >= 0) {
    // 拖节点：更新跟随目标（世界坐标）
    const w = screenToWorld(...canvasLocal(e))
    dragTarget = { x: w.x, y: w.y }
  } else {
    cam.x -= dx / cam.scale
    cam.y -= dy / cam.scale
  }
  lastPointer = { x: e.clientX, y: e.clientY }
  if (Math.hypot(e.clientX - dragStart.x, e.clientY - dragStart.y) > DRAG_SUPPRESS_PX) {
    dragMoved = true
    if (dragIdx < 0) hoverIdx = -1
  }
  const now = performance.now()
  velHist.push({ t: now, x: cam.x, y: cam.y })
  if (velHist.length > 3) velHist.shift() // 近 3 帧速度采样
}
function onPointerUp(e: PointerEvent) {
  if (!dragging) return
  dragging = false
  canvas?.releasePointerCapture?.(e.pointerId)
  if (dragIdx >= 0) { dragIdx = -1; return } // 松手：节点保留 vel，物理回弹带惯性
  // 释放相机惯性：速度 = 采样窗口内世界位移 / 时间
  const a = velHist[0]
  const b = velHist[velHist.length - 1]
  if (a && b && b.t > a.t) {
    inertVX = (b.x - a.x) / (b.t - a.t) // 世界 px/ms
    inertVY = (b.y - a.y) / (b.t - a.t)
    inertLast = performance.now()
  }
}

// ---------- S1.2：sim 装配（0 = 中心，1..n = 主题节点；focus 时追加子节点） ----------
function buildSim(cx: number, cy: number) {
  sim = [{ x: cx, y: cy, vx: 0, vy: 0, homeX: cx, homeY: cy }]
  for (const n of nodes) sim.push({ x: n.x, y: n.y, vx: 0, vy: 0, homeX: n.hx, homeY: n.hy })
  simLinks = nodes.map((_, i) => ({ a: 0, b: i + 1 }))
  simChildBase = 0
  dragIdx = -1
  magnetPos = null
}
// 截回只含中心→主题的 sim（退出 focus / 切换 focus 时清子节点链路与节点）
function trimChildSim() {
  if (simChildBase > 0) {
    sim.length = simChildBase
    simLinks.length = nodes.length
    simChildBase = 0
    dragIdx = -1 // 拖拽目标已随子节点移除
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
      hx: p.hx + Math.cos(a) * ringR,
      hy: p.hy + Math.sin(a) * ringR,
      r: 6,
      topicIdx: ti,
      sampleIdx: k,
      label: [...s].slice(0, 12).join('') + (s.length > 12 ? '…' : ''),
      phase: hash01(ti * 10 + k, 61) * Math.PI * 2, // S1.3 丝线摆动相位
    }
  })
  // 子节点入 sim：UI-3f S2 —— pos 初值 = home（目标环位），不再从父位置"物理飞出"
  // （旧实现 pos=父位 + HOME_K=0.012 弱力，收敛前子节点视觉粘在父上 = owner 报的"吸附"；
  //   后台 rAF 节流时彻底卡死在父位）。"飞出"观感改由渲染层 alpha 淡入承担（见 draw 子节点段
  //   localP easeOutCubic 交错淡入），物理初值直接贴 home，保证 |pos−home| 稳定 <1px。
  simChildBase = sim.length
  for (const cn of childNodes) {
    sim.push({ x: cn.hx, y: cn.hy, vx: 0, vy: 0, homeX: cn.hx, homeY: cn.hy })
  }
  // 父→子链路（参与物理）+ 子节点相位
  for (let k = 0; k < childNodes.length; k++) simLinks.push({ a: ti + 1, b: simChildBase + k })
}

function focusTopic(ti: number) {
  if (ti < 0 || ti >= nodes.length) return
  viewMode.value = 'focus'
  focusIdx.value = ti
  focusLabel.value = nodes[ti].topic.label
  trimChildSim() // 切换 focus 主题时先清旧子节点
  buildChildren(ti)
  startCam({ x: nodes[ti].x, y: nodes[ti].y, scale: 1.6 }, true)
}
function backToOverview() {
  if (viewMode.value === 'overview' && focusIdx.value === -1) return
  viewMode.value = 'overview'
  focusIdx.value = -1
  focusLabel.value = ''
  childNodes = []
  trimChildSim()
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
    nodes.push({ x: cx + r1 * Math.cos(ang), y: cy + r1 * Math.sin(ang), hx: cx + r1 * Math.cos(ang), hy: cy + r1 * Math.sin(ang), r, angle: ang, phase: hash01(k, 5) * Math.PI * 2, topic: t })
  })
  outer.forEach((t, k) => {
    const base = -Math.PI / 2 + Math.PI / Math.max(1, outer.length) + (k * 2 * Math.PI) / Math.max(1, outer.length)
    const jit = (hash01(k + 100, 7) - 0.5) * (8 * Math.PI / 180)
    const ang = base + jit
    const r = Math.min(34, Math.max(12, 12 + 22 * Math.sqrt(t.count / maxCount)))
    nodes.push({ x: cx + r2 * Math.cos(ang), y: cy + r2 * Math.sin(ang), hx: cx + r2 * Math.cos(ang), hy: cy + r2 * Math.sin(ang), r, angle: ang, phase: hash01(k + 100, 5) * Math.PI * 2, topic: t })
  })
  buildSim(cx, cy)
  // UI-3f S2：布局变化（resize/数据刷新）统一重算全部 home —— buildSim 已清掉子节点 sim 与 simChildBase，
  // 但 focus 态下 childNodes 残留；若不重建，draw 同步段 sim[simChildBase+k] 会错位映射到主题节点
  // （simChildBase=0 → sim[k]），子节点位置被错误节点覆盖 → 视觉吸附。focus 态下按新父 home 重建子节点。
  if (viewMode.value === 'focus' && focusIdx.value >= 0 && focusIdx.value < nodes.length) {
    buildChildren(focusIdx.value)
  } else if (childNodes.length || simChildBase > 0) {
    // 焦点主题在刷新后消失：清残留子节点（否则 draw 同步段 sim[simChildBase+k] 错位）
    childNodes = []
    trimChildSim()
  }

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
function draw(dt: number, now: number) {
  if (!ctx) return
  const C = ctx
  const t = now / 1000
  primBudget = PRIMITIVES_BUDGET // R7⑦：每帧重置图元预算

  // ---------- S1.2：物理步进（dt 驱动；reduced 时跳过演化，直接贴 home） ----------
  if (reduced) {
    sim[0] = { x: cssW / 2, y: cssH / 2, vx: 0, vy: 0, homeX: cssW / 2, homeY: cssH / 2 }
    nodes.forEach((n) => { n.x = n.hx; n.y = n.hy })
    childNodes.forEach((cn) => { cn.x = cn.hx; cn.y = cn.hy })
  } else {
    if (dragIdx >= 0 && sim[dragIdx]) dragFollow(sim[dragIdx], dragTarget.x, dragTarget.y, dt)
    simStep(sim, simLinks, dt, dragIdx >= 0 ? dragIdx : null, magnetPos)
    // 同步物理 → 渲染对象
    nodes.forEach((n, i) => { const p = sim[i + 1]; if (p) { n.x = p.x; n.y = p.y } })
    childNodes.forEach((cn, k) => { const p = sim[simChildBase + k]; if (p) { cn.x = p.x; cn.y = p.y } })
  }
  const centerX = sim[0] ? sim[0].x : cssW / 2
  const centerY = sim[0] ? sim[0].y : cssH / 2

  // S1.1 探针：最近 1 秒帧数
  {
    const w = window as unknown as Record<string, unknown>
    const q = (w.__smFpsTimes as number[]) || (w.__smFpsTimes = [])
    q.push(now)
    while (q.length && now - q[0] > 1000) q.shift()
    w.__smFps = q.length
  }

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

  // 中心金球 + 双轨道环（S1：位置随物理 sim[0]；R7 辉光/halo 沿用）
  {
    const cx0 = centerX
    const cy0 = centerY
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
    // S1.3 中心→主题 丝线（二次贝塞尔 + 轻摆 + 渐变 + 粒子彗尾；reduced 画直线无粒子）
    if (spendPrim(4)) {
      const ea = focused && !isFocus ? dimAlpha : 1
      drawThread(C, centerX, centerY, n.x, n.y, GOLD, col, ea, nodeMeta[i].edge.slice(0, 3), centerPhase + i * 1.7, reduced)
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

    // A17/R7⑥/S1：子节点（位置物理驱动，入场淡入交错 40ms/个；父→子丝线同样参与物理）
    if (isFocus && childNodes.length) {
      const parent = n
      childNodes.forEach((cn, k) => {
        // R7⑥ 交错淡入（easeOutCubic；位置由物理给出，不再插值飞出）
        const localP = reduced ? 1 : Math.max(0, Math.min(1, (now - camAnimStart - 120 - k * 40) / 500))
        const cP = easeOutCubic(localP) * camP
        const cx = cn.x
        const cy = cn.y
        // S1.3 父→子 丝线（物理位 + 轻摆 + 粒子彗尾）
        if (cP > 0.02 && spendPrim(4)) {
          drawThread(C, parent.x, parent.y, cx, cy, col, col, cP, [{ period: 2.6 + cn.phase, offset: cn.phase / 6.283 }], cn.phase, reduced)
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
        // 子节点标签（R7⑤：两行折行 + 深色 pill 底）
        if (cP > 0.05 && spendPrim(3)) {
          drawChildLabel(C, cn, cx + cn.r + 6, cy, cP, col)
        }
        C.globalAlpha = 1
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

// S1.3 丝线：二次贝塞尔（控制点垂直轻摆 sin(t*0.8+phase)×8）、渐变描边（起点 alpha .5 → 终点簇色 alpha .15）、
// lineWidth 1.2、shadowBlur 6；每链 ≤3 颗粒子带 8px 彗尾沿曲线流动（dt 累积时钟驱动）。reduced 画直线无粒子。
function bez1(a: number, q: number, b: number, s: number): number {
  const u = 1 - s
  return u * u * a + 2 * u * s * q + s * s * b
}
function drawThread(
  C: CanvasRenderingContext2D,
  ax: number, ay: number, bx: number, by: number,
  c0: string, c1: string, alpha: number,
  particles: EdgeParticle[], phase: number,
  noMotion: boolean,
) {
  const dx = bx - ax
  const dy = by - ay
  const len = Math.hypot(dx, dy) || 1
  let qx: number
  let qy: number
  if (noMotion) {
    qx = (ax + bx) / 2
    qy = (ay + by) / 2
  } else {
    const off = Math.sin(clock * 0.8 + phase) * 8
    qx = (ax + bx) / 2 + (-dy / len) * off
    qy = (ay + by) / 2 + (dx / len) * off
  }
  C.save()
  const grad = C.createLinearGradient(ax, ay, bx, by)
  grad.addColorStop(0, hexA(c0, 0.5 * alpha))
  grad.addColorStop(1, hexA(c1, 0.15 * alpha))
  C.strokeStyle = grad
  C.lineWidth = 1.2
  if (!noMotion) {
    C.shadowBlur = 6
    C.shadowColor = hexA(c1, 0.3 * alpha)
  }
  C.beginPath()
  C.moveTo(ax, ay)
  C.quadraticCurveTo(qx, qy, bx, by)
  C.stroke()
  C.shadowBlur = 0
  if (noMotion) { C.restore(); return }
  for (const ep of particles) {
    const s = ((clock / ep.period + ep.offset) % 1)
    const s2 = Math.max(0, s - 8 / len) // 8px 彗尾（沿曲线弧长参数近似）
    const px = bez1(ax, qx, bx, s)
    const py = bez1(ay, qy, by, s)
    const tx = bez1(ax, qx, bx, s2)
    const ty = bez1(ay, qy, by, s2)
    const tg = C.createLinearGradient(tx, ty, px, py)
    tg.addColorStop(0, hexA(c1, 0))
    tg.addColorStop(1, hexA(c1, 0.55 * alpha))
    C.strokeStyle = tg
    C.lineWidth = 1.6
    C.beginPath()
    C.moveTo(tx, ty)
    C.lineTo(px, py)
    C.stroke()
    C.fillStyle = c1
    C.beginPath()
    C.arc(px, py, 2, 0, Math.PI * 2)
    C.fill()
  }
  C.restore()
}

function drawStatic() { draw(1 / 60, performance.now()) }

// S1.1：限帧 60 的共享循环（dt 驱动；后台 hidden 暂停）
let clock = 0 // dt 累积时钟（丝线摆动/粒子流动）
const capped = createCappedLoop((dt, now) => {
  clock += dt
  draw(dt, now)
}, 60)
function onVisibility() {
  if (reduced) return
  if (document.hidden) capped.stop()
  else capped.start()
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
  refreshChats()
  await loadChats()
  await load()
  if (!reduced) capped.start()
  // UI-3f S2（任务书 1.1）调试钩子：开发态 window.__smNodes() 读物理状态（pos/home/vel/链路），
  // 供距离矩阵取证（聚焦后每子节点 |pos−home|、到父距离）；构建（生产）不含。
  if (import.meta.env.DEV) {
    const w = window as unknown as Record<string, unknown>
    w.__smNodes = () => ({
      viewMode: viewMode.value,
      focusIdx: focusIdx.value,
      simChildBase,
      reduced,
      nodes: nodes.map((n, i) => ({ i, x: +n.x.toFixed(1), y: +n.y.toFixed(1), homeX: +n.hx.toFixed(1), homeY: +n.hy.toFixed(1) })),
      children: childNodes.map((c, k) => ({ k, x: +c.x.toFixed(1), y: +c.y.toFixed(1), homeX: +c.hx.toFixed(1), homeY: +c.hy.toFixed(1) })),
      sim: sim.map((p, i) => ({ i, x: +p.x.toFixed(1), y: +p.y.toFixed(1), homeX: +p.homeX.toFixed(1), homeY: +p.homeY.toFixed(1), vx: +p.vx.toFixed(4), vy: +p.vy.toFixed(4) })),
      links: [...simLinks],
    })
    w.__smFocus = (i: number) => focusTopic(i)
    w.__smBack = () => backToOverview()
  }
})
onUnmounted(() => {
  capped.stop()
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
        :items="[{ label: '全部会话', value: '' }, ...chats.map((c) => ({ label: `${chatLabel(c)}（${chatCounts[c] ?? 0} 条）`, value: c }))]"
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
