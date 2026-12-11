<script setup lang="ts">
// UI-3e D4：记忆库四标签（记忆 / 人物记忆 / 做梦与梦日志 / 提取设置）。
// 「做梦与梦日志」自 MoodView 迁入（状态卡+手动整理+梦日志表）；旧路径 /persona/mood 重定向到
// /persona/persona?tab=mood（心情已归人格页）。tab 接 route.query.tab，直访+刷新保持。
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { Brain, Database, MoonStar, Pencil, User, X } from 'lucide-vue-next'
import {
  addMemory, deleteMemory, deletePerson, getConfig, getMemories, getPersons, getExtractScope,
  putConfig, putExtractScope, getDreamLog, getDreamStatus, runMemoryDream, putChatAlias,
  updateMemoryItem, getMemoryProtected, deleteMemoryProtect, addMemoryProtect,
  type ExtractScope, type MemoryItem, type PersonItem, type DreamLogRow, type DreamStatus,
} from '../api'
import { toast } from '../components/toast'
import EmptyState from '../components/EmptyState.vue'
import UiSelect from '../components/UiSelect.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import { usePolling } from '../composables/usePolling'
import { useChatName } from '../composables/useChatName'

// UI-3e C1 4.4：记忆来源 chip 显示会话别名（未命中并集时回退默认口径，同后端）
const { chatName, refresh: refreshChats } = useChatName()
// UI-3e C1 4.5：会话 chip 旁铅笔 → 行内输入（1~24 字符）保存为 manual（可覆盖 auto）
const editingChat = ref('')      // 正在改名的 chat_id（''=无）
const editingName = ref('')
const renaming = ref(false)
function startRename(cid: string) {
  if (!cid || editingChat.value) return
  editingChat.value = cid
  editingName.value = chatName(cid)
}
async function confirmRename() {
  const cid = editingChat.value
  const name = editingName.value.trim()
  if (!cid) return
  if (!name || [...name].length > 24) {
    toast('会话名需 1~24 字符', false)
    return
  }
  renaming.value = true
  try {
    await putChatAlias(cid, name)
    await refreshChats()
    toast('已保存会话名')
  } catch { /* toast 已提示 */ } finally {
    renaming.value = false
    editingChat.value = ''
    editingName.value = ''
  }
}
function cancelRename() {
  editingChat.value = ''
  editingName.value = ''
}

// ---------- tab = route.query.tab（缺省 mem） ----------
type Tab = 'mem' | 'person' | 'dream' | 'extract'
const route = useRoute()
const router = useRouter()
function tabFromQuery(): Tab {
  const t = route.query.tab
  const v = Array.isArray(t) ? t[0] : t
  return v === 'person' || v === 'dream' || v === 'extract' ? v : 'mem'
}
const tab = ref<Tab>(tabFromQuery())
watch(() => route.query.tab, () => { tab.value = tabFromQuery() })
function setTab(t: Tab) {
  if (t === tab.value) return
  router.replace({ query: { ...route.query, tab: t === 'mem' ? undefined : t } })
}

const items = ref<MemoryItem[]>([])
const total = ref(0)
const offset = ref(0)
const limit = 50
const loading = ref(true)
const search = ref('')
const newContent = ref('')
const extractOn = ref(true)
const extractLoaded = ref(false)

const personItems = ref<PersonItem[]>([])
const personTotal = ref(0)
const personOffset = ref(0)
const personLoading = ref(true)
const personUser = ref('')

const newValid = computed(() => {
  const n = [...newContent.value.trim()].length
  return n >= 1 && n <= 500
})

async function load(reset = false) {
  loading.value = true
  try {
    const q = search.value.trim() || undefined
    const r = await getMemories(q, limit, reset ? 0 : offset.value)
    total.value = r.total
    items.value = reset ? r.items : [...items.value, ...r.items]
    offset.value = reset ? r.items.length : offset.value + r.items.length
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

async function doSearch() {
  await load(true)
}

async function add() {
  try {
    const r = await addMemory(newContent.value.trim())
    if (r.ok) {
      toast('已添加')
      newContent.value = ''
      await load(true)
    } else {
      toast(r.error || '添加失败', false)
    }
  } catch { /* toast 已提示 */ }
}

async function remove(m: MemoryItem) {
  try {
    await deleteMemory(m.id)
    items.value = items.value.filter((x) => x.id !== m.id)
    total.value = Math.max(0, total.value - 1)
    toast('已删除')
  } catch { /* toast 已提示 */ }
}

// ---------- UI-3f §4.3：行内编辑 + 做梦保护徽标 ----------
// 铅笔 → 行内 textarea（字数 0/500，>500 禁保存）→ 保存 PUT /api/memory/item（清洗后写回，
// 后端自动加入 dream 保护名单）→ toast。受保护徽标 + 「解除保护」（DELETE /api/memory/protect/{id}）。
const editingId = ref(0)          // 正在编辑的记忆 id（0 = 无）
const editText = ref('')
const editSaving = ref(false)
const protectedIds = ref<Set<number>>(new Set())

async function loadProtected() {
  try {
    const r = await getMemoryProtected()
    protectedIds.value = new Set(r.ids)
  } catch { /* 徽标留空不阻塞 */ }
}

function startEdit(m: MemoryItem) {
  if (editingId.value !== 0) return
  editingId.value = m.id
  editText.value = m.content
}
function cancelEdit() {
  editingId.value = 0
  editText.value = ''
}
const editLen = computed(() => Array.from(editText.value).length)
const editValid = computed(() => editLen.value >= 1 && editLen.value <= 500)

async function saveEdit() {
  const id = editingId.value
  const target = items.value.find((m) => m.id === id)
  if (!target) return
  const text = editText.value.trim()
  if (!text || text.length > 500) return
  editSaving.value = true
  try {
    const r = await updateMemoryItem(id, text)
    if (r.ok) {
      target.content = text
      protectedIds.value.add(id) // 后端已自动加保护；本地即时徽标
      toast('已保存（该条已加入做梦保护，不再被自动整理）')
      cancelEdit()
    }
  } catch { /* toast 已提示 */ } finally {
    editSaving.value = false
  }
}

async function unprotect(id: number) {
  try {
    const r = await deleteMemoryProtect(id)
    if (r.removed) {
      protectedIds.value.delete(id)
      toast('已解除保护（该条重新进入做梦候选）')
    }
  } catch { /* toast 已提示 */ }
}

// UI-3g Z5：记忆主动保护（盾牌 → POST 添加；幂等，徽标即时翻转）
async function protect(id: number) {
  try {
    await addMemoryProtect(id)
    protectedIds.value.add(id)
    toast('已加入做梦保护（不再被自动整理）')
  } catch { /* toast 已提示 */ }
}

async function loadPersons(reset = false) {
  personLoading.value = true
  try {
    const u = personUser.value.trim() || undefined
    const r = await getPersons(u, undefined, limit, reset ? 0 : personOffset.value)
    personTotal.value = r.total
    personItems.value = reset ? r.items : [...personItems.value, ...r.items]
    personOffset.value = reset ? r.items.length : personOffset.value + r.items.length
  } catch { /* toast 已提示 */ } finally {
    personLoading.value = false
  }
}

function searchPersons() {
  loadPersons(true)
}

async function removePerson(p: PersonItem) {
  try {
    await deletePerson(p.id)
    personItems.value = personItems.value.filter((x) => x.id !== p.id)
    personTotal.value = Math.max(0, personTotal.value - 1)
    toast('已删除')
  } catch { /* toast 已提示 */ }
}

// 提取设置
const extractScope = ref<ExtractScope>('')

async function loadExtractScope() {
  try {
    extractScope.value = (await getExtractScope()).scope
  } catch { /* toast 已提示 */ }
}

async function setExtractScope(v: ExtractScope) {
  const old = extractScope.value
  extractScope.value = v
  try {
    await putExtractScope(v)
    toast('已保存')
  } catch {
    extractScope.value = old
  }
}

async function loadExtractFlag() {
  try {
    const cfg = await getConfig()
    extractOn.value = cfg.memory_extract_enabled
  } catch { /* toast 已提示 */ } finally {
    extractLoaded.value = true
  }
}

async function toggleExtract(v: boolean) {
  const old = extractOn.value
  extractOn.value = v
  try {
    await putConfig({ memory_extract_enabled: v })
    toast('已保存')
  } catch {
    extractOn.value = old
  }
}

function fmtTime(ts: number): string {
  if (!ts) return '--'
  const d = new Date(ts * 1000)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

// ---------- D4：做梦与梦日志（自 MoodView 迁入） ----------
const dreamStatus = ref<DreamStatus | null>(null)
const dreamLog = ref<DreamLogRow[]>([])
const dreaming = ref(false)
const logExpanded = ref(false)

const DREAM_STATUS: Record<string, { label: string; cls: string }> = {
  done: { label: '已完成', cls: 'chip-ok' },
  rejected: { label: '已拒收', cls: 'chip-danger' },
  skipped: { label: '已跳过（节流）', cls: 'chip-muted' },
  error: { label: '出错', cls: 'chip-danger' },
}

function lastDreamText(s: DreamStatus | null): string {
  if (!s || !s.last_at) return '从未'
  const sec = Math.max(0, Math.floor(Date.now() / 1000) - s.last_at)
  if (sec < 3600) return `${sec} 秒前`
  if (sec < 86400) return `${Math.floor(sec / 3600)} 小时前`
  if (sec < 86400 * 30) return `${Math.floor(sec / 86400)} 天前`
  if (sec < 86400 * 365) return `${Math.floor(sec / (86400 * 30))} 个月前`
  return '超过一年'
}

// UI-3f §5.4 E.3：梦日志默认 15 行；skipped/超限行折叠「另有 N 次」
const LOG_ROWS = 15
const visibleLog = computed(() => {
  if (logExpanded.value) return dreamLog.value
  const rows = dreamLog.value.filter((r) => r.status !== 'skipped')
  return rows.slice(0, LOG_ROWS)
})
const hiddenCount = computed(() => dreamLog.value.length - visibleLog.value.length)

async function loadDream() {
  try {
    const [st, lg] = await Promise.all([getDreamStatus(), getDreamLog(30)])
    dreamStatus.value = st
    dreamLog.value = lg.items
  } catch { /* toast 已提示 */ }
}

async function runDream() {
  dreaming.value = true
  try {
    const r = await runMemoryDream(true)
    if (r.groups > 0) {
      toast(`整理完成：合并 ${r.merged} 条、删除 ${r.dropped} 条`)
    } else {
      toast('已跳过（24h 内）')
    }
    await loadDream()
  } catch { /* toast 已提示 */ } finally {
    dreaming.value = false
  }
}

// 做梦状态 15s 轮询（document.hidden 暂停，usePolling 内置）
const dreamPoller = usePolling(async () => {
  try { dreamStatus.value = await getDreamStatus() } catch { /* 保留旧数据 */ }
}, 15000)

onMounted(() => {
  refreshChats()
  load(true)
  loadExtractFlag()
  loadPersons(true)
  loadExtractScope()
  loadDream()
  loadProtected()
  dreamPoller.start()
})
onBeforeUnmount(() => dreamPoller.stop())
</script>
<template>
  <div class="memory-view">
    <div class="head">
      <div class="eyebrow">MEMORY · PEOPLE · EXTRACT</div>
      <h1 class="page-title">记忆库</h1>
      <div class="tabs">
        <button class="tab" :class="{ on: tab === 'mem' }" @click="setTab('mem')">
          <Database :size="14" /> 记忆 <span class="tab-n">{{ total }}</span>
        </button>
        <button class="tab" :class="{ on: tab === 'person' }" @click="setTab('person')">
          <User :size="14" /> 人物记忆 <span class="tab-n">{{ personTotal }}</span>
        </button>
        <button class="tab" :class="{ on: tab === 'dream' }" @click="setTab('dream')">
          <MoonStar :size="14" /> 做梦与梦日志 <span v-if="dreamLog.length" class="tab-n">{{ dreamLog.length }}</span>
        </button>
        <button class="tab" :class="{ on: tab === 'extract' }" @click="setTab('extract')">
          <Brain :size="14" /> 提取设置
        </button>
      </div>
    </div>

    <!-- 标签 1：记忆 -->
    <div v-show="tab === 'mem'" class="panel">
      <section class="card reveal d1">
        <div class="toolbar">
          <input
            v-model="search"
            class="input search"
            placeholder="搜索记忆内容（回车搜索）"
            @keydown.enter="doSearch"
          />
          <button class="btn btn-secondary" :disabled="loading" @click="doSearch">搜索</button>
          <span class="count">共 {{ total }} 条</span>
        </div>
        <div class="add-row">
          <input v-model="newContent" class="input add-input" placeholder="手动添加一条记忆…" />
          <button class="btn btn-primary" :disabled="!newValid" @click="add">添加</button>
        </div>
        <div v-if="items.length" class="mem-list">
          <article v-for="m in items" :key="m.id" class="mem-card spot">
            <!-- UI-3f §4.3：铅笔 → 行内 textarea（字数 0/500，>500 禁保存）；受保护徽标 + 解除保护 -->
            <template v-if="editingId === m.id">
              <textarea
                v-model="editText"
                class="mem-edit"
                rows="2"
                :maxlength="500"
                @keydown.esc.prevent="cancelEdit"
              />
              <div class="mem-edit-bar">
                <span class="mem-edit-count" :class="{ over: editLen > 500 }">{{ editLen }} / 500</span>
                <button class="btn btn-link" :disabled="editSaving || !editValid" @click="saveEdit()">保存</button>
                <button class="btn btn-link" @click="cancelEdit()">取消</button>
              </div>
            </template>
            <template v-else>
              <p class="mem-text">{{ m.content }}</p>
              <div class="mem-meta">
                <template v-if="m.chat_id">
                  <!-- UI-3e C1 4.5：会话 chip + 铅笔 → 行内改名 -->
                  <span v-if="editingChat !== m.chat_id" class="chat-chip" :title="m.chat_id">{{ chatName(m.chat_id) }}<button class="icon-btn" title="重命名会话" @click="startRename(m.chat_id)"><Pencil :size="11" /></button></span>
                  <form v-else class="chat-rename" @submit.prevent="confirmRename">
                    <input v-model="editingName" class="rename-input" :maxlength="24" placeholder="会话名（1~24 字）" @keydown.esc.prevent="cancelRename" />
                    <button type="submit" class="icon-btn" title="保存" :disabled="renaming"><svg viewBox="0 0 24 24" width="13" height="13"><path d="M5 12l5 5L20 7" stroke="currentColor" stroke-width="2.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg></button>
                    <button type="button" class="icon-btn" title="取消" @click="cancelRename"><X :size="13" /></button>
                  </form>
                </template>
                <span v-else class="tc">（全局）</span>
                <span v-if="protectedIds.has(m.id)" class="protect-badge" title="已加入做梦保护：不参与 LLM 自动整理">
                  受保护
                </span>
                <!-- UI-3g Z5：盾牌按钮——未保护「保护」/ 已保护「取消保护」 -->
                <button v-if="protectedIds.has(m.id)" class="icon-btn" title="取消保护（该条重新进入做梦候选）" @click="unprotect(m.id)">
                  <svg viewBox="0 0 24 24" width="13" height="13"><path d="M5 11V7a7 7 0 0 1 14 0v4M5 11h14v8H5zM12 11v3" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg>
                </button>
                <button v-else class="icon-btn" title="保护（加入做梦保护，不再被自动整理）" @click="protect(m.id)">
                  <svg viewBox="0 0 24 24" width="13" height="13"><path d="M12 3l7 3v5c0 4.5-3 8.5-7 10-4-1.5-7-5.5-7-10V6l7-3z" stroke="currentColor" stroke-width="1.8" fill="none" stroke-linejoin="round"/></svg>
                </button>
                <button class="icon-btn" title="编辑" @click="startEdit(m)"><Pencil :size="13" /></button>
                <span class="mem-time">{{ fmtTime(m.last_hit_at) }}</span>
                <button class="icon-btn danger" title="删除" @click="remove(m)"><X :size="13" /></button>
              </div>
            </template>
          </article>
        </div>
        <EmptyState v-else-if="!loading" :icon="Brain" title="还没有记忆" description="对话中值得记住的事实会自动出现在这里，也可以在上方手动添加" />
        <div v-if="items.length < total" class="more-row">
          <button class="btn btn-secondary" :disabled="loading" @click="load()">加载更多</button>
        </div>
      </section>
    </div>

    <!-- 标签 2：人物记忆 -->
    <div v-show="tab === 'person'" class="panel">
      <section class="card reveal d1">
        <div class="hint">
          人物记忆跟随用户（跨会话生效）：对话中用户本人透露的称呼、喜好、特征会自动记录，并注入该用户后续对话。入库前经过安全页的泄漏防护。每用户上限 50 条。
        </div>
        <div class="toolbar mt-10 mb-14">
          <input v-model="personUser" class="input search" placeholder="按用户 openid 筛选（可空）" @keydown.enter="searchPersons" />
          <button class="btn btn-secondary" :disabled="personLoading" @click="searchPersons">搜索</button>
          <span class="count">共 {{ personTotal }} 条</span>
        </div>
        <div v-if="personItems.length" class="mem-list">
          <article v-for="p in personItems" :key="p.id" class="mem-card spot">
            <p class="mem-text">{{ p.content }}</p>
            <div class="mem-meta">
              <span class="tc">{{ p.user_openid }}</span>
              <span class="mem-time">{{ fmtTime(p.last_hit_at) }}</span>
              <button class="icon-btn danger" title="删除" @click="removePerson(p)"><X :size="13" /></button>
            </div>
          </article>
        </div>
        <EmptyState v-else-if="!personLoading" :icon="User" title="还没有人物记忆" description="对话中用户本人透露的信息会自动出现在这里" />
        <div v-if="personItems.length < personTotal" class="more-row">
          <button class="btn btn-secondary" :disabled="personLoading" @click="loadPersons()">加载更多</button>
        </div>
      </section>
    </div>

    <!-- 标签 3：做梦与梦日志（自 MoodView 迁入） -->
    <div v-show="tab === 'dream'" class="panel">
      <div class="hint">心情为机器人全局状态，已归入「人格 › 心情」标签；本页负责记忆整理（做梦）。做梦 = 记忆整理（24h 节流，启动时自动）。</div>
      <!-- 做梦状态卡 -->
      <section class="card reveal d1">
        <div class="card-title-row">
          <div class="card-title">记忆整理（做梦）</div>
          <button class="btn btn-primary" :disabled="dreaming" @click="runDream">
            {{ dreaming ? '整理中…' : '整理一次' }}
          </button>
        </div>
        <div class="dream-status">
          <span class="ds-item">上次整理：<b class="num">{{ lastDreamText(dreamStatus) }}</b></span>
          <span class="ds-item">备份：<b class="num">{{ dreamStatus?.backups.length ?? 0 }}</b> 份</span>
          <span class="ds-item">频率：距上次 ≥ 24 小时自动进行</span>
        </div>
        <div class="hint">整理前自动备份最近 5 份，LLM 输出经三重校验（覆盖完整/删减限比/失败回滚），任何校验不过该组保持原状。</div>
      </section>
      <!-- 梦日志卡 -->
      <section class="card reveal d2">
        <div class="card-title-row">
          <div class="card-title">梦日志（近 30 次，默认 {{ LOG_ROWS }} 行）</div>
          <button v-if="hiddenCount > 0" class="btn btn-link" @click="logExpanded = !logExpanded">
            {{ logExpanded ? '收起' : `另有 ${hiddenCount} 次（含节流跳过），展开全量` }}
          </button>
        </div>
        <table v-if="visibleLog.length" class="dream-table">
          <thead>
            <tr>
              <th class="th">时间</th><th class="th">会话</th><th class="th">状态</th>
              <th class="th">保留</th><th class="th">合并</th><th class="th">删除</th><th class="th">摘要</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="(row, i) in visibleLog" :key="row.id" class="tbl-row" :style="{ '--i': i }">
              <td class="td num">{{ fmtTime(row.created_at) }}</td>
              <td class="td mono">{{ row.chat_id || '（全局）' }}</td>
              <td class="td"><span class="chip" :class="DREAM_STATUS[row.status]?.cls ?? 'chip-muted'">{{ DREAM_STATUS[row.status]?.label ?? row.status }}</span></td>
              <td class="td num">{{ row.kept }}</td>
              <td class="td num">{{ row.merged }}</td>
              <td class="td num">{{ row.dropped }}</td>
              <td class="td detail" :title="row.detail">{{ row.detail || '—' }}</td>
            </tr>
          </tbody>
        </table>
        <div v-else class="hint">暂无梦日志记录。</div>
      </section>
    </div>

    <!-- 标签 4：提取设置 -->
    <div v-show="tab === 'extract'" class="panel">
      <section class="card reveal d1">
        <div class="row">
          <div>
            <div class="row-t">自动提取开关</div>
            <div class="hint">每轮对话后自动提取值得长期记住的事实（最多 2 条），并在同一次调用中更新心情。关闭后仅支持手动添加与 /remember 命令。提取内容入库前会经过安全页的泄漏防护。</div>
          </div>
          <ToggleSwitch v-if="extractLoaded" :model-value="extractOn" @update:model-value="toggleExtract" />
        </div>
        <div class="row">
          <div>
            <div class="row-t">记忆提取范围</div>
            <div class="hint">开启仅主人后，其他成员的对话不再生成会话记忆与人物记忆（chatlog 与回复不受影响）。</div>
          </div>
          <UiSelect
            v-model="extractScope" class="scope-sel"
            :items="[
              { label: '全部已授权会话', value: '' },
              { label: '仅主人私聊', value: 'owner_only' },
            ]"
            @change="setExtractScope(extractScope)"
          />
        </div>
      </section>
    </div>
  </div>
</template>

<style scoped>
.memory-view { display: flex; flex-direction: column; gap: 12px; }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 10px; }
.tabs { display: flex; gap: 8px; flex-wrap: wrap; }
.tab {
  display: inline-flex; align-items: center; gap: 6px;
  height: 32px; padding: 0 14px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line);
  background: var(--bg-glass);
  color: var(--text-2);
  font-size: var(--font-13);
  cursor: pointer;
  transition: background var(--dur) var(--ez), color var(--dur) var(--ez), border-color var(--dur) var(--ez), box-shadow var(--dur) var(--ez);
}
.tab:hover { border-color: var(--line2); color: var(--text-1); box-shadow: 0 6px 24px -8px var(--acc-soft); }
.tab.on { background: var(--acc-soft); color: var(--acc); border-color: rgba(45, 212, 191, 0.4); }
.tab-n { font: var(--font-11) var(--font-mono); color: var(--text-3); }
.tab.on .tab-n { color: var(--acc); }
.panel { display: flex; flex-direction: column; gap: 12px; }
.toolbar { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; margin-bottom: 12px; }
.count { font-size: var(--font-13); color: var(--text-2); margin-left: auto; }
.search { width: 260px; }
.add-row { display: flex; gap: 8px; margin-bottom: 14px; }
.add-input { flex: 1; }
.mem-list { display: flex; flex-direction: column; gap: 8px; }
.mem-card {
  padding: 10px 12px;
  border: 1px solid var(--line);
  border-radius: var(--r-md);
  background: var(--bg-glass);
  transition: border-color var(--dur) var(--ez);
}
.mem-card:hover { border-color: var(--line2); }
.mem-text {
  margin: 0 0 8px;
  font-size: var(--font-13);
  line-height: 1.6;
  color: var(--text-1);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.mem-meta { display: flex; align-items: center; gap: 8px; }
.mem-time { font: var(--font-11) var(--font-mono); color: var(--text-3); margin-left: auto; }
.icon-btn {
  display: grid; place-items: center;
  width: 24px; height: 24px;
  border-radius: var(--r-sm);
  border: 1px solid var(--line);
  background: transparent;
  color: var(--text-3);
  cursor: pointer;
  transition: background var(--dur-fast) var(--ez), color var(--dur-fast) var(--ez);
}
.icon-btn:hover { background: var(--acc-soft); color: var(--acc); }
.icon-btn.danger:hover { background: rgba(248, 113, 113, 0.1); color: var(--danger); }
/* C1 4.5：会话 chip + 铅笔行内改名 */
.chat-chip {
  display: inline-flex; align-items: center; gap: 4px;
  font: var(--font-11) var(--font-mono); color: var(--text-2);
  padding: 2px 8px; border-radius: var(--r-pill, 10px);
  border: 1px solid var(--line); background: var(--bg-glass);
}
.chat-chip .icon-btn { width: 18px; height: 18px; border: none; background: transparent; }
.chat-rename { display: inline-flex; align-items: center; gap: 4px; }
.rename-input {
  width: 140px; height: 24px; padding: 0 8px;
  border-radius: var(--r-sm); border: 1px solid var(--acc);
  background: rgba(0, 0, 0, 0.3); color: var(--text-1);
  font: var(--font-11) var(--font-mono);
}
.rename-input:focus { outline: none; box-shadow: 0 0 0 3px var(--acc-soft); }
/* UI-3f §4.3：行内编辑（textarea + 字数 0/500）+ 做梦保护徽标 */
.mem-edit {
  width: 100%;
  padding: 8px 10px;
  border-radius: var(--r-sm);
  border: 1px solid var(--acc);
  background: rgba(0, 0, 0, 0.3);
  color: var(--text-1);
  font: var(--font-12) var(--font-mono);
  line-height: 1.5;
  resize: vertical;
}
.mem-edit:focus { outline: none; box-shadow: 0 0 0 3px var(--acc-soft); }
.mem-edit-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-top: 6px;
}
.mem-edit-count { font: var(--font-11) var(--font-mono); color: var(--text-3); }
.mem-edit-count.over { color: var(--danger); }
.protect-badge {
  font-size: var(--font-11);
  padding: 1px 7px;
  border-radius: var(--r-pill, 10px);
  color: var(--warn);
  border: 1px solid rgba(251, 191, 36, 0.4);
  background: rgba(251, 191, 36, 0.08);
}
.more-row { margin-top: 12px; text-align: center; }
.hint { font-size: var(--font-13); color: var(--text-2); line-height: 1.6; }
.row { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; padding: 14px 0; }
.row + .row { border-top: 1px solid var(--line); }
.row-t { font-size: var(--font-14); font-weight: 600; color: var(--text-1); margin-bottom: 6px; }
.scope-sel { width: 200px; flex: none; }
</style>
