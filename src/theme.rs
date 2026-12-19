//! 颜色与形状尺度常量。
//!
//! 这个模块**刻意不依赖 gpui**：只有 `u32` 与 `f32`。原因是 `testkit/` 用
//! `#[path]` 把无 UI 模块单独编成一个 crate 跑测试（见 testkit/src/lib.rs），
//! 数据层要能引用这些常量做默认值，又不能反向依赖 `view::palette`（那里有 Hsla）。
//! 下沉到这一层之后，「默认色 = 调色板色」才是同一个常量，而不是两份手写副本
//! ——上一轮就吃过副本漂移的亏（IMPLEMENTATION-NOTES §4.37）。
//!
//! `view::palette` 负责把这些常量组装成 `Palette`（带 Hsla 转换与明暗两套）。

/// 品牌蓝。方案 C（轻盈暖色）用的偏亮蓝，在白底和暖灰底上都站得住。
pub const BRAND: u32 = 0x1E7BFF;
/// 品牌蓝悬停态。
pub const BRAND_HOVER: u32 = 0x0F6AE8;

/// 优先级旗子配色。低优先刻意不与品牌蓝同色——同一屏里「蓝色小条」和
/// 「蓝色按钮」撞色会让人误读成可点。
pub const FLAG_HIGH: u32 = 0xE4573D;
pub const FLAG_MEDIUM: u32 = 0xE0942F;
pub const FLAG_LOW: u32 = 0x2E86DE;
pub const FLAG_NONE: u32 = 0xC4BDB4;

/// 逾期红。偏暖，与暖色底不打架。
pub const DANGER: u32 = 0xE4573D;
/// 进行中绿。
pub const SUCCESS: u32 = 0x1FA97A;

/// 清单可选主题色。最后一项是中性灰，同时用作标签的默认色。
///
/// 注意：已存在的清单把颜色**写死在 todos.json 里**，改这张表只影响新建时的
/// 默认候选，不会把用户已有的清单换色。
pub const LIST_COLORS: [u32; 8] = [
    0x1E7BFF, // 蓝
    0x1FA97A, // 绿
    0xE0942F, // 橙
    0xE4573D, // 红
    0x8B5CF6, // 紫
    0x0EA5E9, // 青
    0xC9A227, // 金
    0x948B82, // 灰
];

/// 标签可选主题色。
pub const TAG_COLORS: [u32; 6] = [0x1E7BFF, 0x1FA97A, 0xE0942F, 0xE4573D, 0x8B5CF6, 0x0EA5E9];

// ── 形状与密度 ────────────────────────────────────────────
//
// 全仓库原先散落着 72 处 `rounded(px(..))`、13 种取值。同一个「卡片圆角」在
// 不同文件里写成 6 / 8 / 10，改一次要扫 11 个文件且必然漏——这就是 §4.20
// 说的「两处能改同一个状态，就一定会漂」。下面按**意图**而不是按**数值**命名，
// 按数值命名（R_8 / R_10）等于把魔法数换个写法，照样会漂。
// 新代码请引用常量，不要再写裸数字。

/// 面板、卡片、主行动按钮
pub const R_CARD: f32 = 14.0;
/// 输入框、次级按钮、图标按钮
pub const R_CTRL: f32 = 10.0;
/// 列表行、侧边栏导航行
pub const R_ROW: f32 = 10.0;
/// 标签、芯片、小徽标
pub const R_CHIP: f32 = 8.0;
/// 细条：优先级旗子、进度条。这类不该用大圆角，2 是上限。
pub const R_HAIRLINE: f32 = 2.0;

/// 任务行高度。40 → 44 是方案 C「留白」的主要来源；
/// 只有任务列表用它，甘特图与日历有自己的行高计算，不跟着变。
pub const ROW_H: f32 = 44.0;
/// 面板内边距
pub const PAD_PANEL: f32 = 16.0;
/// 行内左右内边距
pub const PAD_ROW: f32 = 12.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brand_is_the_first_list_color() {
        // 新建清单的默认色就是品牌色。两者一旦不同值，
        // 「默认清单」看起来就不像本产品的颜色。
        assert_eq!(LIST_COLORS[0], BRAND);
        assert_eq!(TAG_COLORS[0], BRAND);
    }

    #[test]
    fn neutral_grey_is_the_last_list_color() {
        // 标签默认色取最后一项（中性灰）。数据层的 default_tag_color 依赖这个约定。
        assert_eq!(*LIST_COLORS.last().unwrap(), 0x94_8B82);
    }

    #[test]
    fn radius_scale_is_monotonic() {
        // 尺度必须单调，否则「R_CARD 比 R_ROW 小」这种倒挂会在某个视图里露馅。
        assert!(R_HAIRLINE < R_CHIP);
        assert!(R_CHIP < R_ROW);
        assert!(R_ROW <= R_CTRL);
        assert!(R_CTRL < R_CARD);
    }

    #[test]
    fn status_colors_are_distinct() {
        // 红橙是优先级里最容易撞的一对，撞了就没法靠颜色区分「高」和「中」。
        assert_ne!(FLAG_HIGH, FLAG_MEDIUM);
        assert_ne!(FLAG_LOW, BRAND, "低优先不该与品牌蓝同色");
    }
}
