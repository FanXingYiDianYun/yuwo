# Changelog

## [Unreleased]

### Added

- Bilibili write actions（B 站写操作：群内分享 B 站视频链接时，在硬上限内自动点赞/评论（§11 方案 A——复用既有链接解析路径，不新增调度器/轮询）；默认**关闭**（kv `bili_write_enabled`，关时仅读 kv 零触网零 LLM 零漂移）；限额 评论 ≤3/天 · 点赞 ≤10/天 · 任两写间隔 ≥30min（当日 0 点起 bili_write_log 聚合，可经面板限额参数调整，越界拒）；单事件至多一条写（优先评论——人格+心情→当前对话 LLM→出站清洗脱敏→截断 80 字，LLM 缺/非风控失败退点赞兜底）；凭据需完整 Cookie 含 `bili_jct`（CSRF；缺失面板禁用写功能 + 引导重贴）；风控 412/-352/-500/-101 自动停写（关开关 + 记原因，面板 banner 可恢复）；v13 迁移 `bili_write_log` 审计表（ts/action/bvid/uid/chat_id/status/error）；Bilibili write actions: when a Bilibili video link is shared in a group, auto-like/comment within hard caps (§11 route A — reuses the existing link-resolution path, no new scheduler/poller); **off by default** (kv `bili_write_enabled`; when off, only kv reads, zero network/zero LLM/zero drift); caps comment ≤3/day · like ≤10/day · any two writes ≥30min apart (aggregated from bili_write_log since local midnight, adjustable in the panel, out-of-range rejected); at most one write per event (comment preferred — persona+mood → active chat LLM → outbox-cleaning redaction → 80-char clamp; falls back to like when LLM absent or on non-risk failure); credential must be a full Cookie with `bili_jct` (CSRF; when missing the panel disables writes and prompts re-paste); risk codes 412/-352/-500/-101 auto-stop writing (switch off + reason recorded, panel banner to recover); v13 migration adds the `bili_write_log` audit table (ts/action/bvid/uid/chat_id/status/error)）
- Text one-click generation（文案一键生成：面板「预设文案」页新增「一键生成」——经当前对话模型逐条生成 29 条固定回复草稿（SSE 流式回写，单飞防并发烧 token，可随时中断，已生成草稿保留）；提示词含人格摘要前 600 字 + 记忆前 8 条 + 槽位 label/默认值/约束；出站清洗脱敏 + 草稿校验（1~500 字、禁裸出站标记 [[/]]/|||、未知占位符拒，仅 {count}/{minutes} 注册）；草稿落独立 kv 族 `tpl_draft.*`（不覆盖现有文案，采用 = 既有 PUT /templates 校验写回；草稿区逐条对比当前值/草稿，支持采用/重新生成/丢弃/全部采用）；Text one-click generation: a "Generate" button on the Texts panel drafts all 29 fixed replies via the active chat model (SSE, single-flight to prevent concurrent token burns, interruptible with generated drafts kept); prompts carry the persona summary (first 600 chars) + last 8 memories + slot label/default/constraints; output is leak-cleaned and validated (1–500 chars, no bare outbox markers [[/]]/|||, only registered placeholders {count}/{minutes}); drafts live in a separate `tpl_draft.*` kv family (never overwrite live text — adopting goes through the existing validated PUT /templates; the draft area diffs current vs draft with adopt/regen/discard/adopt-all)）
- GIF frame labeling（GIF 动图抽帧打标：表情打标队列不再恒拒 GIF——新增 `sticker_gif_label_mode`（compose 默认 / first / skip 三态，面板表情页设置卡可切；skip = 旧跳过语义）；compose = 等间隔取 3 帧（最长边 ≤448 Lanczos3 缩放）横向拼图编码 JPEG(q80) 送 vision（user content 插入帧序 note 项；note 空 = 原 2 项 content 逐字零漂移）；first = 仅首帧；纯 Rust image crate（gif/jpeg/png features，musl 静态无影响）；表情库行 ext==gif 显示「GIF」徽标；GIF frame labeling: sticker labeling no longer always skips GIFs — new `sticker_gif_label_mode` (compose default / first / skip; skip = legacy semantics, switchable in the panel); compose picks 3 evenly-spaced frames (max edge ≤448, Lanczos3), tiles them horizontally into a JPEG(q80) sent to vision (a frame-order note item is inserted into user content; empty note = byte-identical legacy 2-item content); first = leading frame only; pure-Rust image crate (gif/jpeg/png features, musl static unaffected); sticker rows with ext==gif show a "GIF" badge）
- Persona multi-instance（人格多实例：每人格一个独立数据根 `<base>/personas/<id>/`（db + 人格卡 + 策略 + 记忆 + 心情 + 日志物理隔离，§8 路线 C），`personas/active` 激活指针在打开任何库之前解析；旧单实例布局**零丢失迁移**（move 语义 + `.migrated` 审计标记，回滚 = 删 personas/ 目录）；fresh/fork 创建（fork = 整数据根复制快照）、切换 = 写指针 + 既有重启端点生效（新进程按指针重开数据根，内存会话清空）；`/api/personas` 列表/创建/激活/删除（激活中人格拒删）；面板人格页新增「实例」标签页（§8.4 一致性：跨人格记忆不串、fork 后互不影响，均有单测）；Persona multi-instance: each persona gets an isolated data root `<base>/personas/<id>/` (db + persona card + policies + memory + mood + logs, §8 route C); `personas/active` pointer resolved before any DB opens; legacy single-instance layout migrates with **zero data loss** (move semantics + `.migrated` audit marker, rollback = delete the personas/ dir); fresh/fork creation (fork = whole-root snapshot copy), switch = write pointer + existing restart endpoint (new process reopens the pointed root, in-memory sessions cleared); `/api/personas` list/create/activate/delete (active persona refuses deletion); panel gains a "Instances" tab on the persona page (cross-persona memory isolation & fork semantics covered by tests)）
- Provider test probe model（供应商测试探针模型可选：`POST /api/providers/{id}/test?model=` 指定探针模型，缺省 = 该供应商绑定模型（llm/image/vision slot 且绑定 model 非空）→ models[0]；响应回 probe_model 实际探针；面板供应商卡加「测试模型」下拉框（默认绑定/首模型，可手动改选，TTS 无模型供应商退回 voices 探测）（Provider test probe model: `POST /api/providers/{id}/test?model=` picks the probe model, default = bound model (llm/image/vision slot with non-empty binding model) → models[0]; response echoes probe_model; panel adds a per-card "test model" selector, defaulting to bound/first model, TTS providers without models fall back to voices probe）
- Sudo elevated mode（sudo 完全授权模式：工具页独立提权卡录入主口令 + sudo 密码（经 `sudo -S -k -v` 真验证）→ argon2id→XChaCha20-Poly1305 加密落盘 kv（KEK 不落盘、明文仅内存 zeroize 槽位）；开启后 owner/白名单私聊 bash 免白名单逐字匹配，红线（rm -rf 根/家、mkfs、dd of=/dev/*、fork 炸弹、关机/重启类）仍硬拒；每次重启默认关闭、QQ 固定口令 `#@停用提权@#` 一键停用、连续 3 次密码失效自动清密文并停用；重启后凭主口令「解锁」恢复；tool_log 增 mode 列（whitelist/sudo，v12 迁移）完整审计；仅 Linux 支持（Sudo elevated mode: dedicated panel card to record master passphrase + sudo password (validated via `sudo -S -k -v`) → encrypted at rest with argon2id → XChaCha20-Poly1305 in kv (KEK never stored; plaintext held only in zeroized memory slots); when active, owner/allowlist private bash bypasses verbatim whitelist matching while hard redlines (rm -rf /, mkfs, dd of=/dev/*, fork bomb, shutdown/reboot) remain rejected; off by default after every restart, QQ fixed phrase `#@停用提权@#` one-tap disable, auto-clear after 3 consecutive auth failures; "unlock" restores after restart via master passphrase; tool_log gains a mode column (whitelist/sudo, v12 migration) for full audit; Linux only）
- Token accounting（Token 记账：usage 采集入库、按日与调用方聚合、无 usage 端点按次计数；Token accounting: LLM usage captured into a v11 token_usage table, aggregated by day and caller, endpoints returning no usage counted by call instead）
- Terminal logs（终端式日志：按天轮转文件、保存路径可配、分页浏览与下载、JetBrains Mono；Terminal logs: daily-rotated tracing files with a configurable save directory, paginated browsing and download in a JetBrains Mono terminal-style panel）
- Debug chat console（调试对话台：与真实对话同管线的流式预览，默认试运行不发送，真实发送可开关；Debug chat console: an SSE streaming preview running the same pipeline as the real conversation, dry-run by default with no send and no history write, real sending behind an opt-in switch）
- Tool bus（工具总线：bash 安全壳（白名单逐字匹配/危险模式拒绝/审计日志）与 Order 工具（draw/sing/meme）经 [[bash:…]]/[[tool:…]] 标记两段式接入对话，结果回注后生成最终回复，默认关闭；Tool bus: a bash sandbox (verbatim whitelist match, dangerous-pattern rejection, audit log) plus Order tools (draw/sing/meme) invoked in-conversation via [[bash:…]]/[[tool:…]] markers — two-phase, results fed back before the final reply; off by default）
- AI-maid persona wizard（AI 娘向导：预设卡四张（DeepSeek/千问/GLM/Claude，CC BY-NC-SA 资产运行时读盘不嵌入）→ Big Five 滑条/标签/兴趣 → 纯函数编译器（5 档×5 维=25 句模板，零 LLM）实时预览人格卡文本 → 可选 LLM 重生成 personaCard 草稿（出站清洗脱敏）→ 应用前 persona.md 先备份 .bak；面板 /persona/wizard 骨架页 + 7 个 API 端点；Persona wizard: 4 preset cards (CC BY-NC-SA assets read from disk at runtime, never embedded) → Big Five sliders/tags/interests → pure-function compiler (5 bands × 5 dims = 25 template sentences, zero LLM) previews the persona card text live → optional LLM regeneration of the persona_card draft (leak-cleaned) → apply backs up persona.md to .bak first; panel /persona/wizard skeleton + 7 API endpoints）
- Memory consolidation（记忆整理（做梦）：服务启动触发与 24h 节流、面板手动强制、整理前备份轮换 5 份、按会话分组 LLM 去重/合并/保留时间、LLM 输出三重防丢校验（id 覆盖完整/删减限比/失败回滚，校验不过整组拒收保持原状）、dream_log 梦日志表与面板展示；Memory consolidation (dreaming): startup-triggered with 24h throttle plus manual force from the panel, rolling 5-file backup before each run, per-session LLM dedup/merge/keep, triple loss-guard on LLM output (full id coverage / drop-ratio floor / rollback on failure — any check rejects the whole group leaving memory untouched), dream_log table and panel view）
- Time awareness（时间感知：主对话 system 末尾注入当前时间行（含中文星期），记忆条目与人物记忆注入附相对时间短语（刚刚/N小时前/N天前/N个月前/超过一年）；Time awareness: the main conversation system gains a current-time line (with Chinese weekday), and memory / person-memory injected entries are prefixed with a relative-time phrase (just now / Nh ago / Nd ago / Nm ago / over a year)）
- Embeddable web assets（前端嵌入构建（--features embed-web）：web/dist 经 rust-embed 编译期嵌入二进制，发布单二进制、运行时零外部静态文件（SPA 兜底 + 内容类型映射 + 路径穿越免疫）；默认仍为磁盘托管低内存模式，嵌入模式为发布可选构建；Embeddable web assets: an optional --features embed-web build bakes web/dist into the binary at compile time via rust-embed (single binary to ship, no external static files at runtime, with SPA fallback / content-type mapping / traversal immunity); the default build remains the low-RAM disk-served mode）
- Memory dream single-flight（做梦整理并发保护：AppState 增加单飞锁（dream_gate），同一时刻至多一轮整理进行，启动自动触发与面板手动触发并发时后者直接跳过记 skipped；Memory dream single-flight: a per-process single-flight lock (dream_gate) ensures at most one consolidation run at a time — when the startup auto-run and a manual panel trigger race, the latter is skipped and logged）
- Bilibili credential health（B 站凭据托管：面板粘贴完整 Cookie 或仅 SESSDATA=…，脱敏存储于专用 kv（不入 Config、GET 永不回显、日志零明文）；手动健康检查经 nav 端点校验登录态，失效时面板红 banner + WARN 日志；可选凭据注入 B 站请求，未配置则出站与既往逐字节一致零漂移；Bilibili credential health: paste a full Cookie or just SESSDATA=… in the panel, stored desensitized in dedicated kv (not in Config, never echoed by GET, never logged in plaintext); a manual health check validates the login state via the nav endpoint, showing a red banner and WARN log on failure; the optional credential is injected into Bilibili requests, and when unset outbound requests stay byte-for-byte identical to before）

### Fixed

- 预设文案注册表补齐 29 项：Y 轮工具两段式 phase2 失败文案（tpl.tool.phase2fail）入注册表，面板/后端断言同步 28→29
- 语音出站剥离幻觉工具标记：概率语音气泡文本在语气剥离后追加 strip_all_tool_markers，兜住 LLM 在语音内容里误写的 [[tool:…]]/[[表情:…]] 标记不读进 TTS

## [0.1.0] - 2026-12-27

### Added

- 首次正式发布：发行包矩阵定稿——Linux 每架构 4 形态（glibc 磁盘 / glibc 内置 / musl 静态 磁盘 / musl 静态 内置）、Windows 与 macOS 每架构磁盘 / 内置（共 16 包，附 SHA256SUMS）；内置版 `--features embed-web` 单文件部署（First official release: final release matrix — Linux 4 forms per arch (glibc disk/embedded + musl static disk/embedded), Windows & macOS disk/embedded per arch (16 packages, SHA256SUMS); embedded builds `--features embed-web` are single-file）
- 发行包可执行文件统一命名 `yuwo`（Windows `yuwo.exe`）；包内布局：顶层目录 = 包名（去扩展名），磁盘版含 `web/dist/`、内置版不含（Packaged executable renamed `yuwo` / `yuwo.exe`; package layout: top-level dir == package name without extension, disk includes `web/dist/`, embedded does not）
- 磁盘版前端 dist 定位改为仅可执行文件同目录 `web/dist`（缺失启动失败并打印路径）；移除环境变量 `YUWO_WEB_DIR` 与上溯/cwd 兜底（Disk builds read only `web/dist` next to the executable; missing → startup failure with path printed; `YUWO_WEB_DIR` and ancestor/cwd fallbacks removed）
- Actions 升级至 Node 24 运行时：upload-artifact v7、download-artifact v7、action-gh-release v3（zero Node 20 deprecation warnings）
- Release 工作流：dispatch 只产目录 artifact 验收；tag v* 触发正式 Release（非 draft，正文 = notes-v0.1.0.md，16 包 + SHA256SUMS）（Release workflow: dispatch only produces artifacts; tag v* creates a formal Release）

## [0.2.0-beta.1] - 2026-12-02

### Added

- Person memory（人物记忆：按用户跨会话记忆、随提取自动记录、面板管理、注入当前用户后续对话）
- Long-term memory（长期记忆：每轮对话自动提取（最多 2 条，入库前过泄漏防护）、按会话存储、容量 3000 淘汰、/remember 手动添加、面板搜索/删除）
- Mood system（心情系统：全局单一状态，随对话更新并按半衰期向基线回归；注入 system 提示词）
- Voice messaging（语音：/voice 命令 Edge TTS 合成语音条、语音消息按官方转写进入对话）
- Proactive messaging（主动消息：面板"主动说一句"、月度配额管理器（每会话 4 条/自然月）、发送记录审计）
- Bilibili link preview（B站链接自动解析：视频信息与直播状态卡片、内置模块可开关）
- Image generation（生图：/draw 命令、OpenAI 兼容 images 端点（可独立配置或跟随模型端点）、提示词出站泄漏防护、面板测试按钮）
- Provider management aligned with CC-Switch（供应商管理对齐 CC-Switch：预设库与三类绑定完善、连通性测试、导入导出、解绑跟随链、绑定跨重启持久化）
- Group moderation（群管 v1：关键词规则自动回应、违禁词检测与处置（提醒/禁言面板可切）、违规记录、防误禁（主人豁免/冷却/官方普通成员限制））
- Sing command（翻唱 v1：/sing 命令，LLM 生成改编歌词、Edge TTS 分行念唱并发送语音条，歌词出站经泄漏防护，失败行降级文本）
- Custom reply templates（预设文案系统：28 处不走 AI 的固定回复面板可自定义，支持占位符 {count}/{minutes}，留空恢复默认，默认值与内置常量逐字一致零漂移）
- Group quiet hours（群聊安静时段：设定时间段内仅主人可唤醒，结束时间小于开始时间按跨天识别；非主人群消息不回复/不收集/不触发关键词与违禁词处置）
- Sticker library management（表情管理 v2：多选批量删除、导出/导入（base64 内联 JSON，无 zip 新依赖）、hash 去重（重复导入自动跳过））
- Sticker recognition & bot-picked stickers（表情识别：视觉供应商绑定与表情描述生成（面板单张/批量补全，至多 10 张/次，LLM 输出消毒防目录投毒）、带描述表情入 system 目录（至多 30 张）、机器人可经 [[表情:N]] 标记主动选一张表情发送（后端校验/剥离/连续发送）；Sticker description generation via bound vision provider (panel single/batch ≤10, sanitized LLM output), described stickers injected into system catalog (≤30), bot may pick one sticker per reply via [[表情:N]] markers (validated, stripped, sent)）
- Human-like pacing（人质感：默认人格卡附加「聊天节奏」段（一次一至三条短消息）、多气泡回复间隔随机 300~1200ms（替代固定 200ms）；Persona default gains a pacing section (1–3 short bubbles per turn), inter-bubble delay randomized 300~1200ms replacing the fixed 200ms）
- Background sticker labeling（表情打标后台化：SQLite v8 持久队列 label_queue、单 worker 串行消费（同一时刻至多 1 张）、429 二进制退避（2s 起步封顶 60s、连续 5 次放弃）、重启时 running 自动复位 pending（崩溃恢复）；队列面板（状态计数每 10s 轮询 + 最近 50 条明细 + 失败重排 + 待打标/失败行移除）、表情卡片「已标注」对号徽标、描述人工行内编辑（同过消毒，留空清除）、打标系统提示词面板可自定义（专用 kv sticker_label_prompt，worker 每次现读即时生效，留空恢复默认）；Background sticker labeling: SQLite v8 persistent label_queue, single serial worker with binary backoff on 429 (2s base, 60s cap, give up after 5), running tasks reset to pending on restart; queue panel (status counts polled every 10s + recent 50 rows + retry-failed + row removal), labeled badge on sticker cells, inline human description editing (sanitized, empty clears), customizable labeling system prompt (dedicated kv sticker_label_prompt, read live by worker, empty restores default)）
- Text-to-speech providers（TTS 多供应商：供应商可标注「支持TTS」，模型页 TTS 绑定可选内置 Edge TTS（默认）或第三方 breezeblue（OpenAI 兼容 /v1/text-to-speech/{voice_id}，xi-api-key 鉴权，speed 走 query 参数、body 仅 text）；音色 ID 面板可自定义（留空用默认音色），/voice 与 /sing 的 rate 档位（+0%/+10%/-5%/+15%）映射为 0.5~2.0 倍速；绑定漂移（供应商删除/未标注）自动回落内置，内置 Edge 路径零漂移；Multiple TTS providers: providers may be flagged supports_tts; the model page binds builtin Edge TTS (default) or a third-party breezeblue endpoint (xi-api-key auth, speed as query param, text-only body); custom voice id (empty = default voice); /voice & /sing rate presets map to 0.5–2.0× speed; stale bindings fall back to builtin with zero drift on the Edge path）
- Sticker labeling enhancements（打标增强三项：收集与导入自动入队 sticker_autolabel_enabled（仅新插入项触发，去重由队列保证）；表情目录注入概率 sticker_catalog_probability（0~100 默认 100，100 = 恒注入与既往行为零漂移，调低省目录 token 且更像真人偶尔不发）；429 永不放弃 sticker_label_retry_forever（开启后遇限流退避重试直到成功、单次封顶 60s，不再受 5 次上限约束；非 429 错误仍直接判失败）；Labeling enhancements: auto-enqueue newly collected/imported stickers (sticker_autolabel_enabled, new inserts only), catalog injection probability (sticker_catalog_probability 0–100, default 100 = zero drift, lower saves catalog tokens & feels more human), and retry-forever on rate limits (sticker_label_retry_forever: backoff until success with 60s cap, no 5-attempt ceiling; non-429 errors still fail fast)）
- Streaming replies（流式输出：LLM SSE 流式生成、气泡早发、失败自动回落，默认关闭；Streaming replies: LLM SSE streaming generation, early bubble delivery (first bubble sent as soon as its ||| segment completes, instead of after the full reply is generated), automatic fallback to non-streaming on start failure (no fallback after any bubble is sent, preventing duplicates); off by default via llm_stream_enabled, opt-in from the model page panel (experimental)）
- Voice reply bubbles（聊天语音气泡：按概率触发、LLM 以 [[语气:...]] 标记决定语气、失败自动降级文字；Voice reply bubbles: probability-triggered whole-reply voice bubble, LLM picks the tone via a [[语气:...]] marker, automatic text fallback on synth/upload/send failure; off by default via chat_voice_probability=0, configure on the voice page）
- TTS style instructions（语音风格指令：面板默认 + 测试可选 + 聊天语音标记优先，经 breezeblue instructions；TTS style instructions: a panel default plus per-test override plus chat-voice tone-marker priority, delivered via breezeblue instructions; builtin Edge TTS and unsupported endpoints ignore it）

### Changed

- Safety policy mapping updated（安全映射表更新：R11/R15 结构性等价落地说明）

### Removed

- Synchronous describe_missing endpoint（移除同步批量描述端点 POST /api/stickers/describe_missing：批量打标改走持久队列后台消费，面板请求不再阻塞；Removed the synchronous describe_missing endpoint: batch labeling now goes through the persistent background queue instead of a blocking panel request）

## [0.1.0-alpha.1] - 2026-11-20

### Added

- QQ official bot WebSocket gateway（QQ 官方机器人 WebSocket 网关：AccessToken 管理/心跳/Resume/错误码分类重连/防风暴护栏）
- Chat pipeline（聊天管线：会话管理/权限闸/被动回复窗口/OpenAI 兼容 LLM 层/拆条/本地 chatlog）
- Web admin panel（Web 管理面板：16 路由——概览/连接/模型/权限/日志/人格/安全/模块/表情库等，总开关/试运行安全默认）
- Persona & boundary externalized（人格卡与行为边界外置：面板可编辑、即时生效，附红线映射说明）
- Outbound cleaning（出站清洗：泄漏防护 + 自定义字面量/正则替换）
- Module kernel v1（模块内核 v1：内置前缀命令模块 + 子进程插件 stdio JSON-RPC 协议，崩溃隔离）
- Sticker library（表情库：会话图片自动收集 ≤5MB 去重、/meme 随机发送、面板浏览删除）
- Markdown messaging（Markdown 消息层：msg_type=2、失败降级纯文本、/about）

### Security

- Plugin entry path traversal protection（插件 entry 路径越界防护）；sticker collection restricted to authorized chats（表情收集限定于已授权会话）
