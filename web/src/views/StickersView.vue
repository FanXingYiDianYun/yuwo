<script setup lang="ts">
// UI-3h T2 表情库打标工作台（§2.1 先核实 API；§2.2 页面结构；§2.3 功能零丢失逐项打勾）
//
// §2.1 核实记录（写入报告 §0）：
//   - 打标队列端点 GET /api/stickers/label_queue → { ok, pending, running, failed, done, items }
//   - 条目字段 LabelTaskRow { id, hash, status, attempts, error, created_at, updated_at }
//   - 状态枚举 status: 'pending' | 'running' | 'done' | 'failed' | 'skipped'（UI3k §2 起：gif 动图终态）
//   - 服务端计数：有（pending/running/failed/done 由 store.label_stats() 聚合）
//   - 失败原因字段：有（error 列，最近一次失败信息）
//   - 轮询间隔：10s（既有 setInterval(loadQueue, 10_000)）
//   四状态判定（§2.1）：已打标 = description 非空；打标中 = 该 hash 在队列中 pending/running；
//   失败 = 该 hash 在队列中最近一次 failed；未打标 = 其余。全部可判，无需「判不出」兜底。
//
// 功能零丢失映射（§2.3，逐项）：
//  上传/导入 JSON=importStickers / 导出=doExport / 收集开关=toggleCollect / 自动打标=toggleAutolabel /
//  目录概率=saveProbability / 429=toggleForever / 打标提示词默认·保存·恢复=load/save/resetPrompt /
//  搜索=search / 排序=sort(时间/使用次数/状态) / 网格=grid / 多选·全选·取消=selected /
//  批量打标=enqueueSelected / 批量删除=deleteSelected / 单条打标=enqueueSingle / 描述编辑=saveEdit /
//  单条删除=remove / 队列状态聚合·轮询·分页·移除=loadQueue(10s)+RecordPanel / 重试失败=retryFailed /
//  补全未标注=enqueueMissing / 加载更多=loadMore / 说明=底部 hint 卡。
//
// 新增（§2.2）：状态条四格 + 分段进度条；网格左上状态角标；底行 使用次数·来源会话名(useChatName)；
//  详情抽屉（大图 + 状态徽标 + 描述编辑 0/60 + AI 打标/保存/删除 + 队列中第 N 位 + 完成高亮 1.2s）。
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { Check, Image as ImageIcon, Pencil, Trash2, Sparkles } from 'lucide-vue-next'
import {
  deleteLabelItem,
  deleteSticker,
  deleteStickersBatch,
  enqueueLabelQueue,
  enqueueLabelQueueMissing,
  getConfig,
  getGifMode,
  getLabelPrompt,
  getLabelQueue,
  getStickers,
  importStickers,
  putConfig,
  putGifMode,
  putLabelPrompt,
  putStickerDescription,
  retryFailedLabels,
  stickerRawUrl,
  stickersExportUrl,
  type LabelTaskRow,
  type StickerMeta,
} from '../api'
import { toast } from '../components/toast'
import { useConfirm } from '../components/useConfirm'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import EmptyState from '../components/EmptyState.vue'
import AppDrawer from '../components/AppDrawer.vue'
import { useChatName } from '../composables/useChatName'

const GRID_PAGE = 60
const { chatName, refresh: refreshChats } = useChatName()

// ---------- 四状态（§2.1 判定） ----------
type StkStatus = 'labeled' | 'labeling' | 'failed' | 'unlabeled'
const STATUS_META: Record<StkStatus, { label: string; color: string }> = {
  labeled: { label: '已打标', color: '#2ECC71' },
  labeling: { label: '打标中', color: '#4C8DFF' },
  failed: { label: '失败', color: '#FF6E6E' },
  unlabeled: { label: '未打标', color: 'var(--text-3)' },
}
// UI-3j S5 §3.1 分段进度条四色（UI3k §3.1 配色：已打标 #2ECC71 / 打标中 #4C8DFF / 失败 #FF6E6E / 未打标 text-3）
const STATUS_COLOR: Record<StkStatus, string> = {
  labeled: '#2ECC71',
  labeling: '#4C8DFF',
  failed: '#FF6E6E',
  unlabeled: 'var(--text-3)',
}

// ---------- 主网格（搜索 / 状态筛选 / 排序 + 60/页加载更多） ----------
const items = ref<StickerMeta[]>([])
const total = ref(0)
const offset = ref(0)
const loading = ref(true)
const gridPage = ref(1)
const search = ref('')
// §2.2 排序 = 时间 / 使用次数 / 状态
const sort = ref<'time' | 'uses' | 'status'>('time')
// §2.2 状态条点击即筛选网格（四态 + 全部）
const statusFilter = ref<'all' | StkStatus>('all')

// 队列按 hash 归集（含 pending/running/failed/done 全量最近 50）
const qByHash = computed(() => {
  const map = new Map<string, LabelTaskRow[]>()
  for (const r of queue.value?.items ?? []) {
    const arr = map.get(r.hash) ?? []
    arr.push(r)
    map.set(r.hash, arr)
  }
  return map
})
// 打标中（pending/running）的 hash 集合 → 抽屉「禁止重复入队」
const activeHashes = computed(() => {
  const s = new Set<string>()
  for (const r of queue.value?.items ?? []) if (r.status === 'pending' || r.status === 'running') s.add(r.hash)
  return s
})
// 队列位置（§2.2「第 N 位」）：active 按 id 升序（worker 串行、FIFO），无服务端 position 字段 → 计算值（报告注记）
const queuePos = computed(() => {
  const active = (queue.value?.items ?? []).filter((r) => r.status === 'pending' || r.status === 'running')
  active.sort((a, b) => a.id - b.id)
  const m = new Map<string, number>()
  active.forEach((r, i) => m.set(r.hash, i + 1))
  return m
})
function statusOf(m: StickerMeta): StkStatus {
  if (m.description) return 'labeled'
  const recs = qByHash.value.get(m.content_hash) ?? []
  if (recs.some((r) => r.status === 'pending' || r.status === 'running')) return 'labeling'
  if (recs.some((r) => r.status === 'failed')) return 'failed'
  return 'unlabeled'
}

const displayItems = computed(() => {
  let list = items.value
  if (statusFilter.value !== 'all') list = list.filter((m) => statusOf(m) === statusFilter.value)
  const q = search.value.trim().toLowerCase()
  if (q) {
    list = list.filter(
      (m) =>
        (m.description ?? '').toLowerCase().includes(q) ||
        m.content_hash.toLowerCase().includes(q) ||
        m.chat_id.toLowerCase().includes(q),
    )
  }
  return [...list].sort((a, b) => {
    if (sort.value === 'uses') return b.use_count - a.use_count
    if (sort.value === 'status') {
      const order: Record<StkStatus, number> = { labeled: 0, labeling: 1, failed: 2, unlabeled: 3 }
      return order[statusOf(a)] - order[statusOf(b)] || b.first_seen - a.first_seen
    }
    return b.first_seen - a.first_seen // time
  })
})
const shownItems = computed(() => displayItems.value.slice(0, gridPage.value * GRID_PAGE))
const hasMoreLocal = computed(() => shownItems.value.length < displayItems.value.length)
const hasMoreServer = computed(() => items.value.length < total.value)

async function load(reset = false) {
  loading.value = true
  try {
    const off = reset ? 0 : offset.value
    const r = await getStickers(GRID_PAGE, off)
    total.value = r.total
    items.value = reset ? r.items : [...items.value, ...r.items]
    offset.value = off + r.items.length
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}
function loadMore() {
  if (hasMoreLocal.value) gridPage.value++
  else load()
}

// §2.2 状态条四格计数（口径：已加载 N 张中；服务端全量 per-state 无端点，仅队列聚合，故按已加载）
const statusCounts = computed(() => {
  const c = { labeled: 0, labeling: 0, failed: 0, unlabeled: 0 }
  for (const m of items.value) c[statusOf(m)]++
  return c
})
const segs = computed(() => [
  { key: 'labeled' as StkStatus, count: statusCounts.value.labeled },
  { key: 'labeling' as StkStatus, count: statusCounts.value.labeling },
  { key: 'failed' as StkStatus, count: statusCounts.value.failed },
  { key: 'unlabeled' as StkStatus, count: statusCounts.value.unlabeled },
])

// ---------- 收集 / 自动打标 / 概率 / 429（设置卡，原样保留） ----------
const collectOn = ref(true)
const collectLoaded = ref(false)
const autolabelOn = ref(false)
const probText = ref('100')
const foreverOn = ref(false)
const probBusy = ref(false)
async function loadCollectFlag() {
  try {
    const cfg = await getConfig()
    collectOn.value = cfg.sticker_collect_enabled
    autolabelOn.value = cfg.sticker_autolabel_enabled
    probText.value = String(cfg.sticker_catalog_probability)
    foreverOn.value = cfg.sticker_label_retry_forever
  } catch { /* toast 已提示 */ } finally {
    collectLoaded.value = true
  }
}
async function toggleCollect(v: boolean) {
  const old = collectOn.value
  collectOn.value = v
  try {
    await putConfig({ sticker_collect_enabled: v })
    toast('已保存')
  } catch { collectOn.value = old }
}
async function toggleAutolabel(v: boolean) {
  const old = autolabelOn.value
  autolabelOn.value = v
  try {
    await putConfig({ sticker_autolabel_enabled: v })
    toast(v ? '已开启：新收集表情自动入队打标' : '已关闭自动打标')
  } catch { autolabelOn.value = old }
}
async function toggleForever(v: boolean) {
  const old = foreverOn.value
  foreverOn.value = v
  try {
    await putConfig({ sticker_label_retry_forever: v })
    toast('已保存')
  } catch { foreverOn.value = old }
}
async function saveProbability() {
  const n = Math.min(100, Math.max(0, Math.round(Number(probText.value))))
  if (!Number.isFinite(n)) {
    probText.value = String(await getConfig().then((c) => c.sticker_catalog_probability).catch(() => n))
    return
  }
  probBusy.value = true
  try {
    const cfg = await putConfig({ sticker_catalog_probability: n })
    probText.value = String(cfg.sticker_catalog_probability)
    toast(`目录概率已设为 ${cfg.sticker_catalog_probability}%`)
  } catch { /* toast 已提示 */ } finally {
    probBusy.value = false
  }
}

// ---------- 批量选择（粘选条；选中 >0 出现） ----------
const selected = ref<Set<string>>(new Set())
const batchBusy = ref(false)
const enqueueBusy = ref(false)
function toggleSelect(hash: string) {
  const s = new Set(selected.value)
  if (s.has(hash)) s.delete(hash)
  else s.add(hash)
  selected.value = s
}
function selectAllAll() {
  selected.value = new Set(items.value.map((m) => m.content_hash))
}
function clearSelection() {
  selected.value = new Set()
}
const allSelected = computed(
  () => items.value.length > 0 && items.value.every((m) => selected.value.has(m.content_hash)),
)
async function deleteSelected() {
  if (selected.value.size === 0) return
  if (!await useConfirm({ message: `确认删除所选 ${selected.value.size} 张表情？此操作不可恢复。`, danger: true })) return
  batchBusy.value = true
  try {
    const r = await deleteStickersBatch([...selected.value])
    toast(`已删除 ${r.deleted} 张`)
    clearSelection()
    await load(true)
  } catch { /* toast 已提示 */ } finally {
    batchBusy.value = false
  }
}
async function enqueueSelected() {
  if (selected.value.size === 0) return
  enqueueBusy.value = true
  try {
    const r = await enqueueLabelQueue([...selected.value])
    toast(`已入队 ${r.queued} 张，跳过 ${r.skipped} 张`)
    clearSelection()
    await loadQueue()
  } catch { /* toast 已提示 */ } finally {
    enqueueBusy.value = false
  }
}
async function enqueueMissing() {
  enqueueBusy.value = true
  try {
    const r = await enqueueLabelQueueMissing()
    toast(r.queued === 0 ? '没有未标注的表情' : `已入队 ${r.queued} 张，跳过 ${r.skipped} 张`)
    await loadQueue()
  } catch { /* toast 已提示 */ } finally {
    enqueueBusy.value = false
  }
}

// ---------- 单条操作 ----------
async function remove(m: StickerMeta) {
  try {
    await deleteSticker(m.content_hash)
    items.value = items.value.filter((x) => x.content_hash !== m.content_hash)
    total.value = Math.max(0, total.value - 1)
    toast('已删除')
  } catch { /* toast 已提示 */ }
}
async function enqueueSingle(hash: string) {
  try {
    const r = await enqueueLabelQueue([hash])
    toast(r.queued > 0 ? '已入队' : '已在队列或已处理')
    await loadQueue()
  } catch { /* toast 已提示 */ }
}

// ---------- 详情/编辑抽屉（§2.2：大图 + 状态徽标 + 描述 0/60 + AI 打标/保存/删除 + 队列中第 N 位 + 完成高亮） ----------
const editingHash = ref('')
const editText = ref('')
const savingEdit = ref(false)
const openItem = computed(() => items.value.find((m) => m.content_hash === editingHash.value) ?? null)
function openDetail(m: StickerMeta) {
  editingHash.value = m.content_hash
  editText.value = m.description || ''
}
function closeDrawer() {
  editingHash.value = ''
  editText.value = ''
}
async function saveEdit() {
  if (!editingHash.value) return
  savingEdit.value = true
  try {
    const hash = editingHash.value
    const r = await putStickerDescription(hash, editText.value)
    const m = items.value.find((x) => x.content_hash === hash)
    if (m) m.description = r.description
    toast(r.description ? '已保存描述' : '已清除描述')
    closeDrawer()
  } catch { /* toast 已提示 */ } finally {
    savingEdit.value = false
  }
}
// 抽屉内 AI 打标（入队后禁止重复）
async function drawerEnqueue() {
  const m = openItem.value
  if (!m || activeHashes.value.has(m.content_hash)) return
  await enqueueSingle(m.content_hash)
}
// 「队列中 · 第 N 位」
const openPos = computed(() => {
  if (!openItem.value) return 0
  return queuePos.value.get(openItem.value.content_hash) ?? 0
})
const openInQueue = computed(() => {
  const m = openItem.value
  return !!m && activeHashes.value.has(m.content_hash)
})

// ---------- 上传 / 导入（拖放区 + 文件选择；进度=导入中；结果行） ----------
const importBusy = ref(false)
const importResult = ref('')
async function onImportFile(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  importBusy.value = true
  importResult.value = ''
  try {
    const text = await file.text()
    const parsed = JSON.parse(text) as { items?: Array<{ ext?: string; data_b64?: string }> }
    const rawItems = parsed.items ?? []
    const toImport = rawItems
      .filter((x) => x.ext && x.data_b64)
      .map((x) => ({ ext: x.ext as string, data_b64: x.data_b64 as string }))
    const r = await importStickers(toImport)
    importResult.value = `导入 ${r.imported} 张，跳过 ${r.skipped} 张`
    toast(`导入 ${r.imported} 张，跳过 ${r.skipped} 张`)
    await load(true)
  } catch {
    importResult.value = '导入失败：请确认是导出的 JSON 文件'
    toast('导入失败：请确认是导出的 JSON 文件', false)
  } finally {
    importBusy.value = false
  }
}
function doExport() {
  window.open(stickersExportUrl(), '_blank')
}

// ---------- 打标队列（§2.2 队列卡：标题行 + 实时计数 + 迷你进度 + 补全/重试；展开 = RecordPanel） ----------
const queue = ref<{ pending: number; running: number; failed: number; done: number; skipped: number; items: LabelTaskRow[] } | null>(null)
const queueOpen = ref(false)
const retryBusy = ref(false)
const QUEUE_STATUS: Record<string, string> = { pending: '待打标', running: '处理中', done: '已完成', failed: '失败', skipped: '已跳过' }

// §2.2 完成高亮：轮询到 done → 刷新该条描述 + 背景高亮 1.2s
const flashHashes = ref<Set<string>>(new Set())
const prevActive = ref<Set<string>>(new Set())
function refreshDescriptions() {
  if (!items.value.length) return
  getStickers(items.value.length, 0).then((r) => {
    const map = new Map(r.items.map((m) => [m.content_hash, m.description] as const))
    for (const m of items.value) {
      const d = map.get(m.content_hash)
      if (d !== undefined) m.description = d
    }
  }).catch(() => {})
}
async function loadQueue() {
  try {
    const q = await getLabelQueue()
    const active = new Set(q.items.filter((r) => r.status === 'pending' || r.status === 'running').map((r) => r.hash))
    const doneNow = new Set(q.items.filter((r) => r.status === 'done').map((r) => r.hash))
    // 新完成 = 上轮在 active、本轮变 done（且不仍 active）
    const newlyDone = [...prevActive.value].filter((h) => doneNow.has(h) && !active.has(h))
    queue.value = q
    if (newlyDone.length) {
      newlyDone.forEach((h) => {
        flashHashes.value.add(h)
        setTimeout(() => flashHashes.value.delete(h), 1200)
      })
      refreshDescriptions()
    }
    prevActive.value = active
  } catch { /* 轮询静默失败 */ }
}
// 迷你进度（已打标占队列最近行比例；按 done/总行数）
const queuePct = computed(() => {
  const q = queue.value
  if (!q || q.items.length === 0) return 0
  return Math.round((q.done / q.items.length) * 100)
})

async function retryFailed() {
  retryBusy.value = true
  try {
    const r = await retryFailedLabels()
    toast(r.requeued > 0 ? `已重排 ${r.requeued} 张失败任务` : '没有失败任务')
    await loadQueue()
  } catch { /* toast 已提示 */ } finally {
    retryBusy.value = false
  }
}
async function removeQueueItem(row: LabelTaskRow) {
  try {
    await deleteLabelItem(row.id)
    await loadQueue()
  } catch { /* toast 已提示 */ }
}

// UI-3j S5 §3.4：队列卡单一折叠（卡头 chevron；正文只列活动条目；已完成折叠一行可展开）
// §3.5 缩略图来源：hash → stickerRawUrl(hash)（stickerRawUrl = /api/stickers/raw/{hash}，文件按 hash 落盘）；
// 队列条目无 description 字段 → 显示「描述占位 = hash 前 8 位」（见队列行模板）
const activeRows = computed(() =>
  (queue.value?.items ?? []).filter((r) => r.status === 'pending' || r.status === 'running' || r.status === 'failed'),
)
// UI3k §2/§3：skipped（gif 动图终态）归终态类展示（与 done 同折叠区），队列行显示跳过原因
const doneRows = computed(() => (queue.value?.items ?? []).filter((r) => r.status === 'done' || r.status === 'skipped'))
const doneOpen = ref(false)
const qSearch = ref('')
// §3.4：行数 >15 才出现搜索
const showQSearch = computed(() => activeRows.value.length + doneRows.value.length > 15)
const qSearchMatch = (r: LabelTaskRow) => {
  const q = qSearch.value.trim().toLowerCase()
  if (!q) return true
  return r.hash.toLowerCase().includes(q) || (r.error || '').toLowerCase().includes(q)
}
function qThumb(hash: string): string {
  try { return stickerRawUrl(hash) } catch { return '' }
}
// 已完成行：描述 = 已加载贴纸中同 hash 的 description（取不到 → hash 前 8 位）；时间 = updated_at
function qDescOf(r: LabelTaskRow): string {
  const m = items.value.find((x) => x.content_hash === r.hash)
  return m?.description || r.hash.slice(0, 8)
}
function qTimeOf(r: LabelTaskRow): string {
  if (!r.updated_at) return ''
  return new Date(r.updated_at * 1000).toLocaleString('zh-CN', { hour12: false })
}

// ---------- 打标提示词（设置卡内，原样保留） ----------
const promptText = ref('')
const promptDefault = ref('')
const promptModified = ref(false)
const promptBusy = ref(false)
const promptLoaded = ref(false)
async function loadPrompt() {
  try {
    const p = await getLabelPrompt()
    promptText.value = p.prompt
    promptDefault.value = p.default
    promptModified.value = p.modified
  } catch { /* toast 已提示 */ } finally {
    promptLoaded.value = true
  }
}
async function savePrompt() {
  promptBusy.value = true
  try {
    const p = await putLabelPrompt(promptText.value)
    promptText.value = p.prompt
    promptModified.value = p.modified
    toast(p.modified ? '已保存提示词' : '已重置为默认提示词')
  } catch { /* toast 已提示 */ } finally {
    promptBusy.value = false
  }
}
async function resetPrompt() {
  promptBusy.value = true
  try {
    const p = await putLabelPrompt('')
    promptText.value = p.prompt
    promptModified.value = false
    toast('已重置为默认提示词')
  } catch { /* toast 已提示 */ } finally {
    promptBusy.value = false
  }
}

// UI3p B6 §12.2：GIF 动图打标模式（compose 默认 3 帧拼图 / first 仅首帧 / skip 旧跳过语义）
const gifMode = ref('compose')
const gifModeOptions = ref<{ value: string; label: string }[]>([])
const gifModeBusy = ref(false)
async function loadGifMode() {
  try {
    const m = await getGifMode()
    gifMode.value = m.mode
    gifModeOptions.value = m.options
  } catch { /* 端点不存在（旧后端）→ 保持默认 compose，不阻塞页面 */ }
}
async function saveGifMode(v: string) {
  gifModeBusy.value = true
  try {
    const r = await putGifMode(v)
    gifMode.value = r.mode
    toast(`GIF 打标模式：${r.mode === 'compose' ? '拼图（默认）' : r.mode === 'first' ? '仅首帧' : '跳过'}`)
  } catch { /* toast 已提示 */ } finally {
    gifModeBusy.value = false
  }
}

let pollTimer: ReturnType<typeof setInterval> | null = null
onMounted(() => {
  load(true)
  loadCollectFlag()
  loadQueue()
  loadPrompt()
  loadGifMode()
  refreshChats()
  pollTimer = setInterval(loadQueue, 10_000)
})
onUnmounted(() => {
  if (pollTimer) clearInterval(pollTimer)
  pollTimer = null
})
</script>

<template>
  <div class="page-stack">
    <div class="head"><div class="eyebrow">STICKERS</div><h1 class="page-title">表情库</h1></div>

    <!-- UI-3j S5 §3.1 状态条：四等宽筛选块（56h：色点+24px mono 数字+12px 标签；选中 accent 边框）+ 右「已加载 N 张」；下 分段进度条（14h radius7；四色按数量占比，count>0 段最小宽 4px） -->
    <div class="status-bar">
      <div class="st-cells">
        <div
          v-for="s in segs" :key="s.key"
          class="st-cell"
          :class="{ on: statusFilter === s.key }"
          @click="statusFilter = statusFilter === s.key ? 'all' : s.key"
        >
          <span class="st-dot" :style="{ background: STATUS_COLOR[s.key] }"></span>
          <span class="st-num mono">{{ s.count }}</span>
          <span class="st-label">{{ STATUS_META[s.key].label }}</span>
        </div>
      </div>
      <div class="seg-side">
        <span class="seg-cap">已加载 {{ items.length }} 张</span>
        <div class="seg-track">
          <span
            v-for="s in segs" :key="s.key"
            :class="'seg-' + s.key"
            :style="{ flexGrow: s.count || 0, flexBasis: 0, minWidth: s.count ? 4 : 0 }"
            :title="`${STATUS_META[s.key].label} ${s.count}`"
          ></span>
        </div>
      </div>
    </div>

    <!-- 工具条：搜索(描述) / 排序(时间/使用次数/状态) / 刷新 / 上传 / 导出 / 补全未标注 / 全选 -->
    <div class="card reveal d1">
      <!-- UI-3j S5 §3.2 工具条按钮统一：高 34px / 13px / padding 0 12px / gap 8px；上传用主色，其余描边；全选保持复选框 -->
      <div class="toolbar">
        <input v-model="search" class="input search" placeholder="搜索描述" />
        <select v-model="sort" class="input sel">
          <option value="time">按时间</option>
          <option value="uses">按使用次数</option>
          <option value="status">按状态</option>
        </select>
        <button class="btn tb-btn" @click="load(true)">刷新</button>
        <span class="toolbar-spacer"></span>
        <label class="btn tb-btn btn-primary file-label">
          <input type="file" accept="application/json,.json" class="hidden-input" @change="onImportFile" />
          上传
        </label>
        <button class="btn tb-btn" @click="doExport">导出</button>
        <button class="btn tb-btn" :disabled="!items.length || enqueueBusy" @click="enqueueMissing">补全未标注</button>
        <label class="check-label" title="全选已加载表情">
          <input type="checkbox" :checked="allSelected" :disabled="!items.length" @change="allSelected ? clearSelection() : selectAllAll()" />
          <span>全选</span>
        </label>
      </div>

      <div v-if="importBusy || importResult" class="import-line" :class="{ bad: importResult.startsWith('导入失败') }">
        {{ importBusy ? '导入中…' : importResult }}
      </div>

      <!-- UI-3j S5 §3.3 网格卡：最小宽 150px；缩略图 1:1 radius 8（无悬浮双图标）；左上 18px 状态角标；
           描述单行 ellipsis（title 全文；未打标「待打标」text-3）；底行 使用 N · 来源会话名 + 右侧三 20px 图标按钮；点卡片主体开抽屉；悬浮复选框保留 -->
      <div v-if="shownItems.length" class="grid">
        <div
          v-for="m in shownItems"
          :key="m.content_hash"
          class="sticker-cell"
          :class="{ selected: selected.has(m.content_hash), flash: flashHashes.has(m.content_hash) }"
          @click="openDetail(m)"
        >
          <input
            type="checkbox"
            class="cell-check"
            :checked="selected.has(m.content_hash)"
            @click.stop
            @change="toggleSelect(m.content_hash)"
          />
          <span class="cell-status" :class="'st-' + statusOf(m)" :title="STATUS_META[statusOf(m)].label">
            <span v-if="statusOf(m) === 'labeled'" class="cs-mark cs-ok"><Check :size="11" /></span>
            <svg v-else-if="statusOf(m) === 'failed'" viewBox="0 0 24 24" width="11" height="11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M12 5v9M12 18h.01"/></svg>
            <span v-else-if="statusOf(m) === 'labeling'" class="cs-pulse"></span>
            <span v-else class="cs-dot"></span>
          </span>
          <img :src="stickerRawUrl(m.content_hash)" alt="" loading="lazy" />
          <!-- 描述单行（标题区；未打标 = 待打标 text-3；点击开抽屉） -->
          <div class="sticker-desc" :class="{ none: !m.description }" :title="m.description || ''">
            {{ m.description || '待打标' }}
          </div>
          <!-- 底行：使用 N · 来源会话名 + 右侧三 20px 图标按钮（打标/编辑/删除，均带 title） -->
          <div class="sticker-foot">
            <span class="st-info">
              <span v-if="m.ext === 'gif'" class="st-gif-badge" title="GIF 动图">GIF</span>
              <span class="st-use">使用 {{ m.use_count }}</span>
              <span class="st-src" :title="m.chat_id">{{ m.chat_id === 'import' ? '导入' : chatName(m.chat_id) }}</span>
            </span>
            <span class="st-ops">
              <button class="cell-ico" title="加入打标队列" @click.stop="enqueueSingle(m.content_hash)"><Sparkles :size="13" /></button>
              <button class="cell-ico" title="编辑描述" @click.stop="openDetail(m)"><Pencil :size="13" /></button>
              <button class="cell-ico danger" title="删除" @click.stop="remove(m)"><Trash2 :size="13" /></button>
            </span>
          </div>
        </div>
      </div>
      <EmptyState
        v-else-if="!loading"
        :icon="ImageIcon"
        :title="statusFilter !== 'all' || search ? '没有符合条件的表情' : '表情库还是空的'"
        description="在会话中给机器人发送图片即可自动收集（≤5MB，png/jpg/gif/webp）；或用右上「上传」导入导出的 JSON"
      />
      <div v-if="hasMoreLocal || hasMoreServer" class="more-row">
        <button class="btn btn-secondary" :disabled="loading" @click="loadMore">加载更多</button>
      </div>
    </div>

    <!-- 选择条（选中 >0 出现，粘底）：已选 N / 批量打标 / 批量删除（ConfirmDialog）/ 取消 -->
    <div v-if="selected.size" class="batch-bar">
      <span class="batch-count">已选 {{ selected.size }}</span>
      <button class="btn btn-secondary small" :disabled="enqueueBusy" @click="enqueueSelected">
        {{ enqueueBusy ? '入队中…' : '批量打标' }}
      </button>
      <button class="btn btn-danger-outline small" :disabled="batchBusy" @click="deleteSelected">
        {{ batchBusy ? '删除中…' : '批量删除' }}
      </button>
      <button class="btn" @click="clearSelection">取消</button>
    </div>

    <!-- UI-3j S5 §3.4 打标队列卡：单一折叠（卡头 chevron）；正文只列活动条目；已完成折叠一行 -->
    <div v-if="queue" class="card reveal d2">
      <div class="queue-head" @click="queueOpen = !queueOpen">
        <span class="q-chev" :class="{ open: queueOpen }">
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>
        </span>
        <span class="ql-main">打标队列</span>
        <span class="ql-stats">等待 {{ queue.pending }} · 进行中 {{ queue.running }} · 失败 {{ queue.failed }}<template v-if="queue.skipped"> · 跳过 {{ queue.skipped }}</template></span>
        <span class="ql-mini">
          <span class="mini-track"><span class="mini-fill" :style="{ width: queuePct + '%' }"></span></span>
          <span class="mini-num">{{ queuePct }}%</span>
        </span>
        <span class="ql-btns">
          <button class="btn btn-secondary small" :disabled="enqueueBusy" @click.stop="enqueueMissing">补全未标注</button>
          <button v-if="queue.failed > 0" class="btn btn-danger-outline small" :disabled="retryBusy" @click.stop="retryFailed">
            {{ retryBusy ? '重排中…' : '重试失败' }}
          </button>
        </span>
      </div>
      <div v-if="queueOpen" class="queue-body">
        <div v-if="showQSearch" class="q-search">
          <input v-model="qSearch" class="input" placeholder="搜索 hash / 错误" />
        </div>
        <!-- 活动条目（等待/进行中/失败）：32px 缩略图 + 描述或 hash 前 8 位 + 状态 pill + 尝试 + 错误单行 + 重试/移除 -->
        <div v-if="activeRows.length" class="q-active">
          <div v-for="r in activeRows.filter(qSearchMatch)" :key="r.id" class="q-row">
            <img v-if="qThumb(r.hash)" class="q-thumb" :src="qThumb(r.hash)" alt="" loading="lazy" />
            <span v-else class="q-thumb q-thumb-none"></span>
            <span class="q-desc">{{ qDescOf(r) }}</span>
            <span class="q-pill" :class="'q-' + r.status">{{ QUEUE_STATUS[r.status] ?? r.status }}</span>
            <span class="q-attempts">尝试 {{ r.attempts }}</span>
            <span v-if="r.status === 'failed' && r.error" class="q-err" :title="r.error">{{ r.error.length > 24 ? r.error.slice(0, 24) + '…' : r.error }}</span>
            <span class="q-ops">
              <button v-if="r.status === 'failed'" class="btn btn-link tiny" :disabled="retryBusy" @click="retryFailed">重试</button>
              <button class="btn btn-link tiny danger" @click="removeQueueItem(r)">移除</button>
            </span>
          </div>
        </div>
        <div v-else class="q-empty">队列为空（新收集/导入的表情自动入队，或点「补全未标注」）</div>
        <!-- 已完成：折叠一行「已完成 N 条 · 展开」→ 紧凑列表（缩略图 + 描述 + 时间） -->
        <div v-if="doneRows.length" class="q-done">
          <div class="q-done-toggle" @click="doneOpen = !doneOpen">
            <span class="q-chev" :class="{ open: doneOpen }">
              <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>
            </span>
            已完成 {{ doneRows.length }} 条 · {{ doneOpen ? '收起' : '展开' }}
          </div>
          <div v-if="doneOpen" class="q-done-list">
            <div v-for="r in doneRows.filter(qSearchMatch)" :key="r.id" class="q-row compact">
              <img v-if="qThumb(r.hash)" class="q-thumb" :src="qThumb(r.hash)" alt="" loading="lazy" />
              <span v-else class="q-thumb q-thumb-none"></span>
              <span class="q-desc">{{ qDescOf(r) }}</span>
            <span v-if="r.ext === 'gif'" class="q-gif-badge" title="GIF 动图">GIF</span>
            <span v-if="r.status === 'skipped'" class="q-pill q-skipped" :title="r.error">{{ r.ext === 'gif' ? '已跳过·动图' : '已跳过' }}</span>
            <span class="q-time">{{ qTimeOf(r) }}</span>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- 设置卡（收集 / 自动打标 / 目录概率 / 429 / 打标提示词；折叠收纳，原样保留） -->
    <div class="card reveal d3">
      <details>
        <summary class="set-summary">设置（收集 / 自动打标 / 目录概率 / 429 / 提示词）</summary>
        <div class="set-body">
          <div class="switch-row">
            <span class="switch-label" title="收集会话中的图片表情">收集开关</span>
            <ToggleSwitch v-if="collectLoaded" :model-value="collectOn" @update:model-value="toggleCollect" />
          </div>
          <div class="switch-row">
            <span class="switch-label" title="新收集/导入的表情自动加入打标队列（需先在模型页绑定视觉供应商）">自动打标</span>
            <ToggleSwitch v-if="collectLoaded" :model-value="autolabelOn" @update:model-value="toggleAutolabel" />
          </div>
          <div class="switch-row">
            <span class="switch-label" title="bot 携带表情包的比例；100 = 只要模型想发就发（默认）">目录概率</span>
            <span class="prob-wrap">
              <input
                v-model="probText"
                class="prob-input"
                type="number"
                min="0"
                max="100"
                step="1"
                :disabled="!collectLoaded || probBusy"
                @blur="saveProbability"
                @keyup.enter="saveProbability"
              />
              <span>%</span>
            </span>
          </div>
          <div class="switch-row">
            <span class="switch-label" title="开启后打标遇限流将退避重试直到成功（单次等待封顶 60 秒）">429 永不放弃</span>
            <ToggleSwitch v-if="collectLoaded" :model-value="foreverOn" @update:model-value="toggleForever" />
          </div>

          <div v-if="promptLoaded" class="prompt-block">
            <div class="prompt-head">
              <span class="prompt-flag" :class="{ modified: promptModified }">
                打标提示词 · {{ promptModified ? '已自定义' : '默认' }}
              </span>
            </div>
            <textarea
              v-model="promptText"
              class="prompt-input"
              rows="3"
              maxlength="2000"
              placeholder="输入打标系统提示词（留空保存 = 恢复默认）"
            ></textarea>
            <div class="prompt-actions">
              <button class="btn btn-secondary small" :disabled="promptBusy" @click="savePrompt">
                {{ promptBusy ? '保存中…' : '保存' }}
              </button>
              <button class="btn btn-secondary small" :disabled="promptBusy || !promptModified" @click="resetPrompt">
                恢复默认
              </button>
              <span class="prompt-hint">默认：{{ promptDefault }}</span>
            </div>
          </div>

          <!-- UI3p B6 §12.2：GIF 动图打标模式（拼图默认 / 仅首帧 / 跳过） -->
          <div class="gif-mode-block">
            <div class="prompt-head">
              <span class="prompt-flag">GIF 动图打标 · {{ gifMode }}</span>
            </div>
            <div class="gif-mode-row">
              <label v-for="o in gifModeOptions" :key="o.value" class="gif-mode-opt">
                <input
                  type="radio"
                  name="gif-mode"
                  :value="o.value"
                  :checked="gifMode === o.value"
                  :disabled="gifModeBusy"
                  @change="saveGifMode(o.value)"
                />
                <span>{{ o.label }}</span>
              </label>
              <span v-if="gifModeBusy" class="prompt-hint">保存中…</span>
            </div>
            <div class="prompt-hint">
              拼图 = 3 帧横向拼图一次视觉请求（动图表情推荐）；仅首帧 = 取第 1 帧；跳过 = 动图不入打标队列（旧语义）。
              改动即时生效（worker 每次现读），已入队的 gif 行按新模式处理。
            </div>
          </div>
        </div>
      </details>
    </div>

    <!-- 说明卡（保留） -->
    <div class="card reveal d4">
      <div class="card-title">说明</div>
      <div class="hint">
        表情库收集会话中的图片（≤5MB，png/jpg/gif/webp），仅存本地数据目录。「AI 打标」将表情加入后台队列（需先在模型页绑定视觉供应商），worker 串行生成描述，遇限流自动退避；
        队列每 10 秒刷新，完成后该条自动回填描述并高亮提示。带描述的表情会进入机器人回复时的表情目录（配置页可关闭目录注入）。
      </div>
    </div>

    <!-- §2.2 详情抽屉：大图 + 状态徽标 + 描述编辑(0/60) + AI 打标 / 保存描述 / 删除；入队后显示「队列中 · 第 N 位」并禁止重复入队 -->
    <AppDrawer :open="!!editingHash" @close="closeDrawer">
      <div v-if="openItem" class="edit-drawer">
        <div class="eyebrow">DETAIL</div>
        <h2 class="d-title">表情详情</h2>
        <div class="d-head">
          <img class="d-img" :src="stickerRawUrl(openItem.content_hash)" alt="" />
          <span class="d-status" :class="'st-' + statusOf(openItem)">{{ STATUS_META[statusOf(openItem)].label }}</span>
        </div>
        <div v-if="openInQueue" class="d-queue-pos">
          队列中 · 第 {{ openPos }} 位
        </div>
        <textarea
          v-model="editText"
          class="d-textarea"
          rows="3"
          maxlength="60"
          placeholder="描述（同过消毒；留空保存 = 清除标注）"
          @keyup.esc="closeDrawer"
        ></textarea>
        <div class="d-count">{{ editText.length }}/60 · 留空 = 清除标注</div>
        <div class="d-foot">
          <button class="btn btn-secondary small" :disabled="openInQueue" @click="drawerEnqueue">
            <Sparkles :size="12" /> AI 打标
          </button>
          <button class="btn btn-primary small" :disabled="savingEdit || editText === (openItem.description || '')" @click="saveEdit()">
            {{ savingEdit ? '保存中…' : '保存描述' }}
          </button>
          <button class="btn btn-danger-outline small" @click="remove(openItem)">删除</button>
        </div>
      </div>
    </AppDrawer>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 12px; }
.hint { font-size: var(--font-13); color: var(--text-2); }
.small { padding: 4px 8px; font-size: var(--font-12); height: auto; }
/* UI-3j S5 §3.1 状态条：四等宽筛选块（高 56；色点 + 24px mono 数字 + 12px 标签；选中 accent 边框）+ 右「已加载 N 张」+ 分段进度条（高 14 / radius 7） */
.status-bar {
  display: flex; align-items: stretch; gap: 10px; flex-wrap: wrap;
  padding: 10px 14px; border: 1px solid var(--line); border-radius: var(--r-md);
  background: var(--bg-glass); margin-bottom: 12px;
}
.st-cells { flex: 1; display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; min-width: 280px; }
.st-cell {
  display: flex; flex-direction: column; align-items: flex-start; gap: 3px; cursor: pointer;
  height: 56px; padding: 6px 10px;
  border-radius: var(--r-sm); border: 1px solid var(--line);
  background: var(--bg-glass);
  transition: border-color var(--dur-fast), background var(--dur-fast);
}
.st-cell:hover { border-color: var(--line2); }
.st-cell.on { border-color: var(--acc); }
.st-dot { width: 8px; height: 8px; border-radius: 50%; }
.st-num { font-size: 24px; font-weight: 700; color: var(--text-1); line-height: 1; }
.st-label { font-size: 12px; color: var(--text-2); }
.seg-side { display: flex; flex-direction: column; justify-content: center; gap: 6px; min-width: 150px; }
.seg-cap { font-size: var(--font-11); color: var(--text-3); }
.seg-track { display: flex; height: 14px; border-radius: 7px; overflow: hidden; background: var(--surface-2, rgba(255,255,255,0.05)); }
.seg-track span { display: block; height: 100%; }
.seg-labeled { background: #2ECC71; }
.seg-labeling { background: #4C8DFF; }
.seg-failed { background: #FF6E6E; }
.seg-unlabeled { background: var(--text-3); opacity: 0.35; }
/* UI-3j S5 §3.2 工具条：按钮统一 高34px / 13px / padding 0 12px / gap 8px；上传主色，其余描边；全选保持复选框 */
.toolbar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-bottom: 12px; }
.toolbar > .btn, .toolbar .file-label {
  box-sizing: border-box;
  height: 34px; font-size: 13px; padding: 0 12px;
  border-radius: var(--r-sm); border: 1px solid var(--line2);
  background: var(--bg-glass); color: var(--text-1);
  display: inline-flex; align-items: center; justify-content: center; cursor: pointer;
  transition: border-color var(--dur-fast), color var(--dur-fast), background var(--dur-fast);
}
.toolbar > .btn:hover:not(:disabled), .toolbar .file-label:hover { border-color: var(--acc); color: var(--acc); }
.toolbar > .btn:disabled { opacity: 0.5; cursor: default; }
.toolbar .btn-primary { background: var(--acc); color: #0A0B0D; border-color: var(--acc); font-weight: 600; }
.toolbar .btn-primary:hover { filter: brightness(1.06); color: #0A0B0D; }
.toolbar-spacer { flex: 1; }
.search { width: 200px; height: 34px; padding: 0 10px; font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--bg-glass); color: var(--text-1); }
.sel { width: 110px; height: 34px; padding: 0 8px; font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--bg-glass); color: var(--text-1); }
.import-line { font-size: var(--font-12); color: var(--ok); margin-bottom: 10px; }
.import-line.bad { color: var(--danger); }
/* UI-3j S5 §3.3 网格：最小宽 150px；缩略图 1:1 radius 8；描述单行 ellipsis；底行 使用/来源 + 三 20px 图标按钮 */
.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 10px; }
.sticker-cell {
  position: relative; cursor: pointer;
  border-radius: 8px; border: 1px solid var(--line);
  overflow: hidden; background: var(--bg-glass);
  transition: border-color var(--dur-fast), box-shadow var(--dur-fast);
}
.sticker-cell:hover { border-color: var(--line2); }
.sticker-cell.selected { border-color: var(--acc); }
/* 完成高亮 1.2s（仅 box-shadow，无位移） */
.sticker-cell.flash { animation: stkFlash 1.2s var(--ez); }
@keyframes stkFlash { 0%, 60% { box-shadow: 0 0 0 2px #2ECC71; } 100% { box-shadow: 0 0 0 0 transparent; } }
.sticker-cell img {
  width: 100%; aspect-ratio: 1 / 1; object-fit: cover; display: block;
  background: rgba(0, 0, 0, 0.2);
}
.cell-check {
  position: absolute; top: 6px; left: 6px; z-index: 3;
  width: 16px; height: 16px; cursor: pointer;
  opacity: 0; transition: opacity var(--dur-fast);
}
.sticker-cell:hover .cell-check, .sticker-cell.selected .cell-check { opacity: 1; }
/* 左上 18px 状态角标（复选框右侧，避免 hover 时叠压） */
.cell-status {
  position: absolute; top: 6px; left: 30px; z-index: 2;
  display: inline-flex; align-items: center; justify-content: center;
  width: 18px; height: 18px; border-radius: 50%;
  background: rgba(0, 0, 0, 0.55);
}
.sticker-cell:hover .cell-status, .sticker-cell.selected .cell-status { opacity: 0.4; }
.st-labeled .cell-status, .cell-status.st-labeled { color: #2ECC71; }
.st-failed .cell-status, .cell-status.st-failed { color: #FF6E6E; }
.st-labeling .cell-status, .cell-status.st-labeling { color: #4C8DFF; }
.cs-mark { display: inline-flex; color: #2ECC71; }
.cs-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--text-3); display: block; }
/* 打标中青绿脉冲环（常驻动画仅 opacity/transform） */
.cs-pulse {
  width: 12px; height: 12px; border-radius: 50%;
  border: 2px solid #4C8DFF;
  animation: stkPulse 1.4s ease-in-out infinite;
}
@keyframes stkPulse { 0%, 100% { opacity: 0.4; transform: scale(0.8); } 50% { opacity: 1; transform: scale(1.1); } }
/* 描述单行 12px ellipsis（title 全文；未打标「待打标」text-3） */
.sticker-desc {
  position: absolute; left: 0; right: 0; bottom: 24px;
  padding: 3px 8px; font-size: 12px; line-height: 1.3;
  color: #fff; background: rgba(0, 0, 0, 0.55);
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  pointer-events: none;
}
.sticker-desc.none { color: var(--text-3); }
/* 底行：使用 N · 来源会话名（左）+ 三 20px 图标按钮（右，hover 浮现） */
.sticker-foot {
  position: absolute; left: 0; right: 0; bottom: 0;
  display: flex; justify-content: space-between; align-items: center; gap: 6px;
  padding: 2px 6px; font-size: 10px; line-height: 1.4;
  color: #fff; background: rgba(0, 0, 0, 0.72);
}
.st-info { min-width: 0; display: flex; align-items: center; gap: 5px; }
.st-use { font-variant-numeric: tabular-nums; flex: none; }
.st-gif-badge {
  font: 600 10px/1 var(--font-mono);
  padding: 1px 4px;
  border-radius: 4px;
  color: var(--acc);
  border: 1px solid var(--line2);
  flex: none;
}
.st-src {
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
  max-width: 84px; opacity: 0.85;
}
.st-ops { display: flex; gap: 2px; flex: none; opacity: 0; transition: opacity var(--dur-fast); }
.sticker-cell:hover .st-ops { opacity: 1; }
.cell-ico {
  display: inline-flex; align-items: center; justify-content: center;
  width: 20px; height: 20px; border-radius: 4px;
  border: none; background: rgba(255, 255, 255, 0.14); color: #fff; cursor: pointer;
  transition: background var(--dur-fast), color var(--dur-fast);
}
.cell-ico:hover { background: rgba(255, 255, 255, 0.28); color: #4C8DFF; }
.cell-ico.danger:hover { color: #FF6E6E; }
/* 选择条 */
.batch-bar {
  position: sticky; bottom: 0; z-index: 20;
  display: flex; align-items: center; gap: 10px;
  padding: 10px 16px; border: 1px solid var(--line2); border-radius: var(--r-md);
  background: var(--bg-glass); backdrop-filter: blur(14px); box-shadow: var(--shadow-card);
}
.batch-count { font-size: var(--font-13); color: var(--text-1); font-weight: 600; }
/* UI-3j S5 §3.4 队列卡：单一折叠机制（卡头 chevron，点击整行切换）；正文只列活动条目；已完成折叠一行 */
.queue-head {
  display: flex; align-items: center; gap: 12px; flex-wrap: wrap;
  cursor: pointer; font-size: var(--font-13); padding: 2px 0; user-select: none;
}
.queue-head .ql-btns { user-select: auto; }
.q-chev { display: inline-flex; color: var(--text-3); transition: transform var(--dur-fast); }
.q-chev.open { transform: rotate(90deg); }
.ql-main { font-weight: 600; color: var(--text-1); }
.ql-stats { color: var(--text-2); font-size: var(--font-12); }
.ql-btns { display: inline-flex; gap: 8px; margin-left: auto; }
.ql-mini { display: inline-flex; align-items: center; gap: 6px; }
.mini-track { width: 80px; height: 6px; border-radius: 3px; background: var(--surface-2, rgba(255,255,255,0.05)); overflow: hidden; }
.mini-fill { display: block; height: 100%; background: var(--ok); }
.mini-num { font-size: var(--font-11); color: var(--text-3); }
.queue-body { margin-top: 10px; display: flex; flex-direction: column; gap: 8px; }
.q-search { margin-bottom: 2px; }
.q-search input { width: 240px; height: 30px; padding: 0 10px; font-size: var(--font-12); border: 1px solid var(--line2); border-radius: var(--r-sm); background: var(--bg-glass); color: var(--text-1); }
.q-active { display: flex; flex-direction: column; gap: 4px; }
.q-row {
  display: flex; align-items: center; gap: 8px;
  padding: 4px 6px; border-radius: var(--r-sm);
}
.q-row:hover { background: rgba(255, 255, 255, 0.04); }
.q-row.compact { padding: 2px 6px; }
.q-thumb {
  width: 32px; height: 32px; flex: none; object-fit: cover;
  border-radius: 6px; border: 1px solid var(--line); background: rgba(0, 0, 0, 0.3);
}
.q-thumb-none {
  display: inline-flex; align-items: center; justify-content: center;
  font-size: 10px; color: var(--text-3);
}
.q-desc {
  font-size: var(--font-12); color: var(--text-1); flex: 1; min-width: 0;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.q-pill {
  flex: none; font-size: var(--font-11); padding: 1px 8px; border-radius: var(--r-pill);
  border: 1px solid var(--line2); color: var(--text-2);
}
.q-pill.q-pending { color: var(--text-2); }
.q-pill.q-running { color: #4C8DFF; border-color: #4C8DFF; }
.q-pill.q-failed { color: #FF6E6E; border-color: #FF6E6E; }
.q-pill.q-done { color: #2ECC71; border-color: #2ECC71; }
/* UI3k §3：skipped（gif 终态）中性色，归终态类展示；hover/title 带跳过原因 */
.q-pill.q-skipped { color: var(--text-3); border-color: var(--line2); }
.q-attempts { font-size: var(--font-11); color: var(--text-3); flex: none; }
.q-err {
  font-size: var(--font-11); color: var(--danger); flex: none;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 220px;
}
.q-ops { display: inline-flex; gap: 4px; flex: none; }
.q-time { font-size: var(--font-11); color: var(--text-3); flex: none; }
.q-empty { font-size: var(--font-12); color: var(--text-3); padding: 8px 4px; }
.q-done { border-top: 1px dashed var(--line); padding-top: 8px; }
.q-done-toggle {
  display: flex; align-items: center; gap: 6px; cursor: pointer;
  font-size: var(--font-12); color: var(--text-2); user-select: none;
}
.q-done-list { margin-top: 6px; display: flex; flex-direction: column; gap: 2px; }
.btn-link { background: none; border: none; padding: 0 4px; color: var(--acc); cursor: pointer; font-size: var(--font-12); }
.btn-link.danger { color: var(--danger); }
.btn-link:disabled { opacity: 0.5; cursor: default; }
.btn.tiny { height: 22px; padding: 0 6px; font-size: var(--font-11); }
/* 设置卡 */
.set-summary { cursor: pointer; font-size: var(--font-14); font-weight: 600; color: var(--text-1); user-select: none; list-style: none; }
.set-summary::-webkit-details-marker { display: none; }
.set-body { margin-top: 12px; display: flex; flex-direction: column; gap: 10px; }
.switch-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.prob-wrap { display: inline-flex; align-items: center; gap: 4px; }
.prob-input {
  width: 56px; padding: 2px 6px; font-size: var(--font-13);
  border: 1px solid var(--line); border-radius: var(--r-sm);
  background: var(--bg-glass); color: var(--text-1);
}
.prompt-block { margin-top: 6px; }
/* UI3p B6 §12.2：GIF 打标模式块（与 prompt-block 同区样式） */
.gif-mode-block { margin-top: 12px; padding-top: 10px; border-top: 1px dashed var(--line); }
.gif-mode-block .prompt-flag { font-family: var(--font-mono); }
.gif-mode-row { display: flex; align-items: center; gap: 14px; flex-wrap: wrap; }
.gif-mode-opt { display: inline-flex; align-items: center; gap: 5px; font-size: var(--font-12); color: var(--text-2); cursor: pointer; }
.gif-mode-opt input { accent-color: var(--acc); margin: 0; }
.prompt-head { display: flex; justify-content: space-between; margin-bottom: 6px; }
.prompt-flag { font-size: var(--font-12); color: var(--text-2); }
.prompt-flag.modified { color: var(--acc); }
.prompt-input {
  width: 100%; box-sizing: border-box; resize: vertical; padding: 8px;
  font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm);
  background: var(--bg-glass); color: var(--text-1);
}
.prompt-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-top: 8px; }
.prompt-hint { font-size: var(--font-12); color: var(--text-3); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 360px; }
/* 详情抽屉 */
.edit-drawer { display: flex; flex-direction: column; gap: 10px; }
.d-title { font-size: 18px; font-weight: 600; margin: 4px 0 2px; color: var(--text-1); }
.d-head { display: flex; align-items: flex-start; gap: 12px; }
.d-img {
  width: 140px; height: 140px; object-fit: cover;
  border-radius: var(--r-sm); border: 1px solid var(--line); flex: none;
}
.d-status {
  align-self: flex-start; margin-top: 4px;
  font-size: var(--font-12); padding: 2px 8px; border-radius: var(--r-pill);
  border: 1px solid var(--line2); color: var(--text-2);
}
.d-status.st-labeled { color: var(--ok); border-color: var(--ok); }
.d-status.st-labeling { color: #4C8DFF; border-color: #4C8DFF; }
.d-status.st-failed { color: var(--danger); border-color: var(--danger); }
.d-queue-pos { font-size: var(--font-13); color: var(--acc-cyan, #22d3ee); }
.d-textarea {
  width: 100%; box-sizing: border-box; resize: vertical; padding: 8px;
  font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm);
  background: var(--bg-glass); color: var(--text-1);
}
.d-count { font-size: var(--font-12); color: var(--text-3); }
.d-foot { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
/* 通用 */
.check-label {
  display: flex; align-items: center; gap: 6px;
  font-size: var(--font-13); color: var(--text-2); cursor: pointer; user-select: none;
}
.more-row { margin-top: 12px; }
@media (prefers-reduced-motion: reduce) {
  .cs-pulse { animation: none; }
  .sticker-cell.flash { animation: none; box-shadow: 0 0 0 2px var(--ok); }
}
</style>
