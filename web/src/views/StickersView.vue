<script setup lang="ts">
// UI-3h T2 表情库打标工作台（§2.1 先核实 API；§2.2 页面结构；§2.3 功能零丢失逐项打勾）
//
// §2.1 核实记录（写入报告 §0）：
//   - 打标队列端点 GET /api/stickers/label_queue → { ok, pending, running, failed, done, items }
//   - 条目字段 LabelTaskRow { id, hash, status, attempts, error, created_at, updated_at }
//   - 状态枚举 status: 'pending' | 'running' | 'done' | 'failed'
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
  getLabelPrompt,
  getLabelQueue,
  getStickers,
  importStickers,
  putConfig,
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
import RecordPanel from '../components/RecordPanel.vue'
import type { RPColumn, RPFilter } from '../components/RecordPanel.vue'
import { useChatName } from '../composables/useChatName'

const GRID_PAGE = 60
const { chatName, refresh: refreshChats } = useChatName()

// ---------- 四状态（§2.1 判定） ----------
type StkStatus = 'labeled' | 'labeling' | 'failed' | 'unlabeled'
const STATUS_META: Record<StkStatus, { label: string; color: string }> = {
  labeled: { label: '已打标', color: 'var(--ok)' },
  labeling: { label: '打标中', color: 'var(--acc-cyan, #22d3ee)' },
  failed: { label: '失败', color: 'var(--danger)' },
  unlabeled: { label: '未打标', color: 'var(--text-3)' },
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
const queue = ref<{ pending: number; running: number; failed: number; done: number; items: LabelTaskRow[] } | null>(null)
const queueOpen = ref(false)
const retryBusy = ref(false)
const QUEUE_STATUS: Record<string, string> = { pending: '待打标', running: '处理中', done: '已完成', failed: '失败' }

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
function queueBusy() {
  return !!queue.value && queue.value.running > 0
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

const queueRows = computed(() => (queue.value?.items ?? []).map((r) => ({ ...r })))
const queueColumns: RPColumn[] = [
  { key: 'hash', label: 'hash', mono: true, fmt: (_r, v) => `${String(v).slice(0, 10)}…` },
  { key: 'status', label: '状态', fmt: (_r, v) => QUEUE_STATUS[String(v)] ?? String(v), dangerWhen: (r) => r.status === 'failed' },
  { key: 'attempts', label: '尝试' },
  { key: 'error', label: '错误', fmt: (r, v) => (r.status === 'done' ? '—' : cellOf(v)) },
]
function cellOf(v: unknown): string {
  const s = String(v ?? '')
  return s.length > 40 ? s.slice(0, 40) + '…' : s
}
const queueFilters: RPFilter[] = [
  { key: 'status', label: '状态', options: ['pending', 'running', 'done', 'failed'].map((s) => ({ label: QUEUE_STATUS[s], value: s })) },
]
const queueSummary = computed(() => {
  if (!queue.value) return ['打标队列 · 0 项 · 空闲']
  const q = queue.value
  return [
    `打标队列 · ${q.items.length} 项 · ${queueBusy() ? '进行中' : '空闲'}`,
    `待打标 ${q.pending} · 处理中 ${q.running} · 已完成 ${q.done} · 失败 ${q.failed}`,
  ]
})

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

let pollTimer: ReturnType<typeof setInterval> | null = null
onMounted(() => {
  load(true)
  loadCollectFlag()
  loadQueue()
  loadPrompt()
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

    <!-- §2.2 状态条：四格（未打标/打标中/已打标/失败，色点+数量+标签，点击筛选）+ 右侧分段进度条 -->
    <div class="status-bar">
      <div class="st-cell" v-for="s in segs" :key="s.key" :class="{ on: statusFilter === s.key }" @click="statusFilter = statusFilter === s.key ? 'all' : s.key">
        <span class="st-dot" :style="{ background: STATUS_META[s.key].color }"></span>
        <span class="st-num">{{ s.count }}</span>
        <span class="st-label">{{ STATUS_META[s.key].label }}</span>
      </div>
      <div class="seg-progress">
        <div class="seg-track">
          <span
            v-for="s in segs" :key="s.key"
            :class="'seg-' + s.key"
            :style="{ flexGrow: s.count || 0, flexBasis: 0, minWidth: s.count ? 6 : 0 }"
            :title="`${STATUS_META[s.key].label} ${s.count}`"
          ></span>
        </div>
        <span class="seg-cap">已打标 {{ statusCounts.labeled }} / 已加载 {{ items.length }} 张</span>
      </div>
    </div>

    <!-- 工具条：搜索(描述) / 排序(时间/使用次数/状态) / 刷新 / 上传 / 导出 / 补全未标注 / 全选 -->
    <div class="card reveal d1">
      <div class="toolbar">
        <input v-model="search" class="input search" placeholder="搜索描述" />
        <select v-model="sort" class="input sel">
          <option value="time">按时间</option>
          <option value="uses">按使用次数</option>
          <option value="status">按状态</option>
        </select>
        <button class="btn btn-secondary small" @click="load(true)">刷新</button>
        <span class="toolbar-spacer"></span>
        <label class="btn btn-secondary file-label">
          <input type="file" accept="application/json,.json" class="hidden-input" @change="onImportFile" />
          上传
        </label>
        <button class="btn btn-secondary small" @click="doExport">导出</button>
        <button class="btn btn-secondary small" :disabled="!items.length || enqueueBusy" @click="enqueueMissing">
          补全未标注
        </button>
        <label class="check-label" title="全选已加载表情">
          <input type="checkbox" :checked="allSelected" :disabled="!items.length" @change="allSelected ? clearSelection() : selectAllAll()" />
          <span>全选</span>
        </label>
      </div>

      <div v-if="importBusy || importResult" class="import-line" :class="{ bad: importResult.startsWith('导入失败') }">
        {{ importBusy ? '导入中…' : importResult }}
      </div>

      <!-- 网格卡：1:1 lazy 缩略图 + 左上状态角标 + 描述两行(未打标=待打标) + 底行(使用次数·来源会话名) + 悬浮复选框/操作 -->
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
            <!-- 未打标灰点 / 打标中青绿脉冲环 / 已打标绿勾 / 失败红叹号（内联 SVG，currentColor） -->
            <span v-if="statusOf(m) === 'labeled'" class="cs-mark cs-ok"><Check :size="11" /></span>
            <svg v-else-if="statusOf(m) === 'failed'" viewBox="0 0 24 24" width="11" height="11" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M12 5v9M12 18h.01"/></svg>
            <span v-else-if="statusOf(m) === 'labeling'" class="cs-pulse"></span>
            <span v-else class="cs-dot"></span>
          </span>
          <img :src="stickerRawUrl(m.content_hash)" alt="" loading="lazy" />
          <div class="sticker-desc" :title="m.description || ''">{{ m.description || '待打标' }}</div>
          <div class="sticker-foot">
            <span class="st-use">使用 {{ m.use_count }}</span>
            <span class="st-src" :title="m.chat_id">{{ m.chat_id === 'import' ? '导入' : chatName(m.chat_id) }}</span>
          </div>
          <div class="mask">
            <button class="btn btn-secondary small" title="加入打标队列" @click.stop="enqueueSingle(m.content_hash)"><Sparkles :size="12" /></button>
            <button class="btn btn-secondary small" title="编辑描述" @click.stop="openDetail(m)"><Pencil :size="12" /></button>
            <button class="btn btn-danger-outline small" title="删除" @click.stop="remove(m)"><Trash2 :size="12" /></button>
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

    <!-- 打标队列卡：标题行（实时计数 等待/进行中/失败 + 迷你进度 + 补全未标注/重试失败）；展开 = RecordPanel -->
    <div v-if="queue" class="card reveal d2">
      <details :open="queueOpen" @toggle="queueOpen = ($event.target as HTMLDetailsElement).open">
        <summary class="queue-line">
          <span class="ql-main">打标队列</span>
          <span class="ql-stats">等待 {{ queue.pending }} · 进行中 {{ queue.running }} · 失败 {{ queue.failed }}</span>
          <span class="ql-mini">
            <span class="mini-track"><span class="mini-fill" :style="{ width: queuePct + '%' }"></span></span>
            <span class="mini-num">{{ queuePct }}%</span>
          </span>
          <span class="ql-btns">
            <button class="btn btn-secondary small" :disabled="enqueueBusy" @click="enqueueMissing">补全未标注</button>
            <button v-if="queue.failed > 0" class="btn btn-danger-outline small" :disabled="retryBusy" @click="retryFailed">
              {{ retryBusy ? '重排中…' : '重试失败' }}
            </button>
          </span>
        </summary>
        <div class="queue-body">
          <RecordPanel
            :rows="queueRows"
            :columns="queueColumns"
            :filters="queueFilters"
            :total="queue.items.length"
            :summary-lines="queueSummary"
            long-key="error"
            drawer-title="打标队列"
            empty-text="队列为空（新收集/导入的表情自动入队，或点「补全未标注」）"
          >
            <template #drawer-actions="{ row }">
              <button
                v-if="String(row.status) === 'pending' || String(row.status) === 'failed'"
                class="btn btn-danger-outline small"
                @click="removeQueueItem(row as unknown as LabelTaskRow)"
              >移除</button>
            </template>
          </RecordPanel>
        </div>
      </details>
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
/* §2.2 状态条 */
.status-bar {
  display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
  padding: 10px 14px; border: 1px solid var(--line); border-radius: var(--r-md);
  background: var(--bg-glass); margin-bottom: 12px;
}
.st-cell {
  display: inline-flex; align-items: center; gap: 6px; cursor: pointer;
  padding: 4px 10px; border-radius: var(--r-sm); border: 1px solid transparent;
  transition: border-color var(--dur-fast), background var(--dur-fast);
}
.st-cell:hover { border-color: var(--line2); }
.st-cell.on { border-color: var(--line2); background: var(--surface-2, rgba(255,255,255,0.03)); }
.st-dot { width: 8px; height: 8px; border-radius: 50%; }
.st-num { font-size: 15px; font-weight: 700; color: var(--text-1); }
.st-label { font-size: var(--font-12); color: var(--text-2); }
.seg-progress { flex: 1; min-width: 160px; display: flex; flex-direction: column; gap: 4px; }
.seg-track { display: flex; height: 8px; border-radius: 4px; overflow: hidden; background: var(--surface-2, rgba(255,255,255,0.05)); }
.seg-track span { display: block; height: 100%; }
.seg-labeled { background: var(--ok); }
.seg-labeling { background: var(--acc-cyan, #22d3ee); }
.seg-failed { background: var(--danger); }
.seg-unlabeled { background: var(--text-3); opacity: 0.5; }
.seg-cap { font-size: var(--font-11); color: var(--text-3); }
/* 工具条 */
.toolbar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-bottom: 12px; }
.toolbar-spacer { flex: 1; }
.search { width: 220px; height: 34px; padding: 0 10px; font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--bg-glass); color: var(--text-1); }
.sel { width: 120px; height: 34px; padding: 0 8px; font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--bg-glass); color: var(--text-1); }
.import-line { font-size: var(--font-12); color: var(--ok); margin-bottom: 10px; }
.import-line.bad { color: var(--danger); }
/* 网格（自适应 6~8 列；1:1 缩略图 lazy） */
.grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(110px, 1fr)); gap: 8px; }
.sticker-cell {
  position: relative; cursor: pointer;
  border-radius: var(--r-sm); border: 1px solid var(--line);
  overflow: hidden; background: var(--bg-glass);
  transition: border-color var(--dur-fast), box-shadow var(--dur-fast);
}
.sticker-cell:hover { border-color: var(--line2); }
.sticker-cell.selected { border-color: var(--acc); }
/* §2.2 完成高亮 1.2s（仅 box-shadow，无位移） */
.sticker-cell.flash { animation: stkFlash 1.2s var(--ez); }
@keyframes stkFlash { 0%, 60% { box-shadow: 0 0 0 2px var(--ok); } 100% { box-shadow: 0 0 0 0 transparent; } }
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
/* §2.2 左上状态角标 */
.cell-status {
  position: absolute; top: 6px; left: 6px; z-index: 2;
  display: inline-flex; align-items: center; justify-content: center;
  width: 18px; height: 18px; border-radius: 50%;
  background: rgba(0, 0, 0, 0.55);
}
.sticker-cell:hover .cell-status, .sticker-cell.selected .cell-status { opacity: 0.4; }
.st-labeled .cell-status, .cell-status.st-labeled { color: var(--ok); }
.st-failed .cell-status, .cell-status.st-failed { color: var(--danger); }
.st-labeling .cell-status, .cell-status.st-labeling { color: var(--acc-cyan, #22d3ee); }
.cs-mark { display: inline-flex; color: var(--ok); }
.cs-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--text-3); display: block; }
/* 打标中青绿脉冲环（常驻动画仅 opacity/transform） */
.cs-pulse {
  width: 14px; height: 14px; border-radius: 50%;
  border: 2px solid var(--acc-cyan, #22d3ee);
  animation: stkPulse 1.4s ease-in-out infinite;
}
@keyframes stkPulse { 0%, 100% { opacity: 0.4; transform: scale(0.8); } 50% { opacity: 1; transform: scale(1.1); } }
/* 描述两行 + 底行（使用次数·来源） */
.sticker-desc {
  position: absolute; left: 0; right: 0; bottom: 18px;
  padding: 2px 6px; font-size: var(--font-11); line-height: 1.3;
  color: #fff; background: rgba(0, 0, 0, 0.55);
  overflow: hidden; text-overflow: ellipsis; display: -webkit-box;
  -webkit-line-clamp: 2; -webkit-box-orient: vertical;
  pointer-events: none;
}
.sticker-foot {
  position: absolute; left: 0; right: 0; bottom: 0;
  display: flex; justify-content: space-between; align-items: center;
  padding: 1px 6px; font-size: 10px; line-height: 1.4;
  color: #fff; background: rgba(0, 0, 0, 0.72);
  pointer-events: none;
}
.st-use { font-variant-numeric: tabular-nums; }
.st-src {
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 55%;
  opacity: 0.85;
}
/* 悬浮操作 */
.mask {
  position: absolute; inset: 0; z-index: 2;
  background: rgba(0, 0, 0, 0.5);
  display: none; align-items: center; justify-content: center;
  gap: 6px; flex-wrap: wrap; padding: 6px;
}
.sticker-cell:hover .mask { display: flex; }
/* 选择条 */
.batch-bar {
  position: sticky; bottom: 0; z-index: 20;
  display: flex; align-items: center; gap: 10px;
  padding: 10px 16px; border: 1px solid var(--line2); border-radius: var(--r-md);
  background: var(--bg-glass); backdrop-filter: blur(14px); box-shadow: var(--shadow-card);
}
.batch-count { font-size: var(--font-13); color: var(--text-1); font-weight: 600; }
/* 队列卡 */
.queue-line {
  display: flex; align-items: center; gap: 12px; flex-wrap: wrap;
  cursor: pointer; font-size: var(--font-13); padding: 4px 0;
  user-select: none; list-style: none;
}
.queue-line::-webkit-details-marker { display: none; }
.queue-line::before { content: '▸'; color: var(--text-3); transition: transform var(--dur-fast); }
details[open] > .queue-line::before { transform: rotate(90deg); }
.ql-main { font-weight: 600; color: var(--text-1); }
.ql-stats { color: var(--text-2); font-size: var(--font-12); }
.ql-err { color: var(--danger); font-size: var(--font-12); }
.ql-btns { display: inline-flex; gap: 8px; margin-left: auto; }
.ql-mini { display: inline-flex; align-items: center; gap: 6px; }
.mini-track { width: 80px; height: 6px; border-radius: 3px; background: var(--surface-2, rgba(255,255,255,0.05)); overflow: hidden; }
.mini-fill { display: block; height: 100%; background: var(--ok); }
.mini-num { font-size: var(--font-11); color: var(--text-3); }
.queue-body { margin-top: 10px; }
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
.d-status.st-labeling { color: var(--acc-cyan, #22d3ee); border-color: var(--acc-cyan, #22d3ee); }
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
