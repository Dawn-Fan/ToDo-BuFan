//! 日历视图：当月月历网格，每格摆出那天排的任务。
//!
//! 与甘特图的分工：日历回答「这个月排得怎么样、哪天是空的」，
//! 具体到几点交给点格子跳过去的甘特图日档，两边不重复做一套时间轴。

use chrono::{Datelike, NaiveDate, Weekday};
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use crate::gantt::{self, Zoom};
use crate::views::MainView;
use crate::{TodoApp, ViewMode, truncate};

/// 每格的高度。3 条任务 + 「+N」+ 日号，28px 一条刚好放得下。
const CELL_H: f32 = 116.0;
const TASK_H: f32 = 17.0;

/// 顶栏：标题 + 翻月 + 今天 + 去甘特图。
fn header(
    _app: &TodoApp,
    anchor: NaiveDate,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let entity = cx.entity();
    div()
        .h(px(44.0))
        .flex_none()
        .px(px(16.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .border_b_1()
        .border_color(pal.separator)
        .child(
            svg()
                .path(IconName::CalendarDays.path())
                .size(px(16.0))
                .text_color(pal.text_secondary),
        )
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text)
                .child(MainView::Calendar.formal_name()),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_tertiary)
                .child(format!("{}年{}月", anchor.year(), anchor.month())),
        )
        .child(div().flex_1())
        .child(head_btn("cal_prev", "‹", pal, entity.clone(), -1))
        .child(head_btn("cal_next", "›", pal, entity.clone(), 1))
        .child(
            div()
                .id("cal_today")
                .h(px(26.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .cursor_pointer()
                .border_1()
                .border_color(pal.border)
                .hover(|s| s.bg(pal.hover))
                .text_size(px(12.0))
                .text_color(pal.text_secondary)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| this.calendar_back_to_today(cx));
                })
                .child("今天"),
        )
        .child(
            div()
                .id("cal_gantt")
                .h(px(26.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .cursor_pointer()
                .bg(pal.brand_soft)
                .hover(|s| s.bg(pal.selected))
                .text_size(px(12.0))
                .text_color(pal.brand)
                .tooltip(move |window, cx| {
                    Tooltip::new("切到甘特图 24 小时视图看具体安排").build(window, cx)
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.gantt_zoom = Zoom::Day.to_u8();
                    this.set_view_mode(ViewMode::Gantt, cx);
                }))
                .child("看当天安排"),
        )
}

/// 顶栏的翻月箭头。
fn head_btn(
    id: &'static str,
    glyph: &'static str,
    pal: &Palette,
    app: Entity<TodoApp>,
    delta: i32,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(26.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .border_1()
        .border_color(pal.border)
        .hover(|s| s.bg(pal.hover))
        .on_click(move |_, _, cx| {
            app.update(cx, |this, cx| this.calendar_page(delta, cx));
        })
        .child(
            div()
                .text_size(px(14.0))
                .text_color(pal.text_secondary)
                .child(glyph),
        )
}

/// 格子里的一条任务。点它直接选中并打开详情。
fn cell_task(
    cell_day: NaiveDate,
    idx: usize,
    todo: &crate::model::Todo,
    now: i64,
    pal: &Palette,
    app: Entity<TodoApp>,
) -> impl IntoElement {
    let id = todo.id;
    let title = truncate(&todo.title, 10);
    let done = todo.completed;
    let overdue = !done && todo.due_at.is_some_and(|ts| ts < now);
    let due = todo.due_at;
    div()
        .id(("cal_task", cell_day.day() as usize * 100 + idx))
        .w_full()
        .h(px(TASK_H))
        .px(px(3.0))
        .rounded(px(3.0))
        .flex()
        .items_center()
        .gap(px(3.0))
        .cursor_pointer()
        .hover(|s| s.bg(pal.hover))
        .on_click(move |_, _, cx| {
            app.update(cx, |this, cx| {
                this.selected = Some(id);
                this.hint = None;
                cx.notify();
            });
        })
        .child(
            div()
                .size(px(5.0))
                .flex_none()
                .rounded_full()
                .bg(if done {
                    pal.text_quaternary
                } else if overdue {
                    pal.danger
                } else {
                    rgb(crate::priority_color(todo.priority)).into()
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(10.5))
                // GPUI 的 Div 没有删除线样式，已完成的改用「✓ + 最淡字色」表达
                .text_color(if done {
                    pal.text_quaternary
                } else {
                    pal.text_secondary
                })
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(if done {
                    format!("✓ {title}")
                } else {
                    title.clone()
                }),
        )
        .child(
            div()
                .text_size(px(9.0))
                .flex_none()
                .text_color(pal.text_quaternary)
                .child(due.map(|ts| clock_of(ts)).unwrap_or_default()),
        )
}

/// 时间戳 → 「09:30」，格子太窄放不下完整日期。
fn clock_of(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|dt| {
            use chrono::Timelike;
            let l = dt.with_timezone(&chrono::Local);
            format!("{:02}:{:02}", l.hour(), l.minute())
        })
        .unwrap_or_default()
}

/// 一个月历格子。
fn day_cell(
    idx: usize,
    day: NaiveDate,
    in_month: bool,
    is_today: bool,
    tasks: &[&crate::model::Todo],
    now: i64,
    pal: &Palette,
    app: Entity<TodoApp>,
) -> impl IntoElement {
    let hidden = gantt::day_overflow(tasks.len());
    let open_day = day;
    let entity = app.clone();
    div()
        .id(("cal_cell", idx))
        .flex_1()
        .h(px(CELL_H))
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .p(px(3.0))
        .gap(px(1.0))
        .cursor_pointer()
        .bg(if in_month {
            rgba(0x00000000).into()
        } else {
            pal.chip_bg
        })
        .border_b_1()
        .border_r_1()
        .border_color(pal.grid)
        .hover(|s| s.bg(pal.hover))
        .on_click(move |_, _, cx| {
            entity.update(cx, |this, cx| this.calendar_open_day(open_day, cx));
        })
        // 日号行：数字 + 「今天」标记，整行可点
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(2.0))
                .pb(px(2.0))
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(if is_today {
                            FontWeight::BOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if is_today {
                            pal.brand
                        } else if in_month {
                            pal.text_secondary
                        } else {
                            pal.text_quaternary
                        })
                        .child(day.day().to_string()),
                )
                .when(is_today, |d| {
                    d.child(
                        div()
                            .px(px(4.0))
                            .rounded(px(6.0))
                            .flex_none()
                            .bg(pal.brand)
                            .text_size(px(8.5))
                            .text_color(rgb(0xFFFFFF))
                            .child("今天"),
                    )
                }),
        )
        .children(tasks.iter().take(gantt::CELL_MAX_TASKS).enumerate().map(
            |(i, t)| cell_task(day, i, t, now, pal, app.clone()),
        ))
        .when(hidden > 0, |d| {
            d.child(
                div()
                    .px(px(3.0))
                    .text_size(px(9.5))
                    .text_color(pal.text_quaternary)
                    .child(format!("还有 {hidden} 项")),
            )
        })
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let anchor = app.calendar_anchor();
    let today = gantt::today_from_ts(app.now);
    let grid = gantt::month_grid(anchor);
    // 只按选中的清单收窄，保留已完成——月历要摆出「这天排过什么」（CAL-05）
    let todos = gantt::todos_in_selected_lists(&app.data.todos, &app.gantt_filter.list_ids);
    let entity = cx.entity();

    let mut grid_col = div().flex_1().min_h(px(0.0)).flex().flex_col();

    // 星期表头
    grid_col = grid_col.child(
        div()
            .h(px(26.0))
            .flex_none()
            .flex()
            .flex_row()
            .border_b_1()
            .border_color(pal.separator)
            .children(
                [
                    Weekday::Mon,
                    Weekday::Tue,
                    Weekday::Wed,
                    Weekday::Thu,
                    Weekday::Fri,
                    Weekday::Sat,
                    Weekday::Sun,
                ]
                .into_iter()
                .map(|w| {
                    let weekend = w == Weekday::Sat || w == Weekday::Sun;
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if weekend {
                            pal.text_quaternary
                        } else {
                            pal.text_tertiary
                        })
                        .child(gantt::weekday_label_cn(w))
                }),
            ),
    );

    // 6 周 × 7 天
    for week in 0..6 {
        let mut row = div()
            .flex()
            .flex_row()
            .flex_none()
            .w_full()
            .h(px(CELL_H));
        for i in 0..7 {
            let idx = week * 7 + i;
            let day = grid[idx];
            let tasks = gantt::day_tasks(todos.iter().copied(), day);
            row = row.child(day_cell(
                idx,
                day,
                day.year() == anchor.year() && day.month() == anchor.month(),
                day == today,
                &tasks,
                app.now,
                pal,
                entity.clone(),
            ));
        }
        grid_col = grid_col.child(row);
    }

    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(header(app, anchor, pal, cx))
        .when_some(super::widgets::hint_bar(app, pal), |d, h| d.child(h))
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scrollbar()
                .child(grid_col),
        )
        .child(footer(app, anchor, pal))
}

/// 底部统计：本月排了多少、还有几天是空的。
fn footer(app: &TodoApp, anchor: NaiveDate, pal: &Palette) -> impl IntoElement {
    let grid = gantt::month_grid(anchor);
    let in_month: Vec<NaiveDate> = grid
        .into_iter()
        .filter(|d| d.year() == anchor.year() && d.month() == anchor.month())
        .collect();
    let scoped = gantt::todos_in_selected_lists(&app.data.todos, &app.gantt_filter.list_ids);
    let month_count = gantt::dated_in_month(scoped.iter().copied(), anchor);
    let free_days = in_month
        .iter()
        .filter(|d| gantt::day_tasks(scoped.iter().copied(), **d).is_empty())
        .count();
    let list_name = list_scope_name(app);

    div()
        .h(px(30.0))
        .flex_none()
        .px(px(16.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .border_t_1()
        .border_color(pal.separator)
        .text_size(px(11.5))
        .text_color(pal.text_tertiary)
        .child(format!("本月 {month_count} 个带日期的任务"))
        .child(format!("{free_days} 天空着"))
        .when_some(list_name, |d, n| d.child(format!("清单：{n}")))
        .child(div().flex_1())
        .child("点日期 → 甘特图 24 小时")
}

/// 当前收窄到哪个清单；没选清单就是 `None`（此时不必在底部多嘴）。
fn list_scope_name(app: &TodoApp) -> Option<String> {
    let ids = &app.gantt_filter.list_ids;
    if ids.is_empty() {
        return None;
    }
    if ids.len() > 1 {
        return Some(format!("{} 个清单", ids.len()));
    }
    Some(
        app.data
            .lists
            .iter()
            .find(|l| l.id == ids[0])
            .map(|l| l.name.clone())
            .unwrap_or_else(|| format!("清单 {}", ids[0])),
    )
}
