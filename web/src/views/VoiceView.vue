<script setup lang="ts">
// UI-3e D4 3.3：供应商绑定收口——本页新增只读「当前绑定」chip（来自 bindings+providers）与「去模型接入」
// 链接；实测本页无供应商下拉（voice_voice/voice_rate 为内置 Edge TTS 必要配置，非绑定选择），
// 按任务书 3.3「其余设置全保留」原样不动。绑定解析口径对齐后端 resolve_tts_route：
// binding.tts 空或 builtin-edge-tts → 内置；命中 providers 行 → 供应商名（音色 = binding.tts_voice，空=默认）。
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { getConfig, getProviderBindings, getProviders, putConfig, testVoice, type ProviderBindings } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'

const router = useRouter()
const loaded = ref(false)
// ---------- 绑定 chip ----------
const bindings = ref<ProviderBindings | null>(null)
const providerNames = ref<Record<string, string>>({})
const BUILTIN_TTS_ID = 'builtin-edge-tts'
const ttsBindingText = computed(() => {
  const b = bindings.value?.tts?.trim() ?? ''
  if (!b || b === BUILTIN_TTS_ID) return '当前绑定：Edge TTS（内置）'
  const name = providerNames.value[b] ?? b
  const voice = bindings.value?.tts_voice?.trim()
  return `当前绑定：${name}${voice ? ` · 音色 ${voice}` : ''}`
})
const voiceEnabled = ref(true)
const voiceVoice = ref('')
const voiceRate = ref('')
const savedVoice = ref('')
const savedRate = ref('')
const testing = ref(false)
const testResult = ref<{ ok: boolean; text: string } | null>(null)
// X 轮：聊天语音概率 / 语音风格指令（并入语音页统一「保存」按钮，dirty 追踪）
const chatVoiceProb = ref('0')
const savedChatVoiceProb = ref('0')
const styleDefault = ref('')
const savedStyleDefault = ref('')
const styleTest = ref('')

const dirty = computed(
  () =>
    voiceVoice.value !== savedVoice.value ||
    voiceRate.value !== savedRate.value ||
    String(chatVoiceProb.value) !== savedChatVoiceProb.value ||
    styleDefault.value !== savedStyleDefault.value,
)
const voiceValid = computed(() => voiceVoice.value.trim().length > 0 && voiceRate.value.trim().length > 0)

async function load() {
  try {
    const [b, ps] = await Promise.all([getProviderBindings(), getProviders()])
    bindings.value = b
    providerNames.value = Object.fromEntries(ps.items.map((p) => [p.id, p.name]))
  } catch { /* chip 留空不阻塞本页 */ }
  try {
    const cfg = await getConfig()
    voiceEnabled.value = cfg.voice_enabled
    voiceVoice.value = cfg.voice_voice
    voiceRate.value = cfg.voice_rate
    savedVoice.value = cfg.voice_voice
    savedRate.value = cfg.voice_rate
    chatVoiceProb.value = String(cfg.chat_voice_probability)
    savedChatVoiceProb.value = String(cfg.chat_voice_probability)
    styleDefault.value = cfg.tts_style_default
    savedStyleDefault.value = cfg.tts_style_default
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
  // 聊天语音概率 clamp 0..=100（非数字回退 0）
  // 注意：type=number 的 v-model 会把输入值转成 number，String() 兜底防 .trim 崩溃
  const raw = String(chatVoiceProb.value).trim()
  const parsed = raw === '' ? 0 : Math.round(Number(raw))
  const n = Math.min(100, Math.max(0, Number.isFinite(parsed) ? parsed : 0))
  chatVoiceProb.value = String(n)
  try {
    const cfg = await putConfig({
      voice_voice: voiceVoice.value,
      voice_rate: voiceRate.value,
      chat_voice_probability: n,
      tts_style_default: styleDefault.value,
    })
    voiceVoice.value = cfg.voice_voice
    voiceRate.value = cfg.voice_rate
    savedVoice.value = cfg.voice_voice
    savedRate.value = cfg.voice_rate
    chatVoiceProb.value = String(cfg.chat_voice_probability)
    savedChatVoiceProb.value = String(cfg.chat_voice_probability)
    styleDefault.value = cfg.tts_style_default
    savedStyleDefault.value = cfg.tts_style_default
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function tryListen() {
  testing.value = true
  testResult.value = null
  try {
    const r = await testVoice('你好呀，我是鱼窝', styleTest.value)
    if (r.ok) {
      testResult.value = { ok: true, text: `合成成功，音频 ${r.bytes} 字节（未发送 QQ）` }
    } else {
      testResult.value = { ok: false, text: r.error || '合成失败' }
    }
  } catch { /* toast 已提示 */ } finally {
    testing.value = false
  }
}

onMounted(load)
</script>

<template>
  <div class="page-stack">
    <div class="head"><div class="eyebrow">VOICE · TTS</div><h1 class="page-title">语音</h1></div>

    <div class="card reveal d1">
      <div class="card-title-row">
        <div class="card-title">语音输出</div>
        <span class="switch-wrap">
          <span class="switch-label">语音开关</span>
          <ToggleSwitch
            v-if="loaded"
            :model-value="voiceEnabled"
            @update:model-value="toggleEnabled"
          />
        </span>
      </div>
      <!-- D4 3.3：只读绑定 chip + 去模型接入（供应商选择收口在模型接入页） -->
      <div class="bind-row">
        <span class="bind-chip"><i class="bind-dot" aria-hidden="true"></i>{{ ttsBindingText }}</span>
        <button class="btn btn-link" @click="router.push('/system/model')">去模型接入</button>
      </div>

      <FormField label="音色" help="Edge TTS 音色名，常用 zh-CN-XiaoxiaoNeural、zh-CN-YunxiNeural、zh-CN-YunyangNeural">
        <input v-model="voiceVoice" class="input" placeholder="zh-CN-XiaoxiaoNeural" />
      </FormField>

      <FormField label="语速" help="+0% 至 +100% 加快，-50% 减慢">
        <input v-model="voiceRate" class="input" placeholder="+0%" />
      </FormField>

      <FormField label="聊天语音概率" help="普通聊天回复转为语音条的概率（%）；0 = 关闭（默认）。命中时整条回复合成为一条语音，模型会先判定语气再合成；合成失败自动降级为文字。">
        <input
          v-model="chatVoiceProb"
          class="input"
          type="number"
          min="0"
          max="100"
          step="1"
          :disabled="!loaded"
        />
      </FormField>

      <FormField label="语音风格指令" help="发给支持风格指令的 TTS 供应商（breezeblue instructions，中文短语如'温柔一点'）；/voice、面板测试与聊天语音共用此默认；模型当轮给出的语气标记优先于此默认；内置 Edge TTS 或不支持的端点将自动忽略。">
        <input
          v-model="styleDefault"
          class="input"
          placeholder="留空 = 无风格指令"
          :disabled="!loaded"
        />
      </FormField>

      <FormField label="风格指令（本次试听）" help="仅本次试听生效，留空则用上方默认">
        <input v-model="styleTest" class="input" placeholder="留空 = 用默认" />
      </FormField>

      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty || !voiceValid" @click="save">保存</button>
        <button class="btn btn-secondary" :disabled="testing" @click="tryListen">试听</button>
      </div>
      <div v-if="testResult" class="test-result" :class="{ bad: !testResult.ok }">
        {{ testResult.text }}
      </div>
    </div>

    <div class="card reveal d2">
      <div class="card-title">语音输入</div>
      <div class="hint">
        收到语音消息时，将使用 QQ 官方转写文本作为消息内容进入正常对话流程，与文字消息同等处理。
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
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
  margin-bottom: 14px;
}
.card-title { font-size: var(--font-14); font-weight: 600; }
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.actions { display: flex; gap: 8px; margin-top: 4px; }
.test-result { margin-top: 10px; font-size: var(--font-13); color: var(--text-2); }
.test-result.bad { color: var(--danger); }
.hint { font-size: var(--font-13); color: var(--text-2); }
</style>
