<script setup lang="ts">
// UI-3b 阶段3 §4.1：记忆库三标签（记忆 / 人物记忆 / 提取设置），梦日志归 /persona/mood 页。
import { computed, onMounted, ref } from 'vue'
import { Brain, Database, User, X } from 'lucide-vue-next'
import { addMemory, deleteMemory, deletePerson, getConfig, getMemories, getPersons, getExtractScope, putConfig, putExtractScope, type ExtractScope, type MemoryItem, type PersonItem } from '../api'
import { toast } from '../components/toast'
import EmptyState from '../components/EmptyState.vue'
import UiSelect from '../components/UiSelect.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'

const tab = ref<'mem' | 'person' | 'extract'>('mem')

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

onMounted(() => {
  load(true)
  loadExtractFlag()
  loadPersons(true)
  loadExtractScope()
})
</script>
<template>
  <div class="memory-view">
    <div class="head">
      <div class="eyebrow">MEMORY · PEOPLE · EXTRACT</div>
      <h1 class="page-title">记忆<span class="title-gradient">库</span></h1>
      <div class="tabs">
        <button class="tab" :class="{ on: tab === 'mem' }" @click="tab = 'mem'">
          <Database :size="14" /> 记忆 <span class="tab-n">{{ total }}</span>
        </button>
        <button class="tab" :class="{ on: tab === 'person' }" @click="tab = 'person'">
          <User :size="14" /> 人物记忆 <span class="tab-n">{{ personTotal }}</span>
        </button>
        <button class="tab" :class="{ on: tab === 'extract' }" @click="tab = 'extract'">
          <Brain :size="14" /> 提取设置
        </button>
      </div>
    </div>

    <!-- 标签 1：记忆 -->
    <div v-show="tab === 'mem'" class="panel">
      <section class="card reveal" :style="{ '--d': '80ms' }">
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
            <p class="mem-text">{{ m.content }}</p>
            <div class="mem-meta">
              <span class="tc">{{ m.chat_id }}</span>
              <span class="mem-time">{{ fmtTime(m.last_hit_at) }}</span>
              <button class="icon-btn danger" title="删除" @click="remove(m)"><X :size="13" /></button>
            </div>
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
      <section class="card reveal" :style="{ '--d': '80ms' }">
        <div class="hint">
          人物记忆跟随用户（跨会话生效）：对话中用户本人透露的称呼、喜好、特征会自动记录，并注入该用户后续对话。入库前经过安全页的泄漏防护。每用户上限 50 条。
        </div>
        <div class="toolbar" style="margin: 10px 0 14px">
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

    <!-- 标签 3：提取设置 -->
    <div v-show="tab === 'extract'" class="panel">
      <section class="card reveal" :style="{ '--d': '80ms' }">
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
.more-row { margin-top: 12px; text-align: center; }
.hint { font-size: var(--font-13); color: var(--text-2); line-height: 1.6; }
.row { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; padding: 14px 0; }
.row + .row { border-top: 1px solid var(--line); }
.row-t { font-size: var(--font-14); font-weight: 600; color: var(--text-1); margin-bottom: 6px; }
.scope-sel { width: 200px; flex: none; }
</style>
