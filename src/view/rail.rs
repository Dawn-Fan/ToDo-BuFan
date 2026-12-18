//! 最左图标栏：视图切换（任务 / 日历 / 甘特图 / 统计）与全局操作。
//!
//! 对应滴答清单最左侧那条窄栏。视图按钮是「图标 + 常驻小字」——只有图标时
//! 甘特图和统计很容易被点错，光靠悬停又看不见（需求 4）。文字之外再叠一层
//! `Tooltip` 说明每个视图用来干什么，文字讲「是什么」，悬停讲「做什么」。

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use crate::views::MainView;
use crate::{Nav, SmartList, TodoApp, ViewMode};

/// 图标栏整体宽度。56px 放不下「甘特图」三个字，72px 是留给 10px 小字的最小可用值。
const RAIL_WIDTH: f32 = 72.0;
/// 单个视图按钮的尺寸（图标在上、文字在下）。
const ITEM_WIDTH: f32 = 60.0;
const ITEM_HEIGHT: f32 = 46.0;
/// 底部操作按钮保持纯图标。
const ICON_ONLY: f32 = 36.0;

fn icon_of(view: MainView) -> IconName {
    match view {
        MainView::Tasks => IconName::ListTodo,
        MainView::Calendar => IconName::CalendarDays,
        MainView::Gantt => IconName::ChartGantt,
        MainView::Stats => IconName::ChartColumnBig,
    }
}

/// 视图按钮：图标 + 常驻小字 + 悬停说明。
///
/// `dim` 用于还没落地的视图——照常可点（点进去是占位页），但配色降一档，
/// 避免用户以为它和已实现的视图等价。
fn rail_item(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    tip: &'static str,
    active: bool,
    dim: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(ITEM_WIDTH))
        .h(px(ITEM_HEIGHT))
        .flex_none()
        .rounded(px(9.0))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .cursor_pointer()
        .bg(if active {
            pal.brand_soft
        } else {
            rgba(0x00000000).into()
        })
        .hover(|s| s.bg(if active { pal.brand_soft } else { pal.hover }))
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }))
        .child(
            svg()
                .path(icon.path())
                .size(px(16.0))
                .text_color(if active {
                    pal.brand
                } else if dim {
                    pal.text_quaternary
                } else {
                    pal.text_secondary
                }),
        )
        .child(
            div()
                .text_size(px(10.0))
                .line_height(px(12.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    pal.brand
                } else if dim {
                    pal.text_quaternary
                } else {
                    pal.text_secondary
                })
                .child(label),
        )
}

/// 底部纯图标按钮，说明只放在悬停里。
fn rail_icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    tip: &'static str,
    active: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(ICON_ONLY))
        .flex_none()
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
        .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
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

    let rail = div()
        .w(px(RAIL_WIDTH))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .pt(px(12.0))
        .pb(px(10.0))
        .gap(px(4.0))
        .bg(pal.rail_bg)
        .border_r_1()
        .border_color(pal.separator)
        // 顶部头像
        .child(
            div()
                .id("rail_avatar")
                .size(px(34.0))
                .rounded_full()
                .mb(px(8.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(pal.brand)
                .tooltip(move |window, cx| {
                    Tooltip::new("Todo不烦 · 数据只存在本机").build(window, cx)
                })
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(0xFFFFFF))
                        .child("滴"),
                ),
        );

    // 四个视图：顺序由 MainView::ALL 决定，图标栏不再单独排一遍
    let rail = MainView::ALL.into_iter().fold(rail, |rail, view| {
        rail.child(rail_item(
            view.key(),
            icon_of(view),
            view.rail_label(),
            view.tip(),
            mode == view,
            !view.ready(),
            pal,
            cx,
            move |this, _window, cx| this.set_view_mode(view, cx),
        ))
    });

    rail.child(div().flex_1())
        // 底部全局操作
        .child(rail_icon_button(
            "rail_sidebar",
            IconName::PanelLeft,
            crate::views::action_tip("sidebar"),
            !app.sidebar_collapsed,
            pal,
            cx,
            |this, _, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            },
        ))
        .child(rail_icon_button(
            "rail_theme",
            if app.is_dark {
                IconName::Sun
            } else {
                IconName::Moon
            },
            crate::views::action_tip("theme"),
            false,
            pal,
            cx,
            |this, _, cx| this.switch_theme(cx),
        ))
        // 到期提醒：角标是数字，点击直接进「已过期」清单
        .child(
            div()
                .relative()
                .flex_none()
                .child(rail_icon_button(
                    "rail_bell",
                    IconName::Bell,
                    crate::views::action_tip("bell"),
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
                            .top(px(-2.0))
                            .right(px(-1.0))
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
