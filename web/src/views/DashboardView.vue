<script setup lang="ts">
import { onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import * as echarts from 'echarts/core'
import { LineChart, PieChart } from 'echarts/charts'
import { GridComponent, TooltipComponent, LegendComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import {
  getTokensSummary,
  getMetrics,
  getState,
  type TokenSummary,
  type MetricsView,
  type AppState,
} from '../api'

// ECharts 按需注册（严禁全量 import——会使 bundle 暴涨）：折线 + 饼图 + 网格/提示/图例 + 画布渲染器
echarts.use([LineChart, PieChart, GridComponent, TooltipComponent, LegendComponent, CanvasRenderer])

const summary = ref<TokenSummary | null>(null)
const metrics = ref<MetricsView | null>(null)
const state = ref<AppState | null>(null)
// 内存 sparkline 仅前端态（近 60 采样，10s 轮询累积，刷新清零——§7.1 卡3 简化注释）
const rssSamples = shallowRef<number[]>([])

const tokenEl = ref<HTMLElement | null>(null)
const callerEl = ref<HTMLElement | null>(null)
const sparkEl = ref<HTMLElement | null>(null)
let tokenChart: echarts.ECharts | null = null
let callerChart: echarts.ECharts | null = null
let sparkChart: echarts.ECharts | null = null
let timer: ReturnType<typeof setInterval> | null = null

// no_usage 汇总：>0 时图下注释（§7.1 卡1）
const noUsageTotal = ref(0)

const fmtMB = (kb: number) => (kb / 1024).toFixed(1)

function uptimeText(secs: number): string {
  const d = Math.floor(secs / 86400)
  const h = Math.floor((secs % 86400) / 3600)
  const m = Math.floor((secs % 3600) / 60)
  if (d > 0) return `${d}天${h}时`
  if (h > 0) return `${h}时${m}分`
  return `${m}分`
}

const cards4 = () => {
  const s = state.value
  return [
    { label: '累计发送', value: s ? String(s.messages_sent) : '--' },
    { label: '累计接收', value: s ? String(s.events_received) : '--' },
    { label: '会话数', value: s ? String(s.sessions) : '--' },
    { label: '运行时长', value: uptimeText(uptimeSecs.value) },
  ]
}
const uptimeSecs = ref(0)

function renderToken() {
  if (!tokenChart || !summary.value) return
  const d = summary.value.daily
  tokenChart.setOption({
    tooltip: { trigger: 'axis' },
    legend: { data: ['prompt', 'completion', '调用次数'], textStyle: { fontSize: 11 } },
    grid: { left: 44, right: 44, top: 28, bottom: 24 },
    xAxis: { type: 'category', data: d.map((r) => r.date.slice(5)), axisLabel: { fontSize: 10 } },
    yAxis: [
      { type: 'value', name: 'token', axisLabel: { fontSize: 10 } },
      { type: 'value', name: '次', axisLabel: { fontSize: 10 }, splitLine: { show: false } },
    ],
    series: [
      { name: 'prompt', type: 'line', stack: 'tok', areaStyle: {}, smooth: true, data: d.map((r) => r.prompt) },
      { name: 'completion', type: 'line', stack: 'tok', areaStyle: {}, smooth: true, data: d.map((r) => r.completion) },
      { name: '调用次数', type: 'line', yAxisIndex: 1, smooth: true, data: d.map((r) => r.calls) },
    ],
  })
  noUsageTotal.value = d.reduce((a, r) => a + r.no_usage_calls, 0)
}

function renderSpark() {
  if (!sparkChart) return
  const s = rssSamples.value
  sparkChart.setOption({
    grid: { left: 2, right: 2, top: 6, bottom: 2 },
    xAxis: { type: 'category', show: false, data: s.map((_, i) => String(i)) },
    yAxis: { type: 'value', show: false, min: (v: { min: number }) => v.min * 0.98 },
    tooltip: { trigger: 'axis', formatter: (p: Array<{ value: number }>) => `${(p[0].value / 1024).toFixed(1)} MB` },
    series: [{ type: 'line', data: s, smooth: true, showSymbol: false, areaStyle: {}, lineStyle: { width: 1.5 } }],
  })
}

async function pollSummary() {
  try {
    // 卡1 近 14 天曲线 + 卡2 近 7 天 caller 占比：各取各的 days
    const [s14, s7] = await Promise.all([getTokensSummary(14), getTokensSummary(7)])
    summary.value = s14
    // 卡2 用近 7 天 by_caller——单独存一份
    callerRows.value = s7.by_caller
    renderToken()
    renderCaller7()
  } catch { /* 保留旧数据 */ }
}
const callerRows = ref<TokenSummary['by_caller']>([])
function renderCaller7() {
  if (!callerChart) return
  const rows = callerRows.value
  callerChart.setOption({
    tooltip: { trigger: 'item' },
    legend: { bottom: 0, textStyle: { fontSize: 11 }, formatter: (name: string) => {
      const r = rows.find((x) => x.caller === name)
      return r ? `${name} (${r.calls})` : name
    } },
    series: [{
      type: 'pie', radius: ['40%', '68%'], center: ['50%', '44%'],
      data: rows.map((r) => ({ name: r.caller, value: r.prompt + r.completion })),
      label: { fontSize: 10 },
    }],
  })
}

async function pollMetrics() {
  try {
    const m = await getMetrics()
    metrics.value = m
    uptimeSecs.value = m.uptime_secs
    rssSamples.value = [...rssSamples.value, m.rss_kb].slice(-60)
    renderSpark()
  } catch { /* 保留旧数据 */ }
}

async function pollState() {
  try {
    state.value = await getState()
  } catch { /* 保留旧数据 */ }
}

function onResize() {
  tokenChart?.resize()
  callerChart?.resize()
  sparkChart?.resize()
}

onMounted(async () => {
  if (tokenEl.value) tokenChart = echarts.init(tokenEl.value)
  if (callerEl.value) callerChart = echarts.init(callerEl.value)
  if (sparkEl.value) sparkChart = echarts.init(sparkEl.value)
  await Promise.all([pollSummary(), pollMetrics(), pollState()])
  renderSpark()
  // 资源曲线 10s 固定节流轮询；token/state 30s
  timer = setInterval(() => {
    pollMetrics()
    pollState()
  }, 10000)
  window.addEventListener('resize', onResize)
})
onUnmounted(() => {
  if (timer) clearInterval(timer)
  window.removeEventListener('resize', onResize)
  tokenChart?.dispose()
  callerChart?.dispose()
  sparkChart?.dispose()
})

watch(callerRows, renderCaller7)
</script>

<template>
  <div>
    <h1 class="page-title">仪表盘</h1>

    <div class="grid">
      <!-- 卡1 Token 消耗 -->
      <div class="card wide">
        <div class="card-title">Token 消耗（近 14 天）</div>
        <div ref="tokenEl" class="chart chart-lg"></div>
        <div v-if="noUsageTotal > 0" class="note">
          该期间 {{ noUsageTotal }} 次调用无 usage 数据（端点未返回），按次计数
        </div>
      </div>

      <!-- 卡2 调用方占比 -->
      <div class="card">
        <div class="card-title">调用方占比（近 7 天）</div>
        <div ref="callerEl" class="chart chart-md"></div>
      </div>

      <!-- 卡3 资源 -->
      <div class="card">
        <div class="card-title">资源</div>
        <div class="res-num">
          <span class="res-rss">{{ metrics ? fmtMB(metrics.rss_kb) : '--' }}</span>
          <span class="res-unit">MB RSS</span>
        </div>
        <div ref="sparkEl" class="chart chart-spark"></div>
        <div class="res-meta">
          <span>workers: {{ metrics ? metrics.workers : '--' }}</span>
          <span>available: {{ metrics ? metrics.available_parallelism : '--' }}</span>
          <span>构建: {{ metrics ? (metrics.build_mode === 'embed' ? '单文件嵌入' : '磁盘模式') : '--' }}</span>
          <span>v{{ metrics ? metrics.version : '--' }}</span>
        </div>
      </div>

      <!-- 卡4 会话概况 -->
      <div class="card wide">
        <div class="card-title">会话概况</div>
        <div class="cards4">
          <div v-for="c in cards4()" :key="c.label" class="mini">
            <div class="mini-label">{{ c.label }}</div>
            <div class="mini-value">{{ c.value }}</div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.grid {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 12px;
}
.card.wide { grid-column: 1 / -1; }
.card-title { font-size: var(--font-13); font-weight: 600; color: var(--text-2); margin-bottom: 8px; }
.chart { width: 100%; }
.chart-lg { height: 260px; }
.chart-md { height: 240px; }
.chart-spark { height: 48px; margin: 4px 0; }
.note { font-size: var(--font-12); color: var(--warn, #d29922); margin-top: 6px; }
.res-num { display: flex; align-items: baseline; gap: 6px; }
.res-rss { font-size: 28px; font-family: var(--font-mono); font-weight: 600; }
.res-unit { font-size: var(--font-12); color: var(--text-3); }
.res-meta { display: flex; flex-wrap: wrap; gap: 12px; font-size: var(--font-12); color: var(--text-2); }
.cards4 { display: grid; grid-template-columns: repeat(4, 1fr); gap: 12px; }
.mini-label { font-size: var(--font-12); color: var(--text-3); }
.mini-value { font-size: 22px; font-family: var(--font-mono); font-weight: 600; }
@media (max-width: 720px) {
  .grid { grid-template-columns: 1fr; }
  .cards4 { grid-template-columns: repeat(2, 1fr); }
}
</style>
