//! 人员档案视图：全量表格 + 单元格就地编辑 + 敏感列展开/复制 + 字段管理 + 导出。
//!
//! 右侧的人物面板画在本视图内部，没有复用任务详情那一列——那一列的显示条件
//! 是 `view_mode == Tasks`，跨视图共用会把两个互不相干的状态机搅在一起。
//!
//! ## 一个和原型不同的地方
//! 原型里写的是「Enter 保存 / Esc 取消」。gpui-component 的 `Input` 没有对外暴露
//! 确认事件（`src/input/` 里只有 `on_paste` / `on_token_click` 之类），
//! 而本仓库早就吃过「只绑回车、结果收不到键映射」的亏（IMPLEMENTATION-NOTES §4.23）。
//! 所以这里给每个编辑态单元格配了明确的 ✓ / ✗ 按钮，不赌键盘事件。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::*;

use super::palette::{panel_shadow, Palette, R_CARD, R_CHIP, R_CTRL};
use super::widgets::empty_state;
use crate::people::{FieldKind, PersonField};
use crate::TodoApp;

/// 列宽。表格是自绘的 flex 行，没有 CSS 的自动布局，
/// 所以宽度必须显式给；窄屏时靠外层横向滚动，不压缩列（压缩会把 IP、日期挤成两行）。
fn col_width(f: &PersonField) -> f32 {
    match f.kind {
        FieldKind::Number => 72.0,
        FieldKind::Date => 104.0,
        FieldKind::Secret => 168.0,
        FieldKind::Enum => 92.0,
        // 姓名要给足，被截断的话整行就认不出是谁了
        _ if f.key == crate::people::K_NAME => 104.0,
        _ if f.key == crate::people::K_NOTES => 150.0,
        _ => 118.0,
    }
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let fields = &app.data.person_fields;
    let persons = &app.data.persons;

    // ── 工具条 ──
    let toolbar = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(9.0))
        .px(px(16.0))
        .py(px(12.0))
        .border_b_1()
        .border_color(pal.separator)
        .child(
            div()
                .text_size(px(16.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.text)
                .child("人员"),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(pal.text_tertiary)
                .child(format!("{}", persons.len())),
        )
        .child(div().flex_1())
        .child(head_btn(("pv_add", 0usize), "＋ 新增人员", pal.brand, pal.panel_bg, cx, |this, w, cx| {
            this.add_person_row(w, cx);
        }))
        .child(head_btn(("pv_fields", 1usize), "字段管理", pal.text_secondary, pal.chip_bg, cx, |_this, _w, cx| {
            _this.toggle_field_dialog(cx);
        }))
        .child(head_btn(("pv_export", 2usize), "导出 CSV", pal.text_secondary, pal.chip_bg, cx, |_this, _w, cx| {
            _this.export_people(cx);
        }));

    // ── 表格 ──
    let head_row = div()
        .flex()
        .flex_row()
        .items_center()
        .px(px(12.0))
        .h(px(32.0))
        .bg(pal.line2())
        .child(
            div()
                .w(px(34.0))
                .flex_none()
                .text_size(px(11.0))
                .text_color(pal.text_quaternary)
                .child("#"),
        );
    let mut head_row = head_row;
    for f in fields.iter() {
        head_row = head_row.child(
            div()
                .w(px(col_width(f)))
                .flex_none()
                .text_size(px(11.0))
                .text_color(if f.kind == FieldKind::Secret { pal.warn() } else { pal.text_tertiary })
                .child(format!("{}{}", f.label, if f.kind == FieldKind::Secret { " ·敏感" } else { "" })),
        );
    }

    let mut body = div().flex().flex_col();
    if persons.is_empty() {
        body = body.child(
            div()
                .py(px(60.0))
                .flex()
                .justify_center()
                .child(empty_state(IconName::Users, "还没有人员档案", pal)),
        );
    }
    for (idx, p) in persons.iter().enumerate() {
        let pid = p.id;
        let selected = app.selected_person == Some(pid);
        let mut row = div()
            .id(("pv_row", pid))
            .flex()
            .flex_row()
            .items_center()
            .px(px(12.0))
            .h(px(40.0))
            .cursor_pointer()
            .bg(if selected { pal.selected } else { rgba(0x0000_0000).into() })
            .hover(|s| s.bg(if selected { pal.selected } else { pal.hover }))
            .on_click(cx.listener(move |this, _, _w, cx| {
                cx.stop_propagation();
                this.select_person(Some(pid), cx);
            }))
            .child(
                div()
                    .w(px(34.0))
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(pal.text_quaternary)
                    .child(format!("{}", idx + 1)),
            );

        for (fi, f) in fields.iter().enumerate() {
            let key = f.key.clone();
            let raw = p.get(&key).to_string();
            let cell_key = (pid, key.clone());
            let editing = app.editing_cell.as_ref() == Some(&cell_key);
            let revealed = app.revealed_cells.contains(&cell_key);
            let w = px(col_width(f));
            let is_secret = f.kind == FieldKind::Secret;

            if editing {
                let ok_key = cell_key.clone();
                let cancel_key = cell_key.clone();
                row = row.child(
                    div()
                        .w(w)
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .h(px(26.0))
                                .child(Input::new(&app.cell_input).appearance(false).bordered(false).h_full()),
                        )
                        .child(mini_btn(format!("pv-ok-{pid}-{fi}"), "✓", pal.ok(), cx, move |this, w, cx| {
                            cx.stop_propagation();
                            this.commit_cell_edit(ok_key.0, ok_key.1.clone(), w, cx);
                        }))
                        .child(mini_btn(format!("pv-no-{pid}-{fi}"), "✗", pal.text_tertiary, cx, move |this, w, cx| {
                            cx.stop_propagation();
                            let _ = cancel_key;
                            this.cancel_cell_edit(w, cx);
                        })),
                );
                continue;
            }

            let shown = if is_secret && !revealed {
                crate::people::mask(FieldKind::Secret, &raw)
            } else {
                raw.clone()
            };
            // 整格可点，不是只点一个小 ✎。
            // 原型里承诺的是「点任意单元格即可修改」，我实现时换成了 17px 的笔形图标，
            // 既偏离了你验收过的设计，也让热区小到实测时点不中。
            let edit_cell = cell_key.clone();
            let cell_secret = is_secret;
            let cell_revealed = revealed;
            let mut cell = div()
                .id(format!("pv-cell-{pid}-{fi}"))
                .w(w)
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.0))
                .overflow_hidden()
                .cursor_pointer()
                .px(px(4.0))
                .rounded(px(R_CHIP))
                .text_size(px(12.0))
                .hover(|s| s.bg(pal.hover))
                .text_color(if raw.is_empty() { pal.text_quaternary } else if is_secret && !revealed { pal.text_tertiary } else { pal.text_secondary })
                .on_click(cx.listener(move |this, _, w, cx| {
                    // 冒泡会走到父行的 select_person，所以这里自己把「选中 + 进入编辑」
                    // 一起做掉，再止住冒泡，避免两个 handler 对同一份状态各写一半。
                    cx.stop_propagation();
                    this.select_person(Some(edit_cell.0), cx);
                    // 敏感列还没展开时，点格子先展开而不是直接进编辑态——
                    // 编辑框里会回填明文，等于绕过了「主动展开」这一步。
                    if cell_secret && !cell_revealed {
                        this.toggle_reveal(edit_cell.0, edit_cell.1.clone(), cx);
                    } else {
                        this.begin_cell_edit(edit_cell.0, edit_cell.1.clone(), w, cx);
                    }
                }))
                .child(if raw.is_empty() && !is_secret {
                    "—".to_string()
                } else if raw.is_empty() {
                    "（空）".to_string()
                } else {
                    shown
                });

            if f.key == crate::people::K_NAME {
                cell = cell.font_weight(FontWeight::SEMIBOLD).text_color(pal.text);
            }
            if is_secret && !raw.is_empty() {
                let rev_key = cell_key.clone();
                cell = cell.child(
                    div()
                        .id(format!("pv-eye-{pid}-{fi}"))
                        .flex_none()
                        .cursor_pointer()
                        .px(px(3.0))
                        .text_size(px(11.0))
                        .text_color(pal.text_tertiary)
                        .hover(|s| s.text_color(pal.brand))
                        .on_click(cx.listener(move |this, _, _w, cx| {
                            cx.stop_propagation();
                            this.toggle_reveal(rev_key.0, rev_key.1.clone(), cx);
                        }))
                        .child(if revealed { "🙈" } else { "👁" }),
                );
                if revealed {
                    let cp_val = raw.clone();
                    cell = cell.child(mini_btn(format!("pv-cp-{pid}-{fi}"), "复制", pal.brand, cx, {
                        let v = cp_val.clone();
                        move |this, _w, cx| {
                            cx.stop_propagation();
                            this.copy_person_field(v.clone(), cx)
                        }
                    }));
                }
            }
            row = row.child(cell);
        }
        body = body.child(row);
    }

    // 列是固定宽度、总宽必然超过可视区（11 列 ≈ 1300px）。不加横向滚动，
    // 右边几列直接看不见，而「全量展示」正是这个页面的目的。
    //
    // 用 `overflow_scrollbar()`（= ScrollbarAxis::Both）而**不是**先 y 再 x：
    // 两个轴挂在同一个容器上才不会出现「套一层内层滚动、普通滚轮永远滚不到横向」
    // 的问题——月视图当初就是被这样误判成「拖不动」的。
    let total_w = 34.0 + fields.iter().map(col_width).sum::<f32>() + 24.0;
    // 外层是可点击的"画布"，内层才是滚动容器（on_click 不能挂在 overflow_scrollbar 的返回类型上）。
    // 点内层空白 → 事件冒泡到外层 → 取消选中、收起右侧面板；行与单元格自带 stop_propagation。
    let table = div()
        .id("pv_canvas")
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .on_click(cx.listener(|this, _ev, _w, cx| {
            if this.selected_person.is_some() {
                this.select_person(None, cx);
            }
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .overflow_scrollbar()
                .child(
                    div()
                        .w(px(total_w))
                        .flex()
                        .flex_col()
                        .child(head_row)
                        .child(body),
                ),
        );

    // ── 右侧：选中的人（未选中时整块不渲染，见下方 main_row 拼接）──
    // 两个分支返回不同类型（一个带滚动容器），所以统一成 AnyElement。
    let side: Option<AnyElement> = match app.selected_person.and_then(|id| app.data.person_by_id(id)) {
        Some(p) => {
            let pid = p.id;
            let open = app.data.open_count_of_owner(&p.name);
            let mut panel = div()
                .w(px(300.0))
                .h_full()
                .flex_none()
                .flex()
                .flex_col()
                .bg(pal.detail_bg)
                .shadow(panel_shadow(pal.is_dark))
                .border_l_1()
                .border_color(pal.separator)
                .overflow_y_scrollbar()
                .px(px(14.0))
                .py(px(16.0))
                .child(
                    div()
                        .text_size(px(15.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(if p.name.trim().is_empty() { "未命名".to_string() } else { p.name.clone() }),
                )
                .child(
                    div()
                        .mt(px(3.0))
                        .text_size(px(11.5))
                        .text_color(pal.text_tertiary)
                        .child(format!("名下 {open} 件未完成任务")),
                )
                .child(
                    div()
                        .mt(px(14.0))
                        .child(tip_box(
                            if app.revealed_cells.iter().next().is_some() {
                                REVEAL_TIP
                            } else {
                                EXPORT_TIP
                            },
                            pal,
                        )),
                );
            for f in fields.iter() {
                let v = p.get(&f.key);
                let display = if f.kind == FieldKind::Secret {
                    crate::people::mask(FieldKind::Secret, v)
                } else {
                    v.to_string()
                };
                panel = panel.child(
                    div()
                        .mt(px(10.0))
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(pal.text_quaternary)
                                .child(f.label.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(if display.is_empty() { pal.text_quaternary } else { pal.text })
                                .child(if display.is_empty() { "未填写".to_string() } else { display }),
                        ),
                );
            }
            panel = panel
                .child(
                    div()
                        .mt(px(18.0))
                        .flex()
                        .gap(px(8.0))
                        .child(head_btn(("pv_rename", pid), "改名", pal.brand, pal.brand_soft, cx, move |this, w, cx| {
                            this.begin_cell_edit(pid, crate::people::K_NAME.to_string(), w, cx);
                        }))
                        .child(head_btn(("pv_del", pid), "删除档案", pal.danger, pal.danger_soft, cx, move |this, _w, cx| {
                            let _ = _w;
                            this.ask_delete_person(pid, cx);
                        })),
                );
            if app.pending_person_delete == Some(pid) {
                panel = panel.child(
                    div()
                        .mt(px(10.0))
                        .p(px(11.0))
                        .rounded(px(R_CHIP))
                        .bg(pal.danger_soft)
                        .text_size(px(11.5))
                        .text_color(pal.danger)
                        .child("再点一次「删除档案」确认删除。任务上已派给的记录不会因此改变。"),
                );
            }
            Some(panel.into_any_element())
        }
        // 未选中人：不返回空态占位栏。
        None => None,
    };

    // 主行：表格（flex_1）+ 右侧面板（仅选中人时拼上）。未选中时表格拿满整行宽度。
    let mut main_row = div()
        .flex_1()
        .min_h(px(0.0))
        .flex()
        .flex_row()
        .child(table);
    if let Some(s) = side {
        main_row = main_row.child(s);
    }

    let mut root = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .bg(pal.panel_bg)
        .child(toolbar)
        .child(main_row);

    if app.show_field_dialog {
        root = root.child(field_dialog(app, fields, pal, cx));
    }
    root.into_any_element()
}

// 姓名被点时由 `begin_cell_edit` 在提示条里说明原因——
// 在用户刚做完动作的那一刻解释，比预先挂 tooltip 更容易被看到。
const EXPORT_TIP: &str = "导出 CSV 时，身份证与桌面密码这两列**永远不会写进文件**。界面上可以展开查看和复制，那是你当下的动作；落成文件就脱离本机控制了。";
const REVEAL_TIP: &str = "有敏感字段处于展开状态。离开电脑前点 🙈 收回；展开 30 秒后也会自动收回。";

fn head_btn(
    id: impl Into<ElementId> + Clone,
    label: &'static str,
    fg: Hsla,
    bg: Hsla,
    cx: &mut Context<TodoApp>,
    on: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(28.0))
        .px(px(11.0))
        .flex_none()
        .flex()
        .items_center()
        .rounded(px(R_CTRL))
        .cursor_pointer()
        .bg(bg)
        .text_size(px(12.0))
        .text_color(fg)
        .hover(|s| s.bg(pal_hover(bg)))
        .child(label)
        .on_click(cx.listener(move |this, _, w, cx| on(this, w, cx)))
}

/// 悬停色：直接复用底色加深会需要额外的调色函数，这里用一层半透明黑叠加，
/// 在浅色和深色主题下都成立。
fn pal_hover(_bg: Hsla) -> Hsla {
    rgba(0x0000_0014).into()
}

fn mini_btn(
    id: impl Into<ElementId> + Clone,
    glyph: &'static str,
    color: Hsla,
    cx: &mut Context<TodoApp>,
    on: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(20.0))
        .px(px(5.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(R_CHIP))
        .cursor_pointer()
        .bg(pal_chip())
        .text_size(px(11.0))
        .text_color(color)
        .child(glyph)
        .on_click(cx.listener(move |this, _, w, cx| on(this, w, cx)))
}

fn pal_chip() -> Hsla {
    rgba(0x0000_000A).into()
}

fn tip_box(text: &'static str, pal: &Palette) -> impl IntoElement {
    div()
        .p(px(11.0))
        .rounded(px(R_CARD))
        .bg(pal.chip_bg)
        .text_size(px(11.5))
        .line_height(relative(1.6))
        .text_color(pal.text_tertiary)
        .child(text)
}

fn field_dialog(app: &TodoApp, fields: &[PersonField], pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let mut list = div().flex().flex_col().gap(px(6.0));
    for (i, f) in fields.iter().enumerate() {
        let key = f.key.clone();
        let mut item = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(R_CTRL))
            .border_1()
            .border_color(pal.separator)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(12.5))
                    .text_color(pal.text)
                    .child(f.label.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(pal.text_quaternary)
                    .child(f.kind.label()),
            );
        item = if f.builtin {
            item.child(
                div()
                    .flex_none()
                    .text_size(px(11.0))
                    .text_color(pal.text_quaternary)
                    .child("内置"),
            )
        } else {
            let del = key.clone();
            item.child(
                div()
                    .id(("pv_fdel", i))
                    .flex_none()
                    .cursor_pointer()
                    .px(px(6.0))
                    .text_size(px(11.5))
                    .text_color(if app.pending_field_delete.as_deref() == Some(del.as_str()) { pal.danger } else { pal.text_tertiary })
                    .child(if app.pending_field_delete.as_deref() == Some(del.as_str()) {
                        "确认删除？"
                    } else {
                        "删除"
                    })
                    .on_click(cx.listener(move |this, _, _w, cx| {
                        this.request_delete_field(del.clone(), cx);
                    })),
            )
        };
        list = list.child(item);
    }

    div()
        .absolute()
        .inset_0()
        .bg(Hsla::from(rgba(0x2B_2724_66)))
        .flex()
        .items_start()
        .justify_center()
        .pt(px(60.0))
        .child(
            div()
                .w(px(460.0))
                .rounded(px(R_CARD))
                .bg(pal.panel_bg)
                .border_1()
                .border_color(pal.separator)
                .child(
                    div()
                        .px(px(18.0))
                        .py(px(14.0))
                        .border_b_1()
                        .border_color(pal.separator)
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text)
                                .child("字段管理"),
                        )
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(pal.text_tertiary)
                                .child("新增的字段会成为所有人共用的一列，并出现在导出里（敏感列除外）"),
                        ),
                )
                .child(
                    div()
                        .px(px(18.0))
                        .py(px(14.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .h(px(30.0))
                                        .px(px(10.0))
                                        .rounded(px(R_CTRL))
                                        .border_1()
                                        .border_color(pal.border)
                                        .child(Input::new(&app.new_field_input).appearance(false).bordered(false).h_full()),
                                )
                                .child(
                                    div()
                                        .id("pv_secret_toggle")
                                        .h(px(30.0))
                                        .px(px(10.0))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .rounded(px(R_CTRL))
                                        .bg(if app.new_field_secret { pal.warn_soft() } else { pal.chip_bg })
                                        .text_size(px(12.0))
                                        .text_color(if app.new_field_secret { pal.warn() } else { pal.text_tertiary })
                                        .on_click(cx.listener(|this, _, _w, cx| this.toggle_new_field_secret(cx)))
                                        .child(if app.new_field_secret { "敏感 · 永不导出" } else { "普通列" }),
                                )
                                .child(
                                    div()
                                        .id("pv_add_field")
                                        .h(px(30.0))
                                        .px(px(12.0))
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .rounded(px(R_CTRL))
                                        .bg(pal.brand)
                                        .text_size(px(12.0))
                                        .text_color(Hsla::from(rgba(0xFFFF_FFFF)))
                                        .on_click(cx.listener(|this, _, w, cx| this.add_field(w, cx)))
                                        .child("添加"),
                                ),
                        )
                        .child(
                            div()
                                .mt(px(14.0))
                                .child(list),
                        ),
                )
                .child(
                    div()
                        .px(px(18.0))
                        .py(px(12.0))
                        .bg(pal.line2())
                        .flex()
                        .justify_end()
                        .child(
                            div()
                                .id("pv_close_fields")
                                .h(px(28.0))
                                .px(px(14.0))
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .rounded(px(R_CTRL))
                                .bg(pal.chip_bg)
                                .text_size(px(12.0))
                                .text_color(pal.text_secondary)
                                .on_click(cx.listener(|this, _, _w, cx| this.toggle_field_dialog(cx)))
                                .child("关闭"),
                        ),
                ),
        )
}

/// 让 `Palette` 用上几个新语义色，避免为这个视图再扩结构体字段。
trait Derived {
    fn line2(&self) -> Hsla;
    fn warn(&self) -> Hsla;
    fn warn_soft(&self) -> Hsla;
    fn ok(&self) -> Hsla;
}
impl Derived for Palette {
    fn line2(&self) -> Hsla {
        self.chip_bg
    }
    fn warn(&self) -> Hsla {
        rgb(0xE094_2F).into()
    }
    fn warn_soft(&self) -> Hsla {
        rgb(0xFDF3_E4).into()
    }
    fn ok(&self) -> Hsla {
        self.success
    }
}
