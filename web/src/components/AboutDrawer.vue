<script setup lang="ts">
// UI3k §3.4：「关于」抽屉（复用 AppDrawer 基件；内容 = yuwo + 版本 + MIT + 仓库/问题反馈/安全上报）
import { ref, watch } from 'vue'
import AppDrawer from './AppDrawer.vue'
import { getVersion, type VersionInfo } from '../api'

const emit = defineEmits<{ (e: 'close'): void }>()
const props = defineProps<{ open: boolean }>()

const ver = ref<VersionInfo | null>(null)
async function loadVersion() {
  try {
    ver.value = await getVersion()
  } catch {
    ver.value = null /* toast 已提示 */
  }
}
// 首次打开拉取（AppDrawer 的 slot 内容常驻挂载，之后每次打开复用缓存）
watch(
  () => props.open,
  (v) => {
    if (v && !ver.value) loadVersion()
  },
  { immediate: true },
)

const repoUrl = 'https://github.com/FanXingYiDianYun/yuwo'
const issuesUrl = 'https://github.com/FanXingYiDianYun/yuwo/issues'
// SECURITY.md 现值：安全漏洞走 GitHub 私有漏洞上报，勿公开 issue
const securityUrl = 'https://github.com/FanXingYiDianYun/yuwo/security/advisories/new'
</script>

<template>
  <AppDrawer :open="open" @close="emit('close')">
    <div class="about">
      <div class="eyebrow">ABOUT</div>
      <h2 class="a-title">yuwo（鱼窝）</h2>
      <div class="a-ver">
        <span class="mono">{{ ver ? `${ver.version} · ${ver.sha} · ${ver.built_at}` : '版本信息加载中…' }}</span>
      </div>
      <div class="a-line">开源协议：MIT</div>
      <div class="a-links">
        <a class="a-link" :href="repoUrl" target="_blank" rel="noopener">GitHub 仓库</a>
        <a class="a-link" :href="issuesUrl" target="_blank" rel="noopener">问题反馈</a>
        <a class="a-link" :href="securityUrl" target="_blank" rel="noopener">安全上报</a>
      </div>
    </div>
  </AppDrawer>
</template>

<style scoped>
.about { display: flex; flex-direction: column; gap: 10px; }
.a-title { font-size: 18px; font-weight: 600; margin: 4px 0 2px; color: var(--text-1); }
.a-ver {
  font-size: var(--font-12); color: var(--text-2);
  padding: 6px 10px; border: 1px solid var(--line); border-radius: var(--r-sm);
  background: var(--bg-glass); overflow: hidden; text-overflow: ellipsis; white-space: nowrap;
}
.a-line { font-size: var(--font-13); color: var(--text-2); }
.a-links { display: flex; flex-direction: column; gap: 6px; margin-top: 4px; }
.a-link {
  font-size: var(--font-13); color: var(--accent); text-decoration: none;
  padding: 4px 2px; transition: opacity var(--dur-fast) var(--ease);
}
.a-link:hover { opacity: 0.8; }
</style>
