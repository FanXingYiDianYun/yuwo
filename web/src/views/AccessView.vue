<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { getAccessLog, getConfig, putConfig, type AccessLogEntry, type ConfigView } from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'

const cfg = ref<ConfigView | null>(null)
const ownerOpenid = ref('')
const allowGroups = ref('')
const allowPrivate = ref('')
const entries = ref<AccessLogEntry[]>([])
// UI-3f §5.4 B1：日志类默认 20 行 + 加载更多（后端一次性给最近 50，本地分页展示）
const logLimit = ref(20)
const visibleEntries = computed(() => entries.value.slice(0, logLimit.value))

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
      <table class="table">
        <thead>
          <tr><th class="th">时间</th><th class="th">决定</th><th class="th">chat_id</th><th class="th">sender</th><th class="th">原因</th></tr>
        </thead>
        <tbody>
          <tr v-for="(e, i) in visibleEntries" :key="i">
            <td class="td">{{ e.t }}</td>
            <td class="td">{{ e.decision }}</td>
            <td class="td">{{ e.chat_id }}</td>
            <td class="td">{{ e.sender }}</td>
            <td class="td">{{ e.reason }}</td>
          </tr>
        </tbody>
      </table>
      <button
        v-if="entries.length > logLimit"
        class="btn btn-secondary more-log"
        @click="logLimit += 20"
      >加载更多（{{ logLimit }} / {{ entries.length }}）</button>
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
