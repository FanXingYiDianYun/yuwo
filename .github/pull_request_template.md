# 改动说明

（一句话说清改了什么、为什么；关联 issue / 轮次任务书编号。）

## 自测清单

- [ ] 四件套本地全绿：`cargo build` + `cargo clippy`（零新警告）+ `cargo test`（基线不降）+ `cd web && pnpm build`
- [ ] 新增行为有测试；既有测试未删未合并
- [ ] 无明文凭据 / openid 进入 diff（`git diff` 自查）
- [ ] 文档同步（README / CONTRIBUTING / 变更涉及配置时）
- [ ] UI 改动附 DOM 断言（视口宽 + 关键元素 rect/class）或截图

## 风险与回滚

（影响面、配置项、是否破坏 kv/表结构；回滚方式。）
