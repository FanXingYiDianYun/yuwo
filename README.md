# yuwo · 鱼窝

以 Rust 低资源占用（CPU/RAM）接入 QQ 官方开放平台（WebSocket）的模块化 AI 娘陪伴机器人——内置与自定义人格、多供应商语音/生图/识图、表情包识别与打标、Vue 3 管理面板。

![ci](https://github.com/FanXingYiDianYun/yuwo/actions/workflows/ci.yml/badge.svg)
![license](https://img.shields.io/badge/License-MIT-yellow.svg)
![rustc](https://img.shields.io/badge/rustc-stable-orange.svg)

**中文 | [English](README.en.md)**

> 仓库开源基线见 [CHANGELOG.md](CHANGELOG.md)。

## 它是什么

yuwo 是一个自托管 QQ 机器人：后端为单进程 Rust（tokio + axum），前端为 Vue 3 管理面板（axum 静态托管，同源部署）。机器人以人格驱动对话，附带心情系统、长期记忆、表情包收集与打标、语音合成、生图/识图、群管理（关键词、违禁词、安静时段）、工具总线（bash 白名单安全壳 + 对话内工具调用）等模块，全部可在面板内配置与观察。

## 能做什么

| 功能 | 一句说明 | 面板页面 |
| --- | --- | --- |
| 人格对话 | 外置人格卡即时生效 + 心情系统（半衰期回归） | 人格 / 心情 |
| 长期记忆 | 每轮自动提取入库，做梦机制去重整理 | 记忆库 |
| 表情包 | 会话图片自动收集 + 视觉模型打标（持久队列） | 表情库 |
| 语音 | Edge TTS + 多供应商绑定路由，风格指令 | 语音 |
| 生图 / 识图 | OpenAI 兼容端点绑定，/draw 与标记调用 | 生图 |
| 供应商管理 | 预设库 + 四类绑定 + 连通性测试 + 导入导出 | 模型接入 |
| 群管 | 关键词回应 / 违禁词处置 / 安静时段 | 群管 |
| 主动消息 | 月度配额内主动搭话 | 主动消息 |
| 工具总线 | bash 白名单逐字匹配 + 审计日志 | 工具 |
| 调试对话台 | 与真实对话同管线的流式预览（默认不发送） | 调试对话 |
| 观测 | Token 曲线 / 会话星图 / 日志 / 访问日志 | 仪表盘 / 星图 / 日志 |

功能来源：路由表 `web/src/router.ts` 与各后端模块（`server/src/`）。

## 截图

> 截图待维护者补充（建议 4 张：仪表盘 / 调试对话 / 星图 / 表情库，放置 `docs/screenshots/`）。

## 架构一览

单进程：QQ WebSocket 网关 → 聊天管线（人格 / 权限闸 / 记忆 / LLM / 出站清洗 / 拆条）→ 模块内核（内置 + 子进程插件）→ SQLite；面板为 axum 托管的 Vue 3 SPA，同源访问 `/api`。

```mermaid
flowchart LR
  "QQ 平台" --> "gateway"
  "gateway" --> "chat hub"
  "chat hub" --> "modules"
  "chat hub" --> "store"
  "web (Vue 3)" --> "axum /api + 静态托管"
  "axum /api + 静态托管" --> "store"
```

### 记忆如何工作

- **写入**：每轮对话后异步提取（LLM 按提示词产出 ≤2 条记忆 + ≤2 条人物印象，单条 ≤50 字、截断入库、过出站清洗），初值权重 1.0，容量上限 3000 条（超限按分数淘汰最旧最低）。
- **读取**：下次组上下文时取该会话最近 50 条，按 `score = 权重 / (1 + 距上次命中天数)` 降序注入前 8 条，并异步 bump 命中计数；命中只记录不额外加分。
- **做梦**：每日节流整理——按会话分组、剔除保护名单，LLM 输出合并/删除/保留动作，经「id 恰好覆盖 + 删减比例下限 + 全表备份回滚」三重防丢后才落库。
- **星图**：`/api/memory/graph` 纯读，对记忆做停用词/文档频率聚类成主题簇（每簇签名短语为组名），供面板绘制会话星图，不参与对话注入。

## 快速开始

### 方式一：下载发行包（免构建）

从 [Releases](https://github.com/FanXingYiDianYun/yuwo/releases) 下载对应平台的发行包（每版 16 包：Linux 每架构 4 形态，Windows / macOS 每架构 2 形态；Windows 为 .zip、其余 .tar.gz，均附 SHA256SUMS）。

**三种形态的适用场景**：

| 形态 | 适用场景 | 包名后缀 |
| --- | --- | --- |
| 磁盘版（默认） | 常规部署：可执行文件与 `web/dist/` 同目录（发行包已按此布局） | 无 |
| 内置版 | 单文件部署：前端已内嵌进可执行文件，不需要 `web/dist/` | `-embedded` |
| 静态版 | 旧版 Linux（glibc 较老）无法运行常规 Linux 包时；musl 静态链接（仅 Linux 提供） | `-static` |
| 静态内置版 | 旧版 Linux + 单文件（仅 Linux） | `-static-embedded` |

**三平台启动命令**：

```bash
# Linux（.tar.gz）
tar -xzf yuwo-v0.1.0-linux-x86_64.tar.gz && cd yuwo-v0.1.0-linux-x86_64
./yuwo                                   # 面板默认 http://127.0.0.1:8787

# macOS（.tar.gz；首次运行需移除隔离属性）
tar -xzf yuwo-v0.1.0-macos-aarch64.tar.gz && cd yuwo-v0.1.0-macos-aarch64
xattr -d com.apple.quarantine ./yuwo
./yuwo

# Windows（.zip）：解压后双击 yuwo.exe
```

数据目录默认 `./data`（`YUWO_DATA_DIR` 可改）。16 包清单与运行要求见 [notes-v0.1.0.md](notes-v0.1.0.md)。

### 方式二：从源码构建

环境要求：Rust stable（CI 工具链 `dtolnay/rust-toolchain@stable`）、Node 22、pnpm（`web/package.json` 的 `packageManager`）。QQ 开放平台机器人凭据（AppID / AppSecret）。

```bash
# 1. 克隆
git clone https://github.com/FanXingYiDianYun/yuwo && cd yuwo

# 2. 前端构建（后端默认从 web/dist 托管）
cd web && pnpm install --frozen-lockfile && pnpm build && cd ..

# 3. 配置（模板见 server/.env.example；.env 已被 .gitignore 排除，勿入库）
cd server && cp .env.example .env   # 填入 YUWO_APP_ID / YUWO_APP_SECRET
cd ..

# 4. 构建并启动后端（磁盘版要求可执行文件同目录下有 web/dist/；或加 --features embed-web 内嵌前端单文件）
cd server && cargo build
mkdir -p target/debug/web && ln -sfn "$(pwd)/../web/dist" target/debug/web/dist
./target/debug/yuwo-server   # 面板默认 127.0.0.1:8787
```

启动日志会打印实际监听地址。面板「连接」页可改 AppID/AppSecret（保存即写 kv，无需改 .env 重启；配置优先级 kv > 环境变量 > 默认值）。

首次配置（面板）：连接页填 AppID/AppSecret 并保存 → 总开关开启（试运行默认开，回复只落日志不实际发送）→ 模型接入页配置 LLM 供应商/直连并「测试连通」→ 访问权限页填主人 openid → 试运行验证后关闭试运行即正式回复。

上线说明（TODO(owner)：真实 QQ 凭据首配、试运行观察期与关闭试运行的判定，需 owner 在真实凭据环境执行，本轮演练以占位符止步于「需真实 QQ 凭据」屏，见执行报告 §5）。

## 配置

环境变量（完整定义见 `server/src/config.rs`，优先级：SQLite kv > 环境变量 > 默认值）：

| 变量 | 默认 | 说明 |
| --- | --- | --- |
| `YUWO_APP_ID` / `YUWO_APP_SECRET` | 空 | QQ 开放平台凭据（缺则网关 not_configured） |
| `YUWO_LISTEN` | `127.0.0.1:8787` | 面板监听地址 |
| `YUWO_BIND` / `YUWO_PORT` | `127.0.0.1` / 沿用 listen | 端口绑定解耦（UI-3c A16）；`YUWO_PORT=0` = 随机端口，`YUWO_BIND=0.0.0.0` = 远程访问 |
| `YUWO_DATA_DIR` | `./data` | 数据目录（`yuwo.db`、`logs/`、表情文件等） |
| `YUWO_LLM_BASE_URL` / `YUWO_LLM_API_KEY` / `YUWO_LLM_MODEL` | `https://api.deepseek.com` / 空 / `deepseek-chat` | 直连 LLM（供应商绑定时被覆盖） |
| `YUWO_OWNER_OPENID` / `YUWO_ALLOW_GROUPS` / `YUWO_ALLOW_PRIVATE` | 空 | 权限闸（空 = 全拒） |
| `YUWO_TOKIO_WORKERS` | 逻辑核数 | tokio worker 线程（1..=64） |
| `VITE_API_TARGET`（仅 dev） | `http://127.0.0.1:8788` | vite 开发代理目标（`web/vite.config.ts`） |

前端静态文件：磁盘版固定读取可执行文件同目录下的 `web/dist/`（缺失则启动失败并打印路径；不再支持环境变量指定）；内置版（`--features embed-web`）读编译期内嵌前端。

面板配置简介：几乎所有运行时开关（表情收集、记忆提取、语音、生图、群管、工具总线等）均可在面板保存，写入 SQLite kv 并在下次读取生效；凭据类（AppSecret、LLM key、供应商表）由面板写入 kv / providers 表，**本机明文落盘于 `data/yuwo.db`（SQLite），日志与 Debug 输出脱敏（仅长度）**。

远程访问与端口：面板默认仅监听 127.0.0.1；远程部署请用 `YUWO_BIND=0.0.0.0`（或置于反向代理后），端口占用时 `YUWO_PORT=0` 取随机端口（启动日志打印实际地址）。

### 监听地址与端口（面板配置 + 重启服务）

启动监听地址按三层优先级解析（高→低）：

1. **面板设置**（kv `listen_cfg`）：面板「权限」页「监听地址与端口」卡保存，**下次重启生效**；
2. **环境变量** `YUWO_BIND` / `YUWO_PORT`（UI-3c A16 语义不变：`YUWO_PORT=0` 随机端口、`YUWO_BIND=0.0.0.0` 远程访问；未设时整串沿用 `YUWO_LISTEN`/config.json 的 `listen_addr`）；
3. **默认** `127.0.0.1:8787`。

面板卡「保存」校验 bind（合法 IPv4 字面量 / `0.0.0.0` / `localhost`）与 port（0..=65535，0 = 随机端口），落库后需点「重启服务」才生效（确认框显示重启后访问地址；端口变更时提示更新书签）。重启端点先以 `setsid` 新进程组、原 args/env 拉起新进程并确认存活后才退出旧进程；**拉起失败返回 500 且原进程继续服务**（面板不会"重启到不可达"）。远程端口/地址变更时，请同步更新 dev 代理目标 `VITE_API_TARGET` 或反代指向。

## 常见问题

- **端口被占用**：启动失败日志会提示；设 `YUWO_PORT=0`（随机）或指定空闲端口；dev 代理目标随之前置 `VITE_API_TARGET`。
- **0.0.0.0 远程访问**：默认 `127.0.0.1` 仅本机；远程需 `YUWO_BIND=0.0.0.0` 并自行为面板加鉴权/反代（面板本身无内置鉴权，见 SECURITY.md）。
- **LLM 401 Token is invalid**：先「模型接入」页对供应商点「测试连通」；再核对供应商表 key 与绑定（绑定优先于直连 cfg）；最后到供应商控制台确认 key 未失效（历史实例：siliconflow key 失效，换 key 后恢复）。
- **QQ 网关连不上**：确认 AppID/AppSecret 有效、开放平台侧已配置回调/事件订阅；试运行模式（trial）下回复不实际发送。
- **表情打标一直 failed**：检查识图（vision）绑定供应商连通性与余额；打标为串行队列，429 会二进制退避。

## 参与贡献

开发环境、代码规范、提交约定、PR 流程与测试要求见 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 安全

漏洞报告渠道与范围说明见 [SECURITY.md](SECURITY.md)。请勿在公开 issue 提交安全漏洞。

## 许可证

代码：MIT（详见 [LICENSE](LICENSE)）。
预设人设资产（`personas/presets/*.json`）：CC BY-NC-SA 4.0（详见 [personas/LICENSE-ASSETS](personas/LICENSE-ASSETS)）——MIT 代码与 CC 资产目录边界分明。

## 致谢

- 上游依赖：tokio / axum / reqwest / rustls（网络与 TLS）、rusqlite（存储）、edge-tts-rust（内置 TTS）、vue 3 + echarts（面板）等，许可聚合见执行报告（直接依赖 26 个 crate，全树 306 个，MIT/Apache 系为主）。
- 预设人设资产：原作者 ZipZipPipe（ai-chan-sheets，CC BY-NC-SA 4.0）。
