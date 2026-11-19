<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { getState, type AppState } from '../api'

const state = ref<AppState | null>(null)
let timer: ReturnType<typeof setInterval> | null = null

const cards = computed(() => {
  const s = state.value
  return [
    { label: '网关状态', value: s ? gatewayText(s.gateway) : '--' },
    { label: 'LLM', value: s ? (s.llm === 'ok' ? '正常' : '未配置') : '--' },
    { label: '访问模式', value: s ? accessText(s.access) : '--' },
    { label: '会话数', value: s ? String(s.sessions) : '--' },
    { label: '累计接收', value: s ? String(s.events_received) : '--' },
    { label: '累计发送', value: s ? String(s.messages_sent) : '--' },
    { label: '总开关', value: s ? (s.master_enabled ? '开' : '关') : '--' },
    { label: '试运行', value: s ? (s.trial_mode ? '开' : '关') : '--' },
  ]
})

function gatewayText(g: string): string {
  switch (g) {
    case 'ready': return '已连接'
    case 'connecting': return '连接中'
    case 'reconnecting': return '重连中'
    case 'fatal': return '异常'
    default: return '未配置'
  }
}

function accessText(a: string): string {
  switch (a) {
    case 'unbound': return '未绑定'
    case 'owner_only': return '仅主人'
    case 'allowlist': return '白名单'
    default: return a
  }
}

async function poll() {
  try {
    state.value = await getState()
  } catch { /* 保留旧数据 */ }
}

onMounted(() => {
  poll()
  timer = setInterval(poll, 5000)
})
onUnmounted(() => { if (timer) clearInterval(timer) })
</script>

<script lang="ts">
import { computed } from 'vue'
</script>

<template>
  <div>
    <h1 class="page-title">概览</h1>
    <div class="cards">
      <div v-for="c in cards" :key="c.label" class="card">
        <div class="card-title">{{ c.label }}</div>
        <div class="card-value">{{ c.value }}</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title {
  font-size: 16px;
  font-weight: 600;
  margin: 0 0 16px;
}
.cards {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
  gap: 12px;
}
.card-value {
  font-size: 24px;
  font-family: var(--font-mono);
}
</style>
