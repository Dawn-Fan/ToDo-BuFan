//! 界面配色组装。
//!
//! 不依赖 Apple HIG 主题的动态颜色，而是显式定义一套浅/深色调色板：
//! 组件库硬编码了 macOS 专有的 `.AppleSystemUIFont`，在 Windows 上会回退，
//! 因此这里统一用微软雅黑并自绘控件。
//!
//! 颜色与尺度的**常量**住在 `crate::theme` —— 那个模块不依赖 gpui，
//! 所以数据层（以及只编译无 UI 模块的 testkit）也能引用同一个常量，
//! 而不是抄一份副本。这里只负责组装成 `Palette`，并把常量原样转发出去，
//! 让 `use super::palette::BRAND` 这类既有写法继续可用。

use gpui_kit::{Hsla, rgb, rgba};

// 只转发**当前有使用方**的常量。`PAD_PANEL` / `PAD_ROW` 定义在 theme 里但还没人用，
// 先不转发——转发了会触发 unused import 警告，而零警告是本仓库的硬要求（NFR-03）。
// 做间距统一那一轮时再一起加回来。
pub use crate::theme::{
    BRAND, BRAND_HOVER, DANGER, FLAG_HIGH, FLAG_LOW, FLAG_MEDIUM, FLAG_NONE, LIST_COLORS, R_CARD,
    R_CHIP, R_CTRL, R_HAIRLINE, R_ROW, ROW_H, SUCCESS, TAG_COLORS,
};

/// 界面字体：Windows 上使用微软雅黑。
pub const UI_FONT: &str = "Microsoft YaHei UI";

/// 浅色 / 深色调色板。
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// 窗口底色
    pub window_bg: Hsla,
    /// 图标栏底色（最左窄栏）
    pub rail_bg: Hsla,
    /// 侧边栏底色
    pub sidebar_bg: Hsla,
    /// 主内容区底色
    pub panel_bg: Hsla,
    /// 详情面板底色
    pub detail_bg: Hsla,
    /// 主要文字
    pub text: Hsla,
    /// 次要文字
    pub text_secondary: Hsla,
    /// 三级文字（计数、占位符）
    pub text_tertiary: Hsla,
    /// 四级文字（禁用、占位图标）
    pub text_quaternary: Hsla,
    /// 分隔线
    pub separator: Hsla,
    /// 细边框
    pub border: Hsla,
    /// 行悬停背景
    pub hover: Hsla,
    /// 行选中背景
    pub selected: Hsla,
    /// 胶囊背景
    pub chip_bg: Hsla,
    /// 输入框背景
    pub input_bg: Hsla,
    /// 品牌色
    pub brand: Hsla,
    /// 品牌色浅底
    pub brand_soft: Hsla,
    /// 危险色
    pub danger: Hsla,
    /// 危险色浅底
    pub danger_soft: Hsla,
    /// 成功色
    pub success: Hsla,
    /// 甘特图网格线
    pub grid: Hsla,
    /// 甘特图周末底色
    pub weekend: Hsla,
}

impl Palette {
    /// 方案 C「轻盈暖色」浅色板。
    ///
    /// 设计意图：底色带一点暖（不是纯灰白），面板保持纯白，靠**色差**而不是投影
    /// 拉开层次——GPUI 没有 CSS 的 box-shadow，投影只能这样近似。
    /// 分隔线也走暖调，避免冷灰线压在暖底上显得脏。
    pub fn light() -> Self {
        Self {
            window_bg: rgba(0xFAF6F1FF).into(),
            rail_bg: rgba(0xF5EFE7FF).into(),
            sidebar_bg: rgba(0xFDFBF8FF).into(),
            panel_bg: rgba(0xFFFFFFFF).into(),
            detail_bg: rgba(0xFDFBF8FF).into(),
            text: rgba(0x2B2724FF).into(),
            text_secondary: rgba(0x5C554EFF).into(),
            text_tertiary: rgba(0x948B82FF).into(),
            // 四级色只用于禁用态与装饰图标，不承载正文。原来的 0xBCB4AC 在白底上
            // 对比度只有 2.05，占位符几乎看不见；提到 2.58 是「明显更弱但仍可辨」的下限。
            text_quaternary: rgba(0xA8A099FF).into(),
            separator: rgba(0xF0E9E1FF).into(),
            border: rgba(0xEFE7DEFF).into(),
            // 悬停用暖褐的低透明度，压白底和压暖底都能看见，不像纯黑 5% 那样发灰
            hover: rgba(0x8A6D4A14).into(),
            selected: rgba(BRAND * 0x100 + 0x1A).into(),
            chip_bg: rgba(0xF7F2ECFF).into(),
            input_bg: rgba(0xF9F5F0FF).into(),
            brand: rgb(BRAND).into(),
            brand_soft: rgba(BRAND * 0x100 + 0x1F).into(),
            danger: rgb(DANGER).into(),
            danger_soft: rgba(DANGER * 0x100 + 0x1A).into(),
            success: rgb(SUCCESS).into(),
            grid: rgba(0xF2ECE4FF).into(),
            weekend: rgba(0xF7F2ECFF).into(),
        }
    }

    /// 深色同样转暖。只换浅色不换深色会让两套主题像两个产品。
    pub fn dark() -> Self {
        Self {
            window_bg: rgba(0x1E1B19FF).into(),
            rail_bg: rgba(0x181614FF).into(),
            sidebar_bg: rgba(0x221F1DFF).into(),
            panel_bg: rgba(0x262322FF).into(),
            detail_bg: rgba(0x221F1DFF).into(),
            text: rgba(0xF0EBE5FF).into(),
            text_secondary: rgba(0xB5ACA3FF).into(),
            text_tertiary: rgba(0x8A817AFF).into(),
            text_quaternary: rgba(0x5A544EFF).into(),
            separator: rgba(0x35302CFF).into(),
            border: rgba(0x35302CFF).into(),
            hover: rgba(0xFFFFFF12).into(),
            selected: rgba(BRAND * 0x100 + 0x33).into(),
            chip_bg: rgba(0x322D29FF).into(),
            input_bg: rgba(0x2D2926FF).into(),
            brand: rgb(BRAND).into(),
            brand_soft: rgba(BRAND * 0x100 + 0x33).into(),
            danger: rgb(DANGER).into(),
            danger_soft: rgba(DANGER * 0x100 + 0x2E).into(),
            success: rgb(SUCCESS).into(),
            grid: rgba(0x322D29FF).into(),
            weekend: rgba(0x2A2724FF).into(),
        }
    }
}
