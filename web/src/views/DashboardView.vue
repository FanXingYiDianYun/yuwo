<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'

interface AppState {
  gateway: string
  last_event_at?: number
  events_received: number
}

const state = ref<AppState | null>(null)
let timer: ReturnType<typeof setInterval> | null = null

const gatewayText = computed(() => {
  switch (state.value?.gateway) {
    case 'ready': return '已连接'
    case 'connecting': return '连接中'
    case 'reconnecting': return '重连中'
    case 'fatal': return '异常'
    default: return '未配置'
  }
})

const tokenText = computed(() => {
  // 本轮 /api/state 未返回令牌细节：凭据齐备（非 not_configured）即视为已获取
  if (!state.value) return '--'
  return state.value.gateway === 'not_configured' ? '未配置' : '有效'
})

const countsText = computed(() =>
  state.value ? String(state.value.events_received) : '--',
)

async function poll() {
  try {
    const r = await fetch('/api/state')
    state.value = await r.json()
  } catch {
    /* 忽略：服务未启动 */
  }
}

onMounted(() => {
  poll()
  timer = setInterval(poll, 5000)
})
onUnmounted(() => { if (timer) clearInterval(timer) })
</script>

<template>
  <div class="page">
    <h1 class="page-title">概览</h1>
    <div class="cards">
      <div class="card">
        <div class="card-title">网关状态</div>
        <div class="card-value">{{ gatewayText }}</div>
      </div>
      <div class="card">
        <div class="card-title">令牌状态</div>
        <div class="card-value">{{ tokenText }}</div>
      </div>
      <div class="card">
        <div class="card-title">今日收发计数</div>
        <div class="card-value mono">{{ countsText }}</div>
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
  grid-template-columns: repeat(3, 1fr);
  gap: 16px;
}
.card {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 16px;
}
.card-title {
  font-size: 13px;
  color: var(--text-2);
  margin-bottom: 8px;
}
.card-value {
  font-size: 24px;
  font-family: var(--font-mono);
}
.mono { font-family: var(--font-mono); }
</style>
