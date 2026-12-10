<script setup lang="ts">
// UI-3f §5.2 主从布局：左列表（名称 + 摘要 + 搜索 + >15 分页）+ 右编辑（名称 + textarea + 字数 + 保存/重置）
// 默认可见控件 ≤5（左：搜索1+分页2；右：textarea1+保存1+重置1）；既有功能全保留。
import { computed, onMounted, ref, watch } from 'vue'
import { getTemplates, putTemplate, type TemplateItem } from '../api'
import { toast } from '../components/toast'

const PAGE = 15
const items = ref<TemplateItem[]>([])
const loading = ref(true)
const query = ref('')
const activeKey = ref('')
const page = ref(1)
// 编辑区草稿（保存即同步到 item；重置 = PUT 空串，回默认）
const draft = ref('')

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
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
})
</script>

<template>
  <div class="page-stack">
    <div class="head"><div class="eyebrow">TEXTS</div><h1 class="page-title">预设文案</h1></div>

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
</style>
