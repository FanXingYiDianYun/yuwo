<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import {
  Activity, BarChart3, Boxes, Bug, CircleUser, Cpu, FolderHeart,
  Image as ImageIcon, KeyRound, MessageSquare, Mic, Moon, Network, ScrollText,
  ShieldCheck, SlidersHorizontal, Sparkles, Sun, Type, Users, Waypoints, Wrench,
} from 'lucide-vue-next'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import StatusDot from '../components/StatusDot.vue'
import ToastHost from '../components/ToastHost.vue'
import { getState, putConfig, type AppState } from '../api'

const route = useRoute()
const theme = ref<'dark' | 'light'>('dark')
const state = ref<AppState | null>(null)
const switching = ref(false)
let timer: ReturnType<typeof setInterval> | null = null

async function poll() {
  try {
    state.value = await getState()
  } catch { /* 保留旧数据 */ }
}

function toggleTheme() {
  theme.value = theme.value === 'dark' ? 'light' : 'dark'
}

async function setFlag(key: 'master_enabled' | 'trial_mode', v: boolean) {
  const old = state.value
  // 乐观更新
  if (old) state.value = { ...old, [key]: v }
  switching.value = true
  try {
    await putConfig({ [key]: v })
  } catch {
    // 失败回滚
    state.value = old
  } finally {
    switching.value = false
  }
}

onMounted(() => {
  poll()
  timer = setInterval(poll, 5000)
})
onUnmounted(() => { if (timer) clearInterval(timer) })

interface NavItem { label: string; to: string; icon: typeof Activity }
interface NavGroup { label: string; items: NavItem[] }

const nav: NavGroup[] = [
  { label: '', items: [
    { label: '仪表盘', to: '/platform/dashboard', icon: Activity },
    { label: '调试对话', to: '/platform/debug', icon: Bug },
  ] },
  {
    label: '人设',
    items: [
      { label: '人格', to: '/persona/persona', icon: CircleUser },
      { label: 'AI 娘向导', to: '/persona/wizard', icon: Sparkles },
      { label: '聊天', to: '/persona/chat', icon: MessageSquare },
      { label: '主动搭话', to: '/persona/proactive', icon: Waypoints },
      { label: '心情与记忆', to: '/persona/mood', icon: FolderHeart },
      { label: '人物记忆', to: '/persona/memory', icon: Users },
      // UI-2 轮：星图（记忆条目零 token 共现图谱）
      { label: '星图', to: '/platform/graph', icon: Network },
    ],
  },
  {
    label: '表达',
    items: [
      { label: '语音', to: '/expression/voice', icon: Mic },
      { label: '表情库', to: '/expression/stickers', icon: ImageIcon },
      { label: '生图', to: '/expression/image', icon: BarChart3 },
    ],
  },
  {
    label: '平台',
    items: [
      { label: 'B站', to: '/platform/bilibili', icon: Cpu },
      { label: 'B站凭据', to: '/platform/bili', icon: KeyRound },
      { label: '群管', to: '/platform/groupadmin', icon: ShieldCheck },
      { label: '工具总线', to: '/platform/tools', icon: Wrench },
    ],
  },
  {
    label: '系统',
    items: [
      { label: '连接', to: '/system/connection', icon: SlidersHorizontal },
      { label: '模型', to: '/system/model', icon: Cpu },
      { label: '权限', to: '/system/access', icon: KeyRound },
      { label: '安全', to: '/system/safety', icon: ShieldCheck },
      { label: '模块', to: '/system/modules', icon: Boxes },
      { label: '日志', to: '/system/logs', icon: ScrollText },
      { label: '预设文案', to: '/settings/texts', icon: Type },
    ],
  },
]
</script>

<template>
  <div class="shell" :class="{ light: theme === 'light' }">
    <aside class="side">
      <div class="brand">
        <span class="brand-name">yuwo</span>
        <span class="brand-sub">鱼窝</span>
      </div>
      <nav class="nav">
        <template v-for="(group, gi) in nav" :key="gi">
          <div v-if="group.label" class="nav-group">{{ group.label }}</div>
          <RouterLink
            v-for="item in group.items" :key="item.to" :to="item.to"
            class="nav-item" :class="{ active: route.path === item.to }"
          >
            <component :is="item.icon" :size="16" />
            <span>{{ item.label }}</span>
          </RouterLink>
        </template>
      </nav>
    </aside>

    <div class="main">
      <header class="topbar">
        <StatusDot :phase="state?.gateway ?? 'not_configured'" />
        <div class="topbar-right">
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
          <button class="ghost icon-only" type="button" aria-label="切换主题" @click="toggleTheme">
            <Sun v-if="theme === 'dark'" :size="16" />
            <Moon v-else :size="16" />
          </button>
        </div>
      </header>
      <main class="content">
        <RouterView />
      </main>
    </div>
    <ToastHost />
  </div>
</template>

<style src="./main-layout.css" scoped></style>
