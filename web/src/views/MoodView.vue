<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { getMood, putMood, resetMood, type MoodState } from '../api'
import { toast } from '../components/toast'

const state = ref<MoodState | null>(null)
const vInput = ref('')
const eInput = ref('')

const vNum = computed(() => parseFloat(vInput.value))
const eNum = computed(() => parseFloat(eInput.value))
const valid = computed(
  () =>
    !Number.isNaN(vNum.value) && !Number.isNaN(eNum.value) &&
    vNum.value >= -1 && vNum.value <= 1 && eNum.value >= 0 && eNum.value <= 1,
)
const dirty = computed(() => {
  if (!state.value) return false
  return vInput.value !== String(state.value.valence) || eInput.value !== String(state.value.energy)
})

async function load() {
  try {
    state.value = await getMood()
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
  } catch { /* toast 已提示 */ }
}

async function save() {
  try {
    state.value = await putMood(vNum.value, eNum.value)
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function reset() {
  try {
    state.value = await resetMood()
    vInput.value = String(state.value.valence)
    eInput.value = String(state.value.energy)
    toast('已重置')
  } catch { /* toast 已提示 */ }
}

onMounted(load)
</script>

<template>
  <div>
    <h1 class="page-title">心情</h1>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title">当前心情</div>
      <div class="rows">
        <div class="mood-row">
          <span class="label">愉悦度</span>
          <span class="value">{{ state?.valence ?? '--' }}</span>
          <span class="chip">{{ state?.descriptor ?? '--' }}</span>
        </div>
        <div class="mood-row">
          <span class="label">活跃度</span>
          <span class="value">{{ state?.energy ?? '--' }}</span>
        </div>
      </div>
    </div>

    <div class="card">
      <div class="card-title">手动调整</div>
      <div class="field">
        <label>愉悦度（-1 ~ 1，step 0.1）</label>
        <input v-model="vInput" type="number" step="0.1" min="-1" max="1" class="input" />
      </div>
      <div class="field">
        <label>活跃度（0 ~ 1，step 0.1）</label>
        <input v-model="eInput" type="number" step="0.1" min="0" max="1" class="input" />
      </div>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!valid || !dirty" @click="save">保存</button>
        <button class="btn btn-secondary" @click="reset">重置</button>
      </div>
      <div class="hint">
        心情由每轮对话自动更新，并随时间向基线（0.0 / 0.5）回归；手动修改立即生效。心情为机器人全局状态，不区分会话。
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.rows { display: flex; flex-direction: column; gap: 8px; margin-bottom: 16px; }
.mood-row { display: flex; align-items: center; gap: 12px; }
.label { font-size: var(--font-13); color: var(--text-2); width: 80px; }
.value { font-size: 20px; font-family: var(--font-mono); }
.field { display: flex; flex-direction: column; gap: 6px; margin-bottom: 14px; }
.field label { font-size: var(--font-13); color: var(--text-2); }
.actions { display: flex; gap: 8px; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-top: 12px; }
</style>
