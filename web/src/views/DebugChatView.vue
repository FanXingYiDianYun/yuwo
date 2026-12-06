<script setup lang="ts">
// UI-3b 阶段3 §4.4：调试对话按 mockup 查询台重塑——极光输入卡（.aurora+.askbar，textarea 自动增高 96~220px）
// + .sendbtn 圆形发送 + 快捷提示词 chips（4 条固定示例，点击填入）+ chat_id + 真实发送 ToggleSwitch（语义不变）。
// 流区 = 流式彩字（E5：token 逐字 append，末 8 字符 .tail 渐变 + 更早部分 .settled + .caret 光标）
// + 阶段轨道（E8：building→cleaning→splitting→[sending]→done 勾选点亮，映射既有 SSE stage/status 事件）
// + meta 行（模型 / token 用量 / 耗时 / chatlog 模式）。单飞 409 → 既有 error 事件文案不变。
import { computed, onMounted, ref } from 'vue'
import { getConfig, debugChatStream, type ConfigView, type DebugDonePayload } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'

// 快捷提示词（4 条固定示例，点击填入输入框——仅填充，不自动发送）
const QUICK_PROMPTS = [
  '打个招呼',
  '我今天心情不好，安慰我一下',
  '讲一个关于鱼窝的冷笑话',
  '帮我记一句：冰箱里还有一瓶冰美式',
]

const input = ref('')
const chatId = ref('')
const realSend = ref(false)
const busy = ref(false)
const done = ref<DebugDonePayload | null>(null)
const showDone = ref(false)
const streamText = ref('')      // 当前流式文本（token 逐字 append）
const errorText = ref('')
const cfg = ref<ConfigView | null>(null)
const t0 = ref(0)
const t1 = ref(0)

// ---------- E8 阶段轨道 ----------
type StageKey = 'building' | 'cleaning' | 'splitting' | 'sending' | 'done'
const stageOrder = computed<StageKey[]>(() =>
  realSend.value ? (['building', 'cleaning', 'splitting', 'sending', 'done'] as StageKey[])
    : (['building', 'cleaning', 'splitting', 'done'] as StageKey[]),
)
const stageIndex = ref(-1) // -1 未开始；0..n-1 进行中
const STAGE_LABEL: Record<StageKey, string> = {
  building: '组装',
  cleaning: '清洗',
  splitting: '拆条',
  sending: '发送',
  done: '完成',
}
function stageState(_k: StageKey, i: number): 'pending' | 'current' | 'done' {
  if (stageIndex.value < 0) return 'pending'
  if (i < stageIndex.value || stageIndex.value >= stageOrder.value.length) return 'done'
  if (i === stageIndex.value) return 'current'
  return 'pending'
}
function onStageEvent(stage: string) {
  const idx = stageOrder.value.indexOf(stage as StageKey)
  if (idx >= 0) stageIndex.value = idx
}

// ---------- E5 流式彩字：末 8 字符渐变 .tail，更早部分沉降 .settled ----------
const settledText = computed(() => streamText.value.slice(0, -8))
const tailText = computed(() => streamText.value.slice(-8))

async function loadModel() {
  try { cfg.value = await getConfig() } catch { /* 保留旧值 */ }
}

function fillPrompt(p: string) {
  input.value = p
}

// E14：textarea 自动增高 96~220px（base.css .askbar textarea min/max 约束）
function autoResize(e: Event) {
  const t = e.target as HTMLTextAreaElement
  t.style.height = 'auto'
  t.style.height = Math.min(220, Math.max(96, t.scrollHeight)) + 'px'
}

async function send() {
  const text = input.value.trim()
  if (!text || text.length > 500 || busy.value) return
  busy.value = true
  done.value = null
  showDone.value = false
  streamText.value = ''
  errorText.value = ''
  stageIndex.value = 0
  t0.value = performance.now()
  input.value = ''
  await debugChatStream(text, chatId.value.trim(), realSend.value, (event, data) => {
    if (event === 'token') {
      streamText.value += data
    } else if (event === 'status' || event === 'stage') {
      let s = data
      try { s = (JSON.parse(data) as { stage?: string }).stage ?? data } catch { /* 保留原文 */ }
      onStageEvent(s)
    } else if (event === 'done') {
      try {
        done.value = JSON.parse(data) as DebugDonePayload
        showDone.value = true
        stageIndex.value = stageOrder.value.length
      } catch { /* 忽略解析失败 */ }
    } else if (event === 'error') {
      let msg = data
      try { msg = (JSON.parse(data) as { message?: string }).message ?? data } catch { /* 保留原文 */ }
      errorText.value = msg
      toast(msg, false) // 单飞 409 等既有文案不变
    }
  })
  t1.value = performance.now()
  busy.value = false
}

const usageText = computed(() => {
  const u = done.value?.usage
  if (!u) return null
  let s = `${u.prompt_tokens} / ${u.completion_tokens} tokens`
  if (u.no_usage) s += '（无 usage，按次计）'
  return s
})
const metaText = computed(() =>
  busy.value || showDone.value ? `${((t1.value - t0.value) / 1000).toFixed(1)}s` : '',
)

onMounted(loadModel)
</script>

<template>
  <div class="debug-page">
    <div class="head">
      <div class="eyebrow">DEBUG · PIPELINE</div>
      <h1 class="page-title">调试<span class="title-gradient">对话</span></h1>
      <div class="hint">预览模式走与真实对话完全相同的管线（人格/清洗/拆条/标记解析），但不真实发送、不写入会话记忆；开启真实发送后与 QQ 收到消息完全一致（受窗口/频控/安静时段约束）。工具与语音标记在任何模式下均不执行。</div>
    </div>

    <!-- 极光输入卡（E3/E14/E6） -->
    <section class="aurora-card reveal" :style="{ '--d': '80ms' }">
      <div class="aurora"><i></i><i></i><i></i><i></i></div>
      <div class="askbar">
        <textarea
          v-model="input"
          placeholder="输入调试消息（1~500 字，Ctrl+Enter 发送）"
          :disabled="busy"
          @input="autoResize"
          @keydown.ctrl.enter.prevent="send"
        ></textarea>
        <div class="askbar-foot">
          <div class="quick">
            <button v-for="p in QUICK_PROMPTS" :key="p" class="tc" :disabled="busy" @click="fillPrompt(p)">{{ p }}</button>
          </div>
          <input v-model="chatId" class="cid" placeholder="chat_id（默认 owner 私聊）" :disabled="busy" maxlength="128" />
          <label class="real">
            <ToggleSwitch :model-value="realSend" :disabled="busy" @update:model-value="realSend = $event" />
            <span>真实发送</span>
          </label>
          <button class="sendbtn" :disabled="busy || input.trim().length === 0 || input.length > 500" :title="busy ? '进行中…' : '发送'" @click="send">
            <svg viewBox="0 0 24 24" fill="none" width="18" height="18" aria-hidden="true">
              <path d="M12 19V5m0 0L6 11m6-6l6 6" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
          </button>
        </div>
      </div>
    </section>

    <!-- 流区（E8 阶段轨道 + E5 流式彩字 + meta 行） -->
    <section class="card stream-card reveal" :style="{ '--d': '160ms' }">
      <div class="stage-row">
        <template v-for="(k, i) in stageOrder" :key="k">
          <span v-if="i > 0" class="stage-line"></span>
          <span class="stage-step" :class="{ done: stageState(k, i) === 'done', now: stageState(k, i) === 'current' }">
            <svg v-if="stageState(k, i) === 'done'" class="ck" viewBox="0 0 24 24" fill="none">
              <circle class="ring" cx="12" cy="12" r="9" stroke="currentColor" stroke-width="2" />
              <path class="pth" d="M8 12.5l2.6 2.6L16 9.5" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" />
            </svg>
            <span v-else class="ck-dot" :class="{ on: stageState(k, i) === 'current' }"></span>
            {{ STAGE_LABEL[k] }}
          </span>
        </template>
      </div>

      <div v-if="streamText || busy || errorText" class="stream">
        <span v-if="settledText" class="settled">{{ settledText }}</span><span v-if="busy && tailText" class="tail">{{ tailText }}</span><span v-if="busy" class="caret">▍</span>
      </div>
      <div v-if="errorText" class="stream-error">{{ errorText }}</div>
      <div v-else-if="!streamText && !busy && !showDone" class="hint">输入消息走与真实对话完全相同的管线预览（默认不发送）。</div>

      <!-- meta 行 -->
      <div v-if="showDone && done" class="meta-row">
        <span class="tc">模型 <b>{{ cfg?.llm_model || '默认' }}</b></span>
        <span v-if="usageText" class="tc">{{ usageText }}</span>
        <span class="tc">耗时 {{ metaText }}</span>
        <span class="tc">chatlog {{ done.chatlog }}</span>
        <span class="tc" :class="{ ok: done.sent }">发送 {{ done.sent ? '已发出' : '未发送' }}</span>
      </div>

      <!-- 结果明细（拆条 + 标记） -->
      <div v-if="showDone && done" class="detail">
        <div class="detail-title">管线结果明细（done.bubbles 一定过清洗）</div>
        <ol class="bubbles">
          <li v-for="(b, i) in done.bubbles" :key="i">{{ b }}</li>
        </ol>
        <div class="chips">
          <span class="tc">表情 {{ done.markers.stickers ?? 0 }}（不执行）</span>
          <span class="tc">语气 {{ done.markers.voice ? '命中' : '—' }}（不执行）</span>
          <span class="tc">工具 {{ done.markers.tool ?? '—' }}（不执行）</span>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.debug-page { display: flex; flex-direction: column; gap: 12px; height: 100%; box-sizing: border-box; }
.head .eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 4px; }
.hint { font-size: 12.5px; color: var(--text-2); line-height: 1.6; }
.stream-card { position: relative; overflow: hidden; }
/* E8 阶段轨道 */
.stage-row { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; margin-bottom: 12px; }
.stage-line { width: 24px; height: 1px; background: var(--line2); }
.stage-step { display: inline-flex; align-items: center; gap: 6px; font-size: var(--font-12); color: var(--text-3); }
.stage-step.now { color: var(--acc); }
.stage-step.done { color: var(--text-2); }
.ck-dot {
  width: 9px; height: 9px; border-radius: 50%;
  border: 1.5px solid var(--line2); background: transparent;
  transition: background var(--dur) var(--ez), border-color var(--dur) var(--ez);
}
.ck-dot.on { background: var(--acc); border-color: var(--acc); box-shadow: 0 0 8px var(--acc-soft); }
/* E5 流式彩字 */
.stream { min-height: 40px; font-size: var(--font-14); line-height: 1.7; word-break: break-all; }
.stream-error { color: var(--danger); font-size: var(--font-13); margin-top: 8px; }
/* meta / 明细 */
.meta-row { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 12px; }
.tc b { color: var(--text-1); font-weight: 600; }
.tc.ok { color: var(--ok); }
.detail { margin-top: 12px; border-top: 1px solid var(--line); padding-top: 10px; }
.detail-title { font-size: var(--font-12); color: var(--acc); margin-bottom: 6px; }
.bubbles { margin: 0 0 8px; padding-left: 20px; font-size: var(--font-13); line-height: 1.6; }
.chips { display: flex; flex-wrap: wrap; gap: 6px; }
/* 输入区控件 */
.askbar-foot { display: flex; align-items: center; gap: 10px; padding: 6px 12px 10px; flex-wrap: wrap; }
.quick { display: flex; gap: 6px; flex-wrap: wrap; flex: 1; min-width: 0; }
.quick .tc { cursor: pointer; font-size: var(--font-11); }
.cid {
  width: 180px;
  height: 28px;
  border-radius: var(--r-sm);
  border: 1px solid var(--line);
  background: rgba(0, 0, 0, 0.25);
  color: var(--text-1);
  font: var(--font-11) var(--font-mono);
  padding: 0 8px;
  transition: border-color var(--dur) var(--ez);
}
.cid:focus { outline: none; border-color: rgba(255, 255, 255, 0.18); }
.real { display: flex; align-items: center; gap: 6px; color: var(--warn); font-size: var(--font-12); }
</style>