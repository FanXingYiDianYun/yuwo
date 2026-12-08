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
    <!-- UI-3d R4：整件高度 34px（文本框 34px，步进按钮对纵向堆叠 15×2+4 对齐 34px，无上下凸出） -->
    <div class="seg">
      <span class="txt">{{ hourText }}</span>
      <span class="arrows">
        <button type="button" class="step" :disabled="disabled" aria-label="小时加" @click="step('h', 1)">▲</button>
        <button type="button" class="step" :disabled="disabled" aria-label="小时减" @click="step('h', -1)">▼</button>
      </span>
    </div>
    <span class="colon">:</span>
    <div class="seg">
      <span class="txt">{{ minText }}</span>
      <span class="arrows">
        <button type="button" class="step" :disabled="disabled" aria-label="分钟加" @click="step('m', 1)">▲</button>
        <button type="button" class="step" :disabled="disabled" aria-label="分钟减" @click="step('m', -1)">▼</button>
      </span>
    </div>
  </div>
</template>

<style scoped>
.ui-time { display: inline-flex; align-items: center; gap: 6px; height: 34px; }
.seg { display: inline-flex; align-items: center; gap: 4px; height: 34px; }
.txt {
  font: 600 16px/1 var(--font-mono);
  font-variant-numeric: tabular-nums;
  color: var(--text-1);
  background: var(--bg-2);
  border: 1px solid var(--line);
  border-radius: var(--r-sm);
  padding: 0 8px;
  min-width: 44px;
  height: 34px;
  box-sizing: border-box;
  display: grid;
  place-items: center;
}
.colon { font: 600 18px var(--font-mono); color: var(--t2); }
/* R4：按钮对纵向堆叠，总高 34px（15+4+15），与文本框对齐 */
.arrows { display: inline-flex; flex-direction: column; gap: 4px; height: 34px; justify-content: center; }
.step {
  width: 22px;
  height: 15px;
  border: 1px solid var(--line);
  background: var(--bg-glass);
  color: var(--t2);
  font-size: 6px;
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