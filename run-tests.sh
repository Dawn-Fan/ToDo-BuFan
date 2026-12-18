#!/usr/bin/env bash
# 运行纯逻辑单元测试（无需系统 Rust / MSVC / 管理员权限）
# 用法：bash run-tests.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
tc="$root/.toolchain"
if [[ ! -x "$tc/cargo/bin/cargo.exe" ]]; then
  echo "✗ 未找到沙盒工具链：$tc" >&2
  echo "  本脚本依赖仓库同级的 .toolchain 便携 Rust（GNU 目标）。" >&2
  exit 1
fi

export RUSTUP_HOME="$tc/rustup"
export CARGO_HOME="$tc/cargo"
export PATH="$tc/mingw-tools/mingw64/bin:$CARGO_HOME/bin:$PATH"

cd "$(dirname "$0")/testkit"
cargo +stable-x86_64-pc-windows-gnu test --target x86_64-pc-windows-gnu "$@"
