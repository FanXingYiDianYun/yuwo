<script setup lang="ts">
// UI3l T7 工具页主从重设计：
//   卡「工具总线」= 一行双开关（bash 白名单 + Order 应用工具）+ 一行状态（已放行 N 条 · M 个命令 · 不会执行 K · 近期调用 J 次）+ 危险提示；不再有独立统计卡。
//   标签页「命令 | 审计」：命令页 = 主从布局（≥900px 左 320 / 右自适应；<900px 上下堆叠）——左列 CommandList（搜索/筛选 chips/40px 行/添加命令），右列 CommandDetail（头/规则/添加参数组合/推荐组合）；审计页 = 既有 RecordPanel 原样迁入。
// 存储、POST 形状、内置库、deny_check 前端镜像、最近调用匹配全部沿用现状（分组与筛选纯前端计算，铁律 18）。
// 放行/移除即时生效（既有单条 POST/DELETE 端点）。图标内联 SVG；hover 零位移（仅 bg/border/color 过渡）。
import { computed, onMounted, ref } from 'vue'
import {
  getConfig, putConfig, getBushRules, addBushRule, deleteBushRule, getToolLog,
  getSudoStatus, sudoAction,
  type BushRule, type ToolLogRow, type SudoStatus,
} from '../api'
import { toast } from '../components/toast'
import { useConfirm } from '../components/useConfirm'
import FormField from '../components/FormField.vue'
import RecordPanel from '../components/RecordPanel.vue'
import type { RPColumn, RPFilter } from '../components/RecordPanel.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import { useChatName } from '../composables/useChatName'
import CommandList from './tools/CommandList.vue'
import CommandDetail from './tools/CommandDetail.vue'
import type { CmdRow, Checks, DetailSel } from './tools/CommandList.vue'

// ---------- 卡「工具总线」：双开关 + 保存（沿用现状 saveA） ----------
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
// 后端单一来源（server/src/chat/tools.rs）：白名单条目与请求命令「整条逐字相等」才放行；保存与执行双重校验。
const MAX_TOKENS = 8
const METACHARS = [';', '|', '&', '>', '<', '`', '(', ')', '"', "'"]
const PRIVILEGED = ['sudo', 'su', 'rm', 'dd', 'mkfs', 'shutdown', 'reboot', 'halt', 'poweroff', 'chmod', 'chown', 'kill', 'pkill', 'mount', 'umount', 'useradd', 'passwd']
function tokensOf(cmd: string): string[] {
  return cmd.trim().split(/\s+/).filter(Boolean)
}
// 参数 = 余下 token（分词安全依据：METACHARS 含引号 + 引号双保险拒 + 非法空白拒 → 白名单条目内无歧义）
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
// 整条预检（任一不过 → 返回原因；用于「不会执行」判定 + 放行前置）
function precheckReason(cmd: string): string | null {
  if (!cmd.trim()) return null
  if (!checkTokens(cmd).ok) return `超 ${MAX_TOKENS} 词`
  const b = checkMeta(cmd)
  if (!b.ok) return `元字符 ${b.detail}`
  const c = checkPriv(cmd)
  if (!c.ok) return `特权 ${c.detail}`
  return null
}
// 三行校验聚合（CommandList 添加行 / CommandDetail 参数组合行共用）
function checksOf(cmd: string): Checks {
  return { full: cmd, tok: checkTokens(cmd), meta: checkMeta(cmd), priv: checkPriv(cmd) }
}

// ---------- 内置库（逐条对照 deny_check 自检后入码；全 12 组合/9 母命令通过，无剔除） ----------
type Cat = 'res' | 'disk' | 'cpu' | 'time' | 'sys' | 'user'
interface LibItem { cmd: string; desc: string; cat: Cat }
const BUILTIN: LibItem[] = [
  { cmd: 'free', desc: '查看内存（无参数）', cat: 'res' },
  { cmd: 'free -h', desc: '查看内存（人类可读）', cat: 'res' },
  { cmd: 'free -m', desc: '查看内存（MB）', cat: 'res' },
  { cmd: 'free -h -t', desc: '查看内存（含合计）', cat: 'res' },
  { cmd: 'df -h', desc: '查看磁盘（人类可读）', cat: 'disk' },
  { cmd: 'uptime', desc: '运行时长与负载', cat: 'time' },
  { cmd: 'uname -a', desc: '内核与系统信息', cat: 'sys' },
  { cmd: 'hostname', desc: '主机名', cat: 'sys' },
  { cmd: 'cat /etc/os-release', desc: '系统版本', cat: 'sys' },
  { cmd: 'whoami', desc: '当前用户', cat: 'user' },
  { cmd: 'date', desc: '当前时间', cat: 'time' },
  { cmd: 'nproc', desc: 'CPU 核数', cat: 'cpu' },
]
// 分类 → 色 + 图标（内联 SVG，20px，stroke 1.5，currentColor）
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
function iconFor(cat: string): string {
  return svgIcon((cat in CAT ? cat : 'custom') as Cat | 'custom')
}
function colorFor(cat: string): string {
  return CAT[(cat in CAT ? cat : 'custom') as Cat | 'custom'].color
}

// ---------- 已放行命令（后端持久化） ----------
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
const releasing = ref<Set<string>>(new Set())
function isReleased(cmd: string): boolean {
  return rules.value.some((r) => r.tokens.trim() === cmd.trim())
}
// 即时放行（返回是否成功；铁律 20：POST 现表单条；失败 toast 回滚）
async function release(cmd: string): Promise<boolean> {
  const c = cmd.trim()
  if (!c || isReleased(c)) return false
  if (precheckReason(c)) { toast(`不可放行：${precheckReason(c)}`, false); return false }
  releasing.value.add(c)
  let ok = false
  try {
    const r = await addBushRule(c, '')
    if (r.ok) { await loadRules(); toast(`已放行 ${c}`); ok = true }
    else toast(`放行失败：${r.error || '后端拒绝'}`, false)
  } catch { toast('放行失败', false) } finally {
    releasing.value.delete(c)
  }
  return ok
}
// 即时移除（可执行条目 → ConfirmDialog；「不会执行」条目直接移除）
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

// ---------- 主从布局：按母命令（首词）分组为 CmdRow（纯前端计算；存储不变） ----------
function cmdKeyOf(cmd: string): string {
  return cmd.trim().split(/\s+/).filter(Boolean)[0] ?? cmd.trim()
}
interface CmdGroup { key: string; cat: Cat; desc: string; combos: LibItem[] }
const builtinGroups = computed<CmdGroup[]>(() => {
  const map = new Map<string, CmdGroup>()
  for (const b of BUILTIN) {
    const k = cmdKeyOf(b.cmd)
    let g = map.get(k)
    if (!g) { g = { key: k, cat: b.cat, desc: b.desc, combos: [] }; map.set(k, g) }
    g.combos.push(b)
  }
  return [...map.values()]
})
const builtinByKey = computed(() => {
  const m = new Map<string, CmdGroup>()
  for (const g of builtinGroups.value) m.set(g.key, g)
  return m
})
const rows = computed<CmdRow[]>(() => {
  const byKey = new Map<string, CmdRow>()
  const ensure = (k: string): CmdRow => {
    let r = byKey.get(k)
    if (!r) {
      const b = builtinByKey.value.get(k)
      r = { key: k, cat: b?.cat ?? 'custom', desc: b?.desc ?? '', execCount: 0, hasBad: false, isBuiltin: !!b, kind: 'recommended' }
      byKey.set(k, r)
    }
    return r
  }
  for (const k of builtinByKey.value.keys()) ensure(k)
  for (const rule of rules.value) {
    const k = cmdKeyOf(rule.tokens)
    const r = ensure(k)
    if (precheckReason(rule.tokens)) r.hasBad = true
    else r.execCount++
  }
  const list = [...byKey.values()]
  for (const r of list) {
    if (r.execCount > 0) r.kind = 'exec'
    else if (r.hasBad) r.kind = 'bad'
    else r.kind = r.isBuiltin ? 'recommended' : 'exec'
  }
  const order: Record<string, number> = { exec: 0, recommended: 1, bad: 2 }
  return list.sort((a, b) => order[a.kind] - order[b.kind] || a.key.localeCompare(b.key))
})
const selected = ref<string | null>(null)
function select(key: string) {
  selected.value = key
}
// 左列「+ 添加命令」成功后选中新命令（规格 5.2）
async function addAndSelect(cmd: string): Promise<boolean> {
  const ok = await release(cmd)
  if (ok) selected.value = cmdKeyOf(cmd)
  return ok
}
const detailSel = computed<DetailSel | null>(() => {
  if (!selected.value) return null
  const key = selected.value
  const row = rows.value.find((r) => r.key === key)
  if (!row) return null
  const b = builtinByKey.value.get(key)
  const keyRules = rules.value.filter((r) => cmdKeyOf(r.tokens) === key)
  const badReasons = [...new Set(keyRules.map((r) => precheckReason(r.tokens)).filter((x): x is string => !!x))]
  return {
    key,
    cat: row.cat,
    desc: row.desc,
    isBuiltin: row.isBuiltin,
    hasBad: row.hasBad,
    badReasons,
    rules: keyRules,
    combos: b?.combos ?? [],
  }
})

// ---------- 卡状态行 / 概览统计（铁律 18：口径沿用现状） ----------
const releasedCount = computed(() => rules.value.filter((r) => !precheckReason(r.tokens)).length)
const notRunCount = computed(() => rules.value.filter((r) => precheckReason(r.tokens)).length)
const execKeyCount = computed(() => rows.value.filter((r) => r.kind === 'exec').length)
const recentOkCount = computed(() => logAll.value.filter((r) => r.allowed).length)

// ---------- 审计日志（RecordPanel 现状保留，迁入「审计」标签页） ----------
const logAll = ref<ToolLogRow[]>([])
const logLoading = ref(false)
const { chatName, refresh: refreshChats } = useChatName()
const logRows = computed(() => logAll.value.map((r) => ({ ...r })))
function fmtTs(t: number): string {
  if (!t) return ''
  return new Date(t * 1000).toLocaleString('zh-CN', { hour12: false })
}
const toolColumns: RPColumn[] = [
  { key: 'created_at', label: '时间', fmt: (_r, v) => fmtTs(Number(v)) },
  { key: 'chat_id', label: '会话', mono: true, fmt: (_r, v) => chatName(String(v)) },
  { key: 'sender', label: '成员', mono: true },
  { key: 'tool', label: '工具' },
  // UI3n B3：执行模式（whitelist 白名单逐字匹配 / sudo 提权；旧记录缺省 whitelist）
  { key: 'mode', label: '模式', mono: true, fmt: (_r, v) => (v ? String(v) : 'whitelist') },
  { key: 'allowed', label: '结果', fmt: (_r, v) => (v ? '放行' : '拒绝'), dangerWhen: (r) => !r.allowed },
  { key: 'exit_code', label: 'exit', mono: true, fmt: (_r, v) => (v == null ? '—' : String(v)) },
  { key: 'target', label: '目标', mono: true, table: false },
]
const toolFilters = computed<RPFilter[]>(() => {
  const vals = [...new Set(logAll.value.map((r) => (r.allowed ? '放行' : '拒绝')))]
  if (!vals.length) return []
  return [{ key: 'allowed', label: '结果', options: vals.map((v) => ({ label: v, value: v })) }]
})
// 最近调用（审计日志按命令文本匹配 bash 行的 target；无匹配 → 空串不显示；口径沿用现状）
function lastCallOf(cmd: string): string {
  const rows = logAll.value.filter((r) => r.tool === 'bash' && r.target === cmd && r.allowed)
  if (!rows.length) return ''
  const max = Math.max(...rows.map((r) => Number(r.created_at)))
  return fmtTs(max)
}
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

// ---------- 标签页（命令 | 审计） ----------
const tab = ref<'cmds' | 'audit'>('cmds')

// ---------- UI3n B3：sudo 提权卡（§9.4 解释 A：独立卡 + 风险文案 + 口令确认 + 密码录入 + 状态/停用） ----------
const sudo = ref<SudoStatus | null>(null)
const sudoBusy = ref(false)
const sudoMaster = ref('')
const sudoPw = ref('')
const sudoPhrase = ref('')
async function loadSudo() {
  try {
    sudo.value = await getSudoStatus()
  } catch { /* 后端旧版本无 /api/sudo，卡隐藏 */ }
}
function phraseOk(): boolean {
  return !!sudo.value && sudoPhrase.value === sudo.value.enable_phrase
}
async function sudoEnable() {
  if (!sudo.value || sudoBusy.value) return
  if (!sudoMaster.value || !sudoPw.value) {
    toast('主口令与 sudo 密码均必填', false)
    return
  }
  const ok = await useConfirm({
    title: '开启 sudo 完全授权',
    message: '开启后 owner/白名单用户在私聊可执行任意本机命令（红线仍拒绝）。密码将加密落盘；每次重启默认关闭。确认继续？',
  })
  if (!ok) return
  sudoBusy.value = true
  try {
    const r = await sudoAction('enable', {
      master_password: sudoMaster.value,
      sudo_password: sudoPw.value,
      phrase: sudoPhrase.value,
    })
    if (!r.ok) toast(r.error || '开启失败', false)
    else toast('sudo 提权已开启（重启默认关闭）')
    sudoMaster.value = ''
    sudoPw.value = ''
    sudoPhrase.value = ''
    await loadSudo()
  } finally {
    sudoBusy.value = false
  }
}
// UI3n B3 §9.2：重启后解锁（kv 存加密密文；主口令现输入现派生 KEK，不落盘不缓存）
async function sudoUnlock() {
  if (sudoBusy.value || !sudoMaster.value) return
  sudoBusy.value = true
  try {
    const r = await sudoAction('unlock', { master_password: sudoMaster.value })
    if (r.ok) toast('sudo 提权已解锁并启用（重启默认关闭仍生效）')
    else toast(r.error || '解锁失败（主口令错误或密文损坏）', false)
    sudoMaster.value = ''
    await loadSudo()
  } finally {
    sudoBusy.value = false
  }
}
async function sudoDisable() {
  if (sudoBusy.value) return
  sudoBusy.value = true
  try {
    const r = await sudoAction('disable')
    if (r.ok) toast('sudo 提权已停用（恢复白名单模式）')
    await loadSudo()
  } finally {
    sudoBusy.value = false
  }
}
async function sudoClearSecret() {
  if (sudoBusy.value) return
  const ok = await useConfirm({
    title: '清除加密密码',
    message: '删除落盘的 sudo 密码密文并停用提权（面板重新录入前不可再启用）。继续？',
  })
  if (!ok) return
  sudoBusy.value = true
  try {
    const r = await sudoAction('clear_secret')
    if (r.ok) toast('已清除加密密码')
    await loadSudo()
  } finally {
    sudoBusy.value = false
  }
}

onMounted(() => {
  load()
  loadRules()
  loadLog()
  refreshChats()
  loadSudo()
})
</script>

<template>
  <div class="page-stack">
    <div class="head"><div class="eyebrow">TOOLS</div><h1 class="page-title">工具</h1></div>

    <!-- 卡「工具总线」：双开关一行 + 状态行 + 危险提示（不再独立统计卡） -->
    <div class="card reveal d1">
      <div class="card-title">工具总线</div>
      <div class="bus-sw">
        <div class="sw-group">
          <span class="switch-label">bash 白名单</span>
          <ToggleSwitch v-if="loaded" :model-value="bushEnabled" @update:model-value="(v: boolean) => (bushEnabled = v)" />
        </div>
        <div class="sw-group">
          <span class="switch-label">Order 应用工具（draw/sing/meme）</span>
          <ToggleSwitch v-if="loaded" :model-value="orderToolsEnabled" @update:model-value="(v: boolean) => (orderToolsEnabled = v)" />
        </div>
        <button class="btn btn-primary" :disabled="!dirtyA || !loaded" @click="saveA">保存</button>
      </div>
      <div class="bus-status">
        已放行 {{ releasedCount }} 条 · {{ execKeyCount }} 个命令 · 不会执行 {{ notRunCount }} · 近期调用 {{ recentOkCount }} 次
      </div>
      <div class="danger-note">bash 可执行任意命令；仅放行你确认安全的命令；模型只能逐字执行已放行的命令。</div>
    </div>

    <!-- UI3n B3：卡「sudo 提权」（§9.4 解释 A：独立卡 + 风险文案 + 口令确认 + 密码录入 + 状态/停用） -->
    <div v-if="sudo" class="card reveal d1 sudo-card">
      <div class="card-title-row">
        <div class="card-title">sudo 提权<span v-if="sudo.enabled" class="badge-on">运行中</span></div>
        <div class="sudo-actions">
          <template v-if="!sudo.enabled">
            <button class="btn btn-primary" :disabled="sudoBusy || !sudo.platform_supported" @click="sudoEnable">
              {{ sudoBusy ? '…' : '开启提权' }}
            </button>
          </template>
          <template v-else>
            <button class="btn btn-danger" :disabled="sudoBusy" @click="sudoDisable">
              {{ sudoBusy ? '…' : '停用' }}
            </button>
            <button class="btn btn-secondary" :disabled="sudoBusy" @click="sudoClearSecret">清除密码</button>
          </template>
        </div>
      </div>

      <!-- 平台不支持（Win/mac 无 sudo -S 语义，§9.5） -->
      <div v-if="!sudo.platform_supported" class="danger-note">
        当前平台不支持 sudo 提权（仅 Linux；Windows / macOS 请以管理员/权限身份启动进程代替）。
      </div>

      <template v-else>
        <!-- 风险说明（§9.7 文案） -->
        <div class="sudo-risk">
          <div class="risk-line"><b>「sudo 完全授权模式」</b>一旦开启，owner/白名单用户在私聊里的命令可获本机管理员权限。</div>
          <ul>
            <li>密码加密落盘：防误看、防误提交（git/截图/日志），但防不了拥有本机管理员权限的人。</li>
            <li>每次重启后默认关闭；可随时在面板「停用」或在 QQ 发送口令 <code>{{ sudo.disable_phrase }}</code> 立即关闭。</li>
            <li>红线（rm -rf /、mkfs、dd 写块设备、fork 炸弹等）仍被拒绝——这只是防误伤，不是安全边界。</li>
            <li>完全授权 = 把本机交给对话模型；请确认只有你自己能触发。</li>
          </ul>
        </div>

        <!-- 运行中状态 -->
        <div v-if="sudo.enabled" class="sudo-status">
          状态：已启用（owner/白名单私聊免白名单逐字匹配，红线仍硬拒）
          <span v-if="sudo.auth_failed" class="tc bad"> · 密码失效：请重新录入或「清除密码」</span>
          <span v-if="!sudo.pw_cached" class="tc bad"> · 内存无密码（需重新开启）</span>
        </div>

        <!-- 未启用：新录入区（无已存密文）/ 解锁区（有已存密文，重启后） -->
        <div v-else class="sudo-form">
          <template v-if="sudo.secret_stored">
            <div class="hint">已存加密 sudo 密码（重启后默认关闭；用主口令解出并重新启用，密码不落任何日志）。</div>
            <FormField label="主口令（解出已存加密的 sudo 密码）">
              <input v-model="sudoMaster" type="password" class="input" placeholder="与首次开启时一致" />
            </FormField>
            <button class="btn btn-primary" :disabled="sudoBusy || !sudoMaster" @click="sudoUnlock">
              {{ sudoBusy ? '…' : '解锁并启用' }}
            </button>
          </template>
          <template v-else>
            <div class="form-grid">
              <FormField label="主口令（用于加密 sudo 密码，仅你本人掌握）">
                <input v-model="sudoMaster" type="password" class="input" placeholder="不保存、仅用于本进程加密" />
              </FormField>
              <FormField label="sudo 密码（本机管理员账户）">
                <input v-model="sudoPw" type="password" class="input" placeholder="将经 sudo -S -k 验证后加密落盘" />
              </FormField>
            </div>
            <FormField label="风险确认口令（须逐字输入上方口令才可开启）">
              <input v-model="sudoPhrase" class="input" :placeholder="sudo.enable_phrase" />
            </FormField>
            <div v-if="!phraseOk()" class="hint">确认口令未输入正确，无法开启。</div>
          </template>
        </div>
      </template>
    </div>

    <!-- 标签页「命令 | 审计」 -->
    <div class="card reveal d2">
      <div class="tool-tabs">
        <button class="tool-tab" :class="{ on: tab === 'cmds' }" @click="tab = 'cmds'">命令</button>
        <button class="tool-tab" :class="{ on: tab === 'audit' }" @click="tab = 'audit'">审计</button>
      </div>

      <!-- 命令页：主从布局（≥900px 左 320 / 右自适应；<900px 上下堆叠） -->
      <div v-show="tab === 'cmds'" class="md-wrap">
        <div class="md-grid">
          <CommandList
            :rows="rows"
            :selected="selected"
            :checks="checksOf"
            :precheck="precheckReason"
            :is-released="isReleased"
            :add="addAndSelect"
            :icon-for="iconFor"
            :color-for="colorFor"
            @select="select"
          />
          <CommandDetail
            :sel="detailSel"
            :args-of="argsOf"
            :precheck="precheckReason"
            :is-released="isReleased"
            :last-call-of="lastCallOf"
            :checks="checksOf"
            :release="async (c) => { await release(c) }"
            :remove-rule="removeRule"
            :icon-for="iconFor"
            :color-for="colorFor"
          />
        </div>
      </div>

      <!-- 审计页：既有 RecordPanel 原样迁入 -->
      <div v-show="tab === 'audit'" class="audit-pane">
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
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; margin-bottom: 12px; }
.card-title-row { display: flex; align-items: center; justify-content: space-between; margin-bottom: 12px; }
.card-title-row .card-title { margin-bottom: 0; }
.title-no-mb { margin-bottom: 0; }
.mono { font-family: var(--font-mono, monospace); }

/* 卡「工具总线」 */
.bus-sw { display: flex; align-items: center; gap: 18px; flex-wrap: wrap; }
.sw-group { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.bus-sw .btn { margin-left: auto; height: 34px; }
.bus-status {
  font-size: var(--font-12); color: var(--text-3);
  margin: 12px 0 0; padding: 8px 12px;
  border: 1px solid var(--line); border-radius: var(--r-sm);
  background: var(--bg-glass);
}
.danger-note {
  font-size: var(--font-12); color: var(--warn);
  background: rgba(251, 191, 36, 0.08);
  border: 1px solid rgba(251, 191, 36, 0.3);
  border-radius: 6px; padding: 8px 10px; margin-top: 10px;
}

/* 标签页 */
.tool-tabs {
  display: flex; gap: 6px;
  border-bottom: 1px solid var(--line);
  margin-bottom: 14px;
}
.tool-tab {
  background: none;
  border: none;
  padding: 8px 14px;
  font-size: var(--font-14);
  font-weight: 500;
  color: var(--text-2);
  cursor: pointer;
  border-bottom: 2px solid transparent;
  margin-bottom: -1px;
}
.tool-tab.on { color: var(--text-1); border-bottom-color: var(--acc); }

/* 主从布局：≥900px 左 320 / 右自适应；<900px 上下堆叠 */
.md-grid { display: grid; grid-template-columns: 1fr; gap: 14px; }
@media (min-width: 900px) {
  .md-grid { grid-template-columns: 320px 1fr; }
}
.audit-pane { display: flex; flex-direction: column; gap: 6px; }

/* UI3n B3：sudo 提权卡 */
.sudo-card { border-color: rgba(248, 113, 113, 0.25); }
.sudo-card .badge-on {
  font-size: 10px; font-weight: 600; color: var(--ok, #34d399);
  background: rgba(52, 211, 153, 0.12);
  border: 1px solid rgba(52, 211, 153, 0.4);
  border-radius: var(--r-pill);
  padding: 1px 8px; letter-spacing: 0.06em; margin-left: 8px;
}
.sudo-actions { display: flex; gap: 6px; }
.sudo-risk {
  font-size: 12.5px; color: var(--text-2); line-height: 1.7;
  background: rgba(248, 113, 113, 0.06);
  border: 1px solid rgba(248, 113, 113, 0.2);
  border-radius: var(--r-md);
  padding: 10px 12px; margin-bottom: 12px;
}
.sudo-risk b { color: var(--er, #f87171); }
.sudo-risk ul { margin: 6px 0 0; padding-left: 18px; }
.sudo-risk li { margin: 2px 0; }
.sudo-risk code {
  font-family: var(--font-mono, monospace); font-size: 12px;
  background: var(--bg-2); padding: 0 4px; border-radius: 3px;
}
.sudo-status {
  font-size: 13px; color: var(--text-1);
  background: rgba(52, 211, 153, 0.08);
  border: 1px solid rgba(52, 211, 153, 0.25);
  border-radius: var(--r-md);
  padding: 10px 12px;
}
.sudo-status .bad { color: var(--er, #f87171); }
.sudo-form { display: flex; flex-direction: column; gap: 10px; }
.sudo-form .form-grid { display: grid; grid-template-columns: 1fr; gap: 10px; }
@media (min-width: 900px) {
  .sudo-form .form-grid { grid-template-columns: 1fr 1fr; }
}
.sudo-form .input {
  width: 100%; background: var(--bg-2);
  border: 1px solid var(--line); border-radius: var(--r-md);
  padding: 8px 10px; font-size: 13px; color: var(--text-1);
}
</style>
