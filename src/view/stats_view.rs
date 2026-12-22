//! 统计视图：任务分布、完成率、优先级构成、清单负载。

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::{card_shadow, Palette};
use super::widgets::{empty_state, progress_bar};
use crate::model::Priority;
use crate::{Group, TodoApp, group_of, truncate};

/// 一张统计卡片：标题 + 大数字 + 副标题。
fn stat_card(
    id: &'static str,
    label: &'static str,
    value: String,
    sub: String,
    accent: Hsla,
    pal: &Palette,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .min_w(px(150.0))
        .p(px(16.0))
        .rounded(px(10.0))
        .bg(pal.panel_bg)
        .shadow(card_shadow(pal.is_dark))
        .border_1()
        .border_color(pal.border)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_tertiary)
                .child(label),
        )
        .child(
            div()
                .text_size(px(26.0))
                .font_weight(FontWeight::BOLD)
                .text_color(accent)
                .child(value),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_tertiary)
                .child(sub),
        )
}

/// 一个横向条形统计行的三段内容：名称 / 条 / 数值。
///
/// 之所以拆成「内容」而不是一个完整的行，是因为负责人行要在外面再套一层
/// 可点击容器：如果容器和行都带 `id`（都是 stateful 元素），点击会命中到内层，
/// 外层的 `on_click` 收不到。让内层保持无 id 的裸 div 就正常了
/// （见 IMPLEMENTATION-NOTES §4.31）。
fn bar_cells(
    label: String,
    color: Hsla,
    value: usize,
    max: usize,
    pal: &Palette,
) -> Vec<AnyElement> {
    let ratio = if max == 0 {
        0.0
    } else {
        value as f32 / max as f32
    };
    vec![
        div()
            .w(px(84.0))
            .flex_none()
            .text_size(px(12.5))
            .text_color(pal.text_secondary)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(label)
            .into_any_element(),
        div()
            .flex_1()
            .h(px(8.0))
            .rounded(px(4.0))
            .bg(pal.chip_bg)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(px((260.0 * ratio).max(if value > 0 { 6.0 } else { 0.0 })))
                    .rounded(px(4.0))
                    .bg(color),
            )
            .into_any_element(),
        div()
            .w(px(36.0))
            .flex_none()
            .text_size(px(12.0))
            .text_color(pal.text_tertiary)
            .child(value.to_string())
            .into_any_element(),
    ]
}

/// 一个横向条形统计行：名称 + 条 + 数值（不可点击）。
fn bar_row(
    id: impl Into<ElementId>,
    label: String,
    color: Hsla,
    value: usize,
    max: usize,
    pal: &Palette,
) -> impl IntoElement {
    div()
        .id(id)
        .w_full()
        .flex()
        .items_center()
        .gap(px(10.0))
        .h(px(28.0))
        .children(bar_cells(label, color, value, max, pal))
}

/// 一个区块标题。
fn block_title(text: &'static str, pal: &Palette) -> impl IntoElement {
    div()
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(pal.text)
        .child(text)
}

pub fn render(app: &TodoApp, pal: &Palette, _cx: &mut Context<TodoApp>) -> impl IntoElement {
    let now = app.now;
    // 跟随侧边栏范围（清单 + 负责人），但保留已完成——否则完成率会被算成 100%。
    // 这里刻意不用 gantt_todos()，那个默认还叠了「隐藏已完成」。
    let todos: Vec<&crate::model::Todo> =
        crate::gantt::scoped_todos(&app.data.todos, &app.gantt_filter);
    let total = todos.len();
    let done = todos.iter().filter(|t| t.completed).count();
    let open = total - done;
    let overdue = todos.iter().filter(|t| t.is_overdue()).count();
    let in_progress = todos.iter().filter(|t| t.is_in_progress()).count();
    let rate = if total == 0 {
        0
    } else {
        ((done as f64 / total as f64) * 100.0).round() as u8
    };
    // 收窄生效时必须在标题旁说明范围，否则数字变了没人知道为什么。
    // 文案统一由 GanttFilter::scope_note 生成，日历那边用的是同一个函数。
    let list_note = app
        .gantt_filter
        .scope_note(&app.data.lists)
        .map(|s| format!("· 只统计 {s}"));

    let toolbar = div()
        .h(px(52.0))
        .flex_none()
        .px(px(20.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .border_b_1()
        .border_color(pal.separator)
        .child(
            div()
                .text_size(px(18.0))
                .font_weight(FontWeight::BOLD)
                .text_color(pal.text)
                .child("统计"),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_tertiary)
                .child(format!("共 {total} 个任务")),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.brand)
                .child(list_note.clone().unwrap_or_default()),
        );

    if total == 0 {
        return div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(toolbar)
            .when_some(super::widgets::hint_bar(app, pal), |d, h| d.child(h))
            .child(empty_state(
                IconName::ChartColumnBig,
                "还没有任务数据，先去添加几个任务吧",
                pal,
            ))
            .into_any_element();
    }

    // ── 概览卡片 ──
    let cards = div()
        .w_full()
        .flex()
        .flex_wrap()
        .gap(px(12.0))
        .child(stat_card(
            "stat_total",
            "全部任务",
            total.to_string(),
            format!("{open} 个未完成"),
            pal.text,
            pal,
        ))
        .child(stat_card(
            "stat_done",
            "已完成",
            done.to_string(),
            format!("完成率 {rate}%"),
            pal.success,
            pal,
        ))
        .child(stat_card(
            "stat_overdue",
            "已逾期",
            overdue.to_string(),
            if overdue == 0 {
                "没有逾期任务".to_string()
            } else {
                "需要尽快处理".to_string()
            },
            if overdue == 0 { pal.text } else { pal.danger },
            pal,
        ))
        .child(stat_card(
            "stat_progress",
            "进行中",
            in_progress.to_string(),
            "已到开始时间".to_string(),
            pal.brand,
            pal,
        ));

    // ── 完成率进度条 ──
    let rate_block = div()
        .w_full()
        .p(px(16.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(pal.border)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(block_title("总体完成率", pal))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(progress_bar(rate, pal.success, pal.chip_bg, 420.0))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(format!("{rate}%")),
                ),
        );

    // ── 按分组统计 ──
    let group_counts: Vec<(Group, usize)> = Group::all()
        .into_iter()
        .map(|g| {
            let n = todos.iter().filter(|t| group_of(t, now) == g).count();
            (g, n)
        })
        .filter(|(_, n)| *n > 0)
        .collect();
    let group_max = group_counts.iter().map(|(_, n)| *n).max().unwrap_or(1);
    let mut group_block = div()
        .flex_1()
        .min_w(px(300.0))
        .p(px(16.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(pal.border)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(block_title("时间分布", pal));
    for (g, n) in &group_counts {
        let color = if *g == Group::Overdue {
            pal.danger
        } else if *g == Group::Done {
            pal.success
        } else {
            pal.brand
        };
        group_block = group_block.child(bar_row(
            ("grp", *g as usize),
            g.title().to_string(),
            color,
            *n,
            group_max,
            pal,
        ));
    }

    // ── 按优先级统计 ──
    let prio_counts: Vec<(Priority, usize)> = Priority::all()
        .into_iter()
        .map(|p| {
            let n = todos.iter().filter(|t| t.priority == p).count();
            (p, n)
        })
        .collect();
    let prio_max = prio_counts.iter().map(|(_, n)| *n).max().unwrap_or(1);
    let mut prio_block = div()
        .flex_1()
        .min_w(px(300.0))
        .p(px(16.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(pal.border)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(block_title("优先级构成", pal));
    for (p, n) in &prio_counts {
        prio_block = prio_block.child(bar_row(
            ("prio", *p as usize),
            format!("{}优先级", p.label()),
            rgb(crate::priority_color(*p)).into(),
            *n,
            prio_max,
            pal,
        ));
    }

    // ── 按清单统计 ──
    let list_counts: Vec<(String, u32, usize)> = app
        .data
        .lists
        .iter()
        .map(|l| {
            let n = todos.iter().filter(|t| t.list_id == l.id).count();
            (l.name.clone(), l.color, n)
        })
        .filter(|(_, _, n)| *n > 0)
        .collect();
    let list_max = list_counts.iter().map(|(_, _, n)| *n).max().unwrap_or(1);
    let mut list_block = div()
        .w_full()
        .p(px(16.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(pal.border)
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(block_title("清单负载", pal));
    for (i, (name, color, n)) in list_counts.iter().enumerate() {
        list_block = list_block.child(bar_row(
            ("lst", i),
            truncate(name, 8),
            rgb(*color).into(),
            *n,
            list_max,
            pal,
        ));
    }

    // ── 按负责人：谁压了多少、谁在等我 ──
    // 只有真的派活给别人时才出现，纯个人使用不会多出一块只有「我自己」的卡片。
    let owner_stats = app.data.distinct_owners();
    let my_open = app.data.my_open_count();
    let owner_block = if owner_stats.is_empty() {
        None
    } else {
        // 「我自己」也要参与刻度，否则这张卡只能回答「他忙不忙」，
        // 回答不了「我是不是那个瓶颈」——后者才是派活的人真正想看的。
        let max_open = owner_stats
            .iter()
            .map(|o| o.open)
            .chain(std::iter::once(my_open))
            .max()
            .unwrap_or(1)
            .max(1);
        let mut block = div()
            .w_full()
            .p(px(16.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(block_title("按负责人", pal))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(pal.text_tertiary)
                    .child(match app.gantt_filter.owner.as_deref() {
                        None => "负荷对比 · 在左侧「负责人」里点名字可只看这个人".to_string(),
                        Some(name) if name.trim().is_empty() => {
                            "当前只看「我自己」· 再点左侧同名一次取消".to_string()
                        }
                        Some(name) => format!("当前只看「{name}」· 再点左侧同名一次取消"),
                    }),
            );
        // 这张卡**只做读数，不做入口**：范围切换的唯一入口是左侧「负责人」。
        // 一开始也给这些行加了 on_click，实测「第一下生效、之后怎么点都没反应」
        // ——行被点亮（背景变化 + 整页重排）之后，这一行的点击再也送不到
        // `on_click`。查了嵌套 stateful 元素、坐标、提示条位移都排除不掉，
        // 与其留一个时灵时不灵的入口，不如只留一个能用的（见 §4.31）。
        let lens = app.gantt_filter.owner.clone();
        block = block.child(bar_row(
            ("own", 0usize),
            match lens.as_deref() {
                Some(name) if name.trim().is_empty() => "▸ 我自己".to_string(),
                _ => "我自己".to_string(),
            },
            pal.text_quaternary,
            my_open,
            max_open,
            pal,
        ));
        for (i, o) in owner_stats.iter().enumerate() {
            let active = lens.as_deref() == Some(o.name.as_str());
            let label = if active {
                format!("▸ {}", truncate(&o.name, 7))
            } else {
                truncate(&o.name, 8)
            };
            block = block.child(bar_row(
                ("own", i + 1),
                label,
                pal.brand,
                o.open,
                max_open,
                pal,
            ));
            // 把「等我验收」单独标出来：那一格压的是我自己，最容易漏
            if o.awaiting_me > 0 {
                block = block.child(
                    div()
                        .pl(px(10.0))
                        .text_size(px(11.0))
                        .text_color(pal.danger)
                        .child(format!("其中 {} 项等我验收", o.awaiting_me)),
                );
            }
        }
        Some(block)
    };

    // ── 团队负荷看板 ──
    // 比上面的负荷条更「看板」：每人一张卡，列出 在办/逾期/等我验收/阻塞，并给
    // 空闲/正常/过载 定档。派活给别人时尤其有用——一眼看出谁该分担。
    let board_block = {
        let loads = crate::logic::team_load(&app.data.todos, app.now);
        if loads.is_empty() {
            None
        } else {
            let mut b = div()
                .w_full()
                .p(px(16.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(block_title("团队负荷看板", pal))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_tertiary)
                        .child(format!(
                            "在办 ≥ {} 记为过载；点左侧「负责人」可只看某人",
                            crate::logic::HEAVY_THRESHOLD
                        )),
                );
            for (i, o) in loads.iter().enumerate() {
                let name = if o.name.is_empty() {
                    "我自己".to_string()
                } else {
                    truncate(&o.name, 10)
                };
                let (lvl, lvl_color) = match o.level {
                    crate::logic::LoadLevel::Idle => ("空闲", pal.text_tertiary),
                    crate::logic::LoadLevel::Normal => ("正常", pal.brand),
                    crate::logic::LoadLevel::Heavy => ("过载", pal.danger),
                };
                b = b.child(
                    div()
                        .id(("board", i))
                        .w_full()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(pal.panel_bg)
                        .border_1()
                        .border_color(pal.border)
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_size(px(13.5))
                                        .text_color(pal.text_secondary)
                                        .child(name),
                                )
                                .child(
                                    div()
                                        .px(px(7.0))
                                        .py(px(1.0))
                                        .rounded(px(6.0))
                                        .text_size(px(11.0))
                                        .text_color(lvl_color)
                                        .child(lvl.to_string()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.text_tertiary)
                                .child(format!(
                                    "在办 {} · 逾期 {} · 等我验收 {} · 阻塞 {}",
                                    o.open, o.overdue, o.awaiting, o.blocked
                                )),
                        ),
                );
            }
            Some(b)
        }
    };

    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(toolbar)
        .when_some(super::widgets::hint_bar(app, pal), |d, h| d.child(h))
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scrollbar()
                .px(px(20.0))
                .py(px(18.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(cards)
                .child(rate_block)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap(px(12.0))
                        .child(group_block)
                        .child(prio_block),
                )
                .child(list_block)
                .when_some(owner_block, |d, b| d.child(b))
                .when_some(board_block, |d, b| d.child(b)),
        )
        .into_any_element()
}
