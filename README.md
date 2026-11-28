# yuwo · 鱼窝

以 QQ 官方 Bot API（WebSocket）为接入、纯 Rust 后端的模块化 AI 陪伴机器人。

状态：Beta——核心功能完整，API 与数据结构仍可能调整。

## 特性（当前阶段）

- [x] QQ 官方 Bot WebSocket 网关接入：Access Token 管理（到期自动刷新）、Gateway 状态机（Hello/Identify/心跳/Resume/自动重连/致命错误停机）
- [x] Rust 后端（tokio + axum）与 Vue3 Web 面板骨架
- [x] 翻唱 v1：/sing 命令，LLM 生成改编歌词、Edge TTS 分行念唱并发送语音条（无旋律，念唱形态）
- [x] 预设文案（28 处固定回复面板可自定义，占位符 {count}/{minutes}）
- [x] 安静时段（群聊对外静默）与表情库导入导出

## 预设文案

全部不走 AI 的固定回复（命令提示/降级文案/群管提醒与禁言等 28 站点）在面板「系统 → 预设文案」页可自定义：逐条编辑即时生效（无需重启），留空保存即恢复默认；占位符仅支持 {count}（表情库张数）与 {minutes}（禁言分钟数）。默认值与内置常量逐字一致，未自定义时行为零漂移。

## 安静时段与表情管理

- 安静时段（对外静默，群管页）：设定时间段内群里仅主人可唤醒机器人——非主人群消息不回复、不收集、不触发关键词与违禁词处置；结束时间小于开始时间时按跨天处理（如 23:00 至 06:00）。
- 表情管理 v2（表情库页）：多选批量删除、导出/导入（base64 内联 JSON，零新依赖、无 zip）、hash 去重（重复导入自动跳过）。

## 快速开始（开发）

前置：Rust（>=1.75）、Node.js（>=20）、pnpm。

```bash
# 后端
cd server
cp .env.example .env   # 填入你的 AppID / AppSecret
cargo run

# 前端
cd web
pnpm install
pnpm dev               # 代理到 http://127.0.0.1:8787
```

生产：`cd web && pnpm build`，产物在 `web/dist`，由 server 静态托管。

## 配置

| 环境变量 | 默认值 | 说明 |
|---|---|---|
| `YUWO_APP_ID` | （空） | QQ 开放平台机器人 AppID |
| `YUWO_APP_SECRET` | （空） | QQ 开放平台机器人 AppSecret，切勿泄露 |
| `YUWO_LISTEN` | `127.0.0.1:8787` | HTTP 面板监听地址 |
| `YUWO_DATA_DIR` | `./data` | 本地数据目录（SQLite 等） |
| `YUWO_LLM_BASE_URL` | `https://api.deepseek.com` | OpenAI 兼容端点；实现自动补 /v1 前缀（base 已以 /v1 结尾则直拼）；其他版本段端点暂不支持 |

> 面板保存的配置存储于本地 SQLite，**优先于 .env** 中的同名变量；总开关默认关、试运行默认开。在面板保存过配置后，.env 中对应字段不再生效（面板优先）。修改服务端口后，vite dev 代理目标用环境变量 YUWO_API_TARGET 同步。

## 表情库

- 目录：`data/stickers/<sha256>.<ext>`（png/jpg/gif/webp，单张 ≤5MB），索引存 SQLite。
- 收集：会话中的图片自动收集（面板可关）。
- 命令：`/meme` 随机发一张；`/meme list` 查看数量；面板可浏览与删除。

## 供应商管理

CC-Switch 式供应商管理：预设库（name/base_url/api_key，附上下文窗口、视觉模型、支持生图标注与模型名列表）+ 三类功能绑定（对话 / 生图 / TTS）。TTS 固定使用内置 Edge TTS 供应商（不可删除）。

- 连通性测试：每个供应商可单独测试（支持生图的走 images 端点，否则走 chat completions；15s 超时）。
- 绑定跟随链：生图端点解析顺序 = 绑定供应商 > 手动覆盖（image_gen_base_url）> 跟随对话端点；LLM 绑定跨重启持久化。
- 导入/导出：面板可导出 providers JSON（**含明文 api_key**，仅本机自用迁移，切勿外传）与导入恢复。
- 解绑：清空绑定即回落到手动覆盖或对话端点。

## 插件开发

目录布局：`data/modules/<plugin_id>/`，每插件一个文件夹：

```
data/modules/echo/
├─ module.json
└─ echo_plugin        # entry 可执行文件（相对本目录）
```

`module.json` 字段：

| 字段 | 说明 |
|---|---|
| `id` | 必须与目录名一致 |
| `name` / `version` / `description` | 展示信息 |
| `entry` | 可执行文件相对路径 |
| `enabled_by_default` | 无面板记录时的初始开关 |

协议（stdio 上的 JSON-RPC，每行一条）：`initialize`（3s 握手，回 `{"ok":true}`）、`on_message`（通知，params 含 chat_id/sender/text）、`pre_llm`（回 `{"result":{"inject":"…"}}`，3s 超时跳过）。崩溃不影响主进程，面板可手动重载；示例见 `server/src/bin/echo_plugin.rs`。

## 安全说明

- 面板 API 仅监听 `127.0.0.1`，当前无鉴权（后续版本评估口令）。
- AppSecret 与 LLM Key 存于本地 `.env` 与 SQLite（`data/` 目录），切勿将 `data/` 目录随仓库泄露。

## 路线图

- [x] WebSocket 网关接入
- [x] 会话与消息流转
- [x] 管理面板基础（概览/连接/模型/权限/日志/总开关/试运行）
- [x] 人格与行为边界（面板可编辑）
- [x] 出站清洗最小集与泄漏防护
- [x] 表情库（收集/浏览/随机发送）
- [x] 语音条 TTS（/voice 命令，Edge TTS 合成 mp3 语音条；语音消息按官方转写进入对话）
- [x] Markdown 消息
- [x] 长期记忆（自动提取/手动管理//remember）
- [x] 人物记忆（跨会话跟随用户）
- [x] 心情系统

- [x] 模块框架 v1（内置命令模块 + 子进程插件）
- [x] 语音条 TTS（/voice，Edge TTS 合成）
- [x] 主动消息（面板主动说一句 + 月度配额管理器）
- [x] B站只读（链接自动解析：视频/直播信息卡）
- [x] 生图（/draw，OpenAI 兼容端点）
- [x] 群管 v1（关键词回应 + 违禁词处置：提醒/禁言可切）
- [x] 翻唱 v1（/sing 念唱：LLM 歌词 + TTS 分行合成）
- [x] 预设文案（28 处固定回复面板可自定义，占位符 {count}/{minutes}）
- [x] 安静时段（群聊对外静默：时段内仅主人可唤醒，跨天识别）
- [x] 表情管理 v2（多选批量删除 + 导出/导入（base64 JSON）+ hash 去重）
- [ ] 模块系统（市场/自动下载/插件 command 能力）
- [ ] 管理面板全量页面

## 已知限制

- 翻唱为 TTS 念唱（无旋律），Edge TTS 端点区域风控时自动降级为文本歌词。

## 许可证

MIT
