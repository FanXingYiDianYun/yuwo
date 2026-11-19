<script setup lang="ts">
import { useRoute } from 'vue-router'

const route = useRoute()
const title = route.meta.title as string | undefined
</script>

<template>
  <div class="page">
    <h1 class="page-title">{{ title ?? '占位' }}</h1>
    <div class="placeholder">该页面将在后续轮次实现。</div>
  </div>
</template>

<style scoped>
.page-title {
  font-size: 16px;
  font-weight: 600;
  margin: 0 0 16px;
}
.placeholder {
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 24px;
  color: var(--text-2);
  font-size: 13px;
}
</style>
