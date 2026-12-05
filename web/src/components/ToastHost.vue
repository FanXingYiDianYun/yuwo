<script setup lang="ts">
// UI-3a §3.3：toast 进出场包 Transition（fade-up 动效；逐条包裹）
import { toastState } from './toast'
</script>

<template>
  <div class="toast-host">
    <Transition v-for="t in toastState.items" :key="t.id" name="toast">
      <div
        class="toast"
        :style="{ borderLeft: `2px solid ${t.ok ? 'var(--accent)' : 'var(--danger)'}` }"
      >
        {{ t.text }}
      </div>
    </Transition>
  </div>
</template>

<style scoped>
.toast-host {
  position: fixed;
  right: 24px;
  bottom: 58px; /* 给底部 ticker 让位 */
  display: flex;
  flex-direction: column;
  gap: 8px;
  z-index: 100;
}
.toast {
  background: color-mix(in srgb, var(--bg-1) 92%, transparent);
  backdrop-filter: blur(14px);
  border: 1px solid var(--border);
  border-radius: var(--r-md);
  padding: 10px 14px;
  font-size: var(--font-13);
  color: var(--text-1);
  max-width: 360px;
  box-shadow: var(--shadow-card);
}
.toast-enter-active, .toast-leave-active {
  transition: opacity var(--dur) var(--ease), transform var(--dur) var(--ease);
}
.toast-enter-from, .toast-leave-to {
  opacity: 0;
  transform: translateY(8px);
}
.toast-leave-active { position: absolute; }
</style>
