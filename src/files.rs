//! 附件存储：把本地文件 / 目录复制进应用数据目录，并提供只读浏览能力。
//!
//! 设计要点：
//! - **复制而非引用**：附件落到 `<数据目录>/files/<附件ID>/<原文件名>`，
//!   原文件被移动或删除后附件依然可用；
//! - **按附件 ID 分目录**：不同附件即使同名也不会互相覆盖；
//! - **符号链接一律跳过**：递归复制目录时遇到软链接直接忽略，
//!   避免环状引用导致无限递归；
//! - **只读浏览**：目录只展开一层，不提供在附件内部增删改的能力，
//!   避免把应用变成一个可能写坏用户数据的文件管理器。
//!
//! 本模块不依赖 GPUI，全部逻辑可单元测试。

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::model::data_dir;

/// 附件类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AttachmentKind {
    /// 单个文件
    File,
    /// 目录（可展开浏览一层）
    Dir,
}

impl AttachmentKind {
    pub fn is_dir(self) -> bool {
        matches!(self, AttachmentKind::Dir)
    }
}

/// 一个附件的元数据。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Attachment {
    pub id: u64,
    /// 原始文件名（展示用）
    pub name: String,
    pub kind: AttachmentKind,
    /// 相对 [`files_root`] 的路径，形如 `12/季度报告.docx`
    pub rel: String,
    /// 字节数；目录为递归总大小
    #[serde(default)]
    pub size: u64,
    /// 导入时间（Unix 时间戳秒）
    #[serde(default)]
    pub added_at: i64,
    /// 导入时的原始绝对路径，仅用于展示来源
    #[serde(default)]
    pub source: String,
}

impl Attachment {
    /// 附件在磁盘上的绝对路径。
    pub fn path(&self) -> PathBuf {
        files_root().join(&self.rel)
    }

    /// 附件是否还在磁盘上。被外部删掉时返回 false。
    pub fn exists(&self) -> bool {
        self.path().exists()
    }

    pub fn icon_name(&self) -> &'static str {
        if self.kind.is_dir() {
            "folder"
        } else {
            "file-text"
        }
    }
}

/// 目录里的一个直接子项（只展开一层）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildEntry {
    pub name: String,
    pub is_dir: bool,
    /// 字节数；目录恒为 0
    pub size: u64,
}

/// 附件根目录：`<数据目录>/files`。目录不存在时会被创建。
pub fn files_root() -> PathBuf {
    let dir = data_dir().join("files");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// 复制单个文件或整棵目录树到 `dst`。返回写入的总字节数。
///
/// - `dst` 已存在时会先删掉再写，避免把旧内容与新内容混在一起；
/// - 符号链接（文件与目录）一律跳过，不会跟随，也不报错。
pub fn copy_into(src: &Path, dst: &Path) -> io::Result<u64> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "不支持符号链接",
        ));
    }

    if meta.is_file() {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        if dst.exists() {
            fs::remove_file(dst)?;
        }
        fs::copy(src, dst)?;
        return Ok(meta.len());
    }

    if !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "只支持普通文件或目录",
        ));
    }

    if dst.exists() {
        fs::remove_dir_all(dst)?;
    }
    fs::create_dir_all(dst)?;

    let mut total = 0u64;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let Ok(m) = fs::symlink_metadata(&from) else {
            continue;
        };
        if m.file_type().is_symlink() {
            continue;
        }
        let to = dst.join(entry.file_name());
        total += copy_into(&from, &to)?;
    }
    Ok(total)
}

/// 把 `src` 导入为 ID 为 `id` 的附件。`now` 为导入时间戳，便于测试。
///
/// 目标布局：`<files_root>/<id>/<src 的文件名>`。
pub fn import(src: &Path, id: u64, now: i64) -> io::Result<Attachment> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "不支持符号链接",
        ));
    }
    if !meta.is_file() && !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "只支持普通文件或目录",
        ));
    }

    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "无法识别文件名"))?;

    let kind = if meta.is_dir() {
        AttachmentKind::Dir
    } else {
        AttachmentKind::File
    };

    // 文件名里不会出现路径分隔符，但保险起见再过滤一次，避免写出 files_root
    let safe_name = name.replace(['/', '\\'], "_");
    let rel = format!("{id}/{safe_name}");
    let dst = files_root().join(&rel);

    let size = copy_into(src, &dst)?;

    Ok(Attachment {
        id,
        name: safe_name,
        kind,
        rel,
        size,
        added_at: now,
        source: src.to_string_lossy().to_string(),
    })
}

/// 删除附件在磁盘上的全部内容（`<files_root>/<id>/` 整棵目录）。
///
/// 元数据由调用方负责从清单 / 任务上移除；这里只管磁盘。
/// 附件已经不在磁盘上时视为成功（幂等）。
pub fn remove(att: &Attachment) -> io::Result<()> {
    let root = files_root();
    let dir = root.join(att.id.to_string());
    if !dir.starts_with(&root) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "附件路径越界",
        ));
    }
    if !dir.exists() {
        return Ok(());
    }
    fs::remove_dir_all(dir)
}

/// 列出目录型附件的直接子项：目录在前，同类按名称不区分大小写排序。
///
/// - 附件不是目录、已不存在或读不了时返回空列表；
/// - 符号链接会被跳过。
pub fn list_children(att: &Attachment) -> Vec<ChildEntry> {
    if !att.kind.is_dir() {
        return Vec::new();
    }
    list_children_of(&att.path())
}

/// 列出任意目录的直接子项，排序规则同 [`list_children`]。
/// 读不了（不存在、无权限）时返回空列表。
pub fn list_children_of(dir: &Path) -> Vec<ChildEntry> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<ChildEntry> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let meta = fs::symlink_metadata(&p).ok()?;
            if meta.file_type().is_symlink() {
                return None;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.is_empty() {
                return None;
            }
            Some(ChildEntry {
                name,
                is_dir: meta.is_dir(),
                size: if meta.is_file() { meta.len() } else { 0 },
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    out
}

/// 把字节数格式化成便于阅读的字符串（B / KB / MB / GB）。
pub fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else if bytes < GB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    }
}

/// 用系统默认程序打开路径。
///
/// - Windows: `explorer.exe <path>`（对文件会用关联程序打开，对目录会开资源管理器）
/// - macOS: `open <path>`
/// - Linux: `xdg-open <path>`
pub fn open_with_system(path: &Path) -> io::Result<()> {
    let program = if cfg!(target_os = "windows") {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(path).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 每个测试用独立临时目录，互不干扰。
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "bufan-files-test-{tag}-{}-{:?}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn format_size_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1024 * 1024), "1.0 MB");
        assert_eq!(format_size(1024 * 1024 * 1024 * 2), "2.00 GB");
    }

    #[test]
    fn copy_file_returns_size() {
        let tmp = TempDir::new("copyfile");
        let src = tmp.path().join("a.txt");
        fs::write(&src, b"hello").unwrap();
        let dst = tmp.path().join("out").join("a.txt");

        let n = copy_into(&src, &dst).unwrap();
        assert_eq!(n, 5);
        assert_eq!(fs::read(&dst).unwrap(), b"hello");
    }

    #[test]
    fn copy_dir_is_recursive() {
        let tmp = TempDir::new("copydir");
        let src = tmp.path().join("proj");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("root.txt"), b"12345").unwrap();
        fs::write(src.join("sub").join("deep.txt"), b"678").unwrap();

        let dst = tmp.path().join("out");
        let n = copy_into(&src, &dst).unwrap();
        assert_eq!(n, 8, "应统计整棵树的大小");
        assert_eq!(fs::read(dst.join("root.txt")).unwrap(), b"12345");
        assert_eq!(fs::read(dst.join("sub").join("deep.txt")).unwrap(), b"678");
    }

    #[test]
    fn copy_overwrites_existing_destination() {
        let tmp = TempDir::new("overwrite");
        let src = tmp.path().join("src").join("a.txt");
        fs::create_dir_all(src.parent().unwrap()).unwrap();
        fs::write(&src, b"new").unwrap();
        let dst = tmp.path().join("dst").join("a.txt");
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        fs::write(&dst, b"old-content-much-longer").unwrap();

        copy_into(&src, &dst).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
    }

    #[test]
    fn copy_dir_replaces_stale_tree() {
        let tmp = TempDir::new("staletree");
        let src = tmp.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("keep.txt"), b"k").unwrap();

        let dst = tmp.path().join("dst");
        fs::create_dir_all(&dst).unwrap();
        fs::write(dst.join("stale.txt"), b"stale").unwrap();

        copy_into(&src, &dst).unwrap();
        assert!(dst.join("keep.txt").exists());
        assert!(!dst.join("stale.txt").exists(), "旧内容应被整体清掉");
    }

    #[test]
    fn copy_missing_source_errors() {
        let tmp = TempDir::new("missing");
        let err = copy_into(&tmp.path().join("nope"), &tmp.path().join("out")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn dir_size_sums_tree() {
        let tmp = TempDir::new("dirsize");
        let src = tmp.path().join("d");
        fs::create_dir_all(src.join("x")).unwrap();
        fs::write(src.join("a"), vec![0u8; 10]).unwrap();
        fs::write(src.join("x").join("b"), vec![0u8; 25]).unwrap();
        // copy_into 返回的字节数就是整棵树的大小
        let dst = tmp.path().join("out");
        assert_eq!(copy_into(&src, &dst).unwrap(), 35);
    }

    #[test]
    fn attachment_kind_dir_flag() {
        assert!(AttachmentKind::Dir.is_dir());
        assert!(!AttachmentKind::File.is_dir());
    }

    #[test]
    fn attachment_rel_is_under_root() {
        let att = Attachment {
            id: 7,
            name: "x.txt".into(),
            kind: AttachmentKind::File,
            rel: "7/x.txt".into(),
            size: 1,
            added_at: 0,
            source: String::new(),
        };
        assert!(att.path().ends_with(std::path::Path::new("files").join("7").join("x.txt")));
        assert_eq!(att.icon_name(), "file-text");
    }

    #[test]
    fn dir_attachment_uses_folder_icon() {
        let att = Attachment {
            id: 8,
            name: "d".into(),
            kind: AttachmentKind::Dir,
            rel: "8/d".into(),
            size: 0,
            added_at: 0,
            source: String::new(),
        };
        assert_eq!(att.icon_name(), "folder");
    }

    #[test]
    fn attachment_serde_defaults_fill_missing_fields() {
        // 旧数据里如果只有 id/name/kind/rel，其余字段应能补齐
        let att: Attachment =
            serde_json::from_str(r#"{"id":1,"name":"a","kind":"File","rel":"1/a"}"#).unwrap();
        assert_eq!(att.size, 0);
        assert_eq!(att.added_at, 0);
        assert_eq!(att.source, "");
    }

    #[test]
    fn list_children_of_file_attachment_is_empty() {
        let att = Attachment {
            id: 1,
            name: "a".into(),
            kind: AttachmentKind::File,
            rel: "1/a".into(),
            size: 0,
            added_at: 0,
            source: String::new(),
        };
        assert!(list_children(&att).is_empty(), "文件型附件没有子项");
    }

    #[test]
    fn list_children_of_missing_attachment_is_empty() {
        let att = Attachment {
            id: 999_999_999,
            name: "gone".into(),
            kind: AttachmentKind::Dir,
            rel: "999999999/gone".into(),
            size: 0,
            added_at: 0,
            source: String::new(),
        };
        assert!(list_children(&att).is_empty());
    }

    #[test]
    fn list_children_sorts_dirs_first_then_name() {
        let tmp = TempDir::new("sortchildren");
        let root = tmp.path().join("d");
        fs::create_dir_all(root.join("zeta")).unwrap();
        fs::create_dir_all(root.join("Alpha")).unwrap();
        fs::write(root.join("b.txt"), b"22").unwrap();
        fs::write(root.join("A.txt"), b"1").unwrap();

        let kids = list_children_of(&root);
        let names: Vec<&str> = kids.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "zeta", "A.txt", "b.txt"]);
        assert!(kids[0].is_dir && kids[1].is_dir);
        assert!(!kids[2].is_dir && !kids[3].is_dir);
        assert_eq!(kids[2].size, 1);
        assert_eq!(kids[3].size, 2);
    }

    #[test]
    fn list_children_of_missing_dir_is_empty() {
        let tmp = TempDir::new("listmissing");
        assert!(list_children_of(&tmp.path().join("nope")).is_empty());
    }
}
