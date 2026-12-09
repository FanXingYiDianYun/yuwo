<script setup lang="ts">
// UI-3e D4：人格页三标签（档案 / 向导 / 心情）。旧独立路径 /persona/wizard、/persona/mood
// 由 router 重定向带 ?tab= 进入；tab 直访 + 刷新保持（route.query 为单一数据源）。
// 切换 tab 时才加载对应标签的数据（向导/心情标签各自 onMounted 首挂加载，v-if 保证不需要的标签不请求）。
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { FileText, MoonStar, Sparkles } from 'lucide-vue-next'
import { getPersona, putPersona } from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'
import PersonaWizardView from './PersonaWizardView.vue'

const route = useRoute()
const router = useRouter()

// ---------- D4 三标签（tab = route.query.tab，缺省 profile） ----------
type Tab = 'profile' | 'wizard' | 'mood'
const TABS: Array<{ key: Tab; label: string; icon: typeof Sparkles }> = [
  { key: 'profile', label: '档案', icon: FileText },
  { key: 'wizard', label: '向导', icon: Sparkles },
  { key: 'mood', label: '心情', icon: MoonStar },
]
function tabFromQuery(): Tab {
  const t = route.query.tab
  const v = Array.isArray(t) ? t[0] : t
  return v === 'wizard' || v === 'mood' ? v : 'profile'
}
const tab = ref<Tab>(tabFromQuery())
watch(() => route.query.tab, () => { tab.value = tabFromQuery() })
function setTab(t: Tab) {
  if (t === tab.value) return
  router.replace({ query: { ...route.query, tab: t === 'profile' ? undefined : t } })
}

const content = ref('')
const original = ref('')
const loading = ref(true)
const saving = ref(false)

const charCountText = computed(() => `${[...content.value].length} 字符`)
const dirty = computed(() => content.value !== original.value)

async function load() {
  loading.value = true
  try {
    const r = await getPersona()
    content.value = r.content
    original.value = r.content
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

async function save() {
  saving.value = true
  try {
    await putPersona(content.value)
    original.value = content.value
    toast('已保存')
  } catch { /* toast 已提示 */ } finally {
    saving.value = false
  }
}

// ---------- 心情 tab（自 MoodView 迁入：滑条+标签+历史，不含做梦） ----------
import * as echarts from 'echarts/core'
import { LineChart } from 'echarts/charts'
import { GridComponent, TooltipComponent, LegendComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import { getMood, getMoodHistory, putMood, resetMood, type MoodHistoryPoint, type MoodState } from '../api'
import UiSlider from '../components/UiSlider.vue'
import { usePolling } from '../composables/usePolling'

echarts.use([LineChart, GridComponent, TooltipComponent, LegendComponent, CanvasRenderer])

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

const mood = ref<MoodState | null>(null)
const vInput = ref('')
const eInput = ref('')
const vNum = computed(() => parseFloat(vInput.value))
const eNum = computed(() => parseFloat(eInput.value))
const moodDirty = computed(() => {
  if (!mood.value) return false
  const v = parseFloat(vInput.value)
  const e = parseFloat(eInput.value)
  return Number.isNaN(v) || Number.isNaN(e)
    || Math.abs(v - mood.value.valence) > 1e-9
    || Math.abs(e - mood.value.energy) > 1e-9
})
const clampV = (x: number) => Math.max(-1, Math.min(1, x))
const clampE = (x: number) => Math.max(0, Math.min(1, x))
const vSlider = computed(() => {
  const x = vInput.value !== '' && !Number.isNaN(vNum.value) ? clampV(vNum.value) : (mood.value?.valence ?? 0)
  return Math.round(x * 50 + 50)
})
const eSlider = computed(() => {
  const x = eInput.value !== '' && !Number.isNaN(eNum.value) ? clampE(eNum.value) : (mood.value?.energy ?? 0)
  return Math.round(x * 100)
})
function onVSlider(v: number) { vInput.value = ((v - 50) / 50).toFixed(2) }
function onESlider(v: number) { eInput.value = (v / 100).toFixed(2) }

const hist = shallowRef<MoodHistoryPoint[]>([])
const histEl = ref<HTMLElement | null>(null)
let histChart: echarts.ECharts | null = null
let histRo: ResizeObserver | null = null
const SOURCE_ZH: Record<string, string> = { extract: '对话提取', manual: '手动', reset: '重置' }

async function loadMood() {
  try {
    mood.value = await getMood()
    vInput.value = String(mood.value.valence)
    eInput.value = String(mood.value.energy)
  } catch { /* toast 已提示 */ }
}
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
async function saveMood() {
  try {
    mood.value = await putMood(vNum.value, eNum.value)
    vInput.value = String(mood.value.valence)
    eInput.value = String(mood.value.energy)
    await loadHistory()
    toast('已保存')
  } catch { /* toast 已提示 */ }
}
async function resetMoodAndLoad() {
  try {
    mood.value = await resetMood()
    vInput.value = String(mood.value.valence)
    eInput.value = String(mood.value.energy)
    await loadHistory()
    toast('已重置')
  } catch { /* toast 已提示 */ }
}
async function pollMood() {
  try {
    mood.value = await getMood()
    if (!moodDirty.value) {
      vInput.value = String(mood.value.valence)
      eInput.value = String(mood.value.energy)
    }
    await loadHistory()
  } catch { /* 保留旧数据 */ }
}
const moodPoller = usePolling(pollMood, 15000)

onMounted(async () => {
  await load() // 档案标签数据
  // 心情相关（无论当前 tab，轮询常驻轻量；历史图表容器仅心情 tab 存在时挂载）
  await loadMood()
  moodPoller.start()
})
watch(tab, async (t) => {
  // 向导「写入人格」后切回档案重载，保证可见最新卡
  if (t === 'profile') {
    await load()
  }
  if (t === 'mood') {
    // 心情图表容器渲染后初始化
    await nextTick()
    if (histEl.value && !histChart) {
      histChart = echarts.init(histEl.value)
      histRo = new ResizeObserver(() => histChart?.resize())
      histRo.observe(histEl.value)
      loadHistory()
    } else {
      renderHistory()
    }
  }
}, { immediate: true })
onBeforeUnmount(() => {
  moodPoller.stop()
  histRo?.disconnect()
  histChart?.dispose()
  histChart = null
})
</script>

<template>
  <div class="persona-view">
    <div class="head">
      <div class="eyebrow">PERSONA</div>
      <h1 class="page-title">人格</h1>
      <div class="tabs">
        <button
          v-for="t in TABS"
          :key="t.key"
          class="tab"
          :class="{ on: tab === t.key }"
          @click="setTab(t.key)"
        >
          <component :is="t.icon" :size="14" /> {{ t.label }}
        </button>
      </div>
    </div>

    <!-- 标签1：档案（原人格页内容，v-show 保持编辑不丢） -->
    <div v-show="tab === 'profile'" class="panel">
      <div class="card reveal d1">
        <div class="card-title">人格卡</div>
        <div class="hint">人格卡全文将作为系统提示词注入每次对话，保存后对新消息立即生效。</div>
        <FormField label="人格卡内容">
          <textarea v-model="content" class="input persona-input" :disabled="loading" />
        </FormField>
        <div class="footer">
          <span class="count">{{ charCountText }}</span>
          <button class="btn btn-primary" :disabled="!dirty || saving" @click="save">保存</button>
        </div>
      </div>
    </div>

    <!-- 标签2：向导（PersonaWizardView 内嵌，v-if 懒挂载/卸载） -->
    <div v-if="tab === 'wizard'" class="panel"><PersonaWizardView /></div>

    <!-- 标签3：心情（滑条+标签+历史，自 MoodView 迁入） -->
    <div v-show="tab === 'mood'" class="panel">
      <section class="card reveal d1">
        <div class="card-title-row">
          <div class="card-title">当前心情</div>
          <span class="chip chip-info">{{ mood?.descriptor ?? '--' }}</span>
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
          <button class="btn btn-primary" :disabled="!moodDirty" @click="saveMood">保存</button>
          <button class="btn btn-secondary" @click="resetMoodAndLoad">重置</button>
          <span class="hint">心情由每轮对话温和更新（目标拉扯+非对称衰减：负面缠绵、正面快退）；标签滞回防抖；手动修改立即生效。</span>
        </div>
      </section>
      <section class="card reveal">
        <div class="card-title-row">
          <div class="card-title">心情历史（最近 {{ hist.length }} 点）</div>
          <button class="btn btn-link" @click="loadHistory">刷新历史</button>
        </div>
        <div ref="histEl" class="hist-chart">
          <div v-if="!hist.length" class="hint hist-empty">暂无历史——对话提取/手动保存/重置后自动记录。</div>
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.persona-view { display: flex; flex-direction: column; gap: 12px; }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 0; }
.head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
/* D4 标签条（同 MemoryView.tab 样式） */
.tabs { display: flex; gap: 8px; flex-wrap: wrap; margin-left: auto; }
.tab {
  display: inline-flex; align-items: center; gap: 6px;
  height: 32px; padding: 0 14px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line);
  background: var(--bg-glass);
  color: var(--text-2);
  font-size: var(--font-13);
  cursor: pointer;
  transition: background var(--dur) var(--ez), color var(--dur) var(--ez), border-color var(--dur) var(--ez), box-shadow var(--dur) var(--ez);
}
.tab:hover { border-color: var(--line2); color: var(--text-1); box-shadow: 0 6px 24px -8px var(--acc-soft); }
.tab.on { background: var(--acc-soft); color: var(--acc); border-color: rgba(45, 212, 191, 0.4); }
.panel { display: flex; flex-direction: column; gap: 12px; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; }
.persona-input {
  min-height: 320px;
  height: auto;
  font-size: 14px;
  padding: 10px;
  resize: vertical;
}
.footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 12px;
}
.count { font-size: var(--font-12); color: var(--text-2); }
/* 心情 tab（迁自 MoodView） */
.card-title-row { display: flex; align-items: center; gap: 12px; margin-bottom: 10px; }
.card-title { font-size: var(--font-14); font-weight: 600; color: var(--text-1); }
.card-title-row .btn-link { margin-left: auto; }
.mood-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; margin-bottom: 12px; }
.mood-field { display: flex; flex-direction: column; gap: 8px; }
.mood-head { display: flex; justify-content: space-between; font-size: var(--font-13); color: var(--text-2); }
.mood-head b { font-size: 18px; color: var(--acc); }
.mood-actions { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.hist-chart { height: 150px; width: 100%; position: relative; }
.hist-empty { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; }
.num { font-family: var(--font-mono); font-variant-numeric: tabular-nums; }
@media (max-width: 980px) { .mood-grid { grid-template-columns: 1fr; } }
</style>
