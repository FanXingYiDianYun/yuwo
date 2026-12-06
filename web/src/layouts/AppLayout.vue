<script setup lang="ts">
// UI-3a §3.4 应用骨架：顶栏（站名/版本/状态/时钟/开关迁入）+ 四组折叠侧栏 + 内容滚动。
// 替换 MainLayout.vue（旧壳删除；路由结构零改动）。
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import {
  Activity, BarChart3, Boxes, Bug, CircleUser, Cpu, FolderHeart, HeartPulse,
  Image as ImageIcon, KeyRound, LayoutGrid, MessageSquare, Mic, Moon, Network,
  Plug, ScrollText, Shield, ShieldCheck, Sparkles, Sun, Type, Users, Wrench,
} from 'lucide-vue-next'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import StatusDot from '../components/StatusDot.vue'
import ToastHost from '../components/ToastHost.vue'
import ConfirmDialog from '../components/ConfirmDialog.vue'
import FieldBackground from '../components/FieldBackground.vue'
import TickerBar, { type TickerItem } from '../components/TickerBar.vue'
import { getMetrics, getState, putConfig, type AppState, type MetricsView } from '../api'

const route = useRoute()
const theme = ref<'dark' | 'light'>('dark')
const state = ref<AppState | null>(null)
const metrics = ref<MetricsView | null>(null)
const switching = ref(false)
const clock = ref('')
let stateTimer: ReturnType<typeof setInterval> | null = null
let metricsTimer: ReturnType<typeof setInterval> | null = null
let clockTimer: ReturnType<typeof setInterval> | null = null

const tickerItems = computed<TickerItem[]>(() => [
  { label: '状态', value: state.value ? (state.value.gateway === 'connected' ? '已连接' : state.value.gateway) : '--', tone: state.value?.gateway === 'connected' ? 'up' : 'neutral' },
  { label: '总开关', value: state.value ? (state.value.master_enabled ? '开' : '关') : '--', tone: state.value?.master_enabled ? 'up' : 'down' },
  { label: '试运行', value: state.value ? (state.value.trial_mode ? '开' : '关') : '--', tone: state.value?.trial_mode ? 'up' : 'down' },
])

async function poll() {
  try {
    state.value = await getState()
  } catch { /* 保留旧数据 */ }
}
async function pollMetrics() {
  try {
    metrics.value = await getMetrics()
  } catch { /* 保留旧数据 */ }
}
function tickClock() {
  clock.value = new Date().toLocaleTimeString('zh-CN', {
    timeZone: 'Asia/Shanghai', hour12: false,
    hour: '2-digit', minute: '2-digit', second: '2-digit',
  })
}

function toggleTheme() {
  theme.value = theme.value === 'dark' ? 'light' : 'dark'
  // 同步到 document 根：使 getComputedStyle(documentElement) 读到换肤值（图表 token 色），
  // 并派发主题事件供仪表盘重建图表样式（旧 MainLayout 仅 shell 局部类，此处增强）
  document.documentElement.classList.toggle('light', theme.value === 'light')
  window.dispatchEvent(new CustomEvent('yuwo-theme', { detail: theme.value }))
}

async function setFlag(key: 'master_enabled' | 'trial_mode', v: boolean) {
  const old = state.value
  if (old) state.value = { ...old, [key]: v }
  switching.value = true
  try {
    await putConfig({ [key]: v })
  } catch {
    state.value = old
  } finally {
    switching.value = false
  }
}

// ---------- 侧栏折叠（localStorage 记忆） ----------
const COLLAPSE_KEY = 'yuwo.sidebar.collapsed'
const collapsed = ref(false)
function toggleCollapse() {
  collapsed.value = !collapsed.value
  try { localStorage.setItem(COLLAPSE_KEY, collapsed.value ? '1' : '0') } catch { /* 隐私模式忽略 */ }
}

interface NavItem { label: string; to: string; icon: typeof Activity }
interface NavGroup { label: string; items: NavItem[] }

// 四组归组（§3.4 表为准；表未列路由按语义就近——附录注明）
const nav: NavGroup[] = [
  { label: '机器人', items: [
    { label: '对话', to: '/persona/chat', icon: MessageSquare },
    { label: '语音', to: '/expression/voice', icon: Mic },
    { label: '人格', to: '/persona/persona', icon: CircleUser },
    { label: 'AI 娘向导', to: '/persona/wizard', icon: Sparkles },
    { label: '主动搭话', to: '/persona/proactive', icon: HeartPulse },
    { label: '表情库', to: '/expression/stickers', icon: ImageIcon },
    { label: '生图', to: '/expression/image', icon: BarChart3 },
    { label: '工具总线', to: '/platform/tools', icon: Wrench },
    { label: '模块', to: '/system/modules', icon: Boxes },
    { label: '模板文案', to: '/settings/texts', icon: Type },
  ] },
  { label: '记忆', items: [
    { label: '记忆与做梦', to: '/persona/mood', icon: FolderHeart },
    { label: '人物记忆', to: '/persona/memory', icon: Users },
    { label: '星图', to: '/platform/graph', icon: Network },
  ] },
  { label: '接入', items: [
    { label: '模型接入', to: '/system/model', icon: Cpu },
    { label: '连接配置', to: '/system/connection', icon: Plug },
    { label: 'B站解析', to: '/platform/bilibili', icon: BarChart3 },
    { label: 'B站凭据', to: '/platform/bili', icon: KeyRound },
    { label: '群管', to: '/platform/groupadmin', icon: Shield },
  ] },
  { label: '观测', items: [
    { label: '仪表盘', to: '/platform/dashboard', icon: Activity },
    { label: '调试对话', to: '/platform/debug', icon: Bug },
    { label: '日志', to: '/system/logs', icon: ScrollText },
    { label: '访问权限', to: '/system/access', icon: KeyRound },
    { label: '安全', to: '/system/safety', icon: ShieldCheck },
  ] },
]

onMounted(() => {
  try { collapsed.value = localStorage.getItem(COLLAPSE_KEY) === '1' } catch { /* 默认展开 */ }
  poll()
  pollMetrics()
  tickClock()
  stateTimer = setInterval(poll, 5000)
  metricsTimer = setInterval(pollMetrics, 10000)
  clockTimer = setInterval(tickClock, 1000)
})
onUnmounted(() => {
  if (stateTimer) clearInterval(stateTimer)
  if (metricsTimer) clearInterval(metricsTimer)
  if (clockTimer) clearInterval(clockTimer)
})
</script>

<template>
  <div class="shell" :class="{ light: theme === 'light' }">
    <FieldBackground />
    <header class="topbar">
      <div class="topbar-left">
        <span class="mark" aria-hidden="true"></span>
        <span class="brand">YUNO 监控</span>
        <span class="eq" aria-hidden="true"><i></i><i></i><i></i><i></i></span>
        <span class="chip">v{{ metrics?.version ?? '--' }}</span>
        <span class="chip">{{ metrics ? (metrics.build_mode === 'embed' ? '单文件' : '磁盘') : '--' }}</span>
      </div>
      <div class="topbar-right">
        <StatusDot :phase="state?.gateway ?? 'not_configured'" />
        <span class="clock">{{ clock }}</span>
        <span class="flag">总开关</span>
        <ToggleSwitch
          :model-value="state?.master_enabled ?? false"
          :disabled="switching"
          @update:model-value="(v: boolean) => setFlag('master_enabled', v)"
        />
        <span class="flag">试运行</span>
        <ToggleSwitch
          :model-value="state?.trial_mode ?? true"
          :disabled="switching"
          @update:model-value="(v: boolean) => setFlag('trial_mode', v)"
        />
        <button class="icon-btn" type="button" aria-label="切换主题" @click="toggleTheme">
          <Sun v-if="theme === 'dark'" :size="16" />
          <Moon v-else :size="16" />
        </button>
      </div>
    </header>

    <div class="body">
      <aside class="side" :class="{ collapsed }">
        <button class="collapse-btn" type="button" :aria-label="collapsed ? '展开侧栏' : '折叠侧栏'" @click="toggleCollapse">
          <LayoutGrid :size="15" />
        </button>
        <nav class="nav">
          <div v-for="group in nav" :key="group.label" class="nav-group">
            <div class="eyebrow group-label">{{ collapsed ? '' : group.label }}</div>
            <RouterLink
              v-for="item in group.items" :key="item.to" :to="item.to"
              class="nav-item" :class="{ active: route.path === item.to }"
              :title="item.label"
            >
              <component :is="item.icon" :size="16" />
              <span v-if="!collapsed">{{ item.label }}</span>
            </RouterLink>
          </div>
        </nav>
      </aside>

      <main class="content">
        <RouterView v-slot="{ Component }">
          <Transition name="page" mode="out-in">
            <component :is="Component" />
          </Transition>
        </RouterView>
      </main>
    </div>

    <ToastHost />
    <ConfirmDialog />

    <TickerBar class="global-ticker" :items="tickerItems" />
  </div>
</template>

<style scoped>
.shell {
  display: grid;
  grid-template-rows: var(--topbar-h) 1fr;
  height: 100%;
}
.topbar {
  grid-row: 1;
  position: sticky;
  top: 0;
  z-index: 20;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 0 18px;
  background: color-mix(in srgb, var(--bg-1) 78%, transparent);
  backdrop-filter: blur(16px) saturate(140%);
  border-bottom: 1px solid var(--border);
  min-width: 0;
}
.topbar-left, .topbar-right { display: flex; align-items: center; gap: 10px; min-width: 0; }
.brand { font-size: 14px; font-weight: 600; letter-spacing: 0.06em; color: var(--text-1); white-space: nowrap; }
.flag { font-size: var(--font-12); color: var(--text-2); white-space: nowrap; }
.clock {
  font: var(--font-13) var(--font-mono);
  font-variant-numeric: tabular-nums;
  color: var(--text-2);
  white-space: nowrap;
}
.icon-btn {
  display: grid;
  place-items: center;
  width: 30px;
  height: 30px;
  border-radius: var(--r-pill);
  border: 1px solid var(--border);
  background: var(--bg-glass);
  color: var(--text-2);
  cursor: pointer;
  transition: color var(--dur-fast) var(--ease), border-color var(--dur-fast) var(--ease);
}
.icon-btn:hover { color: var(--text-1); border-color: var(--border-strong); }

.body {
  display: grid;
  grid-template-columns: auto 1fr;
  min-height: 0;
}
.side {
  width: var(--sidebar-w);
  position: sticky;
  top: var(--topbar-h);
  max-height: calc(100dvh - var(--topbar-h));
  overflow-y: auto;
  border-right: 1px solid var(--border);
  background: color-mix(in srgb, var(--bg-1) 60%, transparent);
  padding: 10px 10px 16px;
  box-sizing: border-box;
  transition: width var(--dur-slow) var(--ease);
}
.side.collapsed { width: var(--sidebar-w-collapsed); }
.side.collapsed .nav-item { justify-content: center; padding: 0; }
.collapse-btn {
  display: grid;
  place-items: center;
  width: 28px;
  height: 28px;
  margin-bottom: 6px;
  border-radius: var(--r-sm);
  border: 1px solid var(--border);
  background: var(--bg-glass);
  color: var(--text-2);
  cursor: pointer;
  transition: color var(--dur-fast) var(--ease);
}
.collapse-btn:hover { color: var(--text-1); }
.nav-group { margin-bottom: 10px; }
.group-label { display: block; padding: 6px 10px 4px; min-height: 14px; }
.nav-item {
  display: flex;
  align-items: center;
  gap: 10px;
  position: relative;
  padding: 0 10px;
  height: 32px;
  border-radius: var(--r-md);
  color: var(--text-2);
  font-size: var(--font-13);
  text-decoration: none;
  white-space: nowrap;
  overflow: hidden;
  transition: background var(--dur-fast) var(--ease), color var(--dur-fast) var(--ease);
}
.nav-item:hover { background: var(--bg-glass); color: var(--text-1); }
.nav-item.active {
  background: var(--bg-glass);
  color: var(--text-1);
  box-shadow: inset 0 0 0 1px var(--border);
}
.nav-item.active::before {
  content: '';
  position: absolute;
  left: 0;
  top: 7px;
  bottom: 7px;
  width: 3px;
  border-radius: 0 3px 3px 0;
  background: var(--accent);
}

.content {
  min-width: 0;
  overflow: auto;
  padding: 20px 24px calc(48px + var(--ticker-h, 34px));
}
.global-ticker { position: fixed; left: 0; right: 0; bottom: 0; z-index: 15; }
.page-enter-active, .page-leave-active {
  transition: opacity var(--dur) var(--ease);
}
.page-enter-from { opacity: 0; }
.page-leave-to { opacity: 0; }
</style>
