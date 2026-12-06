<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  getConfig, putConfig, getBushRules, addBushRule, deleteBushRule, getToolLog,
  type BushRule, type ToolLogRow,
} from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'

// ---------- 卡1：工具总线开关 ----------
const loaded = ref(false)
const bushEnabled = ref(false)
const orderToolsEnabled = ref(false)
const bushUsers = ref('')
const savedBush = ref(false)
const savedOrder = ref(false)
const savedUsers = ref('')

const dirty = computed(
  () =>
    bushEnabled.value !== savedBush.value ||
    orderToolsEnabled.value !== savedOrder.value ||
    bushUsers.value !== savedUsers.value,
)

async function load() {
  try {
    const cfg = await getConfig()
    bushEnabled.value = cfg.bush_enabled
    orderToolsEnabled.value = cfg.order_tools_enabled
    bushUsers.value = cfg.bush_allowed_users
    savedBush.value = cfg.bush_enabled
    savedOrder.value = cfg.order_tools_enabled
    savedUsers.value = cfg.bush_allowed_users
    loaded.value = true
  } catch { /* toast 已提示 */ }
}

async function save() {
  try {
    const cfg = await putConfig({
      bush_enabled: bushEnabled.value,
      order_tools_enabled: orderToolsEnabled.value,
      bush_allowed_users: bushUsers.value,
    })
    savedBush.value = cfg.bush_enabled
    savedOrder.value = cfg.order_tools_enabled
    savedUsers.value = cfg.bush_allowed_users
    bushUsers.value = cfg.bush_allowed_users
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

// ---------- 卡2：bash 白名单 ----------
const rules = ref<BushRule[]>([])
const newTokens = ref('')
const newNote = ref('')
// 前端预检元字符（与后端 deny_check 同源语义，仅提示）
const METACHAR = /;|&&?\||&|>|<|`|\$\(|["']/
const precheck = computed(() => {
  const t = newTokens.value.trim()
  if (!t) return ''
  if (METACHAR.test(t)) return '含 shell 元字符/引号，后端将拒绝'
  const toks = t.split(/\s+/).length
  if (toks > 8) return `命令 ${toks} 个 token（上限 8），后端将拒绝`
  return ''
})

async function loadRules() {
  try {
    const r = await getBushRules()
    rules.value = r.items
  } catch { /* toast 已提示 */ }
}

async function addRule() {
  const t = newTokens.value.trim()
  if (!t) return
  try {
    const r = await addBushRule(t, newNote.value.trim())
    if (r.ok) {
      toast('已添加')
      newTokens.value = ''
      newNote.value = ''
      await loadRules()
    } else {
      toast(r.error || '添加失败', false)
    }
  } catch { /* toast 已提示 */ }
}

async function removeRule(id: number) {
  try {
    await deleteBushRule(id)
    toast('已删除')
    await loadRules()
  } catch { /* toast 已提示 */ }
}

// ---------- 卡3：工具审计日志 ----------
const logRows = ref<ToolLogRow[]>([])
const logMore = ref(false)
const logLoading = ref(false)

async function loadLog() {
  logLoading.value = true
  try {
    const r = await getToolLog(50)
    logRows.value = r.items
    logMore.value = r.items.length >= 50
  } catch { /* toast 已提示 */ } finally {
    logLoading.value = false
  }
}

function fmtTs(t: number): string {
  if (!t) return ''
  return new Date(t * 1000).toLocaleString('zh-CN', { hour12: false })
}

onMounted(() => { load(); loadRules(); loadLog() })
</script>

<template>
  <div>
    <div class="head"><div class="eyebrow">TOOLS</div><h1 class="page-title">工<span class="title-gradient">具</span></h1></div>

    <div class="card reveal" :style="{ '--d': '80ms' }">  style="margin-bottom: 12px">
      <div class="card-title">工具总线开关</div>
      <div class="tool-switch-row">
        <span class="switch-label">bash 安全壳</span>
        <ToggleSwitch
          v-if="loaded"
          :model-value="bushEnabled"
          @update:model-value="(v: boolean) => (bushEnabled = v)"
        />
      </div>
      <div class="tool-switch-row">
        <span class="switch-label">Order 应用工具（draw/sing/meme）</span>
        <ToggleSwitch
          v-if="loaded"
          :model-value="orderToolsEnabled"
          @update:model-value="(v: boolean) => (orderToolsEnabled = v)"
        />
      </div>
      <FormField label="bash 允许用户" help="允许使用 bash 工具的成员 openid，逗号分隔；留空仅主人；群聊永远不可用 bash">
        <input
          v-model="bushUsers"
          class="input"
          placeholder="留空 = 仅主人"
          :disabled="!loaded"
        />
      </FormField>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="save">保存</button>
      </div>
    </div>

    <div class="card reveal" :style="{ '--d': '160ms' }">  style="margin-bottom: 12px">
      <div class="card-title">bash 白名单</div>
      <div class="tool-fixed-note">
        仅白名单内命令可执行且逐字匹配；含管道/分句/重定向/反引号/命令替换或特权命令的条目会被拒绝；执行结果截断 500 字、超时 10 秒、全程审计。
      </div>
      <FormField label="命令" help="空格分词，如「echo yuwo-ok」">
        <input v-model="newTokens" class="input mono" placeholder="echo yuwo-ok" />
      </FormField>
      <div v-if="precheck" class="precheck">{{ precheck }}</div>
      <FormField label="备注">
        <input v-model="newNote" class="input" placeholder="可选" />
      </FormField>
      <div class="actions">
        <button class="btn btn-secondary" :disabled="!newTokens.trim()" @click="addRule">添加</button>
      </div>
      <ul v-if="rules.length" class="rule-list">
        <li v-for="r in rules" :key="r.id">
          <span class="mono">{{ r.tokens }}</span>
          <span v-if="r.note" class="rule-note">{{ r.note }}</span>
          <button class="btn btn-danger-outline" @click="removeRule(r.id)">删除</button>
        </li>
      </ul>
      <div v-else class="hint">暂无白名单条目（零命令可执行）</div>
    </div>

    <div class="card reveal" :style="{ '--d': '240ms' }">>
      <div class="card-title">工具审计日志</div>
      <table v-if="logRows.length" class="tool-log">
        <thead>
          <tr><th>时间</th><th>会话</th><th>成员</th><th>工具</th><th>目标摘要</th><th>结果</th><th>exit</th></tr>
        </thead>
        <tbody>
          <tr v-for="row in logRows" :key="row.id">
            <td>{{ fmtTs(row.created_at) }}</td>
            <td class="mono">{{ row.chat_id }}</td>
            <td class="mono">{{ row.sender }}</td>
            <td>{{ row.tool }}</td>
            <td class="mono">{{ row.target }}</td>
            <td :class="{ ok: row.allowed, bad: !row.allowed }">{{ row.output }}</td>
            <td>{{ row.exit_code ?? '—' }}</td>
          </tr>
        </tbody>
      </table>
      <div v-else class="hint">暂无工具调用记录</div>
      <div class="actions">
        <button class="btn btn-secondary" :disabled="logLoading" @click="loadLog">刷新</button>
        <button v-if="logMore" class="btn btn-secondary" :disabled="logLoading" @click="loadLog">加载更多</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 12px; }
.tool-switch-row {
  display: flex; align-items: center; justify-content: space-between;
  padding: 6px 0;
}
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.tool-fixed-note {
  font-size: var(--font-13); color: var(--text-2);
  background: var(--surface-2);
  border-radius: 6px; padding: 8px 10px; margin-bottom: 10px;
}
.precheck { font-size: var(--font-13); color: var(--danger); margin: 4px 0 8px; }
.mono { font-family: var(--font-mono, monospace); }
.rule-list { list-style: none; padding: 0; margin: 8px 0 0; }
.rule-list li {
  display: flex; align-items: center; gap: 8px;
  padding: 6px 0; border-bottom: 1px solid var(--border);
}
.rule-note { color: var(--text-2); font-size: var(--font-12); }
.actions { display: flex; gap: 8px; margin-top: 4px; }
.tool-log { width: 100%; border-collapse: collapse; font-size: var(--font-12); }
.tool-log th, .tool-log td {
  text-align: left; padding: 5px 8px; border-bottom: 1px solid var(--border);
}
.tool-log .ok { color: var(--ok); }
.tool-log .bad { color: var(--danger); }
.hint { font-size: var(--font-13); color: var(--text-2); margin-top: 4px; }
</style>
