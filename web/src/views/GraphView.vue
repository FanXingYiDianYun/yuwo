<script setup lang="ts">
// UI-2 轮：星图共现图谱页（§4.3 精确规格——零 token bigram 共现，纯前端渲染）
import { onMounted, onUnmounted, ref } from 'vue'
import * as echarts from 'echarts/core'
import { GraphChart } from 'echarts/charts'
import { GridComponent, TooltipComponent, LegendComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import { getMemories, getMemoryGraph, type GraphLink, type GraphNode, type MemoryItem } from '../api'
import { toast } from '../components/toast'

// ECharts 按需注册：本轮仅扩展 GraphChart（LegendComponent 既有，同包内模块注册非依赖变更，报告披露）
echarts.use([GraphChart, GridComponent, TooltipComponent, LegendComponent, CanvasRenderer])

const GRAPH_COLORS: Record<string, string> = { c2c: '#3b82f6', group: '#22c55e', manual: '#94a3b8' }

const nodes = ref<GraphNode[]>([])
const links = ref<GraphLink[]>([])
const loading = ref(false)
const chatFilter = ref('')
const chats = ref<string[]>([])

let chart: echarts.ECharts | null = null
const el = ref<HTMLDivElement | null>(null)

async function loadChats() {
  // 前端派生 distinct chat_id（复用 /api/memories，不新增后端端点）
  try {
    const r = await getMemories(undefined, 200, 0)
    const set = new Set<string>()
    for (const m of r.items as MemoryItem[]) set.add(m.chat_id)
    chats.value = Array.from(set).sort()
  } catch { /* toast 已提示 */ }
}

async function load() {
  loading.value = true
  try {
    const chat = chatFilter.value || undefined
    const g = await getMemoryGraph(120, chat)
    nodes.value = g.nodes
    links.value = g.links
    render()
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

function render() {
  if (!el.value) return
  if (!chart) chart = echarts.init(el.value)
  const nodeData = nodes.value.map((n) => ({
    id: String(n.id),
    name: n.label,
    value: n.size,
    symbolSize: n.size,
    itemStyle: { color: GRAPH_COLORS[n.group] ?? GRAPH_COLORS.manual },
    _content: n.content,
  }))
  const linkData = links.value.map((l) => ({
    source: String(l.source),
    target: String(l.target),
    lineStyle: { width: Math.min(6, l.weight), opacity: 0.5 },
  }))
  chart.setOption({
    tooltip: { trigger: 'item' },
    series: [{
      type: 'graph',
      layout: 'force',
      data: nodeData,
      links: linkData,
      roam: true,
      force: { repulsion: 120, edgeLength: [40, 120] },
      label: { show: true, fontSize: 10 },
      emphasis: { focus: 'adjacency', label: { show: true } },
    }],
  })
  chart.off('click')
  chart.on('click', (p: { data?: unknown }) => {
    const c = (p.data as { _content?: string } | undefined)?._content
    if (c) toast(c, true)
  })
}

function onFilter() {
  load()
}

function onResize() {
  chart?.resize()
}

onMounted(async () => {
  await loadChats()
  await load()
  window.addEventListener('resize', onResize)
})
onUnmounted(() => {
  window.removeEventListener('resize', onResize)
  chart?.dispose()
  chart = null
})
</script>

<template>
  <div>
    <h1 class="page-title">星图</h1>
    <div class="hint">
      记忆条目共现星图（零 token 启发式：字符 bigram 共享 ≥2 建边，带时间衰减）。节点 = 记忆（点大小综合权重与命中），点按来源着色：私聊 / 群聊 / 手动。点击节点查看全文。
    </div>

    <div class="toolbar">
      <select v-model="chatFilter" class="sel" @change="onFilter">
        <option value="">全部会话</option>
        <option v-for="c in chats" :key="c" :value="c">{{ c }}</option>
      </select>
      <button class="btn btn-secondary" :disabled="loading" @click="onFilter">刷新</button>
      <span class="count">{{ loading ? '加载中…' : `${nodes.length} 节点 / ${links.length} 边` }}</span>
    </div>

    <div ref="el" class="canvas"></div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 12px; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; }
.toolbar { display: flex; align-items: center; gap: 10px; margin-bottom: 12px; }
.sel {
  height: 32px; padding: 0 10px; border-radius: var(--radius);
  border: 1px solid var(--border); background: var(--surface-2); color: var(--text);
  font-size: var(--font-13); font-family: var(--font-sans);
}
.count { font-size: var(--font-13); color: var(--text-2); }
.canvas { width: 100%; height: 60vh; min-height: 420px; }
</style>
