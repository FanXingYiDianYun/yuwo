<script setup lang="ts">
// UI-1 轮：终端式日志页（§7.2 精确规格——Ubuntu bash 风 + JetBrains Mono，零审美自由）
import '@fontsource/jetbrains-mono/400.css'
import { onMounted, ref } from 'vue'
import { getLogDates, getLogs, downloadLogUrl, getLogDir, putLogDir, type LogsResult } from '../api'
import { toast } from '../components/toast'
import UiSelect from '../components/UiSelect.vue'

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

// 行着色：时间戳 #7ee787；级别 INFO #79c0ff / WARN #d29922 / ERROR #f85149 / 其余 #c9d1d9
function levelColor(line: string): string {
  if (line.includes(' ERROR ')) return '#f85149'
  if (line.includes(' WARN ')) return '#d29922'
  if (line.includes(' INFO ')) return '#79c0ff'
  return '#c9d1d9'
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

onMounted(async () => {
  await loadDates()
  if (date.value) await load(true)
  await loadDir()
})
</script>

<template>
  <div class="page">
    <div class="head"><div class="eyebrow">LOGS</div><h1 class="page-title">日<span class="title-gradient">志</span></h1></div>
    <div class="term">
      <!-- 顶部工具条 -->
      <div class="toolbar">
        <UiSelect v-model="date" :items="dates.map((d) => ({ label: d, value: d }))" @change="load(true)" />
        <button class="btn" :disabled="!date || loading" @click="load(true)">跳到最新</button>
        <button class="btn" :disabled="!date" @click="download">下载</button>
        <span class="count">{{ result ? `${totalLines} 行` : '' }}</span>
        <span v-if="needsRestart" class="restart-tag">需重启生效</span>
        <div class="dirbox">
          <input v-model="dirInput" class="dir-input" placeholder="日志保存路径（留空=默认）" maxlength="512" />
          <button class="btn" @click="saveDir">保存路径</button>
        </div>
      </div>
      <!-- 行渲染：装饰性 bash 提示符前缀列（固定宽度，不参与文本） -->
      <div class="body" @scroll="onScroll">
        <div v-if="loading && offset === 0" class="hint">加载中…</div>
        <div v-else-if="!result || !result.rows.length" class="hint">（无日志行）</div>
        <div v-for="(row, i) in result?.rows ?? []" :key="offset + i" class="line">
          <span class="prompt">owner@yuwo:~$</span>
          <span class="ts">{{ row.slice(0, row.indexOf(' ') > 0 ? row.indexOf(' ') : 0) }}</span>
          <span class="text" :style="{ color: levelColor(row) }">{{ row.slice(row.indexOf(' ') > 0 ? row.indexOf(' ') + 1 : 0) }}</span>
        </div>
        <div v-if="result && offset + PAGE < totalLines" class="more">继续上翻加载更早日志</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page { height: 100%; display: flex; flex-direction: column; }
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 12px; }
/* 容器：全高、背景 #0d1117、圆角 0；字体 JetBrains Mono 12.5px / 1.55 */
.term {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: #0d1117;
  border-radius: 0;
  border: 1px solid #21262d;
  font-family: 'JetBrains Mono', Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.55;
}
.toolbar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  padding: 8px 10px;
  border-bottom: 1px solid #21262d;
  background: #161b22;
}
.sel, .btn, .dir-input {
  background: #0d1117;
  color: #c9d1d9;
  border: 1px solid #30363d;
  border-radius: 4px;
  padding: 4px 8px;
  font-family: inherit;
  font-size: 12px;
}
.btn { cursor: pointer; }
.btn:disabled { opacity: 0.5; cursor: default; }
.count { color: #8b949e; }
.restart-tag { color: #d29922; font-size: 11px; }
.dirbox { display: flex; gap: 6px; margin-left: auto; align-items: center; }
.dir-input { width: 240px; }
.body { flex: 1; overflow-y: auto; padding: 8px 10px; }
.line { display: flex; gap: 8px; white-space: pre-wrap; word-break: break-all; }
.prompt { color: #3fb950; flex: 0 0 128px; user-select: none; }
.ts { color: #7ee787; flex: 0 0 auto; white-space: pre; }
.hint, .more { color: #8b949e; padding: 4px 0; }
</style>
