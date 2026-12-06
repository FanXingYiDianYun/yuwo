<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Search } from 'lucide-vue-next'
import { getTemplates, putTemplate, type TemplateItem } from '../api'
import { toast } from '../components/toast'

const items = ref<TemplateItem[]>([])
const loading = ref(true)
const query = ref('')

// 每项编辑值（懒初始化：未编辑前沿用 item.value）
const drafts = ref<Record<string, string>>({})
function draft(key: string): string {
  return drafts.value[key] ?? items.value.find((i) => i.key === key)?.value ?? ''
}

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase()
  if (!q) return items.value
  return items.value.filter((i) => i.label.toLowerCase().includes(q) || i.key.toLowerCase().includes(q))
})

function isDirty(it: TemplateItem): boolean {
  return drafts.value[it.key] !== undefined && drafts.value[it.key] !== it.value
}

function save(it: TemplateItem) {
  const val = drafts.value[it.key]
  const v = val !== undefined ? val : it.value
  doSave(it, v)
}

function reset(it: TemplateItem) {
  // 规格：重置 = PUT 空串（后端 trim 后删 kv，回默认；同时清掉本地草稿）
  drafts.value[it.key] = ''
  doSave(it, '')
}

async function doSave(it: TemplateItem, value: string) {
  try {
    const r = await putTemplate(it.key, value)
    // 同步该项到最新
    const idx = items.value.findIndex((i) => i.key === it.key)
    if (idx >= 0) items.value[idx] = r
    delete drafts.value[it.key]
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

onMounted(async () => {
  try {
    const r = await getTemplates()
    items.value = r.items
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
})
</script>

<template>
  <div>
    <div class="head"><div class="eyebrow">TEXTS</div><h1 class="page-title">预设<span class="title-gradient">文案</span></h1></div>

    <div class="card reveal" :style="{ '--d': '80ms' }">>
      <div class="card-title">预设文案</div>
      <div class="desc">
        以下为机器人不经过 AI 直接回复的固定文案，均可自定义。留空保存即恢复默认。占位符 {count}（表情库张数）与 {minutes}（禁言分钟数）会在发送时自动替换。
      </div>

      <div class="search-row">
        <Search :size="14" class="search-ic" />
        <input v-model="query" class="input" placeholder="搜索标签或 key" />
      </div>

      <div v-if="loading" class="empty">加载中…</div>
      <div v-else-if="!filtered.length" class="empty">没有匹配的文案</div>

      <div v-for="it in filtered" :key="it.key" class="tpl">
        <div class="tpl-head">
          <span class="tpl-label">{{ it.label }}</span>
          <span class="tpl-key">{{ it.key }}</span>
          <span v-if="it.modified" class="chip">已自定义</span>
        </div>
        <textarea
          :value="draft(it.key)"
          class="input tpl-input"
          rows="3"
          :placeholder="it.default"
          @input="drafts[it.key] = ($event.target as HTMLTextAreaElement).value"
        />
        <div class="tpl-actions">
          <button class="btn btn-primary small" :disabled="!isDirty(it)" @click="save(it)">保存</button>
          <button class="btn btn-secondary small" :disabled="!it.modified" @click="reset(it)">重置</button>
        </div>
      </div>

      <div class="note">占位符替换仅支持 {count} 与 {minutes}；文案长度上限 500 字。此处修改即时生效，无需重启。</div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; }
.desc { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; line-height: 1.5; }
.search-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 14px;
}
.search-ic { position: absolute; left: 10px; color: var(--text-2); }
.search-row .input { padding-left: 30px; }
.tpl { padding: 12px 0; border-bottom: 1px solid var(--border, rgba(128,128,128,0.15)); }
.tpl:last-of-type { border-bottom: none; }
.tpl-head { display: flex; align-items: center; gap: 8px; margin-bottom: 8px; }
.tpl-label { font-size: var(--font-14); font-weight: 500; }
.tpl-key { font-family: var(--font-mono); font-size: var(--font-12); color: var(--text-2); }
.chip {
  font-size: var(--font-12);
  padding: 1px 6px;
  border-radius: 4px;
  color: var(--accent, #6ea8fe);
  border: 1px solid var(--accent, #6ea8fe);
}
.tpl-input { width: 100%; }
.tpl-actions { display: flex; gap: 8px; margin-top: 8px; }
.note { font-size: var(--font-12); color: var(--text-2); margin-top: 14px; line-height: 1.5; }
.empty { font-size: var(--font-13); color: var(--text-2); padding: 12px 0; }
</style>
