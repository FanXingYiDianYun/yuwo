<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { checkBiliCredential, clearBiliCookie, getBiliCredential, setBiliCookie, type BiliCredentialView } from '../api'
import { toast } from '../components/toast'
import { useConfirm } from '../components/useConfirm'

const cred = ref<BiliCredentialView | null>(null)
const cookieInput = ref('')
const loading = ref(true)
const saving = ref(false)
const clearing = ref(false)
const checking = ref(false)

// 相对时间（只需粗粒度；时钟取客户端当前时间）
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

// banner：仅 has_cookie 且上次检查失败（last_ok==false 且有 reason）
const showBanner = computed(
  () => !!cred.value && cred.value.has_cookie && cred.value.last_ok === false && !!cred.value.reason,
)

async function load() {
  loading.value = true
  try {
    cred.value = await getBiliCredential()
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

async function save() {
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
    await load()
  } catch { /* toast 已提示 */ } finally {
    saving.value = false
  }
}

async function clear() {
  if (!await useConfirm({ message: '确认清除 B 站凭据？清除后将不再携带 Cookie。', danger: true })) return
  clearing.value = true
  try {
    await clearBiliCookie()
    toast('已清除')
    await load()
  } catch { /* toast 已提示 */ } finally {
    clearing.value = false
  }
}

async function check() {
  checking.value = true
  try {
    const r = await checkBiliCredential()
    if (r.ok) {
      toast(`已登录 · ${r.uname ?? ''}`)
    } else {
      toast(`检查失败：${r.reason ?? '未知错误'}`, false)
    }
    await load()
  } catch { /* toast 已提示 */ } finally {
    checking.value = false
  }
}

onMounted(load)
</script>

<template>
  <div>
    <h1 class="page-title">B站凭据</h1>

    <div v-if="showBanner" class="banner-danger">
      B 站凭据异常：{{ cred?.reason }}（上次检查 {{ lastCheckText }}）
    </div>

    <div class="card">
      <div class="card-title">凭据</div>
      <div class="hint">
        粘贴完整 Cookie 或仅 SESSDATA=…；保存后不再回显（脱敏存储）。用于提升 B 站接口登录态与稳定性。
      </div>
      <textarea
        v-model="cookieInput"
        class="input cookie-input"
        placeholder="粘贴完整 Cookie 或仅 SESSDATA=…；保存后不再回显"
        :disabled="loading || saving"
      />
      <div class="footer">
        <button class="btn btn-primary" :disabled="loading || saving || !cookieInput.trim()" @click="save">保存</button>
        <button class="btn btn-danger-outline" :disabled="loading || clearing || !cred?.has_cookie" @click="clear">清除</button>
      </div>
      <div class="status-line">
        <span class="chip" :class="cred?.has_cookie ? 'chip-ok' : 'chip-muted'">
          {{ cred?.has_cookie ? '已配置' : '未配置' }}
        </span>
        <span class="meta">上次检查：{{ lastCheckText }}</span>
        <span v-if="cred?.has_cookie" class="chip" :class="cred?.last_ok ? 'chip-ok' : 'chip-bad'">
          {{ cred?.last_ok ? `已登录 · ${cred?.uname ?? ''}` : '未登录 / 已失效' }}
        </span>
      </div>
    </div>

    <div class="card">
      <div class="card-title">健康检查</div>
      <div class="hint">手动发起一次 B 站 nav 校验（不自动轮询，避免频繁请求）。</div>
      <button class="btn btn-secondary" :disabled="loading || checking || !cred?.has_cookie" @click="check">
        {{ checking ? '检查中…' : '健康检查' }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.banner-danger {
  border: 1px solid var(--danger);
  color: var(--danger);
  background: var(--surface);
  border-radius: 8px;
  padding: 8px 12px;
  font-size: var(--font-13);
  margin-bottom: 12px;
}
.card-title { font-size: var(--font-14); font-weight: 600; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; }
.cookie-input {
  min-height: 96px;
  height: auto;
  padding: 10px;
  resize: vertical;
  font-size: var(--font-13);
}
.footer { display: flex; align-items: center; gap: 8px; margin-top: 10px; }
.status-line { display: flex; align-items: center; gap: 10px; margin-top: 10px; flex-wrap: wrap; }
.meta { font-size: var(--font-13); color: var(--text-2); }
.chip-ok { color: var(--ok); }
.chip-bad { color: var(--danger); }
.chip-muted { color: var(--text-2); }
</style>