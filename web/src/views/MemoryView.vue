<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Brain, User } from 'lucide-vue-next'
import { addMemory, deleteMemory, deletePerson, getDreamLog, getDreamStatus, getConfig, getMemories, getPersons, getExtractScope, putConfig, putExtractScope, runMemoryDream, type DreamLogRow, type DreamStatus, type ExtractScope, type MemoryItem, type PersonItem } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import EmptyState from '../components/EmptyState.vue'
import UiSelect from '../components/UiSelect.vue'

const items = ref<MemoryItem[]>([])
const total = ref(0)
const offset = ref(0)
const limit = 50
const loading = ref(true)
const search = ref('')
const newContent = ref('')
const extractOn = ref(true)
const extractLoaded = ref(false)

// 记忆整理（做梦，AA 轮）
const dreamStatus = ref<DreamStatus | null>(null)
const dreamLog = ref<DreamLogRow[]>([])
const dreaming = ref(false)

const DREAM_STATUS: Record<string, { label: string; cls: string }> = {
  done: { label: '已完成', cls: 'chip-ok' },
  rejected: { label: '已拒收', cls: 'chip-bad' },
  skipped: { label: '已跳过', cls: 'chip-muted' },
  error: { label: '出错', cls: 'chip-bad' },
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

// UI-2 轮：记忆提取范围（"" 全部已授权会话 | "owner_only" 仅主人私聊）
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
    extractScope.value = old // 回滚
  }
}

// 人物记忆（卡3）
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

function fmtTime(ts: number): string {
  if (!ts) return '--'
  const d = new Date(ts * 1000)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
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
    extractOn.value = old // 回滚
  }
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

onMounted(() => {
  load(true)
  loadExtractFlag()
  loadPersons(true)
  loadDream()
  loadExtractScope()
})
</script>

<template>
  <div>
    <h1 class="page-title">记忆库</h1>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title-row">
        <div class="card-title">记忆整理（做梦）</div>
        <span class="dream-status">
          上次整理：{{ lastDreamText(dreamStatus) }} · 备份 {{ dreamStatus?.backups.length ?? 0 }} 份
        </span>
        <button class="btn btn-primary dream-btn" :disabled="dreaming" @click="runDream">整理一次</button>
      </div>
      <div class="hint">
        整理在服务启动时自动进行（距上次 ≥24 小时）；整理前自动备份最近 5 份，LLM 输出经三重校验（覆盖完整/删减限比/失败回滚），任何校验不过该组保持原状。
      </div>
      <table v-if="dreamLog.length" class="table">
        <thead>
          <tr><th class="th">时间</th><th class="th">会话</th><th class="th">状态</th><th class="th">保留</th><th class="th">合并</th><th class="th">删除</th><th class="th">摘要</th></tr>
        </thead>
        <tbody>
          <tr v-for="row in dreamLog" :key="row.id">
            <td class="td">{{ fmtTime(row.created_at) }}</td>
            <td class="td mono">{{ row.chat_id || '（全局）' }}</td>
            <td class="td"><span class="chip" :class="DREAM_STATUS[row.status]?.cls ?? 'chip-muted'">{{ DREAM_STATUS[row.status]?.label ?? row.status }}</span></td>
            <td class="td">{{ row.kept }}</td>
            <td class="td">{{ row.merged }}</td>
            <td class="td">{{ row.dropped }}</td>
            <td class="td detail" :title="row.detail">{{ row.detail || '—' }}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title-row">
        <span class="count">共 {{ total }} 条</span>
        <input
          v-model="search"
          class="input search"
          placeholder="搜索记忆内容（回车搜索）"
          @keydown.enter="doSearch"
        />
        <button class="btn btn-secondary" :disabled="loading" @click="doSearch">搜索</button>
      </div>

      <div class="add-row">
        <input v-model="newContent" class="input add-input" placeholder="手动添加一条记忆…" />
        <button class="btn btn-primary" :disabled="!newValid" @click="add">添加</button>
      </div>

      <table v-if="items.length" class="table">
        <thead>
          <tr><th class="th">内容</th><th class="th">chat_id</th><th class="th">记录时间</th><th class="th"></th></tr>
        </thead>
        <tbody>
          <tr v-for="m in items" :key="m.id">
            <td class="td">{{ m.content }}</td>
            <td class="td mono">{{ m.chat_id }}</td>
            <td class="td">{{ fmtTime(m.last_hit_at) }}</td>
            <td class="td">
              <button class="btn btn-danger-outline small" @click="remove(m)">删除</button>
            </td>
          </tr>
        </tbody>
      </table>

      <EmptyState
        v-else-if="!loading"
        :icon="Brain"
        title="还没有记忆"
        description="对话中值得记住的事实会自动出现在这里，也可以在上方手动添加"
      />

      <div v-if="items.length < total" style="margin-top: 12px; text-align: center">
        <button class="btn btn-secondary" :disabled="loading" @click="load()">加载更多</button>
      </div>
    </div>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title-row">
        <div class="card-title">自动提取</div>
        <span class="switch-wrap">
          <span class="switch-label">自动提取开关</span>
          <ToggleSwitch
            v-if="extractLoaded"
            :model-value="extractOn"
            @update:model-value="toggleExtract"
          />
        </span>
      </div>
      <div class="hint">
        每轮对话后自动提取值得长期记住的事实（最多 2 条），并在同一次调用中更新心情。关闭后仅支持手动添加与 /remember 命令。提取内容入库前会经过安全页的泄漏防护。
      </div>

      <!-- UI-2 轮：记忆提取范围（scope 走专用 kv；owner_only 只关"提取"，不影响回复与 chatlog） -->
      <div class="scope-row">
        <span class="scope-label">记忆提取范围</span>
        <UiSelect v-model="extractScope" class="scope-sel" :items="[
          { label: '全部已授权会话', value: '' },
          { label: '仅主人私聊', value: 'owner_only' },
        ]" @change="setExtractScope(extractScope)" />
      </div>
      <div class="hint">开启仅主人后，其他成员的对话不再生成会话记忆与人物记忆（chatlog 与回复不受影响）。</div>
    </div>

    <div class="card">
      <div class="card-title">人物记忆</div>
      <div class="hint" style="margin-bottom: 12px">
        人物记忆跟随用户（跨会话生效）：对话中用户本人透露的称呼、喜好、特征会自动记录，并注入该用户后续对话。入库前经过安全页的泄漏防护。每用户上限 50 条。
      </div>

      <div class="card-title-row">
        <input
          v-model="personUser"
          class="input search"
          placeholder="按用户 openid 筛选（可空）"
          @keydown.enter="searchPersons"
        />
        <button class="btn btn-secondary" :disabled="personLoading" @click="searchPersons">搜索</button>
      </div>

      <table v-if="personItems.length" class="table">
        <thead>
          <tr><th class="th">用户</th><th class="th">内容</th><th class="th">记录时间</th><th class="th"></th></tr>
        </thead>
        <tbody>
          <tr v-for="p in personItems" :key="p.id">
            <td class="td mono">{{ p.user_openid }}</td>
            <td class="td">{{ p.content }}</td>
            <td class="td">{{ fmtTime(p.last_hit_at) }}</td>
            <td class="td">
              <button class="btn btn-danger-outline small" @click="removePerson(p)">删除</button>
            </td>
          </tr>
        </tbody>
      </table>

      <EmptyState
        v-else-if="!personLoading"
        :icon="User"
        title="还没有人物记忆"
        description="对话中用户本人透露的信息会自动出现在这里"
      />

      <div v-if="personItems.length < personTotal" style="margin-top: 12px; text-align: center">
        <button class="btn btn-secondary" :disabled="personLoading" @click="loadPersons()">加载更多</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title-row {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 12px;
}
.count { font-size: var(--font-13); color: var(--text-2); }
.search { width: 260px; }
.add-row { display: flex; gap: 8px; margin-bottom: 14px; }
.add-input { flex: 1; }
.table { width: 100%; border-collapse: collapse; }
.mono { font-family: var(--font-mono); font-size: var(--font-12); }
.hint { font-size: var(--font-13); color: var(--text-2); }
.switch-wrap { display: flex; align-items: center; gap: 8px; margin-left: auto; }
.scope-row { display: flex; align-items: center; gap: 10px; margin-top: 12px; }
.scope-label { font-size: var(--font-13); color: var(--text-2); width: 90px; }
.scope-sel { width: 200px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.dream-status { font-size: var(--font-13); color: var(--text-2); }
.dream-btn { margin-left: auto; }
.detail {
  max-width: 260px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.chip-ok { color: var(--ok); }
.chip-bad { color: var(--danger); }
.chip-muted { color: var(--text-2); }
</style>
