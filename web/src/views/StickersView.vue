<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { Image as ImageIcon } from 'lucide-vue-next'
import { deleteSticker, getConfig, getStickers, putConfig, stickerRawUrl, type StickerMeta } from '../api'
import { toast } from '../components/toast'
import ToggleSwitch from '../components/ToggleSwitch.vue'
import EmptyState from '../components/EmptyState.vue'

const items = ref<StickerMeta[]>([])
const total = ref(0)
const offset = ref(0)
const limit = 50
const loading = ref(true)
const collectOn = ref(true)
const collectLoaded = ref(false)

const hasMore = computed(() => items.value.length < total.value)

async function load(reset = false) {
  loading.value = true
  try {
    const off = reset ? 0 : offset.value
    const r = await getStickers(limit, off)
    total.value = r.total
    items.value = reset ? r.items : [...items.value, ...r.items]
    offset.value = off + r.items.length
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

async function loadCollectFlag() {
  try {
    const cfg = await getConfig()
    collectOn.value = cfg.sticker_collect_enabled
  } catch { /* toast 已提示 */ } finally {
    collectLoaded.value = true
  }
}

async function toggleCollect(v: boolean) {
  const old = collectOn.value
  collectOn.value = v
  try {
    await putConfig({ sticker_collect_enabled: v })
    toast('已保存')
  } catch {
    collectOn.value = old // 回滚
  }
}

async function remove(m: StickerMeta) {
  try {
    await deleteSticker(m.content_hash)
    items.value = items.value.filter((x) => x.content_hash !== m.content_hash)
    total.value = Math.max(0, total.value - 1)
    toast('已删除')
  } catch { /* toast 已提示 */ }
}

onMounted(() => {
  load(true)
  loadCollectFlag()
})
</script>

<template>
  <div>
    <h1 class="page-title">表情库</h1>

    <div class="card" style="margin-bottom: 12px">
      <div class="card-title-row">
        <span class="count">共 {{ total }} 张</span>
        <span class="switch-wrap">
          <span class="switch-label">收集开关</span>
          <ToggleSwitch
            v-if="collectLoaded"
            :model-value="collectOn"
            @update:model-value="toggleCollect"
          />
        </span>
      </div>
      <div v-if="items.length" class="grid">
        <div v-for="m in items" :key="m.content_hash" class="sticker-cell">
          <img :src="stickerRawUrl(m.content_hash)" alt="" />
          <div class="mask">
            <button class="btn btn-danger-outline small" @click="remove(m)">删除</button>
          </div>
        </div>
      </div>
      <EmptyState
        v-else-if="!loading"
        :icon="ImageIcon"
        title="表情库还是空的"
        description="在会话中给机器人发送图片即可自动收集（≤5MB，png/jpg/gif/webp）"
      />
      <div v-if="hasMore" style="margin-top: 12px; text-align: center">
        <button class="btn btn-secondary" :disabled="loading" @click="load()">加载更多</button>
      </div>
    </div>

    <div class="card">
      <div class="card-title">说明</div>
      <div class="hint">
        表情库收集会话中的图片（≤5MB，png/jpg/gif/webp），仅存本地数据目录。发送 /meme 随机发一张，/meme list 查看数量。删除操作立即生效且不可恢复（可重新收集）。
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
.count { font-size: var(--font-13); color: var(--text-2); }
.switch-wrap { display: flex; align-items: center; gap: 8px; }
.switch-label { font-size: var(--font-13); color: var(--text-2); }
.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(96px, 1fr));
  gap: 8px;
}
.sticker-cell {
  position: relative;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border);
  overflow: hidden;
}
.sticker-cell img {
  width: 100%;
  height: 96px;
  object-fit: cover;
  display: block;
}
.sticker-cell .mask {
  position: absolute;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: none;
  align-items: center;
  justify-content: center;
}
.sticker-cell:hover .mask { display: flex; }
.small { padding: 4px 8px; font-size: var(--font-12); height: auto; }
.hint { font-size: var(--font-13); color: var(--text-2); }
</style>
