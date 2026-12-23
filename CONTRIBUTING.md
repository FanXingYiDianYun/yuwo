# 贡献指南

## 开发环境

- Rust stable（CI 用 `dtolnay/rust-toolchain@stable`）；Node 22 + pnpm（`web/package.json` 的 `packageManager`）。
- 后端：`server/` 下 `cargo build`（调试用 debug 即可；发布 `--release`）。
- 前端开发模式：`cd web && pnpm dev`（默认 5173），`/api` 经 vite 代理转发到后端：

  ```bash
  VITE_API_TARGET=http://127.0.0.1:8788 pnpm dev
  ```

  代理目标由 `VITE_API_TARGET`（或旧名 `YUWO_API_TARGET`）指定，见 `web/vite.config.ts`；前端 API 全为相对路径 `/api`，无硬编码端口。
- 前端生产构建：`cd web && pnpm install --frozen-lockfile && pnpm build`（含 `vue-tsc --noEmit` 类型检查，产物 `web/dist` 由后端静态托管）。

## 代码规范

- `cargo fmt --check` 必须通过；`cargo clippy` 零新警告（CI 为 `-D warnings`）。
- 前端 `vue-tsc` 零错（`pnpm build` 内联执行）。
- 新增依赖需先在 issue/PR 描述中讨论（许可与体积影响），默认零新依赖。
- 图标一律内联 SVG（stroke currentColor），不引入图标库。

## 提交约定

采用轮次任务书制（与现有历史一致）：`UI<轮次字母>[: T<任务号>]: 主题（细节短语用空格分隔）`，如 `UI3i T4: 工具页命令/参数分显（…）`。纯后端轮次用单字母前缀（`A`/`Q`/`L` 等历史轮次）。一次提交对应一个可验收任务，UI 改动提交注明视口与关键 DOM 断言。

## PR 流程

1. 分支：自 `main` 切出功能分支，不直接推 `main`。
2. 本地跑齐四件套：`cargo build` + `cargo clippy` + `cargo test`（基线 437 全绿）+ `cd web && pnpm build`。
3. 提 PR：CI（`.github/workflows/ci.yml`）green 后方可评审。
4. 评审通过后由维护者合并。

## 测试要求

- 新增后端行为须附 `#[test]` / `#[tokio::test]`（`server/src/` 对应模块），保持全量 `cargo test` 通过且不减少既有测试。
- 前端改动以 DOM 断言（eval 测量）为准，不依赖截图。
- UI 改动需维护者目视验收（DOM/样式测量 + 人工浏览）。

## 安全问题

安全漏洞**不要**走公开 issue / PR：按 [SECURITY.md](SECURITY.md) 的渠道报告。
