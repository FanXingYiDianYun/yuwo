# 安全

## 支持范围

- 支持渠道针对 `main` 分支最新提交（及维护者发布的 tag）。旧版本请先升级再报告。
- 面板与后端为自托管组件，安全边界由部署者负责（网络暴露面、反向代理、主机加固）。

## 报告渠道

请使用 GitHub 私有漏洞报告（Private Vulnerability Reporting）提交：<https://github.com/FanXingYiDianYun/yuwo/security/advisories/new>。请勿在公开 issue / 讨论区报告安全漏洞。

## 请勿公开提交漏洞

安全漏洞**不要**以公开 issue / PR 形式提交——公开扩散会增加被利用窗口。请按上方渠道私密报告，维护者确认修复前请勿外泄。

## 当前安全相关事实（供读者评估部署风险）

- **面板无内置鉴权**：`/api` 与静态面板默认监听 `127.0.0.1`（仅本机）。暴露到局域网/公网（`YUWO_BIND=0.0.0.0` 或反代）时，部署者须自行加认证层（反代 basic-auth/OAuth 等）与访问控制。
- **bash 工具总线**：白名单逐字匹配 + 危险模式黑名单（shell 元字符/引号/特权命令名/≤8 token，见 `server/src/chat/tools.rs`），执行永不经 shell（预分词、stdin 置 null、10s 超时击杀）。风险面 = 放行条目本身；面板有「不会执行」徽标提示。
- **凭据落盘**：AppSecret / LLM key / 供应商 key 等由面板写入 SQLite kv / providers 表（`data/yuwo.db`，**明文**），日志与 Debug 输出脱敏（仅显示长度）。B 站 Cookie 存专用 kv 且 GET 永不回显。部署者应保护 `data/` 目录权限（如 `chmod 700`）。
- **出站泄漏防护**：LLM 回复经出站清洗（剥离工具/表情标记、防凭据泄漏）后才发送；人格卡应用前自动备份。

## 致谢

感谢负责任报告漏洞的贡献者。
