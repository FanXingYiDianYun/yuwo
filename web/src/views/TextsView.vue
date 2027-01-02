<script setup lang="ts">
// UI-3f §5.2 主从布局：左列表（名称 + 摘要 + 搜索 + >15 分页）+ 右编辑（名称 + textarea + 字数 + 保存/重置）
// 默认可见控件 ≤5（左：搜索1+分页2；右：textarea1+保存1+重置1）；既有功能全保留。
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  deleteTextDraft, getTemplates, getTextsDrafts, putTemplate,
  textsGenerateStream,
  type TemplateItem, type TextsGenerateDone,
} from '../api'
import { toast } from '../components/toast'

const PAGE = 15
const items = ref<TemplateItem[]>([])
const loading = ref(true)
const query = ref('')
const activeKey = ref('')
const page = ref(1)
// 编辑区草稿（保存即同步到 item；重置 = PUT 空串，回默认）
const draft = ref('')

// ---------- UI3p B4：一键生成（SSE）+ 草稿对比/采用 ----------
const genBusy = ref(false)
let genAbort: AbortController | null = null
const genProgress = ref<{ done: number; total: number } | null>(null)
const genSummary = ref<TextsGenerateDone | null>(null)
// 草稿池：key → 草稿文本（SSE 逐条回写 + 挂载时读存量）
const drafts = ref<Record<string, string>>({})

const draftItems = computed(() =>
  Object.keys(drafts.value).map((key) => ({
    key,
    draft: drafts.value[key],
    item: items.value.find((i) => i.key === key) ?? null,
    changed: items.value.some((i) => i.key === key && i.value !== drafts.value[key]),
  })),
)
const draftCount = computed(() => draftItems.value.length)

// ---------- UI3r G2 §2.3：生成范围（每槽位复选框默认全选 + 生成所选） ----------
const genSel = ref<Record<string, boolean>>({})
const selOpen = ref(false)
const selKeys = computed(() => items.value.filter((i) => genSel.value[i.key] !== false).map((i) => i.key))
const selCount = computed(() => selKeys.value.length)
function toggleSel(key: string) {
  genSel.value = { ...genSel.value, [key]: !(genSel.value[key] ?? true) }
}
function initGenSel() {
  genSel.value = Object.fromEntries(items.value.map((i) => [i.key, true]))
}
function startSelected() {
  startGenerate(selKeys.value)
}
function clearGenSel() {
  genSel.value = Object.fromEntries(items.value.map((i) => [i.key, false]))
}

function currentOf(key: string): string {
  return items.value.find((i) => i.key === key)?.value ?? ''
}
function labelOf(key: string): string {
  return items.value.find((i) => i.key === key)?.label ?? key
}

async function loadDrafts() {
  try {
    const r = await getTextsDrafts()
    drafts.value = Object.fromEntries(r.items.map((d) => [d.key, d.draft]))
  } catch { /* toast 已提示 */ }
}

function startGenerate(keys: string[] | null) {
  if (genBusy.value) return
  genAbort = new AbortController()
  genBusy.value = true
  genSummary.value = null
  const target = keys && keys.length ? keys : items.value.map((i) => i.key)
  genProgress.value = { done: 0, total: target.length }
  textsGenerateStream(target.length ? target : null,
    (item) => {
      if (genProgress.value) genProgress.value.done = Math.min(genProgress.value.total, genProgress.value.done + 1)
      if (item.valid && item.draft) {
        drafts.value = { ...drafts.value, [item.key]: item.draft }
      } else if (item.error) {
        toast(`${item.key || '生成'}：${item.error}`, false)
      }
    },
    (done) => {
      genBusy.value = false
      genAbort = null
      genProgress.value = null
      genSummary.value = done
      toast(`生成结束：成功 ${done.generated}，校验失败 ${done.invalid}，出错 ${done.errors}`)
    },
    genAbort.signal,
  ).catch(() => { /* 中断/断连已静默 */ })
}

function stopGenerate() {
  genAbort?.abort()
  genBusy.value = false
  genAbort = null
  genProgress.value = null
  toast('已中断（已生成的草稿保留）')
}

async function adopt(key: string) {
  const d = drafts.value[key]
  if (d === undefined) return
  try {
    const r = await putTemplate(key, d)
    const idx = items.value.findIndex((i) => i.key === key)
    if (idx >= 0) items.value[idx] = r
    if (activeKey.value === key) draft.value = r.value
    const rest = { ...drafts.value }
    delete rest[key]
    drafts.value = rest
    toast('已采用')
  } catch { /* toast 已提示 */ }
}

async function adoptAll() {
  for (const key of Object.keys(drafts.value)) {
    await adopt(key)
  }
}

async function discard(key: string) {
  try {
    await deleteTextDraft(key)
    const rest = { ...drafts.value }
    delete rest[key]
    drafts.value = rest
  } catch { /* toast 已提示 */ }
}

async function regen(key: string) {
  startGenerate([key])
}

onBeforeUnmount(() => { genAbort?.abort() })

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) return items.value
  return items.value.filter((i) => i.label.toLowerCase().includes(q) || i.key.toLowerCase().includes(q))
})
const paged = computed(() => {
  const from = (page.value - 1) * PAGE
  return filtered.value.slice(from, from + PAGE)
})
const totalPages = computed(() => Math.max(1, Math.ceil(filtered.value.length / PAGE)))
// 搜索变化重置页码
watch(query, () => { page.value = 1 })

const active = computed(() => items.value.find((i) => i.key === activeKey.value) ?? filtered.value[0])
const draftLen = computed(() => [...draft.value].length)
function isDirty(): boolean {
  return active.value ? draft.value !== active.value.value : false
}

function select(it: TemplateItem) {
  activeKey.value = it.key
  draft.value = it.value
}
function onFilteredChange() {
  // 列表变化后若当前选中项仍可见则保持，否则切首项
  if (!filtered.value.some((i) => i.key === activeKey.value)) {
    select(filtered.value[0])
  }
}
watch(filtered, onFilteredChange)

async function save() {
  const it = active.value
  if (!it) return
  try {
    const r = await putTemplate(it.key, draft.value)
    const idx = items.value.findIndex((i) => i.key === it.key)
    if (idx >= 0) items.value[idx] = r
    draft.value = r.value
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function reset() {
  const it = active.value
  if (!it) return
  try {
    // 规格：重置 = PUT 空串（后端 trim 后删 kv，回默认）
    const r = await putTemplate(it.key, '')
    const idx = items.value.findIndex((i) => i.key === it.key)
    if (idx >= 0) items.value[idx] = r
    draft.value = r.value
    toast('已重置为默认')
  } catch { /* toast 已提示 */ }
}

onMounted(async () => {
  try {
    const r = await getTemplates()
    items.value = r.items
    if (r.items.length) select(r.items[0])
    initGenSel()
    await loadDrafts()
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
})
</script>

<template>
  <div class="page-stack">
    <div class="head">
      <div class="eyebrow">TEXTS</div>
      <h1 class="page-title">预设文案</h1>
      <div class="gen-bar">
        <template v-if="!genBusy">
          <button class="btn btn-primary small" :disabled="!selCount" @click="startSelected()">
            生成所选（{{ selCount }}）
          </button>
          <button class="btn btn-secondary small" :disabled="!items.length" @click="selOpen = !selOpen">
            选择范围
          </button>
          <span class="desc inline">将使用当前对话模型逐条生成（共 {{ selCount }} 条，约 {{ Math.max(1, Math.ceil(selCount * 15 / 60)) }} 分钟，可随时中断）；仅生成草稿，采用前不会覆盖现有文案</span>
        </template>
        <template v-else>
          <span class="gen-progress">{{ genProgress?.done ?? 0 }} / {{ genProgress?.total ?? 0 }}</span>
          <button class="btn btn-secondary small" @click="stopGenerate()">中断</button>
        </template>
        <span v-if="genSummary" class="gen-summary">
          成功 {{ genSummary.generated }} / 校验失败 {{ genSummary.invalid }} / 出错 {{ genSummary.errors }}
        </span>
      </div>
      <!-- UI3r G2 §2.3：生成范围选择（每槽位复选框，默认全选） -->
      <div v-if="selOpen && !genBusy" class="card gen-select">
        <div class="gen-select-head">
          <span class="pane-title">生成范围（勾选要生成的槽位）</span>
          <div class="gen-select-all">
            <button class="btn btn-link tiny" @click="initGenSel()">全选</button>
            <button class="btn btn-link tiny" @click="clearGenSel()">全不选</button>
          </div>
        </div>
        <div class="gen-select-grid">
          <label v-for="it in items" :key="it.key" class="gen-select-item">
            <input type="checkbox" :checked="genSel[it.key] !== false" @change="toggleSel(it.key)" />
            <span>{{ it.label }}</span>
          </label>
        </div>
      </div>
    </div>

    <!-- 草稿区：生成后出现；逐条对比（当前值 vs 草稿）+ 采用/重新生成/丢弃 + 全部采用 -->
    <div v-if="draftCount" class="card gen-drafts">
      <div class="pane-title">
        待采用草稿（{{ draftCount }}）
        <button class="btn btn-link small" @click="adoptAll()">全部采用</button>
      </div>
      <div class="gen-draft-list">
        <div v-for="d in draftItems" :key="d.key" class="gen-draft-row">
          <div class="gen-draft-head">
            <span class="tpl-label">{{ labelOf(d.key) }}</span>
            <span class="edit-key">{{ d.key }}</span>
            <span v-if="d.changed" class="chip">与当前不同</span>
            <div class="gen-draft-actions">
              <button class="btn btn-primary xsmall" @click="adopt(d.key)">采用</button>
              <button class="btn btn-secondary xsmall" @click="regen(d.key)">重新生成</button>
              <button class="btn btn-link xsmall" @click="discard(d.key)">丢弃</button>
            </div>
          </div>
          <div class="gen-draft-compare">
            <div class="gen-draft-col">
              <div class="gen-draft-tag">当前</div>
              <div class="gen-draft-text">{{ currentOf(d.key) || '（空）' }}</div>
            </div>
            <div class="gen-draft-col accent">
              <div class="gen-draft-tag">草稿</div>
              <div class="gen-draft-text">{{ d.draft }}</div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <div class="mast-detail">
      <!-- 左：模板列表（名称 + 摘要 + 搜索 + >15 分页） -->
      <div class="card pane list-pane">
        <div class="pane-title">模板列表（{{ filtered.length }}）</div>
        <input
          v-model="query"
          class="input"
          placeholder="搜索标签或 key"
        />
        <div v-if="loading" class="empty">加载中…</div>
        <div v-else-if="!filtered.length" class="empty">没有匹配的文案</div>
        <div v-else class="tpl-list">
          <button
            v-for="it in paged"
            :key="it.key"
            class="tpl-row"
            :class="{ active: active?.key === it.key }"
            @click="select(it)"
          >
            <div class="tpl-row-main">
              <span class="tpl-label">{{ it.label }}</span>
              <span v-if="it.modified" class="chip">已自定义</span>
            </div>
            <div class="tpl-summary">{{ it.value || it.default }}</div>
          </button>
          <div v-if="totalPages > 1" class="pager">
            <button class="btn btn-link" :disabled="page <= 1" @click="page--">上一页</button>
            <span class="pager-idx">{{ page }} / {{ totalPages }}</span>
            <button class="btn btn-link" :disabled="page >= totalPages" @click="page++">下一页</button>
          </div>
        </div>
      </div>

      <!-- 右：编辑区（名称 + textarea + 字数 + 保存/重置） -->
      <div class="card pane edit-pane">
        <div v-if="active" class="edit-body">
          <div class="pane-title">{{ active.label }} <span class="edit-key">{{ active.key }}</span></div>
          <textarea v-model="draft" class="input tpl-input" rows="6" :placeholder="active.default" />
          <div class="edit-meta">
            <span class="char-count" :class="{ over: draftLen > 500 }">{{ draftLen }} / 500</span>
            <div class="tpl-actions">
              <button class="btn btn-primary small" :disabled="!isDirty()" @click="save()">保存</button>
              <button class="btn btn-secondary small" :disabled="!active.modified" @click="reset()">重置</button>
            </div>
          </div>
          <div class="desc">留空保存即恢复默认。占位符 {count}（表情库张数）与 {minutes}（禁言分钟数）会在发送时自动替换。此处修改即时生效，无需重启。</div>
        </div>
        <div v-else class="empty">选择左侧模板进行编辑</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
/* 主从：左列表（3 份）右编辑（2 份）；<900px 堆叠 */
.mast-detail {
  display: grid;
  grid-template-columns: 3fr 2fr;
  gap: 14px;
  align-items: start;
}
@media (max-width: 900px) {
  .mast-detail { grid-template-columns: 1fr; }
}
.pane { padding: 14px; }
.pane-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 10px; }
.empty { font-size: var(--font-13); color: var(--text-2); padding: 12px 0; }
.list-pane .input { margin-bottom: 10px; }
.tpl-list { display: flex; flex-direction: column; gap: 6px; }
.tpl-row {
  display: flex;
  flex-direction: column;
  gap: 2px;
  text-align: left;
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--text-1);
  cursor: pointer;
}
.tpl-row:hover { background: rgba(255, 255, 255, 0.04); }
.tpl-row.active { border-color: var(--line2); background: var(--bg-glass); }
.tpl-row-main { display: flex; align-items: center; gap: 6px; }
.tpl-label { font-size: var(--font-13); font-weight: 500; }
.tpl-summary {
  font-size: var(--font-12);
  color: var(--text-2);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.chip {
  font-size: var(--font-11);
  padding: 1px 6px;
  border-radius: var(--r-pill);
  color: var(--acc);
  border: 1px solid var(--line2);
}
.pager { display: flex; align-items: center; gap: 10px; margin-top: 8px; }
.pager-idx { font-size: var(--font-12); color: var(--text-3); }
.edit-key { font: var(--font-12) var(--font-mono); color: var(--text-3); font-weight: 400; }
.tpl-input { width: 100%; }
.edit-meta { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin-top: 6px; }
.char-count { font: var(--font-11) var(--font-mono); color: var(--text-3); }
.char-count.over { color: var(--danger); }
.tpl-actions { display: flex; gap: 8px; }
.desc { font-size: var(--font-12); color: var(--text-2); margin-top: 10px; line-height: 1.5; }
.desc.inline { margin: 0; display: inline; }
/* ---------- B4 一键生成 ---------- */
.gen-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  margin-top: 10px;
}
.gen-progress { font: var(--font-12) var(--font-mono); color: var(--acc); }
.gen-summary { font: var(--font-12) var(--font-mono); color: var(--text-2); }
.btn.xsmall { font-size: var(--font-11); padding: 2px 8px; }
.btn.tiny { font-size: var(--font-11); padding: 0 4px; }
/* ---------- UI3r G2 §2.3 生成范围选择 ---------- */
.gen-select { margin-bottom: 14px; }
.gen-select-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin-bottom: 8px; }
.gen-select-head .pane-title { margin-bottom: 0; }
.gen-select-all { display: flex; gap: 6px; }
.gen-select-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
  gap: 4px 10px;
}
.gen-select-item {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: var(--font-12);
  color: var(--text-2);
  cursor: pointer;
  padding: 2px 4px;
  border-radius: 4px;
}
.gen-select-item:hover { background: rgba(255, 255, 255, 0.04); }
.gen-select-item input { accent-color: var(--acc); }
.btn-link {
  background: none;
  border: none;
  padding: 0 4px;
  color: var(--acc);
  cursor: pointer;
  font-size: var(--font-12);
}
.gen-drafts { margin-bottom: 14px; }
.gen-drafts .pane-title { display: flex; align-items: center; justify-content: space-between; }
.gen-draft-list { display: flex; flex-direction: column; gap: 8px; }
.gen-draft-row {
  padding: 8px 10px;
  border: 1px solid var(--line2);
  border-radius: 8px;
  background: var(--bg-glass);
}
.gen-draft-head {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  margin-bottom: 6px;
}
.gen-draft-head .tpl-label { font-size: var(--font-13); font-weight: 500; }
.gen-draft-actions { margin-left: auto; display: flex; gap: 6px; align-items: center; }
.gen-draft-compare {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}
@media (max-width: 900px) {
  .gen-draft-compare { grid-template-columns: 1fr; }
}
.gen-draft-col { min-width: 0; }
.gen-draft-col.accent { border-left: 2px solid var(--acc); padding-left: 8px; }
.gen-draft-tag { font: var(--font-11) var(--font-mono); color: var(--text-3); margin-bottom: 2px; }
.gen-draft-text {
  font-size: var(--font-12);
  line-height: 1.5;
  white-space: pre-wrap;
  word-break: break-word;
  color: var(--text-1);
}
</style>
