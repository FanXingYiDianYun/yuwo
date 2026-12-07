import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

// UI-3c A16：端口解耦——dev 代理 target 由 VITE_API_TARGET（或旧 YUWO_API_TARGET）指定，
// 默认 127.0.0.1:8788（与后端默认端口一致）。/api 走 HTTP 代理；ws:true 对未来 /api 下
// 升级的 WebSocket 连接（如 SSE 替代 WS）保持代理。前端源码零硬编码端口（API 全相对路径，
// 无 ws:// 直连——SSE 为 POST fetch 流式，天然走同源代理）。
const apiTarget = process.env.VITE_API_TARGET || process.env.YUWO_API_TARGET || 'http://127.0.0.1:8788'

export default defineConfig({
  plugins: [vue()],
  server: {
    proxy: {
      '/api': {
        target: apiTarget,
        ws: true,
        changeOrigin: true,
      },
    },
  },
})
