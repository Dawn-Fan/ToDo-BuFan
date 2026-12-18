//! 公共小部件：图标映射、圆形复选框、优先级旗子、标签胶囊、空状态等。

use gpui_kit::assets::IconName;
use gpui_kit::*;

use super::palette::Palette;
use crate::model::Priority;
use crate::{TodoApp, priority_color, truncate};

/// 把清单里存的图标名（kebab-case）映射到内置图标枚举。
/// 找不到时回落到 `folder`，保证任何自定义清单都有图标。
pub fn icon_for_name(name: &str) -> IconName {
    match name {
        "inbox" => IconName::Inbox,
        "list-todo" => IconName::ListTodo,
        "calendar-days" => IconName::CalendarDays,
        "calendar-range" => IconName::CalendarRange,
        "circle-check" => IconName::CircleCheck,
        "briefcase" => IconName::Briefcase,
        "folder" => IconName::Folder,
        "folder-open" => IconName::FolderOpen,
        "star" => IconName::Star,
        "target" => IconName::Target,
        "goal" => IconName::Goal,
        "book" => IconName::Book,
        "heart" => IconName::Heart,
        "home" => IconName::House,
        "rocket" => IconName::Rocket,
        "code" => IconName::Code,
        "graduation-cap" => IconName::GraduationCap,
        "dumbbell" => IconName::Dumbbell,
        "plane" => IconName::Plane,
        "shopping-cart" => IconName::ShoppingCart,
        "wallet" => IconName::Wallet,
        "lightbulb" => IconName::Lightbulb,
        _ => IconName::Folder,
    }
}

/// 圆形复选框：未完成时为空心圆，悬停时显示品牌色描边；完成后为实心品牌色带对勾。
pub fn circle_checkbox(
    id: impl Into<ElementId>,
    checked: bool,
    accent: Hsla,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    let base = div()
        .id(id)
        .size(px(18.0))
        .rounded_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer();

    let styled = if checked {
        base.bg(accent).border_1().border_color(accent).child(
            svg()
                .path(IconName::Check.path())
                .size(px(11.0))
                .text_color(rgb(0xFFFFFF)),
        )
    } else {
        base.border_1()
            .border_color(pal.text_quaternary)
            .hover(|s| s.border_color(accent).bg(pal.brand_soft))
    };

    styled.on_click(cx.listener(move |this, _, window, cx| {
        on_click(this, window, cx);
    }))
}

/// 优先级色条：任务行最左侧的竖条，对应滴答清单的行首色条。
/// `None` 档返回透明占位，保持所有行文字对齐；已完成任务置灰。
pub fn priority_bar(priority: Priority, completed: bool) -> impl IntoElement {
    let color: Hsla = if priority == Priority::None {
        rgba(0x00000000).into()
    } else if completed {
        rgba(0xC9CDD4FF).into()
    } else {
        rgb(priority_color(priority)).into()
    };
    div()
        .w(px(3.0))
        .h(px(18.0))
        .rounded(px(1.5))
        .flex_none()
        .bg(color)
}

/// 标签胶囊：带圆点的小标签。
pub fn tag_chip(name: &str, color: u32, pal: &Palette) -> impl IntoElement {
    let c: Hsla = rgb(color).into();
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .px(px(7.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .bg(pal.chip_bg)
        .child(div().size(px(6.0)).rounded_full().bg(c).flex_none())
        .child(
            div()
                .text_size(px(11.5))
                .text_color(pal.text_secondary)
                .child(truncate(name, 12)),
        )
}

/// 带图标的元信息条目（清单名、日期等）。
pub fn meta_item(icon: IconName, text: String, color: Hsla) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .flex_none()
        .child(svg().path(icon.path()).size(px(12.0)).text_color(color))
        .child(div().text_size(px(12.0)).text_color(color).child(text))
}

/// 分区小标题（侧边栏「清单」「标签」等）。
pub fn section_label(text: &'static str, pal: &Palette) -> impl IntoElement {
    div()
        .px(px(12.0))
        .pt(px(14.0))
        .pb(px(4.0))
        .text_size(px(11.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(pal.text_tertiary)
        .child(text)
}

/// 空状态：居中图标 + 文案。
pub fn empty_state(icon: IconName, text: &'static str, pal: &Palette) -> impl IntoElement {
    div()
        .w_full()
        .py(px(72.0))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.0))
        .child(
            svg()
                .path(icon.path())
                .size(px(40.0))
                .text_color(pal.text_quaternary),
        )
        .child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_tertiary)
                .child(text),
        )
}

/// 提示条：一次操作的反馈（成功 / 失败 / 为什么这一项在当前视图不可用）。
///
/// `hint` 原本只在任务列表视图渲染，导致在别的视图里操作时反馈完全不可见，
/// 所以四个视图都要挂上它。
pub fn hint_bar(app: &TodoApp, pal: &Palette) -> Option<impl IntoElement> {
    app.hint.clone().map(|text| {
        div()
            .h(px(30.0))
            .flex_none()
            .px(px(20.0))
            .flex()
            .items_center()
            .bg(pal.brand_soft)
            .border_b_1()
            .border_color(pal.separator)
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(pal.brand)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(text),
            )
    })
}

/// 图标按钮：透明底，悬停时加浅底。
pub fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(28.0))
        .rounded(px(6.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _, window, cx| {
            on_click(this, window, cx);
        }))
        .child(
            svg()
                .path(icon.path())
                .size(px(16.0))
                .text_color(pal.text_secondary),
        )
}

/// 色板选择器：一排可点选的颜色圆点。选中项带白色描边。
pub fn color_picker(
    id_prefix: &'static str,
    colors: &[u32],
    current: u32,
    cx: &mut Context<TodoApp>,
    on_pick: impl Fn(&mut TodoApp, u32, &mut Context<TodoApp>) + 'static + Copy,
) -> impl IntoElement {
    let mut row = div().flex().items_center().gap(px(6.0));
    for (i, c) in colors.iter().copied().enumerate() {
        let active = c == current;
        let ring: Hsla = if active {
            rgba(0xFFFFFFFF).into()
        } else {
            rgba(0x00000000).into()
        };
        row = row.child(
            div()
                .id((id_prefix, i))
                .size(px(18.0))
                .rounded_full()
                .bg(rgb(c))
                .cursor_pointer()
                .border_2()
                .border_color(ring)
                .hover(|s| s.opacity(0.85))
                .on_click(cx.listener(move |this, _, _, cx| {
                    on_pick(this, c, cx);
                })),
        );
    }
    row
}

/// 进度条：用于详情面板与统计视图。
pub fn progress_bar(progress: u8, color: Hsla, track: Hsla, width: f32) -> impl IntoElement {
    let ratio = (progress.min(100) as f32) / 100.0;
    div()
        .w(px(width))
        .h(px(4.0))
        .rounded(px(2.0))
        .bg(track)
        .flex_none()
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(px((width * ratio).max(0.0)))
                .rounded(px(2.0))
                .bg(color),
        )
}
