<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { getModules, putModuleEnabled } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'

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

onMounted(load)
</script>

<template>
  <div>
    <h1 class="page-title">B站</h1>

    <div class="card" style="margin-bottom: 12px">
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
    </div>

    <div class="card">
      <div class="card-title">支持格式</div>
      <div class="hint">
        视频：BV 号 / av 号 / www.bilibili.com/video 链接 / b23.tv 短链；直播：live.bilibili.com 房间链接。动态与弹幕流需要 B站登录凭据，不实现。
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
  margin-bottom: 12px;
}
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.hint { font-size: var(--font-13); color: var(--text-2); }
</style>
