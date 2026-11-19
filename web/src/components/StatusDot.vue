<script setup lang="ts">
import { computed } from 'vue'

const props = defineProps<{ phase: string; label?: string }>()

const color = computed(() => {
  switch (props.phase) {
    case 'ready': return 'var(--ok)'
    case 'connecting': case 'hello': case 'identifying': return 'var(--accent)'
    case 'reconnecting': return 'var(--accent-strong)'
    case 'fatal': return 'var(--danger)'
    default: return 'var(--text-2)'
  }
})

const text = computed(() => {
  if (props.label) return props.label
  switch (props.phase) {
    case 'ready': return '已连接'
    case 'connecting': case 'hello': case 'identifying': return '连接中'
    case 'reconnecting': return '重连中'
    case 'fatal': return '异常'
    default: return '未配置'
  }
})
</script>

<template>
  <span class="wrap">
    <span class="dot" :style="{ background: color }" />
    <span class="label">{{ text }}</span>
  </span>
</template>

<style scoped>
.wrap { display: inline-flex; align-items: center; gap: 8px; }
.dot { width: 8px; height: 8px; border-radius: 50%; display: inline-block; }
.label { font-size: var(--font-13); color: var(--text-2); }
</style>
