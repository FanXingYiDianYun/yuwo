<script setup lang="ts">
// UI-3g W4 表情库整页重塑（先列既有功能并逐项映射到新结构；规格无存储支撑的项按报告注记保留/省略）：
// 既有功能 → 新位置：
//  上传/导入 JSON（importStickers）→ 工具条「上传」+ 拖放区（进度=导入中，结果行=导入 X 跳过 Y）
//  收集/自动打标/目录概率/429 开关 → 「设置」折叠卡（原样保留）
//  打标提示词（默认/自定义/保存/恢复）→ 设置折叠卡内（原样保留）
//  网格 1:1 缩略图 + 描述 + 已标注徽标 → 主卡网格（自适应 6~8 列；lazy；名称=描述，无 name 字段）
//  多选/全选/取消 + 批量打标/批量删除（ConfirmDialog）→ 工具条（全选/补全未标注）+ 底部粘选条（选中>0 出现）
//  单条 打标/编辑描述/删除 → 网格 hover 操作；编辑走 AppDrawer（大图预览+描述，替代旧 modal）
//  打标队列 状态聚合 + 10s 轮询 + 行内 15 行分页 → 折叠一行「队列 · N 项 · 空闲/进行中」，展开 = RecordPanel
//    + 重试失败 + 行详情抽屉内「移除」（RecordPanel drawer-actions 槽）
//  分页 50/页 → 60/页 + 加载更多
// 规格项映射注记（报告 §W4 同步）：
//  - 「名称/标签 chips/关键词」无存储字段（stickers 表仅 hash/ext/bytes/chat_id/sender/first_seen/use_count/description）→ 卡片名称=描述；标签 chips 省略
//  - 「来源/启用」过滤无存储字段 → 过滤 = 全部/已打标/未打标；「启用」过滤省略
//  - 「排序 时间/名称」= first_seen 降序 / 描述字典序（已加载范围内本地排序）
//  - 「开始/暂停」无后端端点（零后端改动）→ 保留「重试失败」（retryFailedLabels）；暂停省略
//  - 描述编辑 0/60 字 + 留空清除（既有行为保留）
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { Check, Image as ImageIcon, Pencil } from 'lucide-vue-next'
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

const GRID_PAGE = 60

// ---------- 主网格（搜索/过滤/排序 + 60/页加载更多） ----------
const items = ref<StickerMeta[]>([])
const total = ref(0)
const offset = ref(0)
const loading = ref(true)
const gridPage = ref(1)
const search = ref('')
const filter = ref<'all' | 'labeled' | 'unlabeled'>('all')
const sort = ref<'time' | 'name'>('time')

const displayItems = computed(() => {
  let list = items.value
  const q = search.value.trim().toLowerCase()
  if (q) {
    list = list.filter((m) =>
      (m.description ?? '').toLowerCase().includes(q) ||
      m.content_hash.toLowerCase().includes(q) ||
      m.chat_id.toLowerCase().includes(q),
    )
  }
  if (filter.value === 'labeled') list = list.filter((m) => m.description)
  else if (filter.value === 'unlabeled') list = list.filter((m) => !m.description)
  return [...list].sort((a, b) =>
    sort.value === 'time'
      ? b.first_seen - a.first_seen
      : String(a.description ?? '').localeCompare(String(b.description ?? ''), 'zh'),
  )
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

// 加载更多：先把已加载范围内未显示的翻完，再取服务端下一页
function loadMore() {
  if (hasMoreLocal.value) gridPage.value++
  else load()
}

// ---------- 收集/自动打标/概率/429（设置卡，原样保留） ----------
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

// ---------- 批量选择（粘选条；选中>0 出现） ----------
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

// ---------- 编辑描述（AppDrawer 大图预览 + 0/60；替代旧 modal） ----------
const editingHash = ref('')
const editText = ref('')
const savingEdit = ref(false)
const editingItem = computed(() => items.value.find((m) => m.content_hash === editingHash.value) ?? null)
function startEdit(m: StickerMeta) {
  editingHash.value = m.content_hash
  editText.value = m.description || ''
}
function cancelEdit() {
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
    cancelEdit()
  } catch { /* toast 已提示 */ } finally {
    savingEdit.value = false
  }
}

// ---------- 上传/导入（拖放区 + 文件选择；进度=导入中；结果行） ----------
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

// ---------- 打标队列（折叠一行；展开 = RecordPanel；10s 轮询） ----------
const queue = ref<{ pending: number; running: number; failed: number; done: number; items: LabelTaskRow[] } | null>(null)
const queueOpen = ref(false)
const retryBusy = ref(false)
const QUEUE_STATUS: Record<string, string> = { pending: '待打标', running: '处理中', done: '已完成', failed: '失败' }

async function loadQueue() {
  try {
    queue.value = await getLabelQueue()
  } catch { /* 轮询静默失败 */ }
}
function queueBusy() {
  return !!queue.value && queue.value.running > 0
}
function queueCount() {
  if (!queue.value) return 0
  return queue.value.items.length
}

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

    <!-- 工具条：搜索 + 过滤（已打标/未打标）+ 排序（时间/名称）+ 刷新 + 上传/导出 -->
    <div class="card reveal d1">
      <div class="toolbar">
        <input v-model="search" class="input search" placeholder="搜索描述 / hash / 会话" />
        <select v-model="filter" class="input sel">
          <option value="all">全部</option>
          <option value="labeled">已打标</option>
          <option value="unlabeled">未打标</option>
        </select>
        <select v-model="sort" class="input sel">
          <option value="time">按时间</option>
          <option value="name">按名称</option>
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

      <!-- 网格（1:1 缩略图 lazy + 名称=描述 + 已标注徽标；hover 复选框 + 编辑/打标/删除；60/页） -->
      <div v-if="shownItems.length" class="grid">
        <div
          v-for="m in shownItems"
          :key="m.content_hash"
          class="sticker-cell"
          :class="{ selected: selected.has(m.content_hash) }"
        >
          <input
            type="checkbox"
            class="cell-check"
            :checked="selected.has(m.content_hash)"
            @click.stop
            @change="toggleSelect(m.content_hash)"
          />
          <span v-if="m.description" class="cell-badge" title="已标注"><Check :size="12" /></span>
          <img :src="stickerRawUrl(m.content_hash)" alt="" loading="lazy" />
          <div class="sticker-desc" :title="m.description || ''">{{ m.description || '未标注' }}</div>
          <div class="mask">
            <button class="btn btn-secondary small" title="加入打标队列" @click="enqueueSingle(m.content_hash)">打标</button>
            <button class="btn btn-secondary small" title="编辑描述" @click="startEdit(m)"><Pencil :size="12" /></button>
            <button class="btn btn-danger-outline small" title="删除" @click="remove(m)">删除</button>
          </div>
        </div>
      </div>
      <EmptyState
        v-else-if="!loading"
        :icon="ImageIcon"
        title="表情库还是空的"
        description="在会话中给机器人发送图片即可自动收集（≤5MB，png/jpg/gif/webp）；或用右上「上传」导入导出的 JSON"
      />
      <div v-if="hasMoreLocal || hasMoreServer" class="more-row">
        <button class="btn btn-secondary" :disabled="loading" @click="loadMore">加载更多</button>
      </div>
    </div>

    <!-- 多选批量条（sticky 底部；选中 >0 出现）：已选 N / 批量打标 / 批量删除（ConfirmDialog）/ 取消 -->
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

    <!-- 打标队列卡：默认折叠一行「队列 · N 项 · 空闲/进行中」；展开 = RecordPanel + 重试失败 + 抽屉内移除 -->
    <div v-if="queue" class="card reveal d2">
      <details :open="queueOpen" @toggle="queueOpen = ($event.target as HTMLDetailsElement).open">
        <summary class="queue-line">
          <span class="ql-main">打标队列 · {{ queueCount() }} 项 · {{ queueBusy() ? '进行中' : '空闲' }}</span>
          <span class="ql-stats">
            待打标 {{ queue.pending }} · 处理中 {{ queue.running }} · 已完成 {{ queue.done }} · 失败 {{ queue.failed }}
          </span>
          <span v-if="queue.failed > 0" class="ql-err">失败 {{ queue.failed }}</span>
        </summary>
        <div class="queue-body">
          <div class="queue-actions">
            <button v-if="queue.failed > 0" class="btn btn-secondary small" :disabled="retryBusy" @click="retryFailed">
              {{ retryBusy ? '重排中…' : '重试失败' }}
            </button>
            <button class="btn btn-link small" @click="loadQueue">刷新</button>
          </div>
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

    <!-- 设置卡（收集/自动打标/目录概率/429/提示词；折叠收纳，功能原样保留） -->
    <div class="card reveal d3">
      <details>
        <summary class="set-summary">设置（收集 / 自动打标 / 目录概率 / 提示词）</summary>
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
            <span class="switch-label" title="bot 携带表情包的比例；100 = 只要模型想发就发（默认）；调低可节省目录 token">目录概率</span>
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

    <!-- 编辑描述抽屉（大图预览 + 0/60；替代旧 modal；留空保存 = 清除标注） -->
    <AppDrawer :open="!!editingHash" @close="cancelEdit">
      <div v-if="editingItem" class="edit-drawer">
        <div class="eyebrow">EDIT</div>
        <h2 class="d-title">编辑描述</h2>
        <img class="d-img" :src="stickerRawUrl(editingItem.content_hash)" alt="" />
        <textarea
          v-model="editText"
          class="d-textarea"
          rows="3"
          maxlength="60"
          placeholder="输入描述（同过消毒；留空保存 = 清除标注）"
          @keyup.esc="cancelEdit"
        ></textarea>
        <div class="d-foot">
          <span class="d-count">{{ editText.length }}/60 · 留空 = 清除标注</span>
          <button class="btn btn-secondary small" :disabled="savingEdit" @click="cancelEdit">取消</button>
          <button class="btn btn-primary small" :disabled="savingEdit" @click="saveEdit()">
            {{ savingEdit ? '保存中…' : '保存' }}
          </button>
        </div>
      </div>
    </AppDrawer>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
/* 工具条 */
.toolbar {
  display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-bottom: 12px;
}
.toolbar-spacer { flex: 1; }
.search { width: 220px; height: 34px; padding: 0 10px; font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--bg-glass); color: var(--text-1); }
.sel { width: 110px; height: 34px; padding: 0 8px; font-size: var(--font-13); border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--bg-glass); color: var(--text-1); }
.import-line { font-size: var(--font-12); color: var(--ok); margin-bottom: 10px; }
.import-line.bad { color: var(--danger); }
/* 网格（自适应 6~8 列；1:1 缩略图 lazy） */
.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(110px, 1fr));
  gap: 8px;
}
.sticker-cell {
  position: relative;
  border-radius: var(--r-sm);
  border: 1px solid var(--line);
  overflow: hidden;
  background: var(--bg-glass);
}
.sticker-cell.selected { border-color: var(--acc); }
.sticker-cell img {
  width: 100%;
  aspect-ratio: 1 / 1;
  object-fit: cover;
  display: block;
  background: rgba(0, 0, 0, 0.2);
}
.cell-check {
  position: absolute;
  top: 6px;
  left: 6px;
  z-index: 2;
  width: 16px;
  height: 16px;
  cursor: pointer;
  opacity: 0;
  transition: opacity var(--dur-fast);
}
.sticker-cell:hover .cell-check, .sticker-cell.selected .cell-check { opacity: 1; }
.cell-badge {
  position: absolute;
  top: 6px;
  right: 6px;
  z-index: 2;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  border-radius: 50%;
  background: var(--ok);
  color: #fff;
}
.sticker-desc {
  position: absolute;
  left: 0; right: 0; bottom: 0;
  padding: 2px 6px;
  font-size: var(--font-11);
  line-height: 1.4;
  color: #fff;
  background: rgba(0, 0, 0, 0.55);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  pointer-events: none;
}
.mask {
  position: absolute;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: none;
  align-items: center;
  justify-content: center;
  gap: 6px;
  flex-wrap: wrap;
  padding: 6px;
}
.sticker-cell:hover .mask { display: flex; }
/* 粘选条（sticky 底部；选中 >0 出现） */
.batch-bar {
  position: sticky;
  bottom: 0;
  z-index: 20;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 10px 16px;
  border: 1px solid var(--line2);
  border-radius: var(--r-md);
  background: var(--bg-glass);
  backdrop-filter: blur(14px);
  box-shadow: var(--shadow-card);
}
.batch-count { font-size: var(--font-13); color: var(--text-1); font-weight: 600; }
/* 队列折叠行 */
.queue-line {
  display: flex;
  align-items: center;
  gap: 12px;
  cursor: pointer;
  font-size: var(--font-13);
  padding: 4px 0;
  user-select: none;
  list-style: none;
}
.queue-line::-webkit-details-marker { display: none; }
.queue-line::before { content: '▸'; color: var(--text-3); transition: transform var(--dur-fast); }
details[open] > .queue-line::before { transform: rotate(90deg); }
.queue-line .ql-main { font-weight: 600; color: var(--text-1); }
.queue-line .ql-stats { color: var(--text-2); font-size: var(--font-12); }
.queue-line .ql-err { color: var(--danger); font-size: var(--font-12); }
.queue-body { margin-top: 10px; }
.queue-actions { display: flex; gap: 8px; margin-bottom: 8px; }
/* 设置卡 */
.set-summary { cursor: pointer; font-size: var(--font-14); font-weight: 600; color: var(--text-1); user-select: none; list-style: none; }
.set-summary::-webkit-details-marker { display: none; }
.set-body { margin-top: 12px; display: flex; flex-direction: column; gap: 10px; }
.switch-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.prob-wrap { display: inline-flex; align-items: center; gap: 4px; }
.prob-input {
  width: 56px;
  padding: 2px 6px;
  font-size: var(--font-13);
  border: 1px solid var(--line);
  border-radius: var(--r-sm);
  background: var(--bg-glass);
  color: var(--text-1);
}
.prompt-block { margin-top: 6px; }
.prompt-head { display: flex; justify-content: space-between; margin-bottom: 6px; }
.prompt-flag { font-size: var(--font-12); color: var(--text-2); }
.prompt-flag.modified { color: var(--acc); }
.prompt-input {
  width: 100%;
  box-sizing: border-box;
  resize: vertical;
  padding: 8px;
  font-size: var(--font-13);
  border: 1px solid var(--line);
  border-radius: var(--r-sm);
  background: var(--bg-glass);
  color: var(--text-1);
}
.prompt-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-top: 8px; }
.prompt-hint { font-size: var(--font-12); color: var(--text-3); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 360px; }
/* 编辑抽屉 */
.edit-drawer { display: flex; flex-direction: column; gap: 10px; }
.d-title { font-size: 18px; font-weight: 600; margin: 4px 0 2px; color: var(--text-1); }
.d-img {
  width: 160px;
  height: 160px;
  object-fit: cover;
  border-radius: var(--r-sm);
  border: 1px solid var(--line);
  align-self: center;
}
.d-textarea {
  width: 100%;
  box-sizing: border-box;
  resize: vertical;
  padding: 8px;
  font-size: var(--font-13);
  border: 1px solid var(--line);
  border-radius: var(--r-sm);
  background: var(--bg-glass);
  color: var(--text-1);
}
.d-foot { display: flex; align-items: center; gap: 8px; }
.d-count { font-size: var(--font-12); color: var(--text-3); margin-right: auto; }
/* 通用 */
.small { padding: 4px 8px; font-size: var(--font-12); height: auto; }
.check-label {
  display: flex; align-items: center; gap: 6px;
  font-size: var(--font-13); color: var(--text-2); cursor: pointer; user-select: none;
}
.more-row { margin-top: 12px; }
</style>
