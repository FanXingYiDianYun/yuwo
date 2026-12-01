<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Plus, Trash2 } from 'lucide-vue-next'
import {
  getConfig,
  getProviderBindings,
  getProviders,
  importProviders,
  putConfig,
  putProviderBindings,
  saveProviders,
  testLlm,
  testProvider,
  type Provider,
} from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'

const providers = ref<Provider[]>([])
const bindings = ref<{
  llm: string
  image: string
  tts: string
  tts_voice: string
  vision: string
  llm_model: string
  image_model: string
  vision_model: string
}>({
  llm: '',
  image: '',
  tts: '',
  tts_voice: '',
  vision: '',
  llm_model: '',
  image_model: '',
  vision_model: '',
})
const loading = ref(true)
const dirty = ref(false)
const testingId = ref('')
const testResult = ref<{ id: string; ok: boolean; text: string } | null>(null)
// W 轮：流式输出开关（实验特性，默认关；乐观更新 + 失败回滚）
const streamOn = ref(false)
const streamLoaded = ref(false)

function touch() {
  dirty.value = true
}

async function load() {
  loading.value = true
  try {
    const [items, b, cfg] = await Promise.all([getProviders(), getProviderBindings(), getConfig()])
    providers.value = items.items
    bindings.value = {
      llm: b.llm,
      image: b.image,
      tts: b.tts,
      tts_voice: b.tts_voice ?? '',
      vision: b.vision ?? '',
      llm_model: b.llm_model ?? '',
      image_model: b.image_model ?? '',
      vision_model: b.vision_model ?? '',
    }
    streamOn.value = cfg.llm_stream_enabled
    dirty.value = false
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
    streamLoaded.value = true
  }
}

async function toggleStream(v: boolean) {
  const old = streamOn.value
  streamOn.value = v
  try {
    await putConfig({ llm_stream_enabled: v })
    toast(v ? '流式输出已开启' : '流式输出已关闭')
  } catch {
    streamOn.value = old // 回滚
  }
}

function setModels(p: Provider, e: Event) {
  const raw = (e.target as HTMLInputElement).value
  p.models = raw.split(/[，,]/).map((x) => x.trim()).filter((x) => x !== '')
  touch()
}

async function addProvider() {
  const id = `provider-${providers.value.length + 1}-${Date.now() % 10000}`
  providers.value = [
    ...providers.value,
    { id, name: '新供应商', base_url: '', api_key: '', context_window: 0, vision: false, supports_image_gen: false, supports_tts: false },
  ]
  touch()
}

async function removeProvider(idx: number) {
  const p = providers.value[idx]
  if (p.id === 'builtin-edge-tts') {
    toast('内置 Edge TTS 供应商不可删除', false)
    return
  }
  providers.value = providers.value.filter((_, i) => i !== idx)
  touch()
}

async function save() {
  try {
    await saveProviders(providers.value)
    await load()
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function saveBindings() {
  try {
    await putProviderBindings({
      llm: bindings.value.llm,
      image: bindings.value.image,
      vision: bindings.value.vision,
      tts: bindings.value.tts,
      tts_voice: bindings.value.tts_voice,
      llm_model: bindings.value.llm_model,
      image_model: bindings.value.image_model,
      vision_model: bindings.value.vision_model,
    })
    await load()
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function runTest() {
  try {
    const r = await testLlm()
    if (r.ok) toast(`连通正常：${r.model} · ${r.latency_ms}ms`)
    else toast(`失败：${r.error}`, false)
  } catch { /* toast 已提示 */ }
}

function modelsOf(id: string): string[] {
  return providers.value.find((p) => p.id === id)?.models ?? []
}

function badgeOf(id: string): string[] {
  const badges: string[] = []
  if (bindings.value.llm === id) badges.push('对话')
  if (bindings.value.image === id) badges.push('生图')
  if (bindings.value.vision === id) badges.push('识图')
  if (bindings.value.tts === id) badges.push('语音')
  return badges
}

async function runProviderTest(p: Provider) {
  testingId.value = p.id
  testResult.value = null
  try {
    const r = await testProvider(p.id)
    testResult.value = r.ok
      ? { id: p.id, ok: true, text: `连通正常 · ${r.latency_ms}ms` }
      : { id: p.id, ok: false, text: r.error || '测试失败' }
  } catch { /* toast 已提示 */ } finally {
    testingId.value = ''
  }
}

async function exportProviders() {
  window.open('/api/providers/export')
}

async function onImportFile(e: Event) {
  const file = (e.target as HTMLInputElement).files?.[0]
  if (!file) return
  try {
    const text = await file.text()
    const parsed = JSON.parse(text)
    const items = Array.isArray(parsed?.items) ? parsed.items : null
    if (!items) {
      toast('导入文件格式不正确（缺少 items）', false)
      return
    }
    const r = await importProviders(items)
    toast(`已导入 ${r.items} 个供应商`)
    await load()
  } catch (err) {
    toast(`导入失败：${String(err)}`, false)
  } finally {
    (e.target as HTMLInputElement).value = ''
  }
}

const llmCandidates = computed(() => providers.value)
const imageCandidates = computed(() => providers.value.filter((p) => p.supports_image_gen))
const visionCandidates = computed(() => providers.value.filter((p) => p.vision))
// 第一项硬编码 "Edge TTS（内置）"，候选排除 builtin 行本身（避免重复项；规格意图 = 内置 + 第三方 supports_tts）
const ttsCandidates = computed(() => providers.value.filter((p) => p.supports_tts && p.id !== 'builtin-edge-tts'))

onMounted(load)
</script>

<template>
  <div>
    <h1 class="page-title">模型</h1>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title-row">
        <div class="card-title">供应商</div>
        <div style="display: flex; gap: 8px">
          <button class="btn btn-secondary" @click="exportProviders">导出</button>
          <label class="btn btn-secondary" style="cursor: pointer">
            导入
            <input type="file" accept="application/json" style="display: none" @change="onImportFile" />
          </label>
          <button class="btn btn-secondary" @click="addProvider">
            <Plus :size="14" style="margin-right: 4px" />新增
          </button>
        </div>
      </div>
      <div class="hint" style="margin-bottom: 12px">
        供应商 = OpenAI 兼容端点（base_url + api_key）。可标注上下文窗口与是否视觉模型；supports_image_gen 为 true 才可被生图绑定。内置 Edge TTS 供应商不可删除。
      </div>

      <div v-for="(p, idx) in providers" :key="p.id" class="provider-row">
        <div class="provider-head">
          <span class="badges">
            <span v-for="b in badgeOf(p.id)" :key="b" class="badge">{{ b }}</span>
          </span>
          <button class="btn btn-secondary small" :disabled="testingId === p.id" @click="runProviderTest(p)">
            {{ testingId === p.id ? '测试中…' : '测试' }}
          </button>
        </div>
        <div v-if="testResult && testResult.id === p.id" class="test-line" :class="{ bad: !testResult.ok }">
          {{ testResult.text }}
        </div>
        <div class="provider-grid">
          <FormField label="ID">
            <input v-model="p.id" class="input" :disabled="p.id === 'builtin-edge-tts'" @input="touch" />
          </FormField>
          <FormField label="名称">
            <input v-model="p.name" class="input" @input="touch" />
          </FormField>
          <FormField label="Base URL">
            <input v-model="p.base_url" class="input" placeholder="https://api.example.com" @input="touch" />
          </FormField>
          <FormField label="API Key" help="留空不修改">
            <input v-model="p.api_key" type="password" class="input" :placeholder="p.has_api_key ? '已设置（留空不修改）' : ''" @input="touch" />
          </FormField>
          <FormField label="上下文窗口">
            <input v-model.number="p.context_window" type="number" class="input" @input="touch" />
          </FormField>
          <div class="check-row">
            <label class="check"><input v-model="p.vision" type="checkbox" @change="touch" /> 视觉模型</label>
            <label class="check"><input v-model="p.supports_image_gen" type="checkbox" @change="touch" /> 支持生图</label>
            <label class="check"><input v-model="p.supports_tts" type="checkbox" @change="touch" /> 支持TTS</label>
          </div>
          <FormField label="模型列表" help="该供应商可用的模型名，逗号分隔（对话与生图模型都列在此处，绑定时报具体型号）">
            <input class="input" :value="(p.models ?? []).join(', ')" @change="setModels(p, $event)" />
          </FormField>
        </div>
        <button class="btn btn-danger-outline small" @click="removeProvider(idx)">
          <Trash2 :size="13" style="margin-right: 4px" />删除
        </button>
      </div>

      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="save">保存供应商</button>
      </div>
    </div>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title">模型绑定</div>
      <div class="hint" style="margin-bottom: 12px">
        对话（LLM）、生图、识图（表情描述）与语音（TTS）分别绑定到哪个供应商；语音默认内置 Edge TTS（微软免费端点，无需密钥），可绑定标注了「支持TTS」的第三方供应商（如 breezeblue）。
      </div>
      <div class="bind-grid">
        <FormField label="对话供应商（LLM）">
          <select v-model="bindings.llm" class="input" @change="touch">
            <option value="">（未绑定）</option>
            <option v-for="p in llmCandidates" :key="p.id" :value="p.id">{{ p.name }}（{{ p.id }}）</option>
          </select>
        </FormField>
        <FormField label="对话模型名">
          <select v-model="bindings.llm_model" class="input" @change="touch">
            <option value="">（端点默认）</option>
            <option v-for="m in modelsOf(bindings.llm)" :key="m" :value="m">{{ m }}</option>
          </select>
        </FormField>
        <FormField label="生图供应商">
          <select v-model="bindings.image" class="input" @change="touch">
            <option value="">（未绑定）</option>
            <option v-for="p in imageCandidates" :key="p.id" :value="p.id">{{ p.name }}（{{ p.id }}）</option>
          </select>
        </FormField>
        <FormField label="生图模型名">
          <select v-model="bindings.image_model" class="input" @change="touch">
            <option value="">（端点默认）</option>
            <option v-for="m in modelsOf(bindings.image)" :key="m" :value="m">{{ m }}</option>
          </select>
        </FormField>
        <FormField label="视觉供应商（识图/表情描述）">
          <select v-model="bindings.vision" class="input" @change="touch">
            <option value="">（未绑定）</option>
            <option v-for="p in visionCandidates" :key="p.id" :value="p.id">{{ p.name }}（{{ p.id }}）</option>
          </select>
        </FormField>
        <FormField label="视觉模型名">
          <select v-model="bindings.vision_model" class="input" @change="touch">
            <option value="">（端点默认）</option>
            <option v-for="m in modelsOf(bindings.vision)" :key="m" :value="m">{{ m }}</option>
          </select>
        </FormField>
        <FormField label="TTS">
          <select v-model="bindings.tts" class="input" @change="touch">
            <option value="builtin-edge-tts">Edge TTS（内置）</option>
            <option v-for="p in ttsCandidates" :key="p.id" :value="p.id">{{ p.name }}（{{ p.id }}）</option>
          </select>
        </FormField>
        <FormField label="TTS 音色 ID" help="仅第三方 TTS 供应商使用；留空使用默认音色 voc_22b2x26tw9sj">
          <input v-model="bindings.tts_voice" class="input" placeholder="留空 = 默认音色" @input="touch" />
        </FormField>
      </div>
      <div class="stream-row" v-if="streamLoaded">
        <span class="switch-wrap">
          <span class="switch-label">流式输出（实验）</span>
          <ToggleSwitch :model-value="streamOn" @update:model-value="toggleStream" />
        </span>
        <span class="hint">开启后回复以 SSE 流式生成，第一条气泡在分条完成时立即送达（无需等全文生成完）。默认关闭；端点不支持流式时自动回落非流式。</span>
      </div>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="saveBindings">保存绑定</button>
        <button class="btn btn-secondary" @click="runTest">测试对话连通</button>
      </div>
    </div>

    <div class="card">
      <div class="card-title">旧版直连配置（兼容）</div>
      <div class="hint">
        当前对话/生图的 base_url 与 key 若在下方填写，会直接写入全局配置；推荐改用上方供应商与绑定管理。此表单保留兼容。
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; }
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}
.hint { font-size: var(--font-13); color: var(--text-2); }
.provider-row {
  border: 1px solid var(--border);
  border-radius: 8px;
  padding: 12px;
  margin-bottom: 10px;
}
.provider-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}
.badges { display: flex; gap: 6px; }
.badge {
  font-size: var(--font-12);
  color: var(--text-2);
  border: 1px solid var(--border);
  border-radius: 999px;
  padding: 1px 8px;
}
.test-line { font-size: var(--font-12); color: var(--ok); margin-bottom: 8px; }
.test-line.bad { color: var(--danger); }
.provider-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 0 16px;
}
.bind-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 0 16px;
}
.check-row { display: flex; gap: 16px; align-items: center; padding-top: 26px; }
.check { font-size: var(--font-13); color: var(--text-2); display: flex; align-items: center; gap: 6px; }
.stream-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid var(--border);
}
.stream-row .switch-wrap { display: flex; align-items: center; gap: 8px; }
.stream-row .switch-label { font-size: var(--font-13); font-weight: 600; }
.actions { display: flex; gap: 8px; margin-top: 10px; }
</style>
