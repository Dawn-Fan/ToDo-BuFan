//! 界面模块：按栏拆分渲染逻辑。
//!
//! - [`rail`]：最左图标栏（视图切换 + 全局操作）
//! - [`sidebar`]：清单导航（智能清单 / 自定义清单 / 标签）
//! - [`main_area`]：主内容区（任务列表 / 日历 / 甘特图 / 统计）
//! - [`calendar_view`]：日历视图（阶段 C 占位，阶段 F 落地）
//! - [`detail`]：任务详情面板
//! - [`settings_view`]：设置面板（占用右侧详情栏）
//! - [`attachments`]：附件区（清单与任务共用）
//! - [`widgets`]：公共小部件
//! - [`palette`]：配色与字体

pub mod attachments;
pub mod calendar_view;
pub mod detail;
pub mod gantt_view;
pub mod main_area;
pub mod palette;
pub mod people_view;
pub mod pipeline_view;
pub mod rail;
pub mod settings_view;
pub mod sidebar;
pub mod stats_view;
pub mod task_list;
pub mod widgets;
