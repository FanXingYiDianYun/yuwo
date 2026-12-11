<script setup lang="ts">
// UI-3a §3.3：确认弹窗（useConfirm 的宿主；mask 淡入 + 面板 scale .96→1 淡入 180ms）
// UI-3g Z3：遮罩关闭 = pointerdown/pointerup target 均为遮罩本身；Esc 仅 !isComposing 处理。
import { ref, watch } from 'vue'
import { confirmState, resolveConfirm } from './useConfirm'

const maskRef = ref<HTMLElement | null>(null)
let downOnMask = false
function onMaskDown(e: PointerEvent) {
  downOnMask = e.target === maskRef.value
}
function onMaskUp(e: PointerEvent) {
  if (downOnMask && e.target === maskRef.value) resolveConfirm(false)
  downOnMask = false
}
function onKey(e: KeyboardEvent) {
  if (e.key !== 'Escape' || !confirmState.open) return
  if (e.isComposing || e.keyCode === 229) return
  resolveConfirm(false)
}
watch(
  () => confirmState.open,
  (v) => {
    if (v) window.addEventListener('keydown', onKey)
    else window.removeEventListener('keydown', onKey)
  },
)
</script>

<template>
  <Teleport to="body">
    <Transition name="cfm">
      <div
        v-if="confirmState.open"
        ref="maskRef"
        class="cfm-mask"
        @pointerdown="onMaskDown"
        @pointerup="onMaskUp"
      >
        <div class="cfm-panel card">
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
