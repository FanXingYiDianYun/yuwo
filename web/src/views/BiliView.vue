<script setup lang="ts">
// UI-3b 阶段4 §5.3：/platform/bili 已并入 /platform/bilibili（B站单页），本路由保留为重定向（零路由删除）。
import { onMounted } from 'vue'
import { useRouter } from 'vue-router'

const router = useRouter()
onMounted(() => {
  router.replace('/platform/bilibili')
})
</script>

<template>
  <div class="redirecting">正在跳转 B站 合并页…</div>
</template>

<style scoped>
.redirecting { padding: 40px; text-align: center; color: var(--text-2); font-size: var(--font-13); }
</style>
