<script setup lang="ts">
// UI-3b 阶段4 §5.3：B站两页合并（/platform/bilibili 保留，/platform/bili 重定向至此）。
// 解析模块开关（原 BilibiliView）+ 凭据区（原 BiliView：设置/检查/清除/脱敏不回显）。
import { computed, onMounted, ref } from 'vue'
import {
  checkBiliCredential, clearBiliCookie, getBiliCredential, getModules,
  putModuleEnabled, setBiliCookie, type BiliCredentialView,
} from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import { useConfirm } from '../components/useConfirm'

// ---------- 解析模块开关（原 BilibiliView 功能全保留） ----------
const loaded = ref(false)
const enabled = ref(true)

async function load() {
  try {
    const r = await getModules()
    const m = r.modules.find((x) => x.id === 'builtin.bilibili')
    enabled.value = m ? m.enabled : true
    loaded.value = true
  } catch { /* toast 已提示 */ }
}

async function toggle(v: boolean) {
  const old = enabled.value
  enabled.value = v
  try {
    await putModuleEnabled('builtin.bilibili', v)
    toast('已保存')
  } catch {
    enabled.value = old // 回滚
  }
}

// ---------- 凭据（原 BiliView 功能全保留） ----------
const cred = ref<BiliCredentialView | null>(null)
const cookieInput = ref('')
const credLoading = ref(true)
const saving = ref(false)
const clearing = ref(false)
const checking = ref(false)

function relTime(ts: number): string {
  if (!ts) return '从未'
  const d = Math.max(0, Math.floor(Date.now() / 1000) - ts)
  if (d < 60) return '刚刚'
  if (d < 3600) return `${Math.floor(d / 60)}分钟前`
  if (d < 86400) return `${Math.floor(d / 3600)}小时前`
  if (d < 86400 * 30) return `${Math.floor(d / 86400)}天前`
  if (d < 86400 * 365) return `${Math.floor(d / (86400 * 30))}个月前`
  return '超过一年'
}
const lastCheckText = computed(() => (cred.value?.last_check_at ? relTime(cred.value.last_check_at) : '从未'))
const showBanner = computed(
  () => !!cred.value && cred.value.has_cookie && cred.value.last_ok === false && !!cred.value.reason,
)

async function loadCred() {
  credLoading.value = true
  try {
    cred.value = await getBiliCredential()
  } catch { /* toast 已提示 */ } finally {
    credLoading.value = false
  }
}

async function saveCred() {
  const v = cookieInput.value.trim()
  if (!v) {
    toast('请粘贴 Cookie 或仅 SESSDATA=…', false)
    return
  }
  saving.value = true
  try {
    await setBiliCookie(v)
    cookieInput.value = ''
    toast('已保存')
    await loadCred()
  } catch { /* toast 已提示 */ } finally {
    saving.value = false
  }
}

async function clearCred() {
  if (!await useConfirm({ message: '确认清除 B 站凭据？清除后将不再携带 Cookie。', danger: true })) return
  clearing.value = true
  try {
    await clearBiliCookie()
    toast('已清除')
    await loadCred()
  } catch { /* toast 已提示 */ } finally {
    clearing.value = false
  }
}

async function checkCred() {
  checking.value = true
  try {
    const r = await checkBiliCredential()
    if (r.ok) {
      toast(`已登录 · ${r.uname ?? ''}`)
    } else {
      toast(`检查失败：${r.reason ?? '未知错误'}`, false)
    }
    await loadCred()
  } catch { /* toast 已提示 */ } finally {
    checking.value = false
  }
}

onMounted(() => {
  load()
  loadCred()
})
</script>

<template>
  <div class="bili-view">
    <div class="head">
      <div class="eyebrow">BILI · MODULE · CREDENTIAL</div>
      <h1 class="page-title">B<span class="title-gradient">站</span></h1>
    </div>

    <div class="card reveal" :style="{ '--d': '80ms' }">
      <div class="card-title-row">
        <div class="card-title">B站链接解析</div>
        <span class="switch-wrap">
          <span class="switch-label">解析开关</span>
          <ToggleSwitch v-if="loaded" :model-value="enabled" @update:model-value="toggle" />
        </span>
      </div>
      <div class="hint">
        识别消息中的 B站视频/直播链接（BV、av、www.bilibili.com、b23.tv 短链、live.bilibili.com），自动回复信息卡片：标题、UP 主、时长与播放数据（视频）；标题、主播与开播状态（直播）。仅公开只读访问，失败时降级提示。
      </div>
      <div class="hint formats">支持格式：视频 BV 号 / av 号 / 完整链接 / b23.tv 短链；直播 live.bilibili.com 房间链接。动态与弹幕流需要 B站登录凭据，不实现。</div>
    </div>

    <div class="card reveal" :style="{ '--d': '160ms' }">
      <div class="card-title-row">
        <div class="card-title">B站凭据</div>
        <button class="btn btn-secondary" :disabled="credLoading || checking" @click="checkCred">
          {{ checking ? '检查中…' : '检查登录态' }}
        </button>
      </div>
      <div v-if="showBanner" class="banner-danger">
        B 站凭据异常：{{ cred?.reason }}（上次检查 {{ lastCheckText }}）
      </div>
      <div class="hint">
        粘贴完整 Cookie 或仅 SESSDATA=…；保存后不再回显（脱敏存储）。用于提升 B 站接口登录态与稳定性。
      </div>
      <textarea
        v-model="cookieInput"
        class="input cookie-input"
        placeholder="粘贴完整 Cookie 或仅 SESSDATA=…；保存后不再回显"
        :disabled="credLoading || saving"
      ></textarea>
      <div class="footer">
        <button class="btn btn-primary" :disabled="credLoading || saving || !cookieInput.trim()" @click="saveCred">保存</button>
        <button class="btn btn-danger-outline" :disabled="credLoading || clearing || !cred?.has_cookie" @click="clearCred">清除</button>
      </div>
      <div class="status-line">
        <span class="chip" :class="cred?.has_cookie ? 'chip-ok' : ''">
          {{ cred?.has_cookie ? '已配置' : '未配置' }}
        </span>
        <span class="meta">上次检查：{{ lastCheckText }}</span>
        <span v-if="cred?.has_cookie" class="chip" :class="cred?.last_ok ? 'chip-ok' : 'chip-danger'">
          {{ cred?.last_ok ? `已登录 · ${cred?.uname ?? ''}` : '未登录 / 已失效' }}
        </span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.bili-view { display: flex; flex-direction: column; gap: 12px; }
.eyebrow { font-size: 11px; font-family: var(--font-mono); letter-spacing: 0.14em; text-transform: uppercase; color: var(--text-2); }
.page-title { font-size: 16px; font-weight: 600; margin: 4px 0 0; }
.card-title { font-size: var(--font-14); font-weight: 600; }
.card-title-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; margin-bottom: 10px; }
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.hint { font-size: 12.5px; color: var(--text-2); line-height: 1.6; }
.formats { margin-top: 6px; color: var(--text-3); }
.banner-danger {
  background: rgba(248, 113, 113, 0.08);
  border: 1px solid rgba(248, 113, 113, 0.4);
  border-radius: var(--r-md);
  padding: 10px 12px;
  font-size: var(--font-13);
  color: var(--danger);
  margin-bottom: 10px;
}
.cookie-input { width: 100%; min-height: 64px; resize: vertical; box-sizing: border-box; margin: 10px 0; }
.footer { display: flex; gap: 8px; margin: 4px 0 10px; }
.status-line { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
.meta { font-size: var(--font-12); color: var(--text-3); }
</style>
