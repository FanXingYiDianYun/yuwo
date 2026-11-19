<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { getConfig, testLlm, putConfig, type ConfigView, type LlmTestResult } from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'

const cfg = ref<ConfigView | null>(null)
const baseUrl = ref('')
const model = ref('')
const apiKey = ref('')
const testing = ref(false)
const testResult = ref<LlmTestResult | null>(null)

const dirty = computed(() => {
  if (!cfg.value) return false
  return baseUrl.value !== cfg.value.llm_base_url || model.value !== cfg.value.llm_model || apiKey.value !== ''
})

async function load() {
  try {
    cfg.value = await getConfig()
    baseUrl.value = cfg.value.llm_base_url
    model.value = cfg.value.llm_model
    apiKey.value = ''
  } catch { /* toast 已提示 */ }
}

async function save() {
  try {
    const patch: Record<string, string> = { llm_base_url: baseUrl.value, llm_model: model.value }
    if (apiKey.value !== '') patch.llm_api_key = apiKey.value
    cfg.value = await putConfig(patch)
    apiKey.value = ''
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function runTest() {
  testing.value = true
  testResult.value = null
  try {
    testResult.value = await testLlm()
  } catch { /* toast 已提示 */ } finally {
    testing.value = false
  }
}

onMounted(load)
</script>

<template>
  <div>
    <h1 class="page-title">模型</h1>
    <div class="card">
      <FormField label="Base URL" help="OpenAI 兼容端点（尾斜杠自动归一化）">
        <input v-model="baseUrl" class="input" />
      </FormField>
      <FormField label="模型名">
        <input v-model="model" class="input" />
      </FormField>
      <FormField label="API Key" help="留空不修改">
        <input v-model="apiKey" type="password" class="input" placeholder="留空不修改" />
      </FormField>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
        <button class="btn btn-secondary" :disabled="testing" @click="runTest">测试连通</button>
      </div>
      <div v-if="testResult" class="result" :class="{ bad: !testResult.ok }">
        <template v-if="testResult.ok">
          连通正常：{{ testResult.model }} · {{ testResult.latency_ms }}ms · {{ testResult.reply_preview }}
        </template>
        <template v-else>失败：{{ testResult.error }}</template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.actions { display: flex; gap: 8px; }
.result {
  margin-top: 12px;
  font-size: var(--font-13);
  color: var(--text-2);
}
.result.bad { color: var(--danger); }
</style>
