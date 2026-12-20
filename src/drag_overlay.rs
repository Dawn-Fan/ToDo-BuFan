//! 甘特图拖拽预览层。
//!
//! GPUI 0.3.9 的 `canvas` paint 闭包是 `FnOnce`，`window.refresh()` 只会重放
//! 旧 scene，不会重跑 canvas；而 `request_animation_frame()` 会 notify 当前视图。
//! 因此要把「拖动中高频变化的东西」放到缓存主视图之外的独立 entity：
//! 主界面 `TodoApp` 用 `Entity::cached` 复用，只有这个 overlay 在鼠标移动时重建。
//! 它只画一根半透明进度条，成本与任务总数无关。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::*;

use crate::gantt::{DragMode, Zoom, drag_delta_secs, drag_preview_x, min_bar_w};
use crate::TodoApp;

/// 一次拖拽的静态几何 + 实时位移。坐标都是窗口客户区坐标。
#[derive(Clone, Copy, Debug)]
pub struct GanttPreview {
    pub todo_id: u64,
    pub mode: DragMode,
    pub grab_x: f32,
    pub delta_secs: i64,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub progress: u8,
    pub color: Hsla,
    pub zoom: Zoom,
    pub px_per_day: f32,
}

/// 拖拽预览 overlay。无拖拽时渲染空，不拦截命中。
pub struct GanttDragOverlay {
    app: Entity<TodoApp>,
    preview: Rc<RefCell<Option<GanttPreview>>>,
}

impl GanttDragOverlay {
    pub fn new(app: Entity<TodoApp>, preview: Rc<RefCell<Option<GanttPreview>>>) -> Self {
        Self { app, preview }
    }
}

impl Render for GanttDragOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = *self.preview.borrow() else {
            return Empty.into_any_element();
        };

        let entity = cx.entity();
        let app = self.app.clone();
        let preview = self.preview.clone();

        canvas(
            move |_, _, _| (),
            move |_bounds, _, window, _cx| {
                // 鼠标移动：只更新共享预览和 TodoApp 里的拖拽状态，不 notify 主视图。
                let move_app = app.clone();
                let move_preview = preview.clone();
                let move_entity = entity.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, _phase, _w, cx| {
                    if ev.pressed_button.is_none() {
                        return;
                    }
                    let Some(mut p) = *move_preview.borrow() else {
                        return;
                    };
                    let secs = drag_delta_secs(f32::from(ev.position.x) - p.grab_x, p.zoom, p.px_per_day);
                    if secs == p.delta_secs {
                        return;
                    }
                    p.delta_secs = secs;
                    *move_preview.borrow_mut() = Some(p);
                    move_app.update(cx, |this, _| {
                        if let Some(drag) = this.gantt_drag.as_mut() {
                            drag.delta_secs = secs;
                        }
                    });
                    // 只有 overlay 重建：主 TodoApp 的缓存子树不动。
                    move_entity.update(cx, |_, cx| cx.notify());
                });

                // 松手：清预览、提交真实时间、最后通知主视图重建一次。
                let up_app = app.clone();
                let up_preview = preview.clone();
                let up_entity = entity.clone();
                window.on_mouse_event(move |_ev: &MouseUpEvent, _phase, _w, cx| {
                    up_preview.borrow_mut().take();
                    up_app.update(cx, |this, cx| this.commit_gantt_drag(cx));
                    up_entity.update(cx, |_, cx| cx.notify());
                });

                let dx = drag_preview_x(p.delta_secs, p.zoom, p.px_per_day);
                let min_w = min_bar_w(p.zoom, p.px_per_day);
                let (x, w) = match p.mode {
                    DragMode::Move => (p.x + dx, p.width),
                    DragMode::ResizeEnd => (p.x, (p.width + dx).max(min_w)),
                    DragMode::ResizeStart => {
                        let nw = (p.width - dx).max(min_w);
                        (p.x + p.width - nw, nw)
                    }
                };
                let y = p.y;
                let h = p.height;
                let r = 6.0_f32.min(h * 0.5).min(w * 0.5);

                // 轻投影，让预览从底层网格/连线里浮出来。
                paint_rounded_rect(window, x + 2.0, y + 2.0, w, h, r, rgba(0x00000026).into());
                // 轨道 + 实心进度 + 描边。
                paint_rounded_rect(window, x, y, w, h, r, Hsla { a: 0.22, ..p.color });
                let fill_w = (w * (p.progress.min(100) as f32 / 100.0)).max(0.0);
                if fill_w > 0.5 {
                    paint_rounded_rect(window, x, y, fill_w, h, r, p.color);
                }
                paint_rounded_outline(window, x, y, w, h, r, p.color);
            },
        )
        .absolute()
        .inset_0()
        .w_full()
        .h_full()
        .into_any_element()
    }
}

fn paint_rounded_rect(window: &mut Window, x: f32, y: f32, w: f32, h: f32, r: f32, color: Hsla) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let bounds = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    window.paint_quad(fill(bounds, color).corner_radii(r));
}

fn paint_rounded_outline(window: &mut Window, x: f32, y: f32, w: f32, h: f32, r: f32, color: Hsla) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let bounds = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
    window.paint_quad(outline(bounds, color, BorderStyle::default()).corner_radii(r));
}
