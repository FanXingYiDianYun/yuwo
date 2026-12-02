# personas/ —— 内置人设资产目录

本目录存放 yuwo 的 AI 娘人设预设卡（由「创建 AI 娘」向导加载，可经 Big Five
编译器生成人格卡草稿，再应用到面板「人格」页的 persona.md）。

## 许可边界（重要）

- 仓库代码（server/、web/、文档与脚本）依 **MIT** 许可分发，详见根目录 LICENSE。
- 本目录及任何基于本目录内容的派生资产（预设卡 JSON、改编后的角色设定表述、
  由其生成的 persona.md 草稿）依 **CC BY-NC-SA 4.0** 授权：**署名-非商业-相同
  方式共享**，仅限非商业用途（owner 已确认仅自用，不商用）。
- **二进制分发不改变资产许可**：即便以编译产物形式分发本软件，personas/ 资产
  仍按 CC BY-NC-SA 4.0 约束，不因 MIT 代码许可而稀释。
- 本目录资产**不嵌入二进制**：运行时按路径解析（env
  `YUWO_PERSONA_PRESETS_DIR` > 可执行文件上溯项目根 `personas/presets` >
  cwd 相对 `personas/presets`）读取 JSON 文件；分发本软件时须连同本目录一并
  保留（连同 LICENSE-ASSETS 与 NOTICE.md）。

## 引用与署名

- 源仓库：<https://github.com/lmy414/ai-chan-sheets>（CC BY-NC-SA 4.0）
- 原始角色形象与设定版权归原作者（ZipZipPipe 等），见 NOTICE.md。
- 使用本目录资产（含二次分发）时请保留 NOTICE.md 与 LICENSE-ASSETS。

## 文件

- `LICENSE-ASSETS`：资产许可声明（CC BY-NC-SA 4.0）。
- `NOTICE.md`：署名源、manifest（本目录文件 → 源 sheet 路径映射）、边界声明。
- `presets/dsky.json`：DeepSeek 娘（大肥鱼）预设卡。
- `presets/qwen.json`：通义千问（Qwen 大小姐）预设卡。
- `presets/glm.json`：智谱 GLM 娘预设卡。
- `presets/claude.json`：Claude 大小姐（橘发与菊花纹）预设卡。