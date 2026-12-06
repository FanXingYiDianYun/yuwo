<script setup lang="ts">
// UI-3a §3.3：底部跑马灯（内容渲染两遍无缝 marquee 40s；hover 暂停；reduced-motion 静态一行）
export interface TickerItem { label: string; value: string; tone?: 'up' | 'down' | 'warn' | 'neutral' }

defineProps<{ items: TickerItem[] }>()

const reduced =
  typeof window !== 'undefined' &&
  !!window.matchMedia &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches
</script>

<template>
  <div class="ticker" :class="{ static: reduced }">
    <div class="tk" :class="{ 'no-anim': reduced }">
      <template v-for="pass in 2" :key="pass">
        <span v-for="(it, i) in items" :key="`${pass}-${i}`" class="tk-item" :class="`tk-${it.tone ?? 'neutral'}`">
          <span class="tk-label">{{ it.label }}</span><b>{{ it.value }}</b>
        </span>
      </template>
    </div>
  </div>
</template>

<style scoped>
.ticker {
  position: sticky;
  bottom: 0;
  z-index: 5;
  height: 34px;
  display: flex;
  align-items: center;
  overflow: hidden;
  background: color-mix(in srgb, var(--bg-0) 82%, transparent);
  backdrop-filter: blur(12px);
  border-top: 1px solid var(--border);
}
.tk {
  display: flex;
  gap: 34px;
  white-space: nowrap;
  font: var(--font-11) var(--font-mono);
  font-variant-numeric: tabular-nums;
  color: var(--text-2);
  padding-left: 24px;
  animation: ticker 36s linear infinite;
}
.tk.no-anim { animation: none; }
.ticker:hover .tk { animation-play-state: paused; }
.tk-item { display: inline-flex; gap: 8px; align-items: baseline; }
.tk-label { color: var(--text-3); letter-spacing: 0.08em; }
.tk-item b { color: var(--accent); font-weight: 400; }
.tk-up b { color: var(--ok); }
.tk-down b { color: var(--danger); }
.tk-warn b, .tk-warn .tk-label { color: var(--warn); }
</style>
