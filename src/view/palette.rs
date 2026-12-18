//! 界面配色与字体常量。
//!
//! 不依赖 Apple HIG 主题的动态颜色，而是显式定义一套浅/深色调色板：
//! 组件库硬编码了 macOS 专有的 `.AppleSystemUIFont`，在 Windows 上会回退，
//! 因此这里统一用微软雅黑并自绘控件。

use gpui_kit::{Hsla, rgb, rgba};

/// 界面字体：Windows 上使用微软雅黑。
pub const UI_FONT: &str = "Microsoft YaHei UI";

/// 品牌蓝（对齐滴答清单主色）。
pub const BRAND: u32 = 0x4A7BF7;
/// 品牌蓝悬停态。
pub const BRAND_HOVER: u32 = 0x3D6BE8;

/// 优先级旗子配色。
pub const FLAG_HIGH: u32 = 0xF54A45;
pub const FLAG_MEDIUM: u32 = 0xFF9A2E;
pub const FLAG_LOW: u32 = 0x4A7BF7;
pub const FLAG_NONE: u32 = 0xB4B8C0;

/// 逾期红。
pub const DANGER: u32 = 0xF54A45;
/// 进行中绿。
pub const SUCCESS: u32 = 0x2FBF71;

/// 清单可选主题色。
pub const LIST_COLORS: [u32; 8] = [
    0x4A7BF7, // 蓝
    0x2FBF71, // 绿
    0xFF9A2E, // 橙
    0xF54A45, // 红
    0x9B59F6, // 紫
    0x14B8C4, // 青
    0xF5C542, // 黄
    0x8A8F99, // 灰
];

/// 标签可选主题色。
pub const TAG_COLORS: [u32; 6] = [0x4A7BF7, 0x2FBF71, 0xFF9A2E, 0xF54A45, 0x9B59F6, 0x14B8C4];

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
    pub fn light() -> Self {
        Self {
            window_bg: rgba(0xF7F8FAFF).into(),
            rail_bg: rgba(0xEFF1F5FF).into(),
            sidebar_bg: rgba(0xF7F8FAFF).into(),
            panel_bg: rgba(0xFFFFFFFF).into(),
            detail_bg: rgba(0xFFFFFFFF).into(),
            text: rgba(0x1F2329FF).into(),
            text_secondary: rgba(0x4E5969FF).into(),
            text_tertiary: rgba(0x86909CFF).into(),
            text_quaternary: rgba(0xC9CDD4FF).into(),
            separator: rgba(0xE5E6EBFF).into(),
            border: rgba(0xE5E6EBFF).into(),
            hover: rgba(0x0000000D).into(),
            selected: rgba(BRAND * 0x100 + 0x1A).into(),
            chip_bg: rgba(0xF2F3F5FF).into(),
            input_bg: rgba(0xF2F3F5FF).into(),
            brand: rgb(BRAND).into(),
            brand_soft: rgba(BRAND * 0x100 + 0x1F).into(),
            danger: rgb(DANGER).into(),
            danger_soft: rgba(DANGER * 0x100 + 0x1A).into(),
            success: rgb(SUCCESS).into(),
            grid: rgba(0xEBEDF0FF).into(),
            weekend: rgba(0xF7F8FAFF).into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            window_bg: rgba(0x17181AFF).into(),
            rail_bg: rgba(0x121314FF).into(),
            sidebar_bg: rgba(0x1B1C1FFF).into(),
            panel_bg: rgba(0x1E1F22FF).into(),
            detail_bg: rgba(0x1E1F22FF).into(),
            text: rgba(0xE8E9EBFF).into(),
            text_secondary: rgba(0xA9AEB8FF).into(),
            text_tertiary: rgba(0x7A808CFF).into(),
            text_quaternary: rgba(0x4A4F59FF).into(),
            separator: rgba(0x2C2E33FF).into(),
            border: rgba(0x2C2E33FF).into(),
            hover: rgba(0xFFFFFF12).into(),
            selected: rgba(BRAND * 0x100 + 0x33).into(),
            chip_bg: rgba(0x2A2C31FF).into(),
            input_bg: rgba(0x2A2C31FF).into(),
            brand: rgb(BRAND).into(),
            brand_soft: rgba(BRAND * 0x100 + 0x33).into(),
            danger: rgb(DANGER).into(),
            danger_soft: rgba(DANGER * 0x100 + 0x2E).into(),
            success: rgb(SUCCESS).into(),
            grid: rgba(0x2A2C31FF).into(),
            weekend: rgba(0x1A1B1EFF).into(),
        }
    }
}
