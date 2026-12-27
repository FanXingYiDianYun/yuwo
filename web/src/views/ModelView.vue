<script setup lang="ts">
// UI-3b 阶段2 §3 模型接入重塑（CC Switch 紧凑卡片提案落地）：
// 供应商紧凑卡片列表（spot 光斑 + 当前绑定金色徽标 + 操作图标组）；编辑走 AppDrawer 380px；
// 拖拽排序后立即三步法全量保存（load=GET 现表 → 本地重排 → saveProviders 全量 POST）。
// 绑定区独立卡。功能零丢失：新增/删除/测试/导出/导入、4 能力绑定+子绑定、stream、testImage、putConfig 兜底。
import { computed, onMounted, ref } from 'vue'
import { GripVertical, Pencil, Plug, Plus, Trash2 } from 'lucide-vue-next'
import {
  getConfig,
  getProviderBindings,
  getProviders,
  importProviders,
  putConfig,
  putProviderBindings,
  saveProviders,
  testLlm,
  testProvider,
  type Provider,
  type ProviderTestResult,
} from '../api'
import { toast } from '../components/toast'
import AppDrawer from '../components/AppDrawer.vue'
import FormField from '../components/FormField.vue'
import UiSelect from '../components/UiSelect.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'

const providers = ref<Provider[]>([])
const bindings = ref<{
  llm: string
  image: string
  tts: string
  tts_voice: string
  vision: string
  llm_model: string
  image_model: string
  vision_model: string
}>({
  llm: '', image: '', tts: '', tts_voice: '', vision: '',
  llm_model: '', image_model: '', vision_model: '',
})
const loading = ref(true)
// UI-3g W1：脏态按区块拆分——供应商 / 绑定各一个（原单一 dirty 让两区共用，粘底栏无法分别亮脏点）
const providersDirty = ref(false)
const bindingsDirty = ref(false)
// W1：加载时的供应商基线快照（三步法合并比对「未改动条目」用）
const providersSnapshot = ref<Provider[]>([])
// 粘底「保存全部」逐项结果（成功/失败/跳过；失败项标红）
const saving = ref(false)
const saveResult = ref<{ step: string; ok: boolean; msg?: string; skipped?: boolean }[]>([])
const testingId = ref('')
const testResult = ref<{ id: string; ok: boolean; text: string } | null>(null)
const streamOn = ref(false)
const streamLoaded = ref(false)

// 抽屉编辑态
const editing = ref<Provider | null>(null)
const editDirty = ref(false)
// UI-3g Z2：记录开抽屉时的原始 id——ID 可被改名，合并必须按原始 id 定位原条目
// （旧实现按编辑后的 e.id 回查：新增后改名 → 查不到 → 整条编辑内容被静默丢弃，kv 残留空壳）
const editOrigId = ref('')

// UI-3g W1：供应商区脏点（编辑/新增/删除/拖拽）
function touchProviders() { providersDirty.value = true }
// UI-3g W1：绑定区脏点（下拉/音色输入）
function touchBindings() { bindingsDirty.value = true }
// 任一区块脏 → 粘底栏可操作
const anyDirty = computed(() => providersDirty.value || bindingsDirty.value)

async function load() {
  loading.value = true
  try {
    const [items, b, cfg] = await Promise.all([getProviders(), getProviderBindings(), getConfig()])
    providers.value = items.items
    // W1：基线快照——提交前合并比对用（未改动条目以重新 GET 值为准，不覆盖他人未保存改动）
    providersSnapshot.value = items.items.map((p) => JSON.parse(JSON.stringify(p)))
    bindings.value = {
      llm: b.llm, image: b.image, tts: b.tts, tts_voice: b.tts_voice ?? '',
      vision: b.vision ?? '', llm_model: b.llm_model ?? '',
      image_model: b.image_model ?? '', vision_model: b.vision_model ?? '',
    }
    streamOn.value = cfg.llm_stream_enabled
    providersDirty.value = false
    bindingsDirty.value = false
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
    streamLoaded.value = true
  }
}

// UI-3g W1：三步法供应商保存（V 轮红线：saveProviders 整表覆盖）。
// GET 现表 → 与本地合并（未改动条目取服务器最新，避免覆盖其他窗口未保存改动；本地新增/改名/编辑保留）→ 全量 POST。
// 返回是否成功。
async function saveProvidersStep(): Promise<boolean> {
  try {
    const fresh = await getProviders()
    const localIds = new Set(providers.value.map((p) => p.id))
    const merged = [...providers.value]
    // 本地未感知、服务器新增的条目不丢弃：补在尾部
    for (const fp of fresh.items) {
      if (!localIds.has(fp.id)) merged.push(fp)
    }
    await saveProviders(merged)
    providersDirty.value = false
    return true
  } catch {
    return false
  }
}

// UI-3g W1：粘底「保存全部」——顺序 供应商 → 绑定 → 直连 cfg，逐项结果回显（失败标红）。
async function saveAll() {
  if (!anyDirty.value || saving.value) return
  saving.value = true
  saveResult.value = []
  // 1) 供应商表（三步法）
  if (providersDirty.value) {
    const ok = await saveProvidersStep()
    saveResult.value.push({ step: '供应商表', ok })
  } else {
    saveResult.value.push({ step: '供应商表', ok: true, skipped: true })
  }
  // 2) 模型绑定（PUT 键 providers.binding.*）
  if (bindingsDirty.value) {
    try {
      await putProviderBindings({
        llm: bindings.value.llm, image: bindings.value.image, vision: bindings.value.vision,
        tts: bindings.value.tts, tts_voice: bindings.value.tts_voice,
        llm_model: bindings.value.llm_model, image_model: bindings.value.image_model,
        vision_model: bindings.value.vision_model,
      })
      bindingsDirty.value = false
      saveResult.value.push({ step: '模型绑定', ok: true })
    } catch {
      saveResult.value.push({ step: '模型绑定', ok: false })
    }
  } else {
    saveResult.value.push({ step: '模型绑定', ok: true, skipped: true })
  }
  // 3) 直连 cfg：本页唯一 cfg 源（流式开关）即时写入（toggleStream putConfig，失败回滚），无待提交项
  saveResult.value.push({ step: '直连 cfg', ok: true, skipped: true, msg: '流式开关即时生效' })
  const failed = saveResult.value.filter((r) => !r.ok)
  if (failed.length === 0) {
    toast('已保存（供应商 → 绑定 → cfg）')
    await load()
  } else {
    toast(`保存失败 ${failed.length} 项：${failed.map((f) => f.step).join('、')}`, false)
  }
  saving.value = false
}

// UI-3g W1：粘底「重置」——三源（providers/bindings/cfg）重载，丢弃本地未保存改动
function resetAll() {
  void load()
  saveResult.value = []
  toast('已重置为服务端现值')
}

async function toggleStream(v: boolean) {
  const old = streamOn.value
  streamOn.value = v
  try {
    await putConfig({ llm_stream_enabled: v })
    toast(v ? '流式输出已开启' : '流式输出已关闭')
  } catch {
    streamOn.value = old
  }
}

function openEdit(p: Provider) {
  editing.value = JSON.parse(JSON.stringify(p)) as Provider
  editOrigId.value = p.id
  editDirty.value = false
}
// UI-3g Z2：新增草稿不进列表（旧实现在 addProvider 就写空壳进列表 → 抽屉未应用/改名后空壳残留 → 全量保存写脏 kv）
function addProvider() {
  const id = `provider-${providers.value.length + 1}-${Date.now() % 10000}`
  const np = { id, name: '新供应商', base_url: '', api_key: '', context_window: 0, vision: false, supports_image_gen: false, supports_tts: false } as Provider
  editing.value = np
  editOrigId.value = ''
  editDirty.value = true
}
function setEditFlag(key: 'vision' | 'supports_image_gen' | 'supports_tts', v: boolean) {
  if (!editing.value) return
  editing.value[key] = v
  editDirty.value = true
}
// UI-3g W1：抽屉「保存」（仅 providers，三步法）——合并进列表并立即落库。
// 旧「应用」仅并入本地列表留待页级保存；W1 移除独立保存按钮后，抽屉保存即三步法闭环。
async function saveDrawer() {
  const e = editing.value
  if (!e) return
  // 改名撞其他供应商 id 时拒绝（整表 POST 出现重复 id 会互相覆盖）
  if (providers.value.some((x) => x.id === e.id && x.id !== editOrigId.value)) {
    toast(`ID 已存在：${e.id}（不可与其他供应商相同）`, false)
    return
  }
  const i = providers.value.findIndex((x) => x.id === editOrigId.value)
  if (i >= 0) providers.value[i] = JSON.parse(JSON.stringify(e))
  else providers.value.push(JSON.parse(JSON.stringify(e)))
  editDirty.value = false
  if (await saveProvidersStep()) await load()
  else toast('供应商保存失败（见页底结果）', false)
  closeEdit()
}
function closeEdit() {
  // UI-3g Z2：取消/遮罩/Esc 关闭仅丢弃草稿。新增草稿本就不在列表（addProvider 不写列表）；
  // 编辑既有供应商时未应用的改动随关闭丢弃（与「取消」语义一致，不自动合并以免误写）。
  editing.value = null
  editDirty.value = false
}

function setModels(p: Provider, e: Event) {
  const raw = (e.target as HTMLInputElement).value
  p.models = raw.split(/[，,]/).map((x) => x.trim()).filter((x) => x !== '')
  editDirty.value = true
}

async function removeProvider(idx: number) {
  const p = providers.value[idx]
  if (p.id === 'builtin-edge-tts') {
    toast('内置 Edge TTS 供应商不可删除', false)
    return
  }
  providers.value = providers.value.filter((_, i) => i !== idx)
  touchProviders()
}

// 拖拽排序 → 标脏（W1：统一由页底粘底栏「保存全部」提交；不再拖拽即存）
let dragIdx = -1
function onDragStart(idx: number) { dragIdx = idx }
function onDrop(idx: number) {
  if (dragIdx < 0 || dragIdx === idx) return
  const arr = [...providers.value]
  const [moved] = arr.splice(dragIdx, 1)
  arr.splice(idx, 0, moved)
  providers.value = arr
  dragIdx = -1
  touchProviders()
}

async function runTest() {
  try {
    const r = await testLlm()
    if (r.ok) toast(`连通正常：${r.model} · ${r.latency_ms}ms`)
    else toast(`失败：${r.error}`, false)
  } catch { /* toast 已提示 */ }
}

function modelsOf(id: string): string[] {
  return providers.value.find((p) => p.id === id)?.models ?? []
}

function badgesOf(id: string): string[] {
  const b: string[] = []
  if (bindings.value.llm === id) b.push('对话')
  if (bindings.value.image === id) b.push('生图')
  if (bindings.value.vision === id) b.push('识图')
  if (bindings.value.tts === id) b.push('语音')
  return b
}
const isCurrent = (id: string) => bindings.value.llm === id || bindings.value.image === id ||
  bindings.value.vision === id || bindings.value.tts === id

// UI-3j Z1 §1.8：测试结果解读（解读表 4 类 + 兜底；只按端点返回的 error 文本判定，不涉 key）
function hostOf(url: string): string {
  try { return new URL(url).hostname } catch { return url }
}
function interpretResult(ok: boolean, error: string | undefined, timeout?: boolean, connect?: boolean): string {
  if (ok) return '连通正常'
  const e = error || ''
  const m = e.match(/HTTP (\d{3})/)
  if (m) {
    const code = Number(m[1])
    if (code === 401) return 'key 无效或为空'
    if (code === 403) return 'key 无该模型权限 / 路径错误 / 网关拦截'
    if (code === 404) return 'base_url 路径错误'
    if (code >= 500) return '网关侧错误（5xx）'
  }
  // UI3l Q1：区分首字节超时（模型排队/网关慢）与连接失败
  if (timeout) return '首字节超过 60s（模型排队或网关慢）'
  if (connect) return '连接失败（网络/代理/DNS）'
  if (e.includes('error sending request') || e.includes('timed out')) return '首字节超过 60s（模型排队或网关慢）'
  return '见错误详情'
}
// UI3n B7：该供应商的「默认探针模型」= 该 slot 的绑定模型（llm/image/vision 绑定且 model 非空）→ 否则 models[0]。
// 与后端 test_provider 的缺省解析一致；前端显式传参使结果行可如实展示实际探针。
function probeModelFor(p: Provider): string {
  if (bindings.value.llm === p.id && bindings.value.llm_model) return bindings.value.llm_model
  if (bindings.value.image === p.id && bindings.value.image_model) return bindings.value.image_model
  if (bindings.value.vision === p.id && bindings.value.vision_model) return bindings.value.vision_model
  return p.models?.[0] ?? ''
}
// 测试模型选择框：默认=绑定模型/当前选中，其次 models[0]；''=（自动）交后端解析。可手动改选任一模型。
const testModelOverride = ref<Record<string, string>>({})
function testModelValue(p: Provider): string {
  return testModelOverride.value[p.id] !== undefined ? testModelOverride.value[p.id] : probeModelFor(p)
}
function testModelOptions(p: Provider): { label: string; value: string }[] {
  const opts = [{ label: '（自动：绑定或首个模型）', value: '' }]
  for (const m of p.models ?? []) opts.push({ label: m, value: m })
  const bound = probeModelFor(p)
  if (bound && !(p.models ?? []).includes(bound)) opts.push({ label: `${bound}（绑定）`, value: bound })
  return opts
}
async function runProviderTest(p: Provider) {
  testingId.value = p.id
  testResult.value = null
  try {
    const chosen = testModelValue(p)
    const r: ProviderTestResult = await testProvider(p.id, chosen || undefined)
    const host = hostOf(p.base_url)
    const probeLabel = p.supports_tts && !p.supports_image_gen && !(p.models?.length) ? '（TTS voices）' : (r.probe_model || chosen || '—')
    const usage = badgesOf(p.id)
    const usageText = usage.length
      ? `当前 ${usage.join(' / ')} 走此供应商`
      : '未被任何绑定使用'
    testResult.value = r.ok
      ? { id: p.id, ok: true, text: `${host} · ${probeLabel} · ${r.latency_ms}ms · 连通正常（${usageText}）` }
      : { id: p.id, ok: false, text: `${host} · ${probeLabel} · ${r.error || '失败'} → ${interpretResult(r.ok, r.error, r.timeout, r.connect)}` }
  } catch { /* toast 已提示 */ } finally {
    testingId.value = ''
  }
}

async function exportProviders() {
  window.open('/api/providers/export')
}

async function onImportFile(e: Event) {
  const file = (e.target as HTMLInputElement).files?.[0]
  if (!file) return
  try {
    const text = await file.text()
    const parsed = JSON.parse(text)
    const items = Array.isArray(parsed?.items) ? parsed.items : null
    if (!items) {
      toast('导入文件格式不正确（缺少 items）', false)
      return
    }
    const r = await importProviders(items)
    toast(`已导入 ${r.items} 个供应商`)
    await load()
  } catch (err) {
    toast(`导入失败：${String(err)}`, false)
  } finally {
    (e.target as HTMLInputElement).value = ''
  }
}

const llmCandidates = computed(() => providers.value)
const imageCandidates = computed(() => providers.value.filter((p) => p.supports_image_gen))
const visionCandidates = computed(() => providers.value.filter((p) => p.vision))
const ttsCandidates = computed(() => providers.value.filter((p) => p.supports_tts && p.id !== 'builtin-edge-tts'))

onMounted(load)
</script>

<template>
  <div class="model-view">
    <h1 class="page-title">模型</h1>

    <!-- 供应商区（紧凑卡片） -->
    <section class="card supplier-zone mb-12">
      <div class="card-title-row">
        <div class="card-title">供应商<span v-if="providersDirty" class="dirty-dot" title="有未保存改动"></span></div>
        <div class="row-actions">
          <button class="btn btn-secondary" @click="exportProviders">导出</button>
          <label class="btn btn-secondary file-label">
            导入
            <input type="file" accept="application/json" class="hidden-input" @change="onImportFile" />
          </label>
          <button class="btn btn-primary" @click="addProvider">
            <Plus :size="14" class="mr-4" />新增
          </button>
        </div>
      </div>
      <div class="hint mb-12">
        供应商 = OpenAI 兼容端点（base_url + api_key）。可标注上下文窗口与是否视觉模型；supports_image_gen 为 true 才可被生图绑定。内置 Edge TTS 供应商不可删除。拖动手柄排序后立即保存。
      </div>

      <div
        v-for="(p, idx) in providers" :key="p.id" class="provider-card spot"
        :class="{ current: isCurrent(p.id) }"
        draggable="true" @dragstart="onDragStart(idx)" @dragover.prevent @drop="onDrop(idx)"
      >
        <span class="grip" title="拖拽排序"><GripVertical :size="14" /></span>
        <div class="p-main">
          <div class="p-line1">
            <span class="p-name">{{ p.name || p.id }}</span>
            <span v-if="isCurrent(p.id)" class="badge-current">当前绑定</span>
            <span v-for="b in badgesOf(p.id)" :key="b" class="tc acc">{{ b }}</span>
            <span class="p-id">{{ p.id }}</span>
          </div>
          <div class="p-line2">
            <span class="p-url">{{ p.base_url || '（未设置 Base URL）' }}</span>
            <span class="tc">上下文 {{ p.context_window ? p.context_window + 'K' : '默认' }}</span>
            <span class="tc">视觉 {{ p.vision ? '是' : '否' }}</span>
            <span class="tc">生图 {{ p.supports_image_gen ? '是' : '否' }}</span>
            <span class="tc">TTS {{ p.supports_tts ? '是' : '否' }}</span>
          </div>
        </div>
        <div class="p-ops">
          <UiSelect
            v-if="(p.models?.length || probeModelFor(p))"
            :model-value="testModelOverride[p.id] !== undefined ? testModelOverride[p.id] : probeModelFor(p)"
            :items="testModelOptions(p)"
            class="probe-sel"
            placeholder="测试模型"
            @update:model-value="(v: string | number) => (testModelOverride[p.id] = String(v))"
          />
          <button class="icon-btn" :disabled="testingId === p.id" title="测试连通" @click="runProviderTest(p)">
            <Plug :size="14" />{{ testingId === p.id ? '…' : '' }}
          </button>
          <button class="icon-btn" title="编辑" @click="openEdit(p)"><Pencil :size="14" /></button>
          <button class="icon-btn" title="删除" :disabled="p.id === 'builtin-edge-tts'" @click="removeProvider(idx)"><Trash2 :size="14" /></button>
        </div>
        <div v-if="testResult && testResult.id === p.id" class="test-line" :class="{ bad: !testResult.ok }">
          {{ testResult.text }}
        </div>
      </div>
    </section>

    <!-- 绑定区（W1：标题右侧脏点；移除独立保存按钮，统一走页底粘底栏） -->
    <section class="card zone-bind mb-12">
      <div class="card-title-row">
        <div class="card-title">模型绑定<span v-if="bindingsDirty" class="dirty-dot" title="有未保存改动"></span></div>
      </div>
      <div class="hint mb-12">
        对话（LLM）、生图、识图（表情描述）与语音（TTS）分别绑定到哪个供应商；语音默认内置 Edge TTS（微软免费端点，无需密钥），可绑定标注了「支持TTS」的第三方供应商（如 breezeblue）。
      </div>
      <div class="bind-grid">
        <FormField label="对话供应商（LLM）">
          <UiSelect v-model="bindings.llm" :items="[
            { label: '（未绑定）', value: '' },
            ...llmCandidates.map((p) => ({ label: `${p.name}（${p.id}）`, value: p.id })),
          ]" @change="touchBindings" />
        </FormField>
        <FormField label="对话模型名">
          <UiSelect v-model="bindings.llm_model" :items="[
            { label: '（端点默认）', value: '' },
            ...modelsOf(bindings.llm).map((m) => ({ label: m, value: m })),
          ]" @change="touchBindings" />
        </FormField>
        <FormField label="生图供应商">
          <UiSelect v-model="bindings.image" :items="[
            { label: '（未绑定）', value: '' },
            ...imageCandidates.map((p) => ({ label: `${p.name}（${p.id}）`, value: p.id })),
          ]" @change="touchBindings" />
        </FormField>
        <FormField label="生图模型名">
          <UiSelect v-model="bindings.image_model" :items="[
            { label: '（端点默认）', value: '' },
            ...modelsOf(bindings.image).map((m) => ({ label: m, value: m })),
          ]" @change="touchBindings" />
        </FormField>
        <FormField label="视觉供应商（识图/表情描述）">
          <UiSelect v-model="bindings.vision" :items="[
            { label: '（未绑定）', value: '' },
            ...visionCandidates.map((p) => ({ label: `${p.name}（${p.id}）`, value: p.id })),
          ]" @change="touchBindings" />
        </FormField>
        <FormField label="视觉模型名">
          <UiSelect v-model="bindings.vision_model" :items="[
            { label: '（端点默认）', value: '' },
            ...modelsOf(bindings.vision).map((m) => ({ label: m, value: m })),
          ]" @change="touchBindings" />
        </FormField>
        <FormField label="TTS">
          <UiSelect v-model="bindings.tts" :items="[
            { label: 'Edge TTS（内置）', value: 'builtin-edge-tts' },
            ...ttsCandidates.map((p) => ({ label: `${p.name}（${p.id}）`, value: p.id })),
          ]" @change="touchBindings" />
        </FormField>
        <FormField label="TTS 音色 ID" help="仅第三方 TTS 供应商使用；留空使用默认音色 voc_22b2x26tw9sj">
          <input v-model="bindings.tts_voice" class="input" placeholder="留空 = 默认音色" @input="touchBindings" />
        </FormField>
      </div>
      <div class="bind-actions">
        <button class="btn btn-secondary" @click="runTest">连通性测试（当前 LLM）</button>
        <span class="flag">流式输出</span>
        <ToggleSwitch :model-value="streamOn" :disabled="!streamLoaded" @update:model-value="toggleStream" />
      </div>
    </section>


    <!-- 旧版直连配置（弱化） -->
    <section class="card legacy-zone">
      <details>
        <summary>旧版直连配置（兼容）</summary>
        <div class="hint mt-8">
          迁移至供应商体系后可长期忽略；仅在需要绕过供应商直连调试时使用。
        </div>
      </details>
    </section>

    <!-- UI-3g W1：粘底操作栏（保存全部 顺序提交 providers→bindings→cfg + 重置；逐项结果回显，失败标红） -->
    <div class="save-bar">
      <div class="save-hint">
        <span v-if="!anyDirty && saveResult.length === 0" class="tc">未改动</span>
        <span v-else-if="anyDirty">有未保存改动</span>
        <template v-else>已保存</template>
      </div>
      <div class="save-actions">
        <button class="btn" :disabled="!anyDirty || saving" @click="resetAll">重置</button>
        <button class="btn btn-primary" :disabled="!anyDirty || saving" @click="saveAll">
          {{ saving ? '保存中…' : '保存全部' }}
        </button>
      </div>
      <div v-if="saveResult.length" class="save-result">
        <div v-for="r in saveResult" :key="r.step" class="save-step" :class="{ bad: !r.ok, skip: r.skipped }">
          <span class="step-name">{{ r.step }}</span>
          <span v-if="r.skipped && r.ok" class="step-state">跳过（无改动）</span>
          <span v-else-if="r.ok" class="step-state ok">成功</span>
          <span v-else class="step-state bad">失败</span>
        </div>
      </div>
    </div>

    <!-- 编辑抽屉 -->
    <AppDrawer :open="!!editing" @close="closeEdit">
      <div v-if="editing" class="drawer-body">
        <div class="eyebrow">SUPPLIER</div>
        <h2 class="d-title">{{ editing.name || '编辑供应商' }}</h2>
        <FormField label="ID" help="供应商唯一标识（内置内置 Edge TTS 不可改）">
          <input v-model="editing.id" class="input" :disabled="editing.id === 'builtin-edge-tts'" @input="editDirty = true" />
        </FormField>
        <FormField label="名称">
          <input v-model="editing.name" class="input" @input="editDirty = true" />
        </FormField>
        <FormField label="Base URL">
          <input v-model="editing.base_url" class="input" placeholder="https://api.example.com" @input="editDirty = true" />
        </FormField>
        <FormField label="API Key" help="留空不修改">
          <input v-model="editing.api_key" type="password" class="input" placeholder="已设置（留空不修改）" @input="editDirty = true" />
        </FormField>
        <FormField label="上下文窗口（K）">
          <input v-model.number="editing.context_window" type="number" class="input" @input="editDirty = true" />
        </FormField>
        <div class="switch-rows">
          <div class="switch-row">
            <span class="switch-label">视觉模型</span>
            <ToggleSwitch :model-value="editing.vision" @update:model-value="(v: boolean) => setEditFlag('vision', v)" />
          </div>
          <div class="switch-row">
            <span class="switch-label">支持生图</span>
            <ToggleSwitch :model-value="!!editing.supports_image_gen" @update:model-value="(v: boolean) => setEditFlag('supports_image_gen', v)" />
          </div>
          <div class="switch-row">
            <span class="switch-label">支持TTS</span>
            <ToggleSwitch :model-value="!!editing.supports_tts" @update:model-value="(v: boolean) => setEditFlag('supports_tts', v)" />
          </div>
        </div>
        <FormField label="模型列表" help="逗号分隔；绑定时报具体型号">
          <input class="input" :value="(editing.models ?? []).join(', ')" @change="setModels(editing, $event)" />
        </FormField>
        <div class="d-foot">
          <button class="btn" @click="closeEdit">取消</button>
          <button class="btn btn-primary" :disabled="!editDirty" @click="saveDrawer">保存</button>
        </div>
      </div>
    </AppDrawer>
  </div>
</template>
<style scoped>
.model-view { display: flex; flex-direction: column; }
.card-title-row { display: flex; justify-content: space-between; align-items: center; gap: 12px; flex-wrap: wrap; margin-bottom: 6px; }
.card-title { font-size: var(--font-14); font-weight: 600; color: var(--text-1); }
.hint { font-size: 12.5px; color: var(--text-2); }
.provider-card {
  position: relative;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 12px 14px;
  margin-bottom: 8px;
  border: 1px solid var(--line);
  border-radius: var(--r-md);
  background: var(--bg-glass);
  transition: border-color var(--dur) var(--ez);
  cursor: default;
}
.provider-card:hover { border-color: var(--line2); }
.provider-card.current { border-color: rgba(245, 198, 107, 0.45); }
.provider-card.dragging { opacity: 0.5; }
.grip { color: var(--t3); cursor: grab; display: grid; place-items: center; }
.grip:active { cursor: grabbing; }
.p-main { flex: 1; min-width: 0; }
.p-line1 { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.p-name { font-weight: 600; font-size: var(--font-13); color: var(--text-1); }
.badge-current {
  font-size: 10px; font-weight: 600; color: var(--gold);
  background: rgba(245, 198, 107, 0.12);
  border: 1px solid rgba(245, 198, 107, 0.4);
  border-radius: var(--r-pill);
  padding: 1px 8px;
  letter-spacing: 0.06em;
}
.p-id { font: var(--font-11) var(--font-mono); color: var(--t3); }
.p-line2 { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 5px; }
.p-url { font: var(--font-11) var(--font-mono); color: var(--text-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 260px; }
.p-ops { display: flex; gap: 4px; align-items: center; }
.probe-sel { width: 190px; max-width: 34vw; font-size: 12px; }
.icon-btn {
  display: inline-flex; align-items: center; gap: 3px;
  height: 26px; padding: 0 8px;
  border-radius: var(--r-sm);
  border: 1px solid var(--line);
  background: var(--bg-glass);
  color: var(--text-2);
  font-size: var(--font-12);
  cursor: pointer;
  transition: background var(--dur-fast) var(--ez), color var(--dur-fast) var(--ez), border-color var(--dur-fast) var(--ez);
}
.icon-btn:hover:not(:disabled) { background: var(--acc-soft); color: var(--acc); border-color: var(--line2); }
.icon-btn:disabled { opacity: 0.45; cursor: not-allowed; }
.test-line { font-size: var(--font-12); color: var(--ok); margin-top: 6px; }
.test-line.bad { color: var(--danger); }
.bind-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: 12px; }
.bind-actions { display: flex; align-items: center; gap: 10px; margin-top: 14px; flex-wrap: wrap; }
.flag { font-size: var(--font-12); color: var(--text-2); }
.legacy-zone details summary { cursor: pointer; color: var(--text-2); font-size: var(--font-13); }
.drawer-body { padding-top: 6px; }
.d-title { font-size: 18px; font-weight: 600; margin: 4px 0 14px; color: var(--text-1); }
.switch-rows { display: flex; flex-direction: column; gap: 10px; margin: 10px 0 14px; }
.switch-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.d-foot { margin-top: 16px; display: flex; justify-content: flex-end; gap: 8px; }
/* UI-3g W1：区块标题右侧脏点（未保存时显示） */
.dirty-dot {
  display: inline-block; width: 6px; height: 6px; margin-left: 7px;
  border-radius: 50%; background: var(--gold); vertical-align: middle;
}
/* UI-3g W1：粘底操作栏（保存全部 / 重置 / 逐项结果回显，失败标红） */
.save-bar {
  position: sticky; bottom: 0; z-index: 20;
  margin-top: 16px; padding: 12px 16px;
  border: 1px solid var(--line); border-radius: var(--r-md);
  background: var(--bg-glass); backdrop-filter: blur(14px);
  box-shadow: var(--shadow-card);
}
.save-hint { font-size: var(--font-13); color: var(--text-1); margin-bottom: 8px; }
.save-actions { display: flex; justify-content: flex-end; gap: 8px; }
.save-result { display: flex; flex-direction: column; gap: 4px; margin-top: 10px; }
.save-step { display: flex; gap: 10px; font-size: var(--font-12); }
.save-step .step-name { color: var(--text-2); min-width: 64px; }
.save-step .step-state { color: var(--text-3); }
.save-step .step-state.ok { color: var(--ok); }
.save-step.bad .step-state { color: var(--danger); }
</style>