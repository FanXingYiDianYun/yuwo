# yuwo · 鱼窝

以 Rust 低资源占用（CPU/RAM）接入 QQ 官方开放平台（WebSocket）的模块化 AI 娘陪伴机器人——内置与自定义人格、多供应商语音/生图/识图、表情包识别与打标、Vue 3 管理面板。

![version](https://img.shields.io/badge/version-0.2.0-beta.1-blue)
![license](https://img.shields.io/badge/License-MIT-yellow.svg)
![rustc](https://img.shields.io/badge/rustc-1.85%2B-orange.svg)
![tests](https://img.shields.io/github/actions/workflow/status/FanXingYiDianYun/yuwo/ci.yml?label=tests)
![stack](https://img.shields.io/badge/stack-Rust%20%7C%20Vue%203-blueviolet)

## 功能亮点

- **对话**：外置人格卡（面板可编辑、即时生效）、心情系统（随对话更新并按半衰期回归基线）、会话长期记忆（每轮自动提取、入库前过泄漏防护）、跨会话人物记忆、SSE 流式早发（首气泡提前送达，失败自动回落）、多气泡连发（间隔随机化人质感）、概率语音气泡（整条回复合成为语音条，模型以 `[[语气:...]]` 标记决定语气，失败自动降级文字）、表情包目录（模型经 `[[表情:N]]` 标记主动选发）
- **命令**：`/help` `/ping` `/echo` `/meme` `/about` `/remember` `/voice` `/sing` `/draw`
- **语音**：内置 Edge TTS + 第三方多供应商按绑定路由、语速档位映射 0.5~2.0 倍速、风格指令（`instructions`，优先级：模型语气标记 > 面板默认 > 空，不支持的端点自动忽略）、`/sing` 翻唱念唱（LLM 改编歌词 + TTS 分行合成）
- **供应商管理**：CC-Switch 式预设库 + 四类功能绑定（对话 / 生图 / 识图 / TTS）、逐供应商连通性测试、导入导出、绑定跨重启持久化
- **群管**：关键词自动回应、违禁词检测与处置（提醒 / 禁言面板可切）、违规记录、防误禁（主人豁免 / 冷却 / 官方普通成员限制）、安静时段（时段内群聊对外静默，仅主人可唤醒，跨天识别）
- **表情包**：会话图片自动收集（≤5MB、hash 去重）、视觉模型识别打标、SQLite 持久后台队列（单 worker 串行、429 二进制退避、可选永不放弃）、描述行内编辑、导出/导入（base64 内联 JSON，零新依赖）
- **管理面板**：Vue 3 + TypeScript，总开关 / 试运行 / 权限闸 / 访问日志 / 预设文案（29 处固定回复可自定义）/ 心情与记忆 / 主动消息月度配额 全可视化管理
- **AI 娘向导**（Z 轮）：预设卡（DeepSeek/千问/GLM/Claude 四张）→ Big Five 滑条 / 标签 / 兴趣 → 纯函数编译器实时预览人格卡文本（25 句分档模板，零 LLM）→ 可选项 LLM 重生成 personaCard 草稿（出站清洗脱敏）→ 应用时先备份 persona.md 为 .bak；预设资产运行时读盘（不嵌入二进制）
- **工具总线**（两段式：bash 安全壳白名单逐字匹配 + Order 应用工具对话内调用）：白名单精确放行、危险模式黑名单、执行截断 500 字 / 超时 10 秒 / 全程审计；`[[tool:…]]` 调用生图/翻唱/表情后结果回注再生成回复；默认全关零漂移
- **记忆整理（做梦）**（AA 轮）：服务启动触发（24h 节流）+ 面板"整理一次"强制；按会话分组经 LLM 去重/合并/保留时间，整理前自动备份最近 5 份，LLM 输出经三重防丢校验（id 覆盖完整/删减限比/失败回滚），任何校验不过该组保持原状；主对话 system 注入当前时间行、记忆条目附相对时间短语

## 架构

tokio + axum 单进程：QQ 官方 WebSocket 网关（Access Token 自动刷新 / 心跳 / Resume / 错误码分类重连 / 防风暴护栏）→ 聊天管线（会话管理 / 权限闸 / 被动回复窗口 / LLM / 出站清洗与泄漏防护 / 拆条 / 本地 chatlog）→ 模块内核（内置前缀命令 + 子进程插件 stdio JSON-RPC 协议，崩溃隔离）。状态统一落 SQLite（store v10，含表情打标持久队列、工具总线审计表与做梦梦日志表）；web 端为 axum 托管的 Vue 3 SPA（20 条路由，含 1 占位）。

模块清单：`gateway`（网关与凭据）/ `chat hub`（管线与语音·表情·工具分支）/ `modules`（插件协议）/ `store`（SQLite）/ `web`（axum + Vue 面板）。

## 快速开始

前置：QQ 开放平台机器人凭据（AppID / AppSecret）、Rust 1.85+、Node 18+ 与 pnpm。

```bash
# 1. 克隆
git clone https://github.com/FanXingYiDianYun/yuwo && cd yuwo

# 2. 配置（填入你的 AppID / AppSecret）
cd server && cp .env.example .env && cd ..

# 3. 构建前端并启动后端（面板默认监听 127.0.0.1:8787）
cd web && pnpm install && pnpm build
cd ../server && cargo run
```

首绑流程：打开面板 → 连接页总开关开启（试运行默认开，回复只落日志不实际发送）→ 模型页配置 LLM 端点或供应商预设并测试连通 → 权限页填入主人 openid 并放行目标群 → 试运行验证后关闭试运行即正式回复。

## 文档

- `docs/policies.md`：安全策略与红线说明（人格边界、出站清洗、泄漏防护、群管处置规则）
- `server/src/bin/echo_plugin.rs`：插件开发示例（stdio JSON-RPC，协议说明见 `plugins/README.md`）

## 已知限制

- 记忆整理（做梦）为**服务启动触发 + 24h 节流**（宿主机非 24h 在线，凌晨定时不可靠，故不做常驻定时）；面板"整理一次"可手动强制跳过节流。整理只作用于会话记忆表（memories），不触碰人物记忆。
- 做梦 LLM 整理依赖已配置 LLM；未配置时跳过并记 skipped，备份与节流照常。

## 声明

本项目基于 QQ 机器人开放平台官方 API 构建，仅用于个人学习与自用场景；请遵守平台规则与当地法律法规，消息能力受官方被动回复窗口与主动消息配额限制。

## License

代码：MIT（详见 [LICENSE](LICENSE)）。

预设人设资产（`personas/presets/*.json`）：CC BY-NC-SA 4.0（详见 [personas/LICENSE-ASSETS](personas/LICENSE-ASSETS) 与 [personas/NOTICE.md](personas/NOTICE.md)）——非商业使用、须署名（原作者 ZipZipPipe，源 ai-chan-sheets）、衍生须同许可。资产**不嵌入二进制**，运行时读盘；MIT 代码目录与 CC BY-NC-SA 资产目录边界分明。
