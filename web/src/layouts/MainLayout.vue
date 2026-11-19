<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { RouterView, useRoute } from 'vue-router'
import {
  Activity, BarChart3, Boxes, CircleUser, Cpu, FolderHeart,
  Image as ImageIcon, KeyRound, MessageSquare, Mic, Moon, ScrollText,
  ShieldCheck, SlidersHorizontal, Sun, Users, Waypoints,
} from 'lucide-vue-next'

type Phase = 'not_configured' | 'connecting' | 'ready' | 'reconnecting' | 'fatal'

interface AppState {
  gateway: Phase
  last_event_at?: number
  events_received: number
}

const route = useRoute()
const theme = ref<'dark' | 'light'>('dark')
const state = ref<AppState | null>(null)
let timer: ReturnType<typeof setInterval> | null = null

const phaseText = computed(() => {
  switch (state.value?.gateway) {
    case 'ready': return '已连接'
    case 'connecting': return '连接中'
    case 'reconnecting': return '重连中'
    case 'fatal': return '异常'
    default: return '未配置'
  }
})

const phaseColor = computed(() => {
  switch (state.value?.gateway) {
    case 'ready': return 'var(--ok)'
    case 'connecting': case 'reconnecting': return 'var(--accent)'
    case 'fatal': return 'var(--danger)'
    default: return 'var(--text-2)'
  }
})

async function poll() {
  try {
    const r = await fetch('/api/state')
    state.value = await r.json()
  } catch {
    /* 服务未启动时保持旧值 */
  }
}

function toggleTheme() {
  theme.value = theme.value === 'dark' ? 'light' : 'dark'
}

onMounted(() => {
  poll()
  timer = setInterval(poll, 5000)
})
onUnmounted(() => { if (timer) clearInterval(timer) })

interface NavItem { label: string; to: string; icon: typeof Activity }
interface NavGroup { label: string; items: NavItem[] }

const nav: NavGroup[] = [
  { label: '', items: [{ label: '概览', to: '/', icon: Activity }] },
  {
    label: '人设',
    items: [
      { label: '人格', to: '/persona', icon: CircleUser },
      { label: '聊天', to: '/chat', icon: MessageSquare },
      { label: '主动搭话', to: '/speakup', icon: Waypoints },
      { label: '心情与记忆', to: '/mood', icon: FolderHeart },
      { label: '人物记忆', to: '/people', icon: Users },
    ],
  },
  {
    label: '表达',
    items: [
      { label: '语音', to: '/voice', icon: Mic },
      { label: '表情库', to: '/stickers', icon: ImageIcon },
      { label: '生图', to: '/imagegen', icon: BarChart3 },
    ],
  },
  { label: '平台', items: [{ label: 'B站', to: '/bili', icon: Cpu }] },
  {
    label: '系统',
    items: [
      { label: '连接', to: '/connect', icon: SlidersHorizontal },
      { label: '模型', to: '/model', icon: Cpu },
      { label: '权限', to: '/access', icon: KeyRound },
      { label: '安全', to: '/security', icon: ShieldCheck },
      { label: '模块', to: '/modules', icon: Boxes },
      { label: '日志', to: '/logs', icon: ScrollText },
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
        <div class="status">
          <span class="dot" :style="{ background: phaseColor }" />
          <span class="status-text">{{ phaseText }}</span>
        </div>
        <div class="topbar-right">
          <button class="ghost" type="button">总开关</button>
          <button class="ghost" type="button">试运行</button>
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
  </div>
</template>

<style src="./main-layout.css" scoped></style>
