<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { getChatlog, getChatlogDates, type ChatlogQueryResult } from '../api'

const dates = ref<string[]>([])
const date = ref('')
const limit = ref(500)
const result = ref<ChatlogQueryResult | null>(null)
const loading = ref(false)

async function loadDates() {
  try {
    dates.value = (await getChatlogDates()).dates
    if (dates.value.length && !date.value) date.value = dates.value[0]
  } catch { /* toast 已提示 */ }
}

async function load() {
  if (!date.value) return
  loading.value = true
  try {
    result.value = await getChatlog(date.value, limit.value)
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

onMounted(loadDates)
</script>

<template>
  <div>
    <h1 class="page-title">日志</h1>
    <div class="card">
      <div class="toolbar">
        <select v-model="date" class="input select">
          <option v-for="d in dates" :key="d" :value="d">{{ d }}</option>
        </select>
        <input v-model.number="limit" type="number" class="input limit" min="1" max="2000" />
        <button class="btn btn-primary" :disabled="!date || loading" @click="load">读取</button>
        <button class="btn btn-secondary" :disabled="!date || loading" @click="load">刷新</button>
      </div>
      <div v-if="result" class="meta">共 {{ result.total }} 条（显示最近 {{ result.rows.length }} 条）</div>
      <div v-if="result" class="rows">
        <div v-for="(row, i) in result.rows" :key="i" class="line">
          <span class="mono">{{ row.t }}</span>
          <span class="chat">{{ row.chat_id }}</span>
          <span class="role">{{ row.role }}</span>
          <span class="text">{{ row.text }}</span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.toolbar { display: flex; gap: 8px; align-items: center; margin-bottom: 12px; }
.select { width: 180px; }
.limit { width: 100px; }
.meta { font-size: var(--font-12); color: var(--text-2); margin-bottom: 8px; }
.rows { display: flex; flex-direction: column; gap: 4px; }
.line {
  font-size: var(--font-13);
  display: flex;
  gap: 12px;
  align-items: baseline;
  border-bottom: 1px solid var(--border);
  padding: 4px 0;
}
.mono { font-family: var(--font-mono); color: var(--text-2); white-space: nowrap; }
.chat { color: var(--text-2); white-space: nowrap; }
.role { color: var(--accent); white-space: nowrap; }
.text { word-break: break-all; }
</style>
