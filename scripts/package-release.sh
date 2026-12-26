#!/usr/bin/env bash
# UI3k §5 打包脚本：把某目标的 release 二进制 + web/dist + 文档 组装成发布包。
# 白名单辅助脚本（仅 CI 调用；本地可自测 tar/zip 组装逻辑）。
#
# 用法:
#   scripts/package-release.sh <pkg-name> <target-triple> <version> <out-dir>
# 参数:
#   pkg-name     包目标名，如 linux-x86_64 / windows-x86_64（决定 zip 还是 tar.gz）
#   target-triple cargo target，如 x86_64-unknown-linux-gnu（定位二进制）
#   version      包版本号（tag 触发=tag 名去 v 前缀？不，直接用传入串；dispatch=短 SHA）
#   out-dir      产物输出目录（放 yuwo-<version>-<pkg-name>.{zip,tar.gz} 与 SHA256SUMS）
# 前置（cwd 为仓库根）:
#   server/target/<triple>/release/yuwo-server[.exe]  已构建
#   web/dist/  已存在
# 包内结构（UI-3m A2 定稿）:
#   yuwo-<version>-<pkg-name>/
#     yuwo[.exe]            （cargo 构建产物 yuwo-server 复制改名）
#     web/dist/...          （仅磁盘版；-embedded 后缀的内置版不含）
#     README.md README.en.md LICENSE SECURITY.md
# dist 定位说明: 磁盘版只读可执行文件同目录 web/dist（缺失启动失败并打印路径，无 env 选择项）；
#   pkg-name 以 -embedded 结尾 = 内置版（--features embed-web 构建，前端内嵌，无 web/dist）。
# 注：CI 的 release.yml 已内联打包逻辑（publish job 从目录 artifact 打 tar.gz/zip）；本脚本为本地辅助。

set -euo pipefail

if [ $# -ne 4 ]; then
  echo "usage: $0 <pkg-name> <target-triple> <version> <out-dir>" >&2
  exit 2
fi

PKG_NAME=$1
TRIPLE=$2
VERSION=$3
OUT_DIR=$4

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN_DIR="$ROOT/server/target/$TRIPLE/release"

if [[ $PKG_NAME == windows-* ]]; then
  BIN_SRC="$BIN_DIR/yuwo-server.exe"
  BIN_NAME="yuwo.exe"
  ARCHIVE_EXT="zip"
else
  BIN_SRC="$BIN_DIR/yuwo-server"
  BIN_NAME="yuwo"
  ARCHIVE_EXT="tar.gz"
fi

[ -f "$BIN_SRC" ] || { echo "ERR: $BIN_SRC 不存在（先 cargo build --release --locked --target $TRIPLE）" >&2; exit 1; }
[ -d "$ROOT/web/dist" ] || { echo "ERR: $ROOT/web/dist 不存在（先 pnpm build）" >&2; exit 1; }

PKG_ROOT="$ROOT/yuwo-$VERSION-$PKG_NAME"
rm -rf "$PKG_ROOT"
mkdir -p "$PKG_ROOT"

cp "$BIN_SRC" "$PKG_ROOT/$BIN_NAME"
[ "$BIN_NAME" = "yuwo" ] && chmod +x "$PKG_ROOT/$BIN_NAME"
if [[ "$PKG_NAME" != *-embedded ]]; then
  mkdir -p "$PKG_ROOT/web"
  cp -r "$ROOT/web/dist" "$PKG_ROOT/web/dist"
fi
cp "$ROOT/README.md" "$ROOT/README.en.md" "$ROOT/LICENSE" "$ROOT/SECURITY.md" "$PKG_ROOT/"

ARCHIVE="$OUT_DIR/yuwo-$VERSION-$PKG_NAME.$ARCHIVE_EXT"
mkdir -p "$OUT_DIR"
PKG_NAME_REL="yuwo-$VERSION-$PKG_NAME"
if [ "$ARCHIVE_EXT" = "zip" ]; then
  if command -v zip >/dev/null 2>&1; then
    (cd "$ROOT" && zip -qr "$ARCHIVE" "$PKG_NAME_REL")
  else
    # CI Windows 无 zip CLI 时的回退（此脚本在 bash 环境执行；无 zip 则报错提示）
    echo "ERR: 需要 zip CLI 打 Windows 包" >&2
    exit 1
  fi
else
  # 相对成员名（cd 到 ROOT 后传相对路径，保证 tar 成员名为 yuwo-<ver>-<pkg>/... 而非绝对路径）
  (cd "$ROOT" && tar -czf "$ARCHIVE" "$PKG_NAME_REL")
fi

# SHA256SUMS：相对 out-dir 路径
{
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$OUT_DIR" && sha256sum "$(basename "$ARCHIVE")")
  else
    # macOS: shasum -a 256
    (cd "$OUT_DIR" && shasum -a 256 "$(basename "$ARCHIVE")")
  fi
} > "$OUT_DIR/SHA256SUMS"

rm -rf "$PKG_ROOT"

echo "OK: $ARCHIVE"
cat "$OUT_DIR/SHA256SUMS"
