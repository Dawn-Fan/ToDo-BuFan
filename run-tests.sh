#!/usr/bin/env bash
# 在沙盒中运行 dida-gpui 核心逻辑单元测试（无需系统 Rust / MSVC / 管理员权限）
# 用法：bash run-tests.sh
ROOT="$(cd "$(dirname "$0")/.." && pwd)/.toolchain"
export RUSTUP_HOME="$ROOT/rustup"
export CARGO_HOME="$ROOT/cargo"
MINGW_BIN="$ROOT/mingw-tools/mingw64/bin"
export PATH="$MINGW_BIN:$CARGO_HOME/bin:$PATH"
cd "$(dirname "$0")/../dida-core-test"
cargo +stable-x86_64-pc-windows-gnu test --target x86_64-pc-windows-gnu "$@"
