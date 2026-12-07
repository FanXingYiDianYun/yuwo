<script setup lang="ts">
// UI-3b §2.4：自绘时间输入（HH:MM，两位数字 + 上下箭头），替换原生 type=time。
import { computed } from 'vue'

const props = withDefaults(defineProps<{
  modelValue: string // 'HH:MM'
  disabled?: boolean
}>(), { modelValue: '' })
const emit = defineEmits<{ 'update:modelValue': [v: string] }>()

const parsed = computed(() => {
  const m = /^(\d{1,2}):(\d{1,2})$/.exec(props.modelValue.trim())
  return { h: m ? +m[1] : 0, m: m ? +m[2] : 0 }
})
const hourText = computed(() => String(parsed.value.h).padStart(2, '0'))
const minText = computed(() => String(parsed.value.m).padStart(2, '0'))

function step(which: 'h' | 'm', dir: number) {
  if (props.disabled) return
  const h = which === 'h' ? (parsed.value.h + dir + 24) % 24 : parsed.value.h
  const m = which === 'm' ? (parsed.value.m + dir + 60) % 60 : parsed.value.m
  emit('update:modelValue', `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`)
}
</script>

<template>
  <div class="ui-time" :class="{ disabled }">
    <div class="seg">
      <button type="button" class="step" :disabled="disabled" aria-label="小时加" @click="step('h', 1)">▲</button>
      <span class="txt">{{ hourText }}</span>
      <button type="button" class="step" :disabled="disabled" aria-label="小时减" @click="step('h', -1)">▼</button>
    </div>
    <span class="colon">:</span>
    <div class="seg">
      <button type="button" class="step" :disabled="disabled" aria-label="分钟加" @click="step('m', 1)">▲</button>
      <span class="txt">{{ minText }}</span>
      <button type="button" class="step" :disabled="disabled" aria-label="分钟减" @click="step('m', -1)">▼</button>
    </div>
  </div>
</template>

<style scoped>
.ui-time { display: inline-flex; align-items: center; gap: 6px; }
.seg { display: inline-flex; flex-direction: column; align-items: center; }
.txt {
  font: 600 16px/1 var(--font-mono);
  font-variant-numeric: tabular-nums;
  color: var(--text-1);
  background: var(--bg-2);
  border: 1px solid var(--line);
  border-radius: var(--r-sm);
  padding: 0 10px;
  min-width: 52px;
  height: 34px;
  box-sizing: border-box;
  display: grid;
  place-items: center;
}
.colon { font: 600 18px var(--font-mono); color: var(--t2); }
.step {
  width: 26px;
  height: 16px;
  border: 1px solid var(--line);
  background: var(--bg-glass);
  color: var(--t2);
  font-size: 7px;
  line-height: 1;
  cursor: pointer;
  border-radius: 4px;
  transition: background var(--dur-fast) var(--ez), color var(--dur-fast) var(--ez);
}
.step:hover:not(:disabled) { background: var(--acc-soft); color: var(--acc); }
.step:active:not(:disabled) { transform: scale(0.92); }
.step:disabled { opacity: 0.45; cursor: not-allowed; }
.ui-time.disabled .txt { opacity: 0.45; }
</style>