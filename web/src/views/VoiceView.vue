<script setup lang="ts">
// UI-3f §2.2 三卡重构：卡0 当前生效（只读，镜像后端 resolve_tts_route 优先序）+
// 卡1 行为参数（≤6 控件）+ 卡2 直连回退（高级折叠，徽标语义与最终优先序一致）
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { getConfig, getProviderBindings, getProviders, putConfig, testVoice, type ConfigView, type Provider, type ProviderBindings } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'

const router = useRouter()
const loaded = ref(false)

// ---------- 卡0 当前生效：镜像后端 resolve_tts_route（tts_route.rs:35-59） ----------
// binding.tts 空或 builtin-edge-tts → 内置；命中 supports_tts 供应商 → 供应商
//（音色 = binding.tts_voice 非空用之，否则供应商默认）；绑定漂移（供应商不存在 / 未标注 supports_tts）→ 回落内置。
const BUILTIN_TTS_ID = 'builtin-edge-tts'
const DEFAULT_TTS_VOICE_ID = 'default' // 与后端 DEFAULT_TTS_VOICE_ID 对齐（音色未设时端点默认）
const bindings = ref<ProviderBindings | null>(null)
const providers = ref<Provider[]>([])
const cfg = ref<ConfigView | null>(null)

const ttsBinding = computed(() => bindings.value?.tts?.trim() ?? '')
const ttsProvider = computed(() => {
  if (!ttsBinding.value || ttsBinding.value === BUILTIN_TTS_ID) return null
  const p = providers.value.find((x) => x.id === ttsBinding.value)
  if (!p) return null // 绑定漂移 → 后端回落内置（同 warn）
  if (p.supports_tts !== true) return null
  return p
})
const routeKind = computed<'builtin' | 'provider'>(() => (ttsProvider.value ? 'provider' : 'builtin'))
const effectiveVoice = computed(() =>
  routeKind.value === 'provider'
    ? bindings.value?.tts_voice?.trim() || DEFAULT_TTS_VOICE_ID
    : cfg.value?.voice_voice?.trim() || '(未设)',
)
const effectiveRate = computed(() => cfg.value?.voice_rate?.trim() || '(未设)')
const routeLine = computed(() =>
  routeKind.value === 'provider'
    ? `供应商 ${ttsProvider.value!.name} · 端点 ${ttsProvider.value!.base_url || '(未设)'} · 音色 ${effectiveVoice.value}`
    : `内置 Edge TTS · 音色 ${effectiveVoice.value}`,
)
const routeDetail = computed(() => `语速 ${effectiveRate.value} · 风格指令（默认）${cfg.value?.tts_style_default?.trim() ? `「${cfg.value!.tts_style_default.trim()}」` : '（未设）'}`)

// ---------- 卡1 行为参数 ----------
const voiceEnabled = ref(true)
const chatVoiceProb = ref('0')
const savedChatVoiceProb = ref('0')
const styleDefault = ref('')
const savedStyleDefault = ref('')
const styleTest = ref('')
const testing = ref(false)
const testResult = ref<{ ok: boolean; text: string } | null>(null)
const dirty = computed(
  () => String(chatVoiceProb.value) !== savedChatVoiceProb.value || styleDefault.value !== savedStyleDefault.value,
)

async function load() {
  try {
    const [b, ps] = await Promise.all([getProviderBindings(), getProviders()])
    bindings.value = b
    providers.value = ps.items
  } catch { /* 卡0 留默认提示，不阻塞本页 */ }
  try {
    const c = await getConfig()
    cfg.value = c
    voiceEnabled.value = c.voice_enabled
    chatVoiceProb.value = String(c.chat_voice_probability)
    savedChatVoiceProb.value = String(c.chat_voice_probability)
    styleDefault.value = c.tts_style_default
    savedStyleDefault.value = c.tts_style_default
    loaded.value = true
  } catch { /* toast 已提示 */ }
}

async function toggleEnabled(v: boolean) {
  const old = voiceEnabled.value
  voiceEnabled.value = v
  try {
    await putConfig({ voice_enabled: v })
    toast('已保存')
  } catch {
    voiceEnabled.value = old // 回滚
  }
}

async function save() {
  const raw = String(chatVoiceProb.value).trim()
  const parsed = raw === '' ? 0 : Math.round(Number(raw))
  const n = Math.min(100, Math.max(0, Number.isFinite(parsed) ? parsed : 0))
  chatVoiceProb.value = String(n)
  try {
    const c = await putConfig({ chat_voice_probability: n, tts_style_default: styleDefault.value })
    chatVoiceProb.value = String(c.chat_voice_probability)
    savedChatVoiceProb.value = String(c.chat_voice_probability)
    styleDefault.value = c.tts_style_default
    savedStyleDefault.value = c.tts_style_default
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function tryListen() {
  testing.value = true
  testResult.value = null
  try {
    const r = await testVoice('你好呀，我是鱼窝', styleTest.value)
    const route = routeKind.value === 'provider' ? `走 ${ttsProvider.value!.name}` : '走内置 Edge TTS'
    if (r.ok) testResult.value = { ok: true, text: `合成成功，音频 ${r.bytes} 字节（${route}；未发送 QQ）` }
    else testResult.value = { ok: false, text: `合成失败（${route}）：${r.error || '未知错误'}` }
  } catch { testResult.value = { ok: false, text: '请求失败（toast 已提示）' } } finally {
    testing.value = false
  }
}

// ---------- 卡2 直连回退（内置 Builtin 语义：voice_voice + voice_rate） ----------
const fallbackVoice = ref('')
const fallbackRate = ref('')
const savedFallback = ref({ voice: '', rate: '' })
const fallbackDirty = computed(() => fallbackVoice.value !== savedFallback.value.voice || fallbackRate.value !== savedFallback.value.rate)
const fallbackBadge = computed(() =>
  routeKind.value === 'provider' ? '未生效（已绑定供应商）' : '当前生效',
)
function onLoadedFallback() {
  fallbackVoice.value = cfg.value?.voice_voice ?? ''
  fallbackRate.value = cfg.value?.voice_rate ?? ''
  savedFallback.value = { voice: fallbackVoice.value, rate: fallbackRate.value }
}

async function saveFallback() {
  try {
    const c = await putConfig({ voice_voice: fallbackVoice.value, voice_rate: fallbackRate.value })
    cfg.value = c
    fallbackVoice.value = c.voice_voice
    fallbackRate.value = c.voice_rate
    savedFallback.value = { voice: c.voice_voice, rate: c.voice_rate }
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

onMounted(() => { load().then(onLoadedFallback) })
</script>

<template>
  <div class="page-stack">
    <div class="head"><div class="eyebrow">VOICE · TTS</div><h1 class="page-title">语音</h1></div>

    <!-- 卡0：当前生效（只读；镜像后端解析结果，徽标语义与优先序一致） -->
    <div class="card reveal d1">
      <div class="card-title-row">
        <div class="card-title">当前生效</div>
        <span :class="['chip', routeKind === 'provider' ? 'chip-ok' : '']">
          {{ routeKind === 'provider' ? `供应商 ${ttsProvider!.name}` : '内置 Edge TTS' }}
        </span>
      </div>
      <div v-if="loaded && ttsBinding && ttsProvider === null" class="route-fallback-hint">
        绑定「{{ ttsBinding }}」漂移（供应商不存在或未标注支持 TTS）→ 已回落内置 Edge TTS（与后端同口径）
      </div>
      <div class="route-line">{{ routeLine }}</div>
      <div class="route-detail">{{ routeDetail }}</div>
      <div class="bind-row">
        <span class="hint">音色 / 端点 / 供应商选择的唯一入口在模型接入页（本页为行为参数）。</span>
        <button class="btn btn-link" @click="router.push('/system/model')">去模型接入</button>
      </div>
    </div>

    <!-- 卡1：行为参数（控件 = 开关1 + 概率1 + 默认风格1 + 本次风格1 + 保存1 + 试听1 = 6） -->
    <div class="card reveal d2">
      <div class="card-title-row">
        <div class="card-title">行为参数</div>
        <span class="switch-wrap">
          <span class="switch-label">语音开关</span>
          <ToggleSwitch v-if="loaded" :model-value="voiceEnabled" @update:model-value="toggleEnabled" />
        </span>
      </div>
      <FormField label="聊天语音概率" help="普通聊天回复转为语音条的概率（%）；0 = 关闭（默认）。命中时整条回复合成为一条语音，模型先判定语气再合成；合成失败自动降级为文字。">
        <input v-model="chatVoiceProb" class="input" type="number" min="0" max="100" step="1" :disabled="!loaded" />
      </FormField>
      <FormField label="风格指令（默认）" help="发给支持风格指令的 TTS 供应商（breezeblue instructions，中文短语如「温柔一点」）；/voice、面板测试与聊天语音共用此默认；模型当轮语气标记优先；内置 Edge TTS 自动忽略。">
        <input v-model="styleDefault" class="input" placeholder="留空 = 无风格指令" :disabled="!loaded" />
      </FormField>
      <FormField label="风格指令（本次试听）" help="仅本次试听生效，留空用上方默认">
        <input v-model="styleTest" class="input" placeholder="留空 = 用默认" />
      </FormField>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
        <button class="btn btn-secondary" :disabled="testing" @click="tryListen">试听</button>
      </div>
      <div v-if="testResult" class="test-result" :class="{ bad: !testResult.ok }">{{ testResult.text }}</div>
    </div>

    <!-- 卡2：直连回退（高级，折叠；徽标语义：无绑定=当前生效 / 有绑定=未生效） -->
    <details class="card reveal d3 advanced">
      <summary class="card-title-row summary">
        <div class="card-title">直连回退（内置 Edge TTS）</div>
        <span :class="['chip', fallbackBadge === '当前生效' ? 'chip-ok' : 'chip-warn']">{{ fallbackBadge }}</span>
      </summary>
      <div class="fb-body">
        <FormField label="音色" help="Edge TTS 音色名，常用 zh-CN-XiaoxiaoNeural、zh-CN-YunxiNeural、zh-CN-YunyangNeural；Provider 路由下仅内置生效">
          <input v-model="fallbackVoice" class="input" placeholder="zh-CN-XiaoxiaoNeural" :disabled="!loaded" />
        </FormField>
        <FormField label="语速" help="+0% 至 +100% 加快，-50% 减慢（内置原样透传；供应商路由换算为 speed 倍率）">
          <input v-model="fallbackRate" class="input" placeholder="+0%" :disabled="!loaded" />
        </FormField>
        <div class="actions">
          <button class="btn btn-primary" :disabled="!fallbackDirty" @click="saveFallback">保存</button>
        </div>
      </div>
    </details>

    <div class="card reveal d4">
      <div class="card-title">语音输入</div>
      <div class="hint">
        收到语音消息时，将使用 QQ 官方转写文本作为消息内容进入正常对话流程，与文字消息同等处理。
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
.route-detail { font-size: var(--font-13); color: var(--text-2); margin-bottom: 10px; }
.route-fallback-hint {
  font-size: var(--font-12);
  color: var(--warn);
  margin-bottom: 8px;
}
.bind-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.actions { display: flex; gap: 8px; margin-top: 4px; }
.test-result { margin-top: 10px; font-size: var(--font-13); color: var(--ok); }
.test-result.bad { color: var(--danger); }
.hint { font-size: var(--font-13); color: var(--text-2); }
/* UI-3g Z4：删 .advanced margin-top（与 page-stack flex gap 12px 叠加成 16px 不均）；间距统一由容器 gap 承担 */
.advanced summary { cursor: pointer; list-style: none; }
.advanced summary::-webkit-details-marker { display: none; }
.fb-body { padding-top: 4px; }
</style>
