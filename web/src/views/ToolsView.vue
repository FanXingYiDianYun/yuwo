<script setup lang="ts">
// UI-3f §5.3 三卡收敛（现 11 控件挤单卡 → 三卡各 ≤6）：
// 卡A 工具总线（总开关 + 白话 + 危险提示）；
// 卡B 允许的命令（textarea 一行一条 + 示例库 chips 点击填入 + 危险词命中标红 + ConfirmDialog 二次确认 + 匹配规则如实）；
// 卡C 审计日志（≤7 列，默认 20 行 + 加载更多，行 → 抽屉全文）。
import { computed, onMounted, ref } from 'vue'
import {
  getConfig, putConfig, getBushRules, addBushRule, deleteBushRule, getToolLog,
  type ToolLogRow,
} from '../api'
import { toast } from '../components/toast'
import { useConfirm } from '../components/useConfirm'
import RecordPanel from '../components/RecordPanel.vue'
import type { RPColumn, RPFilter } from '../components/RecordPanel.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'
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

// ---------- 卡B：允许的命令（W5 条目化：条目列表 + 添加空条；前端预校验镜像后端 deny_check） ----------
// 后端单一来源（server/src/chat/tools.rs）：白名单条目与请求命令「整条逐字相等」才放行；
// 保存与执行双重 deny_check——METACHARS/PRIVILEGED/BASH_MAX_TOKENS 在此如实镜像为前端预检（最终防线仍为后端）。
const entries = ref<Array<{ id: number; tokens: string; isNew: boolean; result?: { ok: boolean; reason?: string } }>>([])
const saving = ref(false)
// 示例库（点击新增一条；均为无元字符命令）
const EXAMPLES = ['free -h', 'df -h', 'uptime', 'uname -a', 'echo yuwo-ok', 'date']
// 白话说明（内置常见命令；未知 → 「无说明」）
const DESC: Record<string, string> = {
  'free -h': '查看内存',
  'df -h': '查看磁盘',
  uptime: '运行时长',
  'uname -a': '内核信息',
  whoami: '当前用户',
  date: '当前时间',
  'echo yuwo-ok': '连通测试',
}
function descOf(cmd: string): string {
  return DESC[cmd.trim()] ?? '无说明'
}

// ---- 前端预校验（如实镜像 tools.rs:20-63）----
const MAX_TOKENS = 8
const METACHARS = [';', '|', '&', '>', '<', '`', '(', ')', '"', "'"]
const PRIVILEGED = ['sudo', 'su', 'rm', 'dd', 'mkfs', 'shutdown', 'reboot', 'halt', 'poweroff', 'chmod', 'chown', 'kill', 'pkill', 'mount', 'umount', 'useradd', 'passwd']
function precheck(cmd: string): string | null {
  const s = cmd.trim()
  if (!s) return null // 空条：保存时忽略
  const tokens = s.split(/\s+/).filter(Boolean)
  if (tokens.length > MAX_TOKENS) return `超过 ${MAX_TOKENS} 个词（限 ${MAX_TOKENS}）`
  for (const t of tokens) if (PRIVILEGED.includes(t)) return `特权命令 ${t}`
  for (const c of s) if (METACHARS.includes(c)) return `含禁止元字符 ${c}`
  return null
}
const entryDanger = (e: { tokens: string }) => precheck(e.tokens)

async function loadRules() {
  try {
    entries.value = (await getBushRules()).items.map((r) => ({ id: r.id, tokens: r.tokens, isNew: false }))
  } catch { /* toast 已提示 */ }
}

// W5：「+ 添加命令」追加空条（保存时空条忽略）；示例库点击 = 新增一条已填值
function addEntry() {
  entries.value.push({ id: 0, tokens: '', isNew: true, result: undefined })
}
function addExample(cmd: string) {
  if (!entries.value.some((e) => e.tokens.trim() === cmd)) {
    entries.value.push({ id: 0, tokens: cmd, isNew: true, result: undefined })
  }
}
function removeEntry(i: number) {
  const e = entries.value[i]
  if (e.isNew || e.id === 0) {
    entries.value.splice(i, 1)
    return
  }
  // 已保存条目 → 后端删除
  deleteBushRule(e.id).then(() => loadRules()).catch(() => {})
}

// W5：保存——逐条 ✓/✗ + 原因；存在 ✗ 时 ConfirmDialog；失败项跳过。空条忽略。
async function saveRules() {
  const lines = entries.value.filter((e) => e.tokens.trim())
  if (!lines.length) { toast('命令为空（空条已忽略）', false); return }
  saving.value = true
  try {
    // 逐条预检，回写 ✓/✗ 到条目
    for (const e of entries.value) {
      e.result = e.tokens.trim()
        ? { ok: !precheck(e.tokens), reason: precheck(e.tokens) ?? undefined }
        : undefined
    }
    const bads = lines.filter((e) => precheck(e.tokens))
    if (bads.length) {
      const ok = await useConfirm({
        title: '条目未通过前端预检',
        message: `以下 ${bads.length} 条预计被后端拒绝：\n${bads.map((e) => `· ${e.tokens}（${precheck(e.tokens)}）`).join('\n')}\n\n仍要逐条提交（失败项跳过）？`,
        danger: true,
      })
      if (!ok) return
    }
    // 待新增 = 去重后的命令中「不在服务端已有列表」的（已保存条目不重复 POST）
    const serverSet = new Set(entries.value.filter((e) => !e.isNew).map((e) => e.tokens.trim()).filter(Boolean))
    const toAdd = [...new Set(lines.map((e) => e.tokens.trim()))].filter((s) => !serverSet.has(s))
    let okN = 0
    let failN = 0
    const fails: string[] = []
    for (const s of toAdd) {
      const r = await addBushRule(s, '')
      const e = entries.value.find((x) => x.tokens.trim() === s)
      if (r.ok) { okN++; if (e) e.result = { ok: true } }
      else { failN++; fails.push(`${s}（${r.error || '后端拒绝'}）`); if (e) e.result = { ok: false, reason: r.error || '后端拒绝' } }
    }
    if (okN || failN) await loadRules()
    toast(
      failN ? `✓${okN} ✗${failN}：${fails.join('；')}` : `已添加 ${okN} 条命令`,
      failN === 0,
    )
  } finally {
    saving.value = false
  }
}

// ---------- 卡C：审计日志（RecordPanel：默认摘要 → 展开 20 行/页 + 搜索 + 结果过滤 + 行详情抽屉全文） ----------
const logAll = ref<ToolLogRow[]>([])
const logLoading = ref(false)
const { chatName, refresh: refreshChats } = useChatName()
// UI-3g W3：审计日志接入 RecordPanel（本地 50 条 → 20 行/页 + 搜索 + 放行/拒绝过滤 + 抽屉全文）
const logRows = computed(() => logAll.value.map((r) => ({ ...r })))
const toolColumns: RPColumn[] = [
  { key: 'created_at', label: '时间', fmt: (_r, v) => fmtTs(Number(v)) },
  { key: 'chat_id', label: '会话', mono: true, fmt: (_r, v) => chatName(String(v)) },
  { key: 'sender', label: '成员', mono: true },
  { key: 'tool', label: '工具' },
  { key: 'allowed', label: '结果', fmt: (_r, v) => (v ? '放行' : '拒绝'), dangerWhen: (r) => !r.allowed },
  { key: 'exit_code', label: 'exit', mono: true, fmt: (_r, v) => (v == null ? '—' : String(v)) },
  { key: 'target', label: '目标', mono: true, table: false },
]
const toolFilters = computed<RPFilter[]>(() => {
  const vals = [...new Set(logAll.value.map((r) => (r.allowed ? '放行' : '拒绝')))]
  if (!vals.length) return []
  return [{ key: 'allowed', label: '结果', options: vals.map((v) => ({ label: v, value: v })) }]
})
const toolSummary = computed(() => [
  `共 ${logAll.value.length} 条工具调用（最近 50 条）`,
])

async function loadLog() {
  logLoading.value = true
  try {
    const r = await getToolLog(50)
    logAll.value = r.items
  } catch { /* toast 已提示 */ } finally {
    logLoading.value = false
  }
}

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

    <!-- 卡B：允许的命令（W5 条目化：条目列表 + 添加空条；危险徽标 + 逐条 ✓/✗ + ConfirmDialog + 示例库 chips + 匹配规则折叠） -->
    <div class="card reveal d2">
      <div class="card-title">允许的命令</div>
      <ul v-if="entries.length" class="rule-list">
        <li v-for="(e, i) in entries" :key="e.id || `new-${i}`" class="rule-item">
          <div class="rule-main">
            <input
              v-if="e.isNew"
              v-model="e.tokens"
              class="input mono rule-input"
              :class="{ danger: entryDanger(e) }"
              placeholder="完整命令，如 free -h"
            />
            <template v-else>
              <span class="mono rule-tokens" :class="{ danger: entryDanger(e) }">{{ e.tokens }}</span>
            </template>
            <span class="rule-desc">{{ descOf(e.tokens) }}</span>
            <span v-if="entryDanger(e)" class="rule-danger" :title="entryDanger(e) || ''">{{ entryDanger(e) }}</span>
          </div>
          <div class="rule-ops">
            <span v-if="e.result && !e.result.ok" class="rule-res bad">✗ {{ e.result.reason }}</span>
            <span v-else-if="e.result && e.result.ok" class="rule-res ok">✓</span>
            <button class="btn btn-danger-outline small" @click="removeEntry(i)">删除</button>
          </div>
        </li>
      </ul>
      <div v-else class="hint">暂无白名单条目（零命令可执行）</div>
      <div class="rule-add-row">
        <button class="btn btn-secondary" @click="addEntry">+ 添加命令</button>
        <button class="btn btn-primary" :disabled="!entries.some((e) => e.tokens.trim()) || saving" @click="saveRules">
          {{ saving ? '保存中…' : '保存' }}
        </button>
      </div>
      <div v-if="entries.some((e) => entryDanger(e))" class="precheck danger-line">
        ⚠ 命中危险条目（特权命令/元字符）：后端 deny_check 大概率拒绝，保存前需二次确认
      </div>
      <details class="ex-details">
        <summary class="ex-summary">示例库（点击新增一条）</summary>
        <div class="ex-lib">
          <button v-for="ex in EXAMPLES" :key="ex" class="ex-chip mono" @click="addExample(ex)">{{ ex }}</button>
        </div>
      </details>
      <details class="match-rule-details">
        <summary class="ex-summary">匹配规则（如实读后端）</summary>
        <div class="match-rule">
          模型输出的命令串必须与某条白名单<b>整条逐字相等</b>（空格分词后逐 token 比对，hub.rs 执行侧）；
          保存与执行双重校验——任一 shell 元字符（; | &amp; &gt; &lt; ` 引号）或特权命令名（sudo/rm/dd/mkfs/…）即拒；单条 ≤8 个 token；
          永不走 shell（直接预分词 exec），10s 超时击杀，结果截断 500 字。
        </div>
      </details>
    </div>

    <!-- 卡C：工具审计日志（W3 RecordPanel：默认摘要 → 展开 20 行/页 + 搜索 + 结果过滤 + 行详情抽屉全文） -->
    <div class="card reveal d3">
      <div class="card-title-row">
        <div class="card-title title-no-mb">工具审计日志</div>
        <button class="btn btn-secondary" :disabled="logLoading" @click="loadLog">刷新</button>
      </div>
      <RecordPanel
        :rows="logRows"
        :columns="toolColumns"
        :filters="toolFilters"
        :total="logAll.length"
        :summary-lines="toolSummary"
        long-key="output"
        drawer-title="工具审计"
        empty-text="暂无工具调用记录"
      />
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 12px; }
.card-title-row { display: flex; align-items: center; justify-content: space-between; margin-bottom: 12px; }
.card-title-row .card-title { margin-bottom: 0; }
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
/* W5 条目化：每行 = mono 命令 + 白话说明小字 + 危险徽标（左）/ 结果徽标 + 删除（右） */
.rule-item {
  display: flex; align-items: center; justify-content: space-between; gap: 10px;
  padding: 6px 0; border-bottom: 1px solid var(--border);
}
.rule-main { display: flex; align-items: center; gap: 8px; flex: 1; min-width: 0; flex-wrap: wrap; }
.rule-tokens { flex: 1; }
.rule-tokens.danger { color: var(--danger); text-decoration: line-through; }
.rule-input { flex: 1; min-width: 200px; }
.rule-input.danger { border-color: var(--danger); }
.rule-desc { font-size: var(--font-11); color: var(--text-3); }
.rule-danger {
  font-size: var(--font-11); padding: 1px 6px; border-radius: var(--r-pill);
  color: var(--danger); border: 1px solid var(--danger);
}
.rule-ops { display: flex; align-items: center; gap: 8px; flex: none; }
.rule-res { font-size: var(--font-12); }
.rule-res.ok { color: var(--ok); }
.rule-res.bad { color: var(--danger); max-width: 220px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.rule-add-row { display: flex; gap: 8px; margin-top: 10px; }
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
