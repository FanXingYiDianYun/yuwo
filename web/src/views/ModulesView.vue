<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { getModules, putModuleEnabled, reloadModule, rescanModules, type ModuleView } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import StatusDot from '../components/StatusDot.vue'

const modules = ref<ModuleView[]>([])
const loading = ref(true)
const busyId = ref('')

const EXAMPLE = `{
  "id": "echo",
  "name": "回声插件",
  "version": "0.1.0",
  "description": "示例：向对话注入一条提示",
  "entry": "echo_plugin",
  "enabled_by_default": false
}`

async function load() {
  try {
    modules.value = (await getModules()).modules
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

async function rescan() {
  try {
    modules.value = (await rescanModules()).modules
    toast('已重新扫描')
  } catch { /* toast 已提示 */ }
}

function statePhase(m: ModuleView): string {
  if (!m.enabled) return 'disabled'
  if (m.kind === 'builtin') return 'ready'
  return m.state // running/handshaking/exited/error
}

function stateText(m: ModuleView): string {
  if (!m.enabled) return '已停用'
  if (m.kind === 'builtin') return '运行中'
  switch (m.state) {
    case 'running': return '运行中'
    case 'handshaking': return '握手中'
    case 'exited': return '已退出'
    case 'error': return '异常'
    default: return m.state
  }
}

async function toggle(m: ModuleView, v: boolean) {
  const old = modules.value
  // 乐观更新
  modules.value = modules.value.map((x) => (x.id === m.id ? { ...x, enabled: v } : x))
  busyId.value = m.id
  try {
    await putModuleEnabled(m.id, v)
    await load()
  } catch {
    modules.value = old // 回滚
  } finally {
    busyId.value = ''
  }
}

async function reload(m: ModuleView) {
  busyId.value = m.id
  try {
    await reloadModule(m.id)
    toast('已重载')
    await load()
  } catch { /* toast 已提示 */ } finally {
    busyId.value = ''
  }
}

onMounted(load)
</script>

<template>
  <div>
    <div class="head"><div class="eyebrow">MODULES</div><h1 class="page-title">模<span class="title-gradient">块</span></h1></div>

    <div class="card reveal" :style="{ '--d': '80ms' }">  style="margin-bottom: 12px">
      <div class="card-title-row">
        <div class="card-title" style="margin-bottom: 0">模块列表</div>
        <button class="btn btn-secondary" :disabled="loading" @click="rescan">重新扫描</button>
      </div>
      <div v-for="m in modules" :key="m.id" class="module-row">
        <div class="module-info">
          <div class="module-name">
            {{ m.name }} <span class="ver">v{{ m.version }}</span>
          </div>
          <div class="module-id">{{ m.id }}</div>
          <div v-if="m.error_msg" class="module-err">{{ m.error_msg }}</div>
        </div>
        <span class="chip">{{ m.kind === 'builtin' ? '内置' : '插件' }}</span>
        <StatusDot :phase="statePhase(m)" :label="stateText(m)" />
        <ToggleSwitch
          :model-value="m.enabled"
          :disabled="busyId === m.id"
          @update:model-value="(v: boolean) => toggle(m, v)"
        />
        <button
          v-if="m.kind === 'plugin'"
          class="btn btn-secondary"
          :disabled="busyId === m.id"
          @click="reload(m)"
        >重载</button>
      </div>
    </div>

    <div class="card reveal" :style="{ '--d': '160ms' }">  style="margin-bottom: 12px">
      <div class="card-title">自写插件</div>
      <div class="hint">
        将插件放入数据目录 modules/ 下，每个插件一个文件夹，含 module.json 与可执行文件，
        然后点击重新扫描。插件通过标准输入输出与本程序通信（JSON-RPC），崩溃不会影响主程序，可在列表中手动重载。
      </div>
      <pre class="example">{{ EXAMPLE }}</pre>
    </div>

    <div class="card reveal" :style="{ '--d': '240ms' }">>
      <div class="card-title">模块与安全</div>
      <div class="hint">
        模块可注入对话上下文与响应命令。所有注入内容均在人格卡与行为边界之后生效；出站文本一律经过安全页的泄漏防护与清洗规则。插件仅获得消息文本，不接触任何密钥。
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}
.module-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 0;
  border-bottom: 1px solid var(--border);
}
.module-info { flex: 1; min-width: 0; }
.module-name { font-size: 14px; color: var(--text); }
.ver { font-size: var(--font-12); color: var(--text-2); margin-left: 4px; }
.module-id {
  font-size: var(--font-12);
  color: var(--text-2);
  font-family: var(--font-mono);
  word-break: break-all;
}
.module-err { font-size: var(--font-12); color: var(--danger); margin-top: 2px; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; }
.example {
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: var(--radius);
  padding: 12px;
  font-family: var(--font-mono);
  font-size: var(--font-13);
  color: var(--text);
  overflow: auto;
}
</style>
