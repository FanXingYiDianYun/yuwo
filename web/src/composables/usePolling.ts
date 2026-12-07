// UI-3c A15：实时刷新 composable。
// usePolling(fn, ms, { immediate, enabled })：ms 轮询 fn；document.hidden 时暂停（visible 恢复即补一次）；
// 卸载自动清理（onScopeDispose）。enabled 为 Ref 时响应式启停。
import { onScopeDispose, ref, type Ref } from 'vue'

export function usePolling(
  fn: () => void | Promise<unknown>,
  ms: number,
  opts: { immediate?: boolean; enabled?: Ref<boolean> | boolean } = {},
) {
  const { immediate = true, enabled } = opts
  const isActive = ref(false)
  let timer: ReturnType<typeof setInterval> | null = null
  let running = false

  function tick() {
    if (document.hidden || running || !isEnabled()) return
    running = true
    Promise.resolve(fn()).catch(() => { /* 轮询失败静默，保留旧数据 */ }).finally(() => { running = false })
  }

  function isEnabled() {
    return enabled === undefined ? true : typeof enabled === 'boolean' ? enabled : enabled.value
  }

  function start() {
    stop()
    timer = setInterval(tick, ms)
    isActive.value = true
    if (immediate) tick()
  }
  function stop() {
    if (timer) {
      clearInterval(timer)
      timer = null
    }
    isActive.value = false
  }
  function onVisibility() {
    if (!document.hidden && isEnabled()) tick() // visible 恢复 → 立即补一次
  }
  document.addEventListener('visibilitychange', onVisibility)
  onScopeDispose(() => {
    stop()
    document.removeEventListener('visibilitychange', onVisibility)
  })

  return { start, stop, isActive }
}
