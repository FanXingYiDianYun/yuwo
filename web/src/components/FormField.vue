<script setup lang="ts">
defineProps<{ label: string; help?: string }>()
</script>

<template>
  <div class="field">
    <div class="label">{{ label }}</div>
    <slot />
    <div v-if="help" class="help">{{ help }}</div>
  </div>
</template>

<style scoped>
.field { display: flex; flex-direction: column; gap: 6px; margin-bottom: 14px; }
.label { font-size: var(--font-13); color: var(--text-2); }
.help { font-size: var(--font-12); color: var(--text-2); }
</style>
