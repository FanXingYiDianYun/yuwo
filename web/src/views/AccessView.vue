<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { getAccessLog, getConfig, putConfig, type AccessLogEntry, type ConfigView } from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'
import RecordPanel from '../components/RecordPanel.vue'
import type { RPColumn, RPFilter } from '../components/RecordPanel.vue'

const cfg = ref<ConfigView | null>(null)
const ownerOpenid = ref('')
const allowGroups = ref('')
const allowPrivate = ref('')
const entries = ref<AccessLogEntry[]>([])

// UI-3g W3：访问日志接入 RecordPanel（本地 50 条 → 展开 20 行/页 + 搜索 + 决定过滤 + 行详情抽屉）
const logRows = computed(() => entries.value.map((e) => ({ ...e })))
const logColumns: RPColumn[] = [
  { key: 't', label: '时间' },
  { key: 'decision', label: '决定', dangerWhen: (r) => r.decision === 'deny' },
  { key: 'chat_id', label: 'chat_id', mono: true },
  { key: 'sender', label: 'sender', mono: true },
  { key: 'reason', label: '原因' },
]
// 过滤选项按实际出现的 decision 值动态生成（日志只记 deny，避免死选项）
const logFilters = computed<RPFilter[]>(() => {
  const vals = [...new Set(entries.value.map((e) => e.decision))].filter(Boolean)
  if (!vals.length) return []
  return [{ key: 'decision', label: '决定', options: vals.map((v) => ({ label: v, value: v })) }]
})

const dirty = computed(() => {
  if (!cfg.value) return false
  return (
    ownerOpenid.value !== cfg.value.owner_openid ||
    allowGroups.value !== cfg.value.allow_groups ||
    allowPrivate.value !== cfg.value.allow_private
  )
})

async function load() {
  try {
    cfg.value = await getConfig()
    ownerOpenid.value = cfg.value.owner_openid
    allowGroups.value = cfg.value.allow_groups
    allowPrivate.value = cfg.value.allow_private
  } catch { /* toast 已提示 */ }
}

async function loadLog() {
  try {
    entries.value = (await getAccessLog()).entries
  } catch { /* toast 已提示 */ }
}

async function save() {
  try {
    cfg.value = await putConfig({
      owner_openid: ownerOpenid.value,
      allow_groups: allowGroups.value,
      allow_private: allowPrivate.value,
    })
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

onMounted(() => {
  load()
  loadLog()
})
</script>

<template>
  <div class="page-stack-wide">
    <div class="head"><div class="eyebrow">ACCESS</div><h1 class="page-title">权限</h1></div>

    <div class="card reveal d1">
      <div class="card-title">访问模式</div>
      <span class="chip">{{ cfg?.owner_openid === '' ? '未绑定' : cfg?.allow_groups === '' && cfg?.allow_private === '' ? '仅主人' : '白名单' }}</span>
    </div>

    <div class="card reveal d2">
      <div class="card-title">绑定与白名单（保存立即生效）</div>
      <FormField label="主人 OpenID" help="未绑定时向机器人发送任意消息，sender openid 会出现在下表，复制后填入上方保存即可完成绑定">
        <input v-model="ownerOpenid" class="input" />
      </FormField>
      <FormField label="群白名单" help="group_openid，逗号分隔">
        <textarea v-model="allowGroups" class="input" rows="3" />
      </FormField>
      <FormField label="私聊白名单" help="user_openid，逗号分隔">
        <textarea v-model="allowPrivate" class="input" rows="3" />
      </FormField>
      <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
    </div>

    <div class="card reveal d3">
      <div class="card-title-row">
        <div class="card-title title-no-mb">最近访问（上限 50 条）</div>
        <button class="btn btn-secondary" @click="loadLog">刷新</button>
      </div>
      <!-- UI-3g W3：RecordPanel（摘要≤3行 → 展开 20 行/页 + 搜索 + 决定过滤 + 行详情抽屉） -->
      <RecordPanel
        :rows="logRows"
        :columns="logColumns"
        :filters="logFilters"
        :total="entries.length"
        :summary-lines="[`共 ${entries.length} 条访问记录（上限 50 条）`, '访问日志只记录被拒绝（deny）的消息；放行不产生记录。']"
        empty-text="暂无访问日志"
      />
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}
.table { width: 100%; border-collapse: collapse; }
.more-log { margin-top: 10px; }
</style>
