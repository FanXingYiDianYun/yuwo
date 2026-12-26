# yuwo v0.1.0

首个正式版本。解压后运行 `yuwo`（Windows 为 `yuwo.exe`），面板默认 `http://127.0.0.1:8787`。

## 三种形态

| 形态 | 说明 | 适用场景 |
| --- | --- | --- |
| 磁盘版（无后缀） | 可执行文件 + 同目录 `web/dist/` | 常规部署，推荐默认 |
| 内置版（`-embedded`） | 前端已内嵌进可执行文件，不含 `web/dist/` | 单文件部署：只拷一个可执行文件 |
| 静态版（`-static`，仅 Linux） | musl 静态链接，无 glibc 依赖；与磁盘/内置组合为 `-static` / `-static-embedded` | 旧版 Linux（glibc 较老）无法运行常规 Linux 包时 |

磁盘版必须保持 `web/dist/` 与 `yuwo` 同目录（发行包已按此布局）；内置版无此要求。数据目录默认 `./data`（可用 `YUWO_DATA_DIR` 指定）。

## 下载表

| 文件名 | 平台 | 运行要求 |
| --- | --- | --- |
| `yuwo-v0.1.0-linux-x86_64.tar.gz` | Linux x86_64 | glibc ≥ 2.39（Ubuntu 24.04 基线） |
| `yuwo-v0.1.0-linux-x86_64-embedded.tar.gz` | Linux x86_64 | 同上（单文件） |
| `yuwo-v0.1.0-linux-x86_64-static.tar.gz` | Linux x86_64 | 任意 Linux（musl 静态，无 glibc 依赖） |
| `yuwo-v0.1.0-linux-x86_64-static-embedded.tar.gz` | Linux x86_64 | 同上（单文件） |
| `yuwo-v0.1.0-linux-aarch64.tar.gz` | Linux arm64 | glibc ≥ 2.39（Ubuntu 24.04 基线） |
| `yuwo-v0.1.0-linux-aarch64-embedded.tar.gz` | Linux arm64 | 同上（单文件） |
| `yuwo-v0.1.0-linux-aarch64-static.tar.gz` | Linux arm64 | 任意 Linux（musl 静态，无 glibc 依赖） |
| `yuwo-v0.1.0-linux-aarch64-static-embedded.tar.gz` | Linux arm64 | 同上（单文件） |
| `yuwo-v0.1.0-windows-x86_64.zip` | Windows x64 | Windows 10/11 x64 |
| `yuwo-v0.1.0-windows-x86_64-embedded.zip` | Windows x64 | 同上（单文件） |
| `yuwo-v0.1.0-windows-aarch64.zip` | Windows ARM64 | Windows 11 ARM64 |
| `yuwo-v0.1.0-windows-aarch64-embedded.zip` | Windows ARM64 | 同上（单文件） |
| `yuwo-v0.1.0-macos-x86_64.tar.gz` | macOS Intel | macOS 10.12+ |
| `yuwo-v0.1.0-macos-x86_64-embedded.tar.gz` | macOS Intel | 同上（单文件） |
| `yuwo-v0.1.0-macos-aarch64.tar.gz` | macOS Apple Silicon | macOS 11.0+ |
| `yuwo-v0.1.0-macos-aarch64-embedded.tar.gz` | macOS Apple Silicon | 同上（单文件） |

完整性校验：同目录 `SHA256SUMS`，`sha256sum -c SHA256SUMS`（Windows 可用 `Get-FileHash -Algorithm SHA256`）。

## 首次运行

- **Linux**：`tar -xzf yuwo-v0.1.0-linux-x86_64.tar.gz && cd yuwo-v0.1.0-linux-x86_64 && ./yuwo`
- **macOS**：`tar -xzf yuwo-v0.1.0-macos-aarch64.tar.gz && cd yuwo-v0.1.0-macos-aarch64 && xattr -d com.apple.quarantine ./yuwo && ./yuwo`
- **Windows**：解压 zip，双击 `yuwo.exe`（关闭窗口即停止；SmartScreen 提示时选「更多信息 → 仍要运行」）

## 数据目录

默认 `./data`（相对当前工作目录），可用环境变量 `YUWO_DATA_DIR` 改为绝对路径。首次启动会自动创建数据库与默认配置。

完整变更见 [CHANGELOG.md](CHANGELOG.md)。
