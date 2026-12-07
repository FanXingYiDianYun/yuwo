<script setup lang="ts">
// UI-3c A12：顶栏 logo 占位组件。owner 提供 logo.svg 后仅需替换本组件内部实现，
// 调用方（AppLayout 顶栏）零改动。规格：28px 圆角方块、青绿渐变底、mono 700 字「Y」。
</script>

<template>
  <span class="app-logo" aria-label="YUNO logo">Y</span>
</template>

<style scoped>
.app-logo {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  border-radius: 7px;
  font: 700 15px var(--font-mono);
  color: #04231E;
  background: linear-gradient(135deg, var(--acc), var(--acc2));
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.3), 0 0 12px var(--acc-soft);
  flex: none;
  user-select: none;
}
</style>
