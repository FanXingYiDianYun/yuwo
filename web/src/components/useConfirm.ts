// UI-3a §3.3：confirm() 的 Promise 化替代（与 ConfirmDialog.vue 配对；宿主由 AppLayout 挂载）。
import { reactive } from 'vue'

export interface ConfirmState {
  open: boolean
  title: string
  message: string
  danger: boolean
}

export const confirmState = reactive<ConfirmState>({
  open: false,
  title: '',
  message: '',
  danger: false,
})

let pending: ((v: boolean) => void) | null = null

export function useConfirm(opts: { title?: string; message?: string; danger?: boolean } = {}): Promise<boolean> {
  return new Promise((resolve) => {
    if (pending) pending(false) // 前一次未决 → 视为取消
    confirmState.title = opts.title ?? '确认操作'
    confirmState.message = opts.message ?? '确认执行此操作？'
    confirmState.danger = opts.danger ?? false
    confirmState.open = true
    pending = resolve
  })
}

export function resolveConfirm(v: boolean) {
  confirmState.open = false
  const fn = pending
  pending = null
  fn?.(v)
}
