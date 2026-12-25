<script lang="ts">
// UI3l T7 命令页主从共享类型：左列 CommandList / 右列 CommandDetail / 父 ToolsView 共用
// CmdRow = 一条「母命令」主从行（kind: exec=可执行 / recommended=内置推荐 / bad=不会执行）
export interface Ck {
  ok: boolean
  detail: string
}
export interface Checks {
  full: string
  tok: Ck
  meta: Ck
  priv: Ck
}
export interface CmdRow {
  key: string
  cat: string
  desc: string
  execCount: number
  hasBad: boolean
  isBuiltin: boolean
  kind: 'exec' | 'recommended' | 'bad'
}
export interface ComboItem {
  cmd: string
  desc: string
}
export interface DetailSel {
  key: string
  cat: string
  desc: string
  isBuiltin: boolean
  hasBad: boolean
  badReasons: string[]
  rules: import('../../api').BushRule[]
  combos: ComboItem[]
}
</script>

<script setup lang="ts">
// UI3l T7 左列：搜索框 + 筛选 chips（全部/已放行/推荐/不会执行，带计数）+ 40px 命令行
// + 底部「+ 添加命令」展开行（完整命令 mono 输入 + 实时三行校验 + 放行）。
// 行数据与纯校验函数由父 ToolsView 提供；分组/筛选纯前端计算；
// 存储/POST 形状不变（放行走既有 addBushRule 单条端点）。hover 零位移（仅 bg/border 过渡）。
// 注：同 SFC 的 <script> 块与本 <script setup> 块编译为同一模块，共享类型直接可见，无需自导入。
import { computed, ref } from 'vue'

interface Props {
  rows: CmdRow[]
  selected: string | null
  checks: (cmd: string) => Checks
  precheck: (cmd: string) => string | null
  isReleased: (cmd: string) => boolean
  add: (cmd: string) => Promise<boolean>
  iconFor: (cat: string) => string
  colorFor: (cat: string) => string
}
const props = defineProps<Props>()
const emit = defineEmits<{ (e: 'select', key: string): void }>()

const search = ref('')
const filter = ref<'all' | 'exec' | 'recommended' | 'bad'>('all')
const addOpen = ref(false)
const addInput = ref('')

// 搜索先行（母命令名/说明），chips 再在搜索集上分选；chips 计数与 shown 同口径（kind 分桶，随搜索联动）
const searched = computed<CmdRow[]>(() => {
  const q = search.value.trim().toLowerCase()
  if (!q) return props.rows
  return props.rows.filter((r) => r.key.toLowerCase().includes(q) || r.desc.toLowerCase().includes(q))
})
const counts = computed(() => ({
  all: searched.value.length,
  exec: searched.value.filter((r) => r.kind === 'exec').length,
  recommended: searched.value.filter((r) => r.kind === 'recommended').length,
  bad: searched.value.filter((r) => r.kind === 'bad').length,
}))
const shown = computed<CmdRow[]>(() =>
  filter.value === 'all' ? searched.value : searched.value.filter((r) => r.kind === filter.value),
)

// 「+ 添加命令」展开行：完整命令输入 + 三行实时校验（全 ✓ 才放行）；通过后父写库并选中新命令
const addCk = computed<Checks>(() => props.checks(addInput.value))
const addOk = computed(() => {
  const c = addInput.value.trim()
  return c !== '' && !props.precheck(c)
})
const addReleased = computed(() => props.isReleased(addInput.value.trim()))
async function onAdd() {
  const c = addInput.value.trim()
  if (!c || !addOk.value) return
  const ok = await props.add(c)
  if (ok) {
    addInput.value = ''
    addOpen.value = false
  }
}

function badgeOf(r: CmdRow): string {
  if (r.kind === 'exec') return `${r.execCount} 条`
  if (r.kind === 'recommended') return '推荐'
  return '⚠ 不会执行'
}
</script>

<template>
  <div class="cmdlist">
    <input v-model="search" class="cl-search input mono" type="text" placeholder="搜索命令（名称/说明）" spellcheck="false" />
    <div class="cl-chips">
      <button class="cl-chip" :class="{ on: filter === 'all' }" @click="filter = 'all'">全部 <b>{{ counts.all }}</b></button>
      <button class="cl-chip" :class="{ on: filter === 'exec' }" @click="filter = 'exec'">已放行 <b>{{ counts.exec }}</b></button>
      <button class="cl-chip" :class="{ on: filter === 'recommended' }" @click="filter = 'recommended'">推荐 <b>{{ counts.recommended }}</b></button>
      <button class="cl-chip" :class="{ on: filter === 'bad' }" @click="filter = 'bad'">不会执行 <b>{{ counts.bad }}</b></button>
    </div>

    <div v-if="shown.length" class="cl-rows">
      <div
        v-for="r in shown"
        :key="r.key"
        class="cmd-row"
        :class="{ active: props.selected === r.key }"
        @click="emit('select', r.key)"
      >
        <span class="row-ico" :style="{ color: props.colorFor(r.cat) }" v-html="props.iconFor(r.cat)"></span>
        <div class="row-main">
          <span class="row-key mono">{{ r.key }}</span>
          <span class="row-desc">{{ r.desc || '自定义命令' }}</span>
        </div>
        <span class="row-badge" :class="`b-${r.kind}`">{{ badgeOf(r) }}</span>
      </div>
    </div>
    <div v-else class="cl-empty">还没有放行任何命令</div>

    <button v-if="!addOpen" class="cl-add" type="button" @click="addOpen = true">+ 添加命令</button>
    <div v-else class="cl-add-area">
      <input v-model="addInput" class="cl-add-input input mono" placeholder="输入完整命令，如 free -h" spellcheck="false" />
      <div class="cl-ck">
        <div class="ck-line">
          <span class="ck-mark" :class="addInput.trim() ? (addCk.tok.ok ? 'ok' : 'bad') : ''">{{ addInput.trim() ? (addCk.tok.ok ? '✓' : '✗') : '' }}</span>
          <span class="ck-label">不超过 8 个词</span>
          <span class="ck-detail">{{ addCk.tok.detail }}</span>
        </div>
        <div class="ck-line">
          <span class="ck-mark" :class="addInput.trim() ? (addCk.meta.ok ? 'ok' : 'bad') : ''">{{ addInput.trim() ? (addCk.meta.ok ? '✓' : '✗') : '' }}</span>
          <span class="ck-label">无特殊字符</span>
          <span class="ck-detail">{{ addCk.meta.ok ? '无' : addCk.meta.detail }}</span>
        </div>
        <div class="ck-line">
          <span class="ck-mark" :class="addInput.trim() ? (addCk.priv.ok ? 'ok' : 'bad') : ''">{{ addInput.trim() ? (addCk.priv.ok ? '✓' : '✗') : '' }}</span>
          <span class="ck-label">非特权命令</span>
          <span class="ck-detail">{{ addCk.priv.ok ? '无' : addCk.priv.detail }}</span>
        </div>
      </div>
      <div class="cl-add-actions">
        <button v-if="addReleased" class="btn btn-primary" disabled>✓ 已放行</button>
        <button v-else class="btn btn-primary" :disabled="!addOk" @click="onAdd">放行</button>
        <button class="btn btn-secondary" @click="addOpen = false; addInput = ''">取消</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.mono { font-family: var(--font-mono, monospace); }
.cmdlist { display: flex; flex-direction: column; gap: 10px; min-width: 0; }
.cl-search { height: 32px; }
.cl-chips { display: flex; flex-wrap: wrap; gap: 6px; }
.cl-chip {
  height: 26px; padding: 0 10px; font-size: var(--font-12);
  border-radius: var(--r-pill); border: 1px solid var(--line2);
  background: var(--bg-glass); color: var(--text-2); cursor: pointer;
  transition: border-color var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease);
}
.cl-chip b { font-weight: 400; margin-left: 4px; color: var(--text-3); }
.cl-chip.on { border-color: var(--acc); color: var(--acc); }
.cl-chip.on b { color: var(--acc); }
.cl-rows {
  display: flex; flex-direction: column;
  border: 1px solid var(--line); border-radius: var(--r-md);
  background: var(--bg-glass); overflow: hidden;
}
/* 规格 5.2：列表行 40px = 图标 + 母命令 + 说明 + 右侧徽标 */
.cmd-row {
  display: flex; align-items: center; gap: 8px;
  height: 40px; padding: 0 10px;
  border-bottom: 1px solid var(--border); cursor: pointer;
  transition: background var(--dur-fast) var(--ease);
}
.cmd-row:last-child { border-bottom: none; }
.cmd-row:hover { background: var(--surface-2, rgba(255, 255, 255, 0.03)); }
.cmd-row.active { box-shadow: inset 2px 0 0 var(--acc); background: var(--surface-2, rgba(255, 255, 255, 0.03)); }
.row-ico { display: inline-flex; flex: none; }
.row-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
.row-key { font-size: 14px; font-weight: 600; color: var(--text-1); font-family: var(--font-mono, monospace); line-height: 1.25; }
.row-desc {
  font-size: 13px; color: var(--text-3); line-height: 1.2;
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.row-badge {
  flex: none; font-size: 11px; white-space: nowrap;
  padding: 1px 8px; border-radius: var(--r-pill);
  border: 1px solid var(--line2); color: var(--text-2);
}
.row-badge.b-exec { color: var(--ok); border-color: color-mix(in srgb, var(--ok) 40%, transparent); }
.row-badge.b-recommended { color: var(--acc); border-color: color-mix(in srgb, var(--acc) 40%, transparent); }
.row-badge.b-bad { color: var(--warn); border-color: color-mix(in srgb, var(--warn) 40%, transparent); }
.cl-empty { font-size: var(--font-13); color: var(--text-3); text-align: center; padding: 24px 0; }
.cl-add {
  display: flex; align-items: center; justify-content: center; gap: 6px;
  height: 34px; border: 1px dashed var(--line2); border-radius: var(--r-md);
  background: var(--bg-glass); color: var(--text-2); font-size: var(--font-13); cursor: pointer;
  transition: color var(--dur-fast) var(--ease), border-color var(--dur-fast) var(--ease);
}
.cl-add:hover { color: var(--acc); border-color: var(--acc); }
.cl-add-area {
  display: flex; flex-direction: column; gap: 8px;
  padding: 10px; border: 1px dashed var(--line2); border-radius: var(--r-md); background: var(--bg-glass);
}
.cl-add-input { height: 32px; }
.cl-ck { display: flex; flex-direction: column; gap: 4px; }
.ck-line { display: flex; align-items: center; gap: 8px; font-size: var(--font-12); color: var(--text-3); }
.ck-mark { width: 16px; text-align: center; font-weight: 700; flex: none; }
.ck-mark.ok { color: var(--ok); }
.ck-mark.bad { color: var(--danger); }
.ck-label { min-width: 84px; }
.ck-detail { color: var(--text-3); }
.cl-add-actions { display: flex; align-items: center; gap: 8px; }
.cl-add-actions .btn { height: 30px; }
</style>
