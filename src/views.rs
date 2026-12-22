//! 主视图清单：图标栏、主区路由、启动参数共用的一份定义。
//!
//! 这个模块刻意不依赖 GPUI——图标名到 `IconName` 的映射留在 `view/rail.rs`，
//! 于是每条视图的 key、小字、正式名、悬停说明、是否已实现都能被 `testkit`
//! 直接断言（见 §4.14：只有点进去才看得到的东西，一律先做成纯函数）。

/// 一个主视图。名字里带 Main 是为了避开 `gpui::View` trait。
///
/// **变体顺序 = 图标栏从上到下的顺序**，改顺序就是改 UI。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainView {
    Tasks,
    Calendar,
    Gantt,
    Pipeline,
    Stats,
    People,
}

impl MainView {
    /// 全部视图，按图标栏顺序。
    pub const ALL: [MainView; 6] = [
        MainView::Tasks,
        MainView::Calendar,
        MainView::Gantt,
        MainView::Pipeline,
        MainView::Stats,
        MainView::People,
    ];

    /// 启动参数用的 key，小写 ASCII。
    pub fn key(self) -> &'static str {
        match self {
            MainView::Tasks => "tasks",
            MainView::Calendar => "calendar",
            MainView::Gantt => "gantt",
            MainView::Pipeline => "pipeline",
            MainView::Stats => "stats",
            MainView::People => "people",
        }
    }

    /// 图标下方常驻的小字。刻意短，保证 72px 宽的图标栏里不折行。
    pub fn rail_label(self) -> &'static str {
        match self {
            MainView::Tasks => "任务",
            MainView::Calendar => "日历",
            MainView::Gantt => "甘特图",
            MainView::Pipeline => "流水线",
            MainView::Stats => "统计",
            MainView::People => "人员",
        }
    }

    /// 提示条、空态标题里用的正式名。
    pub fn formal_name(self) -> &'static str {
        match self {
            MainView::Tasks => "任务列表",
            MainView::Calendar => "日历",
            MainView::Gantt => "甘特图",
            MainView::Pipeline => "流水线看板",
            MainView::Stats => "统计",
            MainView::People => "人员档案",
        }
    }

    /// 悬停说明：讲清「这个视图用来干什么」，不复述按钮上的两个字。
    pub fn tip(self) -> &'static str {
        match self {
            MainView::Tasks => "按清单和分组管理待办",
            MainView::Calendar => "月历视图，看每天安排",
            MainView::Gantt => "时间轴、排期跨度与依赖关系",
            MainView::Pipeline => "需求按阶段流转：讨论→接收→开发→测试→投产",
            MainView::Stats => "完成率、时间分布与清单负载",
            MainView::People => "人事与设备台账：联系方式、桌面账号、资产编号",
        }
    }

    /// 是否已经实现。`false` 时主区渲染占位空态，图标栏用弱化配色。
    ///
    /// 日历视图已落地，目前四个视图全部可用。保留这个开关是为了下一个新视图
    /// 接入时不用再想一遍「没做完的入口该长什么样」。
    pub fn ready(self) -> bool {
        true
    }

    /// 未落地视图的占位说明，只在 [`MainView::ready`] 为 `false` 时有意义。
    pub fn pending_note(self) -> Option<&'static str> {
        match self {
            _ => None,
        }
    }

    /// 解析视图名（大小写不敏感，接受中文与英文别名）；未知名称返回 `None`。
    pub fn parse(name: &str) -> Option<MainView> {
        match name.trim().to_lowercase().as_str() {
            "tasks" | "task" | "list" | "任务" | "任务列表" => Some(MainView::Tasks),
            "calendar" | "cal" | "日历" | "月历" | "month" => Some(MainView::Calendar),
            "gantt" | "chart" | "甘特" | "甘特图" => Some(MainView::Gantt),
            // 刻意不接 "kanban"：既有测试钉死 parse("kanban")==None（列名保留给将来真正的看板拖拽视图）
            "pipeline" | "board" | "流水线" | "流水线看板" | "交付" => Some(MainView::Pipeline),
            "stats" | "stat" | "statistics" | "统计" => Some(MainView::Stats),
            "people" | "person" | "staff" | "人员" | "人事" | "人员管理" => Some(MainView::People),
            _ => None,
        }
    }
}

/// 底部三个全局操作的悬停说明，与视图分开维护——它们不是视图。
pub fn action_tip(action: &str) -> &'static str {
    match action {
        "sidebar" => "显示或隐藏左侧清单栏",
        "theme" => "切换浅色 / 深色主题",
        "bell" => "提醒中心：已过期、今天和未来 7 天",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_view_parses_from_its_own_key() {
        for v in MainView::ALL {
            assert_eq!(MainView::parse(v.key()), Some(v), "{} 应能解析回自己", v.key());
        }
    }

    #[test]
    fn rail_labels_are_short_and_unique() {
        let mut labels: Vec<&str> = MainView::ALL.iter().map(|v| v.rail_label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), MainView::ALL.len(), "图标栏小字不能重复");
        for v in MainView::ALL {
            assert!(
                v.rail_label().chars().count() <= 3,
                "{} 的小字超过 3 个字，72px 栏放不下",
                v.key()
            );
        }
    }

    #[test]
    fn tips_are_unique_and_longer_than_labels() {
        for v in MainView::ALL {
            assert!(
                v.tip().chars().count() > v.rail_label().chars().count(),
                "{} 的悬停说明只是复述按钮文字",
                v.key()
            );
        }
        let mut tips: Vec<&str> = MainView::ALL.iter().map(|v| v.tip()).collect();
        tips.sort_unstable();
        tips.dedup();
        assert_eq!(tips.len(), MainView::ALL.len(), "每个视图的说明应各不相同");
    }

    #[test]
    fn all_views_are_landed() {
        // 四个视图都已实现；ready 为 false 时必须给占位说明，不能是空白页
        for v in MainView::ALL {
            assert!(v.ready(), "{} 应已可用", v.key());
            assert!(v.pending_note().is_none());
        }
    }

    #[test]
    fn unlanded_view_must_carry_a_placeholder_note() {
        // 这条锁住的是约定本身：以后再接新视图，ready/pending_note 不能各写各的
        for v in MainView::ALL {
            if !v.ready() {
                assert!(
                    v.pending_note().is_some(),
                    "{} 未落地却没有占位说明",
                    v.key()
                );
            }
        }
    }

    #[test]
    fn chinese_aliases_round_trip() {
        assert_eq!(MainView::parse("日历"), Some(MainView::Calendar));
        assert_eq!(MainView::parse(" 甘特图 "), Some(MainView::Gantt));
        assert_eq!(MainView::parse("MONTH"), Some(MainView::Calendar));
        assert_eq!(MainView::parse("kanban"), None);
        assert_eq!(MainView::parse(""), None);
    }

    #[test]
    fn action_tips_cover_the_three_bottom_buttons() {
        for key in ["sidebar", "theme", "bell"] {
            assert!(!action_tip(key).is_empty(), "{key} 缺少悬停说明");
        }
        assert!(action_tip("nope").is_empty());
    }
}
