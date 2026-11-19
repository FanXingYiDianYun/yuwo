// 模块级 toast 队列 + 宿主组件状态共享。
import { reactive } from 'vue'

export interface ToastItem {
  id: number
  text: string
  ok: boolean
}

export const toastState = reactive<{ items: ToastItem[] }>({ items: [] })

let seq = 0

export function toast(text: string, ok = true) {
  const id = ++seq
  toastState.items.push({ id, text, ok })
  setTimeout(() => {
    const i = toastState.items.findIndex((t) => t.id === id)
    if (i >= 0) toastState.items.splice(i, 1)
  }, 3000)
}
