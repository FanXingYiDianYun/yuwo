<script setup lang="ts">
// UI-3a §3.3：确认弹窗（useConfirm 的宿主；mask 淡入 + 面板 scale .96→1 淡入 180ms）
// 本轮仅新增组件与 composable，全站替换 confirm() 归 UI-3b。
import { confirmState, resolveConfirm } from './useConfirm'
</script>

<template>
  <Teleport to="body">
    <Transition name="cfm">
      <div v-if="confirmState.open" class="cfm-mask" @click="resolveConfirm(false)">
        <div class="cfm-panel card" @click.stop>
          <div class="cfm-title">{{ confirmState.title }}</div>
          <div class="cfm-msg">{{ confirmState.message }}</div>
          <div class="cfm-foot">
            <button class="btn" @click="resolveConfirm(false)">取消</button>
            <button class="btn" :class="confirmState.danger ? 'btn-danger' : 'btn-primary'" @click="resolveConfirm(true)">
              确认
            </button>
          </div>
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.cfm-mask {
  position: fixed;
  inset: 0;
  z-index: 95;
  display: grid;
  place-items: center;
  background: rgba(4, 7, 14, 0.55);
  backdrop-filter: blur(2px);
}
.cfm-panel {
  width: 360px;
  max-width: 92vw;
  padding: 20px;
  animation: cfm-pop 180ms var(--ease);
}
@keyframes cfm-pop {
  from { opacity: 0; transform: scale(0.96); }
  to { opacity: 1; transform: scale(1); }
}
.cfm-title { font-size: 15px; font-weight: 600; color: var(--text-1); margin-bottom: 8px; }
.cfm-msg { font-size: var(--font-13); color: var(--text-2); line-height: 1.7; white-space: pre-wrap; }
.cfm-foot { display: flex; justify-content: flex-end; gap: 8px; margin-top: 18px; }
.cfm-enter-active, .cfm-leave-active { transition: opacity 180ms var(--ease); }
.cfm-enter-from, .cfm-leave-to { opacity: 0; }
</style>
