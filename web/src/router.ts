import { createRouter, createWebHistory } from 'vue-router'
import DashboardView from './views/DashboardView.vue'
import DebugChatView from './views/DebugChatView.vue'
import StarMapView from './views/StarMapView.vue'
import ConnectionView from './views/ConnectionView.vue'
import ModelView from './views/ModelView.vue'
import AccessView from './views/AccessView.vue'
import LogsView from './views/LogsView.vue'
import PersonaView from './views/PersonaView.vue'
import SafetyView from './views/SafetyView.vue'
import ModulesView from './views/ModulesView.vue'
import StickersView from './views/StickersView.vue'
import MemoryView from './views/MemoryView.vue'
import VoiceView from './views/VoiceView.vue'
import ProactiveView from './views/ProactiveView.vue'
import BilibiliView from './views/BilibiliView.vue'
import BiliView from './views/BiliView.vue'
import GroupAdminView from './views/GroupAdminView.vue'
import ImageView from './views/ImageView.vue'
import ToolsView from './views/ToolsView.vue'
import TextsView from './views/TextsView.vue'
import ChatlogView from './views/ChatlogView.vue'

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    // UI-1 轮：概览升级为监控仪表盘（/platform/dashboard）；'/' 重定向保持旧链接可用
    { path: '/', redirect: '/platform/dashboard' },
    { path: '/platform/dashboard', component: DashboardView },
    { path: '/platform/debug', component: DebugChatView },
    // UI-3a 轮：星图主题聚合（零 token 短语 DF 签名聚类 + 自研 canvas 径向星图）
    { path: '/platform/graph', component: StarMapView },
    // 人设（UI-3e D4：向导/心情并入人格页标签，做梦并入记忆页标签；旧路径零删除，重定向带 tab）
    { path: '/persona/persona', component: PersonaView },
    { path: '/persona/wizard', redirect: { path: '/persona/persona', query: { tab: 'wizard' } } },
    { path: '/persona/chat', redirect: '/persona/persona' }, // UI-3c A7：占位页移除，重定向人格页
    { path: '/persona/proactive', component: ProactiveView },
    { path: '/persona/mood', redirect: { path: '/persona/persona', query: { tab: 'mood' } } },
    { path: '/persona/memory', component: MemoryView },
    // 表达
    { path: '/expression/voice', component: VoiceView },
    { path: '/expression/stickers', component: StickersView },
    { path: '/expression/image', component: ImageView },
    // 平台
    { path: '/platform/bilibili', component: BilibiliView },
    { path: '/platform/bili', component: BiliView },
    { path: '/platform/groupadmin', component: GroupAdminView },
    { path: '/platform/tools', component: ToolsView },
    // UI-3f §3.2：对话记录页（观测组；会话列表 + 当日时间线 + 加载更早游标）
    { path: '/platform/chatlog', component: ChatlogView },
    // 系统
    { path: '/system/connection', component: ConnectionView },
    { path: '/system/model', component: ModelView },
    { path: '/system/access', component: AccessView },
    { path: '/system/logs', component: LogsView },
    { path: '/system/safety', component: SafetyView },
    { path: '/system/modules', component: ModulesView },
    // 设置
    { path: '/settings/texts', component: TextsView },
  ],
})
