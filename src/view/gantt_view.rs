//! 甘特图视图：左侧任务树 + 右侧时间轴条形图。
//!
//! 支持日 / 周 / 月三档缩放，今天红线，条形用「浅色轨道 + 实心进度」表示完成度，
//! 逾期任务标红，已完成任务置灰；任务标题放在条形右侧，避免与进度填充抢对比度。

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use super::widgets::{circle_checkbox, empty_state};
use crate::gantt::{Timeline, Zoom, build_bars};
use crate::{TodoApp, truncate};

/// 左侧任务树列宽。
const TREE_WIDTH: f32 = 260.0;
/// 每行高度。
const ROW_HEIGHT: f32 = 34.0;
/// 表头高度。
const HEAD_HEIGHT: f32 = 36.0;

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let zoom = Zoom::from_u8(app.gantt_zoom);
    let timeline = Timeline::build(app.now, zoom);
    let visible = app.visible_todos();
    let bars = build_bars(&visible, &timeline);

    // 参与甘特图的任务（与条形一一对应）
    let rows: Vec<_> = visible
        .iter()
        .filter(|t| bars.iter().any(|b| b.todo_id == t.id))
        .collect();

    // ── 顶部工具栏 ──
    let toolbar = div()
        .h(px(52.0))
        .flex_none()
        .px(px(20.0))
        .flex()
        .items_center()
        .justify_between()
        .border_b_1()
        .border_color(pal.separator)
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
                        .child("甘特图"),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(pal.text_tertiary)
                        .child(format!("{} 个任务有排期", rows.len())),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .children([Zoom::Day, Zoom::Week, Zoom::Month].into_iter().map(|z| {
                    let active = z == zoom;
                    let level = z.to_u8() as usize;
                    div()
                        .id(("zoom", level))
                        .h(px(28.0))
                        .px(px(12.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .bg(if active {
                            pal.brand_soft
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(|s| s.bg(if active { pal.brand_soft } else { pal.hover }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.gantt_zoom = level as u8;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(if active { pal.brand } else { pal.text_secondary })
                                .child(z.label()),
                        )
                })),
        );

    if rows.is_empty() {
        return div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(toolbar)
            .child(empty_state(
                IconName::ChartGantt,
                "还没有带日期的任务，给任务加上截止时间即可生成甘特图",
                pal,
            ))
            .into_any_element();
    }

    // ── 表头：时间刻度 ──
    let mut tick_row = div().flex().items_center().h(px(HEAD_HEIGHT)).flex_none();
    for t in &timeline.ticks {
        tick_row = tick_row.child(
            div()
                .w(px(zoom.cell_width()))
                .h_full()
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .border_l_1()
                .border_color(pal.grid)
                .bg(if t.is_weekend {
                    pal.weekend
                } else {
                    rgba(0x00000000).into()
                })
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(if t.is_weekend {
                            pal.text_quaternary
                        } else {
                            pal.text_tertiary
                        })
                        .child(t.label.clone()),
                ),
        );
    }

    // ── 左侧任务树 ──
    let tree = div()
        .w(px(TREE_WIDTH))
        .flex_none()
        .flex()
        .flex_col()
        .border_r_1()
        .border_color(pal.separator)
        .child(
            div()
                .h(px(HEAD_HEIGHT))
                .flex_none()
                .px(px(12.0))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(pal.grid)
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.text_tertiary)
                        .child("任务"),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .children(rows.iter().map(|todo| {
                    let id = todo.id;
                    let selected = app.selected == Some(id);
                    let done = todo.completed;
                    let title = todo.title.clone();
                    let progress = todo.progress();
                    div()
                        .id(("tree_row", id))
                        .w_full()
                        .h(px(ROW_HEIGHT))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .border_b_1()
                        .border_color(pal.grid)
                        .bg(if selected {
                            pal.selected
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(|s| s.bg(if selected { pal.selected } else { pal.hover }))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_todo(Some(id), window, cx);
                        }))
                        .child(circle_checkbox(
                            ("gantt_chk", id),
                            done,
                            pal.brand,
                            pal,
                            cx,
                            move |this, _, cx| this.toggle_todo(id, cx),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .text_size(px(13.0))
                                .text_color(if done { pal.text_tertiary } else { pal.text })
                                .when(done, |d| d.line_through())
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(truncate(&title, 22)),
                        )
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(pal.text_tertiary)
                                .child(format!("{progress}%")),
                        )
                })),
        );

    // ── 右侧时间轴画布 ──
    let mut canvas_rows = div().flex().flex_col();
    for todo in &rows {
        let id = todo.id;
        let bar = bars.iter().find(|b| b.todo_id == id).cloned();

        let mut canvas = div()
            .relative()
            .w(px(timeline.total_width()))
            .h(px(ROW_HEIGHT))
            .flex_none()
            .border_b_1()
            .border_color(pal.grid);

        // 背景网格（周末底色）
        for t in timeline.ticks.iter() {
            let x = timeline.x_of(t.date);
            canvas = canvas.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(0.0))
                    .w(px(zoom.cell_width()))
                    .h_full()
                    .bg(if t.is_weekend {
                        pal.weekend
                    } else {
                        rgba(0x00000000).into()
                    }),
            );
        }

        // 今天红线：先画，条形与标题压在它上面，避免红线把文字劈成两半
        if let Some(x) = timeline.today_x {
            canvas = canvas.child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(0.0))
                    .w(px(2.0))
                    .h_full()
                    .bg(pal.danger),
            );
        }

        if let Some(b) = bar {
            let base: Hsla = if b.completed {
                pal.text_quaternary
            } else if b.overdue {
                pal.danger
            } else {
                rgb(crate::priority_color(b.priority)).into()
            };
            // 轨道用主色的浅色版，进度用主色实心：即使进度为 0 也能看清条形范围
            let track = Hsla { a: 0.22, ..base };
            let ratio = (b.progress.min(100) as f32) / 100.0;
            let bar_title = b.title.clone();
            let label_x = b.x + b.width + 8.0;
            canvas = canvas.child(
                div()
                    .id(("bar", b.todo_id))
                    .absolute()
                    .left(px(b.x))
                    .top(px(7.0))
                    .w(px(b.width))
                    .h(px(ROW_HEIGHT - 14.0))
                    .rounded(px(5.0))
                    .bg(track)
                    .overflow_hidden()
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_todo(Some(id), window, cx);
                    }))
                    // 进度填充
                    .child(
                        div()
                            .absolute()
                            .left(px(0.0))
                            .top(px(0.0))
                            .h_full()
                            .w(px(b.width * ratio))
                            .bg(base),
                    ),
            );
            // 标题放在条形右侧外部：条形内同时存在深浅两种底色，放文字必然有一半看不清
            canvas = canvas.child(
                div()
                    .absolute()
                    .left(px(label_x))
                    .top(px(0.0))
                    .h_full()
                    .max_w(px(220.0))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(if b.completed {
                                pal.text_tertiary
                            } else {
                                pal.text_secondary
                            })
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(truncate(&bar_title, 18)),
                    ),
            );
        }

        canvas_rows = canvas_rows.child(canvas);
    }

    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(toolbar)
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(tree)
                // 右侧时间轴（横向可滚动）
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .overflow_x_scrollbar()
                        .flex()
                        .flex_col()
                        .child(tick_row)
                        .child(
                            div()
                                .flex_1()
                                .min_h(px(0.0))
                                .overflow_y_scrollbar()
                                .child(canvas_rows),
                        ),
                ),
        )
        .into_any_element()
}
