// UI-3e C1 4.4：全站会话名显示 composable。
// 单一数据源：/api/chats 并集（sessions+chatlog+memories+aliases）。
// 模块级缓存 + 订阅：任一调用方 refresh() 后所有使用方响应式更新。
// chatName(chatId)：命中返回 alias；未命中（如未出现在并集的手输 ID）回退默认口径
//（group→「群 · 尾号X」/c2c→「私聊 · 尾号X」），与后端 default_alias 对齐；空输入回退原样。
import { readonly, ref } from 'vue'
import { getChats, type ChatItem } from '../api'

const items = ref<ChatItem[]>([])
const loaded = ref(false)
let loading: Promise<void> | null = null

function tail(openid: string): string {
  return Array.from(openid).slice(-4).join('')
}

export function defaultChatName(chatId: string): string {
  const idx = chatId.indexOf(':')
  if (idx < 0) return chatId
  const kind = chatId.slice(0, idx)
  const openid = chatId.slice(idx + 1)
  if (!openid) return chatId
  return kind === 'group' ? `群 · 尾号${tail(openid)}` : `私聊 · 尾号${tail(openid)}`
}

export function useChatName() {
  function chatName(chatId: string): string {
    if (!chatId) return chatId
    const hit = items.value.find((c) => c.chat_id === chatId)
    return hit ? hit.alias : defaultChatName(chatId)
  }
  async function refresh(): Promise<void> {
    if (loading) return loading
    loading = getChats()
      .then((r) => {
        items.value = r.items
        loaded.value = true
      })
      .finally(() => { loading = null })
    return loading
  }
  return { chats: readonly(items), chatsLoaded: readonly(loaded), chatName, refresh }
}
