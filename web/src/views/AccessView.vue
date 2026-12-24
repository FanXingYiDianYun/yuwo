<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  getAccessLog,
  getConfig,
  putConfig,
  getListenSettings,
  putListenSettings,
  systemRestart,
  type AccessLogEntry,
  type ConfigView,
  type ListenSettingsView,
} from '../api'
import { toast } from '../components/toast'
import { useConfirm } from '../components/useConfirm'
import FormField from '../components/FormField.vue'
import RecordPanel from '../components/RecordPanel.vue'
import type { RPColumn, RPFilter } from '../components/RecordPanel.vue'
import '@fontsource/jetbrains-mono/400.css'

const cfg = ref<ConfigView | null>(null)
const ownerOpenid = ref('')
const allowGroups = ref('')
const allowPrivate = ref('')
const entries = ref<AccessLogEntry[]>([])

// ---------- UI3k §4：监听地址与端口（kv listen_cfg；优先级 面板 > env > 默认；改后需重启生效） ----------
const listen = ref<ListenSettingsView | null>(null)
const bindInput = ref('')
const portInput = ref('')
const listenError = ref('')
const listenSaving = ref(false)
const restarting = ref(false)
// 来源徽标（panel/env/default）→ 文案 + 配色（chip-info 中性 / chip-warn 提醒 / 默认）
const SOURCE_LABEL: Record<ListenSettingsView['source'], string> = {
  panel: '面板',
  env: '环境变量',
  default: '默认',
}
const SOURCE_CLASS: Record<ListenSettingsView['source'], string> = {
  panel: 'chip chip-ok',
  env: 'chip chip-warn',
  default: 'chip',
}
const listenDirty = computed(() => {
  if (!listen.value) return false
  const c = listen.value.cfg
  return c ? bindInput.value !== c.bind || portInput.value !== String(c.port) : true
})
const portChanged = computed(() => listen.value != null && portInput.value !== String(listen.value.effective.port))

async function loadListen() {
  try {
    const v = await getListenSettings()
    listen.value = v
    const c = v.cfg
    if (c) {
      bindInput.value = c.bind
      portInput.value = String(c.port)
    } else {
      // 无面板设置 → 输入框预填当前生效值（env/default 解析结果）便于直接改
      bindInput.value = v.effective.bind
      portInput.value = String(v.effective.port)
    }
  } catch { /* toast 已提示 */ }
}

async function saveListen() {
  listenError.value = ''
  const bind = bindInput.value.trim()
  const port = portInput.value.trim()
  // 前端预校验（后端同规则再校验一次：bind 合法 IPv4/0.0.0.0/localhost，port 0..=65535）
  if (!/^(0\.0\.0\.0|localhost|\d{1,3}(\.\d{1,3}){3})$/.test(bind)) {
    listenError.value = 'bind 仅允许合法 IPv4 字面量、0.0.0.0 或 localhost'
    return
  }
  if (!/^\d+$/.test(port)) {
    listenError.value = 'port 须为 0..=65535 的整数（0 = 随机端口）'
    return
  }
  const portNum = Number(port)
  if (portNum > 65535) {
    listenError.value = 'port 越界（须 0..=65535，0 = 随机端口）'
    return
  }
  listenSaving.value = true
  try {
    const r = await putListenSettings(bind, portNum)
    if (r.ok) {
      toast('监听配置已保存，重启后生效')
      await loadListen()
    }
  } catch { /* toast 已提示（400 校验原因由 request 透出） */ } finally {
    listenSaving.value = false
  }
}

async function restartNow() {
  if (!listen.value) return
  const target = `http://${bindInput.value.trim()}:${portInput.value.trim()}`
  const portNote = portChanged.value ? '端口已变更——请更新浏览器书签/外部访问链接指向新地址。' : ''
  const ok = await useConfirm({
    title: '重启服务',
    message: `确认重启 yuwo-server？重启后监听 ${target}（面板设置优先于环境变量）。${portNote}重启期间面板短暂不可用。`,
    danger: true,
  })
  if (!ok) return
  restarting.value = true
  try {
    // 后端语义：先 spawn 新进程（setsid 新进程组）+ 确认存活才返回 {ok:true}，随后旧进程延迟退出；
    // 拉起失败 → 500（原进程继续服务，本请求 toast 报错且服务不中断）。
    const r = await systemRestart()
    if (r.ok) {
      // 旧进程即将退出（响应已发出），短暂提示后刷新为重启后的生效状态
      toast(`重启中（新进程 pid=${r.pid}），稍后自动恢复`)
      window.setTimeout(() => {
        loadListen().catch(() => {})
        restarting.value = false
      }, 2500)
    }
  } catch { /* toast 已提示（500 = 拉起失败，原进程仍服务） */ } finally {
    restarting.value = false
  }
}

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
  loadListen()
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

    <!-- UI3k §4：监听地址与端口（kv listen_cfg 优先级三态；保存需重启生效 + 重启按钮） -->
    <div class="card reveal d3">
      <div class="card-title-row">
        <div class="card-title title-no-mb">监听地址与端口</div>
        <span :class="SOURCE_CLASS[listen?.source ?? 'default']">{{ SOURCE_LABEL[listen?.source ?? 'default'] }}</span>
      </div>
      <div v-if="listen" class="lsn-effective">
        <span class="lsn-label">当前生效</span>
        <span class="lsn-mono">{{ listen.effective.bind }}:{{ listen.effective.port }}</span>
        <span class="lsn-restart">修改后需重启生效</span>
      </div>
      <div class="lsn-row">
        <FormField label="Bind 地址" help="仅允许合法 IPv4 字面量、0.0.0.0 或 localhost（0.0.0.0 = 远程访问，请自行加鉴权/反代）">
          <input v-model="bindInput" class="input lsn-mono-input" placeholder="127.0.0.1" maxlength="15" />
        </FormField>
        <FormField label="端口" help="0..=65535；0 = 随机端口（启动日志打印实际地址）">
          <input v-model="portInput" class="input lsn-mono-input" placeholder="8787" inputmode="numeric" maxlength="5" />
        </FormField>
      </div>
      <p v-if="listenError" class="lsn-err">{{ listenError }}</p>
      <div class="lsn-actions">
        <button class="btn btn-primary" :disabled="!listenDirty || listenSaving" @click="saveListen">
          {{ listenSaving ? '保存中…' : '保存' }}
        </button>
        <button class="btn btn-danger" :disabled="restarting" @click="restartNow">
          {{ restarting ? '重启中…' : '重启服务' }}
        </button>
      </div>
    </div>

    <div class="card reveal d4">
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
/* UI3k §4：监听卡（当前生效值 mono + 来源徽标 + 输入行 + 常驻提示 + 保存/重启） */
.lsn-effective {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 14px;
  flex-wrap: wrap;
}
.lsn-label { font-size: 12.5px; color: var(--text-3); }
.lsn-mono { font-family: var(--font-mono); font-size: 14px; color: var(--text-1); }
.lsn-restart { font-size: 12px; color: var(--warn); }
.lsn-row {
  display: grid;
  grid-template-columns: 1fr 140px;
  gap: 12px;
}
@media (max-width: 560px) { .lsn-row { grid-template-columns: 1fr; } }
.lsn-mono-input { font-family: var(--font-mono); }
.lsn-err { font-size: 12.5px; color: var(--danger); margin: 0 0 8px; }
.lsn-actions { display: flex; gap: 10px; margin-top: 12px; }
</style>
