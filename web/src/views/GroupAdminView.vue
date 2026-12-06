<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { MessageSquare, Shield } from 'lucide-vue-next'
import {
  addKeyword,
  deleteKeyword,
  getConfig,
  getKeywords,
  getViolations,
  putConfig,
  setKeywordEnabled,
  type KeywordRule,
  type ViolationEntry,
} from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import FormField from '../components/FormField.vue'
import EmptyState from '../components/EmptyState.vue'
import UiSelect from '../components/UiSelect.vue'
import UiTime from '../components/UiTime.vue'

// 卡1 群管开关与处罚
const loaded = ref(false)
const adminEnabled = ref(true)
const punishMode = ref('remind')
const muteDuration = ref(600)
const muteCooldown = ref(300)
const saved = ref({ punishMode: 'remind', muteDuration: 600, muteCooldown: 300 })

// 卡2 违禁词
const forbiddenText = ref('')
const savedForbidden = ref('')

// 安静时段（对外静默）
const quietEnabled = ref(false)
const quietStart = ref('23:00')
const quietEnd = ref('06:00')
const savedQuiet = ref({ enabled: false, start: '23:00', end: '06:00' })
const quietDirty = computed(
  () =>
    quietEnabled.value !== savedQuiet.value.enabled ||
    quietStart.value !== savedQuiet.value.start ||
    quietEnd.value !== savedQuiet.value.end,
)

// 卡3 关键词规则
const rules = ref<KeywordRule[]>([])
const rulesTotal = ref(0)
const rulesOffset = ref(0)
const rulesLoading = ref(true)
const newPattern = ref('')
const newReply = ref('')
const newValid = computed(() => newPattern.value.trim().length > 0 && newReply.value.trim().length > 0)

// 卡4 违规记录
const violations = ref<ViolationEntry[]>([])
const violationsTotal = ref(0)
const violationsOffset = ref(0)
const violationsLoading = ref(true)

const dirty = computed(
  () =>
    !loaded.value ||
    punishMode.value !== saved.value.punishMode ||
    muteDuration.value !== saved.value.muteDuration ||
    muteCooldown.value !== saved.value.muteCooldown ||
    forbiddenText.value !== savedForbidden.value,
)

function actionLabel(a: string): string {
  if (a === 'mute') return '已禁言'
  if (a === 'mute_failed') return '禁言失败'
  return '提醒'
}

function fmtTime(ts: number): string {
  if (!ts) return '--'
  const d = new Date(ts * 1000)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

async function load() {
  try {
    const cfg = await getConfig()
    adminEnabled.value = cfg.group_admin_enabled
    punishMode.value = cfg.group_punish_mode
    muteDuration.value = cfg.mute_duration_secs
    muteCooldown.value = cfg.mute_cooldown_secs
    forbiddenText.value = cfg.forbidden_words
    saved.value = {
      punishMode: cfg.group_punish_mode,
      muteDuration: cfg.mute_duration_secs,
      muteCooldown: cfg.mute_cooldown_secs,
    }
    savedForbidden.value = cfg.forbidden_words
    quietEnabled.value = cfg.quiet_enabled
    quietStart.value = cfg.quiet_start
    quietEnd.value = cfg.quiet_end
    savedQuiet.value = { enabled: cfg.quiet_enabled, start: cfg.quiet_start, end: cfg.quiet_end }
    loaded.value = true
  } catch { /* toast 已提示 */ }
  await loadRules(true)
  await loadViolations(true)
}

async function toggleEnabled(v: boolean) {
  const old = adminEnabled.value
  adminEnabled.value = v
  try {
    await putConfig({ group_admin_enabled: v })
    toast('已保存')
  } catch {
    adminEnabled.value = old
  }
}

async function saveSettings() {
  try {
    await putConfig({
      group_punish_mode: punishMode.value,
      mute_duration_secs: muteDuration.value,
      mute_cooldown_secs: muteCooldown.value,
    })
    saved.value = {
      punishMode: punishMode.value,
      muteDuration: muteDuration.value,
      muteCooldown: muteCooldown.value,
    }
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function saveForbidden() {
  try {
    await putConfig({ forbidden_words: forbiddenText.value })
    savedForbidden.value = forbiddenText.value
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function saveQuiet() {
  try {
    await putConfig({
      quiet_enabled: quietEnabled.value,
      quiet_start: quietStart.value,
      quiet_end: quietEnd.value,
    })
    savedQuiet.value = { enabled: quietEnabled.value, start: quietStart.value, end: quietEnd.value }
    toast('已保存')
  } catch { /* toast 已提示 */ }
}

async function toggleQuiet(v: boolean) {
  const old = quietEnabled.value
  quietEnabled.value = v
  try {
    await putConfig({ quiet_enabled: v })
    savedQuiet.value.enabled = v
    toast('已保存')
  } catch {
    quietEnabled.value = old
  }
}

async function loadRules(reset = false) {
  rulesLoading.value = true
  try {
    const r = await getKeywords(50, reset ? 0 : rulesOffset.value)
    rulesTotal.value = r.total
    rules.value = reset ? r.items : [...rules.value, ...r.items]
    rulesOffset.value = reset ? r.items.length : rulesOffset.value + r.items.length
  } catch { /* toast 已提示 */ } finally {
    rulesLoading.value = false
  }
}

async function addRule() {
  try {
    const r = await addKeyword(newPattern.value.trim(), newReply.value.trim())
    if (r.ok) {
      toast('已添加')
      newPattern.value = ''
      newReply.value = ''
      await loadRules(true)
    } else {
      toast(r.error || '添加失败', false)
    }
  } catch { /* toast 已提示 */ }
}

async function toggleRule(rule: KeywordRule, v: boolean) {
  try {
    await setKeywordEnabled(rule.id, v)
    rule.enabled = v
  } catch { /* toast 已提示 */ }
}

async function removeRule(rule: KeywordRule) {
  try {
    await deleteKeyword(rule.id)
    rules.value = rules.value.filter((x) => x.id !== rule.id)
    rulesTotal.value = Math.max(0, rulesTotal.value - 1)
    toast('已删除')
  } catch { /* toast 已提示 */ }
}

async function loadViolations(reset = false) {
  violationsLoading.value = true
  try {
    const r = await getViolations(50, reset ? 0 : violationsOffset.value)
    violationsTotal.value = r.total
    violations.value = reset ? r.items : [...violations.value, ...r.items]
    violationsOffset.value = reset ? r.items.length : violationsOffset.value + r.items.length
  } catch { /* toast 已提示 */ } finally {
    violationsLoading.value = false
  }
}

onMounted(load)
</script>

<template>
  <div>
    <div class="head"><div class="eyebrow">GROUP · ADMIN</div><h1 class="page-title">群<span class="title-gradient">管</span></h1></div>

    <div class="card reveal" :style="{ '--d': '80ms' }">  style="margin-bottom: 12px">
      <div class="card-title-row">
        <div class="card-title">群管开关与处罚</div>
        <span class="switch-wrap">
          <span class="switch-label">群管开关</span>
          <ToggleSwitch v-if="loaded" :model-value="adminEnabled" @update:model-value="toggleEnabled" />
        </span>
      </div>
      <div class="hint" style="margin-bottom: 12px">
        违禁词命中时：主人永不受处罚；违规者按所选方式处理并记入违规记录；禁言失败自动降级为文字提醒。命中后本次不再触发 AI 回复。
      </div>
      <FormField label="处罚方式">
        <UiSelect v-model="punishMode" :items="[
          { label: '仅提醒', value: 'remind' },
          { label: '禁言', value: 'mute' },
        ]" />
      </FormField>
      <FormField label="禁言时长（秒）" help="上限 30 天（2592000 秒）；需机器人拥有群管理员身份，官方仅允许禁言普通成员">
        <input v-model.number="muteDuration" type="number" class="input" min="1" max="2592000" />
      </FormField>
      <FormField label="禁言冷却（秒）" help="同一成员两次禁言的最小间隔">
        <input v-model.number="muteCooldown" type="number" class="input" min="0" max="86400" />
      </FormField>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!dirty" @click="saveSettings">保存</button>
      </div>
    </div>

    <div class="card reveal" :style="{ '--d': '160ms' }">  style="margin-bottom: 12px">
      <div class="card-title-row">
        <div class="card-title">安静时段</div>
        <span class="switch-wrap">
          <span class="switch-label">对外静默</span>
          <ToggleSwitch v-if="loaded" :model-value="quietEnabled" @update:model-value="toggleQuiet" />
        </span>
      </div>
      <div class="hint" style="margin-bottom: 12px">
        开启后，所选时间段内群里仅主人能唤醒机器人：非主人消息不回复、不收集、不触发关键词与违禁词处置。结束时间小于开始时间时自动按跨天处理（如 23:00 至 06:00）。
      </div>
      <div class="quiet-row">
        <FormField label="开始时间">
          <UiTime v-model="quietStart" />
        </FormField>
        <FormField label="结束时间">
          <UiTime v-model="quietEnd" />
        </FormField>
      </div>
      <div class="actions">
        <button class="btn btn-primary" :disabled="!quietDirty" @click="saveQuiet">保存时段</button>
      </div>
    </div>

    <div class="card reveal" :style="{ '--d': '240ms' }">  style="margin-bottom: 12px">
      <div class="card-title">违禁词</div>
      <FormField label="违禁词列表" help="命中任一即触发处置；保存后立即生效">
        <textarea v-model="forbiddenText" class="input forbidden-input" placeholder="词1, 词2, …" />
      </FormField>
      <div class="actions">
        <button class="btn btn-primary" :disabled="forbiddenText === savedForbidden" @click="saveForbidden">保存</button>
      </div>
    </div>

    <div class="card">  style="margin-bottom: 12px">
      <div class="card-title">关键词规则</div>
      <div class="add-row">
        <input v-model="newPattern" class="input" placeholder="关键词" />
        <input v-model="newReply" class="input" placeholder="回复内容" />
        <button class="btn btn-primary" :disabled="!newValid" @click="addRule">添加</button>
      </div>

      <table v-if="rules.length" class="table">
        <thead>
          <tr><th class="th">关键词</th><th class="th">回复</th><th class="th">启用</th><th class="th"></th></tr>
        </thead>
        <tbody>
          <tr v-for="r in rules" :key="r.id">
            <td class="td">{{ r.pattern }}</td>
            <td class="td">{{ r.reply }}</td>
            <td class="td">
              <ToggleSwitch :model-value="r.enabled" @update:model-value="(v: boolean) => toggleRule(r, v)" />
            </td>
            <td class="td">
              <button class="btn btn-danger-outline small" @click="removeRule(r)">删除</button>
            </td>
          </tr>
        </tbody>
      </table>

      <EmptyState
        v-else-if="!rulesLoading"
        :icon="MessageSquare"
        title="还没有关键词规则"
        description="添加后，消息包含关键词时将自动回复设定内容"
      />

      <div v-if="rules.length < rulesTotal" style="margin-top: 12px; text-align: center">
        <button class="btn btn-secondary" :disabled="rulesLoading" @click="loadRules()">加载更多</button>
      </div>
    </div>

    <div class="card">
      <div class="card-title">违规记录</div>

      <table v-if="violations.length" class="table">
        <thead>
          <tr><th class="th">时间</th><th class="th">会话</th><th class="th">成员</th><th class="th">命中词</th><th class="th">处理</th></tr>
        </thead>
        <tbody>
          <tr v-for="v in violations" :key="v.id">
            <td class="td">{{ fmtTime(v.acted_at) }}</td>
            <td class="td mono">{{ v.chat_id }}</td>
            <td class="td mono">{{ v.sender }}</td>
            <td class="td">{{ v.matched }}</td>
            <td class="td" :class="{ 'action-bad': v.action !== 'remind' }">{{ actionLabel(v.action) }}</td>
          </tr>
        </tbody>
      </table>

      <EmptyState
        v-else-if="!violationsLoading"
        :icon="Shield"
        title="没有违规记录"
        description="违禁词命中后会出现在这里"
      />

      <div v-if="violations.length < violationsTotal" style="margin-top: 12px; text-align: center">
        <button class="btn btn-secondary" :disabled="violationsLoading" @click="loadViolations()">加载更多</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card-title { font-size: var(--font-14); font-weight: 600; }
.card-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.hint { font-size: var(--font-13); color: var(--text-2); }
.actions { display: flex; gap: 8px; margin-top: 6px; }
.quiet-row { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.forbidden-input { min-height: 64px; }
.add-row { display: flex; gap: 8px; margin-bottom: 14px; }
.add-row .input { flex: 1; }
.table { width: 100%; border-collapse: collapse; }
.mono { font-family: var(--font-mono); font-size: var(--font-12); }
.action-bad { color: var(--danger); }
</style>
