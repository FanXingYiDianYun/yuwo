<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Image as ImageIcon } from 'lucide-vue-next'
import {
  deleteSticker,
  deleteStickersBatch,
  describeMissingStickers,
  describeSticker,
  getConfig,
  getStickers,
  importStickers,
  putConfig,
  stickerRawUrl,
  stickersExportUrl,
  type StickerMeta,
} from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import EmptyState from '../components/EmptyState.vue'

const items = ref<StickerMeta[]>([])
const total = ref(0)
const offset = ref(0)
const limit = 50
const loading = ref(true)
const collectOn = ref(true)
const collectLoaded = ref(false)

// 批量选择（表情管理 v2）
const selected = ref<Set<string>>(new Set())
const batchBusy = ref(false)
const importBusy = ref(false)
// 表情识别（T 轮）：单张描述 / 补全未标注
const describingHash = ref('')
const missingBusy = ref(false)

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
  if (!confirm(`确认删除所选 ${selected.value.size} 张表情？此操作不可恢复。`)) return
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

async function remove(m: StickerMeta) {
  try {
    await deleteSticker(m.content_hash)
    items.value = items.value.filter((x) => x.content_hash !== m.content_hash)
    total.value = Math.max(0, total.value - 1)
    toast('已删除')
  } catch { /* toast 已提示 */ }
}

async function describe(m: StickerMeta) {
  describingHash.value = m.content_hash
  try {
    const r = await describeSticker(m.content_hash)
    if (r.ok && r.description) {
      m.description = r.description
      toast('已生成描述')
    }
  } catch { /* toast 已提示（未绑定视觉模型等） */ } finally {
    describingHash.value = ''
  }
}

async function describeMissing() {
  missingBusy.value = true
  try {
    const r = await describeMissingStickers()
    if (r.pending === 0) {
      toast('没有未标注的表情')
    } else {
      toast(`已描述 ${r.described} 张，失败 ${r.failed} 张（本次处理 ${r.pending} 张）`, r.failed === 0)
      await load(true)
    }
  } catch { /* toast 已提示 */ } finally {
    missingBusy.value = false
  }
}

onMounted(() => {
  load(true)
  loadCollectFlag()
})
</script>

<template>
  <div>
    <h1 class="page-title">表情库</h1>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title-row">
        <span class="count">共 {{ total }} 张</span>
        <span class="switch-wrap">
          <span class="switch-label">收集开关</span>
          <ToggleSwitch
            v-if="collectLoaded"
            :model-value="collectOn"
            @update:model-value="toggleCollect"
          />
        </span>
      </div>

      <div class="toolbar">
        <label class="check-label">
          <input type="checkbox" :checked="allSelected" :disabled="!items.length" @change="allSelected ? clearSelection() : selectAllAll()" />
          <span>全选</span>
        </label>
        <span v-if="selected.size" class="sel-count">已选 {{ selected.size }}</span>
        <button class="btn btn-danger-outline small" :disabled="!selected.size || batchBusy" @click="deleteSelected">删除所选</button>
        <button class="btn btn-secondary small" :disabled="missingBusy" @click="describeMissing">
          {{ missingBusy ? '生成中…' : '补全未标注' }}
        </button>
        <span class="toolbar-spacer"></span>
        <button class="btn btn-secondary small" @click="doExport">导出</button>
        <button class="btn btn-secondary small" :disabled="importBusy" @click="triggerImport">导入</button>
        <input ref="fileInput" type="file" accept="application/json,.json" style="display: none" @change="onImportFile" />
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
          <img :src="stickerRawUrl(m.content_hash)" alt="" />
          <div class="sticker-desc" :title="m.description || ''">{{ m.description || '未标注' }}</div>
          <div class="mask">
            <button class="btn btn-secondary small" :disabled="describingHash !== ''" @click="describe(m)">
              {{ describingHash === m.content_hash ? '生成中…' : '描述' }}
            </button>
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
      <div v-if="hasMore" style="margin-top: 12px; text-align: center">
        <button class="btn btn-secondary" :disabled="loading" @click="load()">加载更多</button>
      </div>
    </div>

    <div class="card">
      <div class="card-title">说明</div>
      <div class="hint">
        表情库收集会话中的图片（≤5MB，png/jpg/gif/webp），仅存本地数据目录。发送 /meme 随机发一张，/meme list 查看数量。删除操作立即生效且不可恢复（可重新收集）。
        「描述」按钮调用视觉模型为单张表情生成用途描述（需先在模型页绑定视觉供应商）；「补全未标注」批量处理未描述的表情（每次至多 10 张）。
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
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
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
.small { padding: 4px 8px; font-size: var(--font-12); height: auto; }
.hint { font-size: var(--font-13); color: var(--text-2); }
</style>
