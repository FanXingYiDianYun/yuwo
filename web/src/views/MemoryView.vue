<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Brain, User } from 'lucide-vue-next'
import { addMemory, deleteMemory, deletePerson, getConfig, getMemories, getPersons, putConfig, type MemoryItem, type PersonItem } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import EmptyState from '../components/EmptyState.vue'

const items = ref<MemoryItem[]>([])
const total = ref(0)
const offset = ref(0)
const limit = 50
const loading = ref(true)
const search = ref('')
const newContent = ref('')
const extractOn = ref(true)
const extractLoaded = ref(false)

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
})
</script>

<template>
  <div>
    <h1 class="page-title">记忆库</h1>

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
.switch-label { font-size: var(--font-13); color: var(--text-2); }
</style>
