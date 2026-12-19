//! 清单导航栏：智能清单、自定义清单、标签。
//!
//! 左二栏：顶部智能清单（所有 / 今天 / 最近 7 天 / 收集箱 / 已完成），
//! 中部自定义清单（可新建、改名、改色、归档、删除），底部标签（可改色、删除）。

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::palette::{
    LIST_COLORS, Palette, R_CARD, R_CHIP, R_CTRL, R_ROW, TAG_COLORS,
};
use super::widgets::{color_picker, icon_for_name, section_label};
use crate::model::INBOX_LIST_ID;
use crate::{Nav, SmartList, TodoApp, ViewMode, logic, truncate};

/// 导航行的呈现参数。`muted` / `tip` 由 [`crate::logic::nav_effect`] 推导，
/// 视图层不自己判断「这一项在甘特图里有没有意义」。
#[derive(Clone, Copy)]
struct RowState {
    active: bool,
    /// 计数用警示色（「已过期」）
    danger_count: bool,
    /// 当前视图里这一项不起作用
    muted: bool,
    tip: Option<&'static str>,
}

/// 一个导航行：图标 + 名称 + 计数，选中时品牌色高亮，置灰时降一档配色。
fn nav_row(
    id: impl Into<ElementId>,
    icon: IconName,
    icon_color: Hsla,
    label: String,
    count: usize,
    state: RowState,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    let RowState {
        active,
        danger_count,
        muted,
        tip,
    } = state;
    let base = div()
        .id(id)
        .w_full()
        .h(px(32.0))
        .px(px(10.0))
        .rounded(px(R_ROW))
        .flex()
        .items_center()
        .gap(px(9.0))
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
                .size(px(16.0))
                .flex_none()
                .text_color(if active {
                    pal.brand
                } else if muted {
                    pal.text_quaternary
                } else {
                    icon_color
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .text_size(px(13.0))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if active {
                    pal.brand
                } else if muted {
                    pal.text_quaternary
                } else {
                    pal.text
                })
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(label),
        )
        .when(count > 0, |d| {
            d.child(
                div()
                    .text_size(px(12.0))
                    .font_weight(if danger_count {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active {
                        pal.brand
                    } else if danger_count {
                        pal.danger
                    } else if muted {
                        pal.text_quaternary
                    } else {
                        pal.text_tertiary
                    })
                    .child(count.to_string()),
            )
        });
    match tip {
        Some(text) => base.tooltip(move |window, cx| {
            use gpui_kit::component::tooltip::Tooltip;
            Tooltip::new(text).build(window, cx)
        }),
        None => base,
    }
}

/// 推导一行该怎么画：在非任务视图里，不起作用的清单置灰并带上原因。
///
/// 判定全部走 [`logic::nav_effect`]，视图层不重复写规则（§4.14）。
fn row_state(app: &TodoApp, nav: &Nav, active: bool, danger_count: bool) -> RowState {
    let mut st = RowState {
        active,
        danger_count,
        muted: false,
        tip: None,
    };
    if app.view_mode != ViewMode::Tasks {
        if let logic::NavEffect::Blocked(tip) = logic::nav_effect(nav) {
            st.muted = true;
            st.tip = Some(tip);
        }
    }
    st
}

/// 小按钮：清单编辑态里的保存 / 取消 / 归档 / 删除。
fn mini_button(
    id: impl Into<ElementId>,
    label: &'static str,
    filled: bool,
    danger: bool,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    let text_color = if filled {
        rgb(0xFFFFFF).into()
    } else if danger {
        pal.danger
    } else {
        pal.text_secondary
    };
    div()
        .id(id)
        .flex_1()
        .h(px(26.0))
        .rounded(px(R_CTRL))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .bg(if filled {
            pal.brand
        } else {
            rgba(0x00000000).into()
        })
        .border_1()
        .border_color(if filled {
            pal.brand
        } else {
            pal.border
        })
        .hover(|s| {
            s.bg(if filled {
                rgb(super::palette::BRAND_HOVER).into()
            } else if danger {
                pal.danger_soft
            } else {
                pal.hover
            })
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(if filled {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(text_color)
                .child(label),
        )
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    // 内容区。之前这里没有滚动容器：清单 / 标签 / 负责人 / 已归档逐段累加，
    // 一旦超出窗口高度，底部的「+ 新建清单」和负责人输入框就被顶到屏幕外，
    // 看起来像「超过四个就不能新增了」——其实是按钮够不着（见 BUG-01）。
    let mut col = div()
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scrollbar()
        .flex()
        .flex_col()
        .gap(px(1.0));

    // ── 智能清单 ──
    col = col.child(
        div()
            .px(px(8.0))
            .pt(px(12.0))
            .flex()
            .flex_col()
            .gap(px(1.0))
            .children(SmartList::all().into_iter().map(|s| {
                let count = app.smart_count(s);
                let nav = Nav::Smart(s);
                // 已过期用红色计数，取代原来的顶部横幅
                let danger = s == SmartList::Overdue;
                let state = row_state(app, &nav, app.nav == nav, danger);
                nav_row(
                    ("smart", s as usize),
                    icon_for_name(s.icon_name()),
                    if danger { pal.danger } else { pal.text_secondary },
                    s.title().to_string(),
                    count,
                    state,
                    pal,
                    cx,
                    move |this, _, cx| this.click_sidebar_nav(Nav::Smart(s), cx),
                )
            })),
    );

    // ── 自定义清单 ──
    let mut list_section = div().flex().flex_col().gap(px(1.0)).px(px(8.0));

    for l in app.data.lists.iter().filter(|l| !l.archived) {
        let id = l.id;
        let active = app.nav == Nav::List(id);
        // 计数要跟着「只看某人」一起收窄，不然数字和点进去看到的列表对不上
        let count = app.data.open_count_in_list_scoped(id, app.gantt_filter.owner.as_deref());
        let icon = icon_for_name(&l.icon);
        let color: Hsla = rgb(l.color).into();
        let editing = app.editing_list == Some(id);
        let name = l.name.clone();

        if editing {
            list_section = list_section.child(
                div()
                    .w_full()
                    .p(px(8.0))
                    .rounded(px(R_CARD))
                    .bg(pal.panel_bg)
                    .border_1()
                    .border_color(pal.border)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .h(px(26.0))
                            .px(px(6.0))
                            .rounded(px(R_CTRL))
                            .bg(pal.input_bg)
                            .flex()
                            .items_center()
                            .child(
                                Input::new(&app.list_name_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .h_full(),
                            ),
                    )
                    .child(color_picker(
                        "list_color",
                        &LIST_COLORS,
                        l.color,
                        cx,
                        move |this, c, cx| this.recolor_list(id, c, cx),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(mini_button(
                                ("list_save", id),
                                "保存",
                                true,
                                false,
                                pal,
                                cx,
                                move |this, window, cx| {
                                    let n = this.list_name_input.read(cx).value().to_string();
                                    this.rename_list(id, &n, window, cx);
                                },
                            ))
                            .child(mini_button(
                                ("list_cancel", id),
                                "取消",
                                false,
                                false,
                                pal,
                                cx,
                                |this, window, cx| this.cancel_list_form(window, cx),
                            )),
                    )
                    .when(id != INBOX_LIST_ID, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(mini_button(
                                    ("list_archive", id),
                                    "归档",
                                    false,
                                    false,
                                    pal,
                                    cx,
                                    move |this, window, cx| {
                                        this.toggle_archive_list(id, window, cx)
                                    },
                                ))
                                .child(mini_button(
                                    ("list_delete", id),
                                    "删除",
                                    false,
                                    true,
                                    pal,
                                    cx,
                                    move |this, window, cx| this.delete_list(id, window, cx),
                                )),
                        )
                    }),
            );
        } else {
            list_section = list_section.child(
                // 编辑按钮作为 flex 兄弟节点排在行尾，不与导航行重叠：
                // 绝对定位叠在行上时，点击会被下层的导航行抢走
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .group("list_row")
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(nav_row(
                                ("list", id),
                                icon,
                                color,
                                name.clone(),
                                count,
                                row_state(app, &Nav::List(id), active, false),
                                pal,
                                cx,
                                move |this, _, cx| this.click_sidebar_nav(Nav::List(id), cx),
                            )),
                    )
                    // 悬停时显示「编辑」按钮
                    .child(
                        div()
                            .id(("list_edit", id))
                            .size(px(24.0))
                            .flex_none()
                            .rounded(px(R_CHIP))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .opacity(0.0)
                            .group_hover("list_row", |s| s.opacity(1.0).bg(pal.panel_bg))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.list_name_input.update(cx, |state, cx| {
                                    state.set_value(name.clone(), window, cx)
                                });
                                this.editing_list = Some(id);
                                cx.notify();
                            }))
                            .child(
                                svg()
                                    .path(IconName::PencilLine.path())
                                    .size(px(13.0))
                                    .text_color(pal.text_tertiary),
                            ),
                    ),
            );
        }
    }

    // 新建清单表单
    if app.show_new_list {
        list_section = list_section.child(
            div()
                .w_full()
                .p(px(8.0))
                .rounded(px(R_CARD))
                .bg(pal.panel_bg)
                .border_1()
                .border_color(pal.border)
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .h(px(26.0))
                        .px(px(6.0))
                        .rounded(px(R_CTRL))
                        .bg(pal.input_bg)
                        .flex()
                        .items_center()
                        .child(
                            Input::new(&app.list_name_input)
                                .appearance(false)
                                .bordered(false)
                                .h_full(),
                        ),
                )
                .child(color_picker(
                    "new_list_color",
                    &LIST_COLORS,
                    app.new_list_color,
                    cx,
                    |this, c, cx| {
                        this.new_list_color = c;
                        cx.notify();
                    },
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(mini_button(
                            "new_list_save",
                            "创建",
                            true,
                            false,
                            pal,
                            cx,
                            |this, window, cx| this.create_list(window, cx),
                        ))
                        .child(mini_button(
                            "new_list_cancel",
                            "取消",
                            false,
                            false,
                            pal,
                            cx,
                            |this, window, cx| this.cancel_list_form(window, cx),
                        )),
                ),
        );
    }

    col = col.child(
        div()
            .px(px(12.0))
            .pt(px(14.0))
            .pb(px(4.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pal.text_tertiary)
                    .child("清单"),
            )
            .child(
                div()
                    .id("add_list_btn")
                    .size(px(20.0))
                    .rounded(px(R_CHIP))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.hover))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.list_name_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        this.show_new_list = !this.show_new_list;
                        this.editing_list = None;
                        if !this.show_new_list {
                            // 收起表单会卸载输入框，先让它失焦
                            this.blur_inputs(window, cx);
                        }
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path(IconName::Plus.path())
                            .size(px(14.0))
                            .text_color(pal.text_tertiary),
                    ),
            ),
    );
    col = col.child(list_section);

    // ── 标签 ──
    if !app.data.tags.is_empty() {
        col = col.child(section_label("标签", pal));
        let mut tag_section = div().flex().flex_col().gap(px(1.0)).px(px(8.0));
        for (i, t) in app.data.tags.iter().enumerate() {
            let name = t.name.clone();
            let count = app.data.open_count_in_tag_scoped(&name, app.gantt_filter.owner.as_deref());
            let active = app.nav == Nav::Tag(name.clone());
            let color = t.color;
            let nav_name = name.clone();
            let edit_name = name.clone();
            let del_name = name.clone();
            tag_section = tag_section.child(
                // 改色 / 删除按钮作为 flex 兄弟节点排在行尾，避免与导航行抢点击
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .group("tag_row")
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(nav_row(
                                ("tag", i),
                                IconName::Tag,
                                rgb(color).into(),
                                name.clone(),
                                count,
                                row_state(app, &Nav::Tag(nav_name.clone()), active, false),
                                pal,
                                cx,
                                move |this, _, cx| this.click_sidebar_nav(Nav::Tag(nav_name.clone()), cx),
                            )),
                    )
                    // 悬停显示改色与删除
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .opacity(0.0)
                            .group_hover("tag_row", |s| s.opacity(1.0))
                            .child(
                                div()
                                    .id(("tag_color", i))
                                    .size(px(22.0))
                                    .rounded(px(R_CHIP))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .bg(pal.panel_bg)
                                    .hover(|s| s.bg(pal.hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        // 轮换到下一个颜色
                                        let cur = this.tag_color(&edit_name);
                                        let idx = TAG_COLORS.iter().position(|c| *c == cur);
                                        let next = TAG_COLORS
                                            .get(
                                                idx.map(|i| (i + 1) % TAG_COLORS.len())
                                                    .unwrap_or(0),
                                            )
                                            .copied()
                                            .unwrap_or(TAG_COLORS[0]);
                                        this.recolor_tag(&edit_name, next, cx);
                                    }))
                                    .child(
                                        svg()
                                            .path(IconName::Palette.path())
                                            .size(px(12.0))
                                            .text_color(pal.text_tertiary),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("tag_del", i))
                                    .size(px(22.0))
                                    .rounded(px(R_CHIP))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .bg(pal.panel_bg)
                                    .hover(|s| s.bg(pal.danger_soft))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_tag(&del_name, cx)
                                    }))
                                    .child(
                                        svg()
                                            .path(IconName::X.path())
                                            .size(px(12.0))
                                            .text_color(pal.danger),
                                    ),
                            ),
                    ),
            );
        }
        col = col.child(tag_section);
    }

    // ── 负责人 ──
    // 只在真的派活给别人时才出现，纯个人使用不会平白多出一段空列表。
    let owners = app.data.distinct_owners();
    if !owners.is_empty() {
        col = col.child(section_label("负责人", pal));
        let mut owner_section = div().flex().flex_col().gap(px(1.0)).px(px(8.0));
        let my_active = app.gantt_filter.owner.as_deref() == Some("");
        owner_section = owner_section.child(nav_row(
            ("owner", 0usize),
            IconName::UserRound,
            pal.text_secondary,
            "我自己".to_string(),
            app.data.my_open_count(),
            RowState { active: my_active, danger_count: false, muted: false, tip: Some("只看我自己手上的事") },
            pal,
            cx,
            |this, _, cx| this.toggle_owner_filter(Some(String::new()), cx),
        ));
        for (i, o) in owners.iter().enumerate() {
            let name = o.name.clone();
            let active = app.gantt_filter.owner.as_deref() == Some(name.as_str());
            let click_name = name.clone();
            // 花名册里的人可能手上没活了（改派出去、任务删完）。以前他会整条消失，
            // 现在留着，但要给个移除入口，否则打错的名字永远挂在候选里。
            // 忙的人不给这个按钮——`forget_owner` 自己也会挡，这里是双保险里的
            // 「不让用户点到一个注定失败的操作」。
            let idle = o.open == 0;
            let row = nav_row(
                ("owner", i + 1),
                IconName::User,
                pal.text_secondary,
                name.clone(),
                o.open,
                // 等我验收的数量用警示色：那是欠在我自己的事
                RowState {
                    active,
                    danger_count: o.awaiting_me > 0,
                    muted: false,
                    tip: if o.awaiting_me > 0 {
                        None
                    } else if idle {
                        Some("手上没有未完成的任务")
                    } else {
                        Some("只看这个人手上的事")
                    },
                },
                pal,
                cx,
                move |this, _, cx| {
                    this.toggle_owner_filter(Some(click_name.clone()), cx);
                },
            );
            if !idle {
                owner_section = owner_section.child(row.into_any_element());
                continue;
            }
            let del_name = name.clone();
            owner_section = owner_section.child(
                div()
                    .flex()
                    .items_center()
                    .child(div().flex_1().min_w(px(0.0)).child(row))
                    .child(
                        div()
                            .id(("owner_forget", i))
                            .w(px(20.0))
                            .h(px(20.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .rounded(px(R_CHIP))
                            .text_size(px(13.0))
                            .text_color(pal.text_tertiary)
                            .hover(|s| s.bg(pal.hover).text_color(pal.danger))
                            .tooltip(move |window, cx| {
                                use gpui_kit::component::tooltip::Tooltip;
                                Tooltip::new("从名单移除（仅空闲的人可移除）").build(window, cx)
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.forget_owner(&del_name, cx);
                            }))
                            .child("×"),
                    ),
            );
        }
        col = col.child(owner_section);
    }

    // 已归档清单
    let archived: Vec<_> = app.data.lists.iter().filter(|l| l.archived).collect();
    if !archived.is_empty() {
        col = col.child(section_label("已归档的清单", pal));
        let mut arc = div().flex().flex_col().gap(px(1.0)).px(px(8.0));
        for l in archived {
            let id = l.id;
            let count = app.data.open_count_in_list_scoped(id, app.gantt_filter.owner.as_deref());
            arc = arc.child(nav_row(
                ("archived", id),
                IconName::Archive,
                pal.text_tertiary,
                truncate(&l.name, 14),
                count,
                row_state(app, &Nav::List(id), app.nav == Nav::List(id), false),
                pal,
                cx,
                move |this, _, cx| this.click_sidebar_nav(Nav::List(id), cx),
            ));
        }
        col = col.child(arc);
    }

    // 底部统计钉在窗口下缘，不参与滚动——它一直在才有「还能往下翻」的参照
    let footer = div()
        .flex_none()
        .px(px(14.0))
        .py(px(10.0))
        .border_t_1()
        .border_color(pal.separator)
        .text_size(px(11.5))
        .text_color(pal.text_tertiary)
        .child(format!(
            "共 {} 个任务 · {} 个未完成",
            app.data.todos.len(),
            app.data.todos.iter().filter(|t| !t.completed).count()
        ));

    div()
        .w(px(crate::gantt::SIDEBAR_W))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(pal.sidebar_bg)
        .border_r_1()
        .border_color(pal.separator)
        .child(col)
        .child(footer)
}
