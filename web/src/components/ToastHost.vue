<script setup lang="ts">
import { toastState } from './toast'
</script>

<template>
  <div class="toast-host">
    <div
      v-for="t in toastState.items"
      :key="t.id"
      class="toast"
      :style="{ borderLeft: `2px solid ${t.ok ? 'var(--accent)' : 'var(--danger)'}` }"
    >
      {{ t.text }}
    </div>
  </div>
</template>

<style scoped>
.toast-host {
  position: fixed;
  right: 24px;
  bottom: 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
  z-index: 100;
}
.toast {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 10px 14px;
  font-size: var(--font-13);
  color: var(--text);
  max-width: 360px;
}
</style>
