<script setup lang="ts">
// UI-3a §3.3 + UI-3b E20：数值滚动（rAF easeOutCubic，1300ms，延迟 700ms 启动，zh-CN 千分位）
import { onBeforeUnmount, ref, watch } from 'vue'

const props = withDefaults(defineProps<{
  value: number
  decimals?: number
  duration?: number
  prefix?: string
  suffix?: string
  tone?: 'up' | 'down' | 'neutral'
}>(), {
  decimals: 0,
  duration: 1300,
  prefix: '',
  suffix: '',
  tone: 'neutral',
})

const display = ref(0)
const blurring = ref(false)
let raf = 0

const reduced =
  typeof window !== 'undefined' &&
  !!window.matchMedia &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches

function fmt(n: number): string {
  return n.toLocaleString('zh-CN', {
    minimumFractionDigits: props.decimals,
    maximumFractionDigits: props.decimals,
  })
}

function animate(to: number) {
  if (reduced) {
    display.value = to
    return
  }
  cancelAnimationFrame(raf)
  const from = display.value
  const start = performance.now() + 700 // E20：700ms 延迟启动
  const dur = Math.max(0, props.duration)
  blurring.value = true
  const step = (now: number) => {
    const p = dur === 0 ? 1 : (now < start ? 0 : Math.min(1, (now - start) / dur))
    const e = 1 - Math.pow(1 - p, 3) // easeOutCubic
    display.value = from + (to - from) * e
    if (p < 1) raf = requestAnimationFrame(step)
  }
  raf = requestAnimationFrame(step)
  // blur-in 动画 600ms 后落定
  setTimeout(() => { blurring.value = false }, 620)
}

watch(() => props.value, (v) => {
  animate(Number.isFinite(v) ? v : 0)
}, { immediate: true })

onBeforeUnmount(() => cancelAnimationFrame(raf))
</script>

<template>
  <span class="anim-num" :class="[`tone-${tone}`, { 'blur-in': blurring }]">
    <span v-if="prefix" class="affix">{{ prefix }}</span>{{ fmt(display) }}<span v-if="suffix" class="affix">{{ suffix }}</span>
  </span>
</template>

<style scoped>
.anim-num {
  font-family: var(--font-mono);
  font-size: 28px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  letter-spacing: -0.02em;
  color: var(--text-1);
  display: inline-block;
}
.tone-up { color: var(--ok); }
.tone-down { color: var(--danger); }
.tone-neutral { color: var(--text-1); }
.affix { font-size: 16px; font-weight: 400; color: var(--text-2); }
</style>
