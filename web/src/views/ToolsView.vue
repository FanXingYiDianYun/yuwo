<script setup lang="ts">
// UI-3f §5.3 三卡收敛（现 11 控件挤单卡 → 三卡各 ≤6）：
// 卡A 工具总线（总开关 + 白话 + 危险提示）；
// 卡B 允许的命令（textarea 一行一条 + 示例库 chips 点击填入 + 危险词命中标红 + ConfirmDialog 二次确认 + 匹配规则如实）；
// 卡C 审计日志（≤7 列，默认 20 行 + 加载更多，行 → 抽屉全文）。
import { computed, onMounted, ref } from 'vue'
import {
  getConfig, putConfig, getBushRules, addBushRule, deleteBushRule, getToolLog,
  type BushRule, type ToolLogRow,
} from '../api'
import { toast } from '../components/toast'
import { useConfirm } from '../components/useConfirm'
import AppDrawer from '../components/AppDrawer.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'
import { useChatName } from '../composables/useChatName'

// ---------- 卡A：工具总线（2 开关 + bash 允许用户输入 + 保存 = 4 控件 ≤6，既有功能全保留） ----------
const loaded = ref(false)
const bushEnabled = ref(false)
const orderToolsEnabled = ref(false)
const bushUsers = ref('')
const savedBush = ref(false)
const savedOrder = ref(false)
const savedUsers = ref('')
const dirtyA = computed(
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

async function saveA() {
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

// ---------- 卡B：bash 白名单 ----------
const rules = ref<BushRule[]>([])
// 示例库（点击填入 textarea；一行一条）
const EXAMPLES = ['free -h', 'df -h', 'uptime', 'uname -a', 'echo yuwo-ok', 'date']
// 危险词（与后端 deny_check PRIVILEGED/METACHARS 对齐；命中 → 行标红 + 保存前 ConfirmDialog 二次确认）
const DANGEROUS = ['rm', 'dd', 'mkfs', 'sudo', 'chmod', '>', '|', '&&', ';']
const draftLines = ref('')

function linesOf(): string[] {
  return draftLines.value.split('\n').map((s) => s.trim()).filter(Boolean)
}
function hitDangerous(line: string): string[] {
  const low = line.toLowerCase()
  const toks = low.split(/\s+/)
  return DANGEROUS.filter((d) => toks.includes(d) || (d.length === 1 && low.includes(d)))
}
const hasDangerous = computed(() => linesOf().some((l) => hitDangerous(l).length > 0))

async function loadRules() {
  try { rules.value = (await getBushRules()).items } catch { /* toast 已提示 */ }
}

async function addRules() {
  const lines = linesOf()
  if (!lines.length) return
  // §5.3：含危险词 → ConfirmDialog 二次确认（后端 deny_check 是最终防线，此处仅前端预检）
  if (hasDangerous.value) {
    const ok = await useConfirm({
      title: '含危险词',
      message: '以下命令含 rm/dd/mkfs/sudo/chmod 或 shell 元字符，后端大概率拒绝保存。确认仍要尝试添加？',
      danger: true,
    })
    if (!ok) return
  }
  let added = 0
  let failed = 0
  for (const l of lines) {
    try {
      const r = await addBushRule(l, '')
      if (r.ok) added++; else failed++
    } catch { failed++ }
  }
  if (added) draftLines.value = ''
  toast(failed ? `已添加 ${added} 条，${failed} 条被后端拒绝（含禁止字符或特权命令）` : `已添加 ${added} 条`)
  await loadRules()
}

async function removeRule(id: number) {
  try {
    await deleteBushRule(id)
    toast('已删除')
    await loadRules()
  } catch { /* toast 已提示 */ }
}

// ---------- 卡C：审计日志（默认 20 行 + 加载更多；行 → 抽屉全文） ----------
const logRows = ref<ToolLogRow[]>([])
const logLoaded = ref(0)
const logAll = ref<ToolLogRow[]>([])
const logMore = ref(false)
const logLoading = ref(false)
const drawerRow = ref<ToolLogRow | null>(null)
const { chatName, refresh: refreshChats } = useChatName()
const LOG_PAGE = 20

async function loadLog() {
  logLoading.value = true
  try {
    const r = await getToolLog(50)
    logAll.value = r.items
    logRows.value = r.items.slice(0, LOG_PAGE)
    logLoaded.value = logRows.value.length
    logMore.value = r.items.length > LOG_PAGE
  } catch { /* toast 已提示 */ } finally {
    logLoading.value = false
  }
}
function loadMoreLog() {
  logRows.value = logAll.value.slice(0, logLoaded.value + LOG_PAGE)
  logLoaded.value = logRows.value.length
  logMore.value = logAll.value.length > logLoaded.value
}
function openRow(row: ToolLogRow) { drawerRow.value = row }

function fmtTs(t: number): string {
  if (!t) return ''
  return new Date(t * 1000).toLocaleString('zh-CN', { hour12: false })
}

onMounted(() => {
  load()
  loadRules()
  loadLog()
  refreshChats()
})
</script>

<template>
  <div class="page-stack">
    <div class="head"><div class="eyebrow">TOOLS</div><h1 class="page-title">工具</h1></div>

    <!-- 卡A：工具总线（控件 2 开关 + 保存 1 = 3 ≤6） -->
    <div class="card reveal d1">
      <div class="card-title">工具总线</div>
      <div class="tool-switch-row">
        <span class="switch-label">bash 安全壳（白名单命令）</span>
        <ToggleSwitch v-if="loaded" :model-value="bushEnabled" @update:model-value="(v: boolean) => (bushEnabled = v)" />
      </div>
      <div class="tool-switch-row">
        <span class="switch-label">Order 应用工具（draw/sing/meme）</span>
        <ToggleSwitch v-if="loaded" :model-value="orderToolsEnabled" @update:model-value="(v: boolean) => (orderToolsEnabled = v)" />
      </div>
      <div class="danger-note">bash 可执行任意命令，只放行确认安全的命令（下方白名单逐字匹配）；群聊永远不可用 bash。</div>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirtyA || !loaded" @click="saveA">保存</button>
      </div>
    </div>

    <!-- 卡B：允许的命令（textarea1 + 添加1 + 行删N；危险词标红 + ConfirmDialog） -->
    <div class="card reveal d2">
      <div class="card-title">允许的命令</div>
      <details class="ex-details">
        <summary class="ex-summary">示例库（点击展开填入）</summary>
        <div class="ex-lib">
          <button v-for="ex in EXAMPLES" :key="ex" class="ex-chip mono" @click="draftLines = ex">{{ ex }}</button>
        </div>
      </details>
      <FormField label="命令（一行一条）">
        <textarea v-model="draftLines" class="input mono" rows="3" placeholder="free -h&#10;df -h" />
      </FormField>
      <div v-if="hasDangerous" class="precheck danger-line">
        ⚠ 命中危险词（{{ DANGEROUS.join(' / ') }}）：后端 deny_check 大概率拒绝保存
      </div>
      <div class="actions">
        <button class="btn btn-secondary" :disabled="!draftLines.trim()" @click="addRules">添加</button>
      </div>
      <ul v-if="rules.length" class="rule-list">
        <li v-for="r in rules" :key="r.id">
          <span class="mono rule-tokens" :class="{ danger: hitDangerous(r.tokens).length }">{{ r.tokens }}</span>
          <button class="btn btn-danger-outline" @click="removeRule(r.id)">删除</button>
        </li>
      </ul>
      <div v-else class="hint">暂无白名单条目（零命令可执行）</div>
      <div class="match-rule">
        匹配规则（如实读后端）：模型输出的命令串必须与某条白名单<b>整条逐字相等</b>（空格分词后逐 token 比对，hub.rs 执行侧）；
        保存与执行双重校验——任一 shell 元字符（; | &amp; &gt; &lt; ` 引号）或特权命令名（sudo/rm/dd/mkfs/…）即拒；单条 ≤8 个 token；
        永不走 shell（直接预分词 exec），10s 超时击杀，结果截断 500 字。
      </div>
    </div>

    <!-- 卡C：工具审计日志（表 ≤7 列，默认 20 行 + 加载更多，行 → 抽屉全文） -->
    <div class="card reveal d3">
      <div class="card-title">工具审计日志</div>
      <table v-if="logRows.length" class="tool-log">
        <thead>
          <tr><th>时间</th><th>会话</th><th>成员</th><th>工具</th><th>结果</th><th>exit</th></tr>
        </thead>
        <tbody>
          <tr v-for="row in logRows" :key="row.id" class="log-row" @click="openRow(row)" title="点击查看全文">
            <td>{{ fmtTs(row.created_at) }}</td>
            <td class="mono">{{ chatName(row.chat_id) }}</td>
            <td class="mono">{{ row.sender }}</td>
            <td>{{ row.tool }}</td>
            <td :class="{ ok: row.allowed, bad: !row.allowed }">{{ row.allowed ? '放行' : '拒绝' }}</td>
            <td>{{ row.exit_code ?? '—' }}</td>
          </tr>
        </tbody>
      </table>
      <div v-else class="hint">暂无工具调用记录</div>
      <div class="actions">
        <button class="btn btn-secondary" :disabled="logLoading" @click="loadLog">刷新</button>
        <button v-if="logMore" class="btn btn-secondary" :disabled="logLoading" @click="loadMoreLog">加载更多</button>
      </div>
      <AppDrawer :open="!!drawerRow" @close="drawerRow = null">
        <template v-if="drawerRow">
          <div class="drawer-title">工具审计 · #{{ drawerRow.id }}</div>
          <dl class="drawer-kv">
            <dt>时间</dt><dd>{{ fmtTs(drawerRow.created_at) }}</dd>
            <dt>会话</dt><dd class="mono">{{ chatName(drawerRow.chat_id) }}</dd>
            <dt>成员</dt><dd class="mono">{{ drawerRow.sender }}</dd>
            <dt>工具</dt><dd>{{ drawerRow.tool }}</dd>
            <dt>目标</dt><dd class="mono">{{ drawerRow.target }}</dd>
            <dt>结果</dt><dd :class="{ ok: drawerRow.allowed, bad: !drawerRow.allowed }">{{ drawerRow.allowed ? '放行' : '拒绝' }}</dd>
            <dt>exit</dt><dd>{{ drawerRow.exit_code ?? '—' }}</dd>
          </dl>
          <pre class="drawer-full mono">{{ drawerRow.output || '（无输出）' }}</pre>
        </template>
      </AppDrawer>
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
.danger-note {
  font-size: var(--font-12); color: var(--warn);
  background: rgba(251, 191, 36, 0.08);
  border: 1px solid rgba(251, 191, 36, 0.3);
  border-radius: 6px; padding: 8px 10px; margin: 10px 0;
}
.actions { display: flex; gap: 8px; margin-top: 4px; }
.mono { font-family: var(--font-mono, monospace); }
.ex-details { margin: 0 0 10px; }
.ex-summary { cursor: pointer; font-size: var(--font-13); color: var(--text-2); user-select: none; }
.ex-lib { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; }
.ex-chip {
  font-size: var(--font-12);
  padding: 3px 10px;
  border-radius: var(--r-pill);
  border: 1px solid var(--line2);
  background: var(--bg-glass);
  color: var(--text-2);
  cursor: pointer;
}
.ex-chip:hover { color: var(--acc); border-color: var(--acc); }
.precheck { font-size: var(--font-13); margin: 4px 0 8px; }
.precheck.danger-line { color: var(--warn); }
.rule-list { list-style: none; padding: 0; margin: 8px 0 0; }
.rule-list li {
  display: flex; align-items: center; gap: 8px;
  padding: 6px 0; border-bottom: 1px solid var(--border);
}
.rule-tokens { flex: 1; }
.rule-tokens.danger { color: var(--danger); text-decoration: line-through; }
.match-rule {
  font-size: var(--font-12); color: var(--text-2); line-height: 1.6;
  margin-top: 10px; padding: 8px 10px;
  background: var(--surface-2); border-radius: 6px;
}
.tool-log { width: 100%; border-collapse: collapse; font-size: var(--font-12); }
.tool-log th, .tool-log td { text-align: left; padding: 5px 8px; border-bottom: 1px solid var(--border); }
.tool-log .ok { color: var(--ok); }
.tool-log .bad { color: var(--danger); }
.log-row { cursor: pointer; }
.log-row:hover { background: rgba(255, 255, 255, 0.04); }
.hint { font-size: var(--font-13); color: var(--text-2); margin-top: 4px; }
.drawer-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 10px; }
.drawer-kv { display: grid; grid-template-columns: auto 1fr; gap: 4px 12px; margin: 0 0 10px; }
.drawer-kv dt { color: var(--text-2); font-size: var(--font-12); }
.drawer-kv dd { margin: 0; font-size: var(--font-13); }
.drawer-full {
  font-size: var(--font-12);
  white-space: pre-wrap; word-break: break-all;
  background: rgba(0, 0, 0, 0.25);
  border-radius: 6px; padding: 8px 10px;
}
</style>
