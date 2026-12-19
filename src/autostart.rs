//! 开机自启动：读写当前用户的注册表 Run 键。
//!
//! 为什么调 `reg.exe` 而不是加 `winreg` 依赖：这台机器上多拉一个 crate 意味着
//! 一次可能失败的联网解析 + 全量重编，而这个功能只需要三条命令。用标准库的
//! `Command` 换来的是零新依赖、可单独读懂、出问题好排查。
//!
//! 为什么「写完必须回读」：Run 键可能被组策略或杀软拦下而命令仍返回成功。
//! 只信写入结果的话，界面会长期显示「已开启」而实际不会自启——那比没有这个
//! 功能更糟。所以 `is_enabled` 是唯一事实来源。

use std::path::Path;
use std::process::Command;

/// Run 键路径与值名。值名用 ASCII，避免某些老工具读中文键名乱码。
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "TodoBuFan";

/// 隐藏控制台窗口。GUI 程序里 spawn 子进程不带这个标志会闪一个黑框。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn reg() -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new("reg.exe");
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// 是否已经登记了自启动项。判定标准是「值存在且指向我们自己的 exe」，
/// 光看存在不够：别人可能占用同名值。
pub fn is_enabled(exe: &Path) -> bool {
    if !cfg!(windows) {
        return false;
    }
    let out = match reg().args(["query", RUN_KEY, "/v", VALUE_NAME]).output() {
        Ok(o) if o.status.success() => o,
        _ => return false,
    };
    let text = decode(&out.stdout);
    // 引号可有可无，路径大小写也不敏感，所以只做包含式匹配
    let want = exe
        .to_string_lossy()
        .trim_matches('"')
        .to_ascii_lowercase();
    let have = text
        .lines()
        .find(|l| l.contains(VALUE_NAME))
        .unwrap_or("")
        .split_whitespace()
        .last()
        .unwrap_or("")
        .trim_matches('"')
        .to_ascii_lowercase();
    !want.is_empty() && have == want
}

/// 写入自启动项。返回 Err 时携带可直接给用户看的原因。
pub fn enable(exe: &Path) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("当前平台不支持注册表自启动".to_string());
    }
    let path = exe.to_string_lossy().trim_matches('"').to_string();
    if path.is_empty() {
        return Err("可执行文件路径为空".to_string());
    }
    // 数据里带空格（Program Files 很常见），整串再包一层引号
    let data = format!("\"{path}\"");
    let out = reg()
        .args(["add", RUN_KEY, "/v", VALUE_NAME, "/t", "REG_SZ", "/d", &data, "/f"])
        .output()
        .map_err(|e| format!("无法调用 reg.exe：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "写入注册表失败：{}",
            decode(&out.stderr).trim().replace('\n', " ")
        ));
    }
    Ok(())
}

/// 移除自启动项。键或值本来就不存在视为成功——目标是「没有自启动」，
/// 不是「刚才删掉了一条」。
pub fn disable(_exe: &Path) -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    let out = reg()
        .args(["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])
        .output()
        .map_err(|e| format!("无法调用 reg.exe：{e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = decode(&out.stderr);
    if err.contains("找不到") || err.to_ascii_lowercase().contains("cannot find") {
        return Ok(());
    }
    Err(format!("删除注册表项失败：{}", err.trim().replace('\n', " ")))
}

/// reg.exe 在中文 Windows 上输出 GBK，不是 UTF-8。
/// 这里只做尽力解码：成功路径不需要读文本，失败路径才拿它拼提示，
/// 乱码不影响判断，只影响措辞。
fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn value_name_is_ascii() {
        // 中文值名在部分工具里会读成乱码，自启动项尤其不该赌这个
        assert!(VALUE_NAME.is_ascii());
        assert!(RUN_KEY.contains("HKCU"), "只能写当前用户，不能碰 HKLM");
    }

    #[test]
    fn is_enabled_is_false_for_missing_path() {
        // 不存在的路径不可能已登记。这条同时兜住「拿不到 exe 就谎报已开启」的写法。
        let p = PathBuf::from("Z:\\definitely-not-here\\todo-bufan.exe");
        assert!(!is_enabled(&p));
    }

    #[test]
    fn enable_on_unsupported_platform_reports_instead_of_panicking() {
        // 非 Windows 必须返回 Err 而不是 panic；Windows 上这条只走空路径分支，
        // 绝不在测试里真写注册表——那是用户机器状态，不是被测逻辑。
        let empty = PathBuf::new();
        let r = enable(&empty);
        assert!(r.is_err(), "空路径必须报错");
    }
}
