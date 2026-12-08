<script setup lang="ts">
// UI-3e L1：日志控制台结构性重做。
// 根因登记（任务书 1.1）：上轮时间列 64px 按 HH:MM:SS 设计，实际行含完整日期（19 字符）溢出至级别列下方。
// 本轮：正则解析分列（date/time/level/target/msg）→ grid 四列（64px | 44px pill | minmax(90,200) | 消息）；
// 过滤条（级别 chips 带计数 + 仅异常开关 + 搜索 200ms 防抖）；相邻行时间差 ≥5min 插细分隔线；
// 日期不再逐行显示（工具栏计数「2026-12-08 · N 行」）。
// 既有功能全保留：日期选择 / 上翻分页（500）/ 下载 / 路径设置 / 需重启 / 跟随 3s / 回到底部。
import '@fontsource/jetbrains-mono/400.css'
import { computed, onMounted, ref, watch } from 'vue'
import { getLogDates, getLogs, downloadLogUrl, getLogDir, putLogDir, type LogsResult } from '../api'
import { toast } from '../components/toast'
import UiSelect from '../components/UiSelect.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import { usePolling } from '../composables/usePolling'

const dates = ref<string[]>([])
const date = ref('')
const result = ref<LogsResult | null>(null)
const totalLines = ref(0)
const loading = ref(false)
// offset = 从最新行向前的偏移（终端式上翻）；rows 新->旧
const offset = ref(0)
const PAGE = 500

const dirInput = ref('')
const currentDir = ref('')
const needsRestart = ref(false)

// ---------- A15 跟随 + 更新于 ----------
const follow = ref(false)
const updatedAt = ref('')
const refreshing = ref(false)
const bodyEl = ref<HTMLElement | null>(null)

function markUpdated() {
  updatedAt.value = new Date().toLocaleTimeString('zh-CN', { hour12: false, hour: '2-digit', minute: '2-digit', second: '2-digit' })
}

// 跟随增量拉取：仅当视口处于日志底（scrollTop<=4，最新行处）时刷新，避免打断上翻
async function followTick() {
  if (!follow.value || !date.value) return
  const el = bodyEl.value
  if (el && el.scrollTop > 4) return
  try {
    const r = await getLogs(date.value, 0, PAGE)
    totalLines.value = r.total_lines
    result.value = r
    offset.value = 0
    markUpdated()
  } catch { /* toast 已提示 */ }
}
const followPoller = usePolling(followTick, 3000, { immediate: false, enabled: follow })

// ---------- L1.2 行解析 ----------
// 正则（任务书 1.2 基式 + 实测补充）：^(date)[ T](time)(?:.ms)?(Z|±hhmm)?\s+(LEVEL)\s+(rest)$；rest 首个 ": " 切 target/msg。
// 实测偏差（规则10 取证）：本服务 tracing 输出时间戳带 Z 后缀（2026-12-08T15:22:26.265811Z），任务书字面正则无 Z → 全部行不匹配；
// 故在可选毫秒后追加可选时区组，不影响其余切分口径。
// 不匹配 → level '—'（dim），msg = 整行。
const LINE_RE = /^(\d{4}-\d{2}-\d{2})[ T](\d{2}:\d{2}:\d{2})(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})?\s+(TRACE|DEBUG|INFO|WARN|ERROR)\s+(.*)$/
interface LogLine {
  raw: string
  matched: boolean
  time: string // HH:MM:SS（未匹配行 ''）
  fullTs: string // title 完整时间戳（含日期与毫秒；未匹配行 = raw）
  level: string // TRACE|DEBUG|INFO|WARN|ERROR 或 '—'
  target: string // 模块路径（去 yuwo(_server):: 前缀；无则 ''）
  msg: string
  secs: number // 当日秒（分隔线差值计算；未匹配 NaN）
}
function parseLine(row: string): LogLine {
  const m = LINE_RE.exec(row)
  if (!m) return { raw: row, matched: false, time: '', fullTs: row, level: '—', target: '', msg: row, secs: NaN }
  const [, , time, level, rest] = m
  // rest 首个 ": " 切 target/msg；crate 前缀实际为 yuwo_server::（任务书示例 yuwo::），两式都剥。
  let target = ''
  let msg = rest
  const i = rest.indexOf(': ')
  if (i > 0) {
    target = rest.slice(0, i).replace(/^yuwo(_server)?::/, '')
    msg = rest.slice(i + 2)
  }
  const [h, mi, s] = time.split(':').map(Number)
  return { raw: row, matched: true, time, fullTs: `${m[1]}T${time}Z`, level, target, msg, secs: h * 3600 + mi * 60 + s }
}
// 解析缓存（rows 变更才重算；上翻前插会增长数组）
const parsed = computed<LogLine[]>(() => (result.value?.rows ?? []).map(parseLine))

// L1.3 级别 pill 配色：文字色沿用 R8，加同色 12% 底（样式在 .lv-* 类）
const LEVEL_CLASS: Record<string, string> = { INFO: 'lv-info', WARN: 'lv-warn', ERROR: 'lv-error', DEBUG: 'lv-dim', TRACE: 'lv-dim', '—': 'lv-dim' }

// ---------- L1.4 过滤 ----------
const chips = ['全部', 'INFO', 'WARN', 'ERROR'] as const
const levelFilter = ref<(typeof chips)[number]>('全部')
const onlyAbnormal = ref(false)
const searchRaw = ref('')
const search = ref('') // 200ms 防抖后的生效值
let searchTimer: ReturnType<typeof setTimeout> | null = null
watch(searchRaw, (v) => {
  if (searchTimer) clearTimeout(searchTimer)
  searchTimer = setTimeout(() => { search.value = v.trim().toLowerCase() }, 200)
})

const levelCounts = computed(() => {
  const c: Record<string, number> = { 全部: parsed.value.length, INFO: 0, WARN: 0, ERROR: 0 }
  for (const p of parsed.value) if (c[p.level] !== undefined) c[p.level]++
  return c
})

const filtered = computed(() => {
  const q = search.value
  return parsed.value.filter((p) => {
    if (levelFilter.value !== '全部' && p.level !== levelFilter.value) return false
    if (onlyAbnormal.value && p.level !== 'WARN' && p.level !== 'ERROR') return false
    if (q && !p.target.toLowerCase().includes(q) && !p.msg.toLowerCase().includes(q)) return false
    return true
  })
})

// ---------- L1.5 节奏分隔（相邻行时间差 ≥300s 处插线；线标紧随其后（较旧）行的 HH:MM）----------
interface Row { line?: LogLine; divider?: string }
const display = computed<Row[]>(() => {
  const rows: Row[] = []
  const list = filtered.value
  for (let i = 0; i < list.length; i++) {
    const cur = list[i]
    const next = list[i + 1]
    rows.push({ line: cur })
    if (next && Number.isFinite(cur.secs) && Number.isFinite(next.secs) && cur.secs - next.secs >= 300) {
      rows.push({ divider: next.time.slice(0, 5) })
    }
  }
  return rows
})

// ---------- 既有：加载 / 上翻 / 回到底部 ----------
async function loadDates() {
  try {
    dates.value = (await getLogDates()).dates
    if (dates.value.length && !date.value) date.value = dates.value[0]
  } catch { /* toast 已提示 */ }
}

async function load(reset: boolean) {
  if (!date.value) return
  if (reset) offset.value = 0
  loading.value = true
  try {
    const r = await getLogs(date.value, offset.value, PAGE)
    totalLines.value = r.total_lines
    if (reset) {
      result.value = r
    } else {
      // 向上追加（rows 新->旧，前插更早段）
      result.value = { ...r, rows: [...(result.value?.rows ?? []), ...r.rows] }
    }
    markUpdated()
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

const showBackBottom = ref(false)
let scrollTimer: ReturnType<typeof setTimeout> | null = null
function onScroll(e: Event) {
  const el = e.target as HTMLElement
  showBackBottom.value = el.scrollTop + el.clientHeight < el.scrollHeight - 8
  // scroll 顶部触发上翻（防抖 300ms）
  if (el.scrollTop <= 4 && !loading.value && offset.value < totalLines.value) {
    if (scrollTimer) clearTimeout(scrollTimer)
    scrollTimer = setTimeout(() => {
      offset.value += PAGE
      load(false)
    }, 300)
  }
}
function backToBottom() {
  bodyEl.value?.scrollTo({ top: bodyEl.value.scrollHeight, behavior: 'smooth' })
}

async function loadDir() {
  try {
    const v = await getLogDir()
    currentDir.value = v.dir
    needsRestart.value = v.needs_restart
    if (!dirInput.value) dirInput.value = v.dir
  } catch { /* toast 已提示 */ }
}

async function saveDir() {
  try {
    const r = await putLogDir(dirInput.value.trim())
    await loadDir()
    if (r.needs_restart) toast('保存路径已更新，需重启生效', true)
    else toast('已清除，重启后回默认目录', true)
  } catch { /* toast 已提示 */ }
}

function download() {
  if (!date.value) return
  window.open(downloadLogUrl(date.value), '_blank')
}

async function refreshNow() {
  refreshing.value = true
  try {
    await load(true)
  } finally {
    refreshing.value = false
  }
}

onMounted(async () => {
  followPoller.start() // 常驻定时器；tick 内 enabled=follow 关闭时跳过
  await loadDates()
  if (date.value) await load(true)
  await loadDir()
})
</script>

<template>
  <div class="page">
    <div class="head">
      <div class="eyebrow">LOGS</div>
      <h1 class="page-title">日志</h1>
      <div class="live">
        <span v-if="updatedAt" class="upd">更新于 {{ updatedAt }}</span>
        <button class="btn" :disabled="refreshing || !date" @click="refreshNow">
          {{ refreshing ? '刷新中…' : '刷新' }}
        </button>
        <label class="follow-label">
          <span>跟随最新</span>
          <ToggleSwitch v-model="follow" />
        </label>
      </div>
    </div>

    <div class="card log-card">
      <!-- 工具栏（sticky）：日期 / 计数（L1.3 带日期）/ 下载 / 路径 -->
      <div class="toolbar">
        <UiSelect v-model="date" class="tab" :items="dates.map((d) => ({ label: d, value: d }))" @change="load(true)" />
        <span class="count">{{ date }} · {{ totalLines }} 行</span>
        <button class="btn btn-secondary" :disabled="!date || loading" @click="load(true)">跳到最新</button>
        <button class="btn btn-secondary" :disabled="!date" @click="download">下载</button>
        <span v-if="needsRestart" class="restart-tag">需重启生效</span>
        <div class="dirbox">
          <input v-model="dirInput" class="input dir-input" placeholder="日志保存路径（留空=默认）" maxlength="512" />
          <button class="btn btn-secondary" @click="saveDir">保存路径</button>
        </div>
      </div>

      <!-- L1.4 过滤条 -->
      <div class="filterbar">
        <button
          v-for="c in chips"
          :key="c"
          class="fchip"
          :class="{ on: levelFilter === c }"
          @click="levelFilter = c"
        >{{ c }}<b class="fc num">{{ levelCounts[c] }}</b></button>
        <label class="fonly">
          <span>仅异常</span>
          <ToggleSwitch v-model="onlyAbnormal" />
        </label>
        <input v-model="searchRaw" class="input fsearch" placeholder="搜索 target / 消息…" />
      </div>

      <!-- 正文：grid 四列 -->
      <div class="log-wrap">
        <div ref="bodyEl" class="body" @scroll="onScroll">
          <div v-if="loading && offset === 0" class="hint">加载中…</div>
          <div v-else-if="!result || !result.rows.length" class="hint">（无日志行）</div>
          <template v-else>
            <template v-for="(row, i) in display" :key="i">
              <div v-if="row.divider" class="divider">
                <span class="dv-line" aria-hidden="true"></span>
                <span class="dv-ts num">{{ row.divider }}</span>
                <span class="dv-line" aria-hidden="true"></span>
              </div>
              <div v-else class="line" :class="'lvline-' + (row.line?.level.toLowerCase() ?? 'dim')">
                <span class="ts num" :title="row.line?.fullTs">{{ row.line?.time || '—' }}</span>
                <span class="lv" :class="LEVEL_CLASS[row.line?.level ?? '—'] ?? 'lv-dim'" :title="row.line?.level">{{ row.line?.level }}</span>
                <span class="tg" :title="row.line?.target">{{ row.line?.target }}</span>
                <span class="msg">{{ row.line?.msg }}</span>
              </div>
            </template>
            <div v-if="!display.length" class="hint">没有匹配的行</div>
          </template>
          <div v-if="result && offset + PAGE < totalLines" class="more">继续上翻加载更早日志</div>
        </div>
        <button v-if="showBackBottom" class="back-bottom" @click="backToBottom">回到底部</button>
      </div>

      <div class="follow-foot" :class="{ on: follow }">
        <span class="fdot" aria-hidden="true"></span>
        <span>跟随最新{{ follow ? ' 开' : ' 关' }} · 每 3s 增量拉取（仅停在新位时刷新）</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page { height: 100%; display: flex; flex-direction: column; }
.head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; margin-bottom: 10px; }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; }
.live { margin-left: auto; display: flex; align-items: center; gap: 10px; }
.upd { font: var(--font-11) var(--font-mono); color: var(--text-3); }

.log-card { flex: 1; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }

.toolbar {
  position: sticky;
  top: 0;
  z-index: 1;
  flex: none;
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  padding: 10px 14px;
  border-bottom: 1px solid var(--line);
  background: var(--bg-glass);
  backdrop-filter: blur(10px);
}
.tab { width: 200px; }
.tab .ui-select { width: 100%; }
.count { font: var(--font-11) var(--font-mono); color: var(--text-3); }
.restart-tag { font: var(--font-11) var(--font-mono); color: var(--warn); }
.dirbox { display: flex; gap: 6px; margin-left: auto; align-items: center; }
.dir-input { width: 240px; }

/* L1.4 过滤条 */
.filterbar {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  padding: 8px 14px;
  border-bottom: 1px solid var(--line);
}
.fchip {
  height: 26px;
  padding: 0 10px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line2);
  background: transparent;
  color: var(--text-2);
  font: var(--font-12) var(--font-mono);
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  transition: border-color var(--dur-fast) var(--ez), color var(--dur-fast) var(--ez);
}
.fchip .fc { font-weight: 600; color: var(--text-3); }
.fchip:hover { border-color: var(--acc); }
.fchip.on { border-color: var(--acc); color: var(--text-1); background: var(--acc-soft); }
.fchip.on .fc { color: var(--acc); }
.fonly { display: inline-flex; align-items: center; gap: 8px; font-size: var(--font-12); color: var(--text-2); margin-left: 4px; }
.fsearch { width: 220px; margin-left: auto; }

/* 正文区 */
.log-wrap { flex: 1; min-height: 0; position: relative; }
.body {
  position: absolute;
  inset: 0;
  overflow-y: auto;
  padding: 8px 14px;
  font-family: 'JetBrains Mono', Consolas, monospace;
  scrollbar-color: var(--line2) transparent;
}
/* L1.3 grid 四列：64 | 44 | minmax(90,200) | 1fr；gap 10；行 padding 3px 8px；行高 1.6 */
.line {
  display: grid;
  grid-template-columns: 64px 44px minmax(90px, 200px) 1fr;
  gap: 10px;
  align-items: start;
  padding: 3px 8px;
  margin: 0 -8px;
  border-radius: 4px;
  line-height: 1.6;
  font-size: 12.5px;
}
.line:hover { background: rgba(45, 212, 191, 0.05); }
/* 时间列：仅 HH:MM:SS（完整时间戳 title） */
.ts { white-space: pre; color: var(--text-3); overflow: hidden; text-overflow: ellipsis; }
/* 级别 pill：44px 列内居中，文字色 + 同色 12% 底，radius 4 */
.lv {
  justify-self: center;
  text-align: center;
  padding: 1px 0;
  border-radius: 4px;
  font-weight: 600;
  font-size: var(--font-11);
  width: 44px;
}
.lv-info { color: #7FD1E8; background: rgba(127, 209, 232, 0.12); }
.lv-warn { color: #FFD75F; background: rgba(255, 215, 95, 0.12); }
.lv-error { color: #FF6E6E; background: rgba(255, 110, 110, 0.12); }
.lv-dim { color: var(--text-3); background: rgba(148, 163, 184, 0.12); }
/* target 列：去 crate 前缀、text-3、ellipsis、title 全路径 */
.tg { color: var(--text-3); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: var(--font-12); }
/* 消息列：text-1、pre-wrap、悬挂缩进（首行缩回 14px，续行对齐） */
.msg { color: var(--text-1); white-space: pre-wrap; word-break: break-word; text-indent: -14px; padding-left: 14px; }
.hint, .more { color: var(--text-3); padding: 4px 6px; }

/* L1.5 节奏分隔线（dim） */
.divider { display: flex; align-items: center; gap: 10px; padding: 2px 8px; margin: 2px -8px; }
.dv-line { flex: 1; height: 1px; background: var(--line); }
.dv-ts { color: var(--text-3); font-size: var(--font-11); }

.back-bottom {
  position: absolute;
  right: 14px;
  bottom: 14px;
  z-index: 2;
  height: 34px;
  padding: 0 14px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line2);
  background: var(--bg-glass);
  backdrop-filter: blur(8px);
  color: var(--text-1);
  font: var(--font-12) var(--font-mono);
  cursor: pointer;
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.35);
  transition: border-color var(--dur-fast) var(--ez);
}
.back-bottom:hover { border-color: var(--acc); }

.follow-foot {
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 14px;
  border-top: 1px solid var(--line);
  font: var(--font-11) var(--font-mono);
  color: var(--text-3);
}
.fdot { width: 8px; height: 8px; border-radius: 50%; background: var(--line2); }
.follow-foot.on { color: var(--text-2); }
.follow-foot.on .fdot { background: #50FA7B; box-shadow: 0 0 8px rgba(80, 250, 123, 0.6); }
</style>
