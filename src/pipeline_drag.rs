//! 流水线看板跨列拖拽（P1）的预览层。
//!
//! 思路照搬 [`crate::drag_overlay`]：主视图 `TodoApp` 走 `Entity::cached`，鼠标移动期间
//! 只有本 overlay 重建，`TodoApp` 的整棵元素树复用旧 paint/layout，成本与列数 / 需求数无关。
//! 松手时提交一次真实阶段变更 → 主视图才失效重绘。
//!
//! 命中方式：gpui-pre 0.3.9 既无 `bounds_for_id` 也无 `element_from_point`，甘特是靠自算
//! px 数学绕过去的（时间轴列宽完全由 `px_per_day` 决定）。看板列是声明式 flex + 横向滚动，
//! 自算布局数学不可靠——所以让**每一列在 prepaint 阶段把自身的真实绘制矩形回填到共享表**
//! （`Bounds<Pixels>` 天然是窗口客户区坐标，已反映滚动偏移），拖拽松手时查表命中即可。
//! 查表命中用到的纯几何（`ColRect` / `hit_col`）在 [`crate::pipeline_hit`]，与 GPUI 解耦可单测。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::*;

use crate::pipeline_hit::{hit_col, hover_same_stage, ColRect, DRAG_THRESHOLD};
use crate::TodoApp;

/// 一次拖拽的实时预览状态（窗口客户区坐标）。
#[derive(Clone, Copy, Debug)]
pub struct PipelinePreview {
    pub req_id: u64,
    /// 拖影左上角（跟随指针）
    pub gx: f32,
    pub gy: f32,
    pub gw: f32,
    pub gh: f32,
    /// 主色（源列阶段色），拖影 + 高亮描边都用它
    pub accent: Hsla,
    /// 当前悬停列，`None` = 指针不在任何列上（拖出看板 / 工具条 / 详情区）
    pub hover: Option<ColRect>,
    /// 按下后指针是否已越过起拖阈值。未越过 = 视为点击，不显拖影也不淡出原卡。
    pub moved: bool,
    /// 按下时的窗口客户区坐标（算位移用）
    pub start_x: f32,
    pub start_y: f32,
}

/// 看板跨列拖拽 overlay。无拖拽时渲染空、不拦截命中。
pub struct PipelineDragOverlay {
    app: Entity<TodoApp>,
    preview: Rc<RefCell<Option<PipelinePreview>>>,
    cols: Rc<RefCell<HashMap<Option<u64>, ColRect>>>,
}

impl PipelineDragOverlay {
    pub fn new(
        app: Entity<TodoApp>,
        preview: Rc<RefCell<Option<PipelinePreview>>>,
        cols: Rc<RefCell<HashMap<Option<u64>, ColRect>>>,
    ) -> Self {
        Self {
            app,
            preview,
            cols,
        }
    }
}

impl Render for PipelineDragOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(p) = *self.preview.borrow() else {
            return Empty.into_any_element();
        };

        let entity = cx.entity();
        let app = self.app.clone();
        let preview = self.preview.clone();
        let cols = self.cols.clone();

        canvas(
            move |_, _, _| (),
            move |_bounds, _state, window, _cx| {
                // 移动：更新拖影位置 + 悬停列，只重建 overlay，TodoApp 缓存子树不动。
                let mv_app = app.clone();
                let mv_prev = preview.clone();
                let mv_cols = cols.clone();
                let mv_entity = entity.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, _phase, _w, cx| {
                    if ev.pressed_button.is_none() {
                        return;
                    }
                    let Some(mut p) = *mv_prev.borrow() else {
                        return;
                    };
                    let px = f32::from(ev.position.x);
                    let py = f32::from(ev.position.y);
                    let was_moved = p.moved;
                    // 未越过阈值：还当是一次点击，不画拖影、不淡出原卡。
                    if !was_moved && (px - p.start_x).hypot(py - p.start_y) < DRAG_THRESHOLD {
                        return;
                    }
                    p.moved = true;
                    let nx = px - p.gw * 0.5;
                    let ny = py - p.gh * 0.5;
                    let hit = hit_col(&mv_cols.borrow(), px, py);
                    let still = (nx - p.gx).abs() < 0.5
                        && (ny - p.gy).abs() < 0.5
                        && hover_same_stage(p.hover, hit);
                    p.gx = nx;
                    p.gy = ny;
                    p.hover = hit;
                    *mv_prev.borrow_mut() = Some(p);
                    // 同步到 TodoApp 状态，松手时按这份提交（overlay 松手时会先清 preview）。
                    mv_app.update(cx, |this, _| {
                        if let Some(d) = this.pipeline_drag.as_mut() {
                            d.hover = hit.map(|c| c.stage);
                        }
                    });
                    // 首次激活：让主视图失效一次，源卡淡出成占位。
                    if !was_moved {
                        mv_app.update(cx, |_, cx| cx.notify());
                    }
                    if was_moved && still {
                        return;
                    }
                    mv_entity.update(cx, |_, cx| cx.notify());
                });

                // 松手：清预览、提交真实阶段变更、最后通知主视图重建一次。
                let up_app = app.clone();
                let up_prev = preview.clone();
                let up_entity = entity.clone();
                window.on_mouse_event(move |_ev: &MouseUpEvent, _phase, _w, cx| {
                    up_prev.borrow_mut().take();
                    up_app.update(cx, |this, cx| this.commit_pipeline_drag(cx));
                    up_entity.update(cx, |_, cx| cx.notify());
                });

                if !p.moved {
                    // 还没越过起拖阈值：overlay 什么都不画（等同透明），点击照常走到卡片。
                    return;
                }
                // 先画悬停列高亮（半透明主色底 + 描边），再画拖影。
                if let Some(c) = p.hover {
                    let r = 11.0_f32.min(c.w * 0.5).min(c.h * 0.5);
                    paint_rounded_rect(window, c.x, c.y, c.w, c.h, r, Hsla { a: 0.14, ..p.accent });
                    paint_rounded_outline(window, c.x, c.y, c.w, c.h, r, p.accent);
                }
                let r = 11.0_f32.min(p.gh * 0.5).min(p.gw * 0.5);
                // 轻投影，让拖影从底层列里浮出来。
                paint_rounded_rect(window, p.gx + 2.0, p.gy + 2.0, p.gw, p.gh, r, rgba(0x00000026).into());
                // 拖影本体：主色 92% 不透明。
                paint_rounded_rect(window, p.gx, p.gy, p.gw, p.gh, r, Hsla { a: 0.92, ..p.accent });
                paint_rounded_outline(window, p.gx, p.gy, p.gw, p.gh, r, p.accent);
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
