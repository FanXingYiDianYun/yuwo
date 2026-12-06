<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { getConfig, getState, putConfig, type ConfigView } from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'
import StatusDot from '../components/StatusDot.vue'

const state = ref<Awaited<ReturnType<typeof getState>> | null>(null)
const cfg = ref<ConfigView | null>(null)
const appId = ref('')
const appSecret = ref('')
let timer: ReturnType<typeof setInterval> | null = null

const dirty = computed(() => {
  if (!cfg.value) return false
  return appId.value !== cfg.value.app_id || appSecret.value !== ''
})

async function poll() {
  try {
    state.value = await getState()
  } catch { /* 保留旧数据 */ }
}

async function load() {
  try {
    cfg.value = await getConfig()
    appId.value = cfg.value.app_id
    appSecret.value = ''
  } catch { /* toast 已提示 */ }
}

async function save() {
  try {
    const patch: Record<string, string> = { app_id: appId.value }
    if (appSecret.value !== '') patch.app_secret = appSecret.value
    cfg.value = await putConfig(patch)
    appSecret.value = ''
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

onMounted(() => {
  poll()
  load()
  timer = setInterval(poll, 5000)
})
onUnmounted(() => { if (timer) clearInterval(timer) })
</script>

<template>
  <div>
    <div class="head"><div class="eyebrow">GATEWAY</div><h1 class="page-title">连<span class="title-gradient">接</span></h1></div>

    <div v-if="state?.needs_restart" class="banner">凭据已更新，重启服务后生效</div>

    <div class="card reveal" :style="{ '--d': '80ms' }">  style="margin-bottom: 16px">
      <div class="card-title">网关状态</div>
      <div class="row">
        <StatusDot :phase="state?.gateway ?? 'not_configured'" />
        <span class="kv">事件：{{ state?.events_received ?? '--' }}</span>
      </div>
    </div>

    <div class="card reveal" :style="{ '--d': '160ms' }">>
      <div class="card-title">QQ 凭据</div>
      <FormField label="AppID" help="QQ 开放平台机器人 AppID">
        <input v-model="appId" class="input" />
      </FormField>
      <FormField
        label="AppSecret"
        help="修改凭据需重启服务生效；留空不修改"
      >
        <input v-model="appSecret" type="password" class="input" placeholder="留空不修改" />
      </FormField>
      <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.banner {
  background: var(--surface-2);
  border-left: 3px solid var(--accent);
  border-radius: var(--radius);
  padding: 10px 14px;
  font-size: var(--font-13);
  margin-bottom: 16px;
}
.row { display: flex; align-items: center; gap: 16px; }
.kv { font-size: var(--font-13); color: var(--text-2); }
</style>
