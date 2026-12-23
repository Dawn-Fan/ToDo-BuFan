//! 看板跨列拖拽的纯命中几何（不依赖 GPUI，便于单测）。
//!
//! 拆成独立模块的**唯一原因**：这些纯函数与单元测试如果放在 `pipeline_drag.rs`
//! 里，会和该文件的 `use gpui_kit::*;` 大 prelude 叠进 `#[test]` 展开，实测把 rustc
//! 宏递归直接顶爆（recursion limit / STATUS_STACK_OVERFLOW）。逻辑本身零依赖，
//! 挪到一个只 `use std` 的模块后测试展开回归平凡。
//!
//! 坐标约定与 `pipeline_drag` 一致：窗口客户区坐标，像素。`stage: Option<u64>` 是列的稳定键，
//! `None` = 最左「未归类」列。

use std::collections::HashMap;

/// 一列的真实绘制矩形（窗口客户区坐标，像素）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColRect {
    pub stage: Option<u64>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// 起拖阈值（像素）。指针位移小于此值算点击，不算拖拽。
pub const DRAG_THRESHOLD: f32 = 4.0;

/// 命中：点落在哪个列矩形里。列按 `stage` 建键、互不重叠，取第一个命中即可。
pub fn hit_col(map: &HashMap<Option<u64>, ColRect>, px: f32, py: f32) -> Option<ColRect> {
    map.values()
        .copied()
        .find(|c| px >= c.x && px < c.x + c.w && py >= c.y && py < c.y + c.h)
}

/// 判断两次悬停是否指向同一列（只比 stage，不比 y/h，避免小幅抖动反复重绘）。
pub fn hover_same_stage(a: Option<ColRect>, b: Option<ColRect>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.stage == y.stage,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(stage: Option<u64>, x: f32, w: f32) -> ColRect {
        ColRect { stage, x, y: 0.0, w, h: 600.0 }
    }

    #[test]
    fn hit_col_picks_the_column_under_the_pointer() {
        let mut m = HashMap::new();
        m.insert(None, col(None, 0.0, 220.0));
        m.insert(Some(1), col(Some(1), 220.0, 220.0));
        m.insert(Some(2), col(Some(2), 440.0, 220.0));
        assert_eq!(hit_col(&m, 10.0, 300.0).unwrap().stage, None);
        assert_eq!(hit_col(&m, 220.0, 300.0).unwrap().stage, Some(1));
        assert_eq!(hit_col(&m, 439.0, 300.0).unwrap().stage, Some(1), "右边界开区间");
        assert_eq!(hit_col(&m, 500.0, 300.0).unwrap().stage, Some(2));
    }

    #[test]
    fn hit_col_returns_none_outside_every_column() {
        let mut m = HashMap::new();
        m.insert(Some(1), col(Some(1), 0.0, 100.0));
        assert!(hit_col(&m, 100.0, 50.0).is_none());
        assert!(hit_col(&m, -1.0, 50.0).is_none());
        assert!(hit_col(&m, 50.0, 700.0).is_none(), "低于列底部");
        assert!(hit_col(&m, 50.0, -1.0).is_none(), "高于列顶部");
    }

    #[test]
    fn hit_col_distinguishes_unclassified_from_none_hover() {
        // 「未归类」列键是 None，但命中它要返回 Some(ColRect)，不能和「没命中任何列」混淆
        let mut m = HashMap::new();
        m.insert(None, col(None, 0.0, 100.0));
        let hit = hit_col(&m, 50.0, 300.0);
        assert!(hit.is_some());
        assert_eq!(hit.unwrap().stage, None);
    }

    #[test]
    fn hover_same_stage_compares_only_stage() {
        let a = ColRect { stage: Some(1), x: 10.0, y: 20.0, w: 100.0, h: 400.0 };
        let b = ColRect { stage: Some(1), x: 12.0, y: 22.0, w: 100.0, h: 402.0 };
        let c = ColRect { stage: Some(2), x: 10.0, y: 20.0, w: 100.0, h: 400.0 };
        assert!(hover_same_stage(Some(a), Some(b)), "同一列小幅抖动不应判为变了");
        assert!(!hover_same_stage(Some(a), Some(c)));
        assert!(!hover_same_stage(Some(a), None));
        assert!(hover_same_stage(None, None));
    }
}
