<script setup lang="ts">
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

const items = ref<StickerMeta[]>([])
const total = ref(0)
const offset = ref(0)
const limit = 50
const loading = ref(true)
const collectOn = ref(true)
const collectLoaded = ref(false)
// V 轮：自动打标 / 目录概率 / 429 永不放弃
const autolabelOn = ref(false)
const probText = ref('100')
const foreverOn = ref(false)
const probBusy = ref(false)

// 批量选择（表情管理 v2）
const selected = ref<Set<string>>(new Set())
const batchBusy = ref(false)
const importBusy = ref(false)
const enqueueBusy = ref(false)
// 打标队列（U 轮）：状态聚合 + 最近行
const queue = ref<{ pending: number; running: number; failed: number; done: number; items: LabelTaskRow[] } | null>(null)
const retryBusy = ref(false)
// UI-3f §5.4 B1：队列表 15 行分页 + 加载更多（后端给最近 50，本地 15 切页）
const queuePage = ref(1)
const QUEUE_PAGE = 15
const queueVisible = computed(() => {
  if (!queue.value) return []
  const from = (queuePage.value - 1) * QUEUE_PAGE
  return queue.value.items.slice(from, from + QUEUE_PAGE)
})
const queueHasMore = computed(() => !!queue.value && queue.value.items.length > queuePage.value * QUEUE_PAGE)
// 行内编辑描述
const editingHash = ref('')
const editText = ref('')
const savingEdit = ref(false)
// 打标提示词
const promptText = ref('')
const promptDefault = ref('')
const promptModified = ref(false)
const promptBusy = ref(false)
const promptLoaded = ref(false)

let pollTimer: ReturnType<typeof setInterval> | null = null

const hasMore = computed(() => items.value.length < total.value)
const allSelected = computed(
  () => items.value.length > 0 && items.value.every((m) => selected.value.has(m.content_hash)),
)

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

function doExport() {
  window.open(stickersExportUrl(), '_blank')
}

const fileInput = ref<HTMLInputElement | null>(null)
function triggerImport() {
  fileInput.value?.click()
}

async function onImportFile(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  importBusy.value = true
  try {
    const text = await file.text()
    const parsed = JSON.parse(text) as { items?: Array<{ ext?: string; data_b64?: string }> }
    const rawItems = parsed.items ?? []
    // 仅取导入需要的两字段（导出 JSON 还含 content_hash/bytes 等，后端忽略即可）
    const itemsToImport = rawItems
      .filter((x) => x.ext && x.data_b64)
      .map((x) => ({ ext: x.ext as string, data_b64: x.data_b64 as string }))
    const r = await importStickers(itemsToImport)
    toast(`导入 ${r.imported} 张，跳过 ${r.skipped} 张`)
    await load(true)
  } catch {
    toast('导入失败：请确认是导出的 JSON 文件', false)
  } finally {
    importBusy.value = false
  }
}

async function load(reset = false) {
  loading.value = true
  try {
    const off = reset ? 0 : offset.value
    const r = await getStickers(limit, off)
    total.value = r.total
    items.value = reset ? r.items : [...items.value, ...r.items]
    offset.value = off + r.items.length
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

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
  } catch {
    collectOn.value = old // 回滚
  }
}

async function toggleAutolabel(v: boolean) {
  const old = autolabelOn.value
  autolabelOn.value = v
  try {
    await putConfig({ sticker_autolabel_enabled: v })
    toast(v ? '已开启：新收集表情自动入队打标' : '已关闭自动打标')
  } catch {
    autolabelOn.value = old
  }
}

async function toggleForever(v: boolean) {
  const old = foreverOn.value
  foreverOn.value = v
  try {
    await putConfig({ sticker_label_retry_forever: v })
    toast('已保存')
  } catch {
    foreverOn.value = old
  }
}

async function saveProbability() {
  const n = Math.min(100, Math.max(0, Math.round(Number(probText.value))))
  if (!Number.isFinite(n)) {
    // 空/非法 → 回读现值（后端已 clamp，非法输入不入库）
    probText.value = String(await getConfig().then((c) => c.sticker_catalog_probability).catch(() => n))
    return
  }
  probText.value = String(n) // blur/回车后 clamp 回显
  probBusy.value = true
  try {
    const cfg = await putConfig({ sticker_catalog_probability: n })
    probText.value = String(cfg.sticker_catalog_probability)
    toast(`目录概率已设为 ${cfg.sticker_catalog_probability}%`)
  } catch { /* toast 已提示 */ } finally {
    probBusy.value = false
  }
}

async function remove(m: StickerMeta) {
  try {
    await deleteSticker(m.content_hash)
    items.value = items.value.filter((x) => x.content_hash !== m.content_hash)
    total.value = Math.max(0, total.value - 1)
    toast('已删除')
  } catch { /* toast 已提示 */ }
}

// ---------- 打标队列 ----------

async function loadQueue() {
  try {
    queue.value = await getLabelQueue()
  } catch { /* 轮询静默失败 */ }
}

async function enqueueSingle(hash: string) {
  try {
    const r = await enqueueLabelQueue([hash])
    if (r.queued > 0) toast('已入队')
    else toast('已在队列或已处理')
    await loadQueue()
  } catch { /* toast 已提示 */ }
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
    if (r.queued === 0) toast('没有未标注的表情')
    else toast(`已入队 ${r.queued} 张，跳过 ${r.skipped} 张`)
    await loadQueue()
  } catch { /* toast 已提示 */ } finally {
    enqueueBusy.value = false
  }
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

// ---------- 行内编辑描述 ----------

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

// ---------- 打标提示词 ----------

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

const queueActive = computed(() => !!queue.value && (queue.value.pending > 0 || queue.value.running > 0))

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

    <div class="card reveal d1">
      <div class="card-title-row">
        <span class="count">共 {{ total }} 张</span>
        <span class="switch-group">
          <span class="switch-wrap" title="收集会话中的图片表情">
            <span class="switch-label">收集开关</span>
            <ToggleSwitch
              v-if="collectLoaded"
              :model-value="collectOn"
              @update:model-value="toggleCollect"
            />
          </span>
          <span class="switch-wrap" title="新收集/导入的表情自动加入打标队列（需先在模型页绑定视觉供应商）">
            <span class="switch-label">自动打标</span>
            <ToggleSwitch
              v-if="collectLoaded"
              :model-value="autolabelOn"
              @update:model-value="toggleAutolabel"
            />
          </span>
          <span class="switch-wrap" title="bot 携带表情包的比例；100 = 只要模型想发就发（默认）；调低可节省目录 token，且更像真人偶尔不发">
            <span class="switch-label">目录概率</span>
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
            <span class="switch-label">%</span>
          </span>
          <span class="switch-wrap" title="开启后打标遇限流将退避重试直到成功（单次等待封顶 60 秒），不再受 5 次上限约束">
            <span class="switch-label">429 永不放弃</span>
            <ToggleSwitch
              v-if="collectLoaded"
              :model-value="foreverOn"
              @update:model-value="toggleForever"
            />
          </span>
        </span>
      </div>

      <!-- 打标队列状态行（U 轮：10s 轮询） -->
      <div v-if="queue" class="queue-bar" :class="{ active: queueActive }">
        <span class="queue-stat">队列：待打标 {{ queue.pending }}</span>
        <span class="queue-stat">处理中 {{ queue.running }}</span>
        <span class="queue-stat">已完成 {{ queue.done }}</span>
        <span class="queue-stat" :class="{ danger: queue.failed > 0 }">失败 {{ queue.failed }}</span>
        <span class="queue-spacer"></span>
        <button
          v-if="queue.failed > 0"
          class="btn btn-secondary small"
          :disabled="retryBusy"
          @click="retryFailed"
        >
          {{ retryBusy ? '重排中…' : '重试失败' }}
        </button>
      </div>

      <div class="toolbar">
        <label class="check-label">
          <input type="checkbox" :checked="allSelected" :disabled="!items.length" @change="allSelected ? clearSelection() : selectAllAll()" />
          <span>全选</span>
        </label>
        <span v-if="selected.size" class="sel-count">已选 {{ selected.size }}</span>
        <button class="btn btn-secondary small" :disabled="!selected.size || enqueueBusy" @click="enqueueSelected">
          {{ enqueueBusy ? '入队中…' : '入队所选打标' }}
        </button>
        <button class="btn btn-danger-outline small" :disabled="!selected.size || batchBusy" @click="deleteSelected">删除所选</button>
        <button class="btn btn-secondary small" :disabled="enqueueBusy" @click="enqueueMissing">
          补全未标注
        </button>
        <span class="toolbar-spacer"></span>
        <button class="btn btn-secondary small" @click="doExport">导出</button>
        <button class="btn btn-secondary small" :disabled="importBusy" @click="triggerImport">导入</button>
        <input ref="fileInput" type="file" accept="application/json,.json" class="hidden-input" @change="onImportFile" />
      </div>

      <div v-if="items.length" class="grid">
        <div v-for="m in items" :key="m.content_hash" class="sticker-cell" :class="{ selected: selected.has(m.content_hash) }">
          <input
            type="checkbox"
            class="cell-check"
            :checked="selected.has(m.content_hash)"
            @click.stop
            @change="toggleSelect(m.content_hash)"
          />
          <span v-if="m.description" class="cell-badge" title="已标注"><Check :size="12" /></span>
          <img :src="stickerRawUrl(m.content_hash)" alt="" />
          <div class="sticker-desc" :title="m.description || ''">{{ m.description || '未标注' }}</div>
          <div class="mask">
            <button class="btn btn-secondary small" @click="enqueueSingle(m.content_hash)">打标</button>
            <button class="btn btn-secondary small" @click="startEdit(m)"><Pencil :size="12" /></button>
            <button class="btn btn-danger-outline small" @click="remove(m)">删除</button>
          </div>
        </div>
      </div>
      <EmptyState
        v-else-if="!loading"
        :icon="ImageIcon"
        title="表情库还是空的"
        description="在会话中给机器人发送图片即可自动收集（≤5MB，png/jpg/gif/webp）"
      />
      <div v-if="hasMore" class="more-row">
        <button class="btn btn-secondary" :disabled="loading" @click="load()">加载更多</button>
      </div>
    </div>

    <!-- 打标队列明细（15 行分页 + 加载更多） -->
    <div v-if="queue && queue.items.length" class="card reveal d1">
      <div class="card-title">打标队列（最近 {{ queue.items.length }} 条）</div>
      <div class="queue-list">
        <div v-for="row in queueVisible" :key="row.id" class="queue-row">
          <span class="queue-hash" :title="row.hash">{{ row.hash.slice(0, 10) }}…</span>
          <span class="queue-status" :class="row.status">{{ row.status }}</span>
          <span class="queue-attempts">尝试 {{ row.attempts }}</span>
          <span class="queue-err" :title="row.status === 'done' ? '' : row.error">{{ row.status === 'done' ? '—' : (row.error || '') }}</span>
          <span class="queue-spacer"></span>
          <button
            v-if="row.status === 'pending' || row.status === 'failed'"
            class="btn btn-danger-outline small"
            @click="removeQueueItem(row)"
          >
            移除
          </button>
        </div>
      </div>
      <div v-if="queueHasMore" class="more-row">
        <button class="btn btn-secondary small" @click="queuePage++">
          加载更多（{{ queuePage * QUEUE_PAGE }} / {{ queue.items.length }}）
        </button>
      </div>
    </div>

    <!-- 打标提示词（U 轮：专用 kv，改动即生效） -->
    <div v-if="promptLoaded" class="card reveal d2">
      <div class="card-title-row">
        <span class="card-title title-no-mb">打标提示词</span>
        <span class="prompt-flag" :class="{ modified: promptModified }">
          {{ promptModified ? '已自定义' : '默认' }}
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

    <!-- 描述编辑弹窗（U 轮：独立模态 + 文本域） -->
    <div v-if="editingHash" class="modal-overlay" @click.self="cancelEdit">
      <div class="modal">
        <div class="modal-title">编辑描述</div>
        <img v-if="editingHash" class="modal-img" :src="stickerRawUrl(editingHash)" alt="" />
        <textarea
          v-model="editText"
          class="modal-textarea"
          rows="3"
          maxlength="60"
          placeholder="输入描述（同过消毒；留空保存 = 清除）"
          @keyup.esc="cancelEdit"
        ></textarea>
        <div class="modal-actions">
          <span class="modal-hint">{{ editText.length }}/60 · 留空 = 清除标注</span>
          <span class="queue-spacer"></span>
          <button class="btn btn-secondary small" :disabled="savingEdit" @click="cancelEdit">取消</button>
          <button class="btn btn-secondary small" :disabled="savingEdit" @click="saveEdit()">
            {{ savingEdit ? '保存中…' : '保存' }}
          </button>
        </div>
      </div>
    </div>

    <div class="card reveal d2">
      <div class="card-title">说明</div>
      <div class="hint">
        表情库收集会话中的图片（≤5MB，png/jpg/gif/webp），仅存本地数据目录。发送 /meme 随机发一张，/meme list 查看数量。删除操作立即生效且不可恢复（可重新收集）。
        「打标」将表情加入后台打标队列（需先在模型页绑定视觉供应商），worker 串行生成描述，遇限流自动退避重试；队列状态每 10 秒刷新。
        「补全未标注」把所有未描述表情批量入队（每次至多 500 张）。点击铅笔图标弹出独立编辑窗口人工修改描述（同过消毒，留空保存 = 清除）。
        带描述的表情会进入机器人回复时的表情目录，机器人可主动选择表情发送（配置页可关闭目录注入）。
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}
.count { font-size: var(--font-13); color: var(--text-2); }
.switch-group { display: flex; align-items: center; gap: 16px; flex-wrap: wrap; }
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.prob-input {
  width: 56px;
  padding: 2px 6px;
  font-size: var(--font-13);
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  background: var(--bg-1, transparent);
  color: var(--text-1);
}
.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(96px, 1fr));
  gap: 8px;
}
.toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 12px;
  flex-wrap: wrap;
}
.toolbar-spacer { flex: 1; }
.queue-spacer { flex: 1; }
.queue-bar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 12px;
  margin-bottom: 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-2, rgba(127, 127, 127, 0.08));
  font-size: var(--font-12);
  color: var(--text-2);
  flex-wrap: wrap;
}
.queue-bar.active { border-left: 3px solid var(--accent, #6ea8fe); }
.queue-stat.danger { color: var(--danger, #e5534b); }
.check-label {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: var(--font-13);
  color: var(--text-2);
  cursor: pointer;
  user-select: none;
}
.sel-count { font-size: var(--font-12); color: var(--text-2); }
.sticker-cell {
  position: relative;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border);
  overflow: hidden;
}
.sticker-cell.selected { border-color: var(--accent, #6ea8fe); }
.cell-check {
  position: absolute;
  top: 6px;
  left: 6px;
  z-index: 2;
  width: 16px;
  height: 16px;
  cursor: pointer;
}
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
  background: var(--success, #2ea043);
  color: #fff;
}
.sticker-cell img {
  width: 100%;
  height: 96px;
  object-fit: cover;
  display: block;
}
.sticker-cell .mask {
  position: absolute;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: none;
  align-items: center;
  justify-content: center;
  gap: 6px;
}
.sticker-desc {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  padding: 2px 6px;
  font-size: var(--font-11, 11px);
  line-height: 1.4;
  color: #fff;
  background: rgba(0, 0, 0, 0.55);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  pointer-events: none;
}
.sticker-cell:hover .mask { display: flex; }
.modal-overlay {
  position: fixed;
  inset: 0;
  z-index: 100;
  background: rgba(0, 0, 0, 0.45);
  display: flex;
  align-items: center;
  justify-content: center;
}
.modal {
  background: var(--bg-1, #fff);
  border: 1px solid var(--border);
  border-radius: var(--radius-md, 10px);
  padding: 16px;
  width: min(420px, calc(100vw - 32px));
  box-shadow: 0 8px 32px rgba(0, 0, 0, 0.2);
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.modal-title { font-size: 14px; font-weight: 600; }
.modal-img {
  width: 96px;
  height: 96px;
  object-fit: cover;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border);
  align-self: center;
}
.modal-textarea {
  width: 100%;
  box-sizing: border-box;
  resize: vertical;
  padding: 8px;
  font-size: var(--font-13);
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  background: var(--bg-1, transparent);
  color: var(--text-1);
}
.modal-actions { display: flex; align-items: center; gap: 8px; }
.modal-hint { font-size: var(--font-12); color: var(--text-2); }
.small { padding: 4px 8px; font-size: var(--font-12); height: auto; }
.hint { font-size: var(--font-13); color: var(--text-2); }
.queue-list { display: flex; flex-direction: column; gap: 4px; }
.queue-row {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: var(--font-12);
  color: var(--text-2);
  padding: 4px 0;
  border-bottom: 1px solid var(--border);
}
.queue-row:last-child { border-bottom: none; }
.queue-hash { font-family: var(--font-mono, monospace); }
.queue-status { padding: 1px 6px; border-radius: 4px; background: var(--bg-2, rgba(127, 127, 127, 0.12)); }
.queue-status.pending { color: var(--text-2); }
.queue-status.running { color: var(--accent, #6ea8fe); }
.queue-status.done { color: var(--success, #2ea043); }
.queue-status.failed { color: var(--danger, #e5534b); }
.queue-err { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 240px; }
.prompt-flag { font-size: var(--font-12); color: var(--text-2); }
.prompt-flag.modified { color: var(--accent, #6ea8fe); }
.prompt-input {
  width: 100%;
  box-sizing: border-box;
  resize: vertical;
  padding: 8px;
  font-size: var(--font-13);
  border: 1px solid var(--border);
  border-radius: var(--radius-sm);
  background: var(--bg-1, transparent);
  color: var(--text-1);
  margin-bottom: 8px;
}
.prompt-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.prompt-hint { font-size: var(--font-12); color: var(--text-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 360px; }
</style>