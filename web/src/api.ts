// 集中 API 封装：/api 前缀、非 2xx 抛错并 toast。
import { toast } from './components/toast'

export interface AppState {
  gateway: string
  last_event_at?: number
  events_received: number
  sessions: number
  access: string
  llm: string
  messages_sent: number
  master_enabled: boolean
  trial_mode: boolean
  sticker_collect_enabled: boolean
  memory_extract_enabled: boolean
  needs_restart: boolean
}

export interface ConfigView {
  app_id: string
  has_app_secret: boolean
  listen_addr: string
  data_dir: string
  llm_base_url: string
  llm_model: string
  has_llm_api_key: boolean
  owner_openid: string
  allow_groups: string
  allow_private: string
  master_enabled: boolean
  trial_mode: boolean
  sticker_collect_enabled: boolean
  memory_extract_enabled: boolean
  voice_enabled: boolean
  voice_voice: string
  voice_rate: string
  image_gen_enabled: boolean
  image_gen_base_url: string
  image_gen_model: string
  image_gen_size: string
  group_admin_enabled: boolean
  forbidden_words: string
  group_punish_mode: string
  mute_duration_secs: number
  mute_cooldown_secs: number
  quiet_enabled: boolean
  quiet_start: string
  quiet_end: string
  sticker_catalog_enabled: boolean
  sticker_autolabel_enabled: boolean
  sticker_catalog_probability: number
  sticker_label_retry_forever: boolean
  llm_stream_enabled: boolean
  chat_voice_probability: number
  tts_style_default: string
  bush_enabled: boolean
  bush_allowed_users: string
  order_tools_enabled: boolean
}

export interface ConfigPatch {
  app_id?: string
  app_secret?: string
  llm_base_url?: string
  llm_model?: string
  llm_api_key?: string
  owner_openid?: string
  allow_groups?: string
  allow_private?: string
  master_enabled?: boolean
  trial_mode?: boolean
  sticker_collect_enabled?: boolean
  memory_extract_enabled?: boolean
  voice_enabled?: boolean
  voice_voice?: string
  voice_rate?: string
  image_gen_enabled?: boolean
  image_gen_base_url?: string
  image_gen_model?: string
  image_gen_size?: string
  group_admin_enabled?: boolean
  forbidden_words?: string
  group_punish_mode?: string
  mute_duration_secs?: number
  mute_cooldown_secs?: number
  quiet_enabled?: boolean
  quiet_start?: string
  quiet_end?: string
  sticker_catalog_enabled?: boolean
  sticker_autolabel_enabled?: boolean
  sticker_catalog_probability?: number
  sticker_label_retry_forever?: boolean
  llm_stream_enabled?: boolean
  chat_voice_probability?: number
  tts_style_default?: string
  bush_enabled?: boolean
  bush_allowed_users?: string
  order_tools_enabled?: boolean
}

export interface AccessLogEntry {
  t: string
  decision: string
  chat_id: string
  sender: string
  reason: string
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  let resp: Response
  try {
    resp = await fetch(`/api${path}`, init)
  } catch (e) {
    toast(`请求失败：${String(e)}`, false)
    throw e
  }
  if (!resp.ok) {
    let msg = `HTTP ${resp.status}`
    try {
      const text = await resp.text()
      if (text) msg = text.slice(0, 200)
    } catch { /* 忽略读取失败 */ }
    toast(msg, false)
    throw new Error(msg)
  }
  return resp.json() as Promise<T>
}

export function getState(): Promise<AppState> {
  return request<AppState>('/state')
}

export function getConfig(): Promise<ConfigView> {
  return request<ConfigView>('/config')
}

export function putConfig(patch: ConfigPatch): Promise<ConfigView> {
  return request<ConfigView>('/config', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(patch),
  })
}

export interface LlmTestResult {
  ok: boolean
  model?: string
  latency_ms?: number
  reply_preview?: string
  error?: string
}

export function testLlm(): Promise<LlmTestResult> {
  return request<LlmTestResult>('/llm/test', { method: 'POST' })
}

export function getAccessLog(): Promise<{ entries: AccessLogEntry[] }> {
  return request<{ entries: AccessLogEntry[] }>('/access/log')
}

export function getPersona(): Promise<{ content: string }> {
  return request<{ content: string }>('/persona')
}

export function putPersona(content: string): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>('/persona', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ content }),
  })
}

// UI3o B2：人格多实例（数据根物理隔离；切换 = 写激活指针 + 重启生效，§8.3）
export interface PersonaItem {
  id: string
  active: boolean
  has_db: boolean
  modified?: number | null
}
export interface PersonaList {
  active: string
  base?: string
  items: PersonaItem[]
}
export function getPersonas(): Promise<PersonaList> {
  return request<PersonaList>('/personas')
}
export function createPersona(id: string, mode: 'fresh' | 'fork', forkFrom?: string): Promise<{ ok: boolean; id?: string; error?: string }> {
  return request<{ ok: boolean; id?: string; error?: string }>('/personas', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id, mode, fork_from: forkFrom }),
  })
}
export function activatePersona(id: string): Promise<{ ok: boolean; needs_restart?: boolean; error?: string }> {
  return request<{ ok: boolean; needs_restart?: boolean; error?: string }>(`/personas/${encodeURIComponent(id)}/activate`, {
    method: 'PUT',
  })
}
export function deletePersona(id: string): Promise<{ ok: boolean; error?: string }> {
  return request<{ ok: boolean; error?: string }>(`/personas/${encodeURIComponent(id)}`, {
    method: 'DELETE',
  })
}

export function getBoundary(): Promise<{ content: string }> {
  return request<{ content: string }>('/policy/boundary')
}

export function putBoundary(content: string): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>('/policy/boundary', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ content }),
  })
}

export function getCleaning(): Promise<{ content: string }> {
  return request<{ content: string }>('/policy/cleaning')
}

export function putCleaning(content: string): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>('/policy/cleaning', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ content }),
  })
}

export interface ModuleView {
  id: string
  name: string
  version: string
  description: string
  kind: 'builtin' | 'plugin'
  enabled: boolean
  state: string
  error_msg?: string
}

export function getModules(): Promise<{ modules: ModuleView[] }> {
  return request<{ modules: ModuleView[] }>('/modules')
}

export function putModuleEnabled(id: string, enabled: boolean): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/modules/${encodeURIComponent(id)}/enabled`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  })
}

export function rescanModules(): Promise<{ ok: boolean; modules: ModuleView[] }> {
  return request<{ ok: boolean; modules: ModuleView[] }>('/modules/rescan', { method: 'POST' })
}

export function reloadModule(id: string): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/modules/${encodeURIComponent(id)}/reload`, { method: 'POST' })
}

export interface StickerMeta {
  content_hash: string
  ext: string
  bytes: number
  chat_id: string
  sender: string
  first_seen: number
  use_count: number
  description?: string
}

export function getStickers(limit?: number, offset?: number): Promise<{ total: number; items: StickerMeta[] }> {
  const q = `limit=${limit ?? 50}&offset=${offset ?? 0}`
  return request<{ total: number; items: StickerMeta[] }>(`/stickers?${q}`)
}

export function deleteSticker(hash: string): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/stickers/${encodeURIComponent(hash)}`, { method: 'DELETE' })
}

export function deleteStickersBatch(hashes: string[]): Promise<{ ok: boolean; deleted: number }> {
  return request<{ ok: boolean; deleted: number }>('/stickers/delete_batch', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ hashes }),
  })
}

export function importStickers(items: Array<{ ext: string; data_b64: string }>): Promise<{ ok: boolean; imported: number; skipped: number }> {
  return request<{ ok: boolean; imported: number; skipped: number }>('/stickers/import', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ items }),
  })
}

export function stickersExportUrl(): string {
  return '/api/stickers/export'
}

export function stickerRawUrl(hash: string): string {
  return `/api/stickers/${encodeURIComponent(hash)}/raw`
}

export function describeSticker(hash: string): Promise<{ ok: boolean; description?: string }> {
  return request<{ ok: boolean; description?: string }>(`/stickers/${encodeURIComponent(hash)}/describe`, {
    method: 'POST',
  })
}

// ---------- 打标队列（U 轮） ----------

export interface LabelTaskRow {
  id: number
  hash: string
  status: 'pending' | 'running' | 'done' | 'failed' | 'skipped'
  attempts: number
  error: string
  created_at: number
  updated_at: number
  /** UI3r G1 §1.5：表情扩展名（LEFT JOIN stickers；无元数据行 = null） */
  ext: string | null
}

export function enqueueLabelQueue(hashes: string[]): Promise<{ ok: boolean; queued: number; skipped: number }> {
  return request<{ ok: boolean; queued: number; skipped: number }>('/stickers/label_queue', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ hashes }),
  })
}

export function enqueueLabelQueueMissing(): Promise<{ ok: boolean; queued: number; skipped: number }> {
  return request<{ ok: boolean; queued: number; skipped: number }>('/stickers/label_queue', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ missing: true }),
  })
}

export function getLabelQueue(): Promise<{
  ok: boolean
  pending: number
  running: number
  failed: number
  done: number
  skipped: number
  items: LabelTaskRow[]
}> {
  return request('/stickers/label_queue')
}

export function retryFailedLabels(): Promise<{ ok: boolean; requeued: number }> {
  return request<{ ok: boolean; requeued: number }>('/stickers/label_queue/retry_failed', { method: 'POST' })
}

export function deleteLabelItem(id: number): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/stickers/label_queue/${id}`, { method: 'DELETE' })
}

export function putStickerDescription(hash: string, description: string): Promise<{ ok: boolean; description: string }> {
  return request<{ ok: boolean; description: string }>(`/stickers/${encodeURIComponent(hash)}/description`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ description }),
  })
}

export function getLabelPrompt(): Promise<{ prompt: string; default: string; modified: boolean }> {
  return request<{ prompt: string; default: string; modified: boolean }>('/stickers/label_prompt')
}

export function putLabelPrompt(prompt: string): Promise<{ prompt: string; default: string; modified: boolean }> {
  return request<{ prompt: string; default: string; modified: boolean }>('/stickers/label_prompt', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ prompt }),
  })
}

// UI3p B6 §12.2：GIF 动图打标模式（compose 默认 3 帧拼图 / first 仅首帧 / skip 旧跳过语义）
export function getGifMode(): Promise<{ mode: string; default: string; options: { value: string; label: string }[] }> {
  return request('/stickers/gif_mode')
}
export function putGifMode(mode: string): Promise<{ ok: boolean; mode: string }> {
  return request('/stickers/gif_mode', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ mode }),
  })
}

export interface MemoryItem {
  id: number
  content: string
  chat_id: string
  weight: number
  created_at: number
  last_hit_at: number
  hit_count: number
}

export function getMemories(q?: string, limit = 50, offset = 0): Promise<{ total: number; count: number; items: MemoryItem[] }> {
  const params = new URLSearchParams({ limit: String(limit), offset: String(offset) })
  if (q) params.set('q', q)
  return request<{ total: number; count: number; items: MemoryItem[] }>(`/memories?${params}`)
}

// ---------- 记忆整理（做梦，AA 轮） ----------

export interface DreamLogRow {
  id: number
  chat_id: string
  status: 'done' | 'rejected' | 'skipped' | 'error'
  kept: number
  merged: number
  dropped: number
  detail: string
  created_at: number
}

export interface DreamStatus {
  last_at: number
  throttle_secs: number
  backups: string[]
  backup_dir: string
}

export function runMemoryDream(force = true): Promise<{ ok: boolean; groups: number; merged: number; dropped: number; rejected: number }> {
  return request<{ ok: boolean; groups: number; merged: number; dropped: number; rejected: number }>('/memory/dream', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ force }),
  })
}

export function getDreamLog(limit = 50): Promise<{ items: DreamLogRow[] }> {
  return request<{ items: DreamLogRow[] }>(`/memory/dream/log?limit=${limit}`)
}

export function getDreamStatus(): Promise<DreamStatus> {
  return request<DreamStatus>('/memory/dream/status')
}

export function addMemory(content: string): Promise<{ ok: boolean; error?: string }> {
  return request<{ ok: boolean; error?: string }>('/memory', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ content }),
  })
}

export function deleteMemory(id: number): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/memory/${id}`, { method: 'DELETE' })
}

// ---------- UI-3f §4：记忆编辑 + 做梦保护 ----------

// §4.1：行内编辑写回（清洗后入库；后端自动加入 dream 保护名单）
export function updateMemoryItem(id: number, content: string): Promise<{ ok: boolean; id: number }> {
  return request<{ ok: boolean; id: number }>('/memory/item', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id, content }),
  })
}

// §4.2：做梦保护名单（GET 全量 / DELETE 单项解除）
export function getMemoryProtected(): Promise<{ ids: number[] }> {
  return request<{ ids: number[] }>('/memory/protect')
}

export function deleteMemoryProtect(id: number): Promise<{ ok: boolean; removed: boolean }> {
  return request<{ ok: boolean; removed: boolean }>(`/memory/protect/${id}`, { method: 'DELETE' })
}

// UI-3g Z5：记忆主动保护（POST 添加；不存在 404；重复添加幂等 added=false）
export function addMemoryProtect(id: number): Promise<{ ok: boolean; id: number; added: boolean }> {
  return request<{ ok: boolean; id: number; added: boolean }>('/memory/protect', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ id }),
  })
}

export interface MoodState {
  valence: number
  energy: number
  descriptor: string
  updated_at: number
}

export function getMood(): Promise<MoodState> {
  return request<MoodState>('/mood')
}

export function putMood(valence: number, energy: number): Promise<MoodState> {
  return request<MoodState>('/mood', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ valence, energy }),
  })
}

export function resetMood(): Promise<MoodState> {
  return request<MoodState>('/mood/reset', { method: 'POST' })
}

// M3：心情历史点（append-only jsonl；v/e 双线 sparkline 数据源）
export interface MoodHistoryPoint {
  ts: number
  source: 'extract' | 'manual' | 'reset' | string
  valence: number
  energy: number
  label: string
}

export function getMoodHistory(limit = 200): Promise<{ items: MoodHistoryPoint[] }> {
  return request<{ items: MoodHistoryPoint[] }>(`/mood/history?limit=${limit}`)
}

export function getChatlogDates(): Promise<{ dates: string[] }> {
  return request<{ dates: string[] }>('/chatlog/dates')
}

export interface ChatlogQueryResult {
  date: string
  total: number
  rows: Array<Record<string, unknown>>
}

// UI-3f §3.1：chat_id 精确过滤 + offset 尾部游标（offset=0 省略 ≡ 原行为；加载更早 = offset += limit）。
export function getChatlog(date: string, limit?: number, chatId?: string, offset?: number): Promise<ChatlogQueryResult> {
  const params = new URLSearchParams({ date: encodeURIComponent(date) })
  if (limit !== undefined) params.set('limit', String(limit))
  if (chatId !== undefined && chatId !== '') params.set('chat_id', chatId)
  if (offset !== undefined && offset > 0) params.set('offset', String(offset))
  return request<ChatlogQueryResult>(`/chatlog?${params}`)
}

export function testVoice(text: string, style?: string): Promise<{ ok: boolean; bytes?: number; error?: string }> {
  const body: { text: string; style?: string } = { text }
  if (style && style.trim()) body.style = style.trim()
  return request<{ ok: boolean; bytes?: number; error?: string }>('/voice/test', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
}

export interface ProactiveQuota {
  chat_id: string
  month: string
  used: number
  limit: number
  remaining: number
  exhausted: boolean
}

export interface ProactiveEntry {
  id: number
  chat_id: string
  content: string
  status: string
  sent_at: number
}

export function getProactiveQuota(chatId: string): Promise<ProactiveQuota> {
  return request<ProactiveQuota>(`/proactive/quota?chat_id=${encodeURIComponent(chatId)}`)
}

export function sendProactive(chatId: string, content: string): Promise<{ ok: boolean; trial?: boolean; remaining?: number; error?: string }> {
  return request<{ ok: boolean; trial?: boolean; remaining?: number; error?: string }>('/proactive', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ chat_id: chatId, content }),
  })
}

export function getProactiveLog(limit = 50, offset = 0): Promise<{ total: number; items: ProactiveEntry[] }> {
  return request<{ total: number; items: ProactiveEntry[] }>(`/proactive/log?limit=${limit}&offset=${offset}`)
}

export interface PersonItem {
  id: number
  user_openid: string
  content: string
  weight: number
  created_at: number
  last_hit_at: number
  hit_count: number
}

export function getPersons(user?: string, q?: string, limit = 50, offset = 0): Promise<{ total: number; items: PersonItem[] }> {
  const params = new URLSearchParams({ limit: String(limit), offset: String(offset) })
  if (user) params.set('user', user)
  if (q) params.set('q', q)
  return request<{ total: number; items: PersonItem[] }>(`/persons?${params}`)
}

export function deletePerson(id: number): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/person/${id}`, { method: 'DELETE' })
}

export function testImage(prompt: string): Promise<{ ok: boolean; bytes?: number; error?: string }> {
  return request<{ ok: boolean; bytes?: number; error?: string }>('/image/test', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ prompt }),
  })
}

// ---------- UI-3e C1：会话别名 ----------
export interface ChatItem {
  chat_id: string
  kind: 'c2c' | 'group'
  alias: string
  source: 'manual' | 'auto' | 'default'
  last_ts: string
}

export function getChats(): Promise<{ items: ChatItem[] }> {
  return request<{ items: ChatItem[] }>('/chats')
}

export function putChatAlias(chatId: string, name: string): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>('/chats/alias', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ chat_id: chatId, name }),
  })
}

export function deleteChatAlias(chatId: string): Promise<{ ok: boolean; removed: boolean }> {
  return request<{ ok: boolean; removed: boolean }>('/chats/alias', {
    method: 'DELETE',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ chat_id: chatId }),
  })
}

export interface Provider {
  id: string
  name: string
  base_url: string
  api_key?: string
  has_api_key?: boolean
  context_window: number
  vision: boolean
  supports_image_gen: boolean
  supports_tts?: boolean
  models?: string[]
}

export interface ProviderBindings {
  llm: string
  image: string
  tts: string
  tts_voice?: string
  vision: string
  llm_model?: string
  image_model?: string
  vision_model?: string
}

export function getProviders(): Promise<{ items: Provider[] }> {
  return request<{ items: Provider[] }>('/providers')
}

export function saveProviders(items: Provider[]): Promise<{ ok: boolean; items: number }> {
  return request<{ ok: boolean; items: number }>('/providers', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ items }),
  })
}

export function getProviderBindings(): Promise<ProviderBindings> {
  return request<ProviderBindings>('/providers/bindings')
}

export function putProviderBindings(b: { llm?: string; image?: string; vision?: string; tts?: string; tts_voice?: string; llm_model?: string; image_model?: string; vision_model?: string }): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>('/providers/bindings', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(b),
  })
}

// UI3l Q1：错误响应新增 timeout/connect 布尔（供前端区分「首字节超时」与「连接失败」）
export interface ProviderTestResult {
  ok: boolean
  latency_ms?: number
  error?: string
  timeout?: boolean
  connect?: boolean
  /** UI3n B7：本次实际使用的探针模型（空 = 无 model 探测 / voices / 根路径） */
  probe_model?: string
}
// UI3n B7：可选探针模型；缺省 = 该供应商绑定模型（llm/image/vision slot）→ models[0]
export function testProvider(id: string, model?: string): Promise<ProviderTestResult> {
  const qs = model ? `?model=${encodeURIComponent(model)}` : ''
  return request<ProviderTestResult>(`/providers/${encodeURIComponent(id)}/test${qs}`, {
    method: 'POST',
  })
}

export function importProviders(items: Provider[]): Promise<{ ok: boolean; items: number }> {
  return request<{ ok: boolean; items: number }>('/providers/import', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ items }),
  })
}

export interface KeywordRule {
  id: number
  chat_id: string
  pattern: string
  reply: string
  enabled: boolean
  created_at: number
}

export interface ViolationEntry {
  id: number
  chat_id: string
  sender: string
  matched: string
  action: string
  acted_at: number
}

export function getKeywords(limit = 50, offset = 0): Promise<{ total: number; items: KeywordRule[] }> {
  return request<{ total: number; items: KeywordRule[] }>(`/keywords?limit=${limit}&offset=${offset}`)
}

export function addKeyword(pattern: string, reply: string): Promise<{ ok: boolean; id?: number; error?: string }> {
  return request<{ ok: boolean; id?: number; error?: string }>('/keywords', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ pattern, reply }),
  })
}

export function setKeywordEnabled(id: number, enabled: boolean): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/keywords/${id}/enabled`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  })
}

export function deleteKeyword(id: number): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/keywords/${id}`, { method: 'DELETE' })
}

export function getViolations(limit = 50, offset = 0): Promise<{ total: number; items: ViolationEntry[] }> {
  return request<{ total: number; items: ViolationEntry[] }>(`/violations?limit=${limit}&offset=${offset}`)
}

// ---------- 工具总线（Y 轮） ----------

export interface BushRule {
  id: number
  tokens: string
  note: string
  created_at: number
}

export interface ToolLogRow {
  id: number
  chat_id: string
  sender: string
  tool: string
  target: string
  allowed: boolean
  exit_code: number | null
  output: string
  created_at: number
  /** UI3n B3：whitelist（白名单逐字匹配）/ sudo（提权执行）；旧库缺省 whitelist */
  mode?: string
}

// UI3n B3：sudo 完全授权模式（高危；§9 设计——内存开关 + 加密落盘密码 + 确认口令 + 完整审计）
export interface SudoStatus {
  platform_supported: boolean
  enabled: boolean
  secret_stored: boolean
  pw_cached: boolean
  auth_failed: boolean
  enable_phrase: string
  disable_phrase: string
  fail_limit: number
}
export function getSudoStatus(): Promise<SudoStatus> {
  return request<SudoStatus>('/sudo')
}
export function sudoAction(
  action: 'enable' | 'unlock' | 'disable' | 'clear_secret',
  extra?: { master_password?: string; sudo_password?: string; phrase?: string },
): Promise<{ ok: boolean; enabled?: boolean; error?: string }> {
  return request<{ ok: boolean; enabled?: boolean; error?: string }>('/sudo', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ action, ...extra }),
  })
}

export function getBushRules(): Promise<{ items: BushRule[] }> {
  return request<{ items: BushRule[] }>('/tools/bush')
}

export function addBushRule(tokens: string, note: string): Promise<{ ok: boolean; id?: number; error?: string }> {
  return request<{ ok: boolean; id?: number; error?: string }>('/tools/bush', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ tokens, note }),
  })
}

export function deleteBushRule(id: number): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>(`/tools/bush/${id}`, { method: 'DELETE' })
}

export function getToolLog(limit = 50): Promise<{ items: ToolLogRow[] }> {
  return request<{ items: ToolLogRow[] }>(`/tools/log?limit=${limit}`)
}

export interface TemplateItem {
  key: string
  label: string
  value: string
  default: string
  modified: boolean
}

export function getTemplates(): Promise<{ items: TemplateItem[] }> {
  return request<{ items: TemplateItem[] }>('/templates')
}

export function putTemplate(key: string, value: string): Promise<TemplateItem> {
  return request<TemplateItem>('/templates', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ key, value }),
  })
}

// ---------- UI3p B4：文案一键生成（SSE）+ 草稿 ----------

export interface TextsDraftItem {
  key: string
  draft: string
}

export interface TextsGenerateItem {
  key: string
  index: number
  total: number
  draft?: string
  valid?: boolean
  error?: string
}

export interface TextsGenerateDone {
  generated: number
  invalid: number
  errors: number
  total: number
}

/// SSE 共享帧解析（axum 行格式 "event: name\ndata: ...\n\n"，帧以空行分隔）。
/// signal 中止（用户中断）→ 安静退出；其它错误抛出。
async function sseRead(
  resp: Response,
  onEvent: (event: string, data: string) => void,
  signal?: AbortSignal,
): Promise<void> {
  const reader = resp.body!.getReader()
  const decoder = new TextDecoder()
  let buf = ''
  try {
    for (;;) {
      const { done, value } = await reader.read()
      if (done) break
      buf += decoder.decode(value, { stream: true })
      for (;;) {
        const sep = buf.indexOf('\n\n')
        if (sep < 0) break
        const frame = buf.slice(0, sep)
        buf = buf.slice(sep + 2)
        let name = 'message'
        const dataLines: string[] = []
        for (const line of frame.split('\n')) {
          if (line.startsWith('event:')) name = line.slice(6).trim()
          else if (line.startsWith('data:')) dataLines.push(line.slice(5).trimStart())
        }
        onEvent(name, dataLines.join('\n'))
      }
    }
  } catch (e) {
    if (!signal?.aborted) throw e
  }
  if (signal?.aborted) {
    await reader.cancel().catch(() => { /* 连接已断 */ })
  }
}

/// 文案一键生成：POST /api/texts/generate（SSE，POST body 非 EventSource）。
/// keys 空 = 全量 29；LLM 未配置/单飞冲突/未知 key 的前置 400/409 → 以 key 为空的 item 事件回报 error。
/// signal 中断 = 提前收尾（后端 tx.send 失败即停，已生成的草稿保留在 kv）。
export async function textsGenerateStream(
  keys: string[] | null,
  onItem: (item: TextsGenerateItem) => void,
  onDone: (done: TextsGenerateDone) => void,
  signal?: AbortSignal,
): Promise<void> {
  let resp: Response
  try {
    resp = await fetch('/api/texts/generate', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'text/event-stream' },
      body: JSON.stringify({ keys: keys && keys.length ? keys : undefined }),
      signal,
    })
  } catch (e) {
    if (signal?.aborted) return
    onItem({ key: '', index: 0, total: 0, valid: false, error: `请求失败：${String(e)}` })
    return
  }
  if (!resp.ok || !resp.body) {
    let msg = `HTTP ${resp.status}`
    try {
      const j = await resp.json()
      if (j && j.error) msg = String(j.error)
    } catch { /* 非 JSON 错误体保留 HTTP 码 */ }
    onItem({ key: '', index: 0, total: 0, valid: false, error: msg })
    return
  }
  await sseRead(resp, (name, data) => {
    if (name === 'item') onItem(JSON.parse(data) as TextsGenerateItem)
    else if (name === 'done') onDone(JSON.parse(data) as TextsGenerateDone)
  }, signal)
}

export function getTextsDrafts(): Promise<{ items: TextsDraftItem[] }> {
  return request<{ items: TextsDraftItem[] }>('/texts/drafts')
}

export function deleteTextDraft(key: string): Promise<{ ok: boolean; error?: string }> {
  return request<{ ok: boolean; error?: string }>(`/texts/drafts/${encodeURIComponent(key)}`, { method: 'DELETE' })
}

// ---------- AI 娘人设（Z 轮） ----------

export interface PersonaProfile {
  version: string
  entry_point: string
  descriptor_tags: string[]
  preset_persona: string | null
  big_five: Record<'openness' | 'conscientiousness' | 'extraversion' | 'agreeableness' | 'neuroticism', number>
  interests: string[]
  values: string[]
  persona_card: { backstory: string; speech_style: string; catchphrase: string[]; first_message: string }
  mood_baseline: Record<string, number> | null
  visuals: Record<string, string> | null
}

export interface PersonaPresetItem {
  id: string
  preset_persona: string
  descriptor_tags: string[]
  summary: string
}

export function getPersonaProfile(): Promise<{ profile: PersonaProfile; compiled: string; persona_md: string }> {
  return request('/persona_profile')
}

export function putPersonaProfile(profile: PersonaProfile): Promise<{ ok: boolean; profile: PersonaProfile; compiled: string }> {
  return request('/persona_profile', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ profile }),
  })
}

export function previewPersonaProfile(profile: PersonaProfile): Promise<{ compiled: string }> {
  return request('/persona_profile/preview', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ profile }),
  })
}

export function applyPersonaProfile(): Promise<{ ok: boolean; persona_md: string; backed_up: boolean }> {
  return request('/persona_profile/apply', { method: 'POST' })
}

export function regeneratePersonaProfile(): Promise<{ draft: PersonaProfile['persona_card'] }> {
  return request('/persona_profile/regenerate', { method: 'POST' })
}

export function getPersonaPresets(): Promise<{ items: PersonaPresetItem[] }> {
  return request('/persona_presets')
}

export function loadPersonaPreset(id: string): Promise<{ ok: boolean; compiled: string }> {
  return request(`/persona_presets/${encodeURIComponent(id)}`, { method: 'POST' })
}

// ---------- 星图主题聚合（UI-3a 轮，形状由 UI-2 的 {nodes,links} 换为 {total,topics}） ----------

export interface StarTopic {
  label: string
  count: number
  chats: string[]
  samples: string[]
  color_index: number
}

export interface StarMap {
  total: number
  topics: StarTopic[]
}

export function getMemoryGraph(maxTopics = 12, chat?: string): Promise<StarMap> {
  const params = new URLSearchParams({ max_topics: String(maxTopics) })
  if (chat) params.set('chat', chat)
  return request<StarMap>(`/memory/graph?${params}`)
}

// ---------- 故事卡路线（UI-2 轮） ----------

export interface PersonaStoryDraft {
  descriptor_tags: string[]
  big_five: Record<'openness' | 'conscientiousness' | 'extraversion' | 'agreeableness' | 'neuroticism', number>
  persona_card: { backstory: string; speech_style: string; catchphrase: string[]; first_message: string }
}

export function storyPersonaProfile(story: string): Promise<{ draft: PersonaStoryDraft }> {
  return request<{ draft: PersonaStoryDraft }>('/persona_profile/story', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ story }),
  })
}

// ---------- 记忆提取作用域（UI-2 轮） ----------

export type ExtractScope = '' | 'owner_only'

export function getExtractScope(): Promise<{ scope: ExtractScope }> {
  return request<{ scope: ExtractScope }>('/memory/extract_scope')
}

export function putExtractScope(scope: ExtractScope): Promise<{ ok: boolean; scope: ExtractScope }> {
  return request<{ ok: boolean; scope: ExtractScope }>('/memory/extract_scope', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ scope }),
  })
}

// ---------- B 站凭据托管与健康检查（BI 轮） ----------

export interface BiliCredentialView {
  has_cookie: boolean
  last_check_at: number
  last_ok: boolean
  uname: string
  reason: string
}

export function getBiliCredential(): Promise<BiliCredentialView> {
  return request<BiliCredentialView>('/bili/credential')
}

export function setBiliCookie(cookie: string): Promise<{ ok: boolean; has_cookie: boolean }> {
  return request<{ ok: boolean; has_cookie: boolean }>('/bili/credential', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cookie }),
  })
}

export function clearBiliCookie(): Promise<{ ok: boolean; has_cookie: boolean }> {
  return setBiliCookie('')
}

export function checkBiliCredential(): Promise<{ ok: boolean; uname?: string; mid?: string; reason?: string }> {
  return request<{ ok: boolean; uname?: string; mid?: string; reason?: string }>('/bili/credential/check', {
    method: 'POST',
  })
}

// ---------- B 站写操作（UI3q B5：开关/限额/风控停写/审计） ----------

export interface BiliWriteCaps {
  comment: number
  like: number
  min_interval_secs: number
}

export interface BiliWriteRow {
  id: number
  ts: number
  action: string
  bvid: string
  uid: string
  chat_id: string
  status: string
  error: string
}

export interface BiliWriteView {
  enabled: boolean
  jct_present: boolean
  auto_stopped: string | null
  caps: BiliWriteCaps
  today_like: number
  today_comment: number
  last_ts: number
  log: BiliWriteRow[]
}

export function getBiliWrite(): Promise<BiliWriteView> {
  return request<BiliWriteView>('/bili/write')
}

export function putBiliWrite(body: { enabled?: boolean; caps?: BiliWriteCaps }): Promise<{ ok: boolean }> {
  return request<{ ok: boolean }>('/bili/write', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  })
}

export function getBiliWriteLog(limit = 50): Promise<{ items: BiliWriteRow[] }> {
  return request<{ items: BiliWriteRow[] }>(`/bili/write/log?limit=${limit}`)
}

// ---------- 监控与调试台（UI-1 轮） ----------

export interface TokenDayRow {
  date: string
  prompt: number
  completion: number
  calls: number
  no_usage_calls: number
}

export interface TokenCallerRow {
  caller: string
  prompt: number
  completion: number
  calls: number
}

export interface TokenTotalRow {
  prompt: number
  completion: number
  calls: number
}

export interface TokenSummary {
  daily: TokenDayRow[]
  by_caller: TokenCallerRow[]
  total: TokenTotalRow
}

export function getTokensSummary(days = 14): Promise<TokenSummary> {
  return request<TokenSummary>(`/tokens/summary?days=${days}`)
}

export function getTokensRecent(limit = 50): Promise<{ items: Array<Record<string, unknown>> }> {
  return request(`/tokens/recent?limit=${limit}`)
}

export interface MetricsView {
  rss_kb: number
  uptime_secs: number
  workers: number
  available_parallelism: number
  build_mode: string
  version: string
}

export function getMetrics(): Promise<MetricsView> {
  return request<MetricsView>('/metrics')
}

export interface VersionInfo {
  version: string
  sha: string
  built_at: string
}

// UI3k §3：关于抽屉版本信息（build.rs 编译期注入 GIT_SHA / BUILD_DATE）
export function getVersion(): Promise<VersionInfo> {
  return request<VersionInfo>('/version')
}

// UI3k §4：监听地址与端口（kv listen_cfg 优先级三态；改后需重启生效）+ 重启端点（失败 500 原进程继续服务）
export interface ListenSettingsView {
  effective: { bind: string; port: number }
  source: 'panel' | 'env' | 'default'
  cfg: { bind: string; port: number } | null
}

export function getListenSettings(): Promise<ListenSettingsView> {
  return request<ListenSettingsView>('/settings/listen')
}

export function putListenSettings(bind: string, port: number): Promise<{ ok: boolean; needs_restart: boolean }> {
  return request('/settings/listen', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ bind, port }),
  })
}

export function systemRestart(): Promise<{ ok: boolean; pid: number }> {
  return request('/system/restart', { method: 'POST' })
}

export function getLogDates(): Promise<{ dates: string[] }> {
  return request<{ dates: string[] }>('/logs/dates')
}

export interface LogsResult {
  date: string
  total_lines: number
  rows: string[]
}

/// offset = 从最新行向前的偏移（终端式上翻）；rows 新->旧。
export function getLogs(date: string, offset = 0, limit = 500): Promise<LogsResult> {
  return request<LogsResult>(
    `/logs?date=${encodeURIComponent(date)}&offset=${offset}&limit=${limit}`,
  )
}

export function downloadLogUrl(date: string): string {
  return `/api/logs/download?date=${encodeURIComponent(date)}`
}

export interface LogsDirView {
  dir: string
  needs_restart: boolean
}

export function getLogDir(): Promise<LogsDirView> {
  return request<LogsDirView>('/logs/dir')
}

export function putLogDir(dir: string): Promise<{ ok: boolean; needs_restart: boolean }> {
  return request('/logs/dir', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ dir }),
  })
}

export interface DebugDonePayload {
  bubbles: string[]
  markers: { stickers: number | null; voice: boolean; tool: string | null }
  usage: { prompt_tokens: number; completion_tokens: number; no_usage: boolean }
  sent: boolean
  chatlog: string
}

export type DebugSseEvent = 'status' | 'token' | 'stage' | 'done' | 'error'

/// 调试对话台：POST + fetch ReadableStream 手解 SSE 帧（需 POST body，非 EventSource）。
/// onEvent 逐事件回调；非 2xx（400/409 等前置拒绝）以 error 事件统一回报后 resolve。
export async function debugChatStream(
  text: string,
  chatId: string,
  realSend: boolean,
  onEvent: (event: DebugSseEvent, data: string) => void,
): Promise<void> {
  let resp: Response
  try {
    resp = await fetch('/api/debug/chat', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'text/event-stream' },
      body: JSON.stringify({ text, chat_id: chatId || undefined, real_send: realSend }),
    })
  } catch (e) {
    onEvent('error', JSON.stringify({ message: `请求失败：${String(e)}` }))
    return
  }
  if (!resp.ok || !resp.body) {
    let msg = `HTTP ${resp.status}`
    try {
      const j = await resp.json()
      if (j && j.error) msg = String(j.error)
    } catch { /* 非 JSON 错误体保留 HTTP 码 */ }
    onEvent('error', JSON.stringify({ message: msg }))
    return
  }
  const reader = resp.body.getReader()
  const decoder = new TextDecoder()
  let buf = ''
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    buf += decoder.decode(value, { stream: true })
    // 帧以空行分隔；axum 行格式 "event: name\ndata: ...\n\n"
    for (;;) {
      const sep = buf.indexOf('\n\n')
      if (sep < 0) break
      const frame = buf.slice(0, sep)
      buf = buf.slice(sep + 2)
      let name = 'message'
      const dataLines: string[] = []
      for (const line of frame.split('\n')) {
        if (line.startsWith('event:')) name = line.slice(6).trim()
        else if (line.startsWith('data:')) dataLines.push(line.slice(5).trimStart())
      }
      onEvent(name as DebugSseEvent, dataLines.join('\n'))
    }
  }
}
