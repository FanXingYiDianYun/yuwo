<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Send } from 'lucide-vue-next'
import { getProactiveLog, getProactiveQuota, getState as getProactiveState, sendProactive, type ProactiveEntry } from '../api'
import FormField from '../components/FormField.vue'
import EmptyState from '../components/EmptyState.vue'
import { useChatName } from '../composables/useChatName'
import UiSelect from '../components/UiSelect.vue'
import AppDrawer from '../components/AppDrawer.vue'

const chatId = ref('')
const content = ref('')
const trialOn = ref(false)
const sending = ref(false)
const result = ref<{ ok: boolean; text: string } | null>(null)

const quota = ref<{ month: string; used: number; limit: number; remaining: number; exhausted: boolean } | null>(null)
const quotaChat = ref('')

const logItems = ref<ProactiveEntry[]>([])
const logTotal = ref(0)
const logOffset = ref(0)
const logLoading = ref(false)
// UI-3f §5.4 E.3：默认 15 条 + 加载更多；内容点击 → 抽屉全文
const LOG_PAGE = 15
const drawerRow = ref<ProactiveEntry | null>(null)
const openRow = (it: ProactiveEntry) => { drawerRow.value = it }
const brief = (s: string) => (s.length > 24 ? s.slice(0, 24) + '…' : s)

// UI-3e C1 4.4：目标会话选择（/api/chats 并集别名 + 自定义 ID）
const { chats, refresh: refreshChats } = useChatName()
// 日志表「会话」列：命中并集显示「别名 · 原始 ID」，未命中仅原始 ID
const sessionLabel = (cid: string) => {
  const hit = chats.value.find((c) => c.chat_id === cid)
  return hit ? `${hit.alias} · ${cid}` : cid
}
const CUSTOM_ID = '__custom__'
const customMode = ref(false)
const chatSel = computed({
  get: () => (customMode.value ? CUSTOM_ID : chatId.value),
  set: (v) => {
    if (v === CUSTOM_ID) { customMode.value = true; chatId.value = '' }
    else { customMode.value = false; chatId.value = String(v); refreshQuota() }
  },
})
const chatItems = computed(() => [
  { label: '请选择会话', value: '' },
  ...chats.value.map((c) => ({ label: `${c.alias} · ${c.kind === 'group' ? '群' : '私'} · ${c.chat_id}`, value: c.chat_id })),
  { label: '自定义 ID', value: CUSTOM_ID },
])
const chatIdRe = /^(c2c|group):[0-9A-Za-z]{16,64}$/
const chatValid = computed(() => chatIdRe.test(chatId.value.trim()))
const contentLen = computed(() => [...content.value].length)
const contentValid = computed(() => contentLen.value >= 1 && contentLen.value <= 500)
const canSend = computed(() => chatValid.value && contentValid.value && !sending.value)

const STATUS_MAP: Record<string, { label: string; cls: string }> = {
  sent: { label: '已发送', cls: 'chip-ok' },
  trial: { label: '试运行', cls: 'chip-muted' },
  failed: { label: '失败', cls: 'chip-bad' },
  rejected_quota: { label: '频控拒绝', cls: 'chip-bad' },
}

async function refreshQuota() {
  const id = chatId.value.trim()
  if (!chatIdRe.test(id)) {
    quota.value = null
    quotaChat.value = ''
    return
  }
  try {
    const q = await getProactiveQuota(id)
    quota.value = q
    quotaChat.value = id
  } catch { /* toast 已提示 */ }
}

async function loadLog(reset = false) {
  logLoading.value = true
  try {
    const off = reset ? 0 : logOffset.value
    const r = await getProactiveLog(LOG_PAGE, off)
    logTotal.value = r.total
    logItems.value = reset ? r.items : [...logItems.value, ...r.items]
    logOffset.value = off + r.items.length
  } catch { /* toast 已提示 */ } finally {
    logLoading.value = false
  }
}

async function send() {
  if (!canSend.value) return
  sending.value = true
  result.value = null
  try {
    const r = await sendProactive(chatId.value.trim(), content.value)
    if (r.ok) {
      const remain = r.remaining != null ? `，本月剩余 ${r.remaining} 条` : ''
      result.value = { ok: true, text: r.trial ? '试运行：已记录，未实际发送' : `发送成功${remain}` }
      content.value = ''
    } else {
      result.value = { ok: false, text: r.error || '发送失败' }
    }
  } catch { /* toast 已提示 */ } finally {
    sending.value = false
    await refreshQuota()
    await loadLog(true)
  }
}

function fmtTime(ts: number): string {
  if (!ts) return '--'
  const d = new Date(ts * 1000)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

onMounted(async () => {
  try {
    const st = await getProactiveState()
    trialOn.value = st.trial_mode
  } catch { /* toast 已提示 */ }
  refreshChats()
  await loadLog(true)
})
</script>

<template>
  <div class="page-stack">
    <div class="head"><div class="eyebrow">PROACTIVE</div><h1 class="page-title">主动消息</h1></div>

    <div class="card reveal d1">
      <div class="card-title">主动说一句</div>

      <FormField label="目标会话" help="下拉为已知会话（别名 + 原始 ID）；也可选「自定义 ID」手输 c2c:… / group:…">
        <div class="chat-id-wrap">
          <UiSelect v-model="chatSel" :items="chatItems" :disabled="sending" placeholder="请选择会话" />
          <input v-if="customMode" v-model="chatId" class="input" placeholder="c2c:… 或 group:…" @input="refreshQuota" />
        </div>
      </FormField>
      <div class="quota-line">
        <template v-if="quota && quotaChat === chatId.trim()">
          本月已用 {{ quota.used }} / {{ quota.limit }}（{{ quota.month }}）
          <span v-if="quota.exhausted" class="quota-bad">额度已用完</span>
        </template>
        <template v-else>--</template>
      </div>

      <FormField label="内容">
        <textarea v-model="content" class="input content-input" rows="4" placeholder="想对TA说点什么…"></textarea>
      </FormField>
      <div class="char-count" :class="{ over: contentLen > 500 }">{{ contentLen }} / 500</div>

      <div class="actions">
        <button class="btn btn-primary" :disabled="!canSend" @click="send">发送</button>
      </div>
      <div v-if="trialOn" class="trial-hint">试运行开启中：发送仅记录不实际发出</div>
      <div v-if="result" class="result-line" :class="{ bad: !result.ok }">{{ result.text }}</div>
    </div>

    <div class="card reveal d2">
      <div class="card-title-row">
        <div class="card-title">发送记录</div>
        <button class="btn btn-secondary small" :disabled="logLoading" @click="loadLog(true)">刷新</button>
      </div>

      <table v-if="logItems.length" class="table">
        <thead>
          <tr><th class="th">时间</th><th class="th">会话</th><th class="th">内容</th><th class="th">状态</th></tr>
        </thead>
        <tbody>
          <tr v-for="it in logItems" :key="it.id" class="log-row" @click="openRow(it)">
            <td class="td nowrap">{{ fmtTime(it.sent_at) }}</td>
            <td class="td mono" :title="it.chat_id">{{ sessionLabel(it.chat_id) }}</td>
            <td class="td brief">{{ brief(it.content) }}</td>
            <td class="td">
              <span class="chip" :class="STATUS_MAP[it.status]?.cls ?? 'chip-muted'">
                {{ STATUS_MAP[it.status]?.label ?? it.status }}
              </span>
            </td>
          </tr>
        </tbody>
      </table>

      <EmptyState
        v-else-if="!logLoading"
        :icon="Send"
        title="还没有主动发送记录"
        description="在上方发送第一条主动消息后会出现在这里"
      />

      <div v-if="logItems.length < logTotal" class="more-row">
        <button class="btn btn-secondary" :disabled="logLoading" @click="loadLog()">加载更多</button>
      </div>

      <AppDrawer :open="!!drawerRow" @close="drawerRow = null">
        <template v-if="drawerRow">
          <div class="drawer-title">主动消息 · #{{ drawerRow.id }}</div>
          <dl class="drawer-kv">
            <dt>时间</dt><dd>{{ fmtTime(drawerRow.sent_at) }}</dd>
            <dt>会话</dt><dd class="mono">{{ sessionLabel(drawerRow.chat_id) }}</dd>
            <dt>状态</dt>
            <dd>
              <span class="chip" :class="STATUS_MAP[drawerRow.status]?.cls ?? 'chip-muted'">
                {{ STATUS_MAP[drawerRow.status]?.label ?? drawerRow.status }}
              </span>
            </dd>
          </dl>
          <pre class="drawer-full mono">{{ drawerRow.content }}</pre>
        </template>
      </AppDrawer>
    </div>

    <div class="card reveal d3">
      <div class="card-title">说明</div>
      <div class="hint">
        QQ 官方限制：每个会话（每个群/每个用户）每月最多 4 条主动消息，按自然月重置。主动消息不占用被动回复窗口。总开关关闭时无法发送；试运行开启时仅记录不发送。收到官方频控拒绝（40073001）后，该会话当月剩余额度按耗尽处理。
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
  margin-bottom: 12px;
}
.quota-line { font-size: var(--font-13); color: var(--text-2); margin: -6px 0 12px; }
.quota-bad { color: var(--danger); margin-left: 8px; }
.content-input { resize: vertical; }
.chat-id-wrap { display: flex; flex-direction: column; gap: 8px; }
.char-count { font-size: var(--font-12); color: var(--text-2); text-align: right; margin: -8px 0 12px; }
.char-count.over { color: var(--danger); }
.actions { display: flex; gap: 8px; }
.trial-hint { margin-top: 10px; font-size: 13px; color: var(--accent); }
.result-line { margin-top: 10px; font-size: var(--font-13); color: var(--ok); }
.result-line.bad { color: var(--danger); }
.table { width: 100%; border-collapse: collapse; }
.log-row { cursor: pointer; }
.log-row:hover .td { background: var(--surface-2, rgba(128, 128, 128, 0.06)); }
.brief { max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.drawer-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 10px; }
.drawer-kv { display: grid; grid-template-columns: auto 1fr; gap: 4px 12px; margin: 0 0 10px; }
.drawer-kv dt { color: var(--text-2); font-size: var(--font-12); }
.drawer-kv dd { margin: 0; font-size: var(--font-13); }
.drawer-full {
  white-space: pre-wrap;
  word-break: break-all;
  font-size: var(--font-13);
  background: var(--surface-2, rgba(128, 128, 128, 0.08));
  padding: 10px 12px;
  border-radius: 8px;
  margin: 0;
}
.mono { font-family: var(--font-mono); font-size: var(--font-12); }
.nowrap { white-space: nowrap; }
.hint { font-size: var(--font-13); color: var(--text-2); }
.chip { font-size: var(--font-12); padding: 2px 8px; border-radius: 8px; }
.chip-ok { color: var(--ok); }
.chip-muted { color: var(--text-2); }
.chip-bad { color: var(--danger); }
</style>
