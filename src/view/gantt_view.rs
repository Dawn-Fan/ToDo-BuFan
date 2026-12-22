//! 甘特图视图：左侧任务树 + 右侧两层表头与时间轴条形。
//!
//! 布局要点（对应 `docs/IMPLEMENTATION-NOTES.md` §4.12 的结论）：
//! - 任务树与条形共用**同一个纵向滚动容器**，左右行永远对齐；
//! - 表头与条形共用**同一个横向滚动容器**，横向天然同步，不去读滚动句柄；
//! - 背景网格、月分隔线、今天红线由**一层 canvas** 画完，不再逐行重复；
//! - 条形标题放在条形右侧外部，避免与深浅两种底色抢对比度。

use chrono::Timelike;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::Palette;
use super::widgets::{circle_checkbox, empty_state, hint_bar};
use crate::deps::{link_bend_x, LinkPoint};
use crate::gantt::{Bar, Timeline, Zoom, build_bars, drag_mode_at};
use crate::{Nav, SmartList, TodoApp, truncate};
use std::collections::HashMap;

/// 左侧任务树列宽。日档推算时间轴宽度时共用同一个值。
const TREE_WIDTH: f32 = crate::gantt::TREE_W;
/// 每行高度。
const ROW_HEIGHT: f32 = 34.0;
/// 表头上层（年 / 月分组）高度。
const HEAD_TOP: f32 = 24.0;
/// 表头下层（刻度）高度。
const HEAD_BOT: f32 = 30.0;
/// 表头总高。
const HEAD_H: f32 = HEAD_TOP + HEAD_BOT;

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let zoom = Zoom::from_u8(app.gantt_zoom);
    // 条形标题截断长度来自设置，和月档列宽估算用同一个值
    let title_chars = app.data.settings.bar_title_chars;
    // 甘特图不跟随左侧导航，改用自带筛选器（需求 GANTT-16 起）
    let filtered = app.gantt_todos();
    // 月档列宽按内容自适应。取 **filtered** 而不是全量：
    // 「只看某人」时列宽不该还被别人那条长标题撑开，否则范围收窄看着像没生效。
    let titles: Vec<&str> = if zoom == Zoom::Month {
        filtered.iter().map(|t| t.title.as_str()).collect()
    } else {
        Vec::new()
    };
    let timeline =
        Timeline::new_with_titles(
            app.gantt_anchor_date(),
            zoom,
            app.gantt_avail_w,
            &titles,
            app.data.settings.bar_title_chars,
        );
    let mut bars = build_bars(&filtered, &timeline);
    // 条形按标签色上色：取任务第一个有定义颜色的标签；无标签留 0（渲染回落品牌蓝）。
    // 用 app 自己的标签调色板，和标签胶囊同色 → 协调。先建两张表，保持每帧线性。
    {
        let mut color_of: HashMap<&str, u32> = HashMap::new();
        for td in &app.data.tags {
            color_of.insert(td.name.as_str(), td.color);
        }
        let mut tags_of: HashMap<u64, &Vec<String>> = HashMap::new();
        for t in &filtered {
            tags_of.insert(t.id, &t.tags);
        }
        for b in &mut bars {
            if let Some(tg) = tags_of.get(&b.todo_id) {
                b.tag_color = tg
                    .iter()
                    .find_map(|n| color_of.get(n.as_str()).copied())
                    .unwrap_or(0);
            }
        }
    }
    // 每帧先把 bars 收成 id→&Bar 的表，后续查表 O(1)。条形上百根时，
    // 逐条 `bars.iter().find/any` 是 O(n²)，而拖动会每帧触发一次重渲染——
    // 这是拖拽 CPU 峰值的主要来源之一，换成哈希表后每帧线性。
    let bar_by_id: HashMap<u64, &Bar> = bars.iter().map(|b| (b.todo_id, b)).collect();
    let total_dated = filtered.iter().filter(|t| t.due_at.is_some()).count();
    let any_dated_at_all = app.data.todos.iter().filter(|t| t.due_at.is_some()).count();
    // 空态判定交给纯函数，视图只负责取文案
    let in_window = filtered.iter().filter(|t| {
        t.due_at
            .and_then(crate::gantt::date_of_ts_opt)
            .is_some_and(|d| d >= timeline.start && d <= timeline.end)
    }).count();

    // 参与甘特图的任务（与条形一一对应）
    let rows: Vec<_> = filtered
        .iter()
        .filter(|t| bar_by_id.contains_key(&t.id))
        .collect();

    let total_w = timeline.total_width();
    let paged = app.gantt_anchor.is_some();
    // 依赖连线：两端都可见才画；被筛掉的数量要在工具栏说明
    let links = build_links(&rows, &bars, &app.data.todos);
    let hidden_links = count_hidden_links(&rows, &app.data.todos);

    // ── 虚拟列表所需的拥有化数据 ─────────────────────────────
    // `rows` 是 `filtered`（Vec<&Todo>）里的借用，不能进 uniform_list 的 'static
    // 闭包；这里克隆成两份对齐的只读数据，随 render 重建（render 在滚动时不再触发，
    // 所以这份 O(n) 克隆只发生在真实状态变化时，不在滚动热路径上）。
    let entity = cx.entity();
    let handle = app.gantt_scroll.clone();
    let pal_owned = *pal;
    let tree_cells: std::rc::Rc<Vec<TreeCell>> = std::rc::Rc::new(
        rows.iter()
            .map(|t| TreeCell {
                id: t.id,
                title: t.title.clone(),
                completed: t.completed,
                progress: t.progress(),
                selected: app.selected == Some(t.id),
            })
            .collect(),
    );
    let bar_list: std::rc::Rc<Vec<Bar>> = std::rc::Rc::new(
        rows.iter()
            .map(|t| bar_by_id.get(&t.id).copied().cloned().unwrap())
            .collect(),
    );

    // ── 顶部工具栏 ──
    let toolbar = div()
        .h(px(56.0))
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
                .items_center()
                .gap(px(10.0))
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
                )
                // 一端被筛掉就画不出连线，不说清楚会让人以为依赖丢了
                .when(hidden_links > 0, |d| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.text_quaternary)
                            .child(format!("（{hidden_links} 条依赖未显示）")),
                    )
                })
                // 窗口范围常驻工具栏：表头会随内容纵向滚走，这里兜住上下文
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(if paged { pal.brand } else { pal.text_quaternary })
                        .child(format!(
                            "{} ~ {}",
                            timeline.start, timeline.end
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(190.0))
                        .h(px(28.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(pal.border)
                        .bg(pal.input_bg)
                        .flex()
                        .items_center()
                        .child(
                            Input::new(&app.gantt_jump_input)
                                .appearance(false)
                                .bordered(false)
                                .h_full(),
                        ),
                )
                .child(nav_button("gantt_prev", "‹", pal, cx, move |this, _, cx| {
                    this.gantt_page(-1, cx);
                }))
                .child(nav_button("gantt_today", "今天", pal, cx, move |this, _, cx| {
                    this.gantt_back_to_today(cx);
                }))
                .child(nav_button("gantt_next", "›", pal, cx, move |this, _, cx| {
                    this.gantt_page(1, cx);
                }))
                .child(
                    div()
                        .w(px(1.0))
                        .h(px(18.0))
                        .mx(px(4.0))
                        .flex_none()
                        .bg(pal.separator),
                )
                .children([Zoom::Day, Zoom::Week, Zoom::Month].into_iter().map(|z| {
                    let active = z == zoom;
                    let level = z.to_u8();
                    div()
                        .id(("zoom", level as usize))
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
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.set_gantt_zoom(level, cx);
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

    let filters = filter_bar(app, pal, cx);
    let hint = hint_bar(app, pal);

    if rows.is_empty() {
        let reason = crate::gantt::empty_reason(in_window, total_dated, any_dated_at_all);
        return div()
            .flex_1()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(toolbar)
            .child(filters)
            .when_some(hint, |d, h| d.child(h))
            .child(empty_state(IconName::ChartGantt, reason.message(), pal))
            .into_any_element();
    }

    // ── 左侧任务树（表头固定 + 虚拟列表）──
    let tree = div()
        .w(px(TREE_WIDTH))
        .flex_none()
        .flex()
        .flex_col()
        .border_r_1()
        .border_color(pal.separator)
        .child(
            div()
                .h(px(HEAD_H))
                .flex_none()
                .px(px(12.0))
                .flex()
                .items_end()
                .pb(px(6.0))
                .border_b_1()
                .border_color(pal.grid)
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(pal.text_tertiary)
                        .child("任务"),
                ),
        )
        .child({
            let cells = tree_cells.clone();
            let e = entity.clone();
            uniform_list("gantt_tree", cells.len(), move |range, _window, cx| {
                e.update(cx, |_, cx| {
                    let cells = cells.clone();
                    let mut out = Vec::with_capacity(range.len());
                    for i in range {
                        out.push(tree_cell_element(&cells[i], pal_owned, cx).into_any_element());
                    }
                    out
                })
            })
            .track_scroll(&handle)
            .w_full()
            .flex_1()
            .min_h(px(0.0))
        });

    // ── 表头：上层分组 + 下层刻度 ──
    let mut head = div()
        .relative()
        .w(px(total_w))
        .h(px(HEAD_H))
        .flex_none();

    for g in &timeline.top {
        head = head.child(
            div()
                .absolute()
                .left(px(g.x))
                .top(px(0.0))
                .w(px(g.width))
                .h(px(HEAD_TOP))
                .flex()
                .items_center()
                .px(px(8.0))
                .border_b_1()
                .border_l_1()
                .border_color(pal.grid)
                .child(
                    div()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text_secondary)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(g.label.clone()),
                ),
        );
    }

    for t in &timeline.bottom {
        head = head.child(
            div()
                .absolute()
                .left(px(t.x))
                .top(px(HEAD_TOP))
                .w(px(t.width))
                .h(px(HEAD_BOT))
                .flex()
                .flex_col()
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
                        .text_size(px(11.5))
                        .text_color(if t.is_weekend {
                            pal.text_quaternary
                        } else {
                            pal.text_tertiary
                        })
                        .child(t.label.clone()),
                )
                .when(!t.sub.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(10.0))
                            .text_color(pal.text_quaternary)
                            .child(t.sub.clone()),
                    )
                }),
        );
    }

    // 日档：在红线顶端标出「现在几点」，否则那条线只是条线，读不出时刻
    if zoom == Zoom::Day {
        if let (Some(x), Some(dt)) = (
            timeline.today_x,
            chrono::DateTime::from_timestamp(app.now, 0),
        ) {
            let local = dt.with_timezone(&chrono::Local);
            head = head.child(
                div()
                    .absolute()
                    .left(px((x - 26.0).max(0.0)))
                    .top(px(HEAD_TOP - 9.0))
                    .h(px(18.0))
                    .px(px(5.0))
                    .rounded(px(9.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .bg(pal.danger)
                    .text_size(px(10.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xFFFFFF))
                    .child(format!("{:02}:{:02}", local.hour(), local.minute())),
            );
        }
    }

    // ── 条形区（虚拟列表）──
    let bars_list = {
        let bars = bar_list.clone();
        let e = entity.clone();
        uniform_list("gantt_bars", bars.len(), move |range, _window, cx| {
            e.update(cx, |this, cx| {
                let bars = bars.clone();
                let mut out = Vec::with_capacity(range.len());
                for i in range {
                    let b = &bars[i];
                    let selected = this.selected == Some(b.todo_id);
                    let dragging = this.gantt_drag.map(|d| d.todo_id) == Some(b.todo_id);
                    out.push(
                        bar_row_element(b, selected, dragging, pal_owned, title_chars, cx)
                            .into_any_element(),
                    );
                }
                out
            })
        })
        .track_scroll(&handle)
        .w_full()
        .flex_1()
        .min_h(px(0.0))
        .with_decoration(LinksDecoration::new(links.clone(), pal_owned))
    };

    // 固定背景：周末底色 / 网格线 / 今天红线 + 拖拽探针。竖向不随内容滚，
    // 只随右侧横向滚动；依赖连线由上面的 LinksDecoration 跟随内容滚动。
    let grid = grid_background(&timeline, &rows, &bars, pal, &handle, cx);

    div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .child(toolbar)
        .child(filters)
        .when_some(hint, |d, h| d.child(h))
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_row()
                .items_stretch()
                .child(tree)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .h_full()
                        .overflow_x_scrollbar()
                        .child(
                            div()
                                .w(px(total_w))
                                .h_full()
                                .flex()
                                .flex_col()
                                .child(head)
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h(px(0.0))
                                        .flex()
                                        .flex_col()
                                        .relative()
                                        .child(grid)
                                        .child(bars_list),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

/// 一行的命中信息：行号、任务 ID、是否已完成、条形几何与外观。
#[derive(Clone, Copy)]
struct Hit {
    row: usize,
    id: u64,
    completed: bool,
    x: f32,
    width: f32,
    progress: u8,
    color: Hsla,
}

/// 一次有效起拖的几何信息（窗口客户区坐标），交给独立 preview overlay。
#[derive(Clone, Copy)]
struct DragStart {
    id: u64,
    mode: crate::gantt::DragMode,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    progress: u8,
    color: Hsla,
}

/// 左侧任务树一行所需的拥有化数据（`filtered` 是借用，不能进 'static 闭包）。
#[derive(Clone)]
struct TreeCell {
    id: u64,
    title: String,
    completed: bool,
    progress: u8,
    selected: bool,
}

/// 计算可见的依赖连线。只画两端都在当前行集合里的，否则线会指向空白处。
fn build_links(
    rows: &[&&crate::model::Todo],
    bars: &[Bar],
    all: &[crate::model::Todo],
) -> Vec<LinkPoint> {
    let row_of: std::collections::HashMap<u64, usize> =
        rows.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    // 一次性建 id→&Bar 索引，bar_of 从 O(n) 线性查找变成 O(1) 查表。
    let bar_index: HashMap<u64, &Bar> = bars.iter().map(|b| (b.todo_id, b)).collect();
    let bar_of = |id: u64| bar_index.get(&id).copied();
    // 冲突判定复用已单测过的纯函数，不在视图里再写一遍时间比较
    let conflict_set: std::collections::HashSet<(u64, u64)> =
        crate::deps::conflicts(all).into_iter().collect();

    let mut out = Vec::new();
    for (i, todo) in rows.iter().enumerate() {
        let Some(to_bar) = bar_of(todo.id) else { continue };
        for dep in &todo.deps {
            let Some(from_i) = row_of.get(dep).copied() else { continue };
            let Some(from_bar) = bar_of(*dep) else { continue };
            out.push(LinkPoint {
                from_x: from_bar.x + from_bar.width,
                from_y: (from_i as f32 + 0.5) * ROW_HEIGHT,
                to_x: to_bar.x,
                to_y: (i as f32 + 0.5) * ROW_HEIGHT,
                conflict: conflict_set.contains(&(*dep, todo.id)),
            });
        }
    }
    out
}

/// 有一端被筛掉、因此画不出来的连线数量。
fn count_hidden_links(rows: &[&&crate::model::Todo], all: &[crate::model::Todo]) -> usize {
    let visible: std::collections::HashSet<u64> = rows.iter().map(|t| t.id).collect();
    all.iter()
        .flat_map(|t| t.deps.iter().map(move |d| (t.id, *d)))
        .filter(|(a, b)| !visible.contains(a) || !visible.contains(b))
        .count()
}

/// 把窗口坐标换算成条形区内容坐标，判断落在哪根条形的哪个部位。
///
/// `ox` / `oy` 是条形区在窗口里的实际原点（已扣除横向滚动）；`scroll_top` 是
/// 纵向已滚动的像素（正数），滚动后据此把视口 y 换算回内容行号。
fn hit_test(
    ox: f32,
    oy: f32,
    scroll_top: f32,
    hits: &[Hit],
    pos: gpui_kit::Point<Pixels>,
) -> Option<DragStart> {
    let x = f32::from(pos.x) - ox;
    let y = f32::from(pos.y) - oy;
    if x < 0.0 || y < 0.0 {
        return None;
    }
    let row = ((y + scroll_top) / ROW_HEIGHT).floor() as usize;
    let hit = hits.iter().find(|h| h.row == row)?;
    if hit.completed {
        return None;
    }
    let mode = drag_mode_at(x, hit.x, hit.width)?;
    Some(DragStart {
        id: hit.id,
        mode,
        x: ox + hit.x,
        y: oy + (row as f32 * ROW_HEIGHT - scroll_top) + 7.0,
        width: hit.width,
        height: ROW_HEIGHT - 14.0,
        progress: hit.progress,
        color: hit.color,
    })
}
/// 固定背景画布：画周末底色 / 网格线 / 今天红线，并充当拖拽探针。
///
/// 竖向不随内容滚动（这些是竖向条纹，只需铺满视口），只随右侧横向滚动。
/// 依赖连线由 `LinksDecoration` 跟随虚拟列表内容滚动。`window.on_mouse_event`
/// 只能在元素 paint 阶段调用，所以借画布的 paint 闭包注册。
fn grid_background(
    timeline: &Timeline,
    rows: &[&&crate::model::Todo],
    bars: &[Bar],
    pal: &Palette,
    handle: &UniformListScrollHandle,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let bands: Vec<(f32, f32)> = timeline
        .bottom
        .iter()
        .filter(|t| t.is_weekend)
        .map(|t| (t.x, t.width))
        .collect();
    let lines: Vec<f32> = timeline.bottom.iter().skip(1).map(|t| t.x).collect();
    let today_x = timeline.today_x;
    let weekend = pal.weekend;
    let grid = pal.grid;
    let danger = pal.danger;

    let bar_index: HashMap<u64, &Bar> = bars.iter().map(|b| (b.todo_id, b)).collect();
    let hits: std::rc::Rc<Vec<Hit>> = std::rc::Rc::new(
        rows.iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let b = bar_index.get(&t.id).copied()?;
                let color = if b.completed {
                    pal.text_quaternary
                } else if b.overdue {
                    pal.danger
                } else if b.tag_color != 0 {
                    rgb(b.tag_color).into()
                } else {
                    pal.brand
                };
                Some(Hit {
                    row: i,
                    id: b.todo_id,
                    completed: b.completed,
                    x: b.x,
                    width: b.width,
                    progress: b.progress,
                    color,
                })
            })
            .collect(),
    );
    let entity = cx.entity().clone();
    let zoom = timeline.zoom;
    let pxd = timeline.px_per_day;
    let scroll_handle = handle.clone();

    canvas(
        move |_, _, _| (),
        move |bounds, _, window, _cx| {
            let ox = bounds.origin.x;
            let oy = bounds.origin.y;
            let h = bounds.size.height;

            for (x, bw) in &bands {
                let mut p = PathBuilder::fill();
                p.move_to(point(ox + px(*x), oy));
                p.line_to(point(ox + px(*x + *bw), oy));
                p.line_to(point(ox + px(*x + *bw), oy + h));
                p.line_to(point(ox + px(*x), oy + h));
                if let Ok(path) = p.build() {
                    window.paint_path(path, weekend);
                }
            }
            for x in &lines {
                let mut p = PathBuilder::stroke(px(1.0));
                p.move_to(point(ox + px(*x), oy));
                p.line_to(point(ox + px(*x), oy + h));
                if let Ok(path) = p.build() {
                    window.paint_path(path, grid);
                }
            }
            if let Some(x) = today_x {
                let mut p = PathBuilder::stroke(px(2.0));
                p.move_to(point(ox + px(x), oy));
                p.line_to(point(ox + px(x), oy + h));
                if let Ok(path) = p.build() {
                    window.paint_path(path, danger);
                }
            }

            let ox_f = f32::from(ox);
            let oy_f = f32::from(oy);

            let e = entity.clone();
            let hits = std::rc::Rc::clone(&hits);
            let sh = scroll_handle.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, _phase, _w, cx| {
                let scroll_top = -f32::from(sh.0.borrow().base_handle.offset().y);
                let Some(start) = hit_test(ox_f, oy_f, scroll_top, &hits, ev.position) else {
                    return;
                };
                e.update(cx, |this, cx| {
                    if this.gantt_drag.is_some() {
                        return;
                    }
                    this.gantt_drag = Some(crate::GanttDrag {
                        todo_id: start.id,
                        mode: start.mode,
                        grab_x: f32::from(ev.position.x),
                        delta_secs: 0,
                    });
                    *this.gantt_preview.borrow_mut() = Some(crate::drag_overlay::GanttPreview {
                        todo_id: start.id,
                        mode: start.mode,
                        grab_x: f32::from(ev.position.x),
                        delta_secs: 0,
                        x: start.x,
                        y: start.y,
                        width: start.width,
                        height: start.height,
                        progress: start.progress,
                        color: start.color,
                        zoom,
                        px_per_day: pxd,
                    });
                    // 按下时只重建一次：隐藏原条。之后移动由 overlay 独自刷新。
                    cx.notify();
                    if let Some(overlay) = this.gantt_overlay.as_ref().and_then(|w| w.upgrade()) {
                        overlay.update(cx, |_, cx| cx.notify());
                    }
                });
            });
        },
    )
    .absolute()
    .inset_0()
}

/// 单根条形：轨道用主色浅色版，进度用主色实心，标题放在条形右侧外部。
/// 拖拽中的实时预览由独立 `drag_overlay` 绘制，这里只渲染静态条形。
fn bar_element(
    b: &Bar,
    selected_bar: bool,
    pal: &Palette,
    title_chars: usize,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let base: Hsla = if b.completed {
        pal.text_quaternary
    } else if b.overdue {
        pal.danger
    } else if b.tag_color != 0 {
        rgb(b.tag_color).into()
    } else {
        pal.brand
    };
    let track = Hsla { a: 0.22, ..base };
    let ratio = (b.progress.min(100) as f32) / 100.0;
    let id = b.todo_id;
    let x = b.x;
    let w = b.width;
    let label_x = x + w + 8.0;

    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .id(("bar", id))
                .absolute()
                .left(px(x))
                .top(px(7.0))
                .w(px(w))
                .h(px(ROW_HEIGHT - 14.0))
                .rounded(px(5.0))
                .bg(track)
                .overflow_hidden()
                .cursor_pointer()
                .border_1()
                // 选中态用描边而不是换底色：底色已经被「进度实心 + 轨道浅色」占了，
                // 再叠一层会让条形看起来像换了状态（GANTT-05 那个坑）
                .border_color(if selected_bar {
                    base
                } else {
                    rgba(0x00000000).into()
                })
                .hover(|s| s.opacity(0.9))
                .on_click(cx.listener(move |this, _, _window, cx| {
                    // 时间轴只负责改时间 / 就地选中，**不跳视图**。
                    // 跳转是左侧任务树的职责，两件事混在一起会变成
                    // 「我只是挪了两天，怎么就被丢到任务列表去了」
                    this.pick_gantt_bar(id, cx);
                }))
                .child(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(px(0.0))
                        .h_full()
                        .w(px(w * ratio))
                        .bg(base),
                ),
        )
        .child(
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
                        // 截断长度和月档列宽估算必须同一个值，否则「按最长标题定宽」
                        // 算的是整条、画的是截断后，两边对不上
                        .child(truncate(&b.title, title_chars)),
                ),
        )
}

/// 左侧任务树里的一行（复选框 + 标题 + 进度）。
fn tree_cell_element(cell: &TreeCell, pal: Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let id = cell.id;
    let done = cell.completed;
    let title = cell.title.clone();
    let progress = cell.progress;
    let selected = cell.selected;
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
            this.focus_todo(id, window, cx);
        }))
        .child(circle_checkbox(
            ("gantt_chk", id),
            done,
            pal.brand,
            &pal,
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
}

/// 条形区里的一行：拖拽期间隐藏原条（预览由独立 overlay 画）。
fn bar_row_element(
    bar: &Bar,
    selected: bool,
    dragging: bool,
    pal: Palette,
    title_chars: usize,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let mut row = div()
        .w_full()
        .h(px(ROW_HEIGHT))
        .flex_none()
        .relative()
        .border_b_1()
        .border_color(pal.grid);
    if !dragging {
        row = row.child(bar_element(bar, selected, &pal, title_chars, cx));
    }
    row
}

/// 依赖连线的虚拟列表装饰：随内容一起纵向滚动，不会像固定背景那样错位。
struct LinksDecoration {
    links: std::rc::Rc<Vec<LinkPoint>>,
    normal: Hsla,
    conflict: Hsla,
}

impl LinksDecoration {
    fn new(links: Vec<LinkPoint>, pal: Palette) -> Self {
        Self {
            links: std::rc::Rc::new(links),
            normal: pal.text_tertiary,
            conflict: pal.danger,
        }
    }
}

impl UniformListDecoration for LinksDecoration {
    fn compute(
        &self,
        _visible_range: std::ops::Range<usize>,
        _bounds: Bounds<Pixels>,
        _scroll_offset: Point<Pixels>,
        _item_height: Pixels,
        _item_count: usize,
        _window: &mut Window,
        _cx: &mut App,
    ) -> AnyElement {
        let links = self.links.clone();
        let normal = self.normal;
        let conflict = self.conflict;
        canvas(
            move |_, _, _| (),
            move |bounds, _, window, _| {
                let ox = bounds.origin.x;
                let oy = bounds.origin.y;
                for l in links.iter() {
                    let bend = link_bend_x(l.from_x, l.to_x, 12.0);
                    let color = if l.conflict { conflict } else { normal };
                    let mut p = PathBuilder::stroke(px(1.4));
                    p.move_to(point(ox + px(l.from_x), oy + px(l.from_y)));
                    p.line_to(point(ox + px(bend), oy + px(l.from_y)));
                    p.line_to(point(ox + px(bend), oy + px(l.to_y)));
                    p.line_to(point(ox + px(l.to_x - 6.0), oy + px(l.to_y)));
                    if let Ok(path) = p.build() {
                        window.paint_path(path, color);
                    }
                    let mut a = PathBuilder::fill();
                    a.move_to(point(ox + px(l.to_x), oy + px(l.to_y)));
                    a.line_to(point(ox + px(l.to_x - 7.0), oy + px(l.to_y - 4.0)));
                    a.line_to(point(ox + px(l.to_x - 7.0), oy + px(l.to_y + 4.0)));
                    if let Ok(path) = a.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

/// 筛选行上的一个小开关。
fn filter_chip(
    id: (&'static str, usize),
    label: String,
    active: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(12.0))
        .flex()
        .items_center()
        .flex_none()
        .cursor_pointer()
        .bg(if active { pal.brand_soft } else { rgba(0x00000000).into() })
        .border_1()
        .border_color(if active {
            Hsla { a: 0.35, ..pal.brand }
        } else {
            pal.border
        })
        .hover(|s| s.bg(if active { pal.brand_soft } else { pal.hover }))
        .on_click(cx.listener(move |this, _ev, _window, cx| on_click(this, cx)))
        .child(
            div()
                .text_size(px(11.5))
                .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                .text_color(if active { pal.brand } else { pal.text_secondary })
                .child(label),
        )
}

/// 分组标题（「优先级」「清单」「标签」）。
fn group_label(text: &'static str, pal: &Palette) -> impl IntoElement {
    div()
        .text_size(px(11.0))
        .text_color(pal.text_quaternary)
        .flex_none()
        .child(text)
}

/// 侧边栏选中的清单名，用于筛选行回显。没选清单时返回 `None`。
///
/// 正常路径下 `list_ids` 只会有 0 或 1 个（导航只能选中一项），多选分支是给
/// 未来「多选清单」留的兜底，不至于显示成空白让人以为筛选丢了。
fn list_filter_label(app: &TodoApp) -> Option<String> {
    let ids = &app.gantt_filter.list_ids;
    let first = *ids.first()?;
    if ids.len() > 1 {
        return Some(format!("{} 个清单", ids.len()));
    }
    app.data
        .lists
        .iter()
        .find(|l| l.id == first)
        .map(|l| l.name.clone())
}

/// 甘特图自带的筛选行。状态只在内存，不写数据文件。
///
/// 清单一项**不在这里选**（阶段 D）：入口收拢到侧边栏，这里只回显 + 一键取消，
/// 否则从侧边栏点完清单再切过来，用户只会看到条形变少而不知道原因。
fn filter_bar(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let f = &app.gantt_filter;
    // 组间的一条分隔竖线。
    let divider = || {
        div()
            .w(px(1.0))
            .h(px(16.0))
            .flex_none()
            .bg(pal.separator)
    };

    // 状态组
    let status = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(group_label("状态", pal))
        .child(filter_chip(("hide_done", 0), "隐藏已完成".into(), f.hide_completed, pal, cx, |this, cx| {
            this.gantt_toggle_hide_completed(cx);
        }))
        .child(filter_chip(("only_overdue", 0), "只看逾期".into(), f.only_overdue, pal, cx, |this, cx| {
            this.gantt_toggle_only_overdue(cx);
        }));

    // 优先级组
    let prios = [
        ("高", crate::model::Priority::High),
        ("中", crate::model::Priority::Medium),
        ("低", crate::model::Priority::Low),
        ("无", crate::model::Priority::None),
    ];
    let mut prio = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(group_label("优先级", pal));
    for (i, (label, p)) in prios.into_iter().enumerate() {
        let active = f.accepts_priority(p);
        prio = prio.child(filter_chip(("prio", i), label.into(), active, pal, cx, move |this, cx| {
            this.gantt_toggle_priority(p, cx);
        }));
    }

    // 清单回显组（侧边栏驱动，这里只回显当前清单 + 一键取消）
    let list_group = list_filter_label(app).map(|name| {
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(group_label("清单", pal))
            .child(filter_chip(
                ("list_clear", 0),
                format!("{name} ×"),
                true,
                pal,
                cx,
                |this, cx| {
                    this.set_nav(Nav::Smart(SmartList::All), cx);
                },
            ))
    });

    // 标签组
    let tags_group = if app.data.tags.is_empty() {
        None
    } else {
        let mut g = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(group_label("标签", pal));
        for (i, tag) in app.data.tags.iter().enumerate() {
            let active = f.tags.contains(&tag.name);
            let name = tag.name.clone();
            g = g.child(filter_chip(
                ("tag", i),
                name.clone(),
                active,
                pal,
                cx,
                move |this, cx| {
                    // 闭包会被反复调用，只能 clone，不能移走捕获的 name
                    this.gantt_toggle_tag(name.clone(), cx);
                },
            ));
        }
        Some(g)
    };

    // 外层：可换行的筛选行——不再固定 40px 高、不再横向滚动。
    // 视图/缩放/导航在上面的 toolbar 行；这里只放筛选，按组分块、放不下自动换行。
    div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .px(px(20.0))
        .py(px(8.0))
        .border_b_1()
        .border_color(pal.separator)
        .child(status)
        .child(divider())
        .child(prio)
        .when_some(list_group, |d, g| d.child(divider()).child(g))
        .when_some(tags_group, |d, g| d.child(divider()).child(g))
        .child(divider())
        .child(filter_chip(("reset", 0), "重置".into(), false, pal, cx, |this, cx| {
            this.gantt_reset_filter(cx);
        }))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_tertiary)
                .flex_none()
                .child(f.summary()),
        )
}

/// 工具栏上的小按钮。
fn nav_button(
    id: &'static str,
    label: &'static str,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(28.0))
        .px(px(10.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .border_1()
        .border_color(pal.border)
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _ev, window, cx| on_click(this, window, cx)))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(pal.text_secondary)
                .child(label),
        )
}
