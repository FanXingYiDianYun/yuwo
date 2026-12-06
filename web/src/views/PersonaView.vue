<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { Sparkles } from 'lucide-vue-next'
import { getPersona, putPersona } from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'

const router = useRouter()
const content = ref('')
const original = ref('')
const loading = ref(true)
const saving = ref(false)

const charCountText = computed(() => `${[...content.value].length} 字符`)
const dirty = computed(() => content.value !== original.value)

async function load() {
  loading.value = true
  try {
    const r = await getPersona()
    content.value = r.content
    original.value = r.content
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

async function save() {
  saving.value = true
  try {
    await putPersona(content.value)
    original.value = content.value
    toast('已保存')
  } catch { /* toast 已提示 */ } finally {
    saving.value = false
  }
}

onMounted(load)
</script>

<template>
  <div class="persona-view">
    <div class="head">
      <div class="eyebrow">PERSONA</div>
      <h1 class="page-title">人<span class="title-gradient">格</span></h1>
      <button class="btn btn-secondary wizard-entry" @click="router.push('/persona/wizard')">
        <Sparkles :size="14" /> 用 AI 娘向导生成
      </button>
    </div>
    <div class="card reveal" :style="{ '--d': '80ms' }">
      <div class="card-title">人格卡</div>
      <div class="hint">人格卡全文将作为系统提示词注入每次对话，保存后对新消息立即生效。</div>
      <FormField label="人格卡内容">
        <textarea v-model="content" class="input persona-input" :disabled="loading" />
      </FormField>
      <div class="footer">
        <span class="count">{{ charCountText }}</span>
        <button class="btn btn-primary" :disabled="!dirty || saving" @click="save">保存</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.persona-view { display: flex; flex-direction: column; gap: 12px; }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 0; }
.head { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
.wizard-entry { margin-left: auto; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; }
.persona-input {
  min-height: 320px;
  height: auto;
  font-size: 14px;
  padding: 10px;
  resize: vertical;
}
.footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 12px;
}
.count { font-size: var(--font-12); color: var(--text-2); }
</style>
