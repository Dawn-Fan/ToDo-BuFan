//! 任务详情面板：标题、子任务、时间、优先级、所属清单、标签、备注。
//!
//! 未选中任务时显示引导插画，与滴答清单右侧空状态一致。

use chrono::{Datelike, Timelike, TimeZone};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use super::widgets::{circle_checkbox, icon_button, progress_bar, tag_chip};
use crate::model::Priority;
use crate::{AttachTarget, TodoApp, due_label, gantt, truncate};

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

/// 时刻步进按钮（− / +）。
fn step_btn(
    idx: usize,
    glyph: &'static str,
    pal: Palette,
    app: Entity<TodoApp>,
    todo_id: u64,
    dh: i32,
    dm: i32,
) -> impl IntoElement {
    div()
        .id(("tp_step", idx))
        .size(px(22.0))
        .rounded(px(5.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .border_1()
        .border_color(pal.border)
        .hover(|s| s.bg(pal.hover))
        .on_click(move |_, _, cx| {
            app.update(cx, |this, cx| this.time_pop_nudge(todo_id, dh, dm, cx));
        })
        .child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_secondary)
                .child(glyph),
        )
}

/// 常用时刻芯片。
fn clock_chip(
    idx: usize,
    hour: u32,
    minute: u32,
    active: bool,
    pal: Palette,
    app: Entity<TodoApp>,
    todo_id: u64,
) -> impl IntoElement {
    div()
        .id(("tp_clock", idx))
        .h(px(22.0))
        .px(px(7.0))
        .rounded(px(11.0))
        .flex_none()
        .flex()
        .items_center()
        .cursor_pointer()
        .bg(if active { pal.brand_soft } else { rgba(0x00000000).into() })
        .border_1()
        .border_color(if active { pal.brand } else { pal.border })
        .hover(|s| s.bg(pal.hover))
        .on_click(move |_, _, cx| {
            app.update(cx, |this, cx| this.time_pop_set_clock(todo_id, hour, minute, cx));
        })
        .child(
            div()
                .text_size(px(11.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active { pal.brand } else { pal.text_secondary })
                .child(format!("{hour:02}:{minute:02}")),
        )
}

/// 月历格子：60px 见方太宽、24px 点不准，32×26 是详情面板 340px 宽下能放 7 列
/// 又还留得下点击余量的尺寸。有截止日期的日子底部点一个小圆点，
/// 这样「哪几天已经排了事」不用点进去就能看见。
fn day_cell(
    idx: usize,
    day: chrono::NaiveDate,
    in_month: bool,
    is_today: bool,
    is_selected: bool,
    has_due: bool,
    pal: Palette,
    app: Entity<TodoApp>,
    todo_id: u64,
) -> impl IntoElement {
    div()
        .id(("day", idx as u64))
        .flex_1()
        .h(px(26.0))
        .rounded(px(5.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(if is_selected {
            pal.brand
        } else if is_today {
            pal.brand_soft
        } else {
            rgba(0x00000000).into()
        })
        .hover(|s| {
            s.bg(if is_selected {
                pal.brand
            } else {
                pal.hover
            })
        })
        .on_click(move |_, _, cx| {
            app.update(cx, |this, cx| this.time_pop_pick_day(todo_id, day, cx));
        })
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(if is_today || is_selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if is_selected {
                    rgb(0xFFFFFF).into()
                } else if !in_month {
                    pal.text_quaternary
                } else if is_today {
                    pal.brand
                } else {
                    pal.text
                })
                .child(day.day().to_string()),
        )
        .child(
            div()
                .size(px(3.0))
                .rounded_full()
                .mt(px(1.0))
                .bg(if has_due {
                    if is_selected {
                        rgb(0xFFFFFF).into()
                    } else {
                        pal.brand
                    }
                } else {
                    rgba(0x00000000).into()
                }),
        )
}

/// 时间编辑浮层（需求 1「时间无法调整」）。
///
/// 阶段 E 先做了 Popover spike，结论是三条都成立：能承载自定义内容、
/// 内容里的按钮模拟点击打得中、外部点击能自动收起（见 NOTES §4.22），
/// 所以没有走「详情面板内联展开」的降级方案。
fn time_popover(
    data: &TodoApp,
    todo_id: u64,
    due_at: Option<i64>,
    pal: Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    // `app` 只是给点击闭包用的句柄；数据一律从已经借到的 `data` 上读。
    // 在 render 里再 `entity.read(cx)` 读自己会撞上 gpui 的重入保护而 panic。
    let app = cx.entity();
    let anchor = data.time_pop_anchor(due_at);
    let today = gantt::today_from_ts(data.now);
    let grid = gantt::month_grid(anchor);
    let due_days: std::collections::HashSet<chrono::NaiveDate> = data
        .data
        .todos
        .iter()
        .filter_map(|t| t.due_at.map(gantt::date_of_ts))
        .collect();
    let time_input = data.time_input.clone();
    // 当前截止的时:分；还没有截止时间时按 18:00 起算，与快捷按钮保持一致
    let (cur_h, cur_m) = due_at
        .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
        .map(|dt| {
            let local = dt.with_timezone(&chrono::Local);
            (local.hour(), local.minute())
        })
        .unwrap_or((18, 0));

    let mut body = div().w(px(248.0)).flex().flex_col().gap(px(2.0));

    // 月份导航
    body = body.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(2.0))
            .pb(px(4.0))
            .child(nav_arrow("tp_prev", "‹", pal, app.clone(), -1))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text)
                    .child(format!("{}年{}月", anchor.year(), anchor.month())),
            )
            .child(nav_arrow("tp_next", "›", pal, app.clone(), 1)),
    );

    // 星期表头
    body = body.child(
        div()
            .flex()
            .flex_row()
            .children(
                ["一", "二", "三", "四", "五", "六", "日"]
                    .into_iter()
                    .map(|w| {
                        div()
                            .flex_1()
                            .text_size(px(10.5))
                            .text_align(TextAlign::Center)
                            .text_color(pal.text_quaternary)
                            .child(w)
                    }),
            ),
    );

    // 6 周 × 7 天
    for week in 0..6 {
        let mut row = div().flex().flex_row().gap(px(1.0));
        for i in 0..7 {
            let idx = week * 7 + i;
            let day = grid[idx];
            row = row.child(day_cell(
                idx,
                day,
                day.year() == anchor.year() && day.month() == anchor.month(),
                day == today,
                due_at.is_some_and(|ts| gantt::date_of_ts(ts) == day),
                due_days.contains(&day),
                pal,
                app.clone(),
                todo_id,
            ));
        }
        body = body.child(row);
    }

    // 时刻（需求 3）：选完日子还得能定到小时和分钟，否则只能落到 23:59 这种兜底值
    let presets: [(u32, u32); 7] = [(6, 0), (9, 0), (12, 0), (14, 0), (16, 0), (18, 0), (21, 0)];
    body = body
        .child(
            div()
                .pt(px(6.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(pal.text_quaternary)
                                .child("时"),
                        )
                        .child(step_btn(0, "−", pal, app.clone(), todo_id, -1, 0))
                        .child(
                            div()
                                .w(px(26.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_align(TextAlign::Center)
                                .text_color(pal.text)
                                .child(format!("{cur_h:02}")),
                        )
                        .child(step_btn(1, "＋", pal, app.clone(), todo_id, 1, 0)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(pal.text_quaternary)
                                .child("分"),
                        )
                        .child(step_btn(2, "−", pal, app.clone(), todo_id, 0, -15))
                        .child(
                            div()
                                .w(px(26.0))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_align(TextAlign::Center)
                                .text_color(pal.text)
                                .child(format!("{cur_m:02}")),
                        )
                        .child(step_btn(3, "＋", pal, app.clone(), todo_id, 0, 15)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .pt(px(2.0))
                .children(presets.into_iter().enumerate().map(|(i, (h, m))| {
                    clock_chip(i, h, m, h == cur_h && m == cur_m, pal, app.clone(), todo_id)
                })),
        );

    // 自然语言输入：解析失败不关浮层、不丢输入
    //
    // 除了回车，还要给一个「应用」按钮——浮层是 deferred 层，全局键映射
    // 不一定能收到里面的 Enter（实测回车只会关掉浮层）。
    body = body
        .child(
            div()
                .pt(px(6.0))
                .text_size(px(10.5))
                .text_color(pal.text_quaternary)
                .child("或直接输入：下周三下午3点 / 12月25日 09:30"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(div().flex_1().min_w(px(0.0)).child(Input::new(&time_input)))
                .child(
                    div()
                        .id("tp_apply")
                        .h(px(28.0))
                        .px(px(10.0))
                        .rounded(px(6.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .bg(pal.brand_soft)
                        .text_size(px(12.0))
                        .text_color(pal.brand)
                        .child("应用")
                        .on_click(move |_, window, cx| {
                            app.update(cx, |this, cx| this.time_pop_apply_text(window, cx));
                        }),
                ),
        );

    Popover::new("time_pop").trigger(Button::new("time_pop_btn").label("修改时间…")).child(body)
}

/// 浮层里的翻月箭头。
fn nav_arrow(
    id: &'static str,
    glyph: &'static str,
    pal: Palette,
    app: Entity<TodoApp>,
    delta: i32,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(22.0))
        .rounded(px(5.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(pal.hover))
        .on_click(move |_, _, cx| {
            app.update(cx, |this, cx| this.time_pop_shift(delta, cx));
        })
        .child(
            div()
                .text_size(px(14.0))
                .text_color(pal.text_secondary)
                .child(glyph),
        )
}

/// 交接操作按钮的动作类型。
#[derive(Clone, Copy, PartialEq, Eq)]
enum HandAction {
    Report,
    Accept,
    Reject,
    Assign,
    Chase,
}

/// 负责人候选芯片。
fn owner_chip(
    idx: usize,
    name: &str,
    active: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    todo_id: u64,
    value: String,
) -> impl IntoElement {
    let icon_is_mine = value.is_empty();
    let chip_icon = if icon_is_mine {
        IconName::UserRound
    } else {
        IconName::User
    };
    div()
        .id(("detail_owner", idx))
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(13.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .cursor_pointer()
        .border_1()
        .border_color(if active { pal.brand } else { pal.border })
        .bg(if active { pal.brand_soft } else { rgba(0x00000000).into() })
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_todo_owner(todo_id, &value, cx);
        }))
        .child(
            svg()
                .path(chip_icon.path())
                .size(px(12.0))
                .text_color(if active { pal.brand } else { pal.text_quaternary }),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(if active { pal.brand } else { pal.text_secondary })
                .child(truncate(name, 8)),
        )
}

/// 球在谁手上的标记。
fn state_badge(state: crate::hand::HandState, pal: &Palette) -> impl IntoElement {
    let (fg, bg) = match state {
        crate::hand::HandState::Mine => (pal.text_tertiary, pal.chip_bg),
        crate::hand::HandState::Waiting => (pal.brand, pal.brand_soft),
        // 等我验收用警示色：这是欠在我自己的事，最容易烂尾
        crate::hand::HandState::AwaitingMe => (pal.danger, pal.danger_soft),
        crate::hand::HandState::Done => (pal.success, pal.chip_bg),
    };
    div()
        .h(px(22.0))
        .px(px(8.0))
        .rounded(px(11.0))
        .flex_none()
        .flex()
        .items_center()
        .bg(bg)
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(state.label())
}

/// 交接动作按钮。
fn action_btn(
    id: &'static str,
    label: &'static str,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    todo_id: u64,
    action: HandAction,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .border_1()
        .border_color(pal.border)
        .hover(|s| s.bg(pal.hover))
        .text_size(px(11.5))
        .text_color(pal.text_secondary)
        .on_click(cx.listener(move |this, _, _window, cx| {
            let note = String::new();
            match action {
                HandAction::Report => this.log_hand_report(todo_id, note, cx),
                HandAction::Accept => this.set_todo_done(todo_id, true, cx),
                HandAction::Reject => this.reject_hand(todo_id, note, 2, cx),
                HandAction::Assign => this.copy_assign_text(todo_id, cx),
                HandAction::Chase => this.copy_chase_text(todo_id, cx),
            }
        }))
        .child(label)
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
    let owner = todo.owner.clone();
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

    // ── 负责人 / 交接 ──
    // 用 flex_col 装三块：候选芯片 + 状态与操作 + 交接记录。
    // 详情面板只有 340px 宽，横向排会挤成一团。
    let mut owner_col = div().flex().flex_col().gap(px(6.0));

    // 候选：我自己 + 已出现过的负责人（复用标签那套自动收集，不用先建花名册）
    let mut owner_chips = div().flex().flex_wrap().gap(px(5.0));
    let cur_owner = owner.clone();
    owner_chips = owner_chips.child(owner_chip(
        0,
        "我自己",
        cur_owner.is_empty(),
        pal,
        cx,
        id,
        String::new(),
    ));
    for (i, name) in app.data.distinct_owners().into_iter().enumerate() {
        owner_chips = owner_chips.child(owner_chip(
            i + 1,
            &name.name,
            cur_owner == name.name,
            pal,
            cx,
            id,
            name.name.clone(),
        ));
    }
    owner_col = owner_col.child(owner_chips);

    // 手输新名字
    owner_col = owner_col.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(div().flex_1().min_w(px(0.0)).child(Input::new(&app.owner_input)))
            .child(
                div()
                    .id("owner_apply")
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .bg(pal.brand_soft)
                    .text_size(px(12.0))
                    .text_color(pal.brand)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.apply_owner_input(id, window, cx);
                    }))
                    .child("指派"),
            ),
    );

    // 状态 + 操作
    let state = crate::hand::hand_state(&owner, completed, &todo.hand_log);
    let mut act_row = div().flex().flex_wrap().items_center().gap(px(5.0));
    act_row = act_row.child(state_badge(state, pal));
    match state {
        crate::hand::HandState::Waiting => {
            act_row = act_row.child(action_btn(
                "hand_report",
                "记录他做完了",
                pal,
                cx,
                id,
                HandAction::Report,
            ));
            act_row = act_row.child(action_btn(
                "hand_chase",
                "复制催办",
                pal,
                cx,
                id,
                HandAction::Chase,
            ));
        }
        crate::hand::HandState::AwaitingMe => {
            act_row = act_row.child(action_btn(
                "hand_accept",
                "验收通过",
                pal,
                cx,
                id,
                HandAction::Accept,
            ));
            act_row = act_row.child(action_btn(
                "hand_reject",
                "退回",
                pal,
                cx,
                id,
                HandAction::Reject,
            ));
        }
        crate::hand::HandState::Mine => {
            act_row = act_row.child(action_btn(
                "hand_assign",
                "复制指派话术",
                pal,
                cx,
                id,
                HandAction::Assign,
            ));
        }
        crate::hand::HandState::Done => {}
    }
    if state != crate::hand::HandState::Mine && !matches!(state, crate::hand::HandState::Done) {
        act_row = act_row.child(action_btn(
            "hand_assign_copy",
            "复制指派话术",
            pal,
            cx,
            id,
            HandAction::Assign,
        ));
    }
    owner_col = owner_col.child(act_row);

    // 交接记录：最近几条，看得出转手几次、上次说了什么
    if !todo.hand_log.is_empty() {
        let mut log = div().flex().flex_col().gap(px(2.0));
        for (i, ev) in todo.hand_log.iter().rev().take(3).enumerate() {
            let when = due_label(ev.at, now);
            let body = if ev.note.trim().is_empty() {
                ev.kind.label().to_string()
            } else {
                format!("{} · {}", ev.kind.label(), truncate(&ev.note, 16))
            };
            log = log.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .flex_none()
                            .text_color(pal.text_quaternary)
                            .child(when),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_size(px(10.5))
                            .text_color(if i == 0 {
                                pal.text_secondary
                            } else {
                                pal.text_quaternary
                            })
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(body),
                    ),
            );
        }
        owner_col = owner_col.child(log);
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
        for (ci, cand) in cands.into_iter().enumerate() {
            // 先算好显示文本，再把 cand 交给闭包
            let shown = truncate(&cand.label, 12);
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
                        this.apply_candidate(id, &cand, window, cx);
                        cx.notify();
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
        .child(time_popover(app, id, due, *pal, cx))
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
                // 负责人 / 交接
                .child(field("负责人", pal, owner_col))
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
