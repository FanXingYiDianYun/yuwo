import { createRouter, createWebHistory } from 'vue-router'
import DashboardView from './views/DashboardView.vue'
import PlaceholderView from './views/PlaceholderView.vue'

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: '/', name: 'dashboard', component: DashboardView },
    // 人设
    { path: '/persona', component: PlaceholderView, meta: { title: '人格' } },
    { path: '/chat', component: PlaceholderView, meta: { title: '聊天' } },
    { path: '/speakup', component: PlaceholderView, meta: { title: '主动搭话' } },
    { path: '/mood', component: PlaceholderView, meta: { title: '心情与记忆' } },
    { path: '/people', component: PlaceholderView, meta: { title: '人物记忆' } },
    // 表达
    { path: '/voice', component: PlaceholderView, meta: { title: '语音' } },
    { path: '/stickers', component: PlaceholderView, meta: { title: '表情库' } },
    { path: '/imagegen', component: PlaceholderView, meta: { title: '生图' } },
    // 平台
    { path: '/bili', component: PlaceholderView, meta: { title: 'B站' } },
    // 系统
    { path: '/connect', component: PlaceholderView, meta: { title: '连接' } },
    { path: '/model', component: PlaceholderView, meta: { title: '模型' } },
    { path: '/access', component: PlaceholderView, meta: { title: '权限' } },
    { path: '/security', component: PlaceholderView, meta: { title: '安全' } },
    { path: '/modules', component: PlaceholderView, meta: { title: '模块' } },
    { path: '/logs', component: PlaceholderView, meta: { title: '日志' } },
  ],
})
