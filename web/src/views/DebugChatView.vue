<script setup lang="ts">
// UI-3c A3/A4/A5：调试台查询台三修——
// A3 阶段轨道五节点（组装→生成中→清洗→拆条→[发送]→完成）：点亮队列化，每个节点点亮后 ≥400ms 再点下一个；
//    done 到达时排队播完再显示结果区（补时上限 1.2s）。映射：status(building)=组装、首个 token=生成中、
//    stage(cleaning)/stage(splitting)、真实发送在拆条与完成之间插入「发送」。
// A4 三竖线拆条：流式区遇三竖线分隔符渲染为气泡分隔（不显示字面）；结果区渲染 parse_reply 同源拆条（done.bubbles，每条独立气泡）。
// A5 控制标记不裸露：流式渲染器 normal/inMarker 状态机——遇双左方括号进入 inMarker 渲染 chip（预览不执行），遇双右方括号退出继续；页面任何位置不裸露标记字面。
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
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

// ---------- A3 阶段轨道（点亮队列化） ----------
type StageKey = 'building' | 'generating' | 'cleaning' | 'splitting' | 'sending' | 'done'
const STAGE_LABEL: Record<StageKey, string> = {
  building: '组装',
  generating: '生成中',
  cleaning: '清洗',
  splitting: '拆条',
  sending: '发送',
  done: '完成',
}
const stages = computed<StageKey[]>(() =>
  realSend.value
    ? (['building', 'generating', 'cleaning', 'splitting', 'sending', 'done'] as StageKey[])
    : (['building', 'generating', 'cleaning', 'splitting', 'done'] as StageKey[]),
)
const litCount = ref(0)          // 已点亮节点数（0..stages.length）
let queueTarget = 0             // 应点亮到的目标（含当前）
let advanceTimer: ReturnType<typeof setTimeout> | null = null
let firstTokenFired = false
const STEP_MS = 400            // 每节点点亮间隔（≥400ms）
const DONE_CAP_MS = 1200       // done 到达后补播上限

function queueUpTo(idx: number) {
  // 点亮至索引 idx（含）：排队，每 400ms 点亮一个
  queueTarget = Math.max(queueTarget, idx + 1)
  scheduleAdvance()
}
function scheduleAdvance() {
  if (advanceTimer) return
  const step = () => {
    advanceTimer = null
    if (litCount.value >= queueTarget) return
    litCount.value++
    if (litCount.value < queueTarget) advanceTimer = setTimeout(step, STEP_MS)
  }
  advanceTimer = setTimeout(step, litCount.value === 0 ? 0 : STEP_MS)
}
function stageLit(i: number): boolean {
  return i < litCount.value
}
function stageNow(i: number): boolean {
  return i === litCount.value - 1 && litCount.value < stages.value.length
}

// ---------- A4 拆条 + A5 标记状态机（流式区渲染） ----------
interface InProgress { normal: string; marker: boolean }
// A5：normal/inMarker 状态机——遇双左方括号进入（整段隐藏 + chip），遇双右方括号退出继续
function splitMarkers(raw: string): InProgress {
  let i = 0
  let normal = ''
  let marker = false
  while (i < raw.length) {
    if (raw[i] === '[' && raw[i + 1] === '[') {
      marker = true
      const close = raw.indexOf(']]', i + 2)
      if (close >= 0) i = close + 2
      else { i = raw.length; break } // 等待 ]]
    } else {
      normal += raw[i++]
    }
  }
  return { normal, marker }
}
const streamComplete = computed(() => streamText.value.split('|||').slice(0, -1))
const streamCur = computed(() => {
  const parts = streamText.value.split('|||')
  return splitMarkers(parts[parts.length - 1] ?? '')
})
const curSettled = computed(() => streamCur.value.normal.slice(0, -8))
const curTail = computed(() => streamCur.value.normal.slice(-8))

function stageEvent(stage: string) {
  switch (stage) {
    case 'building': queueUpTo(stages.value.indexOf('building')); break
    case 'cleaning': queueUpTo(stages.value.indexOf('cleaning')); break
    case 'splitting': queueUpTo(stages.value.indexOf('splitting')); break
    case 'sending':
      // 真实发送的 sending 事件（若在阶段流中出现）
      if (stages.value.indexOf('sending') >= 0) queueUpTo(stages.value.indexOf('sending'))
      break
    default:
      break
  }
}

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
  litCount.value = 0
  queueTarget = 0
  firstTokenFired = false
  if (advanceTimer) { clearTimeout(advanceTimer); advanceTimer = null }
  t0.value = performance.now()
  input.value = ''
  await debugChatStream(text, chatId.value.trim(), realSend.value, (event, data) => {
    if (event === 'token') {
      streamText.value += data
      if (!firstTokenFired) {
        // A3：首个 token → 「生成中」点亮
        firstTokenFired = true
        queueUpTo(stages.value.indexOf('generating'))
      }
    } else if (event === 'status' || event === 'stage') {
      let s = data
      try { s = (JSON.parse(data) as { stage?: string }).stage ?? data } catch { /* 保留原文 */ }
      stageEvent(s)
    } else if (event === 'done') {
      try {
        done.value = JSON.parse(data) as DebugDonePayload
        // A3：done 到达 → 排队播完再显示结果区（补时 ≤1.2s：先算待播量再设目标）
        const pending = stages.value.length - 1 - (queueTarget - 1)
        const wait = Math.min(Math.max(pending, 0) * STEP_MS, DONE_CAP_MS)
        queueUpTo(stages.value.length - 1)
        setTimeout(() => { showDone.value = true }, wait)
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

onBeforeUnmount(() => {
  if (advanceTimer) clearTimeout(advanceTimer)
})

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
      <h1 class="page-title">调试对话</h1>
      <div class="hint">预览模式走与真实对话完全相同的管线（人格/清洗/拆条/标记解析），但不真实发送、不写入会话记忆；开启真实发送后与 QQ 收到消息完全一致（受窗口/频控/安静时段约束）。工具与语音标记在任何模式下均不执行。</div>
    </div>

    <!-- 极光输入卡（E3/E14/E6） -->
    <section class="aurora-card reveal d1">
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

    <!-- 流区（A3 阶段轨道 + A4 拆条气泡 + A5 标记 chip + meta 行） -->
    <section class="card stream-card reveal d2">
      <div class="stage-row">
        <template v-for="(k, i) in stages" :key="k">
          <span v-if="i > 0" class="stage-line"></span>
          <span class="stage-step" :class="{ done: stageLit(i), now: stageNow(i) }">
            <svg v-if="stageLit(i)" class="ck" viewBox="0 0 24 24" fill="none">
              <circle class="ring" cx="12" cy="12" r="9" stroke="currentColor" stroke-width="2" />
              <path class="pth" d="M8 12.5l2.6 2.6L16 9.5" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" />
            </svg>
            <span v-else class="ck-dot" :class="{ on: stageNow(i) }"></span>
            {{ STAGE_LABEL[k] }}
          </span>
        </template>
      </div>

      <!-- A4：流式区 —— 已完成段独立气泡 + 当前段（settled/tail/caret）+ A5 标记 chip -->
      <div v-if="streamText || busy || errorText" class="stream">
        <div v-for="(b, i) in streamComplete" :key="'c' + i" class="bubble">{{ b }}</div>
        <div class="bubble cur">
          <span v-if="curSettled" class="settled">{{ curSettled }}</span><span v-if="busy && curTail" class="tail">{{ curTail }}</span><span v-if="busy" class="caret">▍</span>
          <span v-if="streamCur.marker" class="marker-chip">检测到工具/语音标记（预览不执行）</span>
        </div>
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

      <!-- A4 结果明细：parse_reply 同源拆条（done.bubbles，每条独立气泡）+ 标记 -->
      <div v-if="showDone && done" class="detail">
        <div class="detail-title">管线结果明细（每条独立气泡，一定过清洗）</div>
        <div class="bubble-list">
          <div v-for="(b, i) in done.bubbles" :key="i" class="bubble out">{{ b }}</div>
        </div>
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
/* A3 阶段轨道 */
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
/* A4 流式区气泡（多气泡分隔不显字面）+ A5 标记 chip */
.stream { min-height: 40px; font-size: var(--font-14); line-height: 1.7; }
.bubble {
  display: block;
  max-width: 85%;
  margin: 6px 0 6px auto;
  padding: 8px 12px;
  border-radius: 12px;
  background: var(--bg-2);
  border: 1px solid var(--line);
  word-break: break-all;
}
.bubble.cur { background: transparent; border: 0; margin-left: 0; }
.bubble.out { margin: 6px 0 6px 0; max-width: 90%; }
.stream-error { color: var(--danger); font-size: var(--font-13); margin-top: 8px; }
.marker-chip {
  display: inline-block;
  margin-left: 8px;
  font: var(--font-11) var(--font-mono);
  color: var(--warn);
  background: rgba(251, 191, 36, 0.1);
  border: 1px solid rgba(251, 191, 36, 0.35);
  border-radius: var(--r-pill);
  padding: 2px 10px;
  vertical-align: middle;
}
/* meta / 明细 */
.meta-row { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 12px; }
.tc b { color: var(--text-1); font-weight: 600; }
.tc.ok { color: var(--ok); }
.detail { margin-top: 12px; border-top: 1px solid var(--line); padding-top: 10px; }
.detail-title { font-size: var(--font-12); color: var(--acc); margin-bottom: 6px; }
.bubble-list { display: flex; flex-direction: column; align-items: flex-start; margin-bottom: 8px; }
.bubble-list .bubble { width: auto; max-width: 100%; }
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
