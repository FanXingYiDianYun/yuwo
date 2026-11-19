<script setup lang="ts">
import type { Component } from 'vue'

defineProps<{ icon: Component; title: string; description: string }>()
</script>

<template>
  <div class="empty">
    <component :is="icon" :size="24" class="icon" />
    <div class="title">{{ title }}</div>
    <div class="desc">{{ description }}</div>
  </div>
</template>

<style scoped>
.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  padding: 48px 24px;
  text-align: center;
}
.icon { color: var(--text-2); margin-bottom: 12px; }
.title { font-size: 14px; color: var(--text); margin-bottom: 6px; }
.desc { font-size: var(--font-13); color: var(--text-2); max-width: 520px; }
</style>
