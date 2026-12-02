<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  applyPersonaProfile, getPersonaPresets, getPersonaProfile,
  loadPersonaPreset, previewPersonaProfile, regeneratePersonaProfile,
  putPersonaProfile,
  type PersonaPresetItem, type PersonaProfile,
} from '../api'
import { toast } from '../components/toast'

const DIMS: Array<{ key: keyof PersonaProfile['big_five']; label: string }> = [
  { key: 'openness', label: '开放性' },
  { key: 'conscientiousness', label: '尽责性' },
  { key: 'extraversion', label: '外向性' },
  { key: 'agreeableness', label: '宜人性' },
  { key: 'neuroticism', label: '神经质' },
]

const profile = ref<PersonaProfile | null>(null)
const compiled = ref('')
const presetItems = ref<PersonaPresetItem[]>([])
const loading = ref(true)
const previewing = ref(false)
const applying = ref(false)
const regenerating = ref(false)

const dirty = ref(false)

async function load() {
  loading.value = true
  try {
    const r = await getPersonaProfile()
    profile.value = r.profile
    compiled.value = r.compiled
    const p = await getPersonaPresets()
    presetItems.value = p.items
  } catch { /* toast 已提示 */ } finally {
    loading.value = false
  }
}

async function onDimInput(e: Event) {
  if (!profile.value) return
  const key = (e.target as HTMLInputElement).dataset.dim as keyof PersonaProfile['big_five']
  const val = Number((e.target as HTMLInputElement).value)
  profile.value.big_five[key] = val
  dirty.value = true
  await preview()
}

async function preview() {
  if (!profile.value) return
  previewing.value = true
  try {
    const r = await previewPersonaProfile(profile.value)
    compiled.value = r.compiled
  } catch { /* toast 已提示 */ } finally {
    previewing.value = false
  }
}

async function save() {
  if (!profile.value) return
  dirty.value = true
  try {
    const r = await putPersonaProfile(profile.value)
    compiled.value = r.compiled
    dirty.value = false
    toast('档案已保存（尚未应用到人格卡）')
  } catch { /* toast 已提示 */ }
}

async function apply() {
  applying.value = true
  try {
    const r = await applyPersonaProfile()
    compiled.value = r.persona_md
    toast(r.backed_up ? '已应用（旧人格卡已备份 .bak）' : '已应用（无旧文件可备份）')
  } catch { /* toast 已提示 */ } finally {
    applying.value = false
  }
}

async function regenerate() {
  regenerating.value = true
  try {
    const r = await regeneratePersonaProfile()
    if (profile.value) {
      profile.value.persona_card = r.draft
      dirty.value = true
      toast('LLM 草稿已填入 persona_card（请审阅后保存）')
      await preview()
    }
  } catch { /* toast 已提示 */ } finally {
    regenerating.value = false
  }
}

async function loadPreset(id: string) {
  try {
    await loadPersonaPreset(id)
    await load()
    toast('预设已载入档案（尚未应用，需手动应用）')
  } catch { /* toast 已提示 */ }
}

const activePreset = computed(() => profile.value?.preset_persona ?? '')

onMounted(load)
</script>

<template>
  <div>
    <h1 class="page-title">AI 娘向导（骨架）</h1>
    <div class="hint">
      调滑条/选预设生成 Big Five 人格档案 → 预览编译产物 → 保存 → 应用（覆盖人格卡，旧卡先备份 .bak）。
      应用前请人工审阅编译文本。
    </div>

    <div class="card">
      <div class="card-title">预设卡</div>
      <div class="preset-row">
        <button
          v-for="p in presetItems" :key="p.id"
          class="btn ghost" :class="{ primary: activePreset === p.preset_persona }"
          :disabled="loading"
          @click="loadPreset(p.id)"
        >
          {{ p.summary || p.id }}
        </button>
        <span v-if="presetItems.length === 0 && !loading" class="hint">（无预设目录）</span>
      </div>
    </div>

    <div v-if="profile" class="card">
      <div class="card-title">Big Five 滑条</div>
      <div v-for="d in DIMS" :key="d.key" class="dim-row">
        <span class="dim-label">{{ d.label }}</span>
        <input
          type="range" min="0" max="100" step="1"
          :value="profile.big_five[d.key]"
          :data-dim="d.key"
          @input="onDimInput"
        >
        <span class="dim-val">{{ profile.big_five[d.key] }}</span>
      </div>
      <div class="hint">移动滑条实时预览编译产物（右侧面板）。</div>
    </div>

    <div v-if="profile" class="card">
      <div class="card-title">编译预览</div>
      <pre class="compiled">{{ compiled }}</pre>
      <div class="footer">
        <button class="btn" :disabled="regenerating" @click="regenerate">LLM 重生成草稿</button>
        <button class="btn" :disabled="previewing" @click="preview">重新预览</button>
        <button class="btn" :disabled="!dirty || previewing" @click="save">保存档案</button>
        <button class="btn btn-primary" :disabled="applying" @click="apply">应用到人格卡</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.hint { font-size: var(--font-13); color: var(--text-2); margin-bottom: 12px; }
.preset-row { display: flex; flex-wrap: wrap; gap: 8px; }
.dim-row {
  display: flex; align-items: center; gap: 12px;
  padding: 6px 0;
}
.dim-label { width: 56px; font-size: 14px; }
.dim-val { width: 36px; text-align: right; font-size: var(--font-13); color: var(--text-2); }
.dim-row input[type="range"] { flex: 1; }
.compiled {
  background: var(--surface-2, rgba(128, 128, 128, .12));
  border-radius: 8px; padding: 12px;
  white-space: pre-wrap; word-break: break-word;
  font-size: 13px; line-height: 1.6;
  max-height: 320px; overflow: auto;
}
.footer {
  display: flex; align-items: center; justify-content: flex-end; gap: 8px;
  margin-top: 12px; flex-wrap: wrap;
}
</style>
