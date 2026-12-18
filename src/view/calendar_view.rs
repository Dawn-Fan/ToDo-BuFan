//! 日历视图。阶段 C 先打通入口并给出占位说明，阶段 F 换成真正的月历网格。
//!
//! 占位页刻意保留一条出路（跳到甘特图周档）和一个真实数字（本月带日期的任务数），
//! 这样点了以后既不是死按钮，也能核对图标栏路由确实生效了。

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use crate::views::MainView;
use crate::{TodoApp, ViewMode};

/// 顶栏：与其它视图同一条 44px 标题带，切视图时头部不跳动。
fn header(pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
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
        .child(div().flex_1())
        .child(
            div()
                .id("calendar_use_gantt")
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
                    Tooltip::new("切到甘特图，并把缩放调到「周」").build(window, cx)
                })
                .on_click(cx.listener(|this, _, _window, cx| {
                    this.set_view_mode(ViewMode::Gantt, cx);
                    this.set_gantt_zoom(crate::gantt::Zoom::Week.to_u8(), cx);
                }))
                .child("先用甘特图看本月"),
        )
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let note = MainView::Calendar
        .pending_note()
        .unwrap_or("这个视图还没有内容。");
    let today = crate::gantt::today_from_ts(app.now);
    let month_count = crate::gantt::dated_in_month(&app.data.todos, today);

    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(header(pal, cx))
        .when_some(super::widgets::hint_bar(app, pal), |d, h| d.child(h))
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.0))
                .child(
                    div()
                        .size(px(56.0))
                        .rounded(px(16.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(pal.chip_bg)
                        .child(
                            svg()
                                .path(IconName::CalendarDays.path())
                                .size(px(28.0))
                                .text_color(pal.text_quaternary),
                        ),
                )
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child("日历视图开发中"),
                )
                .child(
                    div()
                        .w(px(420.0))
                        .text_size(px(12.5))
                        .line_height(px(20.0))
                        .text_align(TextAlign::Center)
                        .text_color(pal.text_secondary)
                        .child(note),
                )
                .child(
                    div()
                        .id("calendar_month_count")
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(999.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .bg(pal.chip_bg)
                        .text_size(px(12.0))
                        .text_color(pal.text_secondary)
                        .tooltip(move |window, cx| {
                            Tooltip::new("上线后这些任务会按月历铺进每一格").build(window, cx)
                        })
                        .child(format!("本月有 {month_count} 个带日期的任务")),
                ),
        )
}
