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

use gpui_kit::{base::box_shadow, rgba, rgb, BoxShadow, Hsla};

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
    /// 当前是否深色（供阴影/渐变等按明暗取参数用）。
    pub is_dark: bool,
    /// 流畅模式：true 时面板不透明、无阴影（省每帧合成/模糊成本）。
    pub smooth: bool,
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
    /// 窗口渐变底色（AURA 粉彩）——上 / 下两个停靠色，供根容器 `linear_gradient` 用。
    pub grad_top: Hsla,
    pub grad_bottom: Hsla,
}

impl Palette {
    /// AURA 风格浅色板：粉彩渐变底 + 半透明玻璃面板（GPUI 无背景模糊，靠"半透明叠在渐变上"近似通透感）。
    /// 正文/主面板保持高对比（近不透明），只在 rail / 侧栏 / 详情这类"外壳"用较低不透明度透出渐变。
    pub fn light() -> Self {
        Self {
            is_dark: false,
            smooth: false,
            // 外壳半透明白，让根背景的粉彩渐变透出来 → 玻璃感
            rail_bg: rgba(0xFFFFFF9E).into(),
            sidebar_bg: rgba(0xFFFFFF8C).into(),
            // 主内容区近不透明，保证密集列表可读
            // 主内容区也半透明，让根背景的渐变透出来（之前纯白盖死，渐变看不见）
            panel_bg: rgba(0xFFFFFFF0).into(),
            detail_bg: rgba(0xFFFFFFE6).into(),
            text: rgba(0x2A2C3EFF).into(),
            text_secondary: rgba(0x565A78FF).into(),
            text_tertiary: rgba(0x8A8FA8FF).into(),
            text_quaternary: rgba(0xA9AEC4FF).into(),
            separator: rgba(0xE7E3F2FF).into(),
            border: rgba(0xE4E0F0FF).into(),
            // 悬停/选中偏冷蓝紫，贴合渐变
            hover: rgba(0x6B78FF14).into(),
            selected: rgba(0x6B78FF2E).into(),
            chip_bg: rgba(0xEDEFFAFF).into(),
            input_bg: rgba(0xF4F5FDFF).into(),
            brand: rgb(BRAND).into(),
            brand_soft: rgba(0x6B78FF26).into(),
            danger: rgb(DANGER).into(),
            danger_soft: rgba(DANGER * 0x100 + 0x1A).into(),
            success: rgb(SUCCESS).into(),
            grid: rgba(0xEDE9F5FF).into(),
            weekend: rgba(0xF1EDF8FF).into(),
            // 淡蓝紫 → 淡桃（明显可辨，之前太接近白）
            grad_top: rgba(0xD8E1FEFF).into(),
            grad_bottom: rgba(0xFBE0D2FF).into(),
        }
    }

    /// 深色同样转 AURA：靛 → 紫渐变底，外壳半透明，正文高对比。
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            smooth: false,
            rail_bg: rgba(0x262A4880).into(),
            sidebar_bg: rgba(0x24274473).into(),
            panel_bg: rgba(0x22243CCC).into(),
            detail_bg: rgba(0x242744CC).into(),
            text: rgba(0xECEEF8FF).into(),
            text_secondary: rgba(0xB8BCD6FF).into(),
            text_tertiary: rgba(0x8C90AEFF).into(),
            text_quaternary: rgba(0x5C6080FF).into(),
            separator: rgba(0x343856FF).into(),
            border: rgba(0x343856FF).into(),
            hover: rgba(0x8A96FF1F).into(),
            selected: rgba(0x8A96FF3D).into(),
            chip_bg: rgba(0x2E3252FF).into(),
            input_bg: rgba(0x2A2D4AFF).into(),
            brand: rgb(BRAND).into(),
            brand_soft: rgba(0x8A96FF3D).into(),
            danger: rgb(DANGER).into(),
            danger_soft: rgba(DANGER * 0x100 + 0x2E).into(),
            success: rgb(SUCCESS).into(),
            grid: rgba(0x2E3252FF).into(),
            weekend: rgba(0x282B46FF).into(),
            // 深靛 → 暗梅（更明显）
            grad_top: rgba(0x1A1E3EFF).into(),
            grad_bottom: rgba(0x331E38FF).into(),
        }
    }

    /// 应用「流畅模式」：把外壳/面板改回不透明（去掉每帧半透明合成），
    /// 阴影由 `card_shadow` / `panel_shadow` 读到 `smooth` 后自动返回空。渐变保留（便宜）。
    pub fn smooth(mut self, on: bool) -> Self {
        if on {
            self.smooth = true;
            self.rail_bg.a = 1.0;
            self.sidebar_bg.a = 1.0;
            self.panel_bg.a = 1.0;
            self.detail_bg.a = 1.0;
        }
        self
    }
}

/// AURA 卡片柔影（明暗感知）——给"浮起"的卡片 / 行 / 胶囊用。
/// 统一走这里，避免各视图各写一套阴影参数（§4.20 的漂移教训）。
/// 流畅模式（`pal.smooth`）下返回空 vec，直接省掉模糊阴影的合成成本。
pub fn card_shadow(pal: &Palette) -> Vec<BoxShadow> {
    if pal.smooth {
        return Vec::new();
    }
    let c = if pal.is_dark {
        rgba(0x00000059)
    } else {
        rgba(0x4A558026)
    };
    vec![box_shadow(0.0, 3.0, 12.0, -2.0, c.into())]
}

/// 更强的浮起影——详情面板 / 弹层 / 侧栏这类大容器。流畅模式下同样返回空。
pub fn panel_shadow(pal: &Palette) -> Vec<BoxShadow> {
    if pal.smooth {
        return Vec::new();
    }
    let c = if pal.is_dark {
        rgba(0x00000066)
    } else {
        rgba(0x4A558033)
    };
    vec![box_shadow(0.0, 8.0, 22.0, -6.0, c.into())]
}
