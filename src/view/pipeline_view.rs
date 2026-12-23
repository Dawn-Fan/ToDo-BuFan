//! 流水线看板视图（v11 · B 方案）。
//!
//! 列 = 阶段（`AppData.stages`），卡片 = **需求**（`Requirement`）。需求下面挂多个开发任务
//! （`Todo` 用 `requirement_id` 指向需求）。第一期改阶段用**卡片 ◀▶ 相邻移列** + 需求详情里
//! 的 ◀▶；`gpui_kit` 无原生拖拽，指针拖拽作 fast-follow。
//!
//! 点需求卡片 → 右侧内联详情：改字段（标题/负责人/来源/期望上线）、看/加/勾/摘开发任务、删需求。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::{card_shadow, panel_shadow, Palette, LIST_COLORS, R_CHIP};
use super::widgets::{circle_checkbox, color_picker, hint_bar};
use crate::model::{Priority, Requirement, Todo};
use crate::pipeline_hit::ColRect;
use crate::{due_label, priority_color, truncate, TodoApp};

const MIN_COL: f32 = 220.0;
const CARD_R: f32 = 11.0;
const DETAIL_W: f32 = 330.0;

/// 需求卡片排序：优先级 → 期望上线 → 创建。
fn req_order(a: &Requirement, b: &Requirement) -> std::cmp::Ordering {
    a.priority
        .cmp(&b.priority)
        .then_with(|| match (a.due_at, b.due_at) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        })
        .then_with(|| a.created_at.cmp(&b.created_at))
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let reqs = app.pipeline_requirements();
    let stages = app.data.stages_sorted();

    // 工具条：标题 + ＋新需求 + 阶段管理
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
                .child(app.pipeline_scope_label()),
        )
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_tertiary)
                .child(format!("{} 个需求", reqs.len())),
        )
        .child(div().flex_1())
        .child(
            div()
                .w(px(220.0))
                .h(px(28.0))
                .flex_none()
                .child(Input::new(&app.new_req_input).appearance(true).bordered(true)),
        )
        .child(plus_button("＋ 新需求", pal, cx, |this, window, cx| {
            this.create_requirement(window, cx)
        }))
        .child(stage_manage_button(app, pal, cx));

    if let Some(bar) = hint_bar(app, pal) {
        toolbar = toolbar.child(div().id("hint_wrap").flex().flex_col().w_full().child(bar));
    }

    // 看板列
    let mut board = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_row()
        .gap(px(12.0))
        .px(px(16.0))
        .pb(px(14.0))
        .overflow_x_scrollbar();
    board = board.child(column(None, "未归类".to_string(), 0x00000000, &reqs, app, pal, cx));
    for s in stages.iter() {
        board = board.child(column(Some(s.id), s.name.clone(), s.color, &reqs, app, pal, cx));
    }

    let manage = if app.show_stage_manage {
        stage_manage_panel(app, pal, cx).into_any_element()
    } else {
        Empty.into_any_element()
    };

    // 右侧需求详情（选中才出）
    let detail = match app.selected_requirement.and_then(|id| app.data.req_by_id(id).map(|r| (r.id, r.title.clone()))) {
        Some((rid, _)) => requirement_detail(app, rid, pal, cx).into_any_element(),
        None => Empty.into_any_element(),
    };

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .flex()
        .flex_col()
        .child(toolbar)
        .child(manage)
        .child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .pr(px(16.0))
                .child(board)
                .child(detail),
        )
}

fn stage_manage_button(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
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

fn plus_button(
    label: &'static str,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id("plus_new_req")
        .h(px(28.0))
        .px(px(12.0))
        .rounded(px(R_CHIP))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(5.0))
        .cursor_pointer()
        .bg(pal.brand)
        .hover(|s| s.bg(pal.brand))
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
        .child(svg().path(IconName::Plus.path()).size(px(14.0)).text_color(rgb(0xFFFFFF)))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(0xFFFFFF))
                .child(label),
        )
}

fn column(
    stage: Option<u64>,
    name: String,
    color: u32,
    reqs: &[&Requirement],
    app: &TodoApp,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    let mut cards: Vec<&Requirement> = reqs.iter().copied().filter(|r| r.stage_id == stage).collect();
    cards.sort_by(|a, b| req_order(a, b));
    let count = cards.len();

    let mut col = div()
        .flex_1()
        .min_w(px(MIN_COL))
        .h_full()
        .relative()
        .flex()
        .flex_col()
        .rounded(px(CARD_R))
        .bg(pal.chip_bg)
        .border_1()
        .border_color(pal.border);

    // 跨列拖拽命中用：把本列的真实绘制矩形（窗口坐标，含横向滚动偏移）在 prepaint
    // 阶段回填到共享表。放最前 → 后续 header/卡片画在其上，卡片照常可点，本 canvas 只报坐标不拦交互。
    let bounds_sink = app.pipeline_col_bounds.clone();
    let bounds_stage = stage;
    col = col.child(
        canvas(
            move |b, _w, _cx| {
                let rect = ColRect {
                    stage: bounds_stage,
                    x: f32::from(b.origin.x),
                    y: f32::from(b.origin.y),
                    w: f32::from(b.size.width),
                    h: f32::from(b.size.height),
                };
                bounds_sink.borrow_mut().insert(bounds_stage, rect);
            },
            |_b, _s, _w, _cx| {},
        )
        .absolute()
        .inset_0(),
    );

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
                d.child(div().size(px(9.0)).flex_none().rounded_full().bg(rgb(color)))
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
                    .child(format!("{count}")),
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
        for r in cards.iter() {
            stream = stream.child(req_card(r, app, pal, cx));
        }
    }
    col.child(stream)
}

fn req_card(r: &Requirement, app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let id = r.id;
    let (done, total) = app.data.requirement_progress(id);
    let ratio = if total > 0 { (done * 100 / total) as f32 } else { 0.0 };
    let selected = app.selected_requirement == Some(id);
    // 正在拖这张卡 → 淡出成占位，拖影交给 overlay 画。
    let dragging_this = app
        .pipeline_preview
        .borrow()
        .map(|p| p.moved && p.req_id == id)
        .unwrap_or(false);
    // 拖影主色：取本卡当前阶段色（未归类回落品牌蓝）。
    let accent: Hsla = r
        .stage_id
        .and_then(|sid| app.data.stage_by_id(sid))
        .map(|s| rgb(s.color).into())
        .unwrap_or(pal.brand);

    let card = div()
        .id(("reqcard", id))
        .w_full()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(CARD_R))
        .bg(pal.panel_bg)
        .border_1()
        .border_color(if selected { pal.brand } else { pal.separator })
        .shadow(card_shadow(pal))
        .cursor_pointer()
        .when(dragging_this, |d| d.opacity(0.3))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _w, cx| {
                this.start_pipeline_drag(id, ev.position, accent, cx);
            }),
        )
        .on_click(cx.listener(move |this, _, _w, cx| this.select_requirement(id, cx)));

    let mut head = div().flex().items_start().gap(px(7.0));
    if r.priority != Priority::None {
        head = head.child(
            div()
                .size(px(8.0))
                .mt(px(4.0))
                .flex_none()
                .rounded_full()
                .bg(rgb(priority_color(r.priority))),
        );
    }
    head = head.child(
        div()
            .flex_1()
            .min_w(px(0.0))
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(px(17.0))
            .text_color(pal.text)
            .overflow_hidden()
            .child(truncate(&r.title, 40)),
    );

    let mut meta = div().flex().items_center().flex_wrap().gap(px(5.0));
    if !r.source.trim().is_empty() {
        meta = meta.child(
            div()
                .text_size(px(9.5))
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(R_CHIP))
                .bg(pal.chip_bg)
                .text_color(pal.text_secondary)
                .child(truncate(r.source.trim(), 8)),
        );
    }
    if !r.owner.trim().is_empty() {
        meta = meta.child(
            div()
                .text_size(px(11.0))
                .text_color(pal.text_tertiary)
                .child(format!("@{}", truncate(r.owner.trim(), 6))),
        );
    }
    if let Some(due) = r.due_at {
        meta = meta.child(
            div()
                .text_size(px(11.0))
                .text_color(if r.is_overdue() { pal.danger } else { pal.text_tertiary })
                .child(due_label(due, due)),
        );
    }
    let meta = if meta_children_empty(r) {
        Empty.into_any_element()
    } else {
        meta.into_any_element()
    };

    // 进度条 + X/Y
    let prog = div()
        .flex()
        .flex_col()
        .gap(px(3.0))
        .child(
            div()
                .w_full()
                .h(px(5.0))
                .rounded(px(R_CHIP))
                .bg(pal.input_bg)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(ratio / 100.0))
                        .rounded(px(R_CHIP))
                        .bg(pal.success),
                ),
        )
        .child(
            div()
                .text_size(px(10.0))
                .text_color(pal.text_tertiary)
                .child(format!("开发任务 {done}/{total}")),
        );

    let mover = div()
        .flex()
        .items_center()
        .justify_between()
        .pt(px(2.0))
        .child(arrow(("reqleft", id), IconName::ChevronLeft, pal, cx, move |this, cx| {
            this.board_move_req_stage(id, -1, cx)
        }))
        .child(
            div()
                .text_size(px(10.5))
                .text_color(pal.text_quaternary)
                .child("◀ ▶ 移列"),
        )
        .child(arrow(("regright", id), IconName::ChevronRight, pal, cx, move |this, cx| {
            this.board_move_req_stage(id, 1, cx)
        }));

    card.child(head).child(meta).child(prog).child(mover)
}

fn meta_children_empty(r: &Requirement) -> bool {
    r.source.trim().is_empty() && r.owner.trim().is_empty() && r.due_at.is_none()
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
        // 箭头吃掉鼠标按下 → 卡片外层 on_mouse_down 不会被触发（避免点箭头顺带起拖）。
        .on_mouse_down(MouseButton::Left, |_ev, _w, _cx| {})
        .on_click(cx.listener(move |this, _, _w, cx| on_click(this, cx)))
        .child(svg().path(icon.path()).size(px(15.0)).text_color(pal.text_secondary))
}

/// 右侧需求详情面板。
fn requirement_detail(app: &TodoApp, rid: u64, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let Some(r) = app.data.req_by_id(rid) else {
        return div().into_any_element();
    };
    let stage_name = r
        .stage_id
        .and_then(|sid| app.data.stage_name(sid))
        .unwrap_or_else(|| "未归类".to_string());
    let stage_color = r.stage_id.and_then(|sid| app.data.stage_by_id(sid)).map(|s| s.color);
    let (done, total) = app.data.requirement_progress(rid);
    let tasks = app.data.dev_tasks_of(rid);
    let editing = |field: &str| app.editing_req_field.as_ref().map(|(_, f)| *f == field).unwrap_or(false);

    let mut panel = div()
        .w(px(DETAIL_W))
        .flex_none()
        .h_full()
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .rounded(px(CARD_R))
        .bg(pal.panel_bg)
        .border_1()
        .border_color(pal.separator)
        .shadow(panel_shadow(pal))
        .overflow_y_scrollbar();

    // 头部：标题 + 关闭
    panel = panel.child(
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text)
                    .child(r.title.clone()),
            )
            .child(icon_btn("req_close", IconName::X, pal, cx, |this, window, cx| {
                this.close_requirement_detail(window, cx)
            })),
    );

    // 阶段行：◀ [名] ▶
    panel = panel.child(
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(11.5))
                    .w(px(56.0))
                    .flex_none()
                    .text_color(pal.text_tertiary)
                    .child("阶段"),
            )
            .child(arrow(("det_left", rid), IconName::ChevronLeft, pal, cx, move |this, cx| {
                this.board_move_req_stage(rid, -1, cx)
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .size(px(9.0))
                            .rounded_full()
                            .bg(stage_color.map(rgb).unwrap_or_else(|| rgb(0x9AA0B4))),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pal.text)
                            .child(stage_name),
                    ),
            )
            .child(arrow(("det_right", rid), IconName::ChevronRight, pal, cx, move |this, cx| {
                this.board_move_req_stage(rid, 1, cx)
            })),
    );

    // 可编辑字段
    panel = panel
        .child(field_row("负责人", "owner", &r.owner, "—", editing("owner"), pal, cx, app))
        .child(field_row("来源", "source", &r.source, "—", editing("source"), pal, cx, app))
        .child(field_row(
            "期望上线",
            "due",
            &r.due_at
                .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                .map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_else(|| "—".to_string()),
            "—",
            editing("due"),
            pal,
            cx,
            app,
        ));

    // 开发任务
    panel = panel.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .pt(px(6.0))
            .border_t_1()
            .border_color(pal.separator)
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text)
                    .child(format!("开发任务（{done}/{total}）")),
            ),
    );
    for t in tasks.iter() {
        let tid = t.id;
        if app.editing_dev_task == Some(tid) {
            panel = panel.child(dev_task_editor(t, app, pal, cx));
            continue;
        }
        let owner_tag = if t.owner.trim().is_empty() {
            Empty.into_any_element()
        } else {
            div()
                .text_size(px(10.5))
                .flex_none()
                .text_color(pal.text_tertiary)
                .child(truncate(t.owner.trim(), 5))
                .into_any_element()
        };
        panel = panel.child(
            div()
                .id(("devtask", tid))
                .flex()
                .items_center()
                .gap(px(7.0))
                .px(px(6.0))
                .py(px(5.0))
                .rounded(px(7.0))
                .bg(pal.chip_bg)
                .child(circle_checkbox(
                    ("devchk", tid),
                    t.completed,
                    rgb(priority_color(t.priority)).into(),
                    pal,
                    cx,
                    move |this, _w, cx| this.toggle_todo(tid, cx),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(11.5))
                        .text_color(if t.completed { pal.text_quaternary } else { pal.text })
                        .overflow_hidden()
                        .child(truncate(&t.title, 22)),
                )
                .child(owner_tag)
                .child(icon_btn(
                    ("devedit", tid),
                    IconName::Pencil,
                    pal,
                    cx,
                    move |this, window, cx| this.start_edit_dev_task(tid, window, cx),
                ))
                .child(icon_btn(
                    ("devunlink", tid),
                    IconName::X,
                    pal,
                    cx,
                    move |this, _w, cx| this.set_task_requirement(tid, None, cx),
                )),
        );
    }
    panel = panel.child(
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .mt(px(2.0))
            .child(div().flex_1().min_w(px(0.0)).child(Input::new(&app.dev_task_input).appearance(true).bordered(true)))
            .child(icon_btn("dev_add", IconName::Plus, pal, cx, |this, window, cx| {
                this.add_dev_task(window, cx)
            })),
    );

    // 删除需求
    panel = panel.child(
        div()
            .id("req_delete")
            .mt(px(8.0))
            .h(px(30.0))
            .px(px(10.0))
            .rounded(px(R_CHIP))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(|s| s.bg(pal.danger_soft))
            .text_size(px(12.0))
            .text_color(pal.danger)
            .on_click(cx.listener(|this, _, window, cx| this.delete_selected_requirement(window, cx)))
            .child(svg().path(IconName::Trash.path()).size(px(14.0)).text_color(pal.danger))
            .child("删除需求（开发任务解除关联，不删任务）"),
    );

    panel.into_any_element()
}

/// 开发任务就地编辑卡：标题 / 负责人 / 优先级 / 期望完成 / 备注。
/// 负责人、优先级点击即时生效；标题/期望完成/备注点「保存」写回。深层字段走「完整编辑」。
fn dev_task_editor(
    t: &Todo,
    app: &TodoApp,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> AnyElement {
    let tid = t.id;
    let owners = app.data.owners.clone();
    let cur_owner = t.owner.clone();

    let label = |txt: &'static str| {
        div()
            .text_size(px(10.5))
            .w(px(46.0))
            .flex_none()
            .text_color(pal.text_tertiary)
            .child(txt)
    };

    // 负责人芯片（含「无」清空）
    let mut chiprow = div().flex().flex_wrap().gap(px(5.0)).flex_1().min_w(px(0.0));
    chiprow = chiprow.child(tiny_chip(
        "chip-owner-none",
        "无",
        cur_owner.trim().is_empty(),
        pal,
        cx,
        move |this, cx| this.set_dev_task_owner(tid, String::new(), cx),
    ));
    for (i, name) in owners.iter().enumerate() {
        let n = name.clone();
        let on = cur_owner == *name;
        chiprow = chiprow.child(tiny_chip(("chip-owner", i), n.clone(), on, pal, cx, move |this, cx| {
            this.set_dev_task_owner(tid, n.clone(), cx)
        }));
    }

    // 优先级分段
    let prirow = div().flex().items_center().gap(px(5.0)).flex_1().min_w(px(0.0));
    let prirow = prirow
        .child(tiny_chip("chip-pri-high", "高", t.priority == Priority::High, pal, cx, move |this, cx| {
            this.set_dev_task_priority(tid, Priority::High, cx)
        }))
        .child(tiny_chip("chip-pri-mid", "中", t.priority == Priority::Medium, pal, cx, move |this, cx| {
            this.set_dev_task_priority(tid, Priority::Medium, cx)
        }))
        .child(tiny_chip("chip-pri-low", "低", t.priority == Priority::Low, pal, cx, move |this, cx| {
            this.set_dev_task_priority(tid, Priority::Low, cx)
        }))
        .child(tiny_chip("chip-pri-none", "无", t.priority == Priority::None, pal, cx, move |this, cx| {
            this.set_dev_task_priority(tid, Priority::None, cx)
        }));

    div()
        .id(("devedit", tid))
        .flex()
        .flex_col()
        .gap(px(7.0))
        .p(px(10.0))
        .rounded(px(9.0))
        .bg(pal.panel_bg)
        .border_1()
        .border_color(pal.brand)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(label("标题"))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(Input::new(&app.dev_title_input).appearance(true).bordered(true)),
                ),
        )
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(6.0))
                .child(label("负责人"))
                .child(chiprow),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(label("优先级"))
                .child(prirow),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(label("期望完成"))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(Input::new(&app.dev_due_input).appearance(true).bordered(true)),
                ),
        )
        .child(
            div()
                .flex()
                .items_start()
                .gap(px(6.0))
                .child(label("备注"))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(Input::new(&app.dev_notes_input).appearance(true).bordered(true)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .pt(px(2.0))
                .child(
                    div()
                        .id(("devsave", tid))
                        .h(px(26.0))
                        .px(px(13.0))
                        .rounded(px(R_CHIP))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .bg(pal.brand)
                        .text_size(px(11.5))
                        .text_color(rgb(0xFFFFFF))
                        .on_click(cx.listener(move |this, _ev, window, cx| {
                            this.commit_edit_dev_task(window, cx)
                        }))
                        .child("保存"),
                )
                .child(
                    div()
                        .id(("devcancel", tid))
                        .h(px(26.0))
                        .px(px(11.0))
                        .rounded(px(R_CHIP))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .bg(pal.chip_bg)
                        .text_size(px(11.5))
                        .text_color(pal.text_secondary)
                        .on_click(cx.listener(move |this, _ev, window, cx| {
                            this.cancel_edit_dev_task(window, cx)
                        }))
                        .child("取消"),
                )
                .child(
                    div()
                        .id(("devfull", tid))
                        .flex_1()
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .justify_end()
                        .cursor_pointer()
                        .text_size(px(11.0))
                        .text_color(pal.brand)
                        .on_click(cx.listener(move |this, _ev, window, cx| {
                            this.open_task_full_edit(tid, window, cx)
                        }))
                        .child("完整编辑（子任务/标签/依赖）↗"),
                ),
        )
        .into_any_element()
}

/// 编辑卡里的小芯片（负责人 / 优先级）。
fn tiny_chip(
    id: impl Into<ElementId> + 'static,
    text: impl Into<SharedString>,
    on: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    let shown: SharedString = text.into();
    div()
        .id(id)
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(R_CHIP))
        .flex()
        .items_center()
        .cursor_pointer()
        .flex_none()
        .bg(if on { pal.brand_soft } else { pal.chip_bg })
        .border_1()
        .border_color(if on { pal.brand } else { pal.border })
        .text_size(px(11.0))
        .text_color(if on { pal.brand } else { pal.text_secondary })
        .on_click(cx.listener(move |this, _ev, _w, cx| on_click(this, cx)))
        .child(shown)
}

/// 一行可编辑字段：非编辑态显示文本 + ✎；编辑态显示输入框 + ✓/✕。
fn field_row(
    label: &'static str,
    field: &'static str,
    value: &str,
    placeholder: &'static str,
    editing: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    app: &TodoApp,
) -> AnyElement {
    let left = div()
        .text_size(px(11.5))
        .w(px(56.0))
        .flex_none()
        .text_color(pal.text_tertiary)
        .child(label);
    if editing {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(left)
            .child(div().flex_1().min_w(px(0.0)).child(Input::new(&app.req_field_input).appearance(true).bordered(true)))
            .child(icon_btn("fld_ok", IconName::Check, pal, cx, |this, window, cx| {
                this.commit_edit_req_field(window, cx)
            }))
            .child(icon_btn("fld_cancel", IconName::X, pal, cx, |this, window, cx| {
                this.cancel_edit_req_field(window, cx)
            }))
            .into_any_element()
    } else {
        div()
            .id(field)
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_edit_req_field(field, window, cx)
            }))
            .child(left)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.0))
                    .text_color(if value == placeholder { pal.text_quaternary } else { pal.text })
                    .overflow_hidden()
                    .child(value.to_string()),
            )
            .child(svg().path(IconName::Pencil.path()).size(px(12.0)).text_color(pal.text_quaternary))
            .into_any_element()
    }
}

fn icon_btn(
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

/// 阶段管理面板（沿用 A，作用对象已是需求）。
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
            .border_color(pal.separator)
            .child(div().size(px(11.0)).flex_none().rounded_full().bg(rgb(s.color)));
        if editing {
            row = row
                .child(
                    div()
                        .flex_1()
                        .min_w(px(120.0))
                        .child(Input::new(&app.stage_name_input).appearance(false).bordered(false)),
                )
                .child(icon_btn("stage_ok", IconName::Check, pal, cx, move |this, window, cx| {
                    this.commit_rename_stage(window, cx)
                }))
                .child(icon_btn("stage_cancel", IconName::X, pal, cx, move |this, window, cx| {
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
                        .child(s.name.clone()),
                )
                .child(icon_btn(("stage_up", sid), IconName::MoveUp, pal, cx, move |this, _w, cx| {
                    this.reorder_stage(sid, -1, cx)
                }))
                .child(icon_btn(("stage_down", sid), IconName::MoveDown, pal, cx, move |this, _w, cx| {
                    this.reorder_stage(sid, 1, cx)
                }))
                .child(icon_btn(("stage_edit", sid), IconName::Pencil, pal, cx, move |this, window, cx| {
                    this.start_rename_stage(sid, window, cx)
                }));
            if pending_del {
                row = row
                    .child(div().text_size(px(11.0)).text_color(pal.danger).child("删除并退回未归类？"))
                    .child(icon_btn(("stage_del_yes", sid), IconName::Check, pal, cx, move |this, _w, cx| {
                        this.confirm_delete_stage(cx)
                    }))
                    .child(icon_btn(("stage_del_no", sid), IconName::X, pal, cx, move |this, _w, cx| {
                        this.ask_delete_stage(sid, cx)
                    }));
            } else {
                row = row.child(icon_btn(("stage_del", sid), IconName::Trash, pal, cx, move |this, _w, cx| {
                    this.ask_delete_stage(sid, cx)
                }));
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
                    .child(div().flex_1().child(Input::new(&app.new_stage_input).appearance(false).bordered(false)))
                    .child(icon_btn("stage_new_ok", IconName::Check, pal, cx, move |this, window, cx| {
                        this.create_stage(window, cx)
                    }))
                    .child(icon_btn("stage_new_cancel", IconName::X, pal, cx, move |this, window, cx| {
                        this.cancel_stage_form(window, cx)
                    })),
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
                .child("阶段管理（增删改名排序；删除会把该列需求退回未归类）"),
        )
        .child(list)
        .child(new_form)
}
