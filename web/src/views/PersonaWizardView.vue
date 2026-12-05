<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  applyPersonaProfile, getPersonaPresets, getPersonaProfile,
  loadPersonaPreset, previewPersonaProfile, regeneratePersonaProfile,
  putPersonaProfile, storyPersonaProfile,
  type PersonaPresetItem, type PersonaProfile, type PersonaStoryDraft,
} from '../api'
import { toast } from '../components/toast'

type Dim = keyof PersonaProfile['big_five']

const DIMS: Array<{ key: Dim; label: string }> = [
  { key: 'openness', label: '开放性' },
  { key: 'conscientiousness', label: '尽责性' },
  { key: 'extraversion', label: '外向性' },
  { key: 'agreeableness', label: '宜人性' },
  { key: 'neuroticism', label: '神经质' },
]

// ---------- 路线3 情境问答（固定五题，纯前端零 LLM；每题二选一各映射一维度 ±25，基准 50） ----------
// 题序：1 社交→外向性 / 2 情绪→神经质（反向）/ 3 行事→尽责性 / 4 脑洞→开放性 / 5 相处→宜人性
const QUIZ: Array<{ dim: Dim; label: string; options: Array<{ text: string; value: number }> }> = [
  { dim: 'extraversion', label: '社交', options: [
    { text: '喜欢聚会、坐不住', value: 75 },
    { text: '更喜欢少数密友与安静', value: 25 },
  ]},
  { dim: 'neuroticism', label: '情绪', options: [
    { text: '遇事很快冷静、心态稳', value: 25 }, // 反向：情绪稳 = 低神经质
    { text: '容易焦虑、需要较久消化', value: 75 },
  ]},
  { dim: 'conscientiousness', label: '行事', options: [
    { text: '擅长计划并执行', value: 75 },
    { text: '常随性、不喜欢被计划约束', value: 25 },
  ]},
  { dim: 'openness', label: '脑洞', options: [
    { text: '喜欢尝试新事物与新点子', value: 75 },
    { text: '偏爱熟悉与稳定', value: 25 },
  ]},
  { dim: 'agreeableness', label: '相处', options: [
    { text: '倾向体贴、维护和谐氛围', value: 75 },
    { text: '直言不讳、不太在意他人感受', value: 25 },
  ]},
]

// 由 big_five 生成建议 tags（每维按高/低取一个词，至多 6 个）
function quizTags(bf: PersonaProfile['big_five']): string[] {
  const pick: string[] = []
  if (bf.extraversion >= 50) pick.push('开朗')
  else pick.push('安静')
  if (bf.neuroticism >= 50) pick.push('敏感')
  else pick.push('淡定')
  if (bf.conscientiousness >= 50) pick.push('自律')
  else pick.push('随性')
  if (bf.openness >= 50) pick.push('脑洞大')
  else pick.push('务实')
  if (bf.agreeableness >= 50) pick.push('温柔')
  else pick.push('直接')
  return pick.slice(0, 6)
}

// ---------- MBTI 角落（16 型固定映射表；纯前端零 LLM） ----------
// E/I→外向性 80/20、N/S→开放性 80/20、F/T→宜人性 75/25、J/P→尽责性 75/25、神经质 F 组 60 / T 组 35
function mbtiToBigFive(t: string): PersonaProfile['big_five'] {
  const [e, n, f, j] = t.split('')
  return {
    extraversion: e === 'E' ? 80 : 20,
    openness: n === 'N' ? 80 : 20,
    agreeableness: f === 'F' ? 75 : 25,
    conscientiousness: j === 'J' ? 75 : 25,
    neuroticism: f === 'F' ? 60 : 35,
  }
}
const MBTI_TYPES: string[] = (['E', 'I'] as const)
  .flatMap((ei) => (['N', 'S'] as const).map((ns) => `${ei}${ns}`))
  .flatMap((es) => (['F', 'T'] as const).map((ft) => `${es}${ft}`))
  .flatMap((eft) => (['J', 'P'] as const).map((jp) => `${eft}${jp}`))

const profile = ref<PersonaProfile | null>(null)
const compiled = ref('')
const presetItems = ref<PersonaPresetItem[]>([])
const loading = ref(true)
const previewing = ref(false)
const applying = ref(false)
const regenerating = ref(false)
const dirty = ref(false)

// ---------- 入口模式 ----------
type Mode = 'welcome' | 'quiz' | 'mbti' | 'story' | 'tune'
const mode = ref<Mode>('welcome')

// 情境问答答题（每题选中的 option 下标，null = 未答）
const quizPicks = ref<Array<number | null>>(QUIZ.map(() => null))

// MBTI 选中项
const mbtiPick = ref('')

// 故事卡
const storyText = ref('')
const storyLoading = ref(false)
const storyDraft = ref<PersonaStoryDraft | null>(null)

const activePreset = computed(() => profile.value?.preset_persona ?? '')

const quizAnswered = computed(() => quizPicks.value.every((p) => p !== null))
const quizBigFive = computed<PersonaProfile['big_five']>(() => {
  const bf: PersonaProfile['big_five'] = {
    openness: 50, conscientiousness: 50, extraversion: 50, agreeableness: 50, neuroticism: 50,
  }
  QUIZ.forEach((q, i) => {
    const p = quizPicks.value[i]
    if (p !== null) bf[q.dim] = q.options[p].value
  })
  return bf
})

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

// ---------- 微调层（既有链） ----------
async function onDimInput(e: Event) {
  if (!profile.value) return
  const key = (e.target as HTMLInputElement).dataset.dim as Dim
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

async function onPreset(id: string) {
  await loadPreset(id)
  mode.value = 'tune'
}

// ---------- 路线3 情境问答 ----------
function pickQuiz(i: number, oi: number) {
  quizPicks.value[i] = oi
}

async function enterTuneFromQuiz() {
  if (!profile.value) return
  profile.value.big_five = { ...quizBigFive.value }
  profile.value.descriptor_tags = quizTags(profile.value.big_five)
  profile.value.entry_point = 'quiz'
  mode.value = 'tune'
  dirty.value = true
  await preview()
}

// ---------- MBTI 角落 ----------
function pickMbti(t: string) {
  mbtiPick.value = t
}

async function enterTuneFromMbti() {
  if (!profile.value || !mbtiPick.value) return
  const bf = mbtiToBigFive(mbtiPick.value)
  profile.value.big_five = bf
  profile.value.descriptor_tags = quizTags(bf)
  profile.value.entry_point = 'mbti'
  mode.value = 'tune'
  dirty.value = true
  await preview()
}

// ---------- 故事卡（第 5 入口；单次 LLM，确认制不落盘） ----------
async function generateStory() {
  const s = storyText.value.trim()
  if (s.length === 0 || s.length > 500) return
  storyLoading.value = true
  storyDraft.value = null
  try {
    const r = await storyPersonaProfile(s)
    storyDraft.value = r.draft
  } catch { /* toast 已提示 */ } finally {
    storyLoading.value = false
  }
}

async function adoptStory() {
  if (!profile.value || !storyDraft.value) return
  const d = storyDraft.value
  profile.value.descriptor_tags = d.descriptor_tags.slice(0, 6)
  profile.value.big_five = {
    openness: clamp100(d.big_five.openness),
    conscientiousness: clamp100(d.big_five.conscientiousness),
    extraversion: clamp100(d.big_five.extraversion),
    agreeableness: clamp100(d.big_five.agreeableness),
    neuroticism: clamp100(d.big_five.neuroticism),
  }
  profile.value.persona_card = {
    backstory: d.persona_card.backstory,
    speech_style: d.persona_card.speech_style,
    catchphrase: d.persona_card.catchphrase,
    first_message: d.persona_card.first_message,
  }
  profile.value.entry_point = 'persona'
  mode.value = 'tune'
  dirty.value = true
  toast('故事卡草稿已采用（确认制：请审阅后保存/应用，未自动落盘）')
  await preview()
}

function clamp100(n: number): number {
  return Math.max(0, Math.min(100, Math.round(n)))
}

const storyLen = computed(() => storyText.value.trim().length)
const storyValid = computed(() => storyLen.value >= 1 && storyLen.value <= 500)

onMounted(load)
</script>

<template>
  <div>
    <h1 class="page-title">AI 娘向导</h1>

    <!-- ============ 入口（欢迎页：5 条路线） ============ -->
    <div v-if="mode === 'welcome' && profile">
      <div class="hint">选择一条路线生成人格档案，进入微调层后再预览/保存/应用（应用前请人工审阅，旧卡先备份 .bak）。</div>

      <div class="card">
        <div class="card-title">路线 1 · 预设卡</div>
        <div class="preset-row">
          <button
            v-for="p in presetItems" :key="p.id"
            class="btn" :class="{ primary: activePreset === p.preset_persona }"
            :disabled="loading"
            @click="onPreset(p.id)"
          >
            {{ p.summary || p.id }}
          </button>
          <span v-if="presetItems.length === 0 && !loading" class="hint">（无预设目录）</span>
        </div>
      </div>

      <div class="card">
        <div class="card-title">路线 2 · 直接调滑条</div>
        <button class="btn" :disabled="loading" @click="mode = 'tune'">直接微调（沿用当前档案）</button>
      </div>

      <div class="card">
        <div class="card-title">路线 3 · 情境问答（五题，零 LLM）</div>
        <div class="hint">答五道二选一键入 Big Five 与建议标签，进微调层。</div>
        <button class="btn" :disabled="loading" @click="mode = 'quiz'">开始问答</button>
      </div>

      <div class="card story-entry">
        <div class="card-title">讲个故事（第 5 入口，单次 LLM 生成草稿）</div>
        <button class="btn" :disabled="loading" @click="mode = 'story'">讲个故事</button>
      </div>

      <div class="mbti-corner">
        <span class="hint">角落 · MBTI 快速匹配：</span>
        <button class="link" :disabled="loading" @click="mode = 'mbti'">选个 MBTI 类型</button>
      </div>
    </div>

    <!-- ============ 路线3 情境问答 ============ -->
    <div v-if="mode === 'quiz'" class="card">
      <div class="card-title">情境问答（选一项即可，共 5 题）</div>
      <div v-for="(q, i) in QUIZ" :key="q.dim" class="q">
        <div class="q-title">{{ i + 1 }}. {{ q.label }}</div>
        <div class="q-opts">
          <button
            v-for="(o, oi) in q.options" :key="oi"
            class="opt" :class="{ on: quizPicks[i] === oi }"
            @click="pickQuiz(i, oi)"
          >{{ o.text }}</button>
        </div>
      </div>
      <div class="footer">
        <button class="btn" @click="mode = 'welcome'">返回</button>
        <button class="btn btn-primary" :disabled="!quizAnswered" @click="enterTuneFromQuiz">生成大五并微调</button>
      </div>
    </div>

    <!-- ============ MBTI 角落 ============ -->
    <div v-if="mode === 'mbti'" class="card">
      <div class="card-title">选个 MBTI 类型（16 型固定映射，零 LLM）</div>
      <div class="mbti-grid">
        <button
          v-for="t in MBTI_TYPES" :key="t"
          class="opt" :class="{ on: mbtiPick === t }"
          @click="pickMbti(t)"
        >{{ t }}</button>
      </div>
      <div v-if="mbtiPick" class="hint">
        映射：外向性 {{ mbtiToBigFive(mbtiPick).extraversion }} / 开放性 {{ mbtiToBigFive(mbtiPick).openness }} /
        宜人性 {{ mbtiToBigFive(mbtiPick).agreeableness }} / 尽责性 {{ mbtiToBigFive(mbtiPick).conscientiousness }} /
        神经质 {{ mbtiToBigFive(mbtiPick).neuroticism }}
      </div>
      <div class="footer">
        <button class="btn" @click="mode = 'welcome'">返回</button>
        <button class="btn btn-primary" :disabled="!mbtiPick" @click="enterTuneFromMbti">填入档案并微调</button>
      </div>
    </div>

    <!-- ============ 故事卡（第 5 入口） ============ -->
    <div v-if="mode === 'story'" class="card">
      <div class="card-title">讲个故事（单次 LLM 推断"这样一个角色"，确认制不落盘）</div>
      <textarea v-model="storyText" class="ta" rows="5" maxlength="500" placeholder="描述一段故事情境（1~500 字）…" :disabled="storyLoading"></textarea>
      <div class="footer">
        <span class="len">{{ storyLen }}/500</span>
        <button class="btn" @click="mode = 'welcome'">返回</button>
        <button class="btn btn-primary" :disabled="!storyValid || storyLoading" @click="generateStory">
          {{ storyLoading ? '生成中…' : '生成草稿' }}
        </button>
      </div>

      <div v-if="storyDraft" class="story-draft">
        <div class="card-title">草稿</div>
        <div class="hint">descriptor_tags</div>
        <div class="tags">
          <span v-for="(t, i) in storyDraft.descriptor_tags" :key="i" class="tag">{{ t }}</span>
        </div>
        <div class="hint">Big Five（预填滑条）</div>
        <div v-for="d in DIMS" :key="d.key" class="dim-row">
          <span class="dim-label">{{ d.label }}</span>
          <span class="dim-val">{{ storyDraft.big_five[d.key] }}</span>
        </div>
        <div class="hint">persona_card</div>
        <div class="card-field"><span>背景</span>{{ storyDraft.persona_card.backstory }}</div>
        <div class="card-field"><span>语风</span>{{ storyDraft.persona_card.speech_style }}</div>
        <div class="card-field"><span>口头禅</span>{{ storyDraft.persona_card.catchphrase.join(' / ') }}</div>
        <div class="card-field"><span>开场</span>{{ storyDraft.persona_card.first_message }}</div>
        <div class="footer">
          <button class="btn" @click="storyDraft = null">重填</button>
          <button class="btn btn-primary" @click="adoptStory">采用（进微调层，未自动应用）</button>
        </div>
      </div>
    </div>

    <!-- ============ 微调层（既有链：滑条 / chips / 预览 / 重生成 / 应用） ============ -->
    <div v-if="mode === 'tune' && profile">
      <div class="card">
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
        <div class="hint">移动滑条实时预览编译产物（下方）。</div>
      </div>

      <div class="card">
        <div class="card-title">descriptor_tags（建议标签，≤6 项）</div>
        <div class="tags">
          <span v-for="(t, i) in profile.descriptor_tags" :key="i" class="tag">{{ t }}</span>
          <span v-if="profile.descriptor_tags.length === 0" class="hint">（无标签）</span>
        </div>
      </div>

      <div class="card">
        <div class="card-title">编译预览</div>
        <pre class="compiled">{{ compiled }}</pre>
        <div class="footer">
          <button class="btn" @click="mode = 'welcome'">返回入口</button>
          <button class="btn" :disabled="regenerating" @click="regenerate">LLM 重生成草稿</button>
          <button class="btn" :disabled="previewing" @click="preview">重新预览</button>
          <button class="btn" :disabled="!dirty || previewing" @click="save">保存档案</button>
          <button class="btn btn-primary" :disabled="applying" @click="apply">应用到人格卡</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page-title { font-size: 16px; font-weight: 600; margin: 0 0 16px; }
.card { margin-bottom: 12px; }
.hint { font-size: var(--font-13); color: var(--text-2); margin: 8px 0; }
.card-title { font-size: var(--font-13); font-weight: 600; color: var(--text-2); margin-bottom: 8px; }
.preset-row { display: flex; flex-wrap: wrap; gap: 8px; }
.mbti-corner { display: flex; gap: 8px; align-items: center; margin-top: 4px; }
.link {
  background: none; border: none; color: var(--accent); cursor: pointer;
  font-size: var(--font-13); text-decoration: underline; padding: 0;
}
.link:disabled { opacity: .5; cursor: default; }
.opt {
  border: 1px solid var(--border); background: var(--surface); color: var(--text);
  border-radius: var(--radius-sm); padding: 6px 10px; cursor: pointer; font-size: 13px;
}
.opt.on { border-color: var(--accent); background: var(--surface-2); }
.q { padding: 8px 0; border-bottom: 1px solid var(--border); }
.q-title { font-size: 13px; margin-bottom: 6px; }
.q-opts { display: flex; flex-wrap: wrap; gap: 8px; }
.mbti-grid { display: grid; grid-template-columns: repeat(8, 1fr); gap: 8px; }
.dim-row { display: flex; align-items: center; gap: 12px; padding: 6px 0; }
.dim-label { width: 56px; font-size: 14px; }
.dim-val { width: 40px; text-align: right; font-size: var(--font-13); color: var(--text-2); }
.dim-row input[type="range"] { flex: 1; }
.compiled {
  background: var(--surface-2); border-radius: 8px; padding: 12px;
  white-space: pre-wrap; word-break: break-word;
  font-size: 13px; line-height: 1.6; max-height: 320px; overflow: auto; margin: 0;
}
.footer { display: flex; align-items: center; justify-content: flex-end; gap: 8px; margin-top: 12px; flex-wrap: wrap; }
.ta {
  width: 100%; box-sizing: border-box; background: var(--surface-2); color: var(--text);
  border: 1px solid var(--border); border-radius: var(--radius); padding: 8px 10px;
  font-size: 13px; font-family: var(--font-sans); resize: vertical;
}
.len { font-size: var(--font-13); color: var(--text-2); margin-right: auto; }
.story-draft { margin-top: 12px; border-top: 1px solid var(--border); padding-top: 8px; }
.tags { display: flex; flex-wrap: wrap; gap: 6px; margin-bottom: 8px; }
.tag {
  background: var(--surface-2); border: 1px solid var(--border); border-radius: 11px;
  padding: 2px 10px; font-size: var(--font-12); color: var(--text-2);
}
.card-field { font-size: 13px; color: var(--text); margin-bottom: 6px; }
.card-field span { color: var(--text-2); margin-right: 8px; }
</style>
