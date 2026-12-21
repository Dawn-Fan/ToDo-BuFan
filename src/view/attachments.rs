//! 附件区：列出挂在清单 / 任务上的文件与目录。
//!
//! 插入附件有三种方式：右侧按钮选文件 / 文件夹、Ctrl+V 粘贴、直接把文件拖进来。
//! 目录型附件可以展开一层查看子项（只读）；双击任意附件用系统默认程序打开。

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use crate::files::{self, Attachment};
use crate::{AttachTarget, TodoApp, truncate};

/// 「添加文件」「添加文件夹」两个小按钮。
fn add_buttons(
    target: AttachTarget,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    id_prefix: &'static str,
) -> impl IntoElement {
    let btn = |id: &'static str, icon: IconName, label: &'static str| {
        div()
            .id(id)
            .h(px(26.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .gap(px(5.0))
            .cursor_pointer()
            .border_1()
            .border_color(pal.border)
            .hover(|s| s.bg(pal.hover))
            .child(svg().path(icon.path()).size(px(12.0)).text_color(pal.text_secondary))
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.text_secondary)
                    .child(label),
            )
    };

    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            btn("add_file", IconName::FilePlus, "文件")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pick_attachment(target, false, cx);
                })),
        )
        .child(
            btn("add_folder", IconName::FolderPlus, "文件夹")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.pick_attachment(target, true, cx);
                })),
        )
        .id(id_prefix)
}

/// 目录展开后的一层子项列表（只读）。
fn children_list(att: &Attachment, pal: &Palette) -> impl IntoElement {
    let mut col = div()
        .w_full()
        .pl(px(22.0))
        .flex()
        .flex_col()
        .gap(px(1.0));

    let kids = files::list_children(att);
    if kids.is_empty() {
        col = col.child(
            div()
                .h(px(24.0))
                .flex()
                .items_center()
                .text_size(px(12.0))
                .text_color(pal.text_quaternary)
                .child("（空目录）"),
        );
        return col;
    }

    // 只渲染前 200 项，避免超大目录把界面拖死
    const MAX_CHILDREN: usize = 200;
    for (i, kid) in kids.iter().take(MAX_CHILDREN).enumerate() {
        let icon = if kid.is_dir {
            IconName::Folder
        } else {
            IconName::FileText
        };
        let name = kid.name.clone();
        let size_text = if kid.is_dir {
            String::new()
        } else {
            files::format_size(kid.size)
        };
        col = col.child(
            div()
                .id((SharedString::from(format!("attkid_{}", att.id)), i))
                .w_full()
                .h(px(24.0))
                .px(px(4.0))
                .rounded(px(5.0))
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(svg().path(icon.path()).size(px(13.0)).text_color(pal.text_tertiary))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5))
                        .text_color(pal.text_secondary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(name),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(pal.text_quaternary)
                        .child(size_text),
                ),
        );
    }

    if kids.len() > MAX_CHILDREN {
        col = col.child(
            div()
                .h(px(24.0))
                .flex()
                .items_center()
                .text_size(px(12.0))
                .text_color(pal.text_quaternary)
                .child(format!("…… 另有 {} 项未显示", kids.len() - MAX_CHILDREN)),
        );
    }
    col
}

/// 单个附件行：图标 + 名称 + 大小 + 展开 / 打开 / 删除。
///
/// 行主体（箭头 + 图标 + 名称）单击目录展开 / 收起，双击一律用系统默认程序打开。
fn attachment_row(
    att: &Attachment,
    target: AttachTarget,
    expanded: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let att_id = att.id;
    let is_dir = att.kind.is_dir();
    let missing = !att.exists();
    let icon = if is_dir {
        IconName::Folder
    } else {
        IconName::FileText
    };
    let name = att.name.clone();
    let path_display = att.path().display().to_string();
    // 用 DateTime::from_timestamp（不需要把 TimeZone trait 引进来）
    let added_date = chrono::DateTime::from_timestamp(att.added_at, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let size_text = if missing {
        "已丢失".to_string()
    } else if is_dir {
        format!("{} · {} 项", files::format_size(att.size), files::list_children(att).len())
    } else {
        files::format_size(att.size)
    };

    // 行主体：把可点击区域和右侧按钮分开，避免点按钮时冒泡触发展开 / 打开
    let main = div()
        .id(("att_main", att_id))
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .flex()
        .items_center()
        .gap(px(6.0))
        .cursor_pointer()
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            let double = matches!(event, ClickEvent::Mouse(m) if m.down.click_count >= 2);
            if double {
                this.open_attachment(att_id, cx);
            } else if is_dir {
                this.toggle_attachment(att_id, cx);
            }
        }))
        // 展开箭头（仅目录）
        .child(
            div()
                .size(px(14.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .when(is_dir, |d| {
                    d.child(
                        svg()
                            .path(if expanded {
                                IconName::ChevronDown.path()
                            } else {
                                IconName::ChevronRight.path()
                            })
                            .size(px(12.0))
                            .text_color(pal.text_tertiary),
                    )
                }),
        )
        .child(
            svg()
                .path(icon.path())
                .size(px(14.0))
                .flex_none()
                .text_color(if missing {
                    pal.text_quaternary
                } else {
                    pal.text_secondary
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(12.5))
                .text_color(if missing { pal.danger } else { pal.text })
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(truncate(&name, 40)),
        );

    div()
        .w_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id(("att_row", att_id))
                .w_full()
                .h(px(30.0))
                .px(px(4.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .hover(|s| s.bg(pal.hover))
                .child(main)
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(if missing { pal.danger } else { pal.text_quaternary })
                        .child(size_text),
                )
                // 打开
                .child(
                    div()
                        .id(("att_open", att_id))
                        .size(px(22.0))
                        .rounded(px(5.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.chip_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_attachment(att_id, cx);
                        }))
                        .child(
                            svg()
                                .path(IconName::ExternalLink.path())
                                .size(px(12.0))
                                .text_color(pal.text_tertiary),
                        ),
                )
                // 在资源管理器中定位（打开所在文件夹并选中）
                .child(
                    div()
                        .id(("att_reveal", att_id))
                        .size(px(22.0))
                        .rounded(px(5.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.chip_bg))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.reveal_attachment(att_id, cx);
                        }))
                        .child(
                            svg()
                                .path(IconName::Folder.path())
                                .size(px(12.0))
                                .text_color(pal.text_tertiary),
                        ),
                )
                // 删除
                .child(
                    div()
                        .id(("att_del", att_id))
                        .size(px(22.0))
                        .rounded(px(5.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(pal.danger_soft))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_attachment(target, att_id, cx);
                        }))
                        .child(
                            svg()
                                .path(IconName::X.path())
                                .size(px(12.0))
                                .text_color(pal.danger),
                        ),
                ),
        )
        // 完整落盘路径 + 导入日期：以前只在悬浮提示里，看不清附件到底存在哪；
        // 现在常驻第二行，缺失时整行转红并显式写"找不到"。
        .child(
            div()
                .w_full()
                .pl(px(22.0))
                .pb(px(4.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(10.5))
                        .text_color(if missing { pal.danger } else { pal.text_quaternary })
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(format!(
                            "{}{}",
                            if missing { "找不到 · " } else { "" },
                            path_display
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(10.5))
                        .text_color(pal.text_quaternary)
                        .child(format!("导入 {}", added_date)),
                ),
        )
        // 展开的一层子项
        .when(is_dir && expanded, |d| d.child(children_list(att, pal)))
}

/// 完整的附件区：标题行（带添加按钮）+ 附件列表 + 空态提示。
pub fn section(
    app: &TodoApp,
    target: AttachTarget,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    id_prefix: &'static str,
) -> impl IntoElement {
    let attachments = app.attachments_of(target);

    let mut list = div().w_full().flex().flex_col().gap(px(2.0));
    if attachments.is_empty() {
        list = list.child(
            div()
                .w_full()
                .h(px(28.0))
                .px(px(4.0))
                .flex()
                .items_center()
                .text_size(px(12.0))
                .text_color(pal.text_quaternary)
                .child("还没有附件：点右侧按钮、Ctrl+V 粘贴，或把文件直接拖进来"),
        );
    } else {
        for att in attachments {
            let expanded = app.is_attachment_expanded(att.id);
            list = list.child(attachment_row(att, target, expanded, pal, cx));
        }
    }

    // 拖入文件时整块区域亮起品牌浅底，提示「松手就会导入」
    let drop_bg = pal.brand_soft;

    div()
        .id(SharedString::from(format!("{id_prefix}_sec")))
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .rounded(px(8.0))
        // 系统文件拖进来松手即导入（内部拖拽类型不会命中这里）
        .on_drop::<ExternalPaths>(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
            this.drop_attachments(target, paths, cx);
        }))
        .drag_over::<ExternalPaths>(move |style, _paths, _window, _cx| style.bg(drop_bg))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            svg()
                                .path(IconName::Paperclip.path())
                                .size(px(13.0))
                                .text_color(pal.text_tertiary),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.text_secondary)
                                .child("附件"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.text_quaternary)
                                .child(attachments.len().to_string()),
                        ),
                )
                .child(add_buttons(target, pal, cx, id_prefix)),
        )
        .child(list)
}
