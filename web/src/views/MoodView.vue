<script setup lang="ts">
// UI-3b 阶段3 §4.2：记忆与做梦页——心情卡（V/E 滑条+手动+重置）
// + 做梦状态卡（status/频率/手动触发）+ 梦日志卡（默认 done/rejected/error + 聚合行可展开全量）。
// UI-3d M3：心情历史双线 sparkline（v/e 两系列最近 200 点，复用仪表盘 ECharts 模式）。
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import * as echarts from 'echarts/core'
import { LineChart } from 'echarts/charts'
import { GridComponent, TooltipComponent, LegendComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import { getDreamLog, getDreamStatus, getMood, getMoodHistory, putMood, resetMood, runMemoryDream, type DreamLogRow, type DreamStatus, type MoodHistoryPoint, type MoodState } from '../api'
import { toast } from '../components/toast'
import UiSlider from '../components/UiSlider.vue'
import { usePolling } from '../composables/usePolling'

echarts.use([LineChart, GridComponent, TooltipComponent, LegendComponent, CanvasRenderer])

// 图表字体/颜色读 CSS token（随主题）
function chartStyle() {
  const cs = getComputedStyle(document.documentElement)
  return {
    fontFamily: `${cs.getPropertyValue('--font-mono').trim()}, sans-serif`,
    text2: cs.getPropertyValue('--text-2').trim() || '#9aa7bd',
    text3: cs.getPropertyValue('--text-3').trim() || '#64748b',
    border: cs.getPropertyValue('--border').trim() || 'rgba(255,255,255,.08)',
    accent: cs.getPropertyValue('--accent').trim() || '#7c8cff',
    accent2: cs.getPropertyValue('--accent-2').trim() || '#22d3ee',
  }
}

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

// ---------- M3：心情历史双线 sparkline ----------
const hist = shallowRef<MoodHistoryPoint[]>([])
const histEl = ref<HTMLElement | null>(null)
let histChart: echarts.ECharts | null = null
let histRo: ResizeObserver | null = null
const SOURCE_ZH: Record<string, string> = { extract: '对话提取', manual: '手动', reset: '重置' }

async function loadHistory() {
  try {
    const r = await getMoodHistory(200)
    hist.value = r.items
    renderHistory()
  } catch { /* toast 已提示 */ }
}

function renderHistory() {
  if (!histChart) return
  const st = chartStyle()
  const pts = hist.value
  const xs = pts.map((p) => new Date(p.ts * 1000).toLocaleTimeString('zh-CN', { hour12: false, hour: '2-digit', minute: '2-digit' }))
  histChart.setOption({
    textStyle: { fontFamily: st.fontFamily },
    color: [st.accent, st.accent2],
    grid: { left: 34, right: 12, top: 28, bottom: 22 },
    legend: { show: pts.length > 0, top: 2, right: 4, textStyle: { color: st.text2, fontSize: 11, fontFamily: st.fontFamily }, data: ['愉悦度', '活跃度'] },
    xAxis: { type: 'category', data: xs, axisLabel: { color: st.text3, fontSize: 10, fontFamily: st.fontFamily }, axisLine: { lineStyle: { color: st.border } } },
    yAxis: { type: 'value', min: -1, max: 1, splitLine: { lineStyle: { color: st.border } }, axisLabel: { color: st.text3, fontSize: 10, fontFamily: st.fontFamily } },
    tooltip: {
      trigger: 'axis',
      formatter: (params: Array<{ dataIndex: number }>) => {
        const p = pts[params[0]?.dataIndex ?? 0]
        if (!p) return ''
        return `${new Date(p.ts * 1000).toLocaleString('zh-CN', { hour12: false })}<br/>愉悦度 ${p.valence.toFixed(2)} · 活跃度 ${p.energy.toFixed(2)}<br/>${p.label}（${SOURCE_ZH[p.source] ?? p.source}）`
      },
    },
    series: [
      { name: '愉悦度', type: 'line', smooth: true, showSymbol: false, data: pts.map((p) => +p.valence.toFixed(3)), lineStyle: { width: 1.5 } },
      { name: '活跃度', type: 'line', smooth: true, showSymbol: false, data: pts.map((p) => +p.energy.toFixed(3)), lineStyle: { width: 1.5 } },
    ],
  })
}

async function save() {
  try {
    state.value = await putMood(vNum.value, eNum.value)
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
    await loadHistory() // M3：手动写入即入历史
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function reset() {
  try {
    state.value = await resetMood()
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
    await loadHistory() // M3：重置即入历史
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
    // M3：轮询顺带增量刷新历史（对话提取后曲线可见）
    await loadHistory()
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
  // M3：历史双线 sparkline（先 init 再拉数，renderHistory 依赖图表实例）
  if (histEl.value) {
    histChart = echarts.init(histEl.value)
    histRo = new ResizeObserver(() => histChart?.resize())
    histRo.observe(histEl.value)
  }
  loadHistory()
})
onUnmounted(() => {
  moodPoller.stop()
  dreamPoller.stop()
  histRo?.disconnect()
  histChart?.dispose()
  histChart = null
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
        <span class="hint">心情由每轮对话温和更新（目标拉扯+非对称衰减：负面缠绵、正面快退）；标签滞回防抖；手动修改立即生效。</span>
      </div>
    </section>

    <!-- M3：心情历史（v/e 双线，最近 200 点） -->
    <section class="card reveal">
      <div class="card-title-row">
        <div class="card-title">心情历史（最近 {{ hist.length }} 点）</div>
        <button class="btn btn-link" @click="loadHistory">刷新历史</button>
      </div>
      <div ref="histEl" class="hist-chart">
        <div v-if="!hist.length" class="hint hist-empty">暂无历史——对话提取/手动保存/重置后自动记录。</div>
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
/* M3：历史双线 sparkline 容器 */
.hist-chart { height: 150px; width: 100%; position: relative; }
.hist-empty { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; }
.card-title-row .btn-link { margin-left: auto; }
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
