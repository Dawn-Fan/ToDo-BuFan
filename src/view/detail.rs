//! 任务详情面板：标题、子任务、时间、优先级、所属清单、标签、备注。
//!
//! 未选中任务时显示引导插画，与滴答清单右侧空状态一致。

use chrono::TimeZone;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use super::widgets::{circle_checkbox, icon_button, progress_bar, tag_chip};
use crate::model::Priority;
use crate::{AttachTarget, TodoApp, due_label, truncate};

/// 一个「标签 + 内容」的小节。
fn field(label: &'static str, pal: &Palette, content: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(7.0))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_tertiary)
                .child(label),
        )
        .child(content)
}

/// 快捷时间按钮：把截止时间设为「今天/明天/下周」的 18:00，开始时间提前一小时。
fn quick_time_btn(
    id: &'static str,
    label: &'static str,
    todo_id: u64,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    days_ahead: i64,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(pal.border)
        .flex()
        .items_center()
        .cursor_pointer()
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            let today = chrono::Local::now().date_naive();
            let Some(date) = today.checked_add_signed(chrono::Duration::days(days_ahead)) else {
                return;
            };
            let Some(naive) = date.and_hms_opt(18, 0, 0) else {
                return;
            };
            let Some(dt) = chrono::Local.from_local_datetime(&naive).single() else {
                return;
            };
            let due = dt.timestamp();
            this.set_todo_time(todo_id, Some(due - 3600), Some(due), cx);
        }))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_secondary)
                .child(label),
        )
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let Some(todo) = app.selected.and_then(|id| app.data.todo_by_id(id)) else {
        return div()
            .w(px(340.0))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.0))
            .bg(pal.detail_bg)
            .border_l_1()
            .border_color(pal.separator)
            .child(
                svg()
                    .path(IconName::NotebookPen.path())
                    .size(px(34.0))
                    .text_color(pal.text_quaternary),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(pal.text_tertiary)
                    .child("选择一个任务查看详情"),
            )
            .into_any_element();
    };

    let id = todo.id;
    let title = todo.title.clone();
    let completed = todo.completed;
    let priority = todo.priority;
    let progress = todo.progress();
    let list_id = todo.list_id;
    let tags = todo.tags.clone();
    let subtasks = todo.subtasks.clone();
    let start = todo.start_at;
    let due = todo.due_at;
    let now = app.now;

    // ── 头部：状态 + 关闭 ──
    let header = div()
        .h(px(52.0))
        .flex_none()
        .px(px(16.0))
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(pal.separator)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(circle_checkbox(
                    ("detail_chk", id),
                    completed,
                    pal.brand,
                    pal,
                    cx,
                    move |this, _, cx| this.toggle_todo(id, cx),
                ))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_tertiary)
                        .child(if completed { "已完成" } else { "进行中" }),
                ),
        )
        .child(icon_button(
            "detail_close",
            IconName::X,
            pal,
            cx,
            |this, window, cx| this.close_detail(window, cx),
        ));

    // ── 子任务区 ──
    let mut sub_section = div().flex().flex_col().gap(px(4.0));
    for (si, s) in subtasks.iter().enumerate() {
        let sid = s.id;
        let sub_title = s.title.clone();
        let sub_done = s.completed;
        sub_section = sub_section.child(
            div()
                .id(("sub_row", si))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(4.0))
                .h(px(28.0))
                .rounded(px(6.0))
                .hover(|st| st.bg(pal.hover))
                .child(circle_checkbox(
                    ("sub_chk", sid),
                    sub_done,
                    pal.brand,
                    pal,
                    cx,
                    move |this, _, cx| this.toggle_subtask(id, sid, cx),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .text_color(if sub_done {
                            pal.text_tertiary
                        } else {
                            pal.text
                        })
                        .when(sub_done, |d| d.line_through())
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(sub_title),
                )
                .child(
                    div()
                        .id(("sub_del", sid))
                        .size(px(20.0))
                        .rounded(px(4.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|st| st.bg(pal.danger_soft))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_subtask(id, sid, cx);
                        }))
                        .child(
                            svg()
                                .path(IconName::X.path())
                                .size(px(12.0))
                                .text_color(pal.text_quaternary),
                        ),
                ),
        );
    }
    // 新增子任务输入行
    sub_section = sub_section.child(
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(4.0))
            .h(px(30.0))
            .child(
                svg()
                    .path(IconName::Plus.path())
                    .size(px(15.0))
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
                        Input::new(&app.subtask_input)
                            .appearance(false)
                            .bordered(false)
                            .h_full(),
                    ),
            ),
    );

    // ── 优先级选择 ──
    let mut prio_row = div().flex().gap(px(6.0));
    for p in Priority::all() {
        let active = priority == p;
        let color: Hsla = rgb(crate::priority_color(p)).into();
        let p_index = p as usize;
        prio_row = prio_row.child(
            div()
                .id(("detail_prio", p_index))
                .flex_1()
                .h(px(30.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .cursor_pointer()
                .border_1()
                .border_color(if active { color } else { pal.border })
                .bg(if active {
                    let c: Hsla = rgba(crate::priority_color(p) * 0x100 + 0x1F).into();
                    c
                } else {
                    rgba(0x00000000).into()
                })
                .hover(|s| s.bg(pal.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_todo_priority(id, p, cx);
                }))
                .when(p != Priority::None, |d| {
                    d.child(svg().path(IconName::Flag.path()).size(px(13.0)).text_color(color))
                })
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(if active { color } else { pal.text_secondary })
                        .child(p.label()),
                ),
        );
    }

    // ── 所属清单 ──
    let mut list_row = div().flex().flex_wrap().gap(px(6.0));
    for l in app.data.lists.iter().filter(|l| !l.archived) {
        let lid = l.id;
        let active = lid == list_id;
        let lname = l.name.clone();
        let licon = super::widgets::icon_for_name(&l.icon);
        let lcolor = l.color;
        list_row = list_row.child(
            div()
                .id(("detail_list", lid))
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .cursor_pointer()
                .border_1()
                .border_color(if active { pal.brand } else { pal.border })
                .bg(if active {
                    pal.brand_soft
                } else {
                    rgba(0x00000000).into()
                })
                .hover(|s| s.bg(pal.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_todo_list(id, lid, cx);
                }))
                .child(svg().path(licon.path()).size(px(13.0)).text_color(rgb(lcolor)))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(if active { pal.brand } else { pal.text_secondary })
                        .child(truncate(&lname, 10)),
                ),
        );
    }

    // ── 前置任务 ──
    let mut dep_row = div().flex().flex_col().gap(px(5.0));
    if todo.deps.is_empty() {
        dep_row = dep_row.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_tertiary)
                .child("暂无前置任务"),
        );
    }
    for (di, dep_id) in todo.deps.clone().into_iter().enumerate() {
        let title = app
            .data
            .todos
            .iter()
            .find(|t| t.id == dep_id)
            .map(|t| t.title.clone())
            .unwrap_or_else(|| format!("已删除 #{dep_id}"));
        dep_row = dep_row.child(
            div()
                .flex()
                .items_center()
                .gap(px(7.0))
                .h(px(26.0))
                .child(
                    svg()
                        .path(IconName::ArrowRight.path())
                        .size(px(12.0))
                        .text_color(pal.text_quaternary),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5))
                        .text_color(pal.text_secondary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(truncate(&title, 18)),
                )
                .child(icon_button(
                    ("dep_rm", di),
                    IconName::X,
                    pal,
                    cx,
                    move |this, _, cx| this.remove_dep(id, dep_id, cx),
                )),
        );
    }
    // 候选：按输入过滤，成环的已在纯逻辑里排除
    let cands = app.dep_candidates(id, &app.dep_input.read(cx).value().to_string());
    if !cands.is_empty() {
        let mut chips = div().flex().flex_wrap().gap(px(5.0));
        for (ci, (cid, ctitle)) in cands.into_iter().enumerate() {
            // 先算好显示文本，再把 ctitle 交给闭包
            let shown = truncate(&ctitle, 12);
            chips = chips.child(
                div()
                    .id(("dep_cand", ci))
                    .h(px(22.0))
                    .px(px(8.0))
                    .rounded(px(11.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .border_1()
                    .border_color(pal.border)
                    .hover(|s| s.bg(pal.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // 直接按候选加，省掉必须打全标题的限制
                        if this.data.add_dep(id, cid) {
                            this.persist();
                            this.dep_input
                                .update(cx, |input, cx| input.set_value("", window, cx));
                            this.hint =
                                Some(format!("已添加前置「{}」", truncate(&ctitle, 14)).into());
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(pal.text_secondary)
                            .child(shown),
                    ),
            );
        }
        dep_row = dep_row.child(chips);
    }
    dep_row = dep_row.child(
        div()
            .h(px(26.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .gap(px(5.0))
            .child(
                svg()
                    .path(IconName::Link.path())
                    .size(px(12.0))
                    .text_color(pal.text_tertiary),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h(px(22.0))
                    .flex()
                    .items_center()
                    .child(
                        Input::new(&app.dep_input)
                            .appearance(false)
                            .bordered(false)
                            .h_full(),
                    ),
            ),
    );

    // ── 标签 ──
    let mut tag_row = div().flex().flex_wrap().gap(px(6.0));
    for (ti, t) in app.data.tags.iter().enumerate() {
        let name = t.name.clone();
        let has = tags.iter().any(|x| *x == name);
        let color = t.color;
        let tname = t.name.clone();
        tag_row = tag_row.child(
            div()
                .id(("detail_tag", ti))
                .cursor_pointer()
                .opacity(if has { 1.0 } else { 0.45 })
                .hover(|s| s.opacity(1.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_todo_tag(id, &name, cx);
                }))
                .child(tag_chip(&tname, color, pal)),
        );
    }
    if app.data.tags.is_empty() {
        tag_row = tag_row.child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_tertiary)
                .child("暂无标签"),
        );
    }
    // 新增标签输入行：回车添加，新标签会自动出现在侧边栏
    tag_row = tag_row.child(
        div()
            .h(px(26.0))
            .w(px(120.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(pal.border)
            .flex()
            .items_center()
            .gap(px(5.0))
            .child(
                svg()
                    .path(IconName::Plus.path())
                    .size(px(12.0))
                    .text_color(pal.text_tertiary),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h(px(22.0))
                    .flex()
                    .items_center()
                    .child(
                        Input::new(&app.tag_input)
                            .appearance(false)
                            .bordered(false)
                            .h_full(),
                    ),
            ),
    );

    // ── 时间信息 ──
    let time_text = match (start, due) {
        (Some(s), Some(d)) => format!("{} → {}", due_label(s, now), due_label(d, now)),
        (None, Some(d)) => due_label(d, now),
        (Some(s), None) => format!("{} 起", due_label(s, now)),
        (None, None) => "未设置".to_string(),
    };

    // ── 快捷时间按钮 ──
    let quick_row = div()
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .child(quick_time_btn("qt_today", "今天", id, pal, cx, 0))
        .child(quick_time_btn("qt_tomorrow", "明天", id, pal, cx, 1))
        .child(quick_time_btn("qt_nextweek", "下周", id, pal, cx, 7))
        .child(
            div()
                .id("qt_clear")
                .h(px(26.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(pal.border)
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.bg(pal.hover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_todo_time(id, None, None, cx);
                }))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_secondary)
                        .child("清除"),
                ),
        );

    // ── 备注 ──
    let notes = div()
        .w_full()
        .min_h(px(96.0))
        .p(px(10.0))
        .rounded(px(8.0))
        .bg(pal.input_bg)
        .flex()
        .items_start()
        .child(
            Input::new(&app.notes_input)
                .appearance(false)
                .bordered(false)
                .h_full(),
        );

    // ── 底部操作 ──
    let footer = div()
        .p(px(12.0))
        .border_t_1()
        .border_color(pal.separator)
        .flex()
        .gap(px(8.0))
        .child(
            div()
                .id("detail_toggle")
                .flex_1()
                .h(px(32.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .cursor_pointer()
                .bg(if completed { pal.chip_bg } else { pal.brand })
                .hover(|s| {
                    s.bg(if completed {
                        pal.hover
                    } else {
                        rgb(super::palette::BRAND_HOVER).into()
                    })
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_todo(id, cx);
                }))
                .child(
                    svg()
                        .path(if completed {
                            IconName::RotateCcw.path()
                        } else {
                            IconName::Check.path()
                        })
                        .size(px(14.0))
                        .text_color(if completed { pal.text } else { rgb(0xFFFFFF).into() }),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if completed { pal.text } else { rgb(0xFFFFFF).into() })
                        .child(if completed { "标为未完成" } else { "完成任务" }),
                ),
        )
        .child(
            div()
                .id("detail_delete")
                .size(px(32.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .border_1()
                .border_color(pal.border)
                .hover(|s| s.bg(pal.danger_soft))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.remove_todo(id, cx);
                }))
                .child(
                    svg()
                        .path(IconName::Trash.path())
                        .size(px(15.0))
                        .text_color(pal.danger),
                ),
        );

    div()
        .w(px(340.0))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(pal.detail_bg)
        .border_l_1()
        .border_color(pal.separator)
        .child(header)
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scrollbar()
                .px(px(18.0))
                .py(px(16.0))
                .flex()
                .flex_col()
                .gap(px(18.0))
                // 标题
                .child(
                    div()
                        .text_size(px(17.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(24.0))
                        .text_color(if completed {
                            pal.text_tertiary
                        } else {
                            pal.text
                        })
                        .when(completed, |d| d.line_through())
                        .child(title),
                )
                // 进度
                .when(!subtasks.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(progress_bar(progress, pal.brand, pal.chip_bg, 240.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(pal.text_tertiary)
                                    .child(format!("{progress}%")),
                            ),
                    )
                })
                // 子任务
                .child(field("子任务", pal, sub_section))
                // 时间
                .child(field(
                    "时间",
                    pal,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    svg()
                                        .path(IconName::Calendar.path())
                                        .size(px(14.0))
                                        .text_color(pal.text_secondary),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(pal.text)
                                        .child(time_text),
                                ),
                        )
                        .child(quick_row),
                ))
                // 优先级
                .child(field("优先级", pal, prio_row))
                // 清单
                .child(field("所属清单", pal, list_row))
                // 前置任务
                .child(field("前置任务", pal, dep_row))
                // 标签
                .child(field("标签", pal, tag_row))
                // 附件
                .child(super::attachments::section(
                    app,
                    AttachTarget::Todo(id),
                    pal,
                    cx,
                    "todo_att_add",
                ))
                // 备注
                .child(field("备注", pal, notes)),
        )
        .child(footer)
        .into_any_element()
}
