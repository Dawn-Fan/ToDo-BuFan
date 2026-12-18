//! 最左窄图标栏：视图切换（任务 / 甘特图 / 统计）与全局操作。
//!
//! 对应滴答清单最左侧那条窄栏：顶部头像，中部视图图标，底部同步 / 通知 / 帮助。

use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use crate::{Nav, SmartList, TodoApp, ViewMode};

/// 一个图标栏按钮。`active` 时用品牌色底 + 品牌色图标。
fn rail_button(
    id: impl Into<ElementId>,
    icon: IconName,
    active: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(36.0))
        .rounded(px(9.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(if active {
            pal.brand_soft
        } else {
            rgba(0x00000000).into()
        })
        .hover(|s| s.bg(if active { pal.brand_soft } else { pal.hover }))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }))
        .child(
            svg()
                .path(icon.path())
                .size(px(18.0))
                .text_color(if active { pal.brand } else { pal.text_secondary }),
        )
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let mode = app.view_mode;
    // 铃铛角标改成「已过期数量」，而不是只判断有没有提醒——有数字才有信息量
    let overdue_count = app.smart_count(SmartList::Overdue);
    let on_overdue = app.nav == Nav::Smart(SmartList::Overdue);

    div()
        .w(px(56.0))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .py(px(12.0))
        .gap(px(6.0))
        .bg(pal.rail_bg)
        .border_r_1()
        .border_color(pal.separator)
        // 顶部头像
        .child(
            div()
                .size(px(34.0))
                .rounded_full()
                .mb(px(8.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(pal.brand)
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xFFFFFF))
                        .child("滴"),
                ),
        )
        // 视图切换
        .child(rail_button(
            "rail_tasks",
            IconName::ListTodo,
            mode == ViewMode::Tasks,
            pal,
            cx,
            |this, _, cx| this.set_view_mode(ViewMode::Tasks, cx),
        ))
        .child(rail_button(
            "rail_gantt",
            IconName::ChartGantt,
            mode == ViewMode::Gantt,
            pal,
            cx,
            |this, _, cx| this.set_view_mode(ViewMode::Gantt, cx),
        ))
        .child(rail_button(
            "rail_stats",
            IconName::ChartColumnBig,
            mode == ViewMode::Stats,
            pal,
            cx,
            |this, _, cx| this.set_view_mode(ViewMode::Stats, cx),
        ))
        // 占位，把底部操作推到最下
        .child(div().flex_1())
        // 底部全局操作
        .child(rail_button(
            "rail_sidebar",
            IconName::PanelLeft,
            !app.sidebar_collapsed,
            pal,
            cx,
            |this, _, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            },
        ))
        .child(rail_button(
            "rail_theme",
            if app.is_dark {
                IconName::Sun
            } else {
                IconName::Moon
            },
            false,
            pal,
            cx,
            |this, _, cx| this.switch_theme(cx),
        ))
        // 到期提醒角标
        .child(
            div()
                .relative()
                .child(rail_button(
                    "rail_bell",
                    IconName::Bell,
                    on_overdue,
                    pal,
                    cx,
                    |this, _, cx| {
                        // 从「跳到今天」改为「跳到已过期」：铃铛语义就是逾期
                        this.set_nav(Nav::Smart(SmartList::Overdue), cx);
                        this.set_view_mode(ViewMode::Tasks, cx);
                    },
                ))
                .when(overdue_count > 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(2.0))
                            .right(px(1.0))
                            .h(px(14.0))
                            .px(px(4.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(pal.danger)
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(Rgba {
                                        r: 1.0,
                                        g: 1.0,
                                        b: 1.0,
                                        a: 1.0,
                                    })
                                    .child(format!("{overdue_count}")),
                            ),
                    )
                }),
        )
}
