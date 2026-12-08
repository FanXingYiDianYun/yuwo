<script setup lang="ts">
const props = defineProps<{ modelValue: boolean; disabled?: boolean }>()
const emit = defineEmits<{ (e: 'update:modelValue', v: boolean): void }>()

function toggle() {
  if (!props.disabled) emit('update:modelValue', !props.modelValue)
}
</script>

<template>
  <button
    type="button"
    role="switch"
    :aria-checked="modelValue"
    class="track"
    :class="{ on: modelValue }"
    :disabled="disabled"
    @click="toggle"
  >
    <span class="knob" />
  </button>
</template>

<style scoped>
/* UI-3d R4：开关高度对齐 34px（与按钮/输入/下拉同排统一高度，getBoundingClientRect=34±1） */
.track {
  width: 48px;
  height: 34px;
  box-sizing: border-box; /* UI-3d R4：含 1px border 渲染 34px */
  border-radius: 17px;
  border: 1px solid var(--border);
  background: var(--surface-2);
  position: relative;
  cursor: pointer;
  padding: 0;
}
.track.on { background: var(--accent); border-color: var(--accent); }
.track:disabled { opacity: 0.5; cursor: not-allowed; }
.knob {
  position: absolute;
  top: 4px;
  left: 4px;
  width: 24px;
  height: 24px;
  border-radius: 50%;
  background: var(--surface);
  transition: left 0.15s;
}
.track.on .knob { left: 20px; }
</style>
