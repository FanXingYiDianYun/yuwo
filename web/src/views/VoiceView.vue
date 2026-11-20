<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { getConfig, putConfig, testVoice } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'

const loaded = ref(false)
const voiceEnabled = ref(true)
const voiceVoice = ref('')
const voiceRate = ref('')
const savedVoice = ref('')
const savedRate = ref('')
const testing = ref(false)
const testResult = ref<{ ok: boolean; text: string } | null>(null)

const dirty = computed(() => voiceVoice.value !== savedVoice.value || voiceRate.value !== savedRate.value)
const voiceValid = computed(() => voiceVoice.value.trim().length > 0 && voiceRate.value.trim().length > 0)

async function load() {
  try {
    const cfg = await getConfig()
    voiceEnabled.value = cfg.voice_enabled
    voiceVoice.value = cfg.voice_voice
    voiceRate.value = cfg.voice_rate
    savedVoice.value = cfg.voice_voice
    savedRate.value = cfg.voice_rate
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
  try {
    const cfg = await putConfig({ voice_voice: voiceVoice.value, voice_rate: voiceRate.value })
    voiceVoice.value = cfg.voice_voice
    voiceRate.value = cfg.voice_rate
    savedVoice.value = cfg.voice_voice
    savedRate.value = cfg.voice_rate
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function tryListen() {
  testing.value = true
  testResult.value = null
  try {
    const r = await testVoice('你好呀，我是鱼窝')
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
  <div>
    <h1 class="page-title">语音</h1>

    <div class="card" style="margin-bottom: 12px">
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

      <FormField label="音色" help="Edge TTS 音色名，常用 zh-CN-XiaoxiaoNeural、zh-CN-YunxiNeural、zh-CN-YunyangNeural">
        <input v-model="voiceVoice" class="input" placeholder="zh-CN-XiaoxiaoNeural" />
      </FormField>

      <FormField label="语速" help="+0% 至 +100% 加快，-50% 减慢">
        <input v-model="voiceRate" class="input" placeholder="+0%" />
      </FormField>

      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty || !voiceValid" @click="save">保存</button>
        <button class="btn btn-secondary" :disabled="testing" @click="tryListen">试听</button>
      </div>
      <div v-if="testResult" class="test-result" :class="{ bad: !testResult.ok }">
        {{ testResult.text }}
      </div>
    </div>

    <div class="card">
      <div class="card-title">语音输入</div>
      <div class="hint">
        收到语音消息时，将使用 QQ 官方转写文本作为消息内容进入正常对话流程，与文字消息同等处理。
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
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
