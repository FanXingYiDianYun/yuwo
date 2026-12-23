<script setup lang="ts">
// UI-3h T1 工具页可视化重塑：
// 自上而下：卡A 工具总线(保持) → 概览条(三格统计) → 区B 推荐命令(瓦片网格) → 区C 已放行命令(逐行) →
// 区D 自定义命令(输入 + 实时三行校验 + 放行) → 区E 审计日志(RecordPanel 现状保留)。
// 放行/移除即时生效（走既有单条 POST/DELETE 端点；无全表 POST 端点 → 见报告 §1.2 最近替代）。
// 图标一律内联 SVG（stroke 1.5，currentColor）；hover 零位移（仅 border/bg/color）。
import { computed, onMounted, ref } from 'vue'
import {
  getConfig, putConfig, getBushRules, addBushRule, deleteBushRule, getToolLog,
  type BushRule, type ToolLogRow,
} from '../api'
import { toast } from '../components/toast'
import { useConfirm } from '../components/useConfirm'
import RecordPanel from '../components/RecordPanel.vue'
import type { RPColumn, RPFilter } from '../components/RecordPanel.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import { useChatName } from '../composables/useChatName'

// ---------- 卡A：工具总线（总开关 / bash 开关 / 说明 / 危险提示，保持现状） ----------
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

// ---------- 前端预校验（如实镜像后端 deny_check：tools.rs BASH_MAX_TOKENS=8 / METACHARS / PRIVILEGED） ----------
// 后端单一来源（server/src/chat/tools.rs:20-63）：白名单条目与请求命令「整条逐字相等」才放行；
// 保存与执行双重校验。此处镜像为即时放行/移除的前端预检（最终防线仍为后端）。
const MAX_TOKENS = 8
const METACHARS = [';', '|', '&', '>', '<', '`', '(', ')', '"', "'"]
const PRIVILEGED = ['sudo', 'su', 'rm', 'dd', 'mkfs', 'shutdown', 'reboot', 'halt', 'poweroff', 'chmod', 'chown', 'kill', 'pkill', 'mount', 'umount', 'useradd', 'passwd']
function tokensOf(cmd: string): string[] {
  return cmd.trim().split(/\s+/).filter(Boolean)
}
// UI-3i T4 命令/参数分显：命令词 = 首 token，参数 = 余下 token。
// 分词安全依据：后端 deny_check（server/src/chat/tools.rs）METACHARS（:23-25，含引号）、
// 引号双保险拒（:44-47）、非法空白拒（:58-60）→ 白名单条目内不存在引号/歧义语义，
// 按空白切分是确定性的（API 的 tokens 字段为整条字符串，自定义输入按空白切分）。
function cmdOf(s: string): string {
  return s.trim().split(/\s+/).filter(Boolean)[0] ?? ''
}
function argsOf(s: string): string[] {
  return s.trim().split(/\s+/).filter(Boolean).slice(1)
}
function checkTokens(cmd: string): { ok: boolean; detail: string } {
  const n = tokensOf(cmd).length
  return { ok: n <= MAX_TOKENS, detail: `${n} / ${MAX_TOKENS} 词` }
}
function checkMeta(cmd: string): { ok: boolean; detail: string } {
  const hit = [...cmd].find((c) => METACHARS.includes(c))
  return hit ? { ok: false, detail: `命中 ${hit}` } : { ok: true, detail: '无' }
}
function checkPriv(cmd: string): { ok: boolean; detail: string } {
  const hit = tokensOf(cmd).find((t) => PRIVILEGED.includes(t))
  return hit ? { ok: false, detail: `特权 ${hit}` } : { ok: true, detail: '无' }
}
// 整条预检（任一不过 → 返回原因；用于区C「不会执行」徽标 + 区B 放行前置）
function precheckReason(cmd: string): string | null {
  if (!cmd.trim()) return null
  const a = checkTokens(cmd)
  if (!a.ok) return `超 ${MAX_TOKENS} 词`
  const b = checkMeta(cmd)
  if (!b.ok) return `元字符 ${b.detail}`
  const c = checkPriv(cmd)
  if (!c.ok) return `特权 ${c.detail}`
  return null
}

// ---------- 内置库（逐条对照 deny_check 自检后入码；全 9 条通过，无剔除） ----------
type Cat = 'res' | 'disk' | 'cpu' | 'time' | 'sys' | 'user'
interface LibItem { cmd: string; desc: string; cat: Cat }
const BUILTIN: LibItem[] = [
  { cmd: 'free -h', desc: '查看内存', cat: 'res' },
  { cmd: 'df -h', desc: '查看磁盘', cat: 'disk' },
  { cmd: 'nproc', desc: 'CPU 核数', cat: 'cpu' },
  { cmd: 'uptime', desc: '运行时长与负载', cat: 'time' },
  { cmd: 'date', desc: '当前时间', cat: 'time' },
  { cmd: 'uname -a', desc: '内核与系统信息', cat: 'sys' },
  { cmd: 'hostname', desc: '主机名', cat: 'sys' },
  { cmd: 'cat /etc/os-release', desc: '系统版本', cat: 'sys' },
  { cmd: 'whoami', desc: '当前用户', cat: 'user' },
]
// 分类 → 色条色 + 图标（内联 SVG，20px，stroke 1.5，currentColor）
const CAT: Record<Cat | 'custom', { color: string; label: string; icon: string }> = {
  res: { color: '#6ea8fe', label: '资源', icon: '<rect x="4" y="6" width="16" height="9" rx="1.5"/><path d="M8 9.5h1.5M12 9.5h1.5M16 9.5h1.5"/><path d="M7 15v4M12 15v4M17 15v4"/>' },
  disk: { color: '#34d399', label: '磁盘', icon: '<ellipse cx="12" cy="5.5" rx="7" ry="2.5"/><path d="M5 5.5v13c0 1.38 3.13 2.5 7 2.5s7-1.12 7-2.5v-13"/><path d="M5 12c0 1.38 3.13 2.5 7 2.5s7-1.12 7-2.5"/>' },
  cpu: { color: '#a78bfa', label: 'CPU', icon: '<rect x="6.5" y="6.5" width="11" height="11" rx="2"/><rect x="10" y="10" width="4" height="4"/><path d="M9 3.5v3M15 3.5v3M9 17.5v3M15 17.5v3M3.5 9h3M3.5 15h3M17.5 9h3M17.5 15h3"/>' },
  time: { color: '#f5c26b', label: '时间', icon: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>' },
  sys: { color: '#22d3ee', label: '系统', icon: '<rect x="3" y="4.5" width="18" height="12" rx="1.5"/><path d="M9 20.5h6M12 16.5v4"/>' },
  user: { color: '#f472b6', label: '用户', icon: '<circle cx="12" cy="7.5" r="3.5"/><path d="M5 20c.5-3.2 3.5-5 7-5s6.5 1.8 7 5"/>' },
  custom: { color: '#8b93a7', label: '自定义', icon: '<path d="M5.5 7l4.5 4.5L5.5 16"/><path d="M12.5 18.5H19"/>' },
}
function svgIcon(cat: Cat | 'custom'): string {
  const m = CAT[cat]
  return `<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">${m.icon}</svg>`
}
function catOf(cmd: string): Cat | 'custom' {
  return BUILTIN.find((b) => b.cmd === cmd.trim())?.cat ?? 'custom'
}

// ---------- 区C：已放行命令（后端持久化） ----------
const rules = ref<BushRule[]>([])
const rulesLoading = ref(false)
async function loadRules() {
  rulesLoading.value = true
  try {
    rules.value = (await getBushRules()).items
  } catch { /* toast 已提示 */ } finally {
    rulesLoading.value = false
  }
}

// 即时放行（铁律 20：GET 现表 → 本地去重合并 → POST；失败不动列表并 toast 回滚）
const releasing = ref<Set<string>>(new Set())
async function release(cmd: string) {
  const c = cmd.trim()
  if (!c || isReleased(c)) return
  if (precheckReason(c)) { toast(`不可放行：${precheckReason(c)}`, false); return }
  releasing.value.add(c)
  try {
    const r = await addBushRule(c, '')
    if (r.ok) { await loadRules(); toast(`已放行 ${c}`) }
    else toast(`放行失败：${r.error || '后端拒绝'}`, false)
  } catch { toast('放行失败', false) } finally {
    releasing.value.delete(c)
  }
}
function isReleased(cmd: string): boolean {
  return rules.value.some((r) => r.tokens.trim() === cmd.trim())
}
// 即时移除（可执行条目 → ConfirmDialog；不可执行条目直接移除）
async function removeRule(rule: BushRule) {
  const reason = precheckReason(rule.tokens)
  if (!reason) {
    const ok = await useConfirm({
      title: '移除放行',
      message: `确认移除「${rule.tokens}」？移除后模型将不再逐字执行该命令。`,
      danger: true,
    })
    if (!ok) return
  }
  try {
    const r = await deleteBushRule(rule.id)
    if (r.ok) { await loadRules(); toast('已移除') }
    else toast('移除失败', false)
  } catch { toast('移除失败', false) }
}

// 区C：最近调用时间（审计日志按命令文本匹配 bash 行的 target；无匹配 → 省略不显示）
function lastCallOf(cmd: string): string {
  const rows = logAll.value.filter((r) => r.tool === 'bash' && r.target === cmd && r.allowed)
  if (!rows.length) return ''
  const max = Math.max(...rows.map((r) => Number(r.created_at)))
  return fmtTs(max)
}

// 概览条三格统计
const releasedCount = computed(() => rules.value.filter((r) => !precheckReason(r.tokens)).length)
const notRunCount = computed(() => rules.value.filter((r) => precheckReason(r.tokens)).length)
const recentOkCount = computed(() => logAll.value.filter((r) => r.allowed).length)

// ---------- 区D：自定义命令（mono 输入 + 实时三行校验 + 放行） ----------
const customCmd = ref('')
const cTok = computed(() => checkTokens(customCmd.value))
const cMeta = computed(() => checkMeta(customCmd.value))
const cPriv = computed(() => checkPriv(customCmd.value))
const cAllOk = computed(() => customCmd.value.trim() && cTok.value.ok && cMeta.value.ok && cPriv.value.ok)
const cAlready = computed(() => isReleased(customCmd.value))
async function releaseCustom() {
  if (!cAllOk.value || cAlready.value) return
  const c = customCmd.value.trim()
  await release(c)
  if (isReleased(c)) customCmd.value = ''
}

// ---------- 区E：审计日志（RecordPanel 现状保留） ----------
const logAll = ref<ToolLogRow[]>([])
const logLoading = ref(false)
const { chatName, refresh: refreshChats } = useChatName()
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
const toolSummary = computed(() => [`共 ${logAll.value.length} 条工具调用（最近 50 条）`])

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

    <!-- 卡A：工具总线（保持现状） -->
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
      <div class="danger-note">bash 可执行任意命令；仅放行你确认安全的命令；模型只能逐字执行已放行的命令。</div>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirtyA || !loaded" @click="saveA">保存</button>
      </div>
    </div>

    <!-- 概览条：三格统计（已放行 / 不会执行 / 近期调用） -->
    <div class="overview">
      <div class="ov-cell">
        <div class="ov-num">{{ releasedCount }}</div>
        <div class="ov-label">已放行 N 条</div>
      </div>
      <div class="ov-cell">
        <div class="ov-num">{{ notRunCount }}</div>
        <div class="ov-label">不会执行 N 条</div>
      </div>
      <div class="ov-cell" title="口径：审计日志已加载（最近 50 条）内 allowed=true 的成功调用数">
        <div class="ov-num">{{ recentOkCount }}</div>
        <div class="ov-label">近期调用 N 次</div>
      </div>
    </div>

    <!-- 区B：推荐命令（瓦片网格 auto-fill minmax(200px,1fr)；3px 分类色条 + 图标 + 命令 + 说明 + 状态按钮） -->
    <div class="card reveal d2">
      <div class="card-title">推荐命令</div>
      <div class="tile-grid">
        <div v-for="b in BUILTIN" :key="b.cmd" class="tile" :style="{ '--cat': CAT[b.cat].color }">
          <span class="tile-bar"></span>
          <div class="tile-body">
            <div class="tile-top">
              <span class="tile-ico" :style="{ color: CAT[b.cat].color }" v-html="svgIcon(b.cat)"></span>
              <span class="cmd-split mono">
                <span class="cmd-word">{{ cmdOf(b.cmd) }}</span>
                <span v-if="argsOf(b.cmd).length" class="cmd-args">
                  <span v-for="(a, i) in argsOf(b.cmd)" :key="i" class="cmd-arg">{{ a }}</span>
                </span>
              </span>
            </div>
            <div class="tile-desc">{{ b.desc }}</div>
            <button
              v-if="isReleased(b.cmd)"
              class="tile-btn is-on"
              disabled
            >✓ 已放行</button>
            <button
              v-else
              class="tile-btn"
              :disabled="releasing.has(b.cmd)"
              @click="release(b.cmd)"
            >{{ releasing.has(b.cmd) ? '放行中…' : '放行' }}</button>
          </div>
        </div>
      </div>
    </div>

    <!-- 区C：已放行的命令（逐行：图标 + 命令 + 说明 + 不会执行徽标 + 最近调用 + 移除） -->
    <div class="card reveal d3">
      <div class="card-title">已放行的命令</div>
      <ul v-if="rules.length" class="allowed-list">
        <li v-for="r in rules" :key="r.id" class="allowed-row">
          <span class="allowed-ico" :style="{ color: CAT[catOf(r.tokens)].color }" v-html="svgIcon(catOf(r.tokens))"></span>
          <span class="cmd-split mono">
            <span class="cmd-word">{{ cmdOf(r.tokens) }}</span>
            <span v-if="argsOf(r.tokens).length" class="cmd-args">
              <span v-for="(a, i) in argsOf(r.tokens)" :key="i" class="cmd-arg">{{ a }}</span>
            </span>
          </span>
          <span class="allowed-desc">{{ BUILTIN.find((b) => b.cmd === r.tokens.trim())?.desc ?? '自定义命令' }}</span>
          <span v-if="precheckReason(r.tokens)" class="allowed-norun" :title="precheckReason(r.tokens) || ''">
            不会执行 · {{ precheckReason(r.tokens) }}
          </span>
          <span v-if="lastCallOf(r.tokens)" class="allowed-last" :title="`最近调用 ${lastCallOf(r.tokens)}`">最近 {{ lastCallOf(r.tokens) }}</span>
          <button class="allowed-x" title="移除" @click="removeRule(r)">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
          </button>
        </li>
      </ul>
      <div v-else class="hint">还没有放行任何命令，从上方推荐中选择或添加自定义命令</div>
    </div>

    <!-- 区D：自定义命令（mono 输入 + 实时三行校验 + 放行；全 ✓ 才可用） -->
    <div class="card reveal d4">
      <div class="card-title">自定义命令</div>
      <input
        v-model="customCmd"
        class="input mono custom-input"
        placeholder="输入完整命令，如 ls -la"
        spellcheck="false"
      />
      <!-- UI-3i T4：解析行（输入非空时出现）；命令词 + 参数胶囊（无参数显示「无参数」） -->
      <div v-if="customCmd.trim()" class="parse-line">
        <span class="parse-label">命令</span>
        <span class="parse-cmd mono">{{ cmdOf(customCmd) }}</span>
        <span class="parse-label">参数</span>
        <span v-if="argsOf(customCmd).length" class="cmd-args">
          <span v-for="(a, i) in argsOf(customCmd)" :key="i" class="cmd-arg">{{ a }}</span>
        </span>
        <span v-else class="cmd-args-none">无参数</span>
      </div>
      <div class="ck-lines">
        <div class="ck-line" :class="{ on: !!customCmd.trim() }">
          <span class="ck-mark" :class="customCmd.trim() ? (cTok.ok ? 'ok' : 'bad') : ''">{{ customCmd.trim() ? (cTok.ok ? '✓' : '✗') : '' }}</span>
          <span class="ck-label">不超过 8 个词</span>
          <span class="ck-detail">{{ cTok.detail }}</span>
        </div>
        <div class="ck-line" :class="{ on: !!customCmd.trim() }">
          <span class="ck-mark" :class="customCmd.trim() ? (cMeta.ok ? 'ok' : 'bad') : ''">{{ customCmd.trim() ? (cMeta.ok ? '✓' : '✗') : '' }}</span>
          <span class="ck-label">无特殊字符</span>
          <span class="ck-detail">{{ cMeta.detail }}</span>
        </div>
        <div class="ck-line" :class="{ on: !!customCmd.trim() }">
          <span class="ck-mark" :class="customCmd.trim() ? (cPriv.ok ? 'ok' : 'bad') : ''">{{ customCmd.trim() ? (cPriv.ok ? '✓' : '✗') : '' }}</span>
          <span class="ck-label">非特权命令</span>
          <span class="ck-detail">{{ cPriv.detail }}</span>
        </div>
      </div>
      <div class="custom-actions">
        <button v-if="cAlready" class="btn btn-primary" disabled>✓ 已放行</button>
        <button v-else class="btn btn-primary" :disabled="!cAllOk" @click="releaseCustom">放行</button>
        <span v-if="customCmd.trim() && !cAllOk" class="custom-block-note">该命令执行前会被安全规则拦截，无法放行</span>
      </div>
    </div>

    <!-- 区E：审计日志（RecordPanel 现状保留） -->
    <div class="card reveal d5">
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
.mono { font-family: var(--font-mono, monospace); }
.hint { font-size: var(--font-13); color: var(--text-3); margin-top: 4px; }
.actions { display: flex; gap: 8px; margin-top: 4px; }
/* 卡A */
.tool-switch-row { display: flex; align-items: center; justify-content: space-between; padding: 6px 0; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.danger-note {
  font-size: var(--font-12); color: var(--warn);
  background: rgba(251, 191, 36, 0.08);
  border: 1px solid rgba(251, 191, 36, 0.3);
  border-radius: 6px; padding: 8px 10px; margin: 10px 0;
}
/* 概览条 */
.overview {
  display: grid; grid-template-columns: repeat(3, 1fr); gap: 10px;
}
.ov-cell {
  padding: 12px 14px; border: 1px solid var(--line); border-radius: var(--r-md);
  background: var(--bg-glass); text-align: center;
}
.ov-num { font-size: 22px; font-weight: 700; color: var(--text-1); }
.ov-label { font-size: var(--font-12); color: var(--text-2); margin-top: 2px; }
.ov-cell { cursor: default; }
/* 区B 瓦片网格 */
.tile-grid {
  display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 10px;
}
.tile {
  display: flex; overflow: hidden;
  border: 1px solid var(--line); border-radius: var(--r-md);
  background: var(--bg-glass);
  transition: border-color var(--dur-fast), background var(--dur-fast);
}
.tile:hover { border-color: var(--line2); background: var(--surface-2, rgba(255,255,255,0.03)); }
.tile-bar { width: 3px; flex: none; background: var(--cat); }
.tile-body { flex: 1; min-width: 0; padding: 10px 12px; display: flex; flex-direction: column; gap: 6px; }
.tile-top { display: flex; align-items: center; gap: 8px; }
.tile-ico { display: inline-flex; flex: none; }
/* UI-3i T4 命令/参数分显：命令词 mono 15/600 text-1；参数胶囊 mono 12.5 text-2
   bg rgba(255,255,255,.06) radius 4 padding 1px 6px；参数间距 4px；命令↔首参 8px */
.cmd-split { display: inline-flex; align-items: center; gap: 8px; min-width: 0; overflow: hidden; }
.cmd-word { font-size: 15px; font-weight: 600; color: var(--text-1); white-space: nowrap; }
.cmd-args { display: inline-flex; gap: 4px; }
.cmd-arg {
  font-size: 12.5px; color: var(--text-2);
  background: rgba(255, 255, 255, 0.06);
  border-radius: 4px; padding: 1px 6px; white-space: nowrap;
}
/* 瓦片命令区（原 .tile-cmd 视觉并入 .cmd-split） */
.tile-top .cmd-split { overflow: hidden; text-overflow: ellipsis; flex: 1; }
.tile-desc { font-size: 13px; color: var(--text-2); }
.tile-btn {
  margin-top: 2px; height: 28px; padding: 0 12px; font-size: var(--font-12);
  border-radius: var(--r-sm); border: 1px solid var(--line2);
  background: var(--bg-glass); color: var(--text-1); cursor: pointer;
  transition: border-color var(--dur-fast), color var(--dur-fast), background var(--dur-fast);
}
.tile-btn:hover:not(:disabled) { border-color: var(--acc); color: var(--acc); }
.tile-btn:disabled { opacity: 0.55; cursor: default; }
.tile-btn.is-on { border-color: var(--ok); color: var(--ok); opacity: 1; }
/* 区C 已放行列表 */
.allowed-list { list-style: none; padding: 0; margin: 0; }
.allowed-row {
  display: flex; align-items: center; gap: 10px; flex-wrap: wrap;
  padding: 8px 4px; border-bottom: 1px solid var(--border);
}
.allowed-row:last-child { border-bottom: none; }
.allowed-ico { display: inline-flex; flex: none; }
.allowed-cmd { font-size: var(--font-13); color: var(--text-1); }
.allowed-desc { font-size: var(--font-12); color: var(--text-3); }
.allowed-norun {
  font-size: var(--font-11); padding: 1px 7px; border-radius: var(--r-pill);
  color: var(--warn); border: 1px solid var(--warn);
}
.allowed-last { font-size: var(--font-11); color: var(--text-3); margin-left: auto; }
.allowed-x {
  display: inline-flex; align-items: center; justify-content: center;
  width: 26px; height: 26px; border-radius: var(--r-sm);
  border: 1px solid transparent; background: transparent; color: var(--text-3); cursor: pointer;
  transition: border-color var(--dur-fast), color var(--dur-fast), background var(--dur-fast);
}
.allowed-x:hover { border-color: var(--line2); color: var(--danger); background: var(--surface-2, rgba(255,255,255,0.03)); }
/* 区D 自定义 */
.custom-input { width: 100%; box-sizing: border-box; height: 38px; }
/* UI-3i T4 解析行：11px text-3 标签「命令」「参数」+ 同款命令词/胶囊渲染 */
.parse-line {
  display: flex; align-items: center; gap: 8px; flex-wrap: wrap;
  margin: 8px 0 0; padding: 6px 10px;
  border: 1px dashed var(--line); border-radius: var(--r-sm);
  background: var(--bg-glass);
}
.parse-label { font-size: 11px; color: var(--text-3); }
.parse-cmd { font-size: 15px; font-weight: 600; color: var(--text-1); font-family: var(--font-mono, monospace); }
.cmd-args-none { font-size: 11px; color: var(--text-3); }
.ck-lines { display: flex; flex-direction: column; gap: 4px; margin: 8px 0 10px; }
.ck-line { display: flex; align-items: center; gap: 8px; font-size: var(--font-12); color: var(--text-3); }
.ck-line.on { color: var(--text-2); }
.ck-mark { width: 16px; text-align: center; font-weight: 700; }
.ck-mark.ok { color: var(--ok); }
.ck-mark.bad { color: var(--danger); }
.ck-label { min-width: 90px; }
.ck-detail { color: var(--text-3); }
.custom-actions { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.custom-block-note { font-size: var(--font-12); color: var(--warn); }
</style>
