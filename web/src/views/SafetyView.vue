<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { getBoundary, getCleaning, putBoundary, putCleaning } from '../api'
import { toast } from '../components/toast'
import FormField from '../components/FormField.vue'
import ToggleSwitch from '../components/ToggleSwitch.vue'

const boundary = ref('')
const boundaryOriginal = ref('')
const cleaningText = ref('')
const cleaningOriginal = ref('')
const leakGuard = ref(true)
const savingBoundary = ref(false)
const savingCleaning = ref(false)

const boundaryDirty = computed(() => boundary.value !== boundaryOriginal.value)
const cleaningDirty = computed(() => cleaningText.value !== cleaningOriginal.value)

async function load() {
  try {
    const b = await getBoundary()
    boundary.value = b.content
    boundaryOriginal.value = b.content
    const c = await getCleaning()
    cleaningText.value = c.content
    cleaningOriginal.value = c.content
    try {
      leakGuard.value = JSON.parse(c.content).leak_guard === true
    } catch { /* 解析失败保持 true */ }
  } catch { /* toast 已提示 */ }
}

async function saveBoundary() {
  savingBoundary.value = true
  try {
    await putBoundary(boundary.value)
    boundaryOriginal.value = boundary.value
    toast('已保存')
  } catch { /* toast 已提示 */ } finally {
    savingBoundary.value = false
  }
}

async function saveCleaning() {
  savingCleaning.value = true
  try {
    await putCleaning(cleaningText.value)
    cleaningOriginal.value = cleaningText.value
    try {
      leakGuard.value = JSON.parse(cleaningText.value).leak_guard === true
    } catch { /* 后端已校验 JSON 合法 */ }
    toast('已保存')
  } catch { /* toast 已提示（含 error 字段） */ } finally {
    savingCleaning.value = false
  }
}

async function toggleLeakGuard(v: boolean) {
  let obj: { leak_guard?: unknown; replacements?: unknown }
  try {
    obj = JSON.parse(cleaningText.value)
  } catch {
    obj = {}
  }
  obj.leak_guard = v
  const text = JSON.stringify(obj, null, 2)
  try {
    await putCleaning(text)
    cleaningText.value = text
    cleaningOriginal.value = text
    leakGuard.value = v
    toast('已保存')
  } catch {
    // 失败不回写 textarea（保留用户原文），toast 已提示
  }
}

const MAPPING = [
  { orig: '安全边界声明（R5）', here: '行为边界（本页）', status: '可编辑' },
  { orig: '出站清洗/防泄漏（R2/R3）', here: '出站清洗规则 + 泄漏防护（本页，最小集）', status: '可编辑（完整引擎后续版本）' },
  { orig: '危险命令规则（R11）', here: '结构性等价：发送触发面 = 内置命令与链接自动解析（代码穷举）+ 插件无发送权限；关键词规则与违禁词处置是 owner 在面板配置的显式规则面（全部规则可见、可删除、命中记 chatlog [keyword] / [moderation] 并入违规记录）', status: '已落地（结构性）' },
  { orig: '动作白名单（R15）', here: '结构性等价：同上，插件协议不传递发送凭据', status: '已落地（结构性）' },
]

onMounted(load)
</script>

<template>
  <div>
    <div class="head"><div class="eyebrow">SAFETY</div><h1 class="page-title">安<span class="title-gradient">全</span></h1></div>

    <div class="card reveal" :style="{ '--d': '80ms' }">>
      <div class="card-title">行为边界</div>
      <div class="hint">以下边界无条件注入系统提示词、优先级高于人格。对应原项目硬编码安全边界（R5）的可编辑等价物。</div>
      <FormField label="边界内容">
        <textarea v-model="boundary" class="input boundary-input" />
      </FormField>
      <div class="footer">
        <span />
        <button class="btn btn-primary" :disabled="!boundaryDirty || savingBoundary" @click="saveBoundary">保存</button>
      </div>
    </div>

    <div class="card reveal" :style="{ '--d': '160ms' }">>
      <div class="card-title">出站清洗规则</div>
      <div class="hint">对所有回复文本在发送前执行替换。JSON 格式，保存时校验。</div>
      <FormField label="cleaning.json">
        <textarea v-model="cleaningText" class="input cleaning-input" />
      </FormField>
      <div class="footer">
        <span />
        <button class="btn btn-primary" :disabled="!cleaningDirty || savingCleaning" @click="saveCleaning">保存</button>
      </div>
    </div>

    <div class="card reveal" :style="{ '--d': '240ms' }">>
      <div class="card-title">泄漏防护</div>
      <div class="leak-row">
        <ToggleSwitch :model-value="leakGuard" @update:model-value="toggleLeakGuard" />
        <span class="leak-text">开启后，出站文本中若出现 AppSecret 或 LLM Key 将被替换为 [已脱敏]；泄漏防护独立于清洗规则、始终最先执行。</span>
      </div>
    </div>

    <div class="card">>
      <div class="card-title">红线映射说明</div>
      <table class="table">
        <thead>
          <tr><th class="th">原项目硬编码项</th><th class="th">本项目落地</th><th class="th">状态</th></tr>
        </thead>
        <tbody>
          <tr v-for="m in MAPPING" :key="m.orig">
            <td class="td">{{ m.orig }}</td>
            <td class="td">{{ m.here }}</td>
            <td class="td">{{ m.status }}</td>
          </tr>
        </tbody>
      </table>
      <div class="hint" style="margin-top: 10px">注入顺序：心情 → 会话记忆 → 人物记忆 → 人格卡 → 行为边界。出站顺序：LLM 回复 → 泄漏防护 → 清洗规则 → 拆条 → 发送。本页之外不存在任何隐藏的行为约束；命令面白名单见模块页与 docs/policies.md。</div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; }
.boundary-input { min-height: 240px; height: auto; padding: 10px; resize: vertical; }
.cleaning-input {
  min-height: 200px;
  height: auto;
  padding: 10px;
  resize: vertical;
  font-family: var(--font-mono);
  font-size: var(--font-13);
}
.footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
}
.leak-row { display: flex; align-items: center; gap: 12px; }
.leak-text { font-size: var(--font-13); color: var(--text); }
.table { width: 100%; border-collapse: collapse; }
</style>
