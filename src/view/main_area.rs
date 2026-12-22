//! 主内容区：按当前视图模式渲染任务列表、日历、甘特图或统计面板。

use gpui_kit::*;

use super::palette::Palette;
use crate::{TodoApp, ViewMode};

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let body = match app.view_mode {
        ViewMode::Tasks => super::task_list::render(app, pal, cx).into_any_element(),
        ViewMode::Calendar => super::calendar_view::render(app, pal, cx).into_any_element(),
        ViewMode::Gantt => super::gantt_view::render(app, pal, cx).into_any_element(),
        ViewMode::Pipeline => super::pipeline_view::render(app, pal, cx).into_any_element(),
        ViewMode::Stats => super::stats_view::render(app, pal, cx).into_any_element(),
        ViewMode::People => super::people_view::render(app, pal, cx).into_any_element(),
    };

    div()
        .flex_1()
        .min_w(px(0.0))
        .h_full()
        .flex()
        .flex_col()
        .bg(pal.panel_bg)
        .child(body)
}
