<script setup lang="ts">
// UI-3g W3 RecordPanel：记录类统一面板（七处复用：违规/打标队列/发送记录/梦日志/审计/访问日志；系统日志页除外）。
// 口径（任务书 §5.1）：默认摘要 ≤3 行 + 「展开全部 N 条」；展开后 20 行/页 + 搜索 + 过滤 + 加载更多；行点击 → AppDrawer 键值详情（长文本 pre-wrap）。
// 组件为纯展示层：数据（rows/total）由父组件取好传入；本地做 20 行切页 + 搜索/过滤。
import { computed, ref, watch } from 'vue'
import AppDrawer from '../components/AppDrawer.vue'

export interface RPColumn {
  key: string
  label: string
  mono?: boolean
  /** 自定义显示值（表格与抽屉；缺省 = 原始值文本化） */
  fmt?: (row: Record<string, unknown>, v: unknown) => string
  /** 抽屉中该字段的标签（缺省 = label） */
  drawerLabel?: string
  /** false 时该列不出现在表格（仅抽屉详情展示，保持表格 ≤6 列） */
  table?: boolean
  /** true 时该值在表格与抽屉中用 danger 色（如 失败/拒绝） */
  dangerWhen?: (row: Record<string, unknown>) => boolean
  /** 该列是否参与搜索（缺省 = 参与所有 key 文本搜索） */
  search?: boolean
}
export interface RPFilter {
  key: string
  label: string
  options: Array<{ label: string; value: string }>
}

const props = withDefaults(defineProps<{
  title?: string
  rows: Record<string, unknown>[]
  columns: RPColumn[]
  total?: number
  /** ≤3 行摘要（缺省 = "共 N 条"） */
  summaryLines?: string[]
  /** 参与搜索的 key（缺省 = 所有列 key） */
  searchKeys?: string[]
  filters?: RPFilter[]
  emptyText?: string
  /** 抽屉中以 pre-wrap 全文渲染的 key（长文本） */
  longKey?: string
  /** 行唯一键（缺省 'id'） */
  rowKey?: string
  /** 抽屉标题（缺省 = props.title） */
  drawerTitle?: string
  /** 是否支持展开（缺省 true） */
  expandable?: boolean
}>(), {
  title: '', total: undefined, summaryLines: undefined, searchKeys: undefined,
  filters: undefined, emptyText: '暂无记录', longKey: undefined, rowKey: 'id',
  drawerTitle: undefined, expandable: true,
})

const PAGE = 20
const expanded = ref(false)
const loaded = ref(PAGE)
const query = ref('')
const filterVal = ref<Record<string, string>>({})
const drawerRow = ref<Record<string, unknown> | null>(null)

const totalN = computed(() => props.total ?? props.rows.length)
const summary = computed(() => {
  if (props.summaryLines && props.summaryLines.length) return props.summaryLines.slice(0, 3)
  return [`共 ${totalN.value} 条记录`]
})

function cellText(v: unknown): string {
  return v == null ? '' : String(v)
}

// 过滤（多选过滤项）
const filtered = computed(() => {
  let list = props.rows
  for (const f of props.filters ?? []) {
    const sel = filterVal.value[f.key]
    if (sel) list = list.filter((r) => cellText(r[f.key]) === sel)
  }
  const q = query.value.trim()
  if (q) {
    const keys = props.searchKeys ?? props.columns.map((c) => c.key)
    list = list.filter((r) => keys.some((k) => cellText(r[k]).toLowerCase().includes(q.toLowerCase())))
  }
  return list
})

// 展开后 20 行/页；折叠不渲染表体
const visible = computed(() => (expanded.value ? filtered.value.slice(0, loaded.value) : []))
const hasMore = computed(() => expanded.value && filtered.value.length > loaded.value)
watch(expanded, (v) => { if (v) loaded.value = PAGE })

function loadMore() {
  loaded.value += PAGE
}
function openRow(r: Record<string, unknown>) { drawerRow.value = r }
const drawerCols = computed(() => props.columns)
// table: false 的列仅抽屉展示（保持表格 ≤6 列；如 审计日志的 目标）
const tableCols = computed(() => props.columns.filter((c) => c.table !== false))
function val(r: Record<string, unknown>, k: string): unknown { return r[k] }
</script>

<template>
  <section class="rp">
    <div v-if="title" class="rp-title">{{ title }}</div>

    <!-- 折叠：摘要 ≤3 行 + 展开全部 N 条 -->
    <template v-if="!expanded">
      <ul class="rp-summary">
        <li v-for="(s, i) in summary" :key="i">{{ s }}</li>
      </ul>
      <div v-if="expandable" class="rp-toggle">
        <button class="btn btn-secondary small" @click="expanded = true">
          展开全部 {{ totalN }} 条
        </button>
      </div>
    </template>

    <!-- 展开：搜索 + 过滤 + 表 + 加载更多 + 收起 -->
    <template v-else>
      <div class="rp-tools">
        <input v-model="query" class="rp-search" placeholder="搜索…" />
        <template v-for="f in filters ?? []" :key="f.key">
          <select v-model="filterVal[f.key]" class="rp-filter">
            <option value="">全部{{ f.label }}</option>
            <option v-for="o in f.options" :key="o.value" :value="o.value">{{ o.label }}</option>
          </select>
        </template>
        <span class="rp-toggle-text">{{ filtered.length }} / {{ totalN }} 条</span>
      </div>

      <table v-if="visible.length" class="rp-table">
        <thead>
          <tr><th v-for="c in tableCols" :key="c.key">{{ c.label }}</th></tr>
        </thead>
        <tbody>
          <tr
            v-for="r in visible" :key="String(r[rowKey] ?? r)" class="rp-row"
            @click="openRow(r)" title="点击查看详情"
          >
            <td v-for="c in tableCols" :key="c.key" :class="{ mono: c.mono, danger: c.dangerWhen?.(r) }">
              {{ c.fmt ? c.fmt(r, val(r, c.key)) : (cellText(val(r, c.key)) || '—') }}
            </td>
          </tr>
        </tbody>
      </table>
      <div v-else class="rp-empty">{{ emptyText }}</div>

      <div v-if="hasMore" class="rp-more">
        <button class="btn btn-secondary small" @click="loadMore">加载更多（{{ loaded }} / {{ filtered.length }}）</button>
      </div>
      <div class="rp-actions">
        <button class="btn btn-link" @click="expanded = false">收起</button>
      </div>

      <!-- 行详情抽屉（键值；longKey pre-wrap 全文） -->
      <AppDrawer :open="!!drawerRow" @close="drawerRow = null">
        <template v-if="drawerRow">
          <div class="rp-d-title">{{ drawerTitle || title || '详情' }} · #{{ cellText(drawerRow[rowKey]) }}</div>
          <dl class="rp-d-kv">
            <template v-for="c in drawerCols" :key="c.key">
              <dt>{{ c.drawerLabel || c.label }}</dt>
              <dd v-if="c.key !== longKey" :class="{ mono: c.mono, danger: c.dangerWhen?.(drawerRow) }">
                {{ c.fmt ? c.fmt(drawerRow, val(drawerRow, c.key)) : (cellText(val(drawerRow, c.key)) || '—') }}
              </dd>
            </template>
          </dl>
          <pre v-if="longKey && cellText(drawerRow[longKey])" class="rp-d-full mono">{{ cellText(drawerRow[longKey]) }}</pre>
          <pre v-else-if="longKey" class="rp-d-full mono">（无输出）</pre>
          <!-- 抽屉附加动作（如 Stickers 队列行「移除」） -->
          <div v-if="$slots['drawer-actions']" class="rp-d-actions">
            <slot name="drawer-actions" :row="drawerRow" />
          </div>
        </template>
      </AppDrawer>
    </template>
  </section>
</template>

<style scoped>
.rp-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 10px; }
.rp-summary { list-style: none; padding: 0; margin: 0 0 10px; display: flex; flex-direction: column; gap: 3px; }
.rp-summary li { font-size: var(--font-13); color: var(--text-2); }
.rp-toggle { margin-top: 6px; }
.rp-tools { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-bottom: 10px; }
.rp-search, .rp-filter {
  height: 30px; padding: 0 10px; font-size: var(--font-13);
  border: 1px solid var(--line2); border-radius: var(--r-sm);
  background: var(--bg-glass); color: var(--text-1);
}
.rp-search { min-width: 160px; }
.rp-toggle-text { font-size: var(--font-12); color: var(--text-3); margin-left: auto; }
.rp-table { width: 100%; border-collapse: collapse; font-size: var(--font-12); }
.rp-table th, .rp-table td { text-align: left; padding: 5px 8px; border-bottom: 1px solid var(--border); }
.rp-table .mono { font-family: var(--font-mono, monospace); }
.rp-table .danger { color: var(--danger); }
.rp-row { cursor: pointer; }
.rp-row:hover { background: rgba(255, 255, 255, 0.04); }
.rp-empty { font-size: var(--font-13); color: var(--text-3); padding: 14px 0; text-align: center; }
.rp-more { margin-top: 10px; }
.rp-actions { margin-top: 10px; }
.rp-d-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 10px; }
.rp-d-kv { display: grid; grid-template-columns: auto 1fr; gap: 4px 12px; margin: 0 0 10px; }
.rp-d-kv dt { color: var(--text-2); font-size: var(--font-12); }
.rp-d-kv dd { margin: 0; font-size: var(--font-13); }
.rp-d-kv dd.mono { font-family: var(--font-mono, monospace); }
.rp-d-kv dd.danger { color: var(--danger); }
.rp-d-actions { margin-top: 12px; display: flex; justify-content: flex-end; gap: 8px; }
.rp-d-full {
  font-size: var(--font-12); white-space: pre-wrap; word-break: break-all;
  background: rgba(0, 0, 0, 0.25); border-radius: 6px; padding: 8px 10px; margin: 0;
}
</style>
