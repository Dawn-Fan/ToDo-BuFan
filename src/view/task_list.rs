//! 任务列表：顶部标题栏 + 添加行 + 分组任务行。
//!
//! 行样式对齐滴答清单：行首优先级色条、圆形复选框、标题单行省略、
//! 行尾元信息（标签 / 清单名 / 旗子 / 日期），逾期日期标红。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use super::widgets::{
    circle_checkbox, empty_state, icon_button, meta_item, priority_bar, tag_chip,
};
use crate::model::Priority;
use crate::{AttachTarget, Group, Nav, TodoApp, due_label, group_of, truncate};

/// 顶部分组标题行：折叠箭头 + 标题 + 计数。
fn group_header(g: Group, count: usize, pal: &Palette) -> impl IntoElement {
    let overdue = g == Group::Overdue;
    div()
        .w_full()
        .px(px(4.0))
        .pt(px(14.0))
        .pb(px(6.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(
            svg()
                .path(IconName::ChevronDown.path())
                .size(px(13.0))
                .text_color(pal.text_tertiary),
        )
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if overdue {
                    pal.danger
                } else {
                    pal.text_secondary
                })
                .child(g.title()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_tertiary)
                .child(count.to_string()),
        )
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let visible = app.visible_todos();
    let now = app.now;
    let new_priority = app.new_priority;

    // ── 顶部标题栏 ──
    let header = div()
        .h(px(52.0))
        .flex_none()
        .px(px(20.0))
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(18.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(pal.text)
                        .child(app.nav_title()),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.text_tertiary)
                        .child(visible.len().to_string()),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(icon_button(
                    "hdr_refresh",
                    IconName::RefreshCw,
                    pal,
                    cx,
                    |this, _, cx| {
                        this.touch_now();
                        cx.notify();
                    },
                ))
                .child(icon_button(
                    "hdr_more",
                    IconName::Ellipsis,
                    pal,
                    cx,
                    |this, _, cx| {
                        this.add_expanded = !this.add_expanded;
                        cx.notify();
                    },
                )),
        );

    // ── 添加任务行 ──
    let add_row = div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(12.0))
        .h(px(40.0))
        .rounded(px(9.0))
        .bg(pal.input_bg)
        .child(
            svg()
                .path(IconName::Plus.path())
                .size(px(16.0))
                .flex_none()
                .text_color(pal.text_tertiary),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .h(px(24.0))
                .flex()
                .items_center()
                .child(
                    Input::new(&app.title_input)
                        .appearance(false)
                        .bordered(false)
                        .h_full(),
                ),
        )
        // 优先级芯片：点击轮换 无 → 高 → 中 → 低 → 无
        .child(
            div()
                .id("add_priority_chip")
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(7.0))
                .h(px(22.0))
                .rounded(px(5.0))
                .bg(pal.panel_bg)
                .cursor_pointer()
                .hover(|s| s.bg(pal.hover))
                .on_click(cx.listener(|this, _, _, cx| {
                    let next = match this.new_priority {
                        Priority::None => Priority::High,
                        Priority::High => Priority::Medium,
                        Priority::Medium => Priority::Low,
                        Priority::Low => Priority::None,
                    };
                    this.set_new_priority(next, cx);
                }))
                .when(new_priority != Priority::None, |d| {
                    d.child(
                        svg()
                            .path(IconName::Flag.path())
                            .size(px(12.0))
                            .text_color(rgb(crate::priority_color(new_priority))),
                    )
                })
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.text_secondary)
                        .child(new_priority.label()),
                ),
        );

    // ── 分组任务列表 ──
    let mut list = div().w_full().flex().flex_col();
    if visible.is_empty() {
        list = list.child(empty_state(
            IconName::CircleCheck,
            "这里还没有任务，享受轻松一刻",
            pal,
        ));
    } else {
        for g in Group::all() {
            let items: Vec<_> = visible.iter().filter(|t| group_of(t, now) == g).collect();
            if items.is_empty() {
                continue;
            }
            list = list.child(group_header(g, items.len(), pal));

            for todo in items {
                let id = todo.id;
                let title = todo.title.clone();
                let completed = todo.completed;
                let selected = app.selected == Some(id);
                let overdue = group_of(todo, now) == Group::Overdue;
                let list_name = app
                    .data
                    .list_by_id(todo.list_id)
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| "收集箱".to_string());
                let list_color = app
                    .data
                    .list_by_id(todo.list_id)
                    .map(|l| l.color)
                    .unwrap_or(super::palette::BRAND);
                let subtask_total = todo.subtasks.len();
                let subtask_done = todo.subtasks.iter().filter(|s| s.completed).count();
                let tags = todo.tags.clone();
                let has_notes = !todo.notes.trim().is_empty();
                let due = todo.due_at;
                let priority = todo.priority;

                // 行尾元信息
                let mut meta = div().flex().items_center().gap(px(10.0)).flex_none();
                for tag in tags.iter() {
                    let color = app.tag_color(tag);
                    meta = meta.child(tag_chip(tag, color, pal));
                }
                if has_notes {
                    meta = meta.child(
                        svg()
                            .path(IconName::FileText.path())
                            .size(px(13.0))
                            .text_color(pal.text_quaternary),
                    );
                }
                if subtask_total > 0 {
                    meta = meta.child(meta_item(
                        IconName::ListChecks,
                        format!("{subtask_done}/{subtask_total}"),
                        pal.text_tertiary,
                    ));
                }
                meta = meta.child(meta_item(
                    IconName::Folder,
                    truncate(&list_name, 10),
                    rgb(list_color).into(),
                ));
                if priority != Priority::None {
                    let flag_color: Hsla = if completed {
                        pal.text_quaternary
                    } else {
                        rgb(crate::priority_color(priority)).into()
                    };
                    meta = meta.child(
                        svg()
                            .path(IconName::Flag.path())
                            .size(px(13.0))
                            .flex_none()
                            .text_color(flag_color),
                    );
                }
                if let Some(ts) = due {
                    meta = meta.child(meta_item(
                        IconName::Calendar,
                        due_label(ts, now),
                        if overdue && !completed {
                            pal.danger
                        } else {
                            pal.text_tertiary
                        },
                    ));
                }

                let row = div()
                    .id(("row", id))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(4.0))
                    .h(px(40.0))
                    .rounded(px(7.0))
                    .cursor_pointer()
                    .bg(if selected {
                        pal.selected
                    } else {
                        rgba(0x00000000).into()
                    })
                    .hover(|s| s.bg(if selected { pal.selected } else { pal.hover }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_todo(Some(id), window, cx);
                    }))
                    .child(priority_bar(priority, completed))
                    .child(circle_checkbox(
                        ("chk", id),
                        completed,
                        pal.brand,
                        pal,
                        cx,
                        move |this, _, cx| this.toggle_todo(id, cx),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(13.5))
                            .text_color(if completed {
                                pal.text_tertiary
                            } else {
                                pal.text
                            })
                            .when(completed, |d| d.line_through())
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(meta);

                list = list.child(row);
            }
        }
    }

    // ── 提示条 ──
    let hint = app.hint.clone().map(|h| {
        div()
            .w_full()
            .px(px(6.0))
            .pt(px(8.0))
            .text_size(px(12.0))
            .text_color(pal.text_tertiary)
            .child(h)
    });

    // ── 负责人范围标记 ──
    // 点负责人会把四个视图 + 清单计数一起收窄（见 `TodoApp::visible_todos`），
    // 所以这里必须写明「列表变短不是任务没了」，并给一个就地取消的出口，
    // 否则只能滚回侧边栏再点一次。
    let owner_scope = app.gantt_filter.owner.clone().map(|name| {
        let label = if name.trim().is_empty() {
            "我自己".to_string()
        } else {
            name.clone()
        };
        div()
            .w_full()
            .pt(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .bg(pal.brand_soft)
                    .child(
                        svg()
                            .path(IconName::User.path())
                            .size(px(13.0))
                            .flex_none()
                            .text_color(pal.brand),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(pal.brand)
                            .child(format!("只看「{label}」")),
                    ),
            )
            .child(
                div()
                    .id("owner_scope_clear")
                    .cursor_pointer()
                    .px(px(9.0))
                    .py(px(4.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(pal.border)
                    .text_size(px(12.0))
                    .text_color(pal.text_secondary)
                    .hover(|s| s.bg(pal.hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        // 传 None：当前有值 → 不相等 → 覆盖成 None，正好是「取消」
                        this.toggle_owner_filter(None, cx);
                        let _ = window;
                    }))
                    .child("取消"),
            )
    });

    // ── 清单级附件区（仅在导航到某个具体清单时显示）──
    let list_files = match app.nav {
        Nav::List(lid) => Some(
            div()
                .w_full()
                .mt(px(10.0))
                .p(px(12.0))
                .rounded(px(9.0))
                .border_1()
                .border_color(pal.separator)
                .child(super::attachments::section(
                    app,
                    AttachTarget::List(lid),
                    pal,
                    cx,
                    "list_att_add",
                )),
        ),
        _ => None,
    };

    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scrollbar()
                .px(px(20.0))
                .pb(px(24.0))
                .flex()
                .flex_col()
                .child(add_row)
                .when_some(hint, |d, h| d.child(h))
                .when_some(owner_scope, |d, s| d.child(s))
                .child(list)
                .when_some(list_files, |d, f| d.child(f)),
        )
}
