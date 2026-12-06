<script setup lang="ts">
import { useRoute } from 'vue-router'
import { Bot, MessageSquare, Waypoints, FolderHeart, Users, Mic, Smile, Image as ImageIcon, Tv, ShieldCheck, Boxes } from 'lucide-vue-next'
import EmptyState from '../components/EmptyState.vue'

const route = useRoute()

// 空态文案（任务书 5.3 逐字，禁止改动）
const EMPTIES: Record<string, { icon: typeof Bot; title: string; description: string }> = {
  '/persona/persona': { icon: Bot, title: '人格', description: '人格卡与对话风格将在 E 版本提供，所有行为约束将与人设同级、独立可编辑。' },
  '/persona/chat': { icon: MessageSquare, title: '聊天', description: '回复风格设置将在 E 版本随人格系统提供。' },
  '/persona/proactive': { icon: Waypoints, title: '主动搭话', description: '主动搭话与官方主动消息配额管理器将在 G 版本提供。' },
  '/persona/mood': { icon: FolderHeart, title: '心情与记忆', description: '心情系统与长期记忆将在 G 版本提供。' },
  '/persona/memory': { icon: Users, title: '人物记忆', description: '人物记忆将在 G 版本提供。' },
  '/expression/voice': { icon: Mic, title: '语音', description: '语音条 TTS 将在 G 版本提供。' },
  '/expression/stickers': { icon: Smile, title: '表情库', description: '表情库（基于 @ 消息图片收集的改造版）将在 F 版本提供。' },
  '/expression/image': { icon: ImageIcon, title: '生图', description: '生图接入将在 F 版本提供。' },
  '/platform/bilibili': { icon: Tv, title: 'B站', description: 'B 站内容读取将在后续版本提供。' },
  '/system/safety': { icon: ShieldCheck, title: '安全', description: '策略与红线编辑器将在 E 版本提供：原项目硬编码的行为约束将全部外置为与人设同级的独立可编辑配置（policies/）。' },
  '/system/modules': { icon: Boxes, title: '模块', description: '模块系统（内置进程内模块 + 子进程插件）将在 E 版本提供。' },
}

const empty = EMPTIES[route.path]
</script>

<template>
  <div class="placeholder-view">
    <div class="head">
      <div class="eyebrow">PLACEHOLDER</div>
      <h1 class="page-title">{{ empty?.title ?? '页面' }}</h1>
    </div>
    <div class="card reveal" :style="{ '--d': '80ms' }">
      <EmptyState v-if="empty" :icon="empty.icon" :title="empty.title" :description="empty.description" />
    </div>
  </div>
</template>

<style scoped>
.placeholder-view { display: flex; flex-direction: column; gap: 12px; }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 0; }
</style>
