//! Windows 单实例锁。
//!
//! 目的：防止同一台机器上多开 Todo不烦——两个进程都读写**同一份** `todos.json`，
//! 会互相覆盖、造成数据混淆（尤其"关闭到任务栏"后进程还在，再双击又起一个）。
//!
//! 做法：创建一个命名互斥体（`CreateMutexW`）。第一个实例创建成功；第二个实例
//! 再创建同名互斥体时 `GetLastError()` 返回 `ERROR_ALREADY_EXISTS`，据此判定"已有实例"，
//! 弹一句提示后直接退出。互斥体句柄**故意不 CloseHandle**——进程存活期间一直持有，
//! 进程退出（含崩溃）由系统回收，不会残留死锁。
//!
//! 非 Windows 平台不限制（本项目只发 Windows，这里只是让 `cargo test` 等环境不误伤）。

/// 若检测到已有实例在运行：弹提示并结束当前进程。放在 `main()` 最前面调用。
pub fn ensure_single_instance() {
    #[cfg(target_os = "windows")]
    {
        if already_running() {
            show_already_running();
            std::process::exit(0);
        }
    }
}

/// 创建/探测命名互斥体。返回 true 表示"另一个实例已经持有它"。
#[cfg(target_os = "windows")]
fn already_running() -> bool {
    use std::ffi::c_void;

    const ERROR_ALREADY_EXISTS: u32 = 183;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(mutex_attributes: *const c_void, initial_owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    // `Local\` 前缀 = 仅在当前登录会话内唯一（不同用户各自可开一个，互不干扰）。
    // 名字固定即可；句柄不关闭 = 进程期间一直持有。Rust 字面量里反斜杠要写成 `\\`。
    let name: Vec<u16> = "Local\\TodoBuFan.SingleInstance.v1\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    // 创建失败（句柄为空）时**不误判为已运行**——宁可放行也别让人打不开软件。
    if handle.is_null() {
        return false;
    }
    // 句柄是有意的"泄漏"：原始指针没有 Drop，不调用 CloseHandle 就会一直被进程持有。
    let _ = handle;
    (unsafe { GetLastError() }) == ERROR_ALREADY_EXISTS
}

/// 第二个实例：告诉用户"已经在运行了"，然后由调用方退出。
#[cfg(target_os = "windows")]
fn show_already_running() {
    use std::ffi::c_void;

    const MB_OK: u32 = 0x0;
    const MB_ICONINFORMATION: u32 = 0x40;

    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
    }

    let text: Vec<u16> = "Todo不烦 已经在运行了（可能缩在右下角托盘里）。\n\
                          请勿重复启动——两个实例会读写同一份数据，容易造成混淆。\n\
                          如需重启，请先从托盘图标或任务栏退出当前实例。"
        .encode_utf16()
        .collect();
    let caption: Vec<u16> = "Todo不烦".encode_utf16().collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONINFORMATION);
    }
}

// 说明：这里刻意**不写单元测试**。`ensure_single_instance` 有进程级副作用
// （检测到已运行会弹框并 `process::exit`），在测试进程里调用会在"恰好有真实实例在跑"时
// 把整个测试可执行文件干掉。单实例行为改由真机手动验证（见 docs/TEST-CASES.md）。
