<script setup lang="ts">
// UI-3b 阶段3 §4.2：记忆与做梦页——心情卡（V/E 滑条+手动+重置）
// + 做梦状态卡（status/频率/手动触发）+ 梦日志卡（默认 done/rejected/error + 聚合行可展开全量）。
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { getDreamLog, getDreamStatus, getMood, putMood, resetMood, runMemoryDream, type DreamLogRow, type DreamStatus, type MoodState } from '../api'
import { toast } from '../components/toast'
import UiSlider from '../components/UiSlider.vue'
import { usePolling } from '../composables/usePolling'

// ---------- 心情 ----------
const state = ref<MoodState | null>(null)
const vInput = ref('')
const eInput = ref('')

const vNum = computed(() => parseFloat(vInput.value))
const eNum = computed(() => parseFloat(eInput.value))
const dirty = computed(() => {
  if (!state.value) return false
  // R6：数值比较（vInput 可能为 "1.00" 形式，避免 String 字面比较误判恒脏）
  const v = parseFloat(vInput.value)
  const e = parseFloat(eInput.value)
  return Number.isNaN(v) || Number.isNaN(e)
    || Math.abs(v - state.value.valence) > 1e-9
    || Math.abs(e - state.value.energy) > 1e-9
})

// R6：UiSlider（0~100）↔ 心情轴映射（V: -1~1 → 0~100 取 v*50+50；E: 0~1 → e*100）。
// 手柄单一数据源 = 本地编辑值（vInput/eInput，映射回 0~100 后派生手柄位置）——
//  拖动即时 emit → 写本地值 → 手柄即时跟手（拖动中禁用过渡）；
//  外部值变化（load/poll/save 同步本地值）→ 手柄 160ms 缓动跟随，无需手动刷新。
const clampV = (x: number) => Math.max(-1, Math.min(1, x))
const clampE = (x: number) => Math.max(0, Math.min(1, x))
const vSlider = computed(() => {
  const x = vInput.value !== '' && !Number.isNaN(vNum.value) ? clampV(vNum.value) : (state.value?.valence ?? 0)
  return Math.round(x * 50 + 50)
})
const eSlider = computed(() => {
  const x = eInput.value !== '' && !Number.isNaN(eNum.value) ? clampE(eNum.value) : (state.value?.energy ?? 0)
  return Math.round(x * 100)
})
function onVSlider(v: number) { vInput.value = ((v - 50) / 50).toFixed(2) }
function onESlider(v: number) { eInput.value = (v / 100).toFixed(2) }

async function load() {
  try {
    state.value = await getMood()
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
  } catch { /* toast 已提示 */ }
}

async function save() {
  try {
    state.value = await putMood(vNum.value, eNum.value)
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function reset() {
  try {
    state.value = await resetMood()
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
    toast('已重置')
  } catch { /* toast 已提示 */ }
}

// ---------- 做梦（记忆整理） ----------
const dreamStatus = ref<DreamStatus | null>(null)
const dreamLog = ref<DreamLogRow[]>([])
const dreaming = ref(false)
const logExpanded = ref(false)

const DREAM_STATUS: Record<string, { label: string; cls: string }> = {
  done: { label: '已完成', cls: 'chip-ok' },
  rejected: { label: '已拒收', cls: 'chip-danger' },
  skipped: { label: '已跳过（节流）', cls: 'chip-muted' },
  error: { label: '出错', cls: 'chip-danger' },
}

function lastDreamText(s: DreamStatus | null): string {
  if (!s || !s.last_at) return '从未'
  const sec = Math.max(0, Math.floor(Date.now() / 1000) - s.last_at)
  if (sec < 3600) return `${sec} 秒前`
  if (sec < 86400) return `${Math.floor(sec / 3600)} 小时前`
  if (sec < 86400 * 30) return `${Math.floor(sec / 86400)} 天前`
  if (sec < 86400 * 365) return `${Math.floor(sec / (86400 * 30))} 个月前`
  return '超过一年'
}

// §4.2：默认只显示 done/rejected/error；skipped 折叠进聚合行
const visibleLog = computed(() =>
  logExpanded.value ? dreamLog.value : dreamLog.value.filter((r) => r.status !== 'skipped'),
)
const skippedCount = computed(() => dreamLog.value.filter((r) => r.status === 'skipped').length)

async function loadDream() {
  try {
    const [st, lg] = await Promise.all([getDreamStatus(), getDreamLog(30)])
    dreamStatus.value = st
    dreamLog.value = lg.items
  } catch { /* toast 已提示 */ }
}

async function runDream() {
  dreaming.value = true
  try {
    const r = await runMemoryDream(true)
    if (r.groups > 0) {
      toast(`整理完成：合并 ${r.merged} 条、删除 ${r.dropped} 条`)
    } else {
      toast('已跳过（24h 内）')
    }
    await loadDream()
  } catch { /* toast 已提示 */ } finally {
    dreaming.value = false
  }
}

function fmtTime(ts: number): string {
  if (!ts) return '--'
  const d = new Date(ts * 1000)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

// A15：心情 15s + 做梦状态 15s 轮询（document.hidden 暂停）+ 更新于 + 手动刷新
const updatedAt = ref('')
const refreshing = ref(false)
function markUpdated() {
  updatedAt.value = new Date().toLocaleTimeString('zh-CN', { hour12: false, hour: '2-digit', minute: '2-digit', second: '2-digit' })
}
async function pollMood() {
  try {
    state.value = await getMood()
    // 仅空闲时同步输入框（避免打断拖动）
    if (!dirty.value) {
      vInput.value = String(state.value.valence)
      eInput.value = String(state.value.energy)
    }
  } catch { /* 保留旧数据 */ }
  markUpdated()
}
async function pollDream() {
  try {
    const st = await getDreamStatus()
    dreamStatus.value = st
  } catch { /* 保留旧数据 */ }
}
async function refreshAll() {
  refreshing.value = true
  try {
    await Promise.all([pollMood(), loadDream()])
  } finally {
    refreshing.value = false
  }
}
const moodPoller = usePolling(pollMood, 15000)
const dreamPoller = usePolling(() => pollDream(), 15000)

onMounted(() => {
  load()
  loadDream()
  moodPoller.start()
  dreamPoller.start()
})
onUnmounted(() => {
  moodPoller.stop()
  dreamPoller.stop()
})
</script>

<template>
  <div class="mood-view">
    <div class="head">
      <div class="eyebrow">MOOD · DREAM</div>
      <h1 class="page-title">记忆与做梦</h1>
      <div class="hint">心情为机器人全局状态，不区分会话；做梦 = 记忆整理（24h 节流，启动时自动）。</div>
      <div class="mood-live">
        <span v-if="updatedAt" class="upd">更新于 {{ updatedAt }}</span>
        <button class="btn btn-secondary" :disabled="refreshing" @click="refreshAll">
          {{ refreshing ? '刷新中…' : '刷新' }}
        </button>
      </div>
    </div>

    <!-- 心情卡 -->
    <section class="card reveal d1">
      <div class="card-title-row">
        <div class="card-title">当前心情</div>
        <span class="chip chip-info">{{ state?.descriptor ?? '--' }}</span>
      </div>
      <div class="mood-grid">
        <div class="mood-field">
          <div class="mood-head"><span>愉悦度（-1 ~ 1）</span><b class="num">{{ vInput }}</b></div>
          <UiSlider :model-value="vSlider" min-label="消极" max-label="积极" @update:model-value="onVSlider" />
        </div>
        <div class="mood-field">
          <div class="mood-head"><span>活跃度（0 ~ 1）</span><b class="num">{{ eInput }}</b></div>
          <UiSlider :model-value="eSlider" min-label="低" max-label="高" @update:model-value="onESlider" />
        </div>
      </div>
      <div class="mood-actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
        <button class="btn btn-secondary" @click="reset">重置</button>
        <span class="hint">心情由每轮对话自动更新，并随时间向基线（0.0 / 0.5）回归；手动修改立即生效。</span>
      </div>
    </section>

    <!-- 做梦状态卡 -->
    <section class="card reveal d2">
      <div class="card-title-row">
        <div class="card-title">记忆整理（做梦）</div>
        <button class="btn btn-primary" :disabled="dreaming" @click="runDream">
          {{ dreaming ? '整理中…' : '整理一次' }}
        </button>
      </div>
      <div class="dream-status">
        <span class="ds-item">上次整理：<b class="num">{{ lastDreamText(dreamStatus) }}</b></span>
        <span class="ds-item">备份：<b class="num">{{ dreamStatus?.backups.length ?? 0 }}</b> 份</span>
        <span class="ds-item">频率：距上次 ≥ 24 小时自动进行</span>
      </div>
      <div class="hint">整理前自动备份最近 5 份，LLM 输出经三重校验（覆盖完整/删减限比/失败回滚），任何校验不过该组保持原状。</div>
    </section>

    <!-- 梦日志卡 -->
    <section class="card reveal d3">
      <div class="card-title-row">
        <div class="card-title">梦日志（近 30 次）</div>
        <button v-if="skippedCount > 0" class="btn btn-link" @click="logExpanded = !logExpanded">
          {{ logExpanded ? '收起节流行' : `另有 ${skippedCount} 次节流跳过，展开全量` }}
        </button>
      </div>
      <table v-if="visibleLog.length" class="dream-table">
        <thead>
          <tr>
            <th class="th">时间</th><th class="th">会话</th><th class="th">状态</th>
            <th class="th">保留</th><th class="th">合并</th><th class="th">删除</th><th class="th">摘要</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(row, i) in visibleLog" :key="row.id" class="tbl-row" :style="{ '--i': i }">
            <td class="td num">{{ fmtTime(row.created_at) }}</td>
            <td class="td mono">{{ row.chat_id || '（全局）' }}</td>
            <td class="td"><span class="chip" :class="DREAM_STATUS[row.status]?.cls ?? 'chip-muted'">{{ DREAM_STATUS[row.status]?.label ?? row.status }}</span></td>
            <td class="td num">{{ row.kept }}</td>
            <td class="td num">{{ row.merged }}</td>
            <td class="td num">{{ row.dropped }}</td>
            <td class="td detail" :title="row.detail">{{ row.detail || '—' }}</td>
          </tr>
        </tbody>
      </table>
      <div v-else class="hint">暂无梦日志记录。</div>
    </section>
  </div>
</template>

<style scoped>
.mood-view { display: flex; flex-direction: column; gap: 12px; }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 4px; }
.hint { font-size: 12.5px; color: var(--text-2); line-height: 1.6; }
.card-title-row { display: flex; align-items: center; gap: 12px; margin-bottom: 10px; }
.card-title { font-size: var(--font-14); font-weight: 600; color: var(--text-1); }
.card-title-row .btn-primary { margin-left: auto; }
.mood-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin-bottom: 12px; }
.mood-field { display: flex; flex-direction: column; gap: 8px; }
.mood-head { display: flex; justify-content: space-between; font-size: var(--font-13); color: var(--text-2); }
.mood-head b { font-size: 18px; color: var(--acc); }
.mood-field input[type='range'] {
  accent-color: var(--acc);
  height: 4px;
}
.mood-actions { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.dream-status { display: flex; gap: 18px; flex-wrap: wrap; margin-bottom: 8px; }
.ds-item { font-size: var(--font-13); color: var(--text-2); }
.ds-item b { font-size: var(--font-14); color: var(--text-1); }
.dream-table { width: 100%; border-collapse: collapse; }
.th, .td { padding: 7px 10px; text-align: left; font-size: var(--font-13); border-bottom: 1px solid var(--line); }
.th { font-size: var(--font-11); color: var(--text-3); letter-spacing: 0.06em; font-weight: 600; }
.mono { font-family: var(--font-mono); font-size: var(--font-12); }
.num { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
.detail { max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--text-2); }
.chip-muted { color: var(--text-2); border-color: var(--line2); }
@media (max-width: 980px) { .mood-grid { grid-template-columns: 1fr; } }
</style>
