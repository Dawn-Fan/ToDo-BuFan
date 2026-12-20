//! 系统托盘（右下角通知区域）。
//!
//! ## 为什么要自己写
//! GPUI 0.3.9 没有任何 tray API —— 在 gpui-pre / gpui-base / gpui-kit 三个 crate
//! 里 grep `tray` 命中 0 个文件。想要「点关闭退到托盘」，只能自己调 Win32。
//! 这里用裸 `extern "system"` 声明而不是引入 `windows` crate：依赖树里已经有
//! 三个不同大版本的 `windows`，再加一个直接依赖容易顶出冲突，而用到的函数只有十几个。
//!
//! ## 线程模型
//! 托盘图标必须挂在一个能收消息的窗口上。主线程的消息循环归 GPUI 管，不能抢，
//! 所以这里开一条自己的线程，建一个 **message-only 窗口**（父窗口 = HWND_MESSAGE），
//! 跑独立的 `GetMessageW` 循环。窗口过程是无捕获的 `extern "system" fn`，
//! 通过两个 `AtomicBool` 把「要恢复」「要退出」传回主线程，由主线程的定时器轮询。
//!
//! ## 失败必须降级，不能静默隐藏
//! 最关键的一条纪律：**只有 `Shell_NotifyIconW` 真的返回成功，才允许隐藏主窗口**。
//! 否则图标没出来、窗口又藏了，用户就再也找不回来——那是死局，比没有托盘功能更糟。
//! `spawn()` 返回 `false` 时调用方必须退回「最小化」而不是隐藏。

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};

// ── Win32 基础类型 ────────────────────────────────────────
type HWND = isize;
type HINSTANCE = isize;
type HMENU = isize;
type HICON = isize;
type UINT = u32;
type DWORD = u32;
type LONG = i32;
type BOOL = i32;
type WPARAM = usize;
type LPARAM = isize;
type LPCWSTR = *const u16;

/// winuser.h 里是 `#define HWND_MESSAGE ((HWND) -3)` —— **负三**，不是三。
/// 写成 3 会被当成一个无效的父窗口句柄，CreateWindowExW 直接返回失败，
/// 而且失败点离错误原因很远（看起来像"注册成功但建窗失败"，毫无提示）。
const HWND_MESSAGE: HWND = -3isize;
const WM_USER: UINT = 0x0400;
const WM_TRAYICON: UINT = WM_USER + 1;
const WM_DESTROY: UINT = 0x0002;
const WM_LBUTTONDBLCLK: UINT = 0x0203;
const WM_RBUTTONUP: UINT = 0x0205;
const WM_CONTEXTMENU: UINT = 0x007B;
const WM_COMMAND: UINT = 0x0111;
const WM_CLOSE: UINT = 0x0010;
// 给主窗口设任务栏按钮图标：向窗口发 WM_SETICON，wParam 选大/小图标槽。
const WM_SETICON: UINT = 0x0080;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;

const SW_HIDE: INT = 0;
const SW_SHOW: INT = 5;
const SW_RESTORE: INT = 9;
type INT = i32;

const NIM_ADD: DWORD = 0x0000_0000;
const NIM_MODIFY: DWORD = 0x0000_0001;
const NIM_DELETE: DWORD = 0x0000_0002;
const NIM_SETVERSION: DWORD = 0x0000_0004;
const NIF_MESSAGE: UINT = 0x0000_0001;
const NIF_ICON: UINT = 0x0000_0002;
const NIF_TIP: UINT = 0x0000_0004;
const NIF_SHOWTIP: UINT = 0x0000_0080;
const NOTIFY_VERSION_4: UINT = 4;

const MF_STRING: UINT = 0x0000_0000;
const MF_SEPARATOR: UINT = 0x0000_0800;
const TPM_RETURNCMD: UINT = 0x0100;
const TPM_RIGHTBUTTON: UINT = 0x0002;

const LR_DEFAULTCOLOR: UINT = 0x0000_0000;
const IMAGE_ICON: UINT = 1;
const TRUE: BOOL = 1;

/// 托盘菜单项 id
const IDM_SHOW: usize = 0x1001;
const IDM_QUIT: usize = 0x1002;

/// 内嵌的托盘图标（32×32，方案 C 品牌蓝底白勾）。
/// 用文件而不是 `IDI_APPLICATION`：通用齿轮图标会让托盘里看起来像个系统组件。
static TRAY_ICO: &[u8] = include_bytes!("../assets/tray.ico");

/// 内嵌的应用主图标（多尺寸 16/24/32/48/64/128/256，全 32bpp）。
/// 用途与 `TRAY_ICO` 不同：这是**任务栏按钮**要用的品牌图标，托盘用 32 方图即可，
/// 任务栏大小槽分别取 48 与 16，交给 `make_icon_at` 按目录项挑最合适的尺寸。
static APP_ICO: &[u8] = include_bytes!("../assets/app.ico");

#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: LONG,
    y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Msg {
    hwnd: HWND,
    message: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    time: DWORD,
    pt: Point,
}

#[repr(C)]
#[allow(non_snake_case)]
struct WndClassexW {
    cbSize: UINT,
    style: UINT,
    lpfnWndProc: Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HINSTANCE,
    hIcon: HICON,
    hCursor: isize,
    hbrBackground: isize,
    lpszMenuName: LPCWSTR,
    lpszClassName: LPCWSTR,
    hIconSm: HICON,
}

type LRESULT = isize;

#[repr(C)]
#[allow(non_snake_case)]
#[derive(Clone, Copy)]
struct NotifyIconDataW {
    cb_size: DWORD,
    wnd: HWND,
    id: UINT,
    flags: UINT,
    callback_message: UINT,
    icon: HICON,
    tip: [u16; 64],
    state: DWORD,
    state_mask: DWORD,
    info: [u16; 256],
    timeout_or_version: UINT,
    info_title: [u16; 64],
    info_flags: DWORD,
    guid_item: [u8; 16],
    balloon_icon: HICON,
}

impl NotifyIconDataW {
    fn blank(wnd: HWND, icon: HICON) -> Self {
        Self {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as DWORD,
            wnd,
            id: 1,
            flags: 0,
            callback_message: WM_TRAYICON,
            icon,
            tip: [0; 64],
            state: 0,
            state_mask: 0,
            info: [0; 256],
            timeout_or_version: 0,
            info_title: [0; 64],
            info_flags: 0,
            guid_item: [0; 16],
            balloon_icon: 0,
        }
    }
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(cls: *const WndClassexW) -> u16;
    fn CreateWindowExW(
        ex_style: DWORD,
        class_name: LPCWSTR,
        window_name: LPCWSTR,
        style: DWORD,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: HMENU,
        instance: HINSTANCE,
        param: *mut std::ffi::c_void,
    ) -> HWND;
    fn DefWindowProcW(wnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT;
    fn GetMessageW(out: *mut Msg, wnd: HWND, filter_min: UINT, filter_max: UINT) -> BOOL;
    fn TranslateMessage(msg: *const Msg) -> BOOL;
    fn DispatchMessageW(msg: *const Msg) -> LRESULT;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(wnd: HWND) -> BOOL;
    fn ShowWindow(wnd: HWND, cmd: INT) -> BOOL;
    fn IsWindowVisible(wnd: HWND) -> BOOL;
    fn IsWindow(wnd: HWND) -> BOOL;
    fn SetForegroundWindow(wnd: HWND) -> BOOL;
    fn GetCursorPos(out: *mut Point) -> BOOL;
    fn CreatePopupMenu() -> HMENU;
    fn AppendMenuW(menu: HMENU, flags: UINT, id: usize, text: LPCWSTR) -> BOOL;
    fn TrackPopupMenu(
        menu: HMENU,
        flags: UINT,
        x: i32,
        y: i32,
        reserved: i32,
        owner: HWND,
        rect: *const std::ffi::c_void,
    ) -> BOOL;
    fn DestroyMenu(menu: HMENU) -> BOOL;
    fn EnumWindows(cb: extern "system" fn(HWND, LPARAM) -> BOOL, param: LPARAM) -> BOOL;
    fn GetWindowThreadProcessId(wnd: HWND, pid: *mut DWORD) -> DWORD;
    fn LoadImageW(
        instance: HINSTANCE,
        name: LPCWSTR,
        kind: UINT,
        cx: i32,
        cy: i32,
        flags: UINT,
    ) -> isize;
    fn SendMessageW(wnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT;
    fn SetWindowTextW(wnd: HWND, text: LPCWSTR) -> BOOL;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(message: DWORD, data: *const NotifyIconDataW) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateIconFromResourceEx(
        bits: *const u8,
        size: DWORD,
        icon: BOOL,
        version: DWORD,
        cx: i32,
        cy: i32,
        flags: UINT,
    ) -> HICON;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: LPCWSTR) -> HINSTANCE;
    fn GetLastError() -> DWORD;
}

// ── 跨线程信号 ────────────────────────────────────────────
static REQ_RESTORE: AtomicBool = AtomicBool::new(false);
static REQ_QUIT: AtomicBool = AtomicBool::new(false);
/// 托盘窗口句柄；0 表示没起来。窗口过程是无捕获 fn，只能靠静态量拿自己。
static TRAY_WND: AtomicUsize = AtomicUsize::new(0);
static TRAY_ICON: AtomicUsize = AtomicUsize::new(0);
/// 主窗口句柄缓存。找不到时为 0。
static MAIN_WND: AtomicUsize = AtomicUsize::new(0);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 从内嵌 .ico 造 HICON。
///
/// ICO 结构：ICONDIR(6) + 每张图一条 ICONDIRENTRY(16) + 各张图的位图数据。
/// **第一张图的数据偏移不是固定 22**——单图 ICO 碰巧是 22（6+16），
/// 多图 ICO 必须从目录项里读 `dwImageOffset`（字节 18~21）。
/// 换成多尺寸 ICO 之后还按 22 硬算，`CreateIconFromResourceEx` 拿到的是
/// 目录项而不是位图，返回 0，托盘就静默失灵 —— 测试先抓住了这一点。
unsafe fn make_icon() -> HICON {
    if TRAY_ICO.len() < 22 {
        return 0;
    }
    let count = u16::from_le_bytes([TRAY_ICO[4], TRAY_ICO[5]]) as usize;
    if count < 1 {
        return 0;
    }
    // 第一条目录项从字节 6 开始：dwBytesInRes 在 8..12，dwImageOffset 在 12..16
    let size = u32::from_le_bytes([TRAY_ICO[14], TRAY_ICO[15], TRAY_ICO[16], TRAY_ICO[17]]) as usize;
    let off = u32::from_le_bytes([TRAY_ICO[18], TRAY_ICO[19], TRAY_ICO[20], TRAY_ICO[21]]) as usize;
    if off == 0 || size == 0 || off + size > TRAY_ICO.len() {
        return 0;
    }
    let bits = TRAY_ICO.as_ptr().add(off);
    // 0x00030000 = 版本 3，是 API 要求的固定值
    CreateIconFromResourceEx(bits, size as DWORD, TRUE, 0x0003_0000, 32, 32, LR_DEFAULTCOLOR)
}

/// 从内嵌多尺寸 .ico 里挑一个最接近 `want` 的不大于它的位图，造 HICON。
///
/// 与 `make_icon`（只吃第一张、写死 32）不同：任务栏大小槽想要各自的尺寸，
/// 拿错尺寸会被系统拉伸发虚。目录项 bWidth==0 表示 256。若没有 `<= want` 的，
/// 退回第一张（最小的），至少不会返回 0。
unsafe fn make_icon_at(bytes: &[u8], want: i32) -> HICON {
    if bytes.len() < 22 {
        return 0;
    }
    let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
    if count < 1 {
        return 0;
    }
    let mut pick = 0usize;
    let mut best_w = -1i32;
    for i in 0..count {
        let base = 6 + 16 * i;
        if base + 16 > bytes.len() {
            break;
        }
        let bw = bytes[base] as i32;
        let bw = if bw == 0 { 256 } else { bw };
        if bw <= want && bw > best_w {
            best_w = bw;
            pick = i;
        }
    }
    let base = 6 + 16 * pick;
    let size =
        u32::from_le_bytes([bytes[base + 8], bytes[base + 9], bytes[base + 10], bytes[base + 11]])
            as usize;
    let off =
        u32::from_le_bytes([bytes[base + 12], bytes[base + 13], bytes[base + 14], bytes[base + 15]])
            as usize;
    if off == 0 || size == 0 || off + size > bytes.len() {
        return 0;
    }
    let bits = bytes.as_ptr().add(off);
    CreateIconFromResourceEx(bits, size as DWORD, TRUE, 0x0003_0000, want, want, LR_DEFAULTCOLOR)
}

/// 找到本进程自己的主窗口。
///
/// 不用 `FindWindowW(标题)`：标题是显示名，将来改名或多开就会找错窗口，
/// 而且找到别人的同名窗口会把别人的程序唤出来。按 PID 匹配才安全。
/// 回调签名必须是**安全**的 `extern "system" fn`（`EnumWindows` 的声明如此），
/// 不安全只能写在函数体里。
extern "system" fn enum_proc(wnd: HWND, pid: LPARAM) -> BOOL {
    unsafe {
        let mut wpid: DWORD = 0;
        GetWindowThreadProcessId(wnd, &mut wpid);
        if wpid as isize == pid {
            // 只认「当前可见」的顶层窗口，跳过 GPUI 可能创建的隐藏辅助窗口
            if IsWindowVisible(wnd) == TRUE {
                MAIN_WND.store(wnd as usize, Ordering::SeqCst);
                return 0; // 停止枚举
            }
        }
        1
    }
}

unsafe fn main_window() -> HWND {
    // 先信缓存。缓存里的窗口可能已经不可见——那正是我们藏起来的那个，
    // 只有在它还存在时才返回。用 IsWindowVisible 当筛选条件是个陷阱：
    // 窗口一藏起来就查不到，恢复功能自己把自己锁死了（上一版就是这个死局）。
    let cached = MAIN_WND.load(Ordering::SeqCst) as HWND;
    if cached != 0 && IsWindow(cached) == TRUE {
        return cached;
    }
    let pid = std::process::id() as LPARAM;
    EnumWindows(enum_proc, pid);
    MAIN_WND.load(Ordering::SeqCst) as HWND
}

unsafe extern "system" fn tray_wndproc(
    wnd: HWND,
    msg: UINT,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAYICON => {
            // 低位是鼠标消息（新版 shell），高位在旧版里也可能是图标事件
            let ev = (lp as u32) & 0xFFFF;
            match ev {
                WM_LBUTTONDBLCLK => {
                    REQ_RESTORE.store(true, Ordering::SeqCst);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    show_menu(wnd);
                }
                _ => {}
            }
            0
        }
        WM_COMMAND => {
            match wp {
                IDM_SHOW => REQ_RESTORE.store(true, Ordering::SeqCst),
                IDM_QUIT => REQ_QUIT.store(true, Ordering::SeqCst),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            let icon = TRAY_ICON.load(Ordering::SeqCst) as HICON;
            let mut d = NotifyIconDataW::blank(wnd, icon);
            d.flags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            Shell_NotifyIconW(NIM_DELETE, &d);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(wnd, msg, wp, lp),
    }
}

unsafe fn show_menu(wnd: HWND) {
    let menu = CreatePopupMenu();
    if menu == 0 {
        return;
    }
    let show = wide("显示主界面");
    let quit = wide("退出 Todo不烦");
    AppendMenuW(menu, MF_STRING, IDM_SHOW, show.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    AppendMenuW(menu, MF_STRING, IDM_QUIT, quit.as_ptr());

    let mut pt = Point { x: 0, y: 0 };
    GetCursorPos(&mut pt);
    // 文档要求的怪癖：不先把 owner 置前，菜单点外面不会自动关闭
    SetForegroundWindow(wnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        wnd,
        std::ptr::null(),
    );
    DestroyMenu(menu);
    match cmd as usize {
        IDM_SHOW => REQ_RESTORE.store(true, Ordering::SeqCst),
        IDM_QUIT => REQ_QUIT.store(true, Ordering::SeqCst),
        _ => {}
    }
}

/// 启动托盘线程。返回 `true` 表示图标**确实挂上了**。
///
/// 调用方必须把这个返回值当回事：`false` 时不能隐藏主窗口。
pub fn spawn() -> bool {
    // 已经在跑就直接报成功，避免重复注册出两个图标
    if TRAY_WND.load(Ordering::SeqCst) != 0 {
        return true;
    }
    let (tx, rx) = std::sync::mpsc::channel::<i32>();
    let started = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || {
            unsafe { run_loop(tx) };
        });
    if started.is_err() {
        LAST_FAIL.store(-9, Ordering::SeqCst);
        return false;
    }
    // 线程起不来或注册失败都不能让主线程卡住：给一个短超时兜底
    match rx.recv_timeout(std::time::Duration::from_secs(3)) {
        Ok(0) => true,
        Ok(code) => {
            LAST_FAIL.store(code, Ordering::SeqCst);
            false
        }
        Err(_) => {
            LAST_FAIL.store(-8, Ordering::SeqCst);
            false
        }
    }
}

/// 最近一次启动失败的阶段码，供设置面板提示用。
/// 0 成功 / -1 注册窗口类 / -2 建窗口 / -3 造图标 / -4 挂托盘 / -8 超时 / -9 起线程失败
static LAST_FAIL: AtomicI32 = AtomicI32::new(0);
/// 失败时的 Win32 错误码。只有 -2 这类需要它才能定位。
static LAST_ERR: AtomicUsize = AtomicUsize::new(0);

pub fn last_failure() -> i32 {
    LAST_FAIL.load(Ordering::SeqCst)
}

pub fn last_win32_error() -> usize {
    LAST_ERR.load(Ordering::SeqCst)
}

pub fn failure_hint(code: i32) -> &'static str {
    match code {
        0 => "托盘已就绪",
        -1 => "注册托盘窗口类失败",
        -2 => "创建托盘消息窗口失败",
        -3 => "内嵌图标加载失败",
        -4 => "Shell_NotifyIcon 注册被拒绝",
        -8 => "托盘线程未在 3 秒内应答",
        -9 => "无法创建托盘线程",
        _ => "托盘不可用",
    }
}

unsafe fn run_loop(tx: std::sync::mpsc::Sender<i32>) {
    let hinst = GetModuleHandleW(std::ptr::null());
    let class_name = wide("TodoBuFanTrayWindow");
    let cls = WndClassexW {
        cbSize: std::mem::size_of::<WndClassexW>() as UINT,
        style: 0,
        lpfnWndProc: Some(tray_wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: 0,
        hCursor: 0,
        hbrBackground: 0,
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: 0,
    };
    if RegisterClassExW(&cls) == 0 {
        let _ = tx.send(-1);
        return;
    }
    let wnd = CreateWindowExW(
        0,
        class_name.as_ptr(),
        wide("TodoBuFanTray").as_ptr(),
        0,
        0,
        0,
        0,
        0,
        HWND_MESSAGE,
        0,
        hinst,
        std::ptr::null_mut(),
    );
    if wnd == 0 {
        // 只发阶段码不够：CreateWindowExW 失败的原因全在 GetLastError 里，
        // 没有它就只能靠猜（我上一轮就是这么绕圈的）。
        LAST_ERR.store(GetLastError() as usize, Ordering::SeqCst);
        let _ = tx.send(-2);
        return;
    }
    TRAY_WND.store(wnd as usize, Ordering::SeqCst);

    let icon = make_icon();
    if icon == 0 {
        DestroyWindow(wnd);
        TRAY_WND.store(0, Ordering::SeqCst);
        let _ = tx.send(-3);
        return;
    }
    TRAY_ICON.store(icon as usize, Ordering::SeqCst);

    let mut d = NotifyIconDataW::blank(wnd, icon);
    d.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    let tip = wide("Todo不烦");
    for (i, c) in tip.iter().take(63).enumerate() {
        d.tip[i] = *c;
    }
    if Shell_NotifyIconW(NIM_ADD, &d) != TRUE {
        DestroyWindow(wnd);
        TRAY_WND.store(0, Ordering::SeqCst);
        let _ = tx.send(-4);
        return;
    }
    // 切到 4 版接口，否则新版 Windows 上只有右键有回调、左键双击收不到
    d.timeout_or_version = NOTIFY_VERSION_4;
    Shell_NotifyIconW(NIM_SETVERSION, &d);

    // 关键：成功信号必须在**进入消息循环之前**发。
    // 上一版把 `true` 放在 while 之后返回，而那个循环只在进程退出时才结束，
    // 于是主线程的 recv_timeout 永远超时 —— 托盘其实是好的，却被判成不可用。
    let _ = tx.send(0);

    let mut msg = std::mem::zeroed::<Msg>();
    while GetMessageW(&mut msg, 0, 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    TRAY_WND.store(0, Ordering::SeqCst);
}

/// 隐藏主窗口（程序继续在托盘里活着）。
///
/// 返回的是**验证过**的结果，不是调用返回值：`ShowWindow` 的返回值是「调用前是否可见」，
/// 拿它当成功判据是错的。隐藏后必须用 `IsWindowVisible` 复查一遍——
/// 万一没藏住却告诉调用方成功了，用户会看到窗口还在但行为已经按托盘模式走。
pub fn hide_main() -> bool {
    unsafe {
        let w = main_window();
        if w == 0 {
            return false;
        }
        ShowWindow(w, SW_HIDE);
        IsWindowVisible(w) != TRUE
    }
}

/// 消费「恢复窗口」请求。主线程定时器调用。
pub fn take_restore() -> bool {
    REQ_RESTORE.swap(false, Ordering::SeqCst)
}

/// 消费「退出」请求。主线程定时器调用。
pub fn take_quit() -> bool {
    REQ_QUIT.swap(false, Ordering::SeqCst)
}

/// 把主窗口叫回来并置前。
pub fn restore_main() {
    unsafe {
        let w = main_window();
        if w == 0 {
            return;
        }
        ShowWindow(w, SW_RESTORE);
        ShowWindow(w, SW_SHOW);
        SetForegroundWindow(w);
    }
}

/// 撤掉托盘图标。退出前调用，否则图标会留在通知区域变成僵尸，
/// 直到用户悬停触发一次「清理」才消失。
pub fn remove() {
    let wnd = TRAY_WND.load(Ordering::SeqCst) as HWND;
    let icon = TRAY_ICON.load(Ordering::SeqCst) as HICON;
    if wnd == 0 {
        return;
    }
    unsafe {
        let mut d = NotifyIconDataW::blank(wnd, icon);
        d.flags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        Shell_NotifyIconW(NIM_DELETE, &d);
    }
}

/// 给主窗口的任务栏按钮挂上品牌图标并写入标题文案。
///
/// GPUI 0.3.9 在 Windows 上没有窗口图标接口（`WindowOptions.icon` 注明「X11 only」），
/// 且它的窗口类用 `IDI_APPLICATION` 兜底，于是任务栏按钮显示的是系统通用图标；
/// 自绘标题栏（`appears_transparent`）不带 `WS_CAPTION`，任务栏悬停说明也可能落空。
/// 这里和托盘一样走裸 Win32：对主窗口句柄下 `WM_SETICON`（大 + 小槽）与 `SetWindowTextW`。
///
/// 返回是否**至少成功设了图标**。窗口尚未可见时 `main_window()` 返回 0，调用方应择机重试。
/// 刻意不 `DestroyIcon`——任务栏按钮要在整个进程生命周期里持有这两个 HICON。
pub fn set_taskbar_identity(title: &str) -> bool {
    unsafe {
        let w = main_window();
        if w == 0 {
            return false;
        }
        let big = make_icon_at(APP_ICO, 48);
        let small = make_icon_at(APP_ICO, 16);
        if big != 0 {
            SendMessageW(w, WM_SETICON, ICON_BIG, big as LPARAM);
        }
        if small != 0 {
            SendMessageW(w, WM_SETICON, ICON_SMALL, small as LPARAM);
        }
        // 标题无论图标成没成都要设：这是任务栏悬停文案，独立于图标。
        let t = wide(title);
        SetWindowTextW(w, t.as_ptr());
        big != 0 || small != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_struct_layout_is_pinned() {
        // Shell_NotifyIconW 靠 cbSize 判断结构版本，填错不会崩，
        // 而是**静默不显示图标** —— 最难查的一类失败。
        //
        // 848 = 逐字段相加：cbSize 4(+4 对齐) + hWnd 8 + uID 4 + uFlags 4
        //       + uCallbackMessage 4(+4) + hIcon 8 + szTip 128 + dwState 4
        //       + dwStateMask 4 + szInfo 512 + 版本联合 4 + szInfoTitle 128
        //       + dwInfoFlags 4 + GUID 16 + hBalloonIcon 8
        // 断言的是**布局**，不是从文档抄来的魔数：哪天有人加字段或改类型，
        // 这里会立刻红，而不是等托盘悄悄失灵。
        // 最终判据仍是运行时图标有没有出现（见 run_loop 的返回值处理）。
        assert_eq!(std::mem::size_of::<NotifyIconDataW>(), 848);
        // 每个字段的偏移也要钉住，光对总大小挡不住「两处互相抵消的错位」
        assert_eq!(std::mem::offset_of!(NotifyIconDataW, icon), 32);
        assert_eq!(std::mem::offset_of!(NotifyIconDataW, tip), 40);
        assert_eq!(std::mem::offset_of!(NotifyIconDataW, info), 176);
        assert_eq!(std::mem::offset_of!(NotifyIconDataW, balloon_icon), 840);
    }

    #[test]
    fn wndclass_layout_is_pinned() {
        // WNDCLASSEXW 的 cbSize 同样被 RegisterClassExW 校验。
        // 80 已与系统实测对齐（PowerShell Marshal.SizeOf 给出 80）。
        assert_eq!(std::mem::size_of::<WndClassexW>(), 80);
    }

    #[test]
    fn embedded_icon_header_is_valid() {
        assert!(TRAY_ICO.len() > 22, "ico 太小");
        // 保留字段必须为 0，类型必须是 1（图标），至少一张图
        assert_eq!(&TRAY_ICO[0..2], &[0, 0]);
        assert_eq!(TRAY_ICO[2], 1);
        assert_eq!(TRAY_ICO[3], 0);
        let count = u16::from_le_bytes([TRAY_ICO[4], TRAY_ICO[5]]) as usize;
        assert!(count >= 1, "至少要有一张图");
        assert!(count <= 16, "托盘用不到更多尺寸，多了说明生成脚本出了问题");

        // 逐条校验目录项：偏移不重叠、不越界。
        // make_icon() 用第一条的 dwImageOffset 取位图，这条错了托盘会静默失灵。
        let mut prev_end = 6 + 16 * count;
        for i in 0..count {
            let base = 6 + 16 * i;
            let size = u32::from_le_bytes([
                TRAY_ICO[base + 8],
                TRAY_ICO[base + 9],
                TRAY_ICO[base + 10],
                TRAY_ICO[base + 11],
            ]) as usize;
            let off = u32::from_le_bytes([
                TRAY_ICO[base + 12],
                TRAY_ICO[base + 13],
                TRAY_ICO[base + 14],
                TRAY_ICO[base + 15],
            ]) as usize;
            assert!(off >= prev_end, "第 {i} 张图的偏移落在前面的数据里");
            assert!(off + size <= TRAY_ICO.len(), "第 {i} 张图越界");
            prev_end = off + size;
            // 位深：32bpp 才带 alpha 通道，别的深度会糊成一团
            let bpp = u16::from_le_bytes([TRAY_ICO[base + 6], TRAY_ICO[base + 7]]);
            assert_eq!(bpp, 32, "第 {i} 张图位深应为 32");
        }
        // 第一条的偏移就是 make_icon() 取图的位置，必须紧跟在目录后面
        let first_off = u32::from_le_bytes([
            TRAY_ICO[18],
            TRAY_ICO[19],
            TRAY_ICO[20],
            TRAY_ICO[21],
        ]) as usize;
        assert_eq!(first_off, 6 + 16 * count);
    }

    #[test]
    fn signals_default_to_false_and_consume_once() {
        // take_* 用 swap 而不是 load+store：菜单连点两次不该触发两次退出
        assert!(!take_restore());
        REQ_RESTORE.store(true, Ordering::SeqCst);
        assert!(take_restore());
        assert!(!take_restore(), "消费后必须归位");
        REQ_QUIT.store(true, Ordering::SeqCst);
        assert!(take_quit());
        assert!(!take_quit());
    }
}
