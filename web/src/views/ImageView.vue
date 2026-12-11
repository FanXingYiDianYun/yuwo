<script setup lang="ts">
// UI-3f §2.3 三卡重构：卡0 当前生效（只读，镜像后端 resolve_image_endpoint 优先序，
// §2.1：绑定命中时模型 = binding.image_model（非空）→ 供应商 models 首项；cfg.image_gen_model 不生效）
// + 卡1 行为参数（≤6 控件）+ 卡2 直连回退（高级折叠，模型字段落点按 §2.1e）
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { getConfig, getProviderBindings, getProviders, putConfig, testImage, type ConfigView, type Provider, type ProviderBindings } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'

const router = useRouter()
const loaded = ref(false)

// ---------- 卡0 当前生效：镜像 resolve_image_endpoint（imagegen.rs:29-67） ----------
const bindings = ref<ProviderBindings | null>(null)
const providers = ref<Provider[]>([])
const cfg = ref<ConfigView | null>(null)

type ModelSource = '绑定' | '供应商默认' | '覆盖' | '直连'
interface Effective {
  source: ModelSource
  name: string          // 供应商名 / 直连描述
  endpoint: string     // 端点 host（脱敏展示，无 key）
  model: string
  hasKey: boolean
}

const effective = computed<Effective>(() => {
  const c = cfg.value
  if (!c) return { source: '直连', name: '（未加载）', endpoint: '', model: '', hasKey: false }
  const binding = bindings.value?.image?.trim() ?? ''
  if (binding) {
    const p = providers.value.find((x) => x.id === binding)
    if (p) {
      // 绑定命中（§2.1：binding.image_model 非空 → 绑定；否则供应商 models 首项；cfg.image_gen_model 不生效）
      const boundModel = bindings.value?.image_model?.trim() ?? ''
      const providerModel = (p.models ?? []).map((m) => m.trim()).find((m) => m !== '') ?? ''
      const model = boundModel || providerModel
      const source: ModelSource = boundModel ? '绑定' : '供应商默认'
      const host = p.base_url ? new URL(p.base_url).host : '(未设)'
      return { source, name: p.name, endpoint: host, model: model || '(端点默认)', hasKey: p.has_api_key === true }
    }
  }
  // 绑定缺失/漂移 → 直连分支
  if (c.image_gen_base_url.trim()) {
    const host = c.image_gen_base_url ? new URL(c.image_gen_base_url).host : '(未设)'
    return { source: '覆盖', name: '手动端点（直连）', endpoint: host, model: c.image_gen_model.trim() || '(端点默认)', hasKey: c.has_llm_api_key }
  }
  const host = c.llm_base_url ? new URL(c.llm_base_url).host : '(未设)'
  return { source: '直连', name: `跟随 LLM 端点（${host}）`, endpoint: host, model: c.image_gen_model.trim() || '(端点默认)', hasKey: c.has_llm_api_key }
})

const keyLabel = computed(() => (effective.value.hasKey ? 'key ✓' : 'key ✗'))
const boundActive = computed(() => effective.value.source === '绑定' || effective.value.source === '供应商默认')

// ---------- 卡1 行为参数 ----------
const genEnabled = ref(true)
const size = ref('')
const savedSize = ref('')
const testing = ref(false)
const result = ref<{ ok: boolean; text: string } | null>(null)
const dirty = computed(() => size.value !== savedSize.value)

async function load() {
  try {
    const [b, ps] = await Promise.all([getProviderBindings(), getProviders()])
    bindings.value = b
    providers.value = ps.items
  } catch { /* 卡0 直连兜底，不阻塞 */ }
  try {
    const c = await getConfig()
    cfg.value = c
    genEnabled.value = c.image_gen_enabled
    size.value = c.image_gen_size
    savedSize.value = c.image_gen_size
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
    genEnabled.value = old
  }
}

async function save() {
  try {
    const c = await putConfig({ image_gen_size: size.value })
    size.value = c.image_gen_size
    savedSize.value = c.image_gen_size
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function testGen() {
  testing.value = true
  result.value = null
  try {
    const r = await testImage('一只简单的猫')
    const path = boundActive.value ? `走 ${effective.value.name}` : '走直连端点'
    if (r.ok) result.value = { ok: true, text: `生成成功，图片 ${r.bytes} 字节（${path}；未发送 QQ）` }
    else result.value = { ok: false, text: `生成失败（${path}）：${r.error || '未知错误'}` }
  } catch { result.value = { ok: false, text: '请求失败（toast 已提示）' } } finally {
    testing.value = false
  }
}

// ---------- 卡2 直连回退（高级，折叠；§2.1e：绑定命中时 cfg.image_gen_model 不生效，模型字段落点在此并如实标注） ----------
const fbBase = ref('')
const fbModel = ref('')
const savedFb = ref({ base: '', model: '' })
const fbDirty = computed(() => fbBase.value !== savedFb.value.base || fbModel.value !== savedFb.value.model)
const fbBadge = computed(() => (boundActive.value ? '未生效（已绑定供应商）' : '当前生效'))
function onLoadedFb() {
  fbBase.value = cfg.value?.image_gen_base_url ?? ''
  fbModel.value = cfg.value?.image_gen_model ?? ''
  savedFb.value = { base: fbBase.value, model: fbModel.value }
}

async function saveFb() {
  try {
    const c = await putConfig({ image_gen_base_url: fbBase.value, image_gen_model: fbModel.value })
    cfg.value = c
    fbBase.value = c.image_gen_base_url
    fbModel.value = c.image_gen_model
    savedFb.value = { base: c.image_gen_base_url, model: c.image_gen_model }
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

onMounted(() => { load().then(onLoadedFb) })
</script>

<template>
  <!-- UI-3g Z4：根容器统一 .page-stack（纵向 flex gap 12px、卡 padding 16px），与语音页同一布局 -->
  <div class="page-stack">
    <div class="head"><div class="eyebrow">IMAGE · GEN</div><h1 class="page-title">生图</h1></div>

    <!-- 卡0：当前生效（只读；镜像后端解析结果，模型来源标签与最终优先序一致） -->
    <div class="card reveal d1">
      <div class="card-title-row">
        <div class="card-title">当前生效</div>
        <span :class="['chip', boundActive ? 'chip-ok' : '']">{{ effective.name }} · 模型 {{ effective.source }}</span>
      </div>
      <div class="route-line">
        端点 {{ effective.endpoint || '(未设)' }} · 模型 {{ effective.model }} · {{ keyLabel }}
      </div>
      <div v-if="boundActive" class="route-detail">
        绑定命中时模型按绑定优先序（绑定 image_model → 供应商默认）；下方「直连回退」的模型字段此时不生效。
      </div>
      <div class="bind-row">
        <span class="hint">供应商 / 模型 / 端点选择的唯一入口在模型接入页（本页为行为参数）。</span>
        <button class="btn btn-link" @click="router.push('/system/model')">去模型接入</button>
      </div>
    </div>

    <!-- 卡1：行为参数（控件 = 开关1 + 尺寸1 + 保存1 + 测试1 = 4 ≤6） -->
    <div class="card reveal d2">
      <div class="card-title-row">
        <div class="card-title">行为参数</div>
        <span class="switch-wrap">
          <span class="switch-label">生图开关</span>
          <ToggleSwitch v-if="loaded" :model-value="genEnabled" @update:model-value="toggleEnabled" />
        </span>
      </div>
      <FormField label="尺寸" help="如 1024x1024、512x512，以端点支持为准">
        <input v-model="size" class="input" placeholder="1024x1024" :disabled="!loaded" />
      </FormField>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
        <button class="btn btn-secondary" :disabled="testing" @click="testGen">测试生成</button>
      </div>
      <div v-if="result" class="result-line" :class="{ bad: !result.ok }">{{ result.text }}</div>
    </div>

    <!-- 卡2：直连回退（高级，折叠；徽标语义：无绑定=当前生效 / 有绑定=未生效） -->
    <details class="card reveal d3 advanced">
      <summary class="card-title-row summary">
        <div class="card-title">直连回退（手动端点）</div>
        <span :class="['chip', fbBadge === '当前生效' ? 'chip-ok' : 'chip-warn']">{{ fbBadge }}</span>
      </summary>
      <div class="fb-body">
        <FormField label="端点地址" help="OpenAI 兼容 /v1/images/generations 的基址；绑定生图供应商时优先使用绑定，此处为未绑定时的手动覆盖">
          <input v-model="fbBase" class="input" placeholder="留空跟随模型端点" :disabled="!loaded" />
        </FormField>
        <FormField label="模型名" help="绑定命中时的模型覆盖位（§2.1：绑定命中时此处不生效，绑定 image_model / 供应商默认优先）；未绑定时为直连端点模型，留空则端点默认">
          <input v-model="fbModel" class="input" placeholder="留空使用端点默认模型" :disabled="!loaded" />
        </FormField>
        <div class="actions">
          <button class="btn btn-primary" :disabled="!fbDirty" @click="saveFb">保存</button>
        </div>
      </div>
    </details>

    <div class="card reveal d4">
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
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin-bottom: 12px;
}
.route-line { font-size: var(--font-14); font-weight: 600; margin-bottom: 4px; }
.route-detail { font-size: var(--font-13); color: var(--text-2); margin-bottom: 8px; }
.bind-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.actions { display: flex; gap: 8px; margin-top: 4px; }
.result-line { margin-top: 10px; font-size: var(--font-13); color: var(--ok); }
.result-line.bad { color: var(--danger); }
.hint { font-size: var(--font-13); color: var(--text-2); }
.advanced summary { cursor: pointer; list-style: none; }
.advanced summary::-webkit-details-marker { display: none; }
.fb-body { padding-top: 4px; }
</style>
