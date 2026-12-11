<script setup lang="ts">
// UI-3f §3.2 对话记录页（观测组）：左右分栏（3:2，<900px 堆叠）——
// 左列会话列表（别名 chip + 铅笔行内改名 + 来源徽标 + 类型 + 最后时间 + 当日条数）；
// 右列时间线（role chip + 时间 + trial 徽标 + 控制符 parseSegments 同款 chip，不裸露字面）；
// 顶部「加载更早」= 同日 offset += limit，耗尽回退 dates[i-1]。
// 别名显示点第 5 处：useChatName（记忆页铅笔保留，两处互指同一会话别名）。
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { MessageSquare } from 'lucide-vue-next'
import {
  getChats, getChatlog, getChatlogDates, putChatAlias, deleteChatAlias,
  type ChatItem,
} from '../api'
import { useChatName } from '../composables/useChatName'
import { toast } from '../components/toast'
import UiSelect from '../components/UiSelect.vue'

// ---------- 控制符分段（DebugChatView 同款 parseSegments/markerKind，A5 不裸露字面） ----------
type MarkerKind = 'tool' | 'voice' | 'sticker'
interface MarkerInfo { kind: MarkerKind; raw: string; complete: boolean }
type Seg = { t: 'text'; v: string } | { t: 'marker'; m: MarkerInfo }
function markerKind(m: string): MarkerKind {
  const inner = m.replace(/^\[\[/, '').replace(/\]\]$/, '')
  if (inner.startsWith('表情')) return 'sticker'
  if (inner.toUpperCase().startsWith('VOICE')) return 'voice'
  return 'tool'
}
function markerPayload(m: MarkerInfo): string {
  let inner = m.raw.replace(/^\[\[/, '').replace(/\]\]$/, '')
  if (m.kind === 'tool') {
    inner = inner.replace(/^tool:/, '')
    if (inner.startsWith('bash:')) inner = inner.slice(5)
  } else if (m.kind === 'sticker') inner = inner.replace(/^表情:/, '')
  else if (m.kind === 'voice') inner = inner.replace(/^voice:/i, '')
  return inner
}
const CHIP_LABEL: Record<MarkerKind, string> = { tool: '工具', voice: '语音', sticker: '表情' }
function chipText(m: MarkerInfo): string {
  const p = markerPayload(m)
  if (p.length <= 24) return p
  const c = Array.from(p)
  return c.slice(0, 10).join('') + '…' + c.slice(-13).join('')
}
function parseSegments(raw: string): Seg[] {
  const segs: Seg[] = []
  let i = 0
  while (i < raw.length) {
    if (raw[i] === '[' && raw[i + 1] === '[') {
      const close = raw.indexOf(']]', i + 2)
      if (close >= 0) {
        segs.push({ t: 'marker', m: { kind: markerKind(raw.slice(i, close + 2)), raw: raw.slice(i, close + 2), complete: true } })
        i = close + 2
      } else {
        segs.push({ t: 'marker', m: { kind: markerKind(raw.slice(i)), raw: raw.slice(i), complete: false } })
        i = raw.length
      }
    } else {
      const nx = raw.indexOf('[[' , i)
      const end = nx >= 0 ? nx : raw.length
      segs.push({ t: 'text', v: raw.slice(i, end) })
      i = end
    }
  }
  return segs
}

// ---------- 数据 ----------
const dates = ref<string[]>([])
const date = ref('')
const search = ref('')
let searchTimer: ReturnType<typeof setTimeout> | null = null

const allChats = ref<ChatItem[]>([])
const { chatName, refresh: refreshChats } = useChatName()

const activeChat = ref('') // 选中的 chat_id（'' = 未选）
const rows = ref<Record<string, unknown>[]>([])
const total = ref(0)
const offset = ref(0)
const loadingMore = ref(false)
const PAGE = 100
// 当日全量条数（左侧列表计数；选中会话后右列走 chat_id 过滤 + offset 游标）
const dayRows = ref<Record<string, unknown>[]>([])

function fmtTime(t: unknown): string {
  const s = String(t ?? '')
  // rfc3339（+08:00）→ HH:MM:SS
  const m = s.match(/T(\d{2}:\d{2}:\d{2})/)
  return m ? m[1] : s.slice(11, 19)
}

function countByChat(list: Record<string, unknown>[]): Map<string, number> {
  const m = new Map<string, number>()
  for (const r of list) {
    const c = String(r.chat_id ?? '')
    m.set(c, (m.get(c) ?? 0) + 1)
  }
  return m
}
const dayCounts = computed(() => countByChat(dayRows.value))

function lastTsOf(list: Record<string, unknown>[], chatId: string): string {
  let max = ''
  for (const r of list) if (String(r.chat_id ?? '') === chatId) {
    const t = String(r.t ?? '')
    if (t > max) max = t
  }
  return max ? fmtTime(max) : ''
}

// 会话列表行 = /api/chats 并集（含 last_ts），按当日条数 DESC 排（无当日记录沉底）
const sortedChats = computed(() =>
  [...allChats.value].sort((a, b) => (dayCounts.value.get(b.chat_id) ?? 0) - (dayCounts.value.get(a.chat_id) ?? 0)),
)

// 右列时间线 = 选中会话当日 rows（chat_id 精确过滤；offset 尾部游标：先取最新 PAGE 条，
// 「加载更早」= offset += PAGE；服务端已按文件顺序，前端按时间正序展示）
function visibleRows(): Record<string, unknown>[] {
  if (!activeChat.value) return []
  const list = rows.value.slice().reverse() // 尾部游标逆序 → 时间正序
  return search.value.trim()
    ? list.filter((r) => String(r.text ?? '').includes(search.value.trim()))
    : list
}

async function loadDates() {
  try {
    dates.value = (await getChatlogDates()).dates
    if (!date.value && dates.value.length) date.value = dates.value[0] // 默认最新
  } catch { /* toast 已提示 */ }
}

async function loadChats() {
  try {
    allChats.value = (await getChats()).items
  } catch { /* 列表留空 */ }
  await refreshChats()
}

async function loadDay() {
  rows.value = []
  dayRows.value = []
  total.value = 0
  offset.value = 0
  if (!date.value) return
  try {
    const r = await getChatlog(date.value)
    dayRows.value = r.rows
    total.value = r.total
    await selectChat(activeChat.value)
  } catch { /* 缺文件 404 → 空态 */ }
}

// 选中会话 → 拉当日该会话 rows（offset=0 ≡ 最新 PAGE 条）
async function selectChat(chatId: string) {
  activeChat.value = chatId
  rows.value = []
  total.value = 0
  offset.value = 0
  if (!chatId || !date.value) return
  try {
    const r = await getChatlog(date.value, PAGE, chatId, 0)
    rows.value = r.rows
    total.value = r.total
  } catch { /* 空态 */ }
}

// 加载更早：同日 offset += PAGE；rows 取完（offset ≥ 该会话过滤后基数）→ 回退 dates[i-1]
async function loadMore() {
  if (!activeChat.value || loadingMore.value) return
  loadingMore.value = true
  try {
    const r = await getChatlog(date.value, PAGE, activeChat.value, offset.value + PAGE)
    // 服务端尾部游标：offset 起再往前 PAGE 条；返回空 = 取尽
    if (r.rows.length === 0) {
      const idx = dates.value.indexOf(date.value)
      if (idx < dates.value.length - 1) {
        date.value = dates.value[idx + 1]
        await loadDay()
        await selectChat(activeChat.value)
      } else {
        toast('已到最后一天')
      }
      return
    }
    rows.value = [...r.rows, ...rows.value]
    total.value = r.total
    offset.value += PAGE
  } catch { /* toast 已提示 */ } finally {
    loadingMore.value = false
  }
}

// 搜索防抖 200ms（当日文本过滤，右列内存过滤）
function onSearch() {
  if (searchTimer) clearTimeout(searchTimer)
  searchTimer = setTimeout(() => { /* 触发 visibleRows 重算（响应式） */ }, 200)
}

// ---------- 铅笔行内改名（UI-3e 4.5 同源：PUT/DELETE /api/chats/alias，1~24 字） ----------
const renaming = ref('')
const renameValue = ref('')
const renameSaving = ref(false)
function startRename(cid: string) {
  if (!cid || renaming.value) return
  renaming.value = cid
  renameValue.value = chatName(cid)
}
async function confirmRename() {
  const cid = renaming.value
  const name = renameValue.value.trim()
  if (!cid) return
  if (!name || Array.from(name).length > 24) {
    toast('会话名需 1~24 字符', false)
    return
  }
  renameSaving.value = true
  try {
    await putChatAlias(cid, name)
    await refreshChats()
    toast('已保存会话名')
  } catch { /* toast 已提示 */ } finally {
    renameSaving.value = false
    renaming.value = ''
    renameValue.value = ''
  }
}
function resetAlias(cid: string) {
  deleteChatAlias(cid).then(() => refreshChats()).catch(() => {})
}

// UI-3g W2：复制完整 chat_id（剪贴板；无 http 降级 → textarea 兜底），toast「已复制」
async function copyId(cid: string) {
  if (!cid) return
  try {
    await navigator.clipboard.writeText(cid)
    toast('已复制')
  } catch {
    const ta = document.createElement('textarea')
    ta.value = cid
    ta.style.position = 'fixed'
    ta.style.opacity = '0'
    document.body.appendChild(ta)
    ta.select()
    try { document.execCommand('copy'); toast('已复制') } catch { toast('复制失败', false) }
    document.body.removeChild(ta)
  }
}

// UI-3g W2：行 1 别名（空别名 → 显示 chat_id 原文）
function aliasOf(c: ChatItem): string {
  return c.alias ? c.alias : c.chat_id
}

function onDateChange() {
  loadDay()
}

onMounted(async () => {
  await Promise.all([loadDates(), loadChats()])
  await loadDay()
})
onBeforeUnmount(() => {
  if (searchTimer) clearTimeout(searchTimer)
})

const activeChatItem = computed(() => allChats.value.find((c) => c.chat_id === activeChat.value))
const canLoadMore = computed(() => offset.value + PAGE < total.value)
</script>

<template>
  <div class="chatlog-page">
    <div class="head">
      <div class="eyebrow">CHATS · LOG</div>
      <h1 class="page-title">对话记录</h1>
    </div>

    <!-- 页头：日期下拉（默认最新）+ 搜索（当日文本，防抖 200ms） -->
    <div class="toolbar">
      <UiSelect v-model="date" class="date-sel" :items="dates.map((d) => ({ label: d, value: d }))" placeholder="选择日期" @change="onDateChange()" />
      <input v-model="search" class="input search-input" placeholder="搜索当日消息文本…" @input="onSearch()" />
      <button v-if="activeChat" class="btn btn-secondary load-earlier" :disabled="!canLoadMore || loadingMore" @click="loadMore">
        <MessageSquare :size="12" /> 加载更早
      </button>
    </div>

    <!-- 左右分栏：左列会话（3 份）右列时间线（2 份）；<900px 堆叠 -->
    <div class="split">
      <!-- 左列：会话列表 -->
      <div class="card pane pane-left">
        <div class="pane-title">会话（{{ allChats.length }}）</div>
        <div v-if="allChats.length === 0" class="empty-hint">暂无会话记录</div>
        <div
          v-for="c in sortedChats"
          :key="c.chat_id"
          class="chat-row"
          :class="{ active: c.chat_id === activeChat }"
          @click="selectChat(c.chat_id)"
        >
          <!-- UI-3g W2 行1：别名(15px/500) + 类型徽标 + 来源徽标 + 当日条数(mono 右对齐) -->
          <div class="chat-line1">
            <template v-if="renaming === c.chat_id">
              <input v-model="renameValue" class="input rename-input" :maxlength="24" @keyup.enter="confirmRename()" @keyup.esc="renaming = ''" />
            </template>
            <template v-else>
              <span class="chat-alias" :title="c.alias ? '自定义别名' : '无别名，显示原始 ID'">{{ aliasOf(c) }}</span>
              <span class="kind-badge">{{ c.kind === 'group' ? '群' : '私' }}</span>
              <span class="src-badge" :class="'src-' + c.source">{{ c.source === 'manual' ? '手动' : c.source === 'auto' ? '自动' : '默认' }}</span>
            </template>
            <span class="count ml-auto" :class="{ zero: !(dayCounts.get(c.chat_id) ?? 0) }">
              {{ dayCounts.get(c.chat_id) ?? 0 }} 条
            </span>
            <span v-if="renaming === c.chat_id" class="rename-actions">
              <button class="btn btn-link" :disabled="renameSaving" @click.stop="confirmRename()">保存</button>
              <button class="btn btn-link" @click.stop="renaming = ''; renameValue = ''">取消</button>
            </span>
            <template v-else>
              <button class="pencil" title="重命名会话（改的是同一会话别名，记忆页铅笔同源）" @click.stop="startRename(c.chat_id)">✎</button>
              <button class="pencil copy" title="复制完整会话 ID" @click.stop="copyId(c.chat_id)">⧉</button>
            </template>
          </div>
          <!-- UI-3g W2 行2：完整 chat_id(mono 11px) + 最后时间 -->
          <div class="chat-line2">
            <span class="chat-id">{{ c.chat_id }}</span>
            <span class="ts" v-if="lastTsOf(dayRows, c.chat_id)">{{ lastTsOf(dayRows, c.chat_id) }}</span>
            <button v-if="c.source !== 'default'" class="btn btn-link reset" title="清除手动别名" @click.stop="resetAlias(c.chat_id)">恢复</button>
          </div>
        </div>
      </div>

      <!-- 右列：消息时间线 -->
      <div class="card pane pane-right">
        <div class="pane-title" v-if="activeChat">
          {{ chatName(activeChat) }}
          <span class="sub">{{ activeChatItem?.kind === 'group' ? '群' : '私' }} · 共 {{ total }} 条</span>
        </div>
        <div v-else class="empty-hint">选择左侧会话查看当日时间线</div>

        <div v-if="activeChat" class="timeline">
          <template v-for="(r, i) in visibleRows()" :key="i">
            <div class="tl-row" :class="'role-' + String(r.role ?? 'user')">
              <span class="role-chip">{{ r.role === 'assistant' ? '鱼窝' : '对方' }}</span>
              <span class="ts">{{ fmtTime(r.t) }}</span>
              <span v-if="r.trial === true || r.trial === 'true'" class="trial-badge">试运行</span>
              <div class="tl-text">
                <template v-for="(seg, si) in parseSegments(String(r.text ?? ''))" :key="si">
                  <template v-if="seg.t === 'text'">{{ seg.v }}</template>
                  <span v-else class="mchip" :class="'mchip-' + seg.m.kind" :title="seg.m.raw.replace(/^\[\[/, '').replace(/\]\]$/, '')">
                    {{ CHIP_LABEL[seg.m.kind] }}<b v-if="chipText(seg.m)">{{ chipText(seg.m) }}</b>
                  </span>
                </template>
              </div>
            </div>
          </template>
          <div v-if="visibleRows().length === 0" class="empty-hint">当日该会话无匹配记录</div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.chatlog-page { display: flex; flex-direction: column; gap: 14px; }
.page-title { font-size: 16px; font-weight: 600; margin: 0; }
.toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.date-sel { min-width: 140px; }
.search-input { flex: 1; min-width: 160px; }
.load-earlier { display: inline-flex; align-items: center; gap: 5px; }

/* 3:2 分栏；<900px 堆叠 */
.split {
  display: grid;
  grid-template-columns: 3fr 2fr;
  gap: 14px;
  align-items: start;
}
@media (max-width: 900px) {
  .split { grid-template-columns: 1fr; }
}
.pane { padding: 14px; }
.pane-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 10px; }
.pane-title .sub { font-size: var(--font-12); color: var(--text-2); font-weight: 400; margin-left: 6px; }
.empty-hint { font-size: var(--font-13); color: var(--text-2); padding: 14px 0; text-align: center; }

.chat-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px 10px;
  border-radius: 8px;
  cursor: pointer;
  border: 1px solid transparent;
}
.chat-row:hover { background: rgba(255, 255, 255, 0.04); }
.chat-row.active { border-color: var(--line2); background: var(--bg-glass); }
/* UI-3g W2 行1：别名 + 类型徽标 + 来源徽标 + 当日条数(ml-auto 右对齐) */
.chat-line1 { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
/* UI-3g W2 行2：完整 chat_id + 最后时间 + 恢复按钮 */
.chat-line2 { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; font-size: var(--font-11); color: var(--text-3); }
.chat-alias { font-size: 15px; font-weight: 500; color: var(--text-1); }
.chat-id { font-family: var(--font-mono); font-size: 11px; color: var(--text-3); word-break: break-all; }
.ml-auto { margin-left: auto; }
.rename-input { width: 140px; height: 26px; }
.src-badge {
  font-size: var(--font-11);
  padding: 1px 6px;
  border-radius: var(--r-pill);
}
.src-manual { color: var(--ok); }
.src-auto { color: var(--acc); }
.src-default { color: var(--text-3); }
.kind-badge {
  font-size: var(--font-11);
  padding: 1px 6px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line2);
  color: var(--text-2);
}
.count { font-family: var(--font-mono); font-size: var(--font-11); color: var(--text-2); }
.count.zero { opacity: 0.45; }
.pencil {
  background: none;
  border: none;
  color: var(--text-3);
  cursor: pointer;
  font-size: var(--font-13);
  padding: 0 4px;
}
.pencil:hover { color: var(--acc); }
.rename-actions { display: inline-flex; gap: 6px; }
.reset { font-size: var(--font-11); }

.timeline { display: flex; flex-direction: column; gap: 10px; }
.tl-row {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  flex-wrap: wrap;
}
.role-chip {
  font-size: var(--font-12);
  padding: 1px 8px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line2);
  color: var(--text-2);
  flex-shrink: 0;
}
.tl-row.role-assistant .role-chip { color: var(--acc); border-color: var(--acc); }
.ts { font-size: var(--font-11); color: var(--text-3); flex-shrink: 0; }
.trial-badge {
  font-size: var(--font-11);
  padding: 1px 6px;
  border-radius: var(--r-pill);
  color: var(--warn);
  border: 1px solid rgba(251, 191, 36, 0.4);
}
.tl-text {
  flex: 1;
  min-width: 120px;
  font-size: var(--font-13);
  line-height: 1.6;
  word-break: break-word;
}
/* 控制符 chip（DebugChatView 同款配色） */
.mchip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 1px 7px;
  margin: 0 2px;
  border-radius: var(--r-pill);
  font-size: var(--font-12);
  border: 1px solid var(--line2);
  background: var(--bg-glass);
}
.mchip-tool { color: #f59e0b; }
.mchip-voice { color: var(--acc); }
.mchip-sticker { color: var(--ok); }
.mchip b { font-weight: 600; }
</style>
