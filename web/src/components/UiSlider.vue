<script setup lang="ts">
// UI-3c A18 / UI-3d R6：自绘滑块（0~100 刻度），单一数据源 = modelValue。
// 轨道 8px 高 radius 4 底色 #1F5F8B 内阴影；5 档刻度(0/25/50/75/100) 天蓝 #4FC3F7 2×10px 轨道上下两侧；
// 滑块 10×34px 竖向胶囊 绿 #2ECC71 顶部高光 hover brightness1.08 active scale .96 零位移；
// 拖动时滑块上方气泡显示数值(mono 13px)，右侧常驻读数；两端标签「低」「高」；键盘 ←→ 步长 2；disabled 态。
// R6：手柄位置 = modelValue 派生（computed，无内部初始化拷贝）；拖动即时 emit；
// 外部值变化时手柄 160ms ease-out 缓动跟随（.dragging 时禁用过渡，保证拖动跟手）。
import { computed, ref } from 'vue'

const props = withDefaults(defineProps<{
  modelValue: number      // 0~100
  minLabel?: string
  maxLabel?: string
  disabled?: boolean
}>(), {
  minLabel: '低',
  maxLabel: '高',
  disabled: false,
})
const emit = defineEmits<{ 'update:modelValue': [v: number] }>()

const TRACK_MIN = 0
const TRACK_MAX = 100
const clamp = (v: number) => Math.max(TRACK_MIN, Math.min(TRACK_MAX, v))

const value = computed(() => clamp(props.modelValue))
const percent = computed(() => ((value.value - TRACK_MIN) / (TRACK_MAX - TRACK_MIN)) * 100)
const ticks = [0, 25, 50, 75, 100]

const trackEl = ref<HTMLElement | null>(null)
const dragging = ref(false)

function setFromClientX(clientX: number) {
  if (props.disabled || !trackEl.value) return
  const r = trackEl.value.getBoundingClientRect()
  const ratio = (clientX - r.left) / r.width
  const raw = TRACK_MIN + ratio * (TRACK_MAX - TRACK_MIN)
  emit('update:modelValue', Math.round(clamp(raw)))
}

function onPointerDown(e: PointerEvent) {
  if (props.disabled) return
  dragging.value = true
  ;(e.target as HTMLElement).setPointerCapture?.(e.pointerId)
  setFromClientX(e.clientX)
}
function onPointerMove(e: PointerEvent) {
  if (dragging.value) setFromClientX(e.clientX)
}
function onPointerUp() {
  dragging.value = false
}
function onKey(e: KeyboardEvent) {
  if (props.disabled) return
  if (e.key === 'ArrowRight' || e.key === 'ArrowUp') {
    e.preventDefault()
    emit('update:modelValue', clamp(Math.round(props.modelValue) + 2))
  } else if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') {
    e.preventDefault()
    emit('update:modelValue', clamp(Math.round(props.modelValue) - 2))
  }
}

const reduced =
  typeof window !== 'undefined' && !!window.matchMedia &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches
</script>

<template>
  <div class="ui-slider" :class="{ disabled, dragging }">
    <span class="end-label min">{{ minLabel }}</span>
    <div class="track-wrap">
      <div
        ref="trackEl"
        class="track"
        role="slider"
        :aria-valuemin="0"
        :aria-valuemax="100"
        :aria-valuenow="Math.round(modelValue)"
        :aria-disabled="disabled"
        :tabindex="disabled ? -1 : 0"
        @pointerdown="onPointerDown"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @pointercancel="onPointerUp"
        @keydown="onKey"
      >
        <!-- 5 档刻度：轨道上下两侧 -->
        <i v-for="t in ticks" :key="t" class="tick top" :style="{ left: t + '%' }"></i>
        <i v-for="t in ticks" :key="'b' + t" class="tick bottom" :style="{ left: t + '%' }"></i>
        <!-- 填充 -->
        <div class="fill" :style="{ width: percent + '%' }"></div>
        <!-- 竖向胶囊滑块（10×34）-->
        <div class="thumb" :style="{ left: percent + '%' }">
          <span v-if="dragging && !reduced" class="bubble" :style="{ left: '50%' }">{{ Math.round(modelValue) }}</span>
        </div>
      </div>
    </div>
    <span class="end-label max">{{ maxLabel }}</span>
    <span class="reading">{{ Math.round(modelValue) }}</span>
  </div>
</template>

<style scoped>
.ui-slider {
  position: relative;
  display: flex;
  align-items: center;
  gap: 10px;
}
.track-wrap { flex: 1; min-width: 0; }
.track {
  position: relative;
  height: 8px;
  border-radius: 4px;
  background: #1F5F8B;
  box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.5);
  margin: 12px 6px;
  touch-action: none;
}
.track:focus { outline: none; box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.5), 0 0 0 3px var(--acc-soft); }
/* 刻度：2×10px 天蓝，轨道上下两侧 */
.tick { position: absolute; width: 2px; height: 10px; background: #4FC3F7; }
.tick.top { top: -12px; }
.tick.bottom { bottom: -12px; }
/* 填充 */
.fill {
  position: absolute;
  left: 0;
  top: 0;
  bottom: 0;
  border-radius: 4px;
  background: linear-gradient(90deg, rgba(46, 204, 113, 0.55), rgba(46, 204, 113, 0.9));
  pointer-events: none;
}
/* 竖向胶囊滑块 10×34 */
.thumb {
  position: absolute;
  top: 50%;
  width: 10px;
  height: 34px;
  margin: -17px 0 0 -5px;
  border-radius: 6px;
  background: #2ECC71;
  box-shadow: inset 0 2px 2px rgba(255, 255, 255, 0.5), 0 2px 6px rgba(0, 0, 0, 0.4);
  cursor: grab;
  /* R6：外部值变化时手柄 160ms ease-out 缓动跟随（left 位移）；transform 保留 hover 缩放 */
  transition: left 160ms ease-out, filter var(--dur-fast) var(--ez), transform 150ms var(--ez);
}
/* R6：拖动中禁用 left 过渡（跟手），仅保留缩放 */
.ui-slider.dragging .thumb { transition: filter var(--dur-fast) var(--ez), transform 150ms var(--ez); }
.thumb:hover { filter: brightness(1.08); }
.thumb:active { transform: scale(0.96); cursor: grabbing; }
/* 数值气泡（拖动时） */
.bubble {
  position: absolute;
  bottom: 100%;
  transform: translate(-50%, -6px);
  font: 13px var(--font-mono);
  font-variant-numeric: tabular-nums;
  color: #04231E;
  background: var(--text-1);
  padding: 2px 8px;
  border-radius: var(--r-sm);
  white-space: nowrap;
  pointer-events: none;
}
/* 两端标签 */
.end-label { font-size: var(--font-12); color: var(--text-2); width: 18px; flex: none; }
.end-label.min { text-align: right; }
.end-label.max { text-align: left; }
/* 右侧常驻读数 */
.reading {
  font: 600 18px var(--font-mono);
  font-variant-numeric: tabular-nums;
  color: #2ECC71;
  min-width: 40px;
  text-align: right;
  flex: none;
}
.disabled .track { opacity: 0.5; }
.disabled .thumb { cursor: not-allowed; }
</style>
