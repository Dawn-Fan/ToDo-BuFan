//! 最左图标栏：视图切换（任务 / 日历 / 甘特图 / 统计）与全局操作。
//!
//! 最左侧的窄栏。视图按钮是「图标 + 常驻小字」——只有图标时
//! 甘特图和统计很容易被点错，光靠悬停又看不见（需求 4）。文字之外再叠一层
//! `Tooltip` 说明每个视图用来干什么，文字讲「是什么」，悬停讲「做什么」。

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::{card_shadow, Palette};
use crate::views::MainView;
use crate::{Nav, SmartList, TodoApp, ViewMode, due_label, logic, truncate};

/// 左上角 logo。与托盘 / 文件图标同源（都从 assets/logo-src.jpg 派生），
/// 所以三处看到的是同一个品牌形象。
static LOGO_PNG: &[u8] = include_bytes!("../../assets/logo.png");

/// 图标栏整体宽度。56px 放不下「甘特图」三个字，72px 是留给 10px 小字的最小可用值。
/// 日档推算时间轴可用宽度时要用同一个数，所以常量放在 `gantt` 里共用。
const RAIL_WIDTH: f32 = crate::gantt::RAIL_W;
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
        MainView::Pipeline => IconName::SquareKanban,
        MainView::Stats => IconName::ChartColumnBig,
        MainView::People => IconName::Users,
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
        .when(active, |d| d.shadow(card_shadow(pal)))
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
        .when(active, |d| d.shadow(card_shadow(pal)))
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

/// 提醒面板的一条：点它直接选中任务并回到任务视图。
pub fn reminder_row(
    idx: usize,
    r: &logic::Reminder,
    pal: &Palette,
    app: Entity<TodoApp>,
) -> impl IntoElement {
    let title = r.title.clone();
    let due = r.due;
    let id = r.id;
    div()
        .id(("rem_row", idx))
        .w_full()
        .h(px(30.0))
        .px(px(8.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(pal.hover))
        .on_click(move |_, window, cx| {
            app.update(cx, |this, cx| {
                // 统一走 focus_todo：它会顺带切视图、解掉挡住该任务的导航与范围，
                // 并把「替你改了什么」写进提示条
                this.focus_todo(id, window, cx);
            });
        })
        .child(
            div()
                .size(px(6.0))
                .flex_none()
                .rounded_full()
                .bg(match r.kind {
                    logic::ReminderKind::Overdue => pal.danger,
                    logic::ReminderKind::AwaitingMe => pal.brand,
                    // 该催了用橙色：还没到「已经逾期」的红，但需要我动一下
                    logic::ReminderKind::Chase => rgb(crate::view::palette::FLAG_MEDIUM).into(),
                    logic::ReminderKind::Today => pal.brand,
                    logic::ReminderKind::Upcoming => pal.text_quaternary,
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(12.0))
                .text_color(pal.text)
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                // 带上负责人，否则「该催了」列出一堆任务却不知道催谁
                .child(if r.owner.is_empty() {
                    truncate(&title, 14)
                } else {
                    format!("{} · {}", truncate(&title, 10), truncate(&r.owner, 5))
                }),
        )
        .child(
            div()
                .text_size(px(11.0))
                .flex_none()
                .text_color(if r.kind == logic::ReminderKind::Overdue {
                    pal.danger
                } else {
                    pal.text_tertiary
                })
                .child(due_label(due, due)),
        )
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let mode = app.view_mode;
    // 铃铛是「提醒中心」，不是「已过期」的别名（需求 2）：
    // 角标数的是需要现在处理的全部条目，点开能看到已过期 / 今天 / 未来 7 天三档。
    let badge = logic::reminder_count(&app.data.todos, app.now, app.data.settings.chase_grace_days);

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
            // 左上角 logo 用应用图标本体，而不是一个字母。
            // 之前这里写着「滴」——是改名时漏掉的旧品牌遗留，
            // 与「避免与嘀嗒清单混淆」这个改名初衷直接冲突。
            // 素材是用户提供的图（assets/logo.png），与托盘 / 文件图标同源。
            img(ImageSource::Image(Arc::new(Image::from_bytes(
                ImageFormat::Png,
                LOGO_PNG.to_vec(),
            ))))
            .size(px(34.0))
            .rounded_full()
            .mb(px(8.0))
            .flex_none()
            .tooltip(move |window, cx| {
                Tooltip::new("Todo不烦 · 数据只存在本机").build(window, cx)
            }),
        );

    // 四个视图：顺序由 MainView::ALL 决定，图标栏不再单独排一遍。
    // 流水线被设置关掉时直接不渲染这个按钮（省得点进去是空页）。
    let pipeline_on = app.data.settings.pipeline_enabled;
    let rail = MainView::ALL
        .into_iter()
        .filter(|v| *v != MainView::Pipeline || pipeline_on)
        .fold(rail, |rail, view| {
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
        // 设置面板入口：占用右侧详情栏，所以在任何视图都能打开
        .child(rail_icon_button(
            "rail_settings",
            IconName::Settings,
            "设置：主题、滚动条、提醒档位、界面密度与回收站策略",
            app.show_settings,
            pal,
            cx,
            |this, _, cx| this.toggle_settings(cx),
        ))
        // 提醒中心：角标数的是「需要现在处理」的全部条目，点开是一个面板，
        // 而不是直接把铃铛等同于「已过期」清单（需求 2）
        .child(
            div()
                .relative()
                .flex_none()
                .child(rail_icon_button(
                    "rail_bell",
                    IconName::Bell,
                    crate::views::action_tip("bell"),
                    app.reminder_open,
                    pal,
                    cx,
                    |this, _, cx| this.toggle_reminders(cx),
                ))
                .when(badge > 0, |d| {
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
                                    .child(format!("{badge}")),
                            ),
                    )
                })
                // 面板本体仍由根节点渲染：挂在铃铛的 relative 容器里
                // 会被图标栏 72px 的宽度裁掉。
        )
}

/// 铃铛点开的提醒面板。
pub fn reminder_panel(
    app: &TodoApp,
    pal: &Palette,
    app_entity: Entity<TodoApp>,
) -> impl IntoElement {
    let s = app.data.settings.clone();
    let reminders = logic::build_reminders(&app.data.todos, app.now, s.reminder_per_group, s.chase_grace_days);
    let total = logic::reminder_count(&app.data.todos, app.now, s.chase_grace_days);
    let mut panel = div()
        .w(px(248.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .pb(px(4.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child("提醒"),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_tertiary)
                        .child(format!("{total} 项待处理")),
                ),
        );

    if reminders.is_empty() {
        return panel.child(
            div()
                .py(px(22.0))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.0))
                .child(
                    svg()
                        .path(IconName::CircleCheck.path())
                        .size(px(22.0))
                        .text_color(pal.success),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(pal.text_tertiary)
                        .child("近 7 天没有待办，轻松一下"),
                ),
        );
    }

    let overdue = app.smart_count(SmartList::Overdue);
    let mut last_kind: Option<logic::ReminderKind> = None;
    for (i, r) in reminders.iter().enumerate() {
        if Some(r.kind) != last_kind {
            last_kind = Some(r.kind);
            panel = panel.child(
                div()
                    .pt(px(6.0))
                    .pb(px(2.0))
                    .text_size(px(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if r.kind == logic::ReminderKind::Overdue {
                        pal.danger
                    } else {
                        pal.text_quaternary
                    })
                    .child(r.kind.title()),
            );
        }
        panel = panel.child(reminder_row(i, r, pal, app_entity.clone()));
    }

    // 想一次看全部逾期，还是走侧边栏那个清单——铃铛只做入口，不做副本
    panel.child(
        div()
            .id("rem_open_overdue")
            .mt(px(6.0))
            .h(px(26.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(pal.chip_bg)
            .hover(|s| s.bg(pal.hover))
            .text_size(px(11.5))
            .text_color(pal.text_secondary)
            .on_click(move |_, _, cx| {
                app_entity.update(cx, |this, cx| {
                    this.set_nav(Nav::Smart(SmartList::Overdue), cx);
                    this.set_view_mode(ViewMode::Tasks, cx);
                });
            })
            .child(format!("打开「已过期」清单（{overdue}）")),
    )
}
