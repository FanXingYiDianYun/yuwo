<script setup lang="ts">
// UI-3a §3.3：右侧抽屉（teleport body；mask 淡入 180ms；面板右滑 240ms；Esc / mask 关闭）
import { watch } from 'vue'

const props = defineProps<{ open: boolean }>()
const emit = defineEmits<{ (e: 'close'): void }>()

function onKey(ev: KeyboardEvent) {
  if (ev.key === 'Escape' && props.open) emit('close')
}
watch(
  () => props.open,
  (v) => {
    if (v) window.addEventListener('keydown', onKey)
    else window.removeEventListener('keydown', onKey)
  },
)
</script>

<template>
  <Teleport to="body">
    <Transition name="drawer">
      <div v-if="open" class="drawer-mask" @click="emit('close')">
        <div class="drawer-panel" @click.stop>
          <button class="drawer-x btn" @click="emit('close')">关闭</button>
          <slot />
        </div>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.drawer-mask {
  position: fixed;
  inset: 0;
  z-index: 90;
  background: rgba(4, 7, 14, 0.55);
  backdrop-filter: blur(2px);
}
.drawer-panel {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: 380px;
  max-width: 90vw;
  background: color-mix(in srgb, var(--bg-1) 88%, transparent);
  backdrop-filter: blur(20px) saturate(140%);
  border-left: 1px solid var(--border);
  box-shadow: -16px 0 48px rgba(0, 0, 0, 0.45);
  padding: 20px;
  overflow-y: auto;
  box-sizing: border-box;
  animation: drawer-slide 240ms var(--ease);
}
@keyframes drawer-slide {
  from { transform: translateX(100%); }
  to { transform: none; }
}
.drawer-x {
  position: absolute;
  top: 14px;
  right: 14px;
  height: 28px;
  padding: 0 12px;
  font-size: var(--font-12);
}
.drawer-enter-active, .drawer-leave-active { transition: opacity 180ms var(--ease); }
.drawer-enter-from, .drawer-leave-to { opacity: 0; }
</style>
