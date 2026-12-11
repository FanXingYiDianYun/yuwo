<script setup lang="ts">
// UI-3b §2.4：自绘下拉（替换全部原生 <select>）。
// props: modelValue / items[{label,value}] / placeholder；键盘上下/Enter/Esc；点击外部关闭；进出场仅 opacity/transform。
import { computed, onMounted, onUnmounted, ref } from 'vue'

interface UiItem { label: string; value: string | number }
const props = withDefaults(defineProps<{
  modelValue: string | number
  items: UiItem[]
  placeholder?: string
  disabled?: boolean
}>(), { placeholder: '请选择' })
const emit = defineEmits<{ 'update:modelValue': [v: string | number]; change: [v: string | number] }>()

const open = ref(false)
const active = ref(-1)
const root = ref<HTMLElement | null>(null)

const selected = computed(() => props.items.find((i) => String(i.value) === String(props.modelValue)))

function toggle() {
  if (props.disabled) return
  open.value = !open.value
}
function pick(v: string | number) {
  emit('update:modelValue', v)
  // A2：补齐 change 事件（原生 <select> 有、UI-3b 替换后丢失 → @change 接线断、dirty 恒 false）
  emit('change', v)
  open.value = false
}
function onKey(e: KeyboardEvent) {
  if (props.disabled) return
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    if (!open.value) { open.value = true; active.value = 0; return }
    const n = props.items.length
    active.value = (active.value + (e.key === 'ArrowDown' ? 1 : n - 1) + n) % n
  } else if (open.value) {
    if (e.key === 'Enter') {
      e.preventDefault()
      if (active.value >= 0 && props.items[active.value]) pick(props.items[active.value].value)
    } else if (e.key === 'Escape') {
      // UI-3g Z3：下拉打开时 Esc 先关下拉并阻断传播（外层 AppDrawer/ConfirmDialog 的全局 Esc 不再误关）
      if (e.isComposing || e.keyCode === 229) return
      open.value = false
      e.stopPropagation()
      e.preventDefault()
    }
  }
}
function onDoc(e: MouseEvent) {
  if (root.value && !root.value.contains(e.target as Node)) open.value = false
}
onMounted(() => document.addEventListener('mousedown', onDoc))
onUnmounted(() => document.removeEventListener('mousedown', onDoc))
</script>

<template>
  <div ref="root" class="ui-select" :class="{ open, disabled }" @keydown="onKey">
    <button type="button" class="ui-select-trigger" :disabled="disabled" @click="toggle">
      <span :class="{ ph: !selected }">{{ selected ? selected.label : placeholder }}</span>
      <svg class="caret" viewBox="0 0 24 24" fill="none">
        <path d="M6 9l6 6 6-6" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>
    <Transition name="ui-select">
      <ul v-if="open" class="ui-select-list">
        <li
          v-for="(it, i) in items" :key="String(it.value)"
          :class="{ active: i === active }"
          @mouseenter="active = i"
          @click="pick(it.value)"
        >{{ it.label }}</li>
      </ul>
    </Transition>
  </div>
</template>

<style scoped>
.ui-select { position: relative; width: 100%; }
.ui-select-trigger {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 100%;
  height: 34px;
  padding: 0 12px;
  border-radius: var(--r-md);
  border: 1px solid var(--line);
  background: var(--bg-2);
  color: var(--text-1);
  font-size: var(--font-13);
  font-family: var(--font-sans);
  cursor: pointer;
  box-sizing: border-box;
  transition: border-color var(--dur) var(--ez), box-shadow var(--dur) var(--ez);
}
.ui-select-trigger:hover:not(:disabled) { border-color: var(--line2); }
.ui-select-trigger:focus { outline: none; border-color: rgba(255, 255, 255, 0.15); box-shadow: 0 0 0 4px var(--acc-soft); }
.ui-select.disabled .ui-select-trigger { opacity: 0.45; cursor: not-allowed; }
.ph { color: var(--t3); }
.caret { width: 14px; height: 14px; color: var(--t3); flex: none; transition: transform var(--dur) var(--ez); }
.ui-select.open .caret { transform: rotate(180deg); }
.ui-select-list {
  position: absolute;
  top: calc(100% + 4px);
  left: 0;
  right: 0;
  z-index: 30;
  margin: 0;
  padding: 4px;
  list-style: none;
  max-height: 260px;
  overflow-y: auto;
  background: var(--panel2);
  border: 1px solid var(--line2);
  border-radius: var(--r-md);
  box-shadow: 0 16px 48px rgba(0, 0, 0, 0.55);
}
.ui-select-list li {
  padding: 7px 10px;
  border-radius: var(--r-sm);
  font-size: var(--font-13);
  color: var(--text-2);
  cursor: pointer;
  transition: background var(--dur-fast) var(--ez), color var(--dur-fast) var(--ez);
}
.ui-select-list li:hover, .ui-select-list li.active { background: var(--acc-soft); color: var(--text-1); }
.ui-select-enter-active, .ui-select-leave-active { transition: opacity var(--dur-fast) var(--ez), transform var(--dur-fast) var(--ez); }
.ui-select-enter-from, .ui-select-leave-to { opacity: 0; transform: translateY(-4px); }
</style>