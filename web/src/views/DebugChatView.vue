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
import UiSelect from '../components/UiSelect.vue'
import { useChatName } from '../composables/useChatName'

// 快捷提示词（4 条固定示例，点击填入输入框——仅填充，不自动发送）
const QUICK_PROMPTS = [
  '打个招呼',
  '我今天心情不好，安慰我一下',
  '讲一个关于鱼窝的冷笑话',
  '帮我记一句：冰箱里还有一瓶冰美式',
]

const input = ref('')
const chatId = ref('')
// UI-3e C1 4.4：chat_id 输入 → 下拉（/api/chats 并集，显示别名）+「自定义 ID」
const { chats, refresh: refreshChats } = useChatName()
const CUSTOM_ID = '__custom__'
const customMode = ref(false)
const chatSel = computed({
  get: () => (customMode.value ? CUSTOM_ID : chatId.value),
  set: (v) => {
    if (v === CUSTOM_ID) { customMode.value = true; chatId.value = '' }
    else { customMode.value = false; chatId.value = String(v) }
  },
})
const chatItems = computed(() => [
  { label: '默认（owner 私聊）', value: '' },
  ...chats.value.map((c) => ({ label: `${c.alias} · ${c.kind === 'group' ? '群' : '私'}`, value: c.chat_id })),
  { label: '自定义 ID', value: CUSTOM_ID },
])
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

// ---------- A4 拆条 + R2 标记分段（流式区渲染） ----------
// R2：解析标记类型与载荷——工具类（tool/bash/draw/sing/meme）→ 扳手 chip 琥珀；
// 语音类（voice）→ 麦克风 chip 青色；表情类（表情:N）→ 笑脸 chip 绿色。
// 流式区在标记出现位置内联渲染 chip（未完成标记按前缀分类、完整载荷等待中）。
type MarkerKind = 'tool' | 'voice' | 'sticker'
interface MarkerInfo { kind: MarkerKind; raw: string; complete: boolean }
type Seg = { t: 'text'; v: string } | { t: 'marker'; m: MarkerInfo }

function markerKind(m: string): MarkerKind {
  const inner = m.replace(/^\[\[/, '').replace(/\]\]$/, '')
  if (inner.startsWith('表情')) return 'sticker'
  if (inner.toUpperCase().startsWith('VOICE')) return 'voice'
  return 'tool'
}
// 中间截断至 24 字（首 10 + … + 末 13），完整原文走 tooltip
function midTrunc(s: string, n = 24): string {
  if ([...s].length <= n) return s
  const c = [...s]
  return c.slice(0, 10).join('') + '…' + c.slice(-13).join('')
}
// 标记展示文案（去双括号后的载荷）
function markerPayload(m: MarkerInfo): string {
  let inner = m.raw.replace(/^\[\[/, '').replace(/\]\]$/, '')
  if (m.kind === 'tool') {
    // tool:draw:描述 → 保留 "draw:描述"；bash:CMD → 保留 CMD
    inner = inner.replace(/^tool:/, '')
    if (inner.startsWith('bash:')) inner = inner.slice(5)
  } else if (m.kind === 'sticker') {
    inner = inner.replace(/^表情:/, '') // 序号/名称
  } else if (m.kind === 'voice') {
    inner = inner.replace(/^voice:/i, '') // 载荷（可空 = 命中）
  }
  return inner
}
const CHIP_LABEL: Record<MarkerKind, string> = { tool: '工具', voice: '语音', sticker: '表情' }
function chipText(m: MarkerInfo): string {
  const p = markerPayload(m)
  return p === '' ? '命中' : midTrunc(p)
}
// 分段解析：文本段 + 标记段（标记在出现位置内联；未闭合标记 complete=false）
function parseSegments(raw: string): Seg[] {
  const segs: Seg[] = []
  let i = 0
  while (i < raw.length) {
    if (raw[i] === '[' && raw[i + 1] === '[') {
      const close = raw.indexOf(']]', i + 2)
      if (close >= 0) {
        const m = raw.slice(i, close + 2)
        segs.push({ t: 'marker', m: { kind: markerKind(m), raw: m, complete: true } })
        i = close + 2
      } else {
        const partial = raw.slice(i)
        segs.push({ t: 'marker', m: { kind: markerKind(partial), raw: partial, complete: false } })
        i = raw.length
      }
    } else {
      const nx = raw.indexOf('[[', i)
      const end = nx >= 0 ? nx : raw.length
      segs.push({ t: 'text', v: raw.slice(i, end) })
      i = end
    }
  }
  return segs
}
const streamComplete = computed(() => streamText.value.split('|||').slice(0, -1))
// 当前段的分段（文本 + 标记）+ 最后一文本段的 settled/tail（E1 流式尾迹）
const curView = computed(() => {
  const parts = streamText.value.split('|||')
  const segs = parseSegments(parts[parts.length - 1] ?? '')
  const textIdx: number[] = segs.map((s, i) => (s.t === 'text' ? i : -1)).filter((i) => i >= 0)
  const lastText = textIdx.length ? textIdx[textIdx.length - 1] : -1
  return { segs, lastText }
})
// 结果区 chips（R2 同款 + 计数）：由 done.markers 构造
interface ResultChip { kind: MarkerKind; text: string; count: number | null }
const resultChips = computed<ResultChip[]>(() => {
  const mk = done.value?.markers
  if (!mk) return []
  const out: ResultChip[] = []
  if (mk.stickers != null) out.push({ kind: 'sticker', text: `表情 ${mk.stickers}`, count: mk.stickers })
  if (mk.voice) out.push({ kind: 'voice', text: '语音', count: 1 })
  if (mk.tool) out.push({ kind: 'tool', text: mk.tool, count: 1 })
  return out
})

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

onMounted(() => { loadModel(); refreshChats() })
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
          <div class="cid-wrap">
            <UiSelect v-model="chatSel" class="cid-select" :items="chatItems" :disabled="busy" placeholder="chat_id（默认 owner 私聊）" />
            <input v-if="customMode" v-model="chatId" class="cid" placeholder="手输 group:XX / c2c:XX" :disabled="busy" maxlength="128" />
          </div>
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

      <!-- A4：流式区 —— 已完成段独立气泡 + 当前段（settled/tail/caret）+ R2 标记内联 chip -->
      <div v-if="streamText || busy || errorText" class="stream">
        <div v-for="(b, i) in streamComplete" :key="'c' + i" class="bubble">{{ b }}</div>
        <div class="bubble cur">
          <template v-for="(seg, si) in curView.segs" :key="si">
            <template v-if="seg.t === 'text'">
              <template v-if="si === curView.lastText">
                <span class="settled">{{ seg.v.slice(0, -8) }}</span><span v-if="busy" class="tail">{{ seg.v.slice(-8) }}</span>
              </template>
              <template v-else>{{ seg.v }}</template>
            </template>
            <span v-else class="mchip" :class="['mchip-' + seg.m.kind]" :title="seg.m.raw">
              <svg v-if="seg.m.kind === 'tool'" class="mi" viewBox="0 0 24 24"><path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L3 18l3 3 6.3-6.3a4 4 0 0 0 5.4-5.4l-2.6 2.6-2.1-.6-.6-2.1 2.3-2.9Z" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linejoin="round"/></svg>
              <svg v-else-if="seg.m.kind === 'voice'" class="mi" viewBox="0 0 24 24"><rect x="9" y="3" width="6" height="11" rx="3" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M6 11a6 6 0 0 0 12 0M12 17v4" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linecap="round"/></svg>
              <svg v-else class="mi" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M9 10h.01M15 10h.01M8.5 14.5a4.5 4.5 0 0 0 7 0" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linecap="round"/></svg>
              {{ CHIP_LABEL[seg.m.kind] }}<b v-if="chipText(seg.m)">{{ chipText(seg.m) }}</b>
            </span>
          </template>
          <span v-if="busy" class="caret">▍</span>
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
          <span v-for="c in resultChips" :key="c.kind" class="mchip" :class="'mchip-' + c.kind">
            <svg v-if="c.kind === 'tool'" class="mi" viewBox="0 0 24 24"><path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L3 18l3 3 6.3-6.3a4 4 0 0 0 5.4-5.4l-2.6 2.6-2.1-.6-.6-2.1 2.3-2.9Z" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linejoin="round"/></svg>
            <svg v-else-if="c.kind === 'voice'" class="mi" viewBox="0 0 24 24"><rect x="9" y="3" width="6" height="11" rx="3" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M6 11a6 6 0 0 0 12 0M12 17v4" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linecap="round"/></svg>
            <svg v-else class="mi" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9" stroke="currentColor" stroke-width="1.5" fill="none"/><path d="M9 10h.01M15 10h.01M8.5 14.5a4.5 4.5 0 0 0 7 0" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linecap="round"/></svg>
            {{ CHIP_LABEL[c.kind] }}<b>{{ c.text }}</b>
          </span>
          <span class="chips-note">（预览不执行）</span>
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
/* R2 标记 chip（工具琥珀 / 语音青 / 表情绿，内联 SVG 16px stroke1.5，载荷截 24 字 tooltip 全文） */
.mchip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  margin: 0 4px;
  font: var(--font-11) var(--font-mono);
  border-radius: var(--r-pill);
  padding: 2px 10px;
  vertical-align: middle;
  cursor: help;
}
.mchip b { font-weight: 600; color: var(--text-1); }
.mchip .mi { width: 16px; height: 16px; flex: none; }
.mchip-tool { color: #f59e0b; background: rgba(245, 158, 11, 0.12); border: 1px solid rgba(245, 158, 11, 0.4); }
.mchip-voice { color: #22d3ee; background: rgba(34, 211, 238, 0.1); border: 1px solid rgba(34, 211, 238, 0.4); }
.mchip-sticker { color: #34d399; background: rgba(52, 211, 153, 0.1); border: 1px solid rgba(52, 211, 153, 0.4); }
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
.cid-wrap { display: flex; align-items: center; gap: 8px; }
.cid-select { width: 180px; flex: none; }
/* C1：UiSelect 触发器高度适配 28px 工具条行 */
.cid-select :deep(.ui-select-trigger) { height: 28px; font: var(--font-11) var(--font-mono); }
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
