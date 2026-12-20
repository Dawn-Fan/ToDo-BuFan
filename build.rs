// build.rs — 把 assets/app.ico 作为“应用程序图标”嵌进 exe。
//
// 为什么要单独做：GPUI 建窗口时不设 WM_SETICON，Windows 于是回退用 exe 里第一个
// RT_GROUP_ICON 资源来画任务栏 / 资源管理器 / Alt-Tab 的图标。仓库里一直有
// assets/app.ico，但没人把它编进资源段，所以任务栏一直是系统默认图标。
//
// GNU 工具链的做法：用 windres 把一段 .rc（`1 ICON "app.ico"`）编成 COFF 目标文件，
// 再通过 `cargo:rustc-link-arg` 交给链接器，图标就进了 .rsrc 段。
//
// 纪律：windres 找不到、或 .rc 编译失败，一律**跳过**而不是让构建报错——图标是锦上添花，
// 不能因为它缺了就把整个发布卡住。跳过时打 cargo:warning，构建日志里看得见。

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");

    // 只在 Windows 目标上做（图标是 Windows 资源段概念）。
    let target = env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }

    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let ico = Path::new(&manifest).join("assets").join("app.ico");
    if !ico.exists() {
        println!("cargo:warning=assets/app.ico 不存在，跳过 exe 图标嵌入");
        return;
    }

    // 定位 windres：WINDRES 环境变量优先，其次 PATH 上的 windres.exe / windres。
    let windres = env::var("WINDRES")
        .ok()
        .filter(|p| Path::new(p).exists())
        .or_else(|| find_on_path("windres.exe").or_else(|| find_on_path("windres")));
    let Some(windres) = windres else {
        println!("cargo:warning=没找到 windres，跳过 exe 图标嵌入（装好 mingw 工具链后重编即可带上品牌图标）");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc = out_dir.join("appicon.rc");
    let obj = out_dir.join("appicon.o");

    // .rc 里用正斜杠绝对路径，规避 windres 对反斜杠转义与工作目录解析的歧义。
    let ico_fwd = ico.display().to_string().replace('\\', "/");
    let rc_text = format!("1 ICON \"{ico_fwd}\"\n");
    if std::fs::write(&rc, rc_text).is_err() {
        return;
    }

    let ok = Command::new(&windres)
        .arg("-i")
        .arg(&rc)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&obj)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if ok && obj.exists() {
        // 把编好的资源目标文件塞给链接器。
        println!("cargo:rustc-link-arg={}", obj.display());
    } else {
        println!("cargo:warning=windres 编译图标失败，跳过嵌入");
    }
}

fn find_on_path(exe: &str) -> Option<String> {
    let paths = env::var("PATH").ok()?;
    for dir in env::split_paths(&paths) {
        let cand = dir.join(exe);
        if cand.exists() {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}
