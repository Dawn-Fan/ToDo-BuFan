//! 任务列表：顶部标题栏 + 添加行 + 分组任务行。
//!
//! 行样式：行首优先级色条、圆形复选框、标题单行省略、
//! 行尾元信息（标签 / 清单名 / 旗子 / 日期），逾期日期标红。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::{card_shadow, Palette, R_CARD, R_CHIP, R_CTRL, R_ROW, ROW_H};
use super::widgets::{
    circle_checkbox, empty_state, icon_button, meta_item, more_tag_chip, priority_bar, split_tags,
    tag_chip,
};
use crate::model::{self, Priority};
use crate::{AttachTarget, Group, Nav, TodoApp, due_label, group_of, truncate};

/// 行内的小动作按钮（回收站的恢复 / 彻底删除）。
/// 二次确认的文案由调用方决定，这里只管样式与点击。
fn action_btn(
    id: impl Into<ElementId>,
    label: &'static str,
    fg: Hsla,
    bg: Hsla,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(24.0))
        .px(px(9.0))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(R_CHIP))
        .cursor_pointer()
        .bg(bg)
        .text_size(px(11.5))
        .text_color(fg)
        .hover(|s| s.bg(bg))
        .on_click(cx.listener(move |this, _, _window, cx| on_click(this, cx)))
        .child(label)
}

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
    let trash = app.is_trash_nav();
    // 待二次确认的那一条；点第一次「彻底删除」记下 id，再点一次才真删
    let pending_purge = app.pending_purge;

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
        .h(px(ROW_H))
        .rounded(px(R_CTRL))
        .bg(pal.input_bg)
        .shadow(card_shadow(pal.is_dark))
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
                .rounded(px(R_CHIP))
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
                // 标签超过上限就折成「+N」。这一行是 `flex_none()` 且不换行的，
                // 标签一多就会把后面的截止日期、备注图标整个顶出可视区——
                // 截止日期是这行最重要的信息，不能被标签挤掉。见 BUG-04 / CAP-06。
                let (shown, hidden) = split_tags(tags.len(), app.data.settings.tags_per_row);
                for tag in tags.iter().take(shown) {
                    let color = app.tag_color(tag);
                    meta = meta.child(tag_chip(tag, color, pal));
                }
                if hidden > 0 {
                    meta = meta.child(more_tag_chip(hidden, pal));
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

                // 回收站里的行不给复选框（勾它没有意义），换成「恢复 / 彻底删除」。
                // 彻底删除是不可逆的，所以先落到「待确认」状态再点一次才真删——
                // 用弹框确认在这个面板宽度里反而更容易误点。
                let lead = if trash {
                    action_btn(
                        ("tl_restore", id),
                        "恢复",
                        pal.brand,
                        pal.brand_soft,
                        cx,
                        move |this, cx| this.restore_todo(id, cx),
                    )
                    .into_any_element()
                } else {
                    circle_checkbox(
                        ("chk", id),
                        completed,
                        pal.brand,
                        pal,
                        cx,
                        move |this, _, cx| this.toggle_todo(id, cx),
                    )
                    .into_any_element()
                };
                let row = div()
                    .id(("row", id))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(4.0))
                    .h(px(ROW_H))
                    .rounded(px(R_ROW))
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
                    .child(if trash {
                        div().w(px(3.0)).flex_none().into_any_element()
                    } else {
                        priority_bar(priority, completed).into_any_element()
                    })
                    .child(lead)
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

                let row = row.when(trash, |d| {
                    let confirming = pending_purge == Some(id);
                    d.child(action_btn(
                        ("tl_purge", id),
                        if confirming { "确认删除" } else { "彻底删除" },
                        if confirming { pal.text } else { pal.danger },
                        if confirming { pal.danger } else { pal.danger_soft },
                        cx,
                        move |this, cx| {
                            if confirming {
                                this.purge_todo(id, cx);
                                this.pending_purge = None;
                            } else {
                                // 第一次只记下待确认，不直接删——不可逆操作不给误点机会
                                this.pending_purge = Some(id);
                                this.hint = Some("再点一次「确认删除」才会永久删除".into());
                                cx.notify();
                            }
                        },
                    ))
                });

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

    // ── 回收站说明条 ──
    // 说清「这里的东西会被自动清理」以及保留多久，否则用户会把它当永久备份，
    // 到第 31 天发现东西没了反而以为程序吃数据。
    let trash_bar = (trash && app.data.trash_count() > 0).then(|| {
        let n = app.data.trash_count();
        div()
            .w_full()
            .mt(px(10.0))
            .p(px(10.0))
            .rounded(px(R_CARD))
            .bg(pal.chip_bg)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(pal.text_secondary)
                    .child(format!(
                        "共 {n} 项 · 超过 {} 天或 {} 条会自动永久删除",
                        model::TRASH_KEEP_DAYS,
                        model::TRASH_KEEP_COUNT
                    )),
            )
            .child(action_btn(
                "tl_empty",
                if app.pending_empty_trash {
                    "确认清空"
                } else {
                    "清空回收站"
                },
                if app.pending_empty_trash {
                    pal.text
                } else {
                    pal.danger
                },
                if app.pending_empty_trash {
                    pal.danger
                } else {
                    pal.danger_soft
                },
                cx,
                move |this, cx| {
                    if this.pending_empty_trash {
                        this.empty_trash(cx);
                        this.pending_empty_trash = false;
                    } else {
                        this.pending_empty_trash = true;
                        this.hint = Some("清空后无法恢复，再点一次确认".into());
                        cx.notify();
                    }
                },
            ))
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
                    .rounded(px(R_CHIP))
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
                    .rounded(px(R_CHIP))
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
                .rounded(px(R_CARD))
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
                .when_some(trash_bar, |d, b| d.child(b))
                .when_some(list_files, |d, f| d.child(f)),
        )
}
