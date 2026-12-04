<script setup lang="ts">
// UI-1 轮：调试对话台（§7.3 精确规格——终端同风格，零审美自由）
import '@fontsource/jetbrains-mono/400.css'
import { computed, nextTick, ref } from 'vue'
import { debugChatStream, type DebugDonePayload } from '../api'
import ToggleSwitch from '../components/ToggleSwitch.vue'

interface Msg { role: 'user' | 'assistant' | 'system'; text: string }

const messages = ref<Msg[]>([])
const input = ref('')
const chatId = ref('')
const realSend = ref(false)
const busy = ref(false)
const done = ref<DebugDonePayload | null>(null)
const showDone = ref(false)
const bodyEl = ref<HTMLElement | null>(null)

// §7.3 help 逐字固定文案
const HELP =
  '预览模式走与真实对话完全相同的管线（人格/清洗/拆条/标记解析），但不真实发送、不写入会话记忆；开启真实发送后与 QQ 收到消息完全一致（受窗口/频控/安静时段约束）。工具与语音标记在任何模式下均不执行。'

const inputLen = computed(() => input.value.trim().length)

async function send() {
  const text = input.value.trim()
  if (!text || text.length > 500 || busy.value) return
  busy.value = true
  done.value = null
  showDone.value = false
  messages.value.push({ role: 'user', text })
  const bubble: Msg = { role: 'assistant', text: '' }
  messages.value.push(bubble)
  scrollBottom()
  await debugChatStream(text, chatId.value.trim(), realSend.value, (event, data) => {
    if (event === 'token') {
      // token 增量 = LLM 原始流（§10 裁定；done.bubbles 一定过清洗）
      bubble.text += data
    } else if (event === 'status') {
      messages.value.push({ role: 'system', text: `… ${stageText(data)}` })
    } else if (event === 'stage') {
      messages.value.push({ role: 'system', text: `> ${stageText(data)}` })
    } else if (event === 'done') {
      try { done.value = JSON.parse(data) } catch { /* 忽略解析失败 */ }
      showDone.value = true
    } else if (event === 'error') {
      let msg = data
      try { msg = JSON.parse(data).message ?? data } catch { /* 保留原文 */ }
      messages.value.push({ role: 'system', text: `! ${msg}` })
    }
    scrollBottom()
  })
  if (!bubble.text) bubble.text = '（无 token 输出——端点不支持流式或已整体降级非流式）'
  busy.value = false
}

function stageText(data: string): string {
  try {
    const j = JSON.parse(data)
    switch (j.stage) {
      case 'building': return '组装 system（人格/时间/工具/表情目录 同源）'
      case 'cleaning': return '清洗（脱敏管线）'
      case 'splitting': return '标记解析与拆条'
      case 'sending': return '真实发送（窗口/频控约束）'
      default: return String(j.stage ?? '')
    }
  } catch { return data }
}

function scrollBottom() {
  nextTick(() => {
    if (bodyEl.value) bodyEl.value.scrollTop = bodyEl.value.scrollHeight
  })
}
</script>

<template>
  <div class="page">
    <h1 class="page-title">调试对话</h1>
    <div class="term">
      <!-- 会话区：终端同风格容器，assistant 气泡流式追加 token -->
      <div ref="bodyEl" class="body">
        <div v-for="(m, i) in messages" :key="i" class="line">
          <span v-if="m.role === 'user'" class="prompt user">you@yuwo:~$</span>
          <span v-else-if="m.role === 'assistant'" class="prompt bot">yuwo@fish:~$</span>
          <span v-else class="prompt sys">·</span>
          <span :class="['msg', m.role]">{{ m.text }}</span>
        </div>
        <div v-if="!messages.length" class="hint">输入消息走与真实对话完全相同的管线预览（默认不发送）。</div>
      </div>

      <!-- 结果明细区（done 后展开） -->
      <div v-if="showDone && done" class="detail">
        <div class="detail-title">管线结果明细</div>
        <ol class="bubbles">
          <li v-for="(b, i) in done.bubbles" :key="i">{{ b }}</li>
        </ol>
        <div class="chips">
          <span class="chip">表情 {{ done.markers.stickers ?? 0 }}（不执行）</span>
          <span class="chip">语气 {{ done.markers.voice ? '命中' : '—' }}（不执行）</span>
          <span class="chip">工具 {{ done.markers.tool ?? '—' }}（不执行）</span>
          <span class="chip">usage {{ done.usage.prompt_tokens }}/{{ done.usage.completion_tokens }}<template v-if="done.usage.no_usage">（无 usage，按次计）</template></span>
          <span class="chip" :class="done.sent ? 'ok' : ''">发送 {{ done.sent ? '已发出' : '未发送' }}</span>
          <span class="chip">chatlog {{ done.chatlog }}</span>
        </div>
      </div>

      <!-- 输入区 -->
      <div class="compose">
        <textarea
          v-model="input"
          class="ta"
          rows="2"
          maxlength="500"
          placeholder="输入调试消息（1~500 字）"
          :disabled="busy"
          @keydown.ctrl.enter.prevent="send"
        />
        <div class="opts">
          <input v-model="chatId" class="cid" placeholder="默认 owner 私聊" :disabled="busy" maxlength="128" />
          <label class="real">
            <ToggleSwitch v-model="realSend" :disabled="busy" />
            <span>真实发送（走窗口与频控，会真的发到 QQ）</span>
          </label>
          <span class="len">{{ inputLen }}/500</span>
          <button class="btn" :disabled="busy || inputLen < 1 || inputLen > 500" @click="send">
            {{ busy ? '进行中…' : '发送' }}
          </button>
        </div>
        <div class="help">{{ HELP }}</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page { height: 100%; display: flex; flex-direction: column; }
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 12px; }
.term {
  flex: 1; min-height: 0; display: flex; flex-direction: column;
  background: #0d1117; border-radius: 0; border: 1px solid #21262d;
  font-family: 'JetBrains Mono', Consolas, monospace;
  font-size: 12.5px; line-height: 1.55; color: #c9d1d9;
}
.body { flex: 1; overflow-y: auto; padding: 10px; display: flex; flex-direction: column; gap: 4px; }
.line { display: flex; gap: 8px; white-space: pre-wrap; word-break: break-all; }
.prompt { flex: 0 0 118px; user-select: none; }
.prompt.user { color: #79c0ff; }
.prompt.bot { color: #3fb950; }
.prompt.sys { color: #8b949e; }
.msg.system { color: #8b949e; }
.hint { color: #8b949e; }
.detail { border-top: 1px solid #21262d; padding: 10px; background: #161b22; }
.detail-title { color: #7ee787; margin-bottom: 6px; }
.bubbles { margin: 0 0 8px; padding-left: 20px; }
.bubbles li { margin: 2px 0; word-break: break-all; }
.chips { display: flex; flex-wrap: wrap; gap: 6px; }
.chip { border: 1px solid #30363d; border-radius: 4px; padding: 2px 8px; font-size: 11.5px; color: #c9d1d9; background: #0d1117; }
.chip.ok { border-color: #238636; color: #7ee787; }
.compose { border-top: 1px solid #21262d; padding: 10px; background: #161b22; }
.ta {
  width: 100%; box-sizing: border-box; resize: vertical; min-height: 48px;
  background: #0d1117; color: #c9d1d9; border: 1px solid #30363d; border-radius: 4px;
  font-family: inherit; font-size: 12.5px; padding: 6px 8px;
}
.opts { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; margin-top: 8px; }
.cid {
  background: #0d1117; color: #c9d1d9; border: 1px solid #30363d; border-radius: 4px;
  padding: 4px 8px; font-family: inherit; font-size: 12px; width: 180px;
}
.real { display: flex; gap: 6px; align-items: center; color: #d29922; font-size: 12px; }
.len { color: #8b949e; font-size: 12px; }
.btn {
  margin-left: auto; background: #238636; color: #fff; border: none; border-radius: 4px;
  padding: 5px 16px; cursor: pointer; font-family: inherit; font-size: 12.5px;
}
.btn:disabled { opacity: 0.5; cursor: default; }
.help { margin-top: 8px; color: #8b949e; font-size: 11.5px; }
</style>
