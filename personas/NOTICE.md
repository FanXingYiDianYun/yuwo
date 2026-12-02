# personas/ 资产许可与署名（NOTICE manifest）

## 源仓库与许可

- 源仓库：<https://github.com/lmy414/ai-chan-sheets>
- 采用时 HEAD commit：`110a3cd96e8944a1f4a60bc42f66a5525583a7ff`（2026-12-01）
- 源许可：CC BY-NC-SA 4.0（仅适用本仓库补全工作：设定图/ 的成品、提示词、
  生成记录、scripts/、README.md、README.en.md、版权与授权.md、docs/）
- 原始角色形象与设定：版权 © ZipZipPipe（https://space.bilibili.com/4168597）
  等原作者（详见源仓库 LICENSE 与「版权与授权.md」）
- 本目录资产以源 sheet 角色设定为蓝本，改为中文原创表达并结构化为
  PersonaProfile Schema v2 JSON（设定要点可引用，文本全部原创作答）
- 本目录依 CC BY-NC-SA 4.0 署名-非商业-相同方式共享，非商业用途
  （owner 已确认仅自用，不商用）

## Manifest：文件级映射

| 本仓库文件 | 源 sheet 路径 | 改编类型 |
|---|---|---|
| personas/presets/dsky.json | 设定图/03_DeepSeek娘_鲸鱼娘/（DeepSeek 娘·鲸鱼娘） | 中文化重写 + 结构化 |
| personas/presets/qwen.json | 设定图/05_通义千问娘_Qwen/（通义千问娘 Qwen） | 中文化重写 + 结构化 |
| personas/presets/glm.json | 设定图/01_智谱GLM娘_阔耳狐娘/（智谱 GLM 娘·阔耳狐娘） | 中文化重写 + 结构化 |
| personas/presets/claude.json | 设定图/11_Claude娘_Anthropic/（Claude 娘·橘发与菊花纹） | 中文化重写 + 结构化 |

## 边界声明

- 角色名称（DeepSeek 娘 / Qwen 大小姐 / GLM 娘 / Claude 大小姐）与基础
  设定要点源自源仓库的社群二创整理；本仓库不持有对应角色形象的版权，
  不声称对原始人设拥有权利。
- 除 Qwen（通义千问）官方认领「Qwen 大小姐」形象外，其余角色官方尚未认领，
  社区二创归属以源仓库及其原作者为准。
- `personas/presets/*.json` 仅作为运行时 JSON 素材由面板加载（路径解析
  运行时读取，不嵌入二进制）；分发与使用受本目录 CC BY-NC-SA 4.0 约束。