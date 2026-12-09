<script setup lang="ts">
// UI-3e D4 3.3：与 VoiceView 对称——只读「当前绑定」chip（来自 bindings+providers）+「去模型接入」链接；
// 本页无供应商下拉（端点/模型名/尺寸为手动覆盖配置，绑定命中时后端优先使用绑定），其余设置全保留。
// 绑定解析口径对齐后端 imagegen 解析：binding.image 命中供应商行 → 名 + 绑定模型（空=端点默认）。
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { getConfig, getProviderBindings, getProviders, putConfig, testImage, type ProviderBindings } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'

const router = useRouter()
const loaded = ref(false)
// ---------- 绑定 chip ----------
const bindings = ref<ProviderBindings | null>(null)
const providerNames = ref<Record<string, string>>({})
const imageBindingText = computed(() => {
  const b = bindings.value?.image?.trim() ?? ''
  if (!b) return '当前绑定：未绑定（跟随下方手动端点）'
  const name = providerNames.value[b] ?? b
  const model = bindings.value?.image_model?.trim()
  return `当前绑定：${name}${model ? ` · 模型 ${model}` : ''}`
})
const genEnabled = ref(true)
const baseUrl = ref('')
const model = ref('')
const size = ref('')
const saved = ref({ baseUrl: '', model: '', size: '' })
const testing = ref(false)
const result = ref<{ ok: boolean; text: string } | null>(null)

const dirty = computed(
  () => baseUrl.value !== saved.value.baseUrl || model.value !== saved.value.model || size.value !== saved.value.size,
)

async function load() {
  try {
    const [b, ps] = await Promise.all([getProviderBindings(), getProviders()])
    bindings.value = b
    providerNames.value = Object.fromEntries(ps.items.map((p) => [p.id, p.name]))
  } catch { /* chip 留空不阻塞本页 */ }
  try {
    const cfg = await getConfig()
    genEnabled.value = cfg.image_gen_enabled
    baseUrl.value = cfg.image_gen_base_url
    model.value = cfg.image_gen_model
    size.value = cfg.image_gen_size
    saved.value = {
      baseUrl: cfg.image_gen_base_url,
      model: cfg.image_gen_model,
      size: cfg.image_gen_size,
    }
    loaded.value = true
  } catch { /* toast 已提示 */ }
}

async function toggleEnabled(v: boolean) {
  const old = genEnabled.value
  genEnabled.value = v
  try {
    await putConfig({ image_gen_enabled: v })
    toast('已保存')
  } catch {
    genEnabled.value = old // 回滚
  }
}

async function save() {
  try {
    const cfg = await putConfig({
      image_gen_base_url: baseUrl.value,
      image_gen_model: model.value,
      image_gen_size: size.value,
    })
    baseUrl.value = cfg.image_gen_base_url
    model.value = cfg.image_gen_model
    size.value = cfg.image_gen_size
    saved.value = {
      baseUrl: cfg.image_gen_base_url,
      model: cfg.image_gen_model,
      size: cfg.image_gen_size,
    }
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function testGen() {
  testing.value = true
  result.value = null
  try {
    const r = await testImage('一只简单的猫')
    if (r.ok) {
      result.value = { ok: true, text: `生成成功，图片 ${r.bytes} 字节（未发送 QQ）` }
    } else {
      result.value = { ok: false, text: r.error || '生成失败' }
    }
  } catch { /* toast 已提示 */ } finally {
    testing.value = false
  }
}

onMounted(load)
</script>

<template>
  <div>
    <div class="head"><div class="eyebrow">IMAGE · GEN</div><h1 class="page-title">生图</h1></div>

    <div class="card reveal d1">
      <div class="card-title-row">
        <div class="card-title">生图</div>
        <span class="switch-wrap">
          <span class="switch-label">生图开关</span>
          <ToggleSwitch v-if="loaded" :model-value="genEnabled" @update:model-value="toggleEnabled" />
        </span>
      </div>
      <!-- D4 3.3：只读绑定 chip + 去模型接入（供应商选择收口在模型接入页） -->
      <div class="bind-row">
        <span class="bind-chip"><i class="bind-dot" aria-hidden="true"></i>{{ imageBindingText }}</span>
        <button class="btn btn-link" @click="router.push('/system/model')">去模型接入</button>
      </div>

      <FormField label="端点地址" help="OpenAI 兼容 /v1/images/generations 的基址；绑定生图供应商时优先使用绑定，此处为未绑定时的手动覆盖">
        <input v-model="baseUrl" class="input" placeholder="留空跟随模型端点" />
      </FormField>

      <FormField label="模型名" help="留空时请求不含 model 字段，由端点默认模型决定">
        <input v-model="model" class="input" placeholder="留空使用端点默认模型" />
      </FormField>

      <FormField label="尺寸" help="如 1024x1024、512x512，以端点支持为准">
        <input v-model="size" class="input" placeholder="1024x1024" />
      </FormField>

      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
        <button class="btn btn-secondary" :disabled="testing" @click="testGen">测试生成</button>
      </div>
      <div v-if="result" class="result-line" :class="{ bad: !result.ok }">{{ result.text }}</div>
    </div>

    <div class="card reveal d2">
      <div class="card-title">说明</div>
      <div class="hint">
        发送 /draw 描述你想画的画面即可生成图片并发送到会话。提示词出站前会经过安全页的泄漏防护；生成的图片为二进制内容，不适用文本清洗。图片生成通常按张计费，注意端点费用。
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; }
.bind-row { display: flex; align-items: center; gap: 10px; margin-bottom: 14px; }
.bind-chip {
  display: inline-flex; align-items: center; gap: 7px;
  height: 26px; padding: 0 12px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line2);
  background: var(--bg-glass);
  color: var(--text-2);
  font-size: var(--font-12);
}
.bind-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--acc); }
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.actions { display: flex; gap: 8px; margin-top: 4px; }
.result-line { margin-top: 10px; font-size: var(--font-13); color: var(--ok); }
.result-line.bad { color: var(--danger); }
.hint { font-size: var(--font-13); color: var(--text-2); }
</style>
