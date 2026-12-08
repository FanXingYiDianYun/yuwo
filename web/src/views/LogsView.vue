<script setup lang="ts">
// UI-3c A15 / UI-3d R8：日志页——取神不取形（Ubuntu bash 的配色节奏/mono 韵律/舒适对比，
// 而非红绿灯与假提示符）：
// 容器 = 站内 .card 玻璃卡；工具栏站内风格（日期 UiSelect + 跟随开关 + 下载 + 路径设置，sticky）；
// 日志行 = 时间列（固定 64px text-3）+ 级别标签（固定 44px，INFO #7FD1E8 / WARN #FFD75F /
// ERROR #FF6E6E / DEBUG text-3）+ 消息（text-1 mono 12.5/1.65）；行 hover 微亮 rgba(45,212,191,.05)；
// 「回到底部」浮动按钮（滚离最新位时出现）；跟随激活态以提示符绿 #50FA7B 点缀（唯一 Ubuntu 直引）。
// A15「跟随」开关：开且处于日志底（视口顶，最新行处）时每 3s 增量拉取 + 更新于 + 手动刷新。
// 既有功能全保留：日期选择/上翻分页（500 行）/下载/路径设置/需重启标记。
import '@fontsource/jetbrains-mono/400.css'
import { onMounted, ref } from 'vue'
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

// 跟随增量拉取：仅当视口处于日志底（scrollTop<=4，最新行可见）时刷新，避免打断上翻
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

// ---------- 行解析：时间 / 级别 / 消息 ----------
// R8 级别色：INFO #7FD1E8 / WARN #FFD75F / ERROR #FF6E6E / DEBUG·TRACE text-3
const LEVEL_CLASS: Record<string, string> = { INFO: 'lv-info', WARN: 'lv-warn', ERROR: 'lv-error', DEBUG: 'lv-dim', TRACE: 'lv-dim' }
function lineParts(row: string): { ts: string; level: string; msg: string } {
  const i = row.indexOf(' ')
  const ts = row.slice(0, i > 0 ? i : 0)
  let rest = (i > 0 ? row.slice(i + 1) : row).replace(/^\s+/, '')
  let level = ''
  const m = /^(INFO|WARN|ERROR|DEBUG|TRACE)\b/.exec(rest)
  if (m) {
    level = m[1]
    rest = rest.slice(m[0].length).replace(/^\s+/, '')
  }
  return { ts, level, msg: rest }
}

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
      // 向上追加（旧行在前展示序不变：rows 新->旧，前插更早段）
      result.value = { ...r, rows: [...(result.value?.rows ?? []), ...r.rows] }
    }
    markUpdated()
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

// R8：「回到底部」浮动按钮（滚离底部时出现；行序新→旧，底部 = 当前已加载段的最旧行/上翻触发位）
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

    <!-- R8：站内玻璃卡容器（无红绿灯/无假提示符/无紫底） -->
    <div class="card log-card">
      <!-- 工具栏：站内风格（sticky） -->
      <div class="toolbar">
        <UiSelect v-model="date" class="tab" :items="dates.map((d) => ({ label: d, value: d }))" @change="load(true)" />
        <button class="btn btn-secondary" :disabled="!date || loading" @click="load(true)">跳到最新</button>
        <button class="btn btn-secondary" :disabled="!date" @click="download">下载</button>
        <span class="count">{{ result ? `${totalLines} 行` : '' }}</span>
        <span v-if="needsRestart" class="restart-tag">需重启生效</span>
        <div class="dirbox">
          <input v-model="dirInput" class="input dir-input" placeholder="日志保存路径（留空=默认）" maxlength="512" />
          <button class="btn btn-secondary" @click="saveDir">保存路径</button>
        </div>
      </div>

      <!-- 正文：时间列 64px + 级别 44px + 消息 mono -->
      <div class="log-wrap">
        <div ref="bodyEl" class="body" @scroll="onScroll">
          <div v-if="loading && offset === 0" class="hint">加载中…</div>
          <div v-else-if="!result || !result.rows.length" class="hint">（无日志行）</div>
          <div v-for="(row, i) in result?.rows ?? []" :key="offset + i" class="line">
            <span class="ts">{{ lineParts(row).ts }}</span>
            <span class="lv" :class="LEVEL_CLASS[lineParts(row).level] ?? 'lv-dim'">{{ lineParts(row).level }}</span>
            <span class="msg">{{ lineParts(row).msg }}</span>
          </div>
          <div v-if="result && offset + PAGE < totalLines" class="more">继续上翻加载更早日志</div>
        </div>
        <!-- R8：「回到底部」浮动按钮（滚离底部时出现） -->
        <button v-if="showBackBottom" class="back-bottom" @click="backToBottom">回到底部</button>
      </div>

      <!-- R8：跟随激活态——提示符绿点缀（唯一 Ubuntu 直引） -->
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

/* R8：站内玻璃卡容器（零紫底/零红绿灯） */
.log-card {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 工具栏：站内风格（sticky 于卡顶） */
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

/* 正文区（浮动按钮定位锚点） */
.log-wrap { flex: 1; min-height: 0; position: relative; }
.body {
  position: absolute;
  inset: 0;
  overflow-y: auto;
  padding: 8px 14px;
  font-family: 'JetBrains Mono', Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.65;
  scrollbar-color: var(--line2) transparent;
}
/* 日志行：hover 微亮 rgba(45,212,191,.05) */
.line {
  display: flex;
  gap: 8px;
  white-space: pre-wrap;
  word-break: break-all;
  padding: 1px 6px;
  margin: 0 -6px;
  border-radius: 4px;
}
.line:hover { background: rgba(45, 212, 191, 0.05); }
/* 时间列：固定 64px text-3 */
.ts {
  flex: none;
  width: 64px;
  color: var(--text-3);
  font-variant-numeric: tabular-nums;
  white-space: pre;
}
/* 级别标签：固定 44px；INFO #7FD1E8 / WARN #FFD75F / ERROR #FF6E6E / DEBUG·TRACE text-3 */
.lv { flex: none; width: 44px; font-weight: 600; }
.lv-info { color: #7FD1E8; }
.lv-warn { color: #FFD75F; }
.lv-error { color: #FF6E6E; }
.lv-dim { color: var(--text-3); }
/* 消息：text-1 */
.msg { color: var(--text-1); }
.hint, .more { color: var(--text-3); padding: 4px 6px; }

/* R8「回到底部」浮动按钮（滚离底部时出现，卡内右下角） */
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

/* R8 跟随激活态：提示符绿 #50FA7B 点缀（唯一 Ubuntu 直引） */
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
