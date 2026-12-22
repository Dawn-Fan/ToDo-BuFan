//! 流水线看板视图（v10 第一期）。
//!
//! 把需求按阶段（`AppData.stages`）横向铺成列，列内是卡片（任务）。第一期改阶段用
//! **卡片上的 ◀▶ 相邻移列**——`gpui_kit` 0.3.9 无原生拖拽，指针拖拽作为 fast-follow。
//!
//! 与甘特一样**不跟随左侧智能清单**（交付看板看全流程），但仍尊重「只看某人」负责人范围。
//! 阶段 ≠ 完成：已完成卡片显示 ✓ 划掉但**留在原列**。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::{card_shadow, panel_shadow, Palette, LIST_COLORS, R_CHIP};
use super::widgets::{
    circle_checkbox, color_picker, hint_bar, more_tag_chip, split_tags, tag_chip,
};
use crate::model::Todo;
use crate::{due_label, priority_color, truncate, TodoApp};

/// 单列固定宽度（看板横向滚动，列多时不挤压）。
const COL_W: f32 = 244.0;
/// 卡片 / 面板圆角（不依赖 palette 是否导出 R_CARD）。
const CARD_R: f32 = 11.0;

/// 一列里怎么排：未完成在前 → 优先级 → 截止 → 创建。
fn card_order(a: &Todo, b: &Todo) -> std::cmp::Ordering {
    b.completed
        .cmp(&a.completed)
        .then_with(|| a.priority.cmp(&b.priority))
        .then_with(|| match (a.due_at, b.due_at) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .then_with(|| a.created_at.cmp(&b.created_at))
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let todos = app.pipeline_todos();
    let stages = app.data.stages_sorted();

    // 顶部工具条
    let mut toolbar = div()
        .flex_none()
        .w_full()
        .px(px(16.0))
        .py(px(10.0))
        .flex()
        .items_center()
        .gap(px(10.0))
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.brand)
                .child("流水线"),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_tertiary)
                .child(format!("{} 条在流程中", todos.len())),
        )
        .child(div().flex_1())
        .child(stage_manage_button(app, pal, cx));

    if let Some(bar) = hint_bar(app, pal) {
        toolbar = toolbar.child(div().id("hint_wrap").flex().flex_col().w_full().child(bar));
    }

    // 列容器：未归类 + 各阶段
    let mut board = div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_row()
        .gap(px(12.0))
        .px(px(16.0))
        .pb(px(14.0))
        .overflow_x_scrollbar();

    board = board.child(column(None, "未归类".to_string(), 0x00000000, &todos, app, pal, cx));
    for s in stages.iter() {
        board = board.child(column(
            Some(s.id),
            s.name.clone(),
            s.color,
            &todos,
            app,
            pal,
            cx,
        ));
    }

    let manage = if app.show_stage_manage {
        stage_manage_panel(app, pal, cx).into_any_element()
    } else {
        Empty.into_any_element()
    };

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .child(toolbar)
        .child(manage)
        .child(board)
}

/// 工具条右侧的「阶段管理」开关按钮。
fn stage_manage_button(
    app: &TodoApp,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let on = app.show_stage_manage;
    div()
        .id("stage_manage_toggle")
        .h(px(28.0))
        .px(px(11.0))
        .rounded(px(R_CHIP))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.0))
        .cursor_pointer()
        .bg(if on { pal.brand_soft } else { pal.chip_bg })
        .border_1()
        .border_color(if on { pal.brand } else { pal.border })
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(|this, _, window, cx| this.toggle_stage_manage(window, cx)))
        .child(
            svg()
                .path(IconName::Settings.path())
                .size(px(14.0))
                .text_color(if on { pal.brand } else { pal.text_secondary }),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(if on { pal.brand } else { pal.text_secondary })
                .child("阶段管理"),
        )
}

/// 一列：列头 + 纵向滚动的卡片流。`stage` 为 `None` 表示「未归类」。
fn column(
    stage: Option<u64>,
    name: String,
    color: u32,
    todos: &[&Todo],
    app: &TodoApp,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let mut cards: Vec<&Todo> = todos.iter().copied().filter(|t| t.stage_id == stage).collect();
    cards.sort_by(|a, b| card_order(a, b));
    let open = cards.iter().filter(|t| !t.completed).count();

    let mut col = div()
        .w(px(COL_W))
        .flex_none()
        .h_full()
        .flex()
        .flex_col()
        .rounded(px(CARD_R))
        .bg(pal.chip_bg)
        .border_1()
        .border_color(pal.border);

    col = col.child(
        div()
            .flex_none()
            .px(px(11.0))
            .py(px(9.0))
            .flex()
            .items_center()
            .gap(px(7.0))
            .border_b_1()
            .border_color(pal.separator)
            .when(color != 0x00000000, |d| {
                d.child(
                    div()
                        .size(px(9.0))
                        .flex_none()
                        .rounded_full()
                        .bg(rgb(color)),
                )
            })
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_size(px(11.0))
                    .px(px(7.0))
                    .py(px(1.0))
                    .rounded(px(R_CHIP))
                    .bg(pal.input_bg)
                    .text_color(pal.text_tertiary)
                    .child(format!("{open}")),
            ),
    );

    let mut stream = div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .px(px(8.0))
        .py(px(8.0))
        .overflow_y_scrollbar();
    if cards.is_empty() {
        stream = stream.child(
            div()
                .w_full()
                .py(px(24.0))
                .flex()
                .justify_center()
                .text_size(px(11.5))
                .text_color(pal.text_quaternary)
                .child("空"),
        );
    } else {
        for t in cards.iter() {
            stream = stream.child(todo_card(t, app, pal, cx));
        }
    }
    col.child(stream)
}

/// 单张卡片：勾选 + 标题 + 元信息 + ◀▶ 移列。
fn todo_card(t: &Todo, app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let id = t.id;
    let per_row = app.data.settings.tags_per_row;
    let (shown, hidden) = split_tags(t.tags.len(), per_row);

    let card = div()
        .id(("pcard", id))
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(CARD_R))
        .bg(pal.panel_bg)
        .border_1()
        .border_color(pal.separator)
        .shadow(card_shadow(pal))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _window, cx| {
            this.selected = Some(id);
            cx.notify();
        }));

    // 标题行
    let title = div()
        .flex()
        .items_start()
        .gap(px(7.0))
        .child(circle_checkbox(
            ("pcheck", id),
            t.completed,
            rgb(priority_color(t.priority)).into(),
            pal,
            cx,
            move |this, _w, cx| this.toggle_todo(id, cx),
        ))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(12.5))
                .line_height(px(17.0))
                .text_color(if t.completed { pal.text_quaternary } else { pal.text })
                .overflow_hidden()
                .child(format_title(t)),
        );

    // 元信息行
    let mut meta = div().flex().items_center().flex_wrap().gap(px(5.0));
    for tag in t.tags.iter().take(shown) {
        let c = app.tag_color(tag);
        meta = meta.child(tag_chip(tag, c, pal));
    }
    if hidden > 0 {
        meta = meta.child(more_tag_chip(hidden, pal));
    }
    if !t.owner.trim().is_empty() {
        meta = meta.child(
            div()
                .text_size(px(11.0))
                .text_color(pal.text_tertiary)
                .child(format!("@{}", truncate(t.owner.trim(), 6))),
        );
    }
    if let Some(due) = t.due_at {
        meta = meta.child(
            div()
                .text_size(px(11.0))
                .text_color(if t.is_overdue() { pal.danger } else { pal.text_tertiary })
                .child(due_label(due, due)),
        );
    }
    let meta = if t.tags.is_empty() && t.owner.trim().is_empty() && t.due_at.is_none() {
        Empty.into_any_element()
    } else {
        meta.into_any_element()
    };

    // 移列行
    let mover = div()
        .flex()
        .items_center()
        .justify_between()
        .pt(px(2.0))
        .child(arrow(("pleft", id), IconName::ChevronLeft, pal, cx, move |this, cx| {
            this.board_move_stage(id, -1, cx)
        }))
        .child(
            div()
                .text_size(px(10.5))
                .text_color(pal.text_quaternary)
                .child(if t.completed { "已完成" } else { "◀ ▶ 移列" }),
        )
        .child(arrow(("pright", id), IconName::ChevronRight, pal, cx, move |this, cx| {
            this.board_move_stage(id, 1, cx)
        }));

    card.child(title).child(meta).child(mover)
}

fn format_title(t: &Todo) -> String {
    truncate(&t.title, 40)
}

fn arrow(
    id: impl Into<ElementId>,
    icon: IconName,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(24.0))
        .flex_none()
        .rounded(px(R_CHIP))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _, _w, cx| on_click(this, cx)))
        .child(svg().path(icon.path()).size(px(15.0)).text_color(pal.text_secondary))
}

/// 阶段管理面板（内联）：列出每个阶段可改名 / 排序 / 删除 / 配色，底部可新建。
fn stage_manage_panel(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let stages = app.data.stages_sorted();

    let mut list = div().flex().flex_col().gap(px(6.0));
    for s in stages.iter() {
        let sid = s.id;
        let editing = app.editing_stage == Some(sid);
        let pending_del = app.pending_stage_delete == Some(sid);

        let mut row = div()
            .id(("stage_row", sid))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(R_CHIP))
            .bg(pal.panel_bg)
            .border_1()
            .border_color(pal.separator);

        row = row.child(div().size(px(11.0)).flex_none().rounded_full().bg(rgb(s.color)));

        if editing {
            row = row
                .child(
                    div()
                        .flex_1()
                        .min_w(px(120.0))
                        .child(Input::new(&app.stage_name_input).appearance(false).bordered(false)),
                )
                .child(small_btn("stage_ok", IconName::Check, pal, cx, move |this, window, cx| {
                    this.commit_rename_stage(window, cx)
                }))
                .child(small_btn("stage_cancel", IconName::X, pal, cx, move |this, window, cx| {
                    this.cancel_stage_form(window, cx)
                }));
        } else {
            row = row
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(12.5))
                        .text_color(pal.text)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(s.name.clone()),
                )
                .child(small_btn(("stage_up", sid), IconName::MoveUp, pal, cx, move |this, _w, cx| {
                    this.reorder_stage(sid, -1, cx)
                }))
                .child(small_btn(
                    ("stage_down", sid),
                    IconName::MoveDown,
                    pal,
                    cx,
                    move |this, _w, cx| this.reorder_stage(sid, 1, cx),
                ))
                .child(small_btn(
                    ("stage_edit", sid),
                    IconName::Pencil,
                    pal,
                    cx,
                    move |this, window, cx| this.start_rename_stage(sid, window, cx),
                ));
            if pending_del {
                row = row
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(pal.danger)
                            .child("删除并退回未归类？"),
                    )
                    .child(small_btn(("stage_del_yes", sid), IconName::Check, pal, cx, move |this, _w, cx| {
                        this.confirm_delete_stage(cx)
                    }))
                    .child(small_btn(("stage_del_no", sid), IconName::X, pal, cx, move |this, _w, cx| {
                        this.ask_delete_stage(sid, cx)
                    }));
            } else {
                row = row.child(small_btn(
                    ("stage_del", sid),
                    IconName::Trash,
                    pal,
                    cx,
                    move |this, _w, cx| this.ask_delete_stage(sid, cx),
                ));
            }
        }
        list = list.child(row);
    }

    let new_form = if app.show_new_stage {
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .mt(px(4.0))
            .px(px(10.0))
            .py(px(10.0))
            .rounded(px(R_CHIP))
            .bg(pal.input_bg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&app.new_stage_input).appearance(false).bordered(false)),
                    )
                    .child(small_btn("stage_new_ok", IconName::Check, pal, cx, move |this, window, cx| {
                        this.create_stage(window, cx)
                    }))
                    .child(small_btn(
                        "stage_new_cancel",
                        IconName::X,
                        pal,
                        cx,
                        move |this, window, cx| this.cancel_stage_form(window, cx),
                    )),
            )
            .child(div().flex().items_center().gap(px(6.0)).child(color_picker(
                "stage_new_color",
                &LIST_COLORS,
                app.new_stage_color,
                cx,
                move |this, c, cx| {
                    this.new_stage_color = c;
                    cx.notify();
                },
            )))
            .into_any_element()
    } else {
        div()
            .id("stage_new_open")
            .mt(px(4.0))
            .h(px(30.0))
            .px(px(10.0))
            .rounded(px(R_CHIP))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(|s| s.bg(pal.hover))
            .text_size(px(12.0))
            .text_color(pal.brand)
            .on_click(cx.listener(|this, _, window, cx| this.start_new_stage(window, cx)))
            .child(svg().path(IconName::Plus.path()).size(px(14.0)).text_color(pal.brand))
            .child("新建阶段")
            .into_any_element()
    };

    div()
        .flex_none()
        .mx(px(16.0))
        .mb(px(6.0))
        .p(px(12.0))
        .rounded(px(CARD_R))
        .bg(pal.chip_bg)
        .border_1()
        .border_color(pal.separator)
        .shadow(panel_shadow(pal))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text)
                .child("阶段管理（增删改名排序；删除会把该列任务退回未归类）"),
        )
        .child(list)
        .child(new_form)
}

fn small_btn(
    id: impl Into<ElementId> + 'static,
    icon: IconName,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(24.0))
        .flex_none()
        .rounded(px(R_CHIP))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
        .child(svg().path(icon.path()).size(px(14.0)).text_color(pal.text_secondary))
}
