<script setup lang="ts">
// UI-3c A15+A19：日志页——Ubuntu 终端观感（窗口 chrome 标题栏 36px 三圆 + ztk@yuwo 标题；
// 正文 bg #300A24 文本 #EEEEEE mono 12.5/1.55；行 = 提示符列 ztk@yuwo:~$（绿 #50FA7B 弱化定宽）
// + 时间 #A0A0A0 + 级别色（INFO #8BE9FD / WARN #FFD75F / ERROR #FF6B6B）+ 消息；
// 底部装饰行 ztk@yuwo:~$ + 闪烁光标；工具栏终端标签页风；滚动条 6px 紫 #6A2C6E）。
// A15「跟随」开关：开且处于日志底（视口顶，最新行处）时每 3s 增量拉取 + 更新于 + 手动刷新。
// 既有功能全保留：日期选择（UiSelect）/上翻分页（500 行）/下载/路径设置/需重启标记。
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
const LEVEL_CLASS: Record<string, string> = { INFO: 'lv-info', WARN: 'lv-warn', ERROR: 'lv-error' }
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

let scrollTimer: ReturnType<typeof setTimeout> | null = null
function onScroll(e: Event) {
  const el = e.target as HTMLElement
  // scroll 顶部触发上翻（防抖 300ms）
  if (el.scrollTop <= 4 && !loading.value && offset.value < totalLines.value) {
    if (scrollTimer) clearTimeout(scrollTimer)
    scrollTimer = setTimeout(() => {
      offset.value += PAGE
      load(false)
    }, 300)
  }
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

    <div class="term">
      <!-- A19 窗口 chrome 标题栏（36px 三圆 + ztk@yuwo 标题） -->
      <div class="titlebar">
        <span class="dot dot-r"></span>
        <span class="dot dot-y"></span>
        <span class="dot dot-g"></span>
        <span class="tb-title">ztk@yuwo: ~/yuwo/logs</span>
      </div>

      <!-- 工具栏（终端标签页风） -->
      <div class="toolbar">
        <div class="tab" :class="{ on: true }">
          <UiSelect v-model="date" :items="dates.map((d) => ({ label: d, value: d }))" @change="load(true)" />
        </div>
        <button class="tab-btn" :disabled="!date || loading" @click="load(true)">跳到最新</button>
        <button class="tab-btn" :disabled="!date" @click="download">下载</button>
        <span class="count">{{ result ? `${totalLines} 行` : '' }}</span>
        <span v-if="needsRestart" class="restart-tag">需重启生效</span>
        <div class="dirbox">
          <input v-model="dirInput" class="dir-input" placeholder="日志保存路径（留空=默认）" maxlength="512" />
          <button class="tab-btn" @click="saveDir">保存路径</button>
        </div>
      </div>

      <!-- 正文：提示符列 + 时间 + 级别色 + 消息 -->
      <div ref="bodyEl" class="body" @scroll="onScroll">
        <div v-if="loading && offset === 0" class="hint">加载中…</div>
        <div v-else-if="!result || !result.rows.length" class="hint">（无日志行）</div>
        <div v-for="(row, i) in result?.rows ?? []" :key="offset + i" class="line">
          <span class="prompt">ztk@yuwo:~$</span>
          <span class="ts">{{ lineParts(row).ts }}</span>
          <span class="lv" :class="LEVEL_CLASS[lineParts(row).level] ?? 'lv-dim'">{{ lineParts(row).level }}</span>
          <span class="msg">{{ lineParts(row).msg }}</span>
        </div>
        <div v-if="result && offset + PAGE < totalLines" class="more">继续上翻加载更早日志</div>
        <!-- A19 底部装饰行 + 闪烁光标 -->
        <div class="prompt-line">
          <span class="prompt">ztk@yuwo:~$</span><span class="cursor"></span>
        </div>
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
.follow-label { display: inline-flex; align-items: center; gap: 6px; font-size: var(--font-12); color: var(--text-2); }

/* A19：窗口 chrome 标题栏 36px（三圆 + 标题） */
.term {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: #300A24;
  border: 1px solid #6A2C6E;
  border-radius: 8px;
  overflow: hidden;
  font-family: 'JetBrains Mono', Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.55;
  color: #EEEEEE;
}
.titlebar {
  height: 36px;
  flex: none;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 0 14px;
  background: #3B0F2E;
  border-bottom: 1px solid #6A2C6E;
}
.dot { width: 12px; height: 12px; border-radius: 50%; flex: none; }
.dot-r { background: #FF5F56; }
.dot-y { background: #FFBD2E; }
.dot-g { background: #27C93F; }
.tb-title {
  margin-left: 8px;
  font: 12px var(--font-mono);
  color: #B57EBD;
  user-select: none;
}

/* 工具栏：终端标签页风 */
.toolbar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  padding: 8px 12px;
  border-bottom: 1px solid #6A2C6E;
  background: #3B0F2E;
}
.tab { flex: 1; min-width: 180px; }
.tab .ui-select { width: 100%; }
.tab .ui-select-trigger {
  background: #300A24;
  border-color: #6A2C6E;
  color: #EEEEEE;
  height: 30px;
  font-family: var(--font-mono);
  font-size: 12px;
}
.tab-btn {
  height: 30px;
  padding: 0 12px;
  border-radius: 6px;
  border: 1px solid #6A2C6E;
  background: transparent;
  color: #EEEEEE;
  font-family: var(--font-mono);
  font-size: 12px;
  cursor: pointer;
  transition: background var(--dur-fast) var(--ez);
}
.tab-btn:hover:not(:disabled) { background: rgba(106, 44, 110, 0.4); }
.tab-btn:disabled { opacity: 0.5; cursor: default; }
.count { color: #A0A0A0; font-size: 11px; }
.restart-tag { color: #FFBD2E; font-size: 11px; }
.dirbox { display: flex; gap: 6px; margin-left: auto; align-items: center; }
.dir-input {
  width: 240px;
  height: 30px;
  background: #300A24;
  color: #EEEEEE;
  border: 1px solid #6A2C6E;
  border-radius: 6px;
  padding: 0 8px;
  font-family: var(--font-mono);
  font-size: 12px;
  box-sizing: border-box;
}
.dir-input::placeholder { color: #A0A0A0; }

/* 正文 */
.body {
  flex: 1;
  overflow-y: auto;
  padding: 10px 14px;
  scrollbar-color: #6A2C6E #300A24;
}
/* A19 滚动条 6px 紫 #6A2C6E */
.body::-webkit-scrollbar { width: 6px; }
.body::-webkit-scrollbar-track { background: #300A24; }
.body::-webkit-scrollbar-thumb { background: #6A2C6E; border-radius: 3px; }
.line { display: flex; gap: 8px; white-space: pre-wrap; word-break: break-all; }
/* 提示符列：绿 #50FA7B 弱化，定宽 */
.prompt {
  color: #50FA7B;
  opacity: 0.55;
  flex: 0 0 128px;
  user-select: none;
}
/* 时间 #A0A0A0 */
.ts { color: #A0A0A0; flex: none; white-space: pre; }
/* 级别色：INFO #8BE9FD / WARN #FFD75F / ERROR #FF6B6B */
.lv { flex: none; width: 44px; }
.lv-info { color: #8BE9FD; }
.lv-warn { color: #FFD75F; }
.lv-error { color: #FF6B6B; }
.lv-dim { color: #A0A0A0; }
.msg { color: #EEEEEE; }
.hint, .more { color: #A0A0A0; padding: 4px 0; }
/* 底部装饰行 + 闪烁光标 */
.prompt-line { display: flex; gap: 8px; margin-top: 6px; }
.cursor {
  width: 8px;
  height: 14px;
  background: #50FA7B;
  opacity: 0.7;
  animation: log-cursor 1s steps(1) infinite;
}
@keyframes log-cursor { 50% { opacity: 0.15; } }
@media (prefers-reduced-motion: reduce) {
  .cursor { animation: none; }
}
</style>
