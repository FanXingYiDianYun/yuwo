<script setup lang="ts">
// UI-3b 阶段4 §5.1：仪表盘 E9/E20/E22/E23 全量——KPI 玻璃卡（spot 光斑/beam/scanline）+ 大数字 46px
// + spark draw/涟漪（RSS 卡）+ bars 逐根生长（近 7 天 calls）；ticker 归全局 AppLayout，本页移除本地跑马灯。
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import * as echarts from 'echarts/core'
import { LineChart, PieChart } from 'echarts/charts'
import { GridComponent, TooltipComponent, LegendComponent, MarkPointComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import AnimatedNumber from '../components/AnimatedNumber.vue'
import { usePolling } from '../composables/usePolling'
import {
  getTokensSummary, getMetrics, getState,
  type TokenSummary, type MetricsView, type AppState,
} from '../api'

// ECharts 按需注册（折线 + 饼图 + 网格/提示/图例/标注点 + 画布渲染器）
echarts.use([LineChart, PieChart, GridComponent, TooltipComponent, LegendComponent, MarkPointComponent, CanvasRenderer])

// §6.3 调用方中文映射（显示文案一律中文；key 为后端 caller 原值）
const CALLER_ZH: Record<string, string> = {
  main: '主对话', extract: '记忆提取', dream: '做梦整理', sing: '歌词生成',
  tool: '工具调用', regenerate: '人格生成', debug: '调试台', other: '其他',
}
const zh = (caller: string) => CALLER_ZH[caller] ?? CALLER_ZH.other

// §6.6 图表字体/颜色读 CSS token（getComputedStyle 一次，随主题重建）
function chartStyle() {
  const cs = getComputedStyle(document.documentElement)
  const mono = cs.getPropertyValue('--font-mono').trim()
  return {
    fontFamily: `${mono}, sans-serif`,
    text2: cs.getPropertyValue('--text-2').trim() || '#9aa7bd',
    text3: cs.getPropertyValue('--text-3').trim() || '#64748b',
    border: cs.getPropertyValue('--border').trim() || 'rgba(255,255,255,.08)',
    accent: cs.getPropertyValue('--accent').trim() || '#7c8cff',
    accent2: cs.getPropertyValue('--accent-2').trim() || '#22d3ee',
    palette: Array.from({ length: 8 }, (_, i) =>
      cs.getPropertyValue(`--palette-${i + 1}`).trim() || '#7c8cff'),
  }
}
let style = chartStyle()

const summary = ref<TokenSummary | null>(null)
const metrics = ref<MetricsView | null>(null)
const state = ref<AppState | null>(null)
const callerRows = ref<TokenSummary['by_caller']>([])
const callerTotal = ref(0)
const noUsageTotal = ref(0)
const todayTokens = ref(0)
const uptimeSecs = ref(0)
// 内存 sparkline 仅前端态（近 60 采样，10s 轮询累积，刷新清零）
const rssSamples = shallowRef<number[]>([])

const tokenEl = ref<HTMLElement | null>(null)
const callerEl = ref<HTMLElement | null>(null)
const sparkEl = ref<HTMLElement | null>(null)
let tokenChart: echarts.ECharts | null = null
let callerChart: echarts.ECharts | null = null
let sparkChart: echarts.ECharts | null = null
let ro: ResizeObserver | null = null

const rssMB = computed(() => (metrics.value ? metrics.value.rss_kb / 1024 : 0))

// E22：RSS spark 点列（采样点抽稀至 20，SVG polyline + 端点涟漪）
const sparkPts = computed(() => {
  const s = rssSamples.value
  if (s.length === 0) return ''
  const step = Math.max(1, Math.floor(s.length / 19))
  const picked: number[] = []
  for (let i = 0; i < s.length; i += step) picked.push(s[i])
  if (picked[picked.length - 1] !== s[s.length - 1]) picked.push(s[s.length - 1])
  const max = Math.max(1, ...picked)
  const H = 40
  return picked.map((v, i) => `${(i / Math.max(1, picked.length - 1)) * 220},${H - (v / max) * H}`).join(' ')
})
const sparkEnd = computed(() => {
  const s = sparkPts.value.split(' ')
  const last = s[s.length - 1] ?? '220,40'
  const [x, y] = last.split(',')
  return { x: +x, y: +y }
})
// E23：近 7 天 calls bars
const bars7 = computed(() => {
  const d = summary.value?.daily ?? []
  const last7 = d.slice(-7)
  const max = Math.max(1, ...last7.map((r) => r.calls))
  return last7.map((r) => ({ label: r.date.slice(5), h: Math.max(4, Math.round((r.calls / max) * 64)), hot: r.calls === max }))
})
// E9 spot 光斑：hover 坐标写入 CSS 变量
function onSpot(e: MouseEvent, el: Element) {
  const r = (el as HTMLElement).getBoundingClientRect()
  ;(el as HTMLElement).style.setProperty('--mx', `${e.clientX - r.left}px`)
  ;(el as HTMLElement).style.setProperty('--my', `${e.clientY - r.top}px`)
}

function uptimeText(secs: number): string {
  const d = Math.floor(secs / 86400)
  const h = Math.floor((secs % 86400) / 3600)
  const m = Math.floor((secs % 3600) / 60)
  return `${d}天${h}时${m}分`
}
const uptimeZH = computed(() => uptimeText(uptimeSecs.value))

function renderToken() {
  if (!tokenChart || !summary.value) return
  const d = summary.value.daily
  tokenChart.setOption({
    textStyle: { fontFamily: style.fontFamily, color: style.text2 },
    tooltip: {
      trigger: 'axis',
      valueFormatter: (v: number) => (v ?? 0).toLocaleString('zh-CN'),
    },
    legend: {
      top: 0, right: 0,
      data: ['输入 tokens', '输出 tokens', '调用次数'],
      textStyle: { fontSize: 11, color: style.text2 },
      inactiveColor: style.text3,
    },
    grid: { left: 56, right: 52, top: 30, bottom: 26 },
    xAxis: {
      type: 'category', data: d.map((r) => r.date.slice(5)),
      axisLabel: { fontSize: 10 }, axisLine: { lineStyle: { color: style.border } },
    },
    yAxis: [
      { type: 'value', name: 'tokens', nameTextStyle: { fontSize: 10 }, axisLabel: { fontSize: 10, formatter: (v: number) => v.toLocaleString('zh-CN') } },
      { type: 'value', name: '次数', nameTextStyle: { fontSize: 10 }, axisLabel: { fontSize: 10 }, splitLine: { show: false } },
    ],
    series: [
      {
        name: '输入 tokens', type: 'line', stack: 'tok', smooth: 0.4,
        data: d.map((r) => r.prompt),
        lineStyle: { width: 1.4, color: style.accent2, shadowBlur: 8, shadowColor: 'rgba(34,211,238,.4)' },
        areaStyle: { color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
          { offset: 0, color: 'rgba(34,211,238,.35)' }, { offset: 1, color: 'rgba(34,211,238,0)' }]) },
        showSymbol: false,
      },
      {
        name: '输出 tokens', type: 'line', stack: 'tok', smooth: 0.4,
        data: d.map((r) => r.completion),
        lineStyle: { width: 1.4, color: style.accent, shadowBlur: 8, shadowColor: 'rgba(124,140,255,.4)' },
        areaStyle: { color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
          { offset: 0, color: 'rgba(124,140,255,.35)' }, { offset: 1, color: 'rgba(124,140,255,0)' }]) },
        showSymbol: false,
      },
      {
        name: '调用次数', type: 'line', yAxisIndex: 1, smooth: 0.4, showSymbol: false,
        data: d.map((r) => r.calls),
        lineStyle: { width: 1.4, type: 'dashed', color: style.text3 },
      },
    ],
  })
  noUsageTotal.value = d.reduce((a, r) => a + r.no_usage_calls, 0)
  const last = d[d.length - 1]
  todayTokens.value = last ? last.prompt + last.completion : 0
}

function renderCaller7() {
  if (!callerChart) return
  const rows = callerRows.value
  const total = rows.reduce((a, r) => a + r.calls, 0)
  callerTotal.value = total
  callerChart.setOption({
    textStyle: { fontFamily: style.fontFamily, color: style.text2 },
    color: style.palette,
    tooltip: { trigger: 'item', formatter: (p: { name: string; value: number; percent: number }) =>
      `${p.name}<br/>${p.value.toLocaleString('zh-CN')} 次 · ${p.percent}%` },
    legend: {
      orient: 'vertical', right: 4, top: 'middle',
      textStyle: { fontSize: 11, color: style.text2 },
      formatter: (name: string) => {
        const r = rows.find((x) => zh(x.caller) === name)
        return r ? `${name}  ${r.calls.toLocaleString('zh-CN')}` : name
      },
    },
    title: {
      text: '近 7 天调用',
      subtext: `${total.toLocaleString('zh-CN')} 次`,
      left: '34%', top: '40%', textAlign: 'center',
      textStyle: { fontSize: 12, fontWeight: 500, color: style.text2 },
      subtextStyle: { fontSize: 16, fontFamily: style.fontFamily, color: style.accent },
    },
    series: [{
      type: 'pie', radius: ['52%', '74%'], center: ['35%', '48%'],
      data: rows.map((r) => ({ name: zh(r.caller), value: r.calls })),
      label: { show: false },
      itemStyle: { borderColor: 'transparent', borderWidth: 2 },
    }],
  })
}

function renderSpark() {
  if (!sparkChart) return
  const s = rssSamples.value
  const cur = s.length ? +(s[s.length - 1] / 1024).toFixed(1) : 0
  sparkChart.setOption({
    textStyle: { fontFamily: style.fontFamily },
    grid: { left: 54, right: 64, top: 10, bottom: 8 },
    xAxis: { type: 'category', show: false, data: s.map((_, i) => String(i)) },
    yAxis: {
      type: 'value',
      min: (v: { min: number }) => v.min,
      max: (v: { max: number }) => v.max,
      interval: undefined,
      splitNumber: 1,
      axisLabel: {
        fontSize: 10, fontFamily: style.fontFamily, color: style.text3,
        formatter: (val: number) => `${(val / 1024).toFixed(0)} MB`,
      },
      splitLine: { lineStyle: { color: style.border } },
    },
    tooltip: { trigger: 'axis', formatter: (p: Array<{ value: number }>) => `${(p[0].value / 1024).toFixed(1)} MB` },
    series: [{
      type: 'line', data: s, smooth: true, showSymbol: false,
      lineStyle: { width: 1.5, color: style.accent2 },
      areaStyle: { color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
        { offset: 0, color: 'rgba(34,211,238,.3)' }, { offset: 1, color: 'rgba(34,211,238,0)' }]) },
      markPoint: {
        symbol: 'rect', symbolSize: 1, silent: true,
        label: { show: true, formatter: `${cur} MB`, fontSize: 10, fontFamily: style.fontFamily, color: style.accent2 },
        data: [{ coord: [s.length - 1, s[s.length - 1] ?? 0] }],
      },
    }],
  })
}

async function pollSummary() {
  try {
    const [s14, s7] = await Promise.all([getTokensSummary(14), getTokensSummary(7)])
    summary.value = s14
    callerRows.value = s7.by_caller
    renderToken()
    renderCaller7()
  } catch { /* 保留旧数据 */ }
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

// A15 实时刷新：state/metrics 10s 轮询（document.hidden 暂停）+ 「更新于」时间戳 + 手动刷新
const updatedAt = ref('')
const refreshing = ref(false)
function markUpdated() {
  updatedAt.value = new Date().toLocaleTimeString('zh-CN', {
    hour12: false, hour: '2-digit', minute: '2-digit', second: '2-digit',
  })
}
// R5：轮询数据引用变化 → 三图 setOption 更新系列（Token 折线/调用方环形/RSS spark 随 10s 轮询刷新，
// 不再仅手动刷新时更新；KPI 数字与 ticker 依赖 metrics/state，随同刷新，行为不变）。
async function pollLive() {
  const [m, s, sum] = await Promise.all([
    getMetrics().catch(() => null),
    getState().catch(() => null),
    // summary 轮询失败静默（保留旧数据），不与 metrics/state 互卡
    Promise.all([getTokensSummary(14).catch(() => null), getTokensSummary(7).catch(() => null)]),
  ])
  if (m) {
    metrics.value = m
    uptimeSecs.value = m.uptime_secs
    rssSamples.value = [...rssSamples.value, m.rss_kb].slice(-60)
    renderSpark()
  }
  if (s) state.value = s
  if (sum[0]) summary.value = sum[0]
  if (sum[1]) callerRows.value = sum[1].by_caller
  if (sum[0] || sum[1]) {
    renderToken()
    renderCaller7()
  }
  markUpdated()
}
async function refreshAll() {
  refreshing.value = true
  try {
    await Promise.all([pollSummary(), pollLive()])
  } finally {
    refreshing.value = false
  }
}
const poller = usePolling(pollLive, 10000)

function resizeAll() {
  tokenChart?.resize()
  callerChart?.resize()
  sparkChart?.resize()
}
onMounted(async () => {
  if (tokenEl.value) tokenChart = echarts.init(tokenEl.value)
  if (callerEl.value) callerChart = echarts.init(callerEl.value)
  if (sparkEl.value) sparkChart = echarts.init(sparkEl.value)
  await Promise.all([pollSummary(), pollMetrics(), pollState()])
  markUpdated()
  renderSpark()
  poller.start()
  ro = new ResizeObserver(resizeAll)
  for (const el of [tokenEl, callerEl, sparkEl]) if (el.value) ro.observe(el.value)
})
onUnmounted(() => {
  poller.stop()
  ro?.disconnect()
  tokenChart?.dispose()
  callerChart?.dispose()
  sparkChart?.dispose()
})
</script>

<template>
  <div class="dash">
    <div class="dash-head">
      <h1 class="page-title">仪表盘</h1>
      <div class="dash-meta">
        <span v-if="updatedAt" class="upd">更新于 {{ updatedAt }}</span>
        <button class="btn btn-secondary" :disabled="refreshing" @click="refreshAll">
          {{ refreshing ? '刷新中…' : '刷新' }}
        </button>
      </div>
    </div>

    <!-- §6.1 KPI 行 -->
    <div class="kpis">
      <div class="card kpi spot beam" @mousemove="onSpot($event, $el as Element)">
        <div class="scanline" aria-hidden="true"></div>
        <div class="kpi-head"><span class="eyebrow">已发送消息</span><span class="tag">MESSAGES_SENT</span></div>
        <div class="big-num"><AnimatedNumber :value="state?.messages_sent ?? 0" tone="up" /></div>
        <div class="kpi-foot">网关累计回发条数</div>
      </div>
      <div class="card kpi spot" @mousemove="onSpot($event, $el as Element)">
        <div class="scanline" aria-hidden="true"></div>
        <div class="kpi-head"><span class="eyebrow">已接收事件</span><span class="tag">EVENTS_RECEIVED</span></div>
        <div class="big-num"><AnimatedNumber :value="state?.events_received ?? 0" tone="neutral" /></div>
        <div class="kpi-foot">网关事件流入总数</div>
      </div>
      <div class="card kpi spot" @mousemove="onSpot($event, $el as Element)">
        <div class="scanline" aria-hidden="true"></div>
        <div class="kpi-head"><span class="eyebrow">会话数</span><span class="tag">SESSIONS</span></div>
        <div class="big-num"><AnimatedNumber :value="state?.sessions ?? 0" tone="neutral" /></div>
        <div class="kpi-foot">当前活跃会话</div>
      </div>
      <div class="card kpi spot" @mousemove="onSpot($event, $el as Element)">
        <div class="scanline" aria-hidden="true"></div>
        <div class="kpi-head"><span class="eyebrow">运行时长</span><span class="tag">UPTIME</span></div>
        <div class="big-num uptime-text">{{ uptimeZH }}</div>
        <div class="kpi-foot">自进程启动计时</div>
      </div>
      <div class="card kpi spot" @mousemove="onSpot($event, $el as Element)">
        <div class="scanline" aria-hidden="true"></div>
        <div class="kpi-head"><span class="eyebrow">内存</span><span class="tag">RSS_MB</span></div>
        <div class="big-num"><AnimatedNumber :value="rssMB" :decimals="1" suffix=" MB" tone="down" /></div>
        <!-- E22：RSS spark（近 10 分钟采样描线 + 端点涟漪） -->
        <div v-if="sparkPts" class="spark">
          <svg viewBox="0 0 220 40" preserveAspectRatio="none">
            <polyline :points="sparkPts" />
            <circle :cx="sparkEnd.x" :cy="sparkEnd.y" r="2.5" />
          </svg>
        </div>
        <div class="kpi-foot">workers {{ metrics?.workers ?? '--' }} · 构建 {{ metrics ? (metrics.build_mode === 'embed' ? '单文件嵌入' : '磁盘模式') : '--' }}</div>
        <div class="kpi-foot num">今日 tokens {{ todayTokens.toLocaleString('zh-CN') }}</div>
      </div>
    </div>

    <!-- E23：近 7 天调用次数 bars（逐根生长） -->
    <div v-if="bars7.length" class="card bars7-card spot" @mousemove="onSpot($event, $el as Element)">
      <div class="kpi-head"><span class="eyebrow">近 7 天调用次数</span><span class="tag">CALLS_7D</span></div>
      <div class="bars">
        <i v-for="(b, i) in bars7" :key="b.label" :class="{ hot: b.hot }" :style="{ height: b.h + 'px', '--i': i }"></i>
      </div>
      <div class="bars-labels">
        <span v-for="b in bars7" :key="b.label">{{ b.label }}</span>
      </div>
    </div>

    <div class="grid">
      <!-- §6.2 Token 近 14 天 -->
      <div class="card wide">
        <div class="card-title">Token 消耗（近 14 天）</div>
        <div ref="tokenEl" class="chart chart-lg"></div>
        <div v-if="noUsageTotal > 0" class="note">
          该期间 {{ noUsageTotal }} 次调用端点未返回用量，按次计数
        </div>
      </div>

      <!-- §6.3 调用方近 7 天环形 -->
      <div class="card">
        <div class="card-title">调用方占比（近 7 天）</div>
        <div ref="callerEl" class="chart chart-md"></div>
      </div>

      <!-- §6.4 RSS 标注小图 -->
      <div class="card">
        <div class="card-title">内存 RSS（近 10 分钟）</div>
        <div ref="sparkEl" class="chart chart-spark"></div>
        <div class="res-meta">
          <span>可用并行度: {{ metrics ? metrics.available_parallelism : '--' }}</span>
          <span>v{{ metrics ? metrics.version : '--' }}</span>
        </div>
      </div>
    </div>

  </div>
</template>

<style scoped>
.dash { min-height: 100%; display: flex; flex-direction: column; }
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.dash-head { display: flex; align-items: baseline; gap: 12px; flex-wrap: wrap; }
.dash-head .page-title { margin: 0; }
.dash-meta { display: flex; align-items: center; gap: 10px; margin-left: auto; }
.upd { font: var(--font-11) var(--font-mono); color: var(--text-3); }
.kpis { display: grid; grid-template-columns: repeat(5, 1fr); gap: 12px; margin-bottom: 12px; }
.kpi { position: relative; overflow: hidden; padding: 18px 20px; min-width: 0; }
.kpi .big-num { margin: 10px 0 6px; font: 500 46px/1.1 var(--font-mono); font-variant-numeric: tabular-nums; letter-spacing: -0.02em; }
.kpi .big-num .anim-num { font-size: 46px; }
.uptime-text { font: 500 30px/1.1 var(--font-mono); font-variant-numeric: tabular-nums; color: var(--text-1); }
.spark { margin: 6px 0 8px; }
.spark svg { display: block; width: 100%; height: 40px; }
.bars7-card { margin-bottom: 12px; }
.bars-labels { display: flex; gap: 6px; margin-top: 6px; }
.bars-labels span { flex: 1; text-align: center; font: var(--font-11) var(--font-mono); color: var(--text-3); }
.kpi-head { display: flex; justify-content: space-between; align-items: center; gap: 8px; margin-bottom: 10px; }
.kpi-head .tag { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 130px; }
.kpi-foot { font-size: var(--font-12); color: var(--text-3); margin-top: 8px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.uptime {
  font: 600 24px var(--font-mono);
  font-variant-numeric: tabular-nums;
  color: var(--text-1);
  white-space: nowrap;
}
.grid { display: grid; grid-template-columns: repeat(2, 1fr); gap: 12px; flex: 1; min-height: 0; }
.card.wide { grid-column: 1 / -1; min-width: 0; }
.card { min-width: 0; }
.card-title { font-size: var(--font-13); font-weight: 600; color: var(--text-2); margin-bottom: 8px; }
.chart { width: 100%; min-width: 0; }
.chart-lg { height: 260px; }
.chart-md { height: 240px; }
.chart-spark { height: 84px; margin: 4px 0; }
.note { font-size: var(--font-12); color: var(--warn); margin-top: 6px; }
.res-meta { display: flex; flex-wrap: wrap; gap: 12px; font-size: var(--font-12); color: var(--text-2); }
.ticker-pos { margin: 12px -24px -20px; }
@media (max-width: 980px) {
  .kpis { grid-template-columns: repeat(2, 1fr); }
  .grid { grid-template-columns: 1fr; }
}
</style>
