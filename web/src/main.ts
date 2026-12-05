import { createApp } from 'vue'
import App from './App.vue'
import { router } from './router'
import './styles/token.css'
import './styles/ui.css'
// UI-3a：tokens 同名重定义换肤 + base 组件层（后加载胜出，旧文件保留为回退）
import './styles/tokens.css'
import './styles/base.css'

createApp(App).use(router).mount('#app')
