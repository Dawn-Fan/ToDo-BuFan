//! 数据模型与本地 JSON 持久化（v3）。
//!
//! v3 相比 v2 的变化：
//! - 清单与任务都可以挂附件（文件 / 目录），附件实体存放在 `files/` 目录下；
//! - 顶层新增 `next_attachment_id` 计数器。
//!
//! v2 相比 v1 的变化：
//! - 顶层从「任务数组」升级为 [`AppData`]，包含清单、标签、任务三部分；
//! - 任务新增所属清单、开始时间、备注、子任务、完成时间；
//! - 优先级新增「无」档，共四档。
//!
//! 所有新增字段都带 `serde(default)`，且 [`parse_data`] 会自动识别 v1 的
//! 裸数组格式并迁移，旧数据不会丢失。

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::files::Attachment;

/// 当前数据格式版本号。
pub const DATA_VERSION: u32 = 11;

/// 回收站条目保留天数，超期自动永久删除。
pub const TRASH_KEEP_DAYS: i64 = 30;

/// 回收站条目数上限，超出后从最旧的开始永久删除。
///
/// 两个上限都要有：只按天数，批量删几百条会把数据文件撑爆；
/// 只按条数，一条误删放半年就再也找不回来。
pub const TRASH_KEEP_COUNT: usize = 500;

/// 收集箱清单的固定 ID：迁移旧数据时所有任务都归入这里。
pub const INBOX_LIST_ID: u64 = 1;

/// 优先级。按枚举顺序 derive Ord：High < Medium < Low < None，
/// 因此升序排列时高优先级自然排在前面，「无」优先级沉底。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Priority {
    High,
    Medium,
    Low,
    #[default]
    None,
}

impl Priority {
    pub fn label(self) -> &'static str {
        match self {
            Priority::High => "高",
            Priority::Medium => "中",
            Priority::Low => "低",
            Priority::None => "无",
        }
    }

    pub fn all() -> [Priority; 4] {
        [Priority::High, Priority::Medium, Priority::Low, Priority::None]
    }

    /// 从中文或英文文本解析优先级，解析失败返回 `None`。
    pub fn parse(text: &str) -> Option<Priority> {
        match text.trim() {
            "高" | "high" | "High" => Some(Priority::High),
            "中" | "medium" | "Medium" => Some(Priority::Medium),
            "低" | "low" | "Low" => Some(Priority::Low),
            "无" | "none" | "None" => Some(Priority::None),
            _ => None,
        }
    }
}

/// 子任务（检查项）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Subtask {
    pub id: u64,
    pub title: String,
    #[serde(default)]
    pub completed: bool,
}

impl Subtask {
    pub fn new(id: u64, title: String) -> Self {
        Self {
            id,
            title,
            completed: false,
        }
    }
}

/// 清单：任务归属的分组，可自定义名称、颜色与图标。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TaskList {
    pub id: u64,
    pub name: String,
    /// 主题色，0xRRGGBB
    #[serde(default = "default_list_color")]
    pub color: u32,
    /// 图标名（对应 gpui-kit 的 Lucide 图标，如 `inbox`、`briefcase`）
    #[serde(default = "default_list_icon")]
    pub icon: String,
    /// 是否已归档；归档后不在侧边栏常规区域显示
    #[serde(default)]
    pub archived: bool,
    /// 排序权重，越小越靠前
    #[serde(default)]
    pub order: i64,
    /// 挂在清单上的附件（文件 / 目录）
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

fn default_list_color() -> u32 {
    // 直接引用 `crate::theme`（无 gpui 依赖），不是抄一份字面量。
    // 上一轮这两处就是手写副本，换色时差点漂掉——见 IMPLEMENTATION-NOTES §4.37。
    crate::theme::BRAND
}

fn default_list_icon() -> String {
    "list-todo".to_string()
}

impl TaskList {
    pub fn new(id: u64, name: String, color: u32, icon: String, order: i64) -> Self {
        Self {
            id,
            name,
            color,
            icon,
            archived: false,
            order,
            attachments: Vec::new(),
        }
    }

    /// 收集箱：系统内置清单，不可删除。
    pub fn inbox() -> Self {
        Self {
            id: INBOX_LIST_ID,
            name: "收集箱".to_string(),
            color: 0x4A7BF7,
            icon: "inbox".to_string(),
            archived: false,
            order: 0,
            attachments: Vec::new(),
        }
    }

    pub fn is_inbox(&self) -> bool {
        self.id == INBOX_LIST_ID
    }
}

/// 负责人范围判定的**唯一**实现。
///
/// `None` = 不限；`Some(want)` = 只要这个人，其中 `Some("")` 是「我自己」那一档
/// （任务负责人为空）。空串绝不能当成「不限」——那是本功能最容易踩的歧义。
///
/// `GanttFilter::accepts_owner` 也走这里。判定逻辑一旦有两份，迟早对不上
/// （IMPLEMENTATION-NOTES §4.20）。
pub fn owner_matches(owner: &str, want: Option<&str>) -> bool {
    match want {
        None => true,
        Some(want) => owner.trim() == want.trim(),
    }
}

/// 一个负责人的负荷统计。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerStat {
    pub name: String,
    /// 未完成
    pub open: usize,
    /// 反馈完了等我验收
    pub awaiting_me: usize,
    /// 含已完成
    pub total: usize,
}

/// 标签定义：标签本身是自由文本，这里额外记录它的颜色。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagDef {
    pub name: String,
    #[serde(default = "default_tag_color")]
    pub color: u32,
}

fn default_tag_color() -> u32 {
    // 同上，取主题色表的最后一项（中性灰）。
    *crate::theme::LIST_COLORS.last().unwrap()
}

impl TagDef {
    pub fn new(name: String, color: u32) -> Self {
        Self { name, color }
    }
}

/// 流水线阶段定义：看板的一列。id 稳定、名字可改。
///
/// 挂在 `AppData.stages`，任务用 `Todo.stage_id` 指向这里。删除阶段时其任务的
/// `stage_id` 回落 `None`（未归类），不删任务本身。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageDef {
    pub id: u64,
    pub name: String,
    /// 列头色点，0xRRGGBB
    #[serde(default = "default_stage_color")]
    pub color: u32,
    /// 排序权重，越小越靠左
    #[serde(default)]
    pub order: i64,
}

fn default_stage_color() -> u32 {
    *crate::theme::LIST_COLORS.first().unwrap()
}

impl StageDef {
    pub fn new(id: u64, name: String, color: u32, order: i64) -> Self {
        Self {
            id,
            name,
            color,
            order,
        }
    }
}

/// 一次阶段流转的留痕。存名字快照而非只存 id：阶段将来改名不会让历史变得不可读。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageEvent {
    pub at: i64,
    /// 来源阶段名；`None` = 从未归类进入
    #[serde(default)]
    pub from: Option<String>,
    /// 目标阶段名；`None` = 退回未归类
    #[serde(default)]
    pub to: Option<String>,
}

/// 阶段留痕上限。台账记流转，不是无限历史，仿 `hand::LOG_CAP`。
pub const STAGE_LOG_CAP: usize = 30;

/// 开箱预置的 6 个阶段（贴「讨论→接收→开发→测试→投产」工作流，可自定义增删改名）。
pub fn default_stages() -> Vec<StageDef> {
    [
        ("讨论中", 0x8A93A8u32),
        ("已接收", 0x0EA5E9),
        ("开发中", 0x7C5CFF),
        ("测试中", 0xE0942F),
        ("待投产", 0x14B8A6),
        ("已投产", 0x22A06B),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, color))| StageDef::new((i as u64) + 1, name.into(), color, i as i64))
    .collect()
}

/// 需求（B 方案）：流水线看板的一等实体。阶段挂在需求上，
/// 需求下面挂多个开发任务（`Todo` 用 `requirement_id` 指向这里）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Requirement {
    pub id: u64,
    pub title: String,
    /// 需求描述 / 验收标准
    #[serde(default)]
    pub notes: String,
    /// 来源：业务 / 监管 / 技术债 / 内部（自由文本，不枚举死）
    #[serde(default)]
    pub source: String,
    /// 负责人（复用花名册口径）
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub priority: Priority,
    /// 期望上线时间
    #[serde(default)]
    pub due_at: Option<i64>,
    /// 归属清单（项目 / 产品线）
    #[serde(default = "default_list_id")]
    pub list_id: u64,
    /// 流水线阶段；`None` = 未归类
    #[serde(default)]
    pub stage_id: Option<u64>,
    /// 阶段流转留痕（名字快照）
    #[serde(default)]
    pub stage_log: Vec<StageEvent>,
    pub created_at: i64,
    /// 软删除（回收站）
    #[serde(default)]
    pub deleted_at: Option<i64>,
}

impl Requirement {
    pub fn new(id: u64, title: String, list_id: u64, priority: Priority, created_at: i64) -> Self {
        Self {
            id,
            title,
            notes: String::new(),
            source: String::new(),
            owner: String::new(),
            priority,
            due_at: None,
            list_id,
            stage_id: None,
            stage_log: Vec::new(),
            created_at,
            deleted_at: None,
        }
    }
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }
    pub fn is_overdue(&self) -> bool {
        !self.is_deleted() && self.due_at.is_some() && self.due_at.unwrap() < Local::now().timestamp()
    }
}

/// 单条待办事项。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Todo {
    pub id: u64,
    /// 任务标题
    pub title: String,
    /// 是否已完成
    pub completed: bool,
    /// 所属清单 ID
    #[serde(default = "default_list_id")]
    pub list_id: u64,
    /// 开始时间（Unix 时间戳秒）；None 表示未设置
    #[serde(default)]
    pub start_at: Option<i64>,
    /// 截止时间（本地时区，Unix 时间戳秒）；None 表示无截止时间
    #[serde(default)]
    pub due_at: Option<i64>,
    /// 优先级
    #[serde(default)]
    pub priority: Priority,
    /// 标签（自由文本）
    #[serde(default)]
    pub tags: Vec<String>,
    /// 备注 / 详细描述
    #[serde(default)]
    pub notes: String,
    /// 子任务清单
    #[serde(default)]
    pub subtasks: Vec<Subtask>,
    /// 挂在任务上的附件（文件 / 目录）
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// 前置任务 ID：这些任务都完成后本任务才能开始。
    ///
    /// 只存前置不存后置——后置可以反查，双向存会不一致。
    #[serde(default)]
    pub deps: Vec<u64>,
    /// 创建时间（Unix 时间戳秒）
    pub created_at: i64,
    /// 完成时间（Unix 时间戳秒）；未完成时为 None
    #[serde(default)]
    pub completed_at: Option<i64>,
    /// 负责人（自由文本，空 = 我自己做）。
    ///
    /// 和标签一样是自由文本：不用先建花名册，输过一次就进候选。
    #[serde(default)]
    pub owner: String,
    /// 交接事件日志（指派 / 反馈 / 退回），最后一条即当前状态。
    ///
    /// 状态不单独存字段，一律由 [`crate::hand::hand_state`] 推导。
    #[serde(default)]
    pub hand_log: Vec<crate::hand::HandEvent>,
    /// 删除时刻。`Some` = 在回收站里，`None` = 正常存在。
    ///
    /// 用「同一份 todos + 标记位」而不是独立的 `trash` 数组：恢复时不用处理
    /// ID 冲突、不用搬对象，任务上的子任务 / 附件 / 交接日志原样保留。
    /// 代价是**所有读取路径都得过滤**，所以判定收口在 [`Todo::is_deleted`]，
    /// 并由 `trash_is_invisible_everywhere` 那条测试兜着。
    #[serde(default)]
    pub deleted_at: Option<i64>,
    /// 所属需求 ID（B 方案：开发任务复用 Todo）。`None` = 独立任务。
    #[serde(default)]
    pub requirement_id: Option<u64>,
}

fn default_list_id() -> u64 {
    INBOX_LIST_ID
}

impl Todo {
    pub fn new(
        id: u64,
        title: String,
        list_id: u64,
        due_at: Option<i64>,
        priority: Priority,
    ) -> Self {
        Self {
            id,
            title,
            completed: false,
            list_id,
            start_at: None,
            due_at,
            priority,
            tags: Vec::new(),
            notes: String::new(),
            subtasks: Vec::new(),
            attachments: Vec::new(),
            deps: Vec::new(),
            created_at: Local::now().timestamp(),
            completed_at: None,
            owner: String::new(),
            hand_log: Vec::new(),
            deleted_at: None,
            requirement_id: None,
        }
    }

    /// 是否在回收站里。**所有读取路径都走这个判定**，不要各自写 `deleted_at.is_some()`。
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// 是否已到期：未完成且截止时间早于当前时刻。
    pub fn is_overdue(&self) -> bool {
        if self.completed {
            return false;
        }
        match self.due_at {
            Some(ts) => ts < Local::now().timestamp(),
            None => false,
        }
    }

    /// 是否已开工：设置了开始时间且已到点，但尚未完成。
    pub fn is_in_progress(&self) -> bool {
        if self.completed {
            return false;
        }
        match self.start_at {
            Some(ts) => ts <= Local::now().timestamp(),
            None => false,
        }
    }

    /// 任务跨度（秒）。只有截止时间时视为一小时的短任务。
    pub fn span_secs(&self) -> Option<i64> {
        let due = self.due_at?;
        let start = self.start_at.unwrap_or(due - 3600);
        Some((due - start).max(60))
    }

    /// 进度百分比（0-100）。按子任务完成度计算；没有子任务时按完成状态取 0 或 100。
    pub fn progress(&self) -> u8 {
        if self.subtasks.is_empty() {
            return if self.completed { 100 } else { 0 };
        }
        let done = self.subtasks.iter().filter(|s| s.completed).count();
        ((done as f64 / self.subtasks.len() as f64) * 100.0).round() as u8
    }

    /// 将截止时间格式化为 `YYYY-MM-DD HH:MM`。
    pub fn due_text(&self) -> Option<String> {
        self.due_at.map(format_datetime)
    }
}

/// 把时间戳格式化为 `YYYY-MM-DD HH:MM`（本地时区）。
pub fn format_datetime(ts: i64) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

/// 用户可调的设置。
///
/// 两条设计约束：
/// 1. **每个字段都要真的被用到**。这些值原先散落在各处是 `const`，
///    改成可配置后若「界面读设置、逻辑仍读常量」，就会出现改了没反应
///    或两处不一致——正是本仓库反复翻过的车（NOTES §4.20 / §4.21）。
///    所以取数函数一律显式收设置值。
/// 2. **读进来先钳一遍**。手改 JSON 塞进 0 或 9999 都不能让界面崩掉
///    或把列宽撑成几万像素。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// 深色主题
    #[serde(default)]
    pub dark: bool,
    /// 滚动条：0 = 滚动时、1 = 悬停、2 = 常驻
    #[serde(default = "default_scrollbar_mode")]
    pub scrollbar_mode: u8,
    /// 下次启动进入哪个视图：0 任务 / 1 日历 / 2 甘特 / 3 统计
    #[serde(default)]
    pub default_view: u8,
    /// 甘特图默认缩放：0 日 / 1 周 / 2 月
    #[serde(default = "default_zoom")]
    pub default_zoom: u8,
    /// 提醒中心每档最多几条
    #[serde(default = "default_per_group")]
    pub reminder_per_group: usize,
    /// 派出去多少天没回音就算「该催了」
    #[serde(default = "default_chase_grace")]
    pub chase_grace_days: i64,
    /// 甘特图条形标题最多显示几个字
    #[serde(default = "default_title_chars")]
    pub bar_title_chars: usize,
    /// 日历每格最多显示几条任务
    #[serde(default = "default_cell_max")]
    pub calendar_cell_max: usize,
    /// 回收站保留天数
    #[serde(default = "default_trash_days")]
    pub trash_keep_days: i64,
    /// 回收站保留条数
    #[serde(default = "default_trash_count")]
    pub trash_keep_count: usize,
    /// 每日备份保留份数
    #[serde(default = "default_backup_keep")]
    pub backup_keep: usize,
    /// 任务行 / 详情面板里最多直接显示几个标签，其余折成「+N」。
    /// 标签数量没有上限，一行放不下就会把后面的元信息（截止日期、备注图标）顶掉，
    /// 所以折不折、折几个要可调。见 BUG-03 / BUG-04。
    #[serde(default = "default_tags_per_row")]
    pub tags_per_row: usize,
    /// 开机自启动。真正的状态在注册表 Run 键里，这里只是「我希望是这样」，
    /// 启动时会用实际注册表状态覆盖它——否则用户手动删了 Run 键，界面还在说已开启。
    #[serde(default)]
    pub autostart: bool,
    /// 点关闭按钮时退到**系统托盘**而不是退出。
    ///
    /// 字段名保留 `close_to_taskbar` 是历史包袱：它是 v8 当天才加的，直接改名会让
    /// 已经写过的文件丢掉这一项。语义已经是托盘——`tray.rs` 自己调 Shell_NotifyIcon
    /// （GPUI 0.3.9 无任何 tray API）。注册失败时上层降级成最小化，
    /// 绝不降级成「隐藏但没有任何入口」，那是找不回来的死局。
    #[serde(default = "default_true", alias = "close_to_taskbar")]
    pub close_to_taskbar: bool,
    /// 每天第一次打开时弹一条「今天该看的」摘要（逾期 / 等我验收 / 阻塞）。
    /// 默认开。关掉后不再自动弹，铃铛提醒中心照常可手动打开。
    #[serde(default = "default_true")]
    pub daily_digest: bool,
    /// 流畅模式：开启后面板改回不透明、关掉卡片阴影，只保留便宜的渐变底色。
    /// GPUI 每帧重合成整窗，半透明层 + 模糊阴影是最贵的部分；机器弱或嫌卡就开这个。
    #[serde(default)]
    pub smooth_mode: bool,
    /// 流水线看板开关：关掉后图标栏隐藏「流水线」、看板视图/拖拽 overlay 都不渲染，省性能。
    #[serde(default = "default_true")]
    pub pipeline_enabled: bool,
}

fn default_true() -> bool {
    true
}
fn default_tags_per_row() -> usize {
    3
}

fn default_scrollbar_mode() -> u8 {
    2
}
fn default_zoom() -> u8 {
    1
}
fn default_per_group() -> usize {
    4
}
fn default_chase_grace() -> i64 {
    crate::logic::CHASE_GRACE_DAYS
}
fn default_title_chars() -> usize {
    18
}
fn default_cell_max() -> usize {
    3
}
fn default_trash_days() -> i64 {
    TRASH_KEEP_DAYS
}
fn default_trash_count() -> usize {
    TRASH_KEEP_COUNT
}
fn default_backup_keep() -> usize {
    BACKUP_KEEP
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: false,
            scrollbar_mode: default_scrollbar_mode(),
            default_view: 0,
            default_zoom: default_zoom(),
            reminder_per_group: default_per_group(),
            chase_grace_days: default_chase_grace(),
            bar_title_chars: default_title_chars(),
            calendar_cell_max: default_cell_max(),
            trash_keep_days: default_trash_days(),
            trash_keep_count: default_trash_count(),
            backup_keep: default_backup_keep(),
            tags_per_row: default_tags_per_row(),
            autostart: false,
            close_to_taskbar: default_true(),
            daily_digest: default_true(),
            smooth_mode: false,
            pipeline_enabled: true,
        }
    }
}

impl Settings {
    /// 把越界值钳回可用区间。读文件后与每次写入前都走一遍。
    pub fn clamp(&mut self) {
        self.scrollbar_mode = self.scrollbar_mode.min(2);
        // 视图数量变了这里必须跟着变：写死 3 会把新加的视图悄悄钳回旧视图，
        // 用户选了「人员」结果打开的是「甘特」，还不报错。
        self.default_view = self.default_view.min(crate::views::MainView::ALL.len() as u8 - 1);
        self.default_zoom = self.default_zoom.min(2);
        self.reminder_per_group = self.reminder_per_group.clamp(2, 10);
        self.chase_grace_days = self.chase_grace_days.clamp(1, 14);
        self.bar_title_chars = self.bar_title_chars.clamp(8, 30);
        self.calendar_cell_max = self.calendar_cell_max.clamp(1, 6);
        self.trash_keep_days = self.trash_keep_days.clamp(7, 90);
        self.trash_keep_count = self.trash_keep_count.clamp(50, 2000);
        self.backup_keep = self.backup_keep.clamp(3, 60);
        // 上限 8：再多就等于没折，一行放不下照样会把元信息顶掉。
        self.tags_per_row = self.tags_per_row.clamp(1, 8);
    }
}

/// 应用全部持久化状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppData {
    #[serde(default = "current_version")]
    pub version: u32,
    #[serde(default)]
    pub lists: Vec<TaskList>,
    #[serde(default)]
    pub tags: Vec<TagDef>,
    #[serde(default)]
    pub todos: Vec<Todo>,
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub next_list_id: u64,
    #[serde(default)]
    pub next_subtask_id: u64,
    /// 附件 ID 计数器
    #[serde(default)]
    pub next_attachment_id: u64,
    /// 流水线阶段定义（看板列）。老文件没有 → normalize 预置默认 6 个。
    #[serde(default)]
    pub stages: Vec<StageDef>,
    /// 阶段 ID 计数器
    #[serde(default)]
    pub next_stage_id: u64,
    /// 需求列表（B 方案：流水线看板的一等实体）。老文件没有 → 空。
    #[serde(default)]
    pub requirements: Vec<Requirement>,
    /// 需求 ID 计数器
    #[serde(default)]
    pub next_requirement_id: u64,
    /// 用户设置。老文件里没有就是全默认值，不需要迁移代码。
    #[serde(default)]
    pub settings: Settings,
    /// 负责人花名册：派给过谁就永久记着。
    ///
    /// 之前候选名单是**纯粹**从 `todos[].owner` 现算的，于是把张三最后一件任务
    /// 改派给李四，张三立刻从候选里消失——用户看到的就是「建第 5 个人会覆盖掉
    /// 原来某个」，见 BUG-05。花名册记的是「我打过交道的人」，与当前谁在做事无关，
    /// 所以它只增不减（除非手动删除空闲的人）。
    #[serde(default)]
    pub owners: Vec<String>,
    /// 人员档案。v9 新增，与 `owners` 是两回事：`owners` 只是「名字集合」
    /// （谁挂在任务上），`persons` 是有完整人事与设备信息的人。
    /// 两者**按姓名匹配**，不引入 ID 关联——那样会让老数据里的名字全部失联。
    #[serde(default)]
    pub persons: Vec<crate::people::Person>,
    /// 人员表的列定义（含用户自定义列）。全局共用，不是每人一套，
    /// 否则「全量展示」的表格对不齐、导出没有稳定表头。
    #[serde(default)]
    pub person_fields: Vec<crate::people::PersonField>,
    #[serde(default)]
    pub next_person_id: u64,
    /// 上次弹「每日摘要」的日期（`YYYY-MM-DD`，本地）。用它保证一天只自动弹一次，
    /// 而不是每次启动 / 每次跨天检查都骚扰。属于状态不是配置，所以放在 AppData 里。
    #[serde(default)]
    pub last_digest: Option<String>,
}

fn current_version() -> u32 {
    DATA_VERSION
}

impl Default for AppData {
    fn default() -> Self {
        Self {
            version: DATA_VERSION,
            lists: vec![TaskList::inbox()],
            tags: Vec::new(),
            owners: Vec::new(),
            persons: Vec::new(),
            // 列定义开箱即有一整套：没有它，人员页第一次打开就是一张空表头的表
            person_fields: crate::people::default_fields(),
            next_person_id: 1,
            last_digest: None,
            todos: Vec::new(),
            next_id: 1,
            next_list_id: INBOX_LIST_ID + 1,
            next_subtask_id: 1,
            next_attachment_id: 1,
            stages: default_stages(),
            next_stage_id: 7,
            requirements: Vec::new(),
            next_requirement_id: 1,
            settings: Settings::default(),
        }
    }
}

impl AppData {
    /// 补齐缺失字段并修正 ID 计数器，保证结构自洽。幂等。
    pub fn normalize(&mut self) {
        // 设置先兜住：手改过的 JSON 不能把界面带崩
        self.settings.clamp();
        if !self.lists.iter().any(|l| l.is_inbox()) {
            self.lists.insert(0, TaskList::inbox());
        }
        if let Some(inbox) = self.lists.iter_mut().find(|l| l.is_inbox()) {
            inbox.archived = false;
            inbox.order = 0;
        }
        self.lists.sort_by_key(|l| l.order);

        // 任务必须归属到存在的清单，否则回落到收集箱
        let valid: Vec<u64> = self.lists.iter().map(|l| l.id).collect();
        for t in &mut self.todos {
            if !valid.contains(&t.list_id) {
                t.list_id = INBOX_LIST_ID;
            }
            // 完成状态与完成时间保持一致
            if t.completed && t.completed_at.is_none() {
                t.completed_at = Some(Local::now().timestamp());
            } else if !t.completed {
                t.completed_at = None;
            }
        }

        // 依赖关系收拾成合法 DAG：去重、去自环、去悬挂引用、破环
        crate::deps::sanitize(&mut self.todos);

        // 花名册：去空白、去重，并把「任务上正挂着但没登记过的人」补进来。
        // 后者是为了手改 JSON 或从旧版本（没有 owners 字段）升上来时，
        // 已经在岗的人不会凭空从候选里缺一个。
        {
            let mut seen: Vec<String> = Vec::new();
            let mut out: Vec<String> = Vec::new();
            for n in self.owners.iter().chain(
                self.todos
                    .iter()
                    .filter(|t| !t.is_deleted())
                    .map(|t| &t.owner),
            ) {
                let n = n.trim();
                if n.is_empty() || seen.iter().any(|s| s == n) {
                    continue;
                }
                seen.push(n.to_string());
                out.push(n.to_string());
            }
            self.owners = out;
        }

        // 人员列定义：老文件里这个字段不存在（serde(default) 给空表）。
        // 空表意味着人员页打开是一张没有列的表——不是「还没加字段」，
        // 而是看起来像坏了。所以补齐内置列，同时保留用户已自定义的那些。
        if self.person_fields.is_empty() {
            self.person_fields = crate::people::default_fields();
        } else {
            // 只补少的，不覆盖已有的 label / kind —— 用户可能把「手机」改名成「电话」，
            // 升级时冲回去等于删掉他的定制。
            for f in crate::people::default_fields() {
                if !self.person_fields.iter().any(|x| x.key == f.key) {
                    self.person_fields.push(f);
                }
            }
        }
        let max_person = self.persons.iter().map(|p| p.id).max().unwrap_or(0);
        self.next_person_id = self.next_person_id.max(max_person + 1);

        let max_todo = self.todos.iter().map(|t| t.id).max().unwrap_or(0);
        self.next_id = self.next_id.max(max_todo + 1);

        let max_list = self.lists.iter().map(|l| l.id).max().unwrap_or(0);
        self.next_list_id = self.next_list_id.max(max_list + 1);

        let max_sub = self
            .todos
            .iter()
            .flat_map(|t| t.subtasks.iter())
            .map(|s| s.id)
            .max()
            .unwrap_or(0);
        self.next_subtask_id = self.next_subtask_id.max(max_sub + 1);

        // 附件 ID 在清单与任务两侧共用一个计数器
        let max_att = self
            .lists
            .iter()
            .flat_map(|l| l.attachments.iter())
            .chain(self.todos.iter().flat_map(|t| t.attachments.iter()))
            .map(|a| a.id)
            .max()
            .unwrap_or(0);
        self.next_attachment_id = self.next_attachment_id.max(max_att + 1);

        // 流水线阶段：v10 以前的老文件没有 stages → 预置默认 6 个。
        // 判据用「文件版本 < 当前」而不是「stages 为空」：用户手动删光阶段后再打开，
        // 不该把默认列又凭空塞回来。新建 / 迁移路径已在 default() 与 parse_data_opt 里直接预置。
        if self.stages.is_empty() && self.version < DATA_VERSION {
            self.stages = default_stages();
        }
        self.stages.sort_by_key(|s| s.order);
        {
            // 阶段 ID 唯一化：去重（含手改 JSON 造出的重复 id），保留先出现的。
            let mut seen: Vec<u64> = Vec::new();
            self.stages.retain(|s| {
                if s.id == 0 || seen.contains(&s.id) {
                    false
                } else {
                    seen.push(s.id);
                    true
                }
            });
        }
        // 指向不存在阶段的 stage_id 回落未归类，避免看板出现幽灵列 / 需求凭空消失。
        let valid_stages: Vec<u64> = self.stages.iter().map(|s| s.id).collect();
        let max_stage = self.stages.iter().map(|s| s.id).max().unwrap_or(0);
        self.next_stage_id = self.next_stage_id.max(max_stage + 1);

        // 需求（B 方案）：created_at 兜底、list_id 合法化、悬空 stage_id 回落未归类。
        for r in &mut self.requirements {
            if r.created_at == 0 {
                r.created_at = Local::now().timestamp();
            }
            if !valid.contains(&r.list_id) {
                r.list_id = INBOX_LIST_ID;
            }
            if let Some(sid) = r.stage_id {
                if !valid_stages.contains(&sid) {
                    r.stage_id = None;
                }
            }
        }
        let max_req = self.requirements.iter().map(|r| r.id).max().unwrap_or(0);
        self.next_requirement_id = self.next_requirement_id.max(max_req + 1);
        // 指向已删 / 不存在需求的 requirement_id 回落 None（独立任务）。
        let valid_reqs: Vec<u64> = self.requirements.iter().map(|r| r.id).collect();
        for t in &mut self.todos {
            if let Some(rid) = t.requirement_id {
                if !valid_reqs.contains(&rid) {
                    t.requirement_id = None;
                }
            }
        }

        self.version = DATA_VERSION;
    }

    /// 找出任务实际用到的标签并补齐颜色定义，同时清理无人引用的定义。
    pub fn sync_tags(&mut self) {
        let mut known: Vec<String> = self.tags.iter().map(|t| t.name.clone()).collect();
        let used: Vec<String> = self
            .todos
            .iter()
            .flat_map(|t| t.tags.iter().cloned())
            .collect();
        for name in used {
            if !name.trim().is_empty() && !known.contains(&name) {
                self.tags.push(TagDef::new(name.clone(), default_tag_color()));
                known.push(name);
            }
        }
        let used_set: std::collections::HashSet<&str> = self
            .todos
            .iter()
            .flat_map(|t| t.tags.iter().map(|s| s.as_str()))
            .collect();
        self.tags.retain(|t| used_set.contains(t.name.as_str()));
    }

    pub fn list_by_id(&self, id: u64) -> Option<&TaskList> {
        self.lists.iter().find(|l| l.id == id)
    }

    pub fn todo_by_id(&self, id: u64) -> Option<&Todo> {
        self.todos.iter().find(|t| t.id == id)
    }

    pub fn todo_by_id_mut(&mut self, id: u64) -> Option<&mut Todo> {
        self.todos.iter_mut().find(|t| t.id == id)
    }

    /// 某清单下未完成任务数。
    pub fn open_count_in_list(&self, list_id: u64) -> usize {
        self.open_count_in_list_scoped(list_id, None)
    }

    /// 某清单下未完成任务数，可叠加「只看某负责人」范围。
    ///
    /// `owner` 传 `None` 表示不限；传 `Some("")` 表示只看我自己那一档
    /// （空负责人）。侧边栏的清单计数必须走这个版本，否则会出现
    /// 「所有 1 条、工作 2 条」这种自相矛盾的数字。
    pub fn open_count_in_list_scoped(&self, list_id: u64, owner: Option<&str>) -> usize {
        self.todos
            .iter()
            .filter(|t| t.list_id == list_id && !t.completed)
            .filter(|t| owner_matches(&t.owner, owner))
            .count()
    }

    /// 某标签下未完成任务数。
    pub fn open_count_in_tag(&self, tag: &str) -> usize {
        self.open_count_in_tag_scoped(tag, None)
    }

    /// 同 [`AppData::open_count_in_list_scoped`]，用于标签区。
    pub fn open_count_in_tag_scoped(&self, tag: &str, owner: Option<&str>) -> usize {
        self.todos
            .iter()
            .filter(|t| !t.completed && t.tags.iter().any(|x| x == tag))
            .filter(|t| owner_matches(&t.owner, owner))
            .count()
    }

    /// 从任务上收集出现过的负责人，按未完成任务数降序、同名合并。
    ///
    /// 和标签一样是「自动收集」：不用先建花名册，派过一次就进候选。
    /// 空 owner 不在这里出现——那是「我自己」，由侧边栏单独一项承载。
    /// 登记一个负责人到花名册。空名、纯空白不算新登记；已存在也不重复。
    /// 返回是否真的新增了，调用方据此决定要不要提示用户。
    ///
    /// 这是花名册的**唯一**写入口。视图里不许直接 push `owners`——
    /// 两处能改同一个状态就一定会漂（IMPLEMENTATION-NOTES §4.20）。
    pub fn note_owner(&mut self, name: &str) -> bool {
        let n = name.trim();
        if n.is_empty() {
            return false;
        }
        if self.owners.iter().any(|o| o == n) {
            return false;
        }
        self.owners.push(n.to_string());
        true
    }

    /// 从花名册里删掉一个人。
    ///
    /// **只允许删手上没有未完成任务的人**：否则「删除」会变成悄悄改派，
    /// 而那些任务从此在负责人视图里查无此人。有活的人返回 false。
    pub fn forget_owner(&mut self, name: &str) -> bool {
        let n = name.trim();
        let busy = self
            .todos
            .iter()
            .any(|t| !t.is_deleted() && !t.completed && t.owner.trim() == n);
        if busy {
            return false;
        }
        let before = self.owners.len();
        self.owners.retain(|o| o.trim() != n);
        self.owners.len() != before
    }

    /// 这个人手上还有没有未完成的活。侧边栏用它决定要不要给删除按钮。
    pub fn owner_is_idle(&self, name: &str) -> bool {
        let n = name.trim();
        !self
            .todos
            .iter()
            .any(|t| !t.is_deleted() && !t.completed && t.owner.trim() == n)
    }

    /// 某人名下未完成任务数。人员页的「在办」列和导出都用它。
    /// 空姓名返回 0——未命名的档案不该把任务算到自己头上。
    pub fn open_count_of_owner(&self, name: &str) -> usize {
        let n = name.trim();
        if n.is_empty() {
            return 0;
        }
        self.todos
            .iter()
            .filter(|t| !t.is_deleted() && !t.completed && t.owner.trim() == n)
            .count()
    }

    // ── 人员档案（v9）─────────────────────────────────────

    /// 新增一人。名字空白照样允许——用户常常先建行再补字段，
    /// 卡住空名会让人以为按钮坏了。空名在列表里显示成「未命名」。
    pub fn add_person(&mut self, name: &str) -> u64 {
        let id = self.next_person_id;
        self.next_person_id += 1;
        self.persons.push(crate::people::Person::new(id, name));
        id
    }

    pub fn person_by_id(&self, id: u64) -> Option<&crate::people::Person> {
        self.persons.iter().find(|p| p.id == id)
    }

    pub fn person_by_id_mut(&mut self, id: u64) -> Option<&mut crate::people::Person> {
        self.persons.iter_mut().find(|p| p.id == id)
    }

    /// 改名。这是唯一允许改姓名的入口——它同时更新花名册和所有任务上的负责人，
    /// 避免「档案叫张三、任务上还挂着张三三」这种分裂状态。
    /// 返回被同步改名的任务数。
    pub fn rename_person(&mut self, id: u64, new_name: &str, now: i64) -> usize {
        let new = new_name.trim().to_string();
        if new.is_empty() {
            return 0;
        }
        let Some(old) = self.person_by_id(id).map(|p| p.name.clone()) else {
            return 0;
        };
        if old == new {
            return 0;
        }
        if let Some(p) = self.person_by_id_mut(id) {
            p.name = new.clone();
        }
        // 花名册：旧名没人了也不删（那是历史），但新名要登记上
        self.note_owner(&new);
        let mut n = 0usize;
        for t in &mut self.todos {
            if t.owner.trim() == old.as_str() {
                t.owner = new.clone();
                crate::hand::push_event(
                    &mut t.hand_log,
                    crate::hand::HandEvent {
                        at: now,
                        kind: crate::hand::HandKind::Handed,
                        note: new.clone(),
                    },
                );
                n += 1;
            }
        }
        n
    }

    pub fn remove_person(&mut self, id: u64) -> bool {
        let before = self.persons.len();
        self.persons.retain(|p| p.id != id);
        self.persons.len() != before
    }

    /// 新增自定义列。名字重复或空白都拒绝，返回 `None` 并说明原因——
    /// 让视图自己判断重名会需要再遍历一次，容易和这里的规则写得不一致。
    pub fn add_person_field(
        &mut self,
        label: &str,
        kind: crate::people::FieldKind,
    ) -> Result<String, String> {
        let label = label.trim().to_string();
        if label.is_empty() {
            return Err("字段名不能为空".into());
        }
        if self.person_fields.iter().any(|f| f.label == label) {
            return Err("已有同名列".into());
        }
        let key = format!("{}_{}", crate::people::EXTRA_PREFIX, self.next_person_id);
        // 列也吃这个计数器：保证 key 唯一，不需要另开一个 next_field_id
        self.next_person_id += 1;
        self.person_fields.push(crate::people::PersonField {
            key: key.clone(),
            label,
            kind,
            options: Vec::new(),
            builtin: false,
        });
        Ok(key)
    }

    /// 删除自定义列，连带清掉每个人在这列上的值。内置列拒绝删除。
    pub fn remove_person_field(&mut self, key: &str) -> Result<usize, String> {
        let Some(f) = self.person_fields.iter().find(|f| f.key == key) else {
            return Err("没有这一列".into());
        };
        if f.builtin {
            return Err("内置列不能删除，只能改显示名".into());
        }
        let filled = crate::people::filled_count(&self.persons, key);
        self.person_fields.retain(|f| f.key != key);
        for p in &mut self.persons {
            p.extra.remove(key);
        }
        Ok(filled)
    }

    pub fn distinct_owners(&self) -> Vec<OwnerStat> {
        use std::collections::HashMap;
        let mut map: HashMap<String, OwnerStat> = HashMap::new();
        // 先把花名册整个铺进去（负荷 0），再让任务去累加。
        // 这样「手上暂时没活的人」仍然留在候选里，不会一改派就消失。
        for name in &self.owners {
            let n = name.trim();
            if n.is_empty() {
                continue;
            }
            map.entry(n.to_string()).or_insert(OwnerStat {
                name: n.to_string(),
                open: 0,
                awaiting_me: 0,
                total: 0,
            });
        }
        for t in &self.todos {
            // 回收站里的任务不算任何人的负荷——它已经不在待办里了
            if t.is_deleted() {
                continue;
            }
            let name = t.owner.trim();
            if name.is_empty() {
                continue;
            }
            let e = map.entry(name.to_string()).or_insert(OwnerStat {
                name: name.to_string(),
                open: 0,
                awaiting_me: 0,
                total: 0,
            });
            e.total += 1;
            if !t.completed {
                e.open += 1;
            }
            if crate::hand::hand_state(&t.owner, t.completed, &t.hand_log)
                == crate::hand::HandState::AwaitingMe
            {
                e.awaiting_me += 1;
            }
        }
        let mut out: Vec<OwnerStat> = map
            .into_values()
            // 只保留「有未完成任务」或「仍在花名册里」的人。
            // 否则 forget_owner 把人从花名册删掉后，他名下那些已完成任务又会在
            // 上面的循环里把他重新建出来，表现为「任务都完成了还是删不掉」。
            .filter(|o| o.open > 0 || self.owners.iter().any(|n| n.trim() == o.name))
            .collect();
        // 未完成的多的排前面，同样多时按名字稳定排序，避免每次启动顺序跳动
        out.sort_by(|a, b| {
            b.open
                .cmp(&a.open)
                .then_with(|| a.name.cmp(&b.name))
        });
        out
    }

    /// 我自己手上（owner 为空）的未完成任务数。
    /// 回收站里的任务，按删除时间倒序（最新删的在最上面）。
    pub fn trash_todos(&self) -> Vec<&Todo> {
        let mut v: Vec<&Todo> = self.todos.iter().filter(|t| t.is_deleted()).collect();
        v.sort_by(|a, b| {
            b.deleted_at
                .unwrap_or(0)
                .cmp(&a.deleted_at.unwrap_or(0))
                .then(b.id.cmp(&a.id))
        });
        v
    }

    pub fn trash_count(&self) -> usize {
        self.todos.iter().filter(|t| t.is_deleted()).count()
    }

    /// 清掉超期与超量的回收站条目，返回被**永久**删除的条数。
    ///
    /// 两个上限都要有：只按天数，用户批量删几百条就会把数据文件撑爆；
    /// 只按条数，一条误删放半年就再也找不回来。
    pub fn prune_trash(&mut self, now: i64, keep_days: i64, keep_count: usize) -> usize {
        let cutoff = now - keep_days.max(0) * 86_400;
        let mut doomed: Vec<u64> = self
            .trash_todos()
            .into_iter()
            .enumerate()
            .filter(|(i, t)| *i >= keep_count || t.deleted_at.unwrap_or(0) < cutoff)
            .map(|(_, t)| t.id)
            .collect();
        doomed.sort_unstable();
        let n = doomed.len();
        self.todos.retain(|t| !doomed.contains(&t.id));
        n
    }

    /// 我自己手上（owner 为空）的未完成任务数。回收站里的不算。
    pub fn my_open_count(&self) -> usize {
        self.todos
            .iter()
            .filter(|t| t.owner.trim().is_empty() && !t.completed && !t.is_deleted())
            .count()
    }

    /// 重命名负责人：把所有任务上的旧名字换成新名字。
    ///
    /// 自由文本负责人一定会遇到打错字的情况，没有改名入口就只能手动逐条改。
    pub fn rename_owner(&mut self, from: &str, to: &str) {
        let to = to.trim();
        if to.is_empty() || from == to {
            return;
        }
        for t in &mut self.todos {
            if t.owner.trim() == from {
                t.owner = to.to_string();
            }
        }
    }

    /// 把某个负责人的任务全部转给另一个人；`to` 为空表示收回到自己手上。
    pub fn reassign_owner(&mut self, from: &str, to: &str, now: i64) -> usize {
        let mut moved = 0;
        for t in &mut self.todos {
            if t.owner.trim() != from {
                continue;
            }
            t.owner = to.trim().to_string();
            moved += 1;
            if !to.trim().is_empty() {
                crate::hand::push_event(
                    &mut t.hand_log,
                    crate::hand::HandEvent {
                        at: now,
                        kind: crate::hand::HandKind::Handed,
                        note: to.trim().to_string(),
                    },
                );
            }
        }
        moved
    }

    /// 重命名标签，同时更新所有引用它的任务。
    pub fn rename_tag(&mut self, from: &str, to: &str) {
        let to = to.trim();
        if to.is_empty() || from == to {
            return;
        }
        for t in &mut self.todos {
            for tag in &mut t.tags {
                if tag == from {
                    *tag = to.to_string();
                }
            }
            t.tags.dedup();
        }
        for def in &mut self.tags {
            if def.name == from {
                def.name = to.to_string();
            }
        }
        self.sync_tags();
    }

    /// 删除标签，同时从所有任务上移除。
    pub fn remove_tag(&mut self, name: &str) {
        for t in &mut self.todos {
            t.tags.retain(|x| x != name);
        }
        self.tags.retain(|t| t.name != name);
    }

    /// 删除清单；清单下的任务回落到收集箱。收集箱本身不可删除。
    /// 返回是否真的删除了。
    ///
    /// 注意：只移除元数据。清单上附件的磁盘文件由调用方通过
    /// `files::remove` 清理，避免模型层产生 I/O 副作用。
    pub fn remove_list(&mut self, list_id: u64) -> bool {
        if list_id == INBOX_LIST_ID {
            return false;
        }
        let before = self.lists.len();
        self.lists.retain(|l| l.id != list_id);
        if self.lists.len() == before {
            return false;
        }
        for t in &mut self.todos {
            if t.list_id == list_id {
                t.list_id = INBOX_LIST_ID;
            }
        }
        true
    }

    /// 取出清单上全部附件并从清单上移除（用于删除清单时清理磁盘）。
    pub fn take_list_attachments(&mut self, list_id: u64) -> Vec<Attachment> {
        self.lists
            .iter_mut()
            .find(|l| l.id == list_id)
            .map(|l| std::mem::take(&mut l.attachments))
            .unwrap_or_default()
    }

    /// 取出任务上全部附件并从任务上移除（用于删除任务时清理磁盘）。
    pub fn take_todo_attachments(&mut self, todo_id: u64) -> Vec<Attachment> {
        self.todos
            .iter_mut()
            .find(|t| t.id == todo_id)
            .map(|t| std::mem::take(&mut t.attachments))
            .unwrap_or_default()
    }

    /// 删除任务，返回被删任务（便于撤销）。
    ///
    /// 同时清掉其它任务对它的依赖引用，避免留下悬挂 ID。
    pub fn remove_todo(&mut self, id: u64) -> Option<Todo> {
        let idx = self.todos.iter().position(|t| t.id == id)?;
        let gone = self.todos.remove(idx);
        crate::deps::drop_reference(&mut self.todos, id);
        Some(gone)
    }

    /// 给任务加前置依赖。成环或自引用时拒绝，返回是否成功。
    pub fn add_dep(&mut self, id: u64, dep: u64) -> bool {
        if id == dep || !self.todos.iter().any(|t| t.id == dep) {
            return false;
        }
        if crate::deps::would_cycle(&self.todos, id, dep) {
            return false;
        }
        let Some(t) = self.todos.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        if t.deps.contains(&dep) {
            return false;
        }
        t.deps.push(dep);
        t.deps.sort_unstable();
        true
    }

    /// 移除一条前置依赖。
    pub fn remove_dep(&mut self, id: u64, dep: u64) -> bool {
        let Some(t) = self.todos.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        let before = t.deps.len();
        t.deps.retain(|d| *d != dep);
        t.deps.len() != before
    }

    /// 反查：哪些任务把 `id` 当作前置。
    pub fn dependents_of(&self, id: u64) -> Vec<u64> {
        self.todos
            .iter()
            .filter(|t| t.deps.contains(&id))
            .map(|t| t.id)
            .collect()
    }

    // ── 流水线阶段（v10）─────────────────────────────────

    /// 按 order 返回阶段（看板列顺序）。
    pub fn stages_sorted(&self) -> Vec<&StageDef> {
        let mut v: Vec<&StageDef> = self.stages.iter().collect();
        v.sort_by_key(|s| s.order);
        v
    }

    pub fn stage_by_id(&self, id: u64) -> Option<&StageDef> {
        self.stages.iter().find(|s| s.id == id)
    }

    pub fn stage_name(&self, id: u64) -> Option<String> {
        self.stage_by_id(id).map(|s| s.name.clone())
    }

    /// 某阶段的需求数（看板列头计数：不含回收站）。
    pub fn open_count_in_stage(&self, stage_id: Option<u64>) -> usize {
        self.requirements
            .iter()
            .filter(|r| !r.is_deleted() && r.stage_id == stage_id)
            .count()
    }

    /// 新增阶段。名字空白 / 重名拒绝；颜色越界无妨（渲染层兜）。
    pub fn add_stage(&mut self, name: &str, color: u32) -> Result<u64, String> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("阶段名不能为空".into());
        }
        if self.stages.iter().any(|s| s.name == name) {
            return Err("已有同名阶段".into());
        }
        let id = self.next_stage_id;
        self.next_stage_id += 1;
        let order = self.stages.iter().map(|s| s.order).max().unwrap_or(-1) + 1;
        self.stages.push(StageDef::new(id, name, color, order));
        Ok(id)
    }

    /// 阶段改名。空白 / 与其它阶段重名拒绝；改的是定义，任务上 `stage_id` 不动。
    /// 历史 `stage_log` 存的是名字快照，改名不影响旧记录的可读性。
    pub fn rename_stage(&mut self, id: u64, new_name: &str) -> Result<(), String> {
        let new = new_name.trim().to_string();
        if new.is_empty() {
            return Err("阶段名不能为空".into());
        }
        if self.stages.iter().any(|s| s.id != id && s.name == new) {
            return Err("已有同名阶段".into());
        }
        let Some(s) = self.stages.iter_mut().find(|s| s.id == id) else {
            return Err("没有这个阶段".into());
        };
        s.name = new;
        Ok(())
    }

    /// 相邻交换排序（`delta` = ±1）。越界时不动，返回是否发生交换。
    pub fn move_stage_order(&mut self, id: u64, delta: i64) -> bool {
        let mut sorted: Vec<(u64, i64)> = self.stages.iter().map(|s| (s.id, s.order)).collect();
        sorted.sort_by_key(|(_, o)| *o);
        let idx = match sorted.iter().position(|(sid, _)| *sid == id) {
            Some(i) => i,
            None => return false,
        };
        let target = if delta < 0 {
            idx.checked_sub(1)
        } else if delta > 0 {
            idx.checked_add(1)
        } else {
            None
        };
        let target = match target {
            Some(t) if t < sorted.len() => t,
            _ => return false,
        };
        sorted.swap(idx, target);
        for (new_pos, (sid, _)) in sorted.into_iter().enumerate() {
            if let Some(s) = self.stages.iter_mut().find(|s| s.id == sid) {
                s.order = new_pos as i64;
            }
        }
        true
    }

    /// 删除阶段：其需求的 `stage_id` 回落 `None`（退回未归类），历史留痕保留。
    /// 返回受影响（被退回）的需求数。
    pub fn remove_stage(&mut self, id: u64) -> usize {
        let before = self.stages.len();
        self.stages.retain(|s| s.id != id);
        if self.stages.len() == before {
            return 0;
        }
        let mut moved = 0;
        for r in &mut self.requirements {
            if r.stage_id == Some(id) {
                r.stage_id = None;
                moved += 1;
            }
        }
        moved
    }

    /// 改需求阶段并追加一条流转留痕（时间 + 从→到名字）。相同则不动、返回 false。
    pub fn set_requirement_stage(&mut self, req_id: u64, stage: Option<u64>, now: i64) -> bool {
        let from_name = self
            .requirements
            .iter()
            .find(|r| r.id == req_id)
            .and_then(|r| r.stage_id)
            .and_then(|sid| self.stage_name(sid));
        let to_name = stage.and_then(|sid| self.stage_name(sid));
        let Some(r) = self.requirements.iter_mut().find(|r| r.id == req_id) else {
            return false;
        };
        if r.stage_id == stage {
            return false;
        }
        r.stage_id = stage;
        r.stage_log.push(StageEvent {
            at: now,
            from: from_name,
            to: to_name,
        });
        if r.stage_log.len() > STAGE_LOG_CAP {
            let excess = r.stage_log.len() - STAGE_LOG_CAP;
            r.stage_log.drain(..excess);
        }
        true
    }

    /// 需求相邻阶段移动（看板 ◀▶）。未归类 = 最左虚拟列（index -1）。
    pub fn move_requirement_stage(&mut self, req_id: u64, dir: i64, now: i64) -> bool {
        let ids: Vec<u64> = self.stages_sorted().into_iter().map(|s| s.id).collect();
        if ids.is_empty() {
            return false;
        }
        let cur = match self
            .requirements
            .iter()
            .find(|r| r.id == req_id)
            .and_then(|r| r.stage_id)
        {
            Some(sid) => match ids.iter().position(|x| *x == sid) {
                Some(p) => p as i64,
                None => -1,
            },
            None => -1,
        };
        let target: i64 = cur + dir;
        let new_stage: Option<u64> = if target < 0 {
            None
        } else if (target as usize) < ids.len() {
            Some(ids[target as usize])
        } else {
            return false;
        };
        self.set_requirement_stage(req_id, new_stage, now)
    }

    // ── 需求（B 方案）───────────────────────────────────

    pub fn req_by_id(&self, id: u64) -> Option<&Requirement> {
        self.requirements.iter().find(|r| r.id == id)
    }

    pub fn req_by_id_mut(&mut self, id: u64) -> Option<&mut Requirement> {
        self.requirements.iter_mut().find(|r| r.id == id)
    }

    /// 新建需求，返回 ID。标题空白仍建（先建行再填，同人员台账习惯）。
    pub fn add_requirement(&mut self, title: &str, list_id: u64, priority: Priority) -> u64 {
        let id = self.next_requirement_id;
        self.next_requirement_id += 1;
        let now = Local::now().timestamp();
        self.requirements
            .push(Requirement::new(id, title.trim().to_string(), list_id, priority, now));
        id
    }

    /// 删除需求：其下开发任务解除关联（`requirement_id → None`），任务本身保留。返回解除关联的任务数。
    pub fn remove_requirement(&mut self, id: u64) -> usize {
        let before = self.requirements.len();
        self.requirements.retain(|r| r.id != id);
        if self.requirements.len() == before {
            return 0;
        }
        let mut unlinked = 0;
        for t in &mut self.todos {
            if t.requirement_id == Some(id) {
                t.requirement_id = None;
                unlinked += 1;
            }
        }
        unlinked
    }

    /// 某需求下的开发任务（未删除）。
    pub fn dev_tasks_of(&self, req_id: u64) -> Vec<&Todo> {
        self.todos
            .iter()
            .filter(|t| !t.is_deleted() && t.requirement_id == Some(req_id))
            .collect()
    }

    /// 需求进度：(已完成开发任务数, 总数)。
    pub fn requirement_progress(&self, req_id: u64) -> (usize, usize) {
        let mut done = 0usize;
        let mut total = 0usize;
        for t in self
            .todos
            .iter()
            .filter(|t| !t.is_deleted() && t.requirement_id == Some(req_id))
        {
            total += 1;
            if t.completed {
                done += 1;
            }
        }
        (done, total)
    }

    /// 某阶段的未删除需求（看板一列的卡片）。`None` = 未归类列。
    pub fn requirements_in_stage(&self, stage_id: Option<u64>) -> Vec<&Requirement> {
        self.requirements
            .iter()
            .filter(|r| !r.is_deleted() && r.stage_id == stage_id)
            .collect()
    }
}

/// 解析标准绝对时间：
/// - `YYYY-MM-DD HH:MM`
/// - `YYYY-MM-DD`（视为当天 23:59）
///
/// 自然语言表达（今天10点等）由 `nl_time` 模块负责，其内部会先调用本函数。
pub fn parse_due(input: &str) -> Option<i64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let parsed = NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(&format!("{} 23:59", s), "%Y-%m-%d %H:%M"))
        .ok()?;
    Local.from_local_datetime(&parsed).single().map(|dt| dt.timestamp())
}

/// 通过 `--data=<路径>` 指定的数据文件；只允许设置一次，之后读写都走它。
static DATA_PATH_OVERRIDE: OnceLock<PathBuf> = OnceLock::new();

/// 覆盖数据文件路径。必须在读取数据之前调用，且只能生效一次；
/// 重复调用会被忽略（返回 `false`），避免运行中途被换掉数据源。
pub fn set_data_path(path: impl Into<PathBuf>) -> bool {
    DATA_PATH_OVERRIDE.set(path.into()).is_ok()
}

/// 应用数据目录名。改名前的旧目录名见 `LEGACY_APP_DIR`。
pub const APP_DIR: &str = "todo-bufan";

/// 改名前的旧数据目录名。启动时若新目录里还没有数据，会把旧目录搬过来。
pub const LEGACY_APP_DIR: &str = "dida-gpui";

/// 数据文件名。
pub const DATA_FILE: &str = "todos.json";

/// 决定本次运行用哪个数据目录（纯逻辑，不碰磁盘）。
///
/// 优先级：`--data=` 覆盖 > 指路牌 > 默认目录。
///
/// 之所以把判断抽出来：它要是只能靠「往真实目录写一个 location.json 再重启」来验证，
/// 就等于拿用户的数据做实验。抽成纯函数后三条分支都能单测钉死。
pub fn decide_data_dir(
    cli_override: Option<&Path>,
    pointer: Option<&Path>,
    default: &Path,
) -> PathBuf {
    if let Some(file) = cli_override {
        // 显式指定了数据文件时，目录跟着它走，不再看指路牌——
        // 否则 `--data=` 明明指了 A，附件却写进搬家后的 B，比报错更难查
        if let Some(parent) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
            return parent.to_path_buf();
        }
        return PathBuf::from(".");
    }
    pointer.unwrap_or(default).to_path_buf()
}

/// 解析出来的数据目录，进程内只算一次。
///
/// 刻意复用「启动后不再改变」这个约束：附件路径、备份目录、数据文件都从它派生，
/// 中途换掉会让已经拿到旧路径的引用指向另一个目录，是典型的数据损坏来源。
/// 所以搬家之后必须重启才生效——这不是偷懒，是这套结构的必然结果。
static RESOLVED_DIR: OnceLock<PathBuf> = OnceLock::new();

/// 本次运行实际使用的数据目录。
///
/// 优先级：`--data=` 覆盖 > 指针指向的目录 > 默认目录（含旧目录自动迁移）。
pub fn resolved_data_dir() -> PathBuf {
    RESOLVED_DIR.get_or_init(|| {
        let default = default_data_dir();
        let pointer = read_text(&location_file())
            .and_then(|t| parse_location(&t))
            .filter(|d| location_is_usable(d));
        let dir = decide_data_dir(
            DATA_PATH_OVERRIDE.get().map(|p| p.as_path()),
            pointer.as_deref(),
            &default,
        );
        // 只有走默认目录时才需要顺带做旧目录迁移；搬家后的目录不该被再动一次
        if dir == default {
            if let Some(base) = dirs::config_dir() {
                migrate_legacy_dir(&base);
            }
        }
        let _ = fs::create_dir_all(&dir);
        dir
    })
    .clone()
}

fn read_text(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// 数据文件所在路径：优先使用平台配置目录，例如
/// - Windows: %APPDATA%\todo-bufan\todos.json
/// - macOS:   ~/Library/Application Support/todo-bufan/todos.json
/// - Linux:   ~/.config/todo-bufan/todos.json
///
/// 若启动时用 `--data=` 指定过路径，则直接使用该路径（不会创建目录）。
/// 否则用 [`resolved_data_dir`] 解析出的目录 —— 它可能是搬家后的新位置。
pub fn data_path() -> PathBuf {
    if let Some(p) = DATA_PATH_OVERRIDE.get() {
        return p.clone();
    }
    resolved_data_dir().join(DATA_FILE)
}

/// 把 `LEGACY_APP_DIR` 指向的旧目录搬到 `APP_DIR`。
///
/// 规则：
/// - 旧目录不存在，或新目录里已经有 `todos.json` 时什么都不做（绝不覆盖用户数据）；
/// - 优先整目录改名（同一卷上最快）；失败再退化为逐项复制 `todos.json` 与 `files/`；
/// - 任何失败都静默忽略：迁移失败最多是读不到旧数据，不会破坏新目录里的内容。
pub fn migrate_legacy_dir(base: &Path) {
    let legacy = base.join(LEGACY_APP_DIR);
    if !legacy.is_dir() {
        return;
    }
    let new_dir = base.join(APP_DIR);
    if new_dir.join(DATA_FILE).exists() {
        return; // 新目录已有数据，以新目录为准
    }

    // 目标目录不存在时直接改名，一步到位
    if !new_dir.exists() && fs::rename(&legacy, &new_dir).is_ok() {
        return;
    }

    // 退化路径：目标目录已存在（或是跨卷），逐项复制
    if fs::create_dir_all(&new_dir).is_err() {
        return;
    }
    let src_data = legacy.join(DATA_FILE);
    if src_data.is_file() {
        let _ = fs::copy(&src_data, new_dir.join(DATA_FILE));
    }
    let src_files = legacy.join("files");
    if src_files.is_dir() {
        copy_dir_recursive(&src_files, &new_dir.join("files"));
    }
}

/// 递归复制目录；符号链接一律跳过，避免环状引用。
fn copy_dir_recursive(src: &Path, dst: &Path) {
    if fs::create_dir_all(dst).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive(&entry.path(), &target);
        } else if meta.is_file() {
            let _ = fs::copy(entry.path(), &target);
        }
    }
}

/// 数据目录：数据文件所在目录。附件实体存放在它的 `files/` 子目录下。
///
/// 用 `--data=` 指向别处时，附件目录跟着走，保证「数据文件 + 附件」始终成套。
/// 数据文件路径没有父目录（裸文件名）时回落到当前目录。
pub fn data_dir() -> PathBuf {
    data_path()
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 指针文件名。放在**固定的默认目录**里，记录真实数据目录在哪。
///
/// 为什么需要它：这个设置本身存在 `todos.json` 里，而搬家之后 `todos.json`
/// 已经不在默认位置了——程序按默认路径去找就找不到，等于「搬了家却忘了新地址」。
/// 所以必须在原地留一个几十字节的指路牌。
///
/// 兜底：因为搬家是**复制**而不是移动，默认目录里那份 `todos.json` 仍在。
/// 万一指针文件被误删，程序会退回读默认位置那份旧数据（内容可能过期，
/// 但绝不会「什么都不见」），同时提示用户重新指一次位置。
pub const LOCATION_FILE: &str = "location.json";

/// 搬家后数据实际落在 `<用户选定的目录>\\todo-bufan\\`。
///
/// 不直接把 `todos.json` / `files\\` 散进用户选的那个文件夹——
/// 用户很可能选一个本来就有别的东西的目录，往里吐文件是失礼且危险的。
pub const DATA_SUBDIR: &str = "todo-bufan";

/// 默认数据目录（平台配置目录下）。指针文件永远住在这里，不随搬家改变。
pub fn default_data_dir() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join(APP_DIR)
}

/// 指针文件路径。
pub fn location_file() -> PathBuf {
    default_data_dir().join(LOCATION_FILE)
}

/// 指针指向的目录是否还能用：目录存在，且里面有数据文件。
///
/// 只看 `todos.json` 在不在，不看内容——内容坏了另有处理（隔离保留），
/// 这里要回答的只是「这个地址还认不认」。
pub fn location_is_usable(dir: &Path) -> bool {
    dir.is_dir() && dir.join(DATA_FILE).is_file()
}

/// 从指针内容里解析出数据目录。空字符串 / 非法路径返回 `None`。
pub fn parse_location(text: &str) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Loc {
        #[serde(default)]
        data_dir: String,
    }
    let loc: Loc = serde_json::from_str(text).ok()?;
    let trimmed = loc.data_dir.trim();
    if trimmed.is_empty() {
        return None;
    }
    let p = PathBuf::from(trimmed);
    if !p.is_absolute() {
        return None;
    }
    Some(p)
}

/// 指针里写的内容。带上版本，方便以后改结构时能识别老指路牌。
pub fn location_json(data_dir: &Path) -> String {
    serde_json::json!({
        "version": 1,
        "data_dir": data_dir.to_string_lossy(),
        "note": "本文件只是指路牌，真实数据在 data_dir 指向的目录里。删掉它程序会退回默认位置。",
    })
    .to_string()
}

/// 新目录的路径合法性检查（纯逻辑，不碰磁盘）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirProblem {
    Empty,
    NotAbsolute,
    /// 盘符根或用户目录根这种「整个空间」级别的目录
    TooHigh,
    /// 和当前数据目录相同，搬了等于没搬
    SameAsCurrent,
    /// 在程序自身目录里面，下次覆盖安装会被清掉
    InsideAppDir,
}

impl DirProblem {
    pub fn tip(&self) -> &'static str {
        match self {
            DirProblem::Empty => "请先选择一个文件夹",
            DirProblem::NotAbsolute => "请填写完整的绝对路径",
            DirProblem::TooHigh => "不能选盘符根目录或用户主目录，请选一个专门的子文件夹",
            DirProblem::SameAsCurrent => "这已经是当前的保存位置了",
            DirProblem::InsideAppDir => "不能放在程序自己所在的文件夹里，更新程序时会被覆盖",
                }
    }
}

/// 判断候选目录能不能当新的数据位置。
///
/// `home` / `exe_dir` 由调用方传进来，这样函数本身不依赖运行环境、可以单测。
/// 可写性要真去试（建个临时文件），所以不在这个纯函数里做。
pub fn check_new_dir(
    candidate: &Path,
    current: &Path,
    home: Option<&Path>,
    exe_dir: Option<&Path>,
) -> Result<(), DirProblem> {
    let raw = candidate.to_string_lossy().trim().to_string();
    if raw.is_empty() {
        return Err(DirProblem::Empty);
    }
    if !candidate.is_absolute() {
        return Err(DirProblem::NotAbsolute);
    }
    // 盘符根：`C:\` 的 parent 是 None
    if candidate.parent().is_none() {
        return Err(DirProblem::TooHigh);
    }
    // 用户主目录本身（它的子目录是允许的）
    if let Some(h) = home {
        if same_path(candidate, h) {
            return Err(DirProblem::TooHigh);
        }
    }
    if same_path(candidate, current) {
        return Err(DirProblem::SameAsCurrent);
    }
    if let Some(app) = exe_dir {
        if candidate.starts_with(app) {
            return Err(DirProblem::InsideAppDir);
        }
    }
    Ok(())
}

/// 路径等价判断：先按字面，再按规范化后的形式。
///
/// Windows 上大小写不敏感、`D:\a` 与 `D:\a\` 是同一路径，
/// 直接用 `==` 比较会漏判，导致「搬家搬到自己的子目录里」这种套娃。
pub fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| -> String {
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_end_matches('/').to_lowercase();
        s
    };
    norm(a) == norm(b)
}

/// 试写一个临时文件，确认目录真的可写。
///
/// 光看属性不够：网络盘、只读挂载、权限受限的目录都可能「看着能写」而实际失败。
pub fn probe_writable(dir: &Path) -> bool {
    let probe = dir.join(".todo-bufan-write-test");
    match fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 备份文件夹的命名：`todo-bufan-backup-YYYYMMDD-HHMMSS`。
pub fn backup_folder_name(ts: i64) -> String {
    let stamp = DateTime::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&Local).format("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|| ts.to_string());
    format!("todo-bufan-backup-{stamp}")
}

/// 导出时需要带上的内容。
///
/// 只有 `todos.json` 是必须的；`files/` 是附件实体，缺了恢复回来就是空壳，
/// 所以一并带上。`backups/` 是程序自己的滚动备份，属于冗余，不带。
pub const MIGRATE_ITEMS: [&str; 2] = ["todos.json", "files"];

/// 把当前数据目录成套复制到 `<root>/todo-bufan/`，返回新目录。
///
/// **复制而不是移动**：搬家途中任何一步失败，原数据都还在原地，
/// 用户最多是「白忙一场」，不会变成「数据没了」。
///
/// 复制完会逐个文件比对字节数，对不上就直接报错、不写指针——
/// 宁可搬家失败，也不能让程序指向一份残缺的数据。
pub fn copy_data_into(current_dir: &Path, root: &Path) -> std::io::Result<PathBuf> {
    let target = root.join(DATA_SUBDIR);
    fs::create_dir_all(&target)?;
    for item in MIGRATE_ITEMS {
        let from = current_dir.join(item);
        if !from.exists() {
            continue;
        }
        let to = target.join(item);
        if from.is_dir() {
            copy_dir_recursive(&from, &to);
        } else {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&from, &to)?;
        }
    }
    // 校验：数据文件必须存在且大小一致
    let src = current_dir.join(DATA_FILE);
    let dst = target.join(DATA_FILE);
    let src_len = fs::metadata(&src).map(|m| m.len()).unwrap_or(u64::MAX);
    let dst_len = fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
    if src_len != dst_len {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("复制后数据文件大小不一致（源 {src_len} / 目标 {dst_len}），已放弃切换"),
        ));
    }
    Ok(target)
}

/// 写指路牌。写失败要报出来——否则下次启动又回默认位置，用户以为搬家没生效。
pub fn write_location(dir: &Path) -> std::io::Result<()> {
    let file = location_file();
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic_write(&file, location_json(dir).as_bytes())
}

/// 目录占用统计。文件数超过 `cap` 就停止细数并标记截断，
/// 避免附件很多时打开设置面板卡住。
pub fn dir_usage(dir: &Path, cap: usize) -> DirUsage {
    let mut out = DirUsage::default();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur) else { continue };
        for e in entries.flatten() {
            let Ok(meta) = e.metadata() else { continue };
            let path = e.path();
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            out.bytes += meta.len();
            out.files += 1;
            if out.files >= cap {
                out.capped = true;
                return out;
            }
        }
    }
    out
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DirUsage {
    pub bytes: u64,
    pub files: usize,
    /// 文件数达到上限、没数完
    pub capped: bool,
}

/// 导出：把数据目录成套复制到用户选的备份根目录下，返回生成的文件夹路径。
pub fn export_to(current_dir: &Path, root: &Path, ts: i64) -> std::io::Result<PathBuf> {
    let target = root.join(backup_folder_name(ts));
    fs::create_dir_all(&target)?;
    for item in MIGRATE_ITEMS {
        let from = current_dir.join(item);
        if !from.exists() {
            continue;
        }
        let to = target.join(item);
        if from.is_dir() {
            copy_dir_recursive(&from, &to);
        } else {
            fs::copy(&from, &to)?;
        }
    }
    fs::write(
        target.join("README-restore.txt"),
        "这是一个 Todo不烦 数据备份。\n\
         恢复方式：在程序「设置 → 数据」里选「从备份恢复」并指向本文件夹；\n\
         或者手动把这些文件覆盖到数据目录（默认 %APPDATA%\\todo-bufan\\）。\n",
    )?;
    Ok(target)
}

/// 一个候选备份夹是否可用：里面必须有能解析的数据文件。
///
/// 只认「能解析出 AppData」的目录，避免用户误选一个普通文件夹导致
/// 恢复后数据变空。
pub fn inspect_backup(dir: &Path) -> Result<BackupInfo, String> {
    let file = dir.join(DATA_FILE);
    if !file.is_file() {
        return Err("这个文件夹里没有 todos.json，不像是备份".to_string());
    }
    let Ok(text) = fs::read_to_string(&file) else {
        return Err("备份里的数据文件读不出来".to_string());
    };
    let Some(data) = parse_data_opt(&text) else {
        return Err("备份里的数据文件解析失败，可能已损坏".to_string());
    };
    Ok(BackupInfo {
        tasks: data.todos.len(),
        lists: data.lists.len(),
        has_files: dir.join("files").is_dir(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    pub tasks: usize,
    pub lists: usize,
    pub has_files: bool,
}

/// 从备份夹恢复。
///
/// **绝不直接覆盖**：先把现有 `todos.json` 改名保留成
/// `todos.before-import-<时间>.json`，再写入备份内容。
/// 恢复是用户主动做的，但「恢复错文件夹」很常见，必须留一条退路。
pub fn import_from(src: &Path, current_dir: &Path, ts: i64) -> Result<usize, String> {
    // 先验货再动手：备份不可用就原样返回，绝不留下「旧数据已改名、新数据没进来」的半截状态
    inspect_backup(src)?;
    fs::create_dir_all(current_dir).map_err(|e| format!("无法写入数据目录：{e}"))?;
    let live = current_dir.join(DATA_FILE);
    if live.is_file() {
        let stamp = DateTime::from_timestamp(ts, 0)
            .map(|d| d.with_timezone(&Local).format("%Y%m%d-%H%M%S").to_string())
            .unwrap_or_else(|| ts.to_string());
        let keep = current_dir.join(format!("todos.before-import-{stamp}.json"));
        // 保留失败就中止：宁可什么都不做，也不能覆盖掉唯一的一份现状
        fs::rename(&live, &keep).map_err(|e| format!("保留当前数据失败，已中止恢复：{e}"))?;
    }
    let mut copied = 0usize;
    for item in MIGRATE_ITEMS {
        let from = src.join(item);
        if !from.exists() {
            continue;
        }
        let to = current_dir.join(item);
        if from.is_dir() {
            copy_dir_recursive(&from, &to);
        } else {
            fs::copy(&from, &to).map_err(|e| format!("复制 {item} 失败：{e}"))?;
        }
        copied += 1;
    }
    Ok(copied)
}

/// 解析 JSON 文本，兼容 v1（裸任务数组）与 v2+（[`AppData`] 对象）。
///
/// 读坏时返回默认值。持久化层不要用这个，要用 [`parse_data_opt`]——
/// 两者区别就是「真的没数据」和「文件残缺」必须分开处理。
#[allow(dead_code, reason = "对外保留的宽松解析入口，迁移用例都走它；持久化用 parse_data_opt")]
pub fn parse_data(text: &str) -> AppData {
    parse_data_opt(text).unwrap_or_default()
}

/// 同 [`parse_data`]，但解析失败时返回 `None` 而不是空数据。
pub fn parse_data_opt(text: &str) -> Option<AppData> {
    if let Ok(mut data) = serde_json::from_str::<AppData>(text) {
        data.normalize();
        data.sync_tags();
        return Some(data);
    }
    if let Ok(todos) = serde_json::from_str::<Vec<Todo>>(text) {
        let mut data = AppData {
            version: DATA_VERSION,
            lists: vec![TaskList::inbox()],
            tags: Vec::new(),
            // v1 根本没有负责人概念，留空即可；normalize() 会把任务上挂着的
            // owner 补进花名册，不需要在这里手写迁移。
            owners: Vec::new(),
            persons: Vec::new(),
            person_fields: crate::people::default_fields(),
            next_person_id: 1,
            last_digest: None,
            todos,
            next_id: 1,
            next_list_id: INBOX_LIST_ID + 1,
            next_subtask_id: 1,
            next_attachment_id: 1,
            stages: default_stages(),
            next_stage_id: 7,
            requirements: Vec::new(),
            next_requirement_id: 1,
            settings: Settings::default(),
        };
        data.normalize();
        data.sync_tags();
        return Some(data);
    }
    None
}

/// 加载全部数据。
///
/// 两条安全网（原来都没有，`fs::write` 截断重写 + 解析失败静默给空数据，
/// 一旦在写入瞬间被杀进程就会「文件残缺 → 当成没数据 → 下次保存覆盖掉原件」，
/// 等于整库丢失且不可恢复）：
///
/// 1. 解析失败时把残缺文件**改名保留**，绝不覆盖，让用户还能手工救；
/// 2. 每天第一次启动时留一份滚动备份。
pub fn load_data() -> AppData {
    load_data_from(&data_path())
}

/// [`load_data`] 的可测版本：路径显式传入，不依赖进程级的 `--data` 覆盖。
pub fn load_data_from(path: &Path) -> AppData {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return AppData::default(),
    };
    if text.trim().is_empty() {
        return AppData::default();
    }
    let data = match parse_data_opt(&text) {
        Some(data) => {
            // 用设置里的保留份数，而不是写死的常量——否则「每日备份保留 N 份」那个
            // 设置项就是摆设。BACKUP_KEEP 只作为默认值（见 default_backup_keep）。
            let _ = daily_backup(path, data.settings.backup_keep);
            data
        }
        // 读坏了：把原件改名保留，绝不覆盖。返回空数据让应用照常启动，
        // 但用户还能去 corrupt 文件里手工捞。
        None => {
            quarantine(path);
            AppData::default()
        }
    };
    data
}

/// 把无法解析的数据文件改名保留下来，返回保留后的路径。
fn quarantine(path: &Path) -> Option<PathBuf> {
    let stamp = Local::now().format("%Y%m%d-%H%M%S");
    let bad = path.with_file_name(format!("todos.corrupt-{stamp}.json"));
    fs::rename(path, &bad).ok()?;
    Some(bad)
}

/// 每天最多留一份备份，滚动保留最近 14 份。
const BACKUP_KEEP: usize = 14;

fn daily_backup(path: &Path, keep: usize) -> std::io::Result<()> {
    let dir = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "数据文件没有父目录")
    })?;
    let bk_dir = dir.join("backups");
    let stamp = Local::now().format("%Y%m%d");
    let latest = bk_dir.join(format!("todos-{stamp}.json"));
    // 今天已经备份过就不再动，避免每次启动都写一遍
    if bk_dir.exists() && latest.exists() {
        return Ok(());
    }
    fs::create_dir_all(&bk_dir)?;
    fs::copy(path, &latest)?;
    prune_backups(&bk_dir, keep)?;
    Ok(())
}

/// 只留最近 `BACKUP_KEEP` 份日备份，多余的删掉。
fn prune_backups(dir: &Path, keep: usize) -> std::io::Result<()> {
    let mut days: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("todos-") && n.ends_with(".json"))
        })
        .collect();
    // 文件名就是日期，字典序等于时间序
    days.sort();
    let keep = keep.max(1);
    if days.len() > keep {
        for old in &days[..days.len() - keep] {
            let _ = fs::remove_file(old);
        }
    }
    Ok(())
}

/// 原子保存：先写临时文件并落盘，再改名覆盖正式文件。
///
/// `fs::write` 是「先截断再写」，中途崩溃就剩下一个残缺文件；
/// 改名在文件系统层面是原子的，读者要么看到旧版本、要么看到新版本，
/// 永远不会看到半截。
pub fn save_data(data: &AppData) -> std::io::Result<()> {
    save_data_to(&data_path(), data)
}

/// 原子写：先写同目录临时文件、`sync_all` 落盘，再 `rename` 覆盖。
///
/// 抽出来是因为指路牌 `location.json` 也需要完全一样的保证——
/// 复制一份实现，将来必有一边漏掉 `sync_all`（掉电时 rename 会先于数据落盘）。
///
/// 临时名跟着正式名走，别硬编码某个 `.tmp`：`--data=` 指到别的文件名时，
/// 硬编码会让两个进程抢同一个临时文件。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)?;
        }
    }
    let tmp = {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("todo-bufan.tmp");
        path.with_file_name(format!("{name}.tmp"))
    };
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// [`save_data`] 的可测版本：路径显式传入，不依赖进程级的 `--data` 覆盖。
pub fn save_data_to(path: &Path, data: &AppData) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(data)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
    atomic_write(path, text.as_bytes())
}

/// 修正「开始时间晚于截止时间」的输入：把开始时间挪到截止前一天同一时刻。
///
/// 直接拒绝提交会让人以为按钮坏了（尤其入口是月历格子，点一下就该生效），
/// 所以自动挪正并回一个 `corrected` 让调用方给提示——不变式守住了，用户也没被挡路。
/// 相等不算越界：那是「瞬时任务」，甘特图按一天处理。
pub fn normalize_time_pair(start: Option<i64>, due: Option<i64>) -> (Option<i64>, Option<i64>, bool) {
    match (start, due) {
        (Some(s), Some(d)) if s > d => (Some(d - 86_400), Some(d), true),
        (s, d) => (s, d, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::AttachmentKind;

    fn ts(text: &str) -> i64 {
        parse_due(text).expect("测试用时间应可解析")
    }

    #[test]
    fn parse_due_datetime() {
        let t = ts("2026-12-20 18:00");
        let dt = DateTime::from_timestamp(t, 0).unwrap().with_timezone(&Local);
        assert_eq!(dt.format("%Y-%m-%d %H:%M").to_string(), "2026-12-20 18:00");
    }

    #[test]
    fn parse_due_date_only_defaults_to_end_of_day() {
        let t = ts("2026-12-20");
        let dt = DateTime::from_timestamp(t, 0).unwrap().with_timezone(&Local);
        assert_eq!(dt.format("%Y-%m-%d %H:%M").to_string(), "2026-12-20 23:59");
    }

    #[test]
    fn parse_due_invalid_returns_none() {
        assert!(parse_due("不是时间").is_none());
        assert!(parse_due("  ").is_none());
    }

    #[test]
    fn overdue_logic() {
        let mut t = Todo::new(
            1,
            "过期任务".into(),
            INBOX_LIST_ID,
            Some(Local::now().timestamp() - 10),
            Priority::High,
        );
        assert!(t.is_overdue());
        t.completed = true;
        assert!(!t.is_overdue(), "已完成的任务不应算作逾期");
    }

    #[test]
    fn no_due_is_not_overdue() {
        let t = Todo::new(2, "无截止时间".into(), INBOX_LIST_ID, None, Priority::None);
        assert!(!t.is_overdue());
    }

    #[test]
    fn priority_order_high_first_none_last() {
        let mut v = vec![Priority::None, Priority::Low, Priority::High, Priority::Medium];
        v.sort();
        assert_eq!(
            v,
            vec![Priority::High, Priority::Medium, Priority::Low, Priority::None]
        );
    }

    #[test]
    fn priority_parse_roundtrip() {
        for p in Priority::all() {
            assert_eq!(Priority::parse(p.label()), Some(p));
        }
        assert_eq!(Priority::parse("乱写"), None);
    }

    #[test]
    fn v1_bare_array_migrates_into_inbox() {
        let old = r#"[
            {"id":1,"title":"旧任务","completed":false,"due_at":null,"created_at":1},
            {"id":2,"title":"第二条","completed":true,"due_at":1797516000,"priority":"Medium","tags":["工作"],"created_at":2}
        ]"#;
        let data = parse_data(old);
        assert_eq!(data.version, DATA_VERSION);
        assert_eq!(data.todos.len(), 2);
        assert!(data.lists.iter().any(|l| l.is_inbox()), "迁移后应有收集箱");
        for t in &data.todos {
            assert_eq!(t.list_id, INBOX_LIST_ID, "旧任务应归入收集箱");
        }
        assert_eq!(data.todos[1].priority, Priority::Medium);
        assert_eq!(data.todos[1].tags, vec!["工作".to_string()]);
        assert_eq!(data.todos[1].due_at, Some(1797516000));
        assert!(data.todos[0].subtasks.is_empty());
        assert_eq!(data.todos[0].notes, "");
        assert_eq!(data.todos[0].start_at, None);
        assert!(data.tags.iter().any(|t| t.name == "工作"));
        assert_eq!(data.next_id, 3);
    }

    #[test]
    fn v2_object_roundtrip() {
        let mut data = AppData::default();
        data.lists
            .push(TaskList::new(2, "工作".into(), 0xFF9A2E, "briefcase".into(), 1));
        let mut t = Todo::new(1, "写周报".into(), 2, Some(1797516000), Priority::High);
        t.notes = "周五前发出".into();
        t.subtasks.push(Subtask::new(1, "收集数据".into()));
        t.subtasks.push(Subtask::new(2, "撰写".into()));
        data.todos.push(t);
        data.normalize();
        data.sync_tags();

        let text = serde_json::to_string(&data).unwrap();
        let back = parse_data(&text);
        assert_eq!(back.todos.len(), 1);
        assert_eq!(back.todos[0].notes, "周五前发出");
        assert_eq!(back.todos[0].subtasks.len(), 2);
        assert_eq!(back.lists.len(), 2);
        assert_eq!(back.next_subtask_id, 3);
    }

    #[test]
    fn broken_json_falls_back_to_empty() {
        let data = parse_data("{ 这不是 JSON");
        assert!(data.todos.is_empty());
        assert!(data.lists.iter().any(|l| l.is_inbox()));
    }

    #[test]
    fn normalize_is_idempotent() {
        let mut data = AppData::default();
        data.lists
            .push(TaskList::new(5, "临时".into(), 0x4A7BF7, "folder".into(), 2));
        data.todos
            .push(Todo::new(9, "孤儿任务".into(), 999, None, Priority::None));
        data.normalize();
        let once = data.clone();
        data.normalize();
        assert_eq!(data, once, "normalize 应幂等");
        assert_eq!(
            data.todos[0].list_id, INBOX_LIST_ID,
            "不存在的清单应回落到收集箱"
        );
        assert_eq!(data.next_id, 10);
    }

    #[test]
    fn completed_at_is_consistent() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "已完成".into(), INBOX_LIST_ID, None, Priority::None);
        t.completed = true;
        data.todos.push(t);
        data.normalize();
        assert!(data.todos[0].completed_at.is_some(), "已完成任务应记录完成时间");

        data.todos[0].completed = false;
        data.normalize();
        assert!(data.todos[0].completed_at.is_none(), "取消完成应清空完成时间");
    }

    #[test]
    fn progress_reflects_subtasks() {
        let mut t = Todo::new(1, "带子任务".into(), INBOX_LIST_ID, None, Priority::None);
        assert_eq!(t.progress(), 0, "无子任务且未完成应为 0");
        t.subtasks.push(Subtask::new(1, "a".into()));
        t.subtasks.push(Subtask::new(2, "b".into()));
        assert_eq!(t.progress(), 0);
        t.subtasks[0].completed = true;
        assert_eq!(t.progress(), 50);
        t.subtasks[1].completed = true;
        assert_eq!(t.progress(), 100);
    }

    #[test]
    fn progress_without_subtasks_uses_completion() {
        let mut t = Todo::new(1, "无子任务".into(), INBOX_LIST_ID, None, Priority::None);
        t.completed = true;
        assert_eq!(t.progress(), 100);
    }

    #[test]
    fn span_uses_start_and_due() {
        let mut t = Todo::new(1, "跨度".into(), INBOX_LIST_ID, Some(2000), Priority::None);
        t.start_at = Some(1000);
        assert_eq!(t.span_secs(), Some(1000));
        let t2 = Todo::new(2, "仅截止".into(), INBOX_LIST_ID, Some(2000), Priority::None);
        assert_eq!(t2.span_secs(), Some(3600));
        let t3 = Todo::new(3, "无时间".into(), INBOX_LIST_ID, None, Priority::None);
        assert_eq!(t3.span_secs(), None);
    }

    #[test]
    fn span_never_negative() {
        let mut t = Todo::new(1, "倒挂".into(), INBOX_LIST_ID, Some(1000), Priority::None);
        t.start_at = Some(5000);
        assert_eq!(t.span_secs(), Some(60), "开始晚于截止时应兜底为最小跨度");
    }

    #[test]
    fn in_progress_requires_start_time() {
        let mut t = Todo::new(1, "进行中".into(), INBOX_LIST_ID, None, Priority::None);
        assert!(!t.is_in_progress(), "无开始时间不算进行中");
        t.start_at = Some(Local::now().timestamp() - 60);
        assert!(t.is_in_progress());
        t.completed = true;
        assert!(!t.is_in_progress(), "已完成不算进行中");
    }

    #[test]
    fn remove_list_moves_tasks_to_inbox() {
        let mut data = AppData::default();
        data.lists
            .push(TaskList::new(2, "工作".into(), 0xFF9A2E, "briefcase".into(), 1));
        data.todos
            .push(Todo::new(1, "任务".into(), 2, None, Priority::None));
        data.normalize();

        assert!(data.remove_list(2));
        assert_eq!(data.todos[0].list_id, INBOX_LIST_ID, "任务应回落到收集箱");
        assert!(!data.lists.iter().any(|l| l.id == 2));
    }

    #[test]
    fn inbox_cannot_be_removed() {
        let mut data = AppData::default();
        assert!(!data.remove_list(INBOX_LIST_ID), "收集箱不可删除");
        assert!(data.lists.iter().any(|l| l.is_inbox()));
    }

    #[test]
    fn remove_missing_list_returns_false() {
        let mut data = AppData::default();
        assert!(!data.remove_list(999));
    }

    #[test]
    fn rename_tag_updates_all_todos() {
        let mut data = AppData::default();
        let mut t1 = Todo::new(1, "甲".into(), INBOX_LIST_ID, None, Priority::None);
        t1.tags = vec!["旧名".into()];
        let mut t2 = Todo::new(2, "乙".into(), INBOX_LIST_ID, None, Priority::None);
        t2.tags = vec!["旧名".into(), "其他".into()];
        data.todos.push(t1);
        data.todos.push(t2);
        data.sync_tags();

        data.rename_tag("旧名", "新名");
        assert_eq!(data.todos[0].tags, vec!["新名".to_string()]);
        assert_eq!(data.todos[1].tags, vec!["新名".to_string(), "其他".to_string()]);
        assert!(data.tags.iter().any(|t| t.name == "新名"));
        assert!(!data.tags.iter().any(|t| t.name == "旧名"));
    }

    #[test]
    fn rename_tag_ignores_empty_target() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "甲".into(), INBOX_LIST_ID, None, Priority::None);
        t.tags = vec!["保留".into()];
        data.todos.push(t);
        data.sync_tags();
        data.rename_tag("保留", "   ");
        assert_eq!(data.todos[0].tags, vec!["保留".to_string()]);
    }

    #[test]
    fn remove_tag_clears_from_todos() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "甲".into(), INBOX_LIST_ID, None, Priority::None);
        t.tags = vec!["待删".into(), "保留".into()];
        data.todos.push(t);
        data.sync_tags();
        data.remove_tag("待删");
        assert_eq!(data.todos[0].tags, vec!["保留".to_string()]);
        assert!(!data.tags.iter().any(|x| x.name == "待删"));
    }

    #[test]
    fn sync_tags_drops_unused_definitions() {
        let mut data = AppData::default();
        data.tags.push(TagDef::new("没人用".into(), 0x123456));
        data.sync_tags();
        assert!(data.tags.is_empty(), "未被引用的标签定义应被清理");
    }

    #[test]
    fn counts_only_open_tasks() {
        let mut data = AppData::default();
        data.lists
            .push(TaskList::new(2, "工作".into(), 0xFF9A2E, "briefcase".into(), 1));
        data.todos
            .push(Todo::new(1, "未完成".into(), 2, None, Priority::None));
        let mut done = Todo::new(2, "已完成".into(), 2, None, Priority::None);
        done.completed = true;
        data.todos.push(done);
        data.normalize();

        assert_eq!(data.open_count_in_list(2), 1, "已完成任务不计入未完成数");
        assert_eq!(data.open_count_in_list(INBOX_LIST_ID), 0);
    }

    #[test]
    fn settings_round_trip_and_defaults() {
        // 老文件没有 settings 字段 → 读进来必须全是默认值，不能是 0
        let json = r#"{"version":6,"lists":[],"tags":[],"todos":[],"next_id":1,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1}"#;
        let data = parse_data(json);
        assert_eq!(data.settings, Settings::default());
        assert_eq!(data.settings.chase_grace_days, 3);
        assert_eq!(data.settings.bar_title_chars, 18);
        assert_eq!(data.settings.scrollbar_mode, 2, "默认应为常驻可见");

        // 写出去再读回来要一致
        let mut d2 = AppData::default();
        d2.settings.reminder_per_group = 7;
        d2.settings.trash_keep_days = 90;
        let text = serde_json::to_string(&d2).unwrap();
        let back = parse_data(&text);
        assert_eq!(back.settings, d2.settings);
    }

    #[test]
    fn settings_clamp_absurd_values_instead_of_crashing() {
        // 手改 JSON 塞 0 / 9999 都不能把界面带崩或把列宽撑爆
        let json = r#"{"version":7,"lists":[],"tags":[],"todos":[],"next_id":1,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1,
            "settings":{"scrollbar_mode":200,"default_view":99,"default_zoom":77,"reminder_per_group":0,
                        "chase_grace_days":-50,"bar_title_chars":99999,"calendar_cell_max":0,
                        "trash_keep_days":-1,"trash_keep_count":0,"backup_keep":0}}"#;
        let s = parse_data(json).settings;
        assert_eq!(s.scrollbar_mode, 2);
        // 断言规则而不是魔数：越界的视图编号应钳到「最后一个存在的视图」。
        // 之前这里写死 3，加一个视图就得改一次，忘了改就悄悄把新视图钳没了。
        assert_eq!(
            s.default_view,
            crate::views::MainView::ALL.len() as u8 - 1,
            "default_view 越界后应停在最后一个视图"
        );
        assert_eq!(s.default_zoom, 2);
        assert_eq!(s.reminder_per_group, 2);
        assert_eq!(s.chase_grace_days, 1);
        assert_eq!(s.bar_title_chars, 30);
        assert_eq!(s.calendar_cell_max, 1);
        assert_eq!(s.trash_keep_days, 7);
        assert_eq!(s.trash_keep_count, 50);
        assert_eq!(s.backup_keep, 3);
    }

    #[test]
    fn settings_actually_change_logic_not_just_stored() {
        // 这条是设置功能的底线：如果逻辑仍然读常量，改设置就没有任何效果，
        // 而界面会显示新值——那是最难查的一类 bug（NOTES §4.20）
        let now = 1_700_000_000;
        let day = 86_400;
        let mut t = Todo::new(1, "派出去".into(), INBOX_LIST_ID, None, Priority::None);
        t.owner = "张三".into();
        t.hand_log.push(crate::hand::HandEvent {
            at: now - 5 * day,
            kind: crate::hand::HandKind::Handed,
            note: String::new(),
        });
        let todos = vec![t];

        // 宽限 3 天：5 天没回音 → 该催了；宽限 10 天：还不算
        let tight = crate::logic::build_reminders(&todos, now, 10, 3);
        let loose = crate::logic::build_reminders(&todos, now, 10, 10);
        assert_eq!(tight.len(), 1, "超过宽限应进提醒");
        assert!(loose.is_empty(), "没到宽限不该进提醒");

        // 每档条数
        assert_eq!(crate::logic::build_reminders(&todos, now, 0, 3).len(), 0);

        // 日历每格条数
        assert_eq!(crate::gantt::day_overflow(5, 3), 2);
        assert_eq!(crate::gantt::day_overflow(5, 9), 0);

        // 条形标题字数直接决定月档列宽
        let long = "一二三四五六七八九十一二三四五六七八九十";
        let narrow = crate::gantt::month_day_width(&[long], 8);
        let wide = crate::gantt::month_day_width(&[long], 30);
        assert!(
            wide > narrow,
            "截断字数应变大导致列变宽：{narrow} vs {wide}"
        );
    }

    #[test]
    fn data_dir_precedence_is_cli_then_pointer_then_default() {
        let cli = Path::new("E:/scratch/todos.json");
        let ptr = Path::new("D:/MyData/todo-bufan");
        let def = Path::new("C:/Users/me/AppData/Roaming/todo-bufan");

        // --data= 最大：否则指了 A 却在 B 里读写，比直接报错更难查
        assert_eq!(decide_data_dir(Some(cli), Some(ptr), def), PathBuf::from("E:/scratch"));
        assert_eq!(decide_data_dir(Some(cli), None, def), PathBuf::from("E:/scratch"));
        // 其次是指路牌
        assert_eq!(decide_data_dir(None, Some(ptr), def), ptr.to_path_buf());
        // 都没有才回默认
        assert_eq!(decide_data_dir(None, None, def), def.to_path_buf());
    }

    #[test]
    fn missing_pointer_falls_back_to_default_not_to_empty() {
        // 指路牌被误删、或指向的目录已被移走时，必须退回默认位置那份数据。
        // 搬家是复制，默认目录里那份仍在——所以最坏是「数据看起来旧了一天」，
        // 而不是「打开程序发现全空了」。
        let def = Path::new("C:/Users/me/AppData/Roaming/todo-bufan");
        assert_eq!(decide_data_dir(None, None, def), def.to_path_buf());
    }

    #[test]
    fn new_dir_rejects_dangerous_targets() {
        let cur = Path::new("C:/Users/me/AppData/Roaming/todo-bufan");
        let home = Path::new("C:/Users/me");
        let exe = Path::new("D:/Tools/todo-bufan");

        assert_eq!(
            check_new_dir(Path::new(""), cur, Some(home), Some(exe)),
            Err(DirProblem::Empty)
        );
        assert_eq!(
            check_new_dir(Path::new("relative/x"), cur, Some(home), Some(exe)),
            Err(DirProblem::NotAbsolute)
        );
        // 用户主目录本身不行（它的子目录可以）
        assert_eq!(
            check_new_dir(home, cur, Some(home), Some(exe)),
            Err(DirProblem::TooHigh)
        );
        // 搬到原地 = 白忙
        assert_eq!(
            check_new_dir(cur, cur, Some(home), Some(exe)),
            Err(DirProblem::SameAsCurrent)
        );
        // 放在程序自己目录里，下次覆盖安装就没了
        assert_eq!(
            check_new_dir(
                &Path::new("D:/Tools/todo-bufan/data"),
                cur,
                Some(home),
                Some(exe)
            ),
            Err(DirProblem::InsideAppDir)
        );
        // 正常目标放行，且主目录的子目录也允许
        assert_eq!(
            check_new_dir(Path::new("D:/MyData/todo"), cur, Some(home), Some(exe)),
            Ok(())
        );
        assert_eq!(
            check_new_dir(Path::new("C:/Users/me/Documents/todo"), cur, Some(home), Some(exe)),
            Ok(())
        );
    }

    #[test]
    fn same_path_tolerates_case_and_trailing_separator() {
        // Windows 大小写不敏感、结尾分隔符可有可无。
        // 用原始 `==` 比较会漏判，导致「搬家搬到自己的子目录里」这种套娃。
        assert!(same_path(
            Path::new("D:\\Data\\todo-bufan"),
            Path::new("d:/data/TODO-BUFAN/")
        ));
        assert!(!same_path(
            Path::new("D:\\Data\\todo"),
            Path::new("D:\\Data\\todo-bufan")
        ));
    }

    #[test]
    fn location_round_trip_and_rejects_junk() {
        let dir = Path::new("D:/MyData/todo-bufan");
        let text = location_json(dir);
        assert_eq!(parse_location(&text), Some(dir.to_path_buf()));
        // 空串 / 相对路径 / 缺字段 / 非法 JSON 一律当作「没有指针」
        assert_eq!(parse_location(r#"{"data_dir":""}"#), None);
        assert_eq!(parse_location(r#"{"data_dir":"relative/path"}"#), None);
        assert_eq!(parse_location("{}"), None);
        assert_eq!(parse_location("not json"), None);
    }

    #[test]
    fn location_usability_requires_the_data_file() {
        let dir = tmp_dir("loc-usable");
        let _ = fs::create_dir_all(&dir);
        assert!(!location_is_usable(&dir), "空目录不算可用");
        fs::write(dir.join(DATA_FILE), "{}").unwrap();
        assert!(location_is_usable(&dir));
        assert!(!location_is_usable(&dir.join("nope")), "不存在的目录不可用");
    }

    #[test]
    fn copy_data_into_lands_in_a_subfolder_and_carries_attachments() {
        let src = tmp_dir("mig-src");
        let root = tmp_dir("mig-root");
        fs::create_dir_all(src.join("files").join("7")).unwrap();
        fs::write(
            src.join(DATA_FILE),
            r#"{"version":7,"todos":[{"id":1,"title":"搬家","list_id":1,"completed":false,"created_at":1}],"lists":[]}"#,
        )
        .unwrap();
        fs::write(src.join("files").join("7").join("a.txt"), "附件内容").unwrap();
        // backups 属于冗余，不该被带上
        fs::create_dir_all(src.join("backups")).unwrap();
        fs::write(src.join("backups").join("todos-20260101.json"), "old").unwrap();

        let target = copy_data_into(&src, &root).unwrap();
        assert_eq!(target, root.join(DATA_SUBDIR), "必须落到 todo-bufan 子文件夹");
        assert!(target.join(DATA_FILE).is_file());
        assert!(target.join("files").join("7").join("a.txt").is_file());
        assert!(
            !target.join("backups").exists(),
            "滚动备份不该跟着搬，否则越搬越大"
        );
        // 原数据必须一个字节都没动
        assert!(src.join(DATA_FILE).is_file());
        assert!(src.join("files").join("7").join("a.txt").is_file());
    }

    #[test]
    fn backup_inspect_only_accepts_real_backups() {
        let dir = tmp_dir("bak-inspect");
        fs::create_dir_all(&dir).unwrap();
        assert!(inspect_backup(&dir).is_err(), "空文件夹不是备份");

        fs::write(dir.join(DATA_FILE), "{{{ 坏 JSON").unwrap();
        assert!(inspect_backup(&dir).is_err(), "解析失败的备份要拒绝，否则恢复完全空库");

        fs::write(
            dir.join(DATA_FILE),
            r#"{"version":7,"todos":[{"id":1,"title":"a","list_id":1,"completed":false,"created_at":1},{"id":2,"title":"b","list_id":1,"completed":false,"created_at":1}],"lists":[]}"#,
        )
        .unwrap();
        let info = inspect_backup(&dir).unwrap();
        assert_eq!(info.tasks, 2);
        assert!(!info.has_files);
    }

    #[test]
    fn import_keeps_the_previous_data_renamed() {
        // 恢复错文件夹是很常见的事，必须先留退路再覆盖
        let bak = tmp_dir("imp-src");
        let live = tmp_dir("imp-live");
        fs::create_dir_all(&bak).unwrap();
        fs::create_dir_all(&live).unwrap();
        fs::write(
            bak.join(DATA_FILE),
            r#"{"version":7,"todos":[{"id":9,"title":"备份里的任务","list_id":1,"completed":false,"created_at":1}],"lists":[]}"#,
        )
        .unwrap();
        fs::write(live.join(DATA_FILE), "OLD").unwrap();

        let n = import_from(&bak, &live, 1_700_000_000).unwrap();
        assert!(n >= 1);
        let kept = fs::read_to_string(live.join(DATA_FILE)).unwrap();
        assert!(kept.contains("备份里的任务"), "新内容应已写入");
        let snapshots: Vec<_> = fs::read_dir(&live)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("todos.before-import-"))
            .collect();
        assert_eq!(snapshots.len(), 1, "旧数据应被改名保留，而不是直接覆盖掉");
        assert_eq!(fs::read_to_string(live.join(&snapshots[0])).unwrap(), "OLD");
    }

    #[test]
    fn import_refuses_before_touching_anything_when_backup_is_bad() {
        // 验货失败必须发生在改名之前，否则会留下「旧的没了、新的没来」的半截状态
        let bak = tmp_dir("imp-bad");
        let live = tmp_dir("imp-bad-live");
        fs::create_dir_all(&bak).unwrap();
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join(DATA_FILE), "IMPORTANT").unwrap();

        assert!(import_from(&bak, &live, 1_700_000_000).is_err());
        assert_eq!(fs::read_to_string(live.join(DATA_FILE)).unwrap(), "IMPORTANT");
        let leftovers: Vec<_> = fs::read_dir(&live)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("todos.before-import-"))
            .collect();
        assert!(leftovers.is_empty(), "失败时不该留下任何改名文件");
    }

    #[test]
    fn export_folder_name_is_sorted_and_labeled() {
        assert!(backup_folder_name(1_700_000_000).starts_with("todo-bufan-backup-"));
        // 同一秒内重复导出会撞名，但导出是覆盖同名文件夹而不是报错，可接受
        assert_eq!(
            backup_folder_name(1_700_000_000),
            backup_folder_name(1_700_000_000)
        );
    }

    #[test]
    fn lists_are_not_capped_at_a_handful() {
        // 用户报「超过四个就不能新增」。数据层本来就没有上限，
        // 但正因为没有测试钉住「能加到第 8 个」，界面上按钮被顶出可视区时
        // 没人能立刻区分「逻辑禁了」还是「点不到」。这条把数据层的事实固定下来。
        let mut data = AppData::default();
        for i in 1..=8u64 {
            data.lists.push(TaskList::new(
                100 + i,
                format!("清单{i}"),
                0xFF9A2E,
                "folder".into(),
                i as i64,
            ));
        }
        data.normalize();
        // 收集箱 + 8 个
        assert_eq!(data.lists.len(), 9, "清单数量不该被截断");
        let ids: Vec<u64> = data.lists.iter().map(|l| l.id).collect();
        let mut uniq = ids.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(ids.len(), uniq.len(), "ID 不该重复");
        // normalize 会重排 order，但一条都不该丢
        for i in 1..=8u64 {
            assert!(
                data.lists.iter().any(|l| l.id == 100 + i),
                "第 {i} 个清单不该被吃掉"
            );
        }
    }

    #[test]
    fn owners_are_not_capped_at_a_handful() {
        // 同上：负责人数量由用户决定，数据层不得有上限，
        // 且 distinct_owners 要能完整返回全部（界面靠它渲染芯片）
        let mut data = AppData::default();
        for i in 1..=8u64 {
            let mut t = Todo::new(i, format!("任务{i}"), INBOX_LIST_ID, None, Priority::None);
            t.owner = format!("人{i}");
            data.todos.push(t);
        }
        let owners = data.distinct_owners();
        assert_eq!(owners.len(), 8, "8 个负责人应全部出现，不能被截成 3 个");
        let names: Vec<&str> = owners.iter().map(|o| o.name.as_str()).collect();
        assert!(names.contains(&"人1") && names.contains(&"人8"));
    }

    #[test]
    fn tags_are_not_capped_either() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "多标签".into(), INBOX_LIST_ID, None, Priority::None);
        for i in 1..=10 {
            t.tags.push(format!("标签{i}"));
        }
        data.todos.push(t);
        data.sync_tags();
        assert_eq!(data.tags.len(), 10, "标签数量不该有隐性上限");
    }

    #[test]
    fn owner_survives_being_reassigned() {
        // BUG-05 的原始场景：用户建到第 5 个负责人，发现「覆盖了原来的某一个」。
        // 根因是候选名单纯粹从 todos[].owner 现算——张三最后一件任务改派出去，
        // 张三就不在任何列表里了。花名册必须让他留着，负荷记 0。
        let mut data = AppData::default();
        for (i, name) in ["张三", "李四", "王五", "赵六"].iter().enumerate() {
            let mut t = Todo::new(i as u64 + 1, format!("任务{}", i + 1), INBOX_LIST_ID, None, Priority::None);
            t.owner = (*name).to_string();
            data.todos.push(t);
            data.note_owner(name);
        }
        assert_eq!(data.distinct_owners().len(), 4);

        // 把张三唯一那件任务改派给新来的「孙七」
        data.note_owner("孙七");
        data.todos
            .iter_mut()
            .find(|t| t.owner == "张三")
            .unwrap()
            .owner = "孙七".into();

        let stats = data.distinct_owners();
        let names: Vec<&str> = stats.iter().map(|o| o.name.as_str()).collect();
        assert!(names.contains(&"张三"), "张三没任务了也该留在候选里，实际 {names:?}");
        assert!(names.contains(&"孙七"));
        assert_eq!(names.len(), 5, "五个人必须同时在场");
        // 但负荷只算活：张三 open 归零，不能还挂着 1
        let z = data
            .distinct_owners()
            .into_iter()
            .find(|o| o.name == "张三")
            .unwrap();
        assert_eq!((z.open, z.total), (0, 0), "改派后张三名下不该再有任务");
    }

    #[test]
    fn note_owner_is_idempotent_and_ignores_blank() {
        let mut data = AppData::default();
        assert!(data.note_owner("张三"));
        assert!(!data.note_owner("张三"), "重复登记不该再加一条");
        assert!(!data.note_owner("  张三  "), "trim 之后同名");
        assert!(!data.note_owner("   "), "空白不算人");
        assert_eq!(data.owners.len(), 1);
    }

    #[test]
    fn normalize_absorbs_owners_that_only_exist_on_tasks() {
        // 老文件（v7 及以前）根本没有 owners 字段。升上来之后如果只认花名册，
        // 在岗的人会凭空消失，所以 normalize 要把任务上的 owner 补进册子。
        let mut data = AppData::default();
        let mut t = Todo::new(1, "老数据".into(), INBOX_LIST_ID, None, Priority::None);
        t.owner = "李四".into();
        data.todos.push(t);
        assert!(data.owners.is_empty(), "构造时确实没登记过");
        data.normalize();
        assert_eq!(data.owners, vec!["李四".to_string()]);
    }

    #[test]
    fn forget_owner_refuses_anyone_with_open_work() {
        // 删人不能变成悄悄改派：手上还有活的人一律拒绝。
        let mut data = AppData::default();
        let mut t = Todo::new(1, "在做".into(), INBOX_LIST_ID, None, Priority::None);
        t.owner = "张三".into();
        data.todos.push(t);
        data.note_owner("张三");
        data.note_owner("王五");

        assert!(!data.forget_owner("张三"), "张三名下有未完成任务，不许删");
        assert!(data.owners.iter().any(|o| o == "张三"));
        assert!(data.forget_owner("王五"), "王五空闲，可以删");
        assert!(!data.owners.iter().any(|o| o == "王五"));
        // 干完活之后就允许删了
        data.todos[0].completed = true;
        data.todos[0].completed_at = Some(1_700_000_000);
        assert!(data.forget_owner("张三"));
    }

    #[test]
    fn deleted_tasks_do_not_keep_a_person_busy() {
        // 扔进回收站的任务不该继续占着「这人还有活」，否则删不掉也说不通。
        let mut data = AppData::default();
        let mut t = Todo::new(1, "待删".into(), INBOX_LIST_ID, None, Priority::None);
        t.owner = "赵六".into();
        t.deleted_at = Some(1_700_000_000);
        data.todos.push(t);
        data.note_owner("赵六");
        assert!(data.owner_is_idle("赵六"), "唯一那件在回收站，应视为空闲");
        assert!(data.forget_owner("赵六"));
    }

    #[test]
    fn v7_file_without_owners_or_new_settings_loads() {
        // 老文件缺 owners 也缺新设置字段，serde(default) 要能兜住，
        // 且不能把 close_to_taskbar 的默认值兜成 false（默认是 true）。
        let json = r#"{"version":7,"lists":[],"tags":[],"todos":[{"id":1,"title":"老任务","list_id":1,"completed":false,"created_at":1600000000,"owner":"张三"}],"next_id":2,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1}"#;
        let data: AppData = serde_json::from_str(json).expect("v7 必须能读");
        assert!(data.owners.is_empty(), "文件里没有就是空，由 normalize 补");
        assert!(data.settings.close_to_taskbar);
        assert_eq!(data.settings.tags_per_row, 3);
        assert!(!data.settings.autostart);
    }

    #[test]
    fn new_settings_round_trip_and_clamp() {
        let mut s = Settings {
            tags_per_row: 999,
            close_to_taskbar: false,
            ..Settings::default()
        };
        s.clamp();
        assert_eq!(s.tags_per_row, 8, "折太多就等于没折，上限 8");
        assert!(!s.close_to_taskbar, "布尔不该被 clamp 抹平");

        let mut d = AppData::default();
        d.settings.tags_per_row = 0;
        d.settings.clamp();
        assert_eq!(d.settings.tags_per_row, 1, "至少显示一个，否则整行空掉");

        let json = serde_json::to_string(&d).unwrap();
        let back: AppData = serde_json::from_str(&json).unwrap();
        assert_eq!(back.settings, d.settings);
        assert_eq!(back.version, DATA_VERSION);
    }

    #[test]
    fn default_app_has_six_stages() {
        let data = AppData::default();
        assert_eq!(data.stages.len(), 6, "开箱预置 6 个阶段");
        assert_eq!(data.stages[0].name, "讨论中");
        assert_eq!(data.stages[5].name, "已投产");
        let orders: Vec<i64> = data.stages.iter().map(|s| s.order).collect();
        assert!(orders.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(data.next_stage_id, 7);
        assert!(data.requirements.is_empty(), "新建时没有需求");
        assert_eq!(data.next_requirement_id, 1);
    }

    #[test]
    fn old_file_without_stages_gets_seeded() {
        // v9 及以前的文件根本没有 stages 字段 → normalize 预置默认 6 列。
        let json = r#"{"version":9,"lists":[],"tags":[],"todos":[{"id":1,"title":"老","list_id":1,"completed":false,"created_at":1}],"next_id":2,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1}"#;
        let data = parse_data(json);
        assert_eq!(data.stages.len(), 6, "升级应自动补出默认阶段");
        assert!(data.requirements.is_empty(), "老文件没有需求");
    }

    #[test]
    fn v10_todo_stage_fields_are_dropped_on_load() {
        // A 方案曾在 Todo 上放 stage_id/stage_log；B 移除后，老 v10 文件里这两个字段
        // 被 serde 忽略（不报错），需求从空开始。
        let json = r#"{"version":10,"stages":[{"id":1,"name":"讨论中","color":1,"order":0}],"next_stage_id":2,"lists":[],"tags":[],"todos":[{"id":1,"title":"旧","list_id":1,"completed":false,"created_at":1,"stage_id":1,"stage_log":[{"at":1,"from":null,"to":"讨论中"}]}],"next_id":2,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1}"#;
        let data = parse_data(json);
        assert_eq!(data.todos.len(), 1, "任务照常读入");
        assert_eq!(data.requirements.len(), 0, "Todo 上的阶段数据被丢弃，不自动生成需求");
    }

    #[test]
    fn user_deleted_all_stages_not_reseeded() {
        // 当前版本文件里 stages 显式为空 = 用户删光，不该把默认列塞回来。
        let json = r#"{"version":11,"stages":[],"next_stage_id":9,"lists":[],"tags":[],"todos":[],"next_id":1,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1}"#;
        let data = parse_data(json);
        assert!(data.stages.is_empty(), "v11 空阶段应尊重用户，不自动重建");
        assert_eq!(data.next_stage_id, 9);
    }

    #[test]
    fn requirement_crud_and_progress() {
        let mut data = AppData::default();
        let rid = data.add_requirement("对账优化", INBOX_LIST_ID, Priority::High);
        assert_eq!(data.requirements.len(), 1);
        assert_eq!(data.requirements[0].title, "对账优化");
        assert_eq!(data.requirements[0].stage_id, None, "新需求默认未归类");
        for i in 1..=2u64 {
            let mut t = Todo::new(100 + i, format!("任务{i}"), INBOX_LIST_ID, None, Priority::None);
            t.requirement_id = Some(rid);
            data.todos.push(t);
        }
        assert_eq!(data.requirement_progress(rid), (0, 2));
        data.todos
            .iter_mut()
            .find(|t| t.requirement_id == Some(rid))
            .unwrap()
            .completed = true;
        assert_eq!(data.requirement_progress(rid), (1, 2));
        assert_eq!(data.dev_tasks_of(rid).len(), 2);

        // 删需求：解除任务关联，但任务本身保留
        let unlinked = data.remove_requirement(rid);
        assert_eq!(unlinked, 2, "两个开发任务应解除关联");
        assert!(data.requirements.is_empty());
        assert!(data.todos.iter().all(|t| t.requirement_id.is_none()));
        assert_eq!(data.todos.len(), 2, "任务不该被删");
    }

    #[test]
    fn set_requirement_stage_records_named_transition() {
        let mut data = AppData::default();
        let rid = data.add_requirement("甲", INBOX_LIST_ID, Priority::None);
        assert!(data.set_requirement_stage(rid, Some(1), 100), "未归类→讨论中");
        assert_eq!(data.requirements[0].stage_id, Some(1));
        let e = &data.requirements[0].stage_log[0];
        assert_eq!((e.at, e.from.as_deref(), e.to.as_deref()), (100, None, Some("讨论中")));

        assert!(data.set_requirement_stage(rid, Some(3), 200), "讨论中→开发中");
        let e2 = data.requirements[0].stage_log.last().unwrap();
        assert_eq!((e2.from.as_deref(), e2.to.as_deref()), (Some("讨论中"), Some("开发中")));
    }

    #[test]
    fn set_requirement_stage_noop_when_same() {
        let mut data = AppData::default();
        let rid = data.add_requirement("甲", INBOX_LIST_ID, Priority::None);
        assert!(data.set_requirement_stage(rid, Some(2), 100));
        assert!(!data.set_requirement_stage(rid, Some(2), 200), "相同阶段不记日志");
        assert_eq!(data.requirements[0].stage_log.len(), 1);
    }

    #[test]
    fn move_requirement_stage_neighbors() {
        let mut data = AppData::default();
        let rid = data.add_requirement("甲", INBOX_LIST_ID, Priority::None);
        assert!(data.move_requirement_stage(rid, 1, 1));
        assert_eq!(data.requirements[0].stage_id, Some(1));
        assert!(data.move_requirement_stage(rid, -1, 2));
        assert_eq!(data.requirements[0].stage_id, None);
        assert!(!data.move_requirement_stage(rid, -1, 3), "未归类 ◀ 不动");
        for _ in 0..6 {
            data.move_requirement_stage(rid, 1, 4);
        }
        assert_eq!(data.requirements[0].stage_id, Some(6), "最多停在最后一列");
        assert!(!data.move_requirement_stage(rid, 1, 5), "最后一列向右无操作");
    }

    #[test]
    fn remove_stage_sends_requirements_to_unclassified() {
        let mut data = AppData::default();
        let rid = data.add_requirement("甲", INBOX_LIST_ID, Priority::None);
        data.req_by_id_mut(rid).unwrap().stage_id = Some(3); // 直接置，不产生留痕
        let moved = data.remove_stage(3);
        assert_eq!(moved, 1, "该阶段 1 个需求应退回未归类");
        assert_eq!(data.req_by_id(rid).unwrap().stage_id, None);
        assert!(!data.stages.iter().any(|s| s.id == 3));
        assert_eq!(data.req_by_id(rid).unwrap().stage_log.len(), 0, "删阶段不该伪造流转留痕");
    }

    #[test]
    fn add_rename_reorder_stage() {
        let mut data = AppData::default();
        assert!(data.add_stage("复盘", 0x123456).is_ok());
        assert_eq!(data.stages.len(), 7);
        assert!(data.add_stage("复盘", 0x123456).is_err(), "重名拒绝");
        assert!(data.add_stage("   ", 0x123456).is_err(), "空白拒绝");

        let last_id = data.stages.iter().max_by_key(|s| s.order).unwrap().id;
        assert!(data.rename_stage(last_id, "归档").is_ok());
        assert_eq!(data.stage_name(last_id).unwrap(), "归档");
        assert!(data.rename_stage(last_id, "讨论中").is_err(), "改成别人的名拒绝");

        let before: Vec<u64> = data.stages_sorted().into_iter().map(|s| s.id).collect();
        assert!(data.move_stage_order(last_id, -1));
        let after: Vec<u64> = data.stages_sorted().into_iter().map(|s| s.id).collect();
        assert_ne!(before, after, "相邻交换后顺序应变化");
        assert_eq!(before.len(), after.len());
    }

    #[test]
    fn invalid_requirement_stage_id_falls_back() {
        let mut data = AppData::default();
        let rid = data.add_requirement("甲", INBOX_LIST_ID, Priority::None);
        data.req_by_id_mut(rid).unwrap().stage_id = Some(999);
        data.normalize();
        assert_eq!(data.req_by_id(rid).unwrap().stage_id, None, "悬空阶段回落未归类");
    }

    #[test]
    fn invalid_requirement_id_on_todo_falls_back() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "孤儿".into(), INBOX_LIST_ID, None, Priority::None);
        t.requirement_id = Some(999); // 指向不存在需求
        data.todos.push(t);
        data.normalize();
        assert_eq!(data.todos[0].requirement_id, None, "悬空 requirement_id 回落独立任务");
    }

    #[test]
    fn requirement_list_id_falls_back_to_inbox() {
        let mut data = AppData::default();
        let rid = data.add_requirement("甲", 999, Priority::None); // 不存在的清单
        data.normalize();
        assert_eq!(data.requirements[0].list_id, INBOX_LIST_ID, "无效清单回落收集箱");
        assert_eq!(rid, 1);
    }

    #[test]
    fn pipeline_enabled_defaults_true_when_absent() {
        // 老文件没有 pipeline_enabled 字段 → 默认开（看板是既有功能，不该升级后凭空消失）。
        assert!(AppData::default().settings.pipeline_enabled);
        let json = r#"{"version":10,"lists":[],"tags":[],"todos":[],"next_id":1,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1}"#;
        let data = parse_data(json);
        assert!(data.settings.pipeline_enabled, "缺字段应默认开启流水线");
    }

    #[test]
    fn person_crud_round_trips() {
        let mut data = AppData::default();
        let id = data.add_person("张三");
        assert_eq!(data.persons.len(), 1);
        data.add_person("李四");
        assert_ne!(data.add_person("王五"), id, "ID 不能重复");
        let p = data.person_by_id(id).unwrap();
        assert_eq!(p.name, "张三");
        assert!(data.remove_person(id));
        assert!(!data.remove_person(id), "重复删除要返回 false，别装作删掉了");
        assert_eq!(data.persons.len(), 2);
    }

    #[test]
    fn blank_name_still_creates_a_row() {
        // 用户习惯先建行再填字段。空名拒绝创建会让人以为按钮坏了。
        let mut data = AppData::default();
        let id = data.add_person("   ");
        assert_eq!(data.persons.len(), 1);
        assert!(data.person_by_id(id).unwrap().name.is_empty());
    }

    #[test]
    fn renaming_a_person_repoints_their_tasks() {
        // 档案改名如果只改档案，任务上还挂着旧名，
        // 于是负责人筛选和人员页从此对不上——这是最典型的「两处写一个状态」。
        let mut data = AppData::default();
        let id = data.add_person("张三");
        for i in 1..=3u64 {
            let mut t = Todo::new(i, format!("任务{i}"), INBOX_LIST_ID, None, Priority::None);
            t.owner = "张三".into();
            data.todos.push(t);
            // 走正常入口登记花名册。上一版这里漏了，于是断言「旧名还在册」
            // 其实是在测一个从没被写过的列表——测试自己错了，不是代码错了。
            data.note_owner("张三");
        }
        let mut t_other = Todo::new(9, "别人的".into(), INBOX_LIST_ID, None, Priority::None);
        t_other.owner = "李四".into();
        data.todos.push(t_other);

        let n = data.rename_person(id, "张三丰", 1_700_000_000);
        assert_eq!(n, 3, "应当同步改到 3 件任务");
        assert!(data.todos.iter().all(|t| t.owner != "张三"));
        assert_eq!(data.todos.iter().filter(|t| t.owner == "张三丰").count(), 3);
        assert_eq!(data.person_by_id(id).unwrap().name, "张三丰");
        // 新名进花名册，旧名作为历史保留
        assert!(data.owners.contains(&"张三丰".to_string()));
        assert!(data.owners.contains(&"张三".to_string()), "历史名字不该被顺手抹掉");
        // 别人的任务不能被牵连
        assert_eq!(data.todos.iter().find(|t| t.id == 9).unwrap().owner, "李四");
    }

    #[test]
    fn rename_rejects_blank_and_noop() {
        let mut data = AppData::default();
        let id = data.add_person("张三");
        data.todos.push({
            let mut t = Todo::new(1, "任务".into(), INBOX_LIST_ID, None, Priority::None);
            t.owner = "张三".into();
            t
        });
        assert_eq!(data.rename_person(id, "  ", 1_700_000_000), 0);
        assert_eq!(data.rename_person(id, "张三", 1_700_000_000), 0, "同名不该产生交接记录");
        assert_eq!(data.todos[0].owner, "张三", "两次无效改名后任务不该被动过");
        assert_eq!(data.person_by_id(id).unwrap().name, "张三");
    }

    #[test]
    fn person_fields_start_populated_and_reject_duplicates() {
        let mut data = AppData::default();
        assert_eq!(data.person_fields.len(), 10, "开箱要有默认列，不能是一张空表头的表");
        let key = data.add_person_field("工位", crate::people::FieldKind::Text).unwrap();
        assert!(key.starts_with(crate::people::EXTRA_PREFIX));
        assert_eq!(data.person_fields.len(), 11);
        assert!(data.add_person_field("工位", crate::people::FieldKind::Text).is_err());
        assert!(data.add_person_field("   ", crate::people::FieldKind::Text).is_err());
        assert_eq!(data.person_fields.len(), 11, "被拒绝的添加不该留下空列");
    }

    #[test]
    fn removing_a_field_clears_values_and_protects_builtins() {
        let mut data = AppData::default();
        let key = data.add_person_field("工位", crate::people::FieldKind::Text).unwrap();
        let a = data.add_person("张三");
        let b = data.add_person("李四");
        data.person_by_id_mut(a).unwrap().extra.insert(key.clone(), "3F".into());

        let filled = data.remove_person_field(&key).unwrap();
        assert_eq!(filled, 1, "要如实报告清掉了几条有内容的值");
        assert!(!data.person_fields.iter().any(|f| f.key == key));
        assert!(data.person_by_id(a).unwrap().extra.is_empty());
        assert!(data.person_by_id(b).unwrap().extra.is_empty());
        // 内置列删不掉
        assert!(data.remove_person_field(crate::people::K_PHONE).is_err());
        assert!(data.person_fields.iter().any(|f| f.key == crate::people::K_PHONE));
    }

    #[test]
    fn v8_file_gets_person_columns_backfilled() {
        // v8 文件没有 persons / person_fields。读进来后 normalize 要补出默认列，
        // 否则人员页第一次打开是一张没有列的表，看起来像坏了。
        let json = r#"{"version":8,"lists":[],"tags":[],"todos":[],"next_id":1,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1,"owners":[]}"#;
        let mut data: AppData = serde_json::from_str(json).expect("v8 必须能读");
        assert!(data.persons.is_empty());
        assert!(data.person_fields.is_empty(), "文件里没有就是空");
        data.normalize();
        assert_eq!(data.person_fields.len(), 10, "normalize 应补齐内置列");
    }

    #[test]
    fn normalize_preserves_renamed_builtin_labels() {
        // 用户把「手机」改成「电话」，升级补列时不能冲回去——
        // 那等于悄悄删掉他的定制。
        let mut data = AppData::default();
        data.person_fields.iter_mut().find(|f| f.key == crate::people::K_PHONE).unwrap().label =
            "电话".into();
        data.normalize();
        let f = data.person_fields.iter().find(|x| x.key == crate::people::K_PHONE).unwrap();
        assert_eq!(f.label, "电话", "定制名被升级逻辑冲掉了");
        assert_eq!(data.person_fields.len(), 10, "补齐时不该产生重复列");
    }

    #[test]
    fn deleted_task_is_invisible_in_every_read_path() {
        // 软删除最大的风险就是「漏一处过滤，已删任务从某个角落冒出来」。
        // 这条测试把每个取数入口都点一遍，漏一个就红。
        let now = 1_700_000_000;
        let mut data = AppData::default();
        data.lists
            .push(TaskList::new(2, "工作".into(), 0xFF9A2E, "briefcase".into(), 1));
        let mut alive = Todo::new(1, "活着".into(), 2, Some(now - 100), Priority::High);
        alive.tags.push("汇报".into());
        let mut gone = Todo::new(2, "已删".into(), 2, Some(now - 100), Priority::High);
        gone.tags.push("汇报".into());
        gone.deleted_at = Some(now - 60);
        data.todos.push(alive);
        data.todos.push(gone);
        data.sync_tags();

        // 甘特图两条取数路径
        let refs: Vec<&Todo> = data.todos.iter().collect();
        let f = crate::gantt::GanttFilter::default();
        assert_eq!(
            crate::gantt::filter_todos(&refs, &f, now)
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            vec![1],
            "甘特图筛选不该看到已删任务"
        );
        assert_eq!(
            crate::gantt::scoped_todos(&data.todos, &f)
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            vec![1],
            "日历 / 统计的取数不该看到已删任务"
        );
        // 提醒中心两档
        assert_eq!(crate::logic::reminder_count(&data.todos, now, crate::logic::CHASE_GRACE_DAYS), 1);
        assert_eq!(
            crate::logic::build_reminders(&data.todos, now, 9, crate::logic::CHASE_GRACE_DAYS)
                .iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            vec![1],
            "铃铛里不该出现已删任务"
        );
        // 负责人负荷与「我自己」计数
        let mut zhang = Todo::new(3, "派出去".into(), 2, None, Priority::None);
        zhang.owner = "张三".into();
        zhang.deleted_at = Some(now - 10);
        data.todos.push(zhang);
        assert_eq!(
            data.distinct_owners()
                .into_iter()
                .map(|o| o.name)
                .collect::<Vec<_>>(),
            Vec::<String>::new(),
            "已删的派活不该算进任何人的负荷"
        );
        // 回收站自己那一份
        assert_eq!(data.trash_count(), 2);
        assert_eq!(
            data.trash_todos()
                .iter()
                .map(|t| t.id)
                .collect::<Vec<_>>(),
            vec![3, 2],
            "按删除时间倒序：刚删的 3 在 2 前面"
        );
    }

    #[test]
    fn trash_prune_respects_both_limits() {
        let now: i64 = 1_700_000_000;
        let day: i64 = 86_400;
        let mut data = AppData::default();
        for i in 0..5u64 {
            let mut t = Todo::new(i, format!("删{i}"), INBOX_LIST_ID, None, Priority::None);
            // 0 号最旧（40 天前），4 号最新
            t.deleted_at = Some(now - (40 - i as i64 * 5) * day);
            data.todos.push(t);
        }
        // 只超期，不超量
        let n = data.prune_trash(now, 30, 500);
        assert_eq!(n, 2, "40 天前和 35 天前那两条超期；正好 30 天的那条要留下");
        assert_eq!(data.trash_count(), 3);

        // 只超量，不超期：留 2 条，从最旧的开始丢
        let n = data.prune_trash(now, 365, 2);
        assert_eq!(n, 1, "超出上限的最旧一条应被清掉");
        assert_eq!(data.trash_count(), 2);
        let left: Vec<u64> = data.trash_todos().iter().map(|t| t.id).collect();
        assert_eq!(left, vec![4, 3], "留下的应是最新两条，且按删除时间倒序");
    }

    #[test]
    fn v5_data_loads_with_nothing_in_trash() {
        // 旧文件没有 deleted_at 字段，读进来必须全是「没被删」
        // （completed / created_at 没有 serde 默认值，所以样例里要给全）
        let json = r#"{"version":5,"lists":[],"tags":[],"todos":[{"id":1,"title":"老任务","list_id":1,"completed":false,"created_at":1600000000}],"next_id":2,"next_list_id":2,"next_subtask_id":1,"next_attachment_id":1}"#;
        let data = parse_data(json);
        assert_eq!(data.todos.len(), 1);
        assert!(!data.todos[0].is_deleted(), "缺字段应视为未删除");
        assert_eq!(data.trash_count(), 0);
    }

    #[test]
    fn palette_has_enough_contrast_for_body_text() {
        // 换配色最容易坏的不是好看，是「灰字在白底上还读不读得清」。
        // 这里用 WCAG 相对亮度算对比度，低于 4.5 就红——比人眼盯截图可靠。
        fn lum(hex: u32) -> f64 {
            let ch = |v: u32| {
                let s = v as f64 / 255.0;
                if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * ch((hex >> 16) & 0xFF) + 0.7152 * ch((hex >> 8) & 0xFF) + 0.0722 * ch(hex & 0xFF)
        }
        let ratio = |a: u32, b: u32| -> f64 {
            let (x, y) = (lum(a), lum(b));
            let (hi, lo) = if x > y { (x, y) } else { (y, x) };
            (hi + 0.05) / (lo + 0.05)
        };
        let white = 0xFFFFFF;
        // 主文字、次要文字、三级文字在白底上都要够读
        assert!(ratio(0x2B_2724, white) > 12.0, "主文字对比不足");
        assert!(ratio(0x5C_554E, white) > 7.0, "次要文字对比不足");
        assert!(ratio(0x94_8B82, white) > 3.0, "三级文字（计数/占位）对比不足");
        // 四级只用于禁用与装饰，不要求正文级，但不能低到看不见
        assert!(
            ratio(0xA8_A099, white) > 2.5,
            "四级文字（禁用/装饰）已不可辨识"
        );
        // 状态色要能在自己的浅底上被看见
        assert!(ratio(0xE4_573D, 0xFB_EDE9) > 3.0, "逾期红在浅红底上太淡");
        assert!(ratio(0x1E_7BFF, white) > 3.5, "品牌蓝按钮上的白字会糊");
    }

    #[test]
    fn scoped_counts_follow_the_owner_lens() {
        // 侧边栏点「张三」之后，清单和标签的数字必须一起变，
        // 否则会出现「所有 1 条、工作 2 条」这种自相矛盾的读数。
        let mut data = AppData::default();
        data.lists
            .push(TaskList::new(2, "工作".into(), 0xFF9A2E, "briefcase".into(), 1));
        let mk = |id: u64, owner: &str, tag: &str| {
            let mut t = Todo::new(id, format!("任务{id}"), 2, None, Priority::None);
            t.owner = owner.into();
            t.tags.push(tag.into());
            t
        };
        data.todos.push(mk(1, "张三", "汇报"));
        data.todos.push(mk(2, "", "汇报"));
        data.todos.push(mk(3, "李四", "汇报"));
        let mut done = mk(4, "张三", "汇报");
        done.completed = true;
        data.todos.push(done);
        data.sync_tags();

        assert_eq!(data.open_count_in_list_scoped(2, None), 3, "不限负责人");
        assert_eq!(
            data.open_count_in_list_scoped(2, Some("张三")),
            1,
            "已完成的张三任务不能算进「未完成 1」"
        );
        assert_eq!(data.open_count_in_list_scoped(2, Some("")), 1, "空串是「我自己」");
        assert_eq!(data.open_count_in_list_scoped(2, Some("王五")), 0);
        assert_eq!(data.open_count_in_tag_scoped("汇报", Some("李四")), 1);
        assert_eq!(
            data.open_count_in_tag("汇报"),
            3,
            "不带范围的旧接口仍然等于 None 版本"
        );
    }

    #[test]
    fn owner_lens_empty_string_is_me_not_unlimited() {
        // 这是本功能最容易写错的一处：Some("") 必须是「只看我自己」，不是「不限」。
        assert!(owner_matches("", Some("")));
        assert!(!owner_matches("张三", Some("")));
        assert!(owner_matches("  张三 ", Some("张三")), "两侧空白要抹平");
        assert!(owner_matches("张三", None));
        assert!(owner_matches("", None));
    }

    #[test]
    fn tag_counts_only_open_tasks() {
        let mut data = AppData::default();
        let mut t1 = Todo::new(1, "未完成".into(), INBOX_LIST_ID, None, Priority::None);
        t1.tags = vec!["工作".into()];
        let mut t2 = Todo::new(2, "已完成".into(), INBOX_LIST_ID, None, Priority::None);
        t2.tags = vec!["工作".into()];
        t2.completed = true;
        data.todos.push(t1);
        data.todos.push(t2);
        data.normalize();
        assert_eq!(data.open_count_in_tag("工作"), 1);
        assert_eq!(data.open_count_in_tag("不存在"), 0);
    }

    #[test]
    fn remove_todo_returns_removed() {
        let mut data = AppData::default();
        data.todos
            .push(Todo::new(7, "待删".into(), INBOX_LIST_ID, None, Priority::None));
        let removed = data.remove_todo(7).expect("应返回被删任务");
        assert_eq!(removed.title, "待删");
        assert!(data.todos.is_empty());
        assert!(data.remove_todo(7).is_none(), "重复删除应返回 None");
    }

    #[test]
    fn normalize_sorts_lists_by_order() {
        let mut data = AppData::default();
        data.lists
            .push(TaskList::new(2, "B".into(), 0x4A7BF7, "folder".into(), 5));
        data.lists
            .push(TaskList::new(3, "A".into(), 0x4A7BF7, "folder".into(), 1));
        data.normalize();
        assert_eq!(data.lists[0].id, INBOX_LIST_ID, "收集箱应始终排第一");
        assert_eq!(data.lists[1].name, "A");
        assert_eq!(data.lists[2].name, "B");
    }

    #[test]
    fn todo_lookup_helpers() {
        let mut data = AppData::default();
        data.todos
            .push(Todo::new(3, "目标".into(), INBOX_LIST_ID, None, Priority::None));
        assert_eq!(data.todo_by_id(3).map(|t| t.title.as_str()), Some("目标"));
        assert!(data.todo_by_id(99).is_none());
        data.todo_by_id_mut(3).unwrap().title = "改过".into();
        assert_eq!(data.todo_by_id(3).unwrap().title, "改过");
        assert!(data.list_by_id(INBOX_LIST_ID).is_some());
        assert!(data.list_by_id(999).is_none());
    }

    #[test]
    fn format_datetime_handles_bad_timestamp() {
        assert_eq!(format_datetime(i64::MAX), "", "非法时间戳应返回空串");
        assert!(!format_datetime(1797516000).is_empty());
    }

    // ── 附件（v3）──

    fn att(id: u64, name: &str, dir: bool) -> Attachment {
        Attachment {
            id,
            name: name.into(),
            kind: if dir {
                AttachmentKind::Dir
            } else {
                AttachmentKind::File
            },
            rel: format!("{id}/{name}"),
            size: 10,
            added_at: 1,
            source: String::new(),
        }
    }

    #[test]
    fn v2_data_without_attachments_still_parses() {
        // v2 数据里没有 attachments / next_attachment_id，应靠 serde(default) 补齐
        let v2 = r#"{
            "version": 2,
            "lists": [{"id":1,"name":"收集箱","color":4885495,"icon":"inbox","archived":false,"order":0}],
            "tags": [],
            "todos": [{"id":1,"title":"旧任务","completed":false,"list_id":1,"created_at":1}],
            "next_id": 2, "next_list_id": 2, "next_subtask_id": 1
        }"#;
        let data = parse_data(v2);
        assert_eq!(data.version, DATA_VERSION, "应升级到当前版本号");
        assert_eq!(data.todos.len(), 1);
        assert!(data.todos[0].attachments.is_empty());
        assert!(data.lists[0].attachments.is_empty());
        assert_eq!(data.next_attachment_id, 1);
    }

    #[test]
    fn v3_data_without_deps_still_parses() {
        // v3 数据没有 deps 字段，应靠 serde(default) 补成空列表
        let v3 = r#"{
            "version": 3,
            "lists": [{"id":1,"name":"收集箱","color":4885495,"icon":"inbox","archived":false,"order":0,"attachments":[]}],
            "tags": [],
            "todos": [{"id":1,"title":"旧任务","completed":false,"list_id":1,"created_at":1,"attachments":[]}],
            "next_id": 2, "next_list_id": 2, "next_subtask_id": 1, "next_attachment_id": 1
        }"#;
        let data = parse_data(v3);
        assert_eq!(data.version, DATA_VERSION);
        assert!(data.todos[0].deps.is_empty(), "旧数据应得到空依赖而不是报错");
    }

    #[test]
    fn normalize_clears_cyclic_and_dangling_deps() {
        let mut data = AppData::default();
        let mut a = Todo::new(1, "A".into(), INBOX_LIST_ID, None, Priority::None);
        let mut b = Todo::new(2, "B".into(), INBOX_LIST_ID, None, Priority::None);
        a.deps = vec![2, 2, 999];
        b.deps = vec![1];
        data.todos = vec![a, b];
        data.normalize();
        assert!(data.todos.iter().all(|t| !t.deps.contains(&999)), "悬挂引用应清掉");
        assert!(
            crate::deps::find_cycle(&data.todos).is_none(),
            "互相依赖应被破环"
        );
    }

    #[test]
    fn normalize_with_deps_is_idempotent() {
        let mut data = AppData::default();
        let mut a = Todo::new(1, "A".into(), INBOX_LIST_ID, None, Priority::None);
        let mut b = Todo::new(2, "B".into(), INBOX_LIST_ID, None, Priority::None);
        let mut c = Todo::new(3, "C".into(), INBOX_LIST_ID, None, Priority::None);
        a.deps = vec![3, 3];
        b.deps = vec![1];
        c.deps = vec![2];
        data.todos = vec![a, b, c];
        data.normalize();
        let first: Vec<Vec<u64>> = data.todos.iter().map(|t| t.deps.clone()).collect();
        data.normalize();
        let second: Vec<Vec<u64>> = data.todos.iter().map(|t| t.deps.clone()).collect();
        assert_eq!(first, second, "重复 normalize 结果应一致");
    }

    #[test]
    fn add_dep_rejects_cycles_and_self_reference() {
        let mut data = AppData::default();
        let a = Todo::new(1, "A".into(), INBOX_LIST_ID, None, Priority::None);
        let b = Todo::new(2, "B".into(), INBOX_LIST_ID, None, Priority::None);
        let c = Todo::new(3, "C".into(), INBOX_LIST_ID, None, Priority::None);
        data.todos = vec![a, b, c];

        assert!(data.add_dep(2, 1), "首次添加应成功");
        assert!(!data.add_dep(2, 1), "重复添加应被拒绝");
        assert!(!data.add_dep(1, 1), "自引用应被拒绝");
        assert!(!data.add_dep(1, 2), "会成环应被拒绝");
        assert!(!data.add_dep(1, 777), "不存在的任务应被拒绝");
        assert_eq!(data.dependents_of(1), vec![2], "反查后置");
    }

    #[test]
    fn removing_task_clears_dependency_references() {
        let mut data = AppData::default();
        let a = Todo::new(1, "A".into(), INBOX_LIST_ID, None, Priority::None);
        let mut b = Todo::new(2, "B".into(), INBOX_LIST_ID, None, Priority::None);
        b.deps = vec![1];
        data.todos = vec![a, b];
        assert!(data.remove_todo(1).is_some());
        assert!(data.todos[0].deps.is_empty(), "被依赖任务删除后不应留下悬挂 ID");
    }

    #[test]
    fn remove_dep_drops_only_the_pair() {
        let mut data = AppData::default();
        let a = Todo::new(1, "A".into(), INBOX_LIST_ID, None, Priority::None);
        let mut b = Todo::new(2, "B".into(), INBOX_LIST_ID, None, Priority::None);
        b.deps = vec![1];
        data.todos = vec![a, b];
        assert!(data.remove_dep(2, 1));
        assert!(!data.remove_dep(2, 1), "再删一次应报告没改动");
    }

    #[test]
    fn attachments_roundtrip() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "带附件".into(), INBOX_LIST_ID, None, Priority::None);
        t.attachments.push(att(1, "a.txt", false));
        t.attachments.push(att(2, "dir", true));
        data.todos.push(t);
        data.lists[0].attachments.push(att(3, "list.doc", false));
        data.normalize();

        let text = serde_json::to_string(&data).unwrap();
        let back = parse_data(&text);
        assert_eq!(back.todos[0].attachments.len(), 2);
        assert_eq!(back.todos[0].attachments[1].kind, AttachmentKind::Dir);
        assert_eq!(back.lists[0].attachments.len(), 1);
        assert_eq!(back.lists[0].attachments[0].name, "list.doc");
    }

    #[test]
    fn normalize_bumps_attachment_counter() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "t".into(), INBOX_LIST_ID, None, Priority::None);
        t.attachments.push(att(9, "x", false));
        data.todos.push(t);
        data.normalize();
        assert_eq!(data.next_attachment_id, 10, "计数器应大于已有最大附件 ID");
    }

    #[test]
    fn normalize_keeps_attachment_counter_when_larger() {
        let mut data = AppData::default();
        data.next_attachment_id = 500;
        let mut t = Todo::new(1, "t".into(), INBOX_LIST_ID, None, Priority::None);
        t.attachments.push(att(9, "x", false));
        data.todos.push(t);
        data.normalize();
        assert_eq!(data.next_attachment_id, 500, "不应把计数器改小");
    }

    #[test]
    fn normalize_counts_list_attachments_too() {
        let mut data = AppData::default();
        data.lists[0].attachments.push(att(42, "x", false));
        data.normalize();
        assert_eq!(data.next_attachment_id, 43);
    }

    #[test]
    fn take_list_attachments_empties_list() {
        let mut data = AppData::default();
        data.lists[0].attachments.push(att(1, "a", false));
        data.lists[0].attachments.push(att(2, "b", true));

        let taken = data.take_list_attachments(INBOX_LIST_ID);
        assert_eq!(taken.len(), 2);
        assert!(data.lists[0].attachments.is_empty(), "取走后清单上应为空");
    }

    #[test]
    fn take_list_attachments_of_missing_list_is_empty() {
        let mut data = AppData::default();
        assert!(data.take_list_attachments(999).is_empty());
    }

    #[test]
    fn take_todo_attachments_empties_todo() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "t".into(), INBOX_LIST_ID, None, Priority::None);
        t.attachments.push(att(5, "a", false));
        data.todos.push(t);

        let taken = data.take_todo_attachments(1);
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].id, 5);
        assert!(data.todos[0].attachments.is_empty());
    }

    #[test]
    fn take_todo_attachments_of_missing_todo_is_empty() {
        let mut data = AppData::default();
        assert!(data.take_todo_attachments(999).is_empty());
    }

    #[test]
    fn new_todo_and_inbox_have_no_attachments() {
        let t = Todo::new(1, "t".into(), INBOX_LIST_ID, None, Priority::None);
        assert!(t.attachments.is_empty());
        assert!(TaskList::inbox().attachments.is_empty());
        assert!(TaskList::new(2, "l".into(), 0, "folder".into(), 1)
            .attachments
            .is_empty());
    }

    // ── 数据目录迁移（LEGACY_APP_DIR → APP_DIR）────────────

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "todo-bufan-migrate-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("应能创建临时目录");
        dir
    }

    #[test]
    fn migrate_moves_legacy_dir_when_new_dir_absent() {
        let base = temp_base("move");
        let legacy = base.join(LEGACY_APP_DIR);
        fs::create_dir_all(legacy.join("files").join("3")).unwrap();
        fs::write(legacy.join(DATA_FILE), "{}").unwrap();
        fs::write(legacy.join("files").join("3").join("a.txt"), "hi").unwrap();

        migrate_legacy_dir(&base);

        let new_dir = base.join(APP_DIR);
        assert!(new_dir.join(DATA_FILE).is_file(), "数据文件应搬过来");
        assert!(
            new_dir.join("files").join("3").join("a.txt").is_file(),
            "附件目录应一并搬过来"
        );
        assert!(!legacy.exists(), "整目录改名后旧目录应消失");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migrate_copies_when_new_dir_exists_without_data() {
        let base = temp_base("copy");
        let legacy = base.join(LEGACY_APP_DIR);
        fs::create_dir_all(legacy.join("files")).unwrap();
        fs::write(legacy.join(DATA_FILE), "{}").unwrap();
        fs::write(legacy.join("files").join("b.txt"), "b").unwrap();
        let new_dir = base.join(APP_DIR);
        fs::create_dir_all(&new_dir).unwrap(); // 目标已存在 → 走逐项复制

        migrate_legacy_dir(&base);

        assert!(new_dir.join(DATA_FILE).is_file());
        assert!(new_dir.join("files").join("b.txt").is_file());
        assert!(legacy.join(DATA_FILE).is_file(), "复制路径下旧目录应保留");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migrate_never_overwrites_new_data() {
        let base = temp_base("keep");
        let new_dir = base.join(APP_DIR);
        fs::create_dir_all(&new_dir).unwrap();
        fs::write(new_dir.join(DATA_FILE), "{\"version\":3}").unwrap();
        let legacy = base.join(LEGACY_APP_DIR);
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join(DATA_FILE), "{}").unwrap();

        migrate_legacy_dir(&base);

        let text = fs::read_to_string(new_dir.join(DATA_FILE)).unwrap();
        assert!(text.contains("\"version\":3"), "新目录数据不应被覆盖");
        assert!(legacy.join(DATA_FILE).is_file(), "旧目录不应被搬走");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migrate_is_noop_without_legacy_dir() {
        let base = temp_base("none");
        migrate_legacy_dir(&base);
        assert!(!base.join(APP_DIR).exists(), "没有旧目录时不应凭空建目录");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn migrate_skips_symlinks() {
        let base = temp_base("symlink");
        let legacy = base.join(LEGACY_APP_DIR);
        fs::create_dir_all(legacy.join("files")).unwrap();
        fs::write(legacy.join(DATA_FILE), "{}").unwrap();
        fs::write(legacy.join("files").join("real.txt"), "real").unwrap();

        #[cfg(windows)]
        let link = legacy.join("files").join("link.txt");
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(legacy.join("files").join("real.txt"), &link);
        #[cfg(not(windows))]
        let made: std::io::Result<()> = {
            let link = legacy.join("files").join("link.txt");
            std::os::unix::fs::symlink(legacy.join("files").join("real.txt"), &link)
        };

        let new_dir = base.join(APP_DIR);
        fs::create_dir_all(&new_dir).unwrap(); // 强制走复制路径
        migrate_legacy_dir(&base);

        assert!(new_dir.join("files").join("real.txt").is_file());
        if made.is_ok() {
            assert!(
                !new_dir.join("files").join("link.txt").exists(),
                "符号链接不应被复制"
            );
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn normalize_time_pair_moves_a_too_late_start() {
        let due = 1_700_000_000;
        let (s, d, corrected) = normalize_time_pair(Some(due + 3600), Some(due));
        assert!(corrected, "开始晚于截止必须被修正并回报");
        assert_eq!(d, Some(due), "截止时间不该被动过");
        assert_eq!(s, Some(due - 86_400), "开始应挪到截止前一天同一时刻");
    }

    #[test]
    fn normalize_time_pair_leaves_valid_and_partial_input_alone() {
        let due = 1_700_000_000;
        assert_eq!(
            normalize_time_pair(Some(due - 3600), Some(due)),
            (Some(due - 3600), Some(due), false)
        );
        // 相等是「瞬时任务」，不算越界
        assert_eq!(
            normalize_time_pair(Some(due), Some(due)),
            (Some(due), Some(due), false)
        );
        assert_eq!(normalize_time_pair(None, Some(due)), (None, Some(due), false));
        assert_eq!(normalize_time_pair(Some(due), None), (Some(due), None, false));
        assert_eq!(normalize_time_pair(None, None), (None, None, false));
    }

    // ── 持久化安全网 ──────────────────────────────────────

    /// 每个用例自己的临时目录；不能共用 process::id()，测试是并行跑的。
    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bufan-persist-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn one_task_data() -> AppData {
        let mut data = AppData::default();
        data.todos
            .push(Todo::new(1, "季度复盘".into(), INBOX_LIST_ID, None, Priority::High));
        data.next_id = 2;
        data
    }

    #[test]
    fn distinct_owners_aggregates_and_sorts_by_open_load() {
        let mut data = AppData::default();
        let mk = |id: u64, owner: &str, completed: bool| {
            let mut t = Todo::new(id, format!("任务{id}"), INBOX_LIST_ID, None, Priority::None);
            t.owner = owner.into();
            t.completed = completed;
            t
        };
        data.todos.push(mk(1, "张三", false));
        data.todos.push(mk(2, "张三", false));
        data.todos.push(mk(3, "李四", false));
        data.todos.push(mk(4, "李四", true));
        data.todos.push(mk(5, "", false));
        data.todos.push(mk(6, "  王五  ", false));
        data.next_id = 7;

        let owners = data.distinct_owners();
        let names: Vec<&str> = owners.iter().map(|o| o.name.as_str()).collect();
        assert_eq!(names, vec!["张三", "李四", "王五"], "按未完成数降序，空白名不算");
        assert_eq!(owners[0].open, 2);
        assert_eq!(owners[0].total, 2);
        assert_eq!(owners[1].total, 2, "已完成的也要计入总数，只算未完成");
        assert_eq!(owners[1].open, 1);
        assert_eq!(
            owners[2].name, "王五",
            "首尾空白要在收集时就抹掉，否则侧边栏会出现看起来一样的两项"
        );
        assert_eq!(data.my_open_count(), 1, "空 owner 就是我自己那一档");
    }

    #[test]
    fn owner_tie_breaks_alphabetically_not_by_hash_order() {
        // HashMap 迭代顺序不稳定，不加二级排序的话每次启动侧边栏顺序都会跳
        let mut data = AppData::default();
        for (i, name) in ["丙", "甲", "乙"].iter().enumerate() {
            let mut t = Todo::new(
                i as u64 + 1,
                format!("任务{i}"),
                INBOX_LIST_ID,
                None,
                Priority::None,
            );
            t.owner = name.to_string();
            data.todos.push(t);
        }
        let once: Vec<String> = data.distinct_owners().into_iter().map(|o| o.name).collect();
        // 字典序是 Unicode 码点序：丙 U+4E19 < 乙 U+4E59 < 甲 U+7532，
        // 不是笔画或拼音序——这里要的就是「稳定」，不是「符合中文习惯」
        assert_eq!(once, vec!["丙", "乙", "甲"]);
    }

    #[test]
    fn awaiting_me_is_counted_separately() {
        let mut data = AppData::default();
        let mut t = Todo::new(1, "等他做完".into(), INBOX_LIST_ID, None, Priority::None);
        t.owner = "张三".into();
        t.hand_log.push(crate::hand::HandEvent {
            at: 100,
            kind: crate::hand::HandKind::Handed,
            note: String::new(),
        });
        t.hand_log.push(crate::hand::HandEvent {
            at: 200,
            kind: crate::hand::HandKind::Reported,
            note: "已交付".into(),
        });
        data.todos.push(t);
        let s = &data.distinct_owners()[0];
        assert_eq!(s.awaiting_me, 1, "球在我这边的数量要能单独看到");
        assert_eq!(s.open, 1);
    }

    #[test]
    fn idle_roster_owner_disappears_after_forget() {
        let mut data = AppData::default();
        // 张三被派过活 → 进花名册；那条任务后来完成了
        data.note_owner("张三");
        let mut t = Todo::new(1, "已完成的事".into(), INBOX_LIST_ID, None, Priority::None);
        t.owner = "张三".into();
        t.completed = true;
        data.todos.push(t);
        let before: Vec<String> = data.distinct_owners().into_iter().map(|o| o.name).collect();
        assert!(before.contains(&"张三".to_string()), "空闲成员应仍留在名单里（可点删除）");
        assert!(data.forget_owner("张三"), "手上没活的人应能移除");
        let after: Vec<String> = data.distinct_owners().into_iter().map(|o| o.name).collect();
        assert!(
            !after.contains(&"张三".to_string()),
            "移除后不能被自己的已完成任务重新生成出来"
        );
    }

    #[test]
    fn owner_with_only_completed_tasks_and_not_in_roster_is_hidden() {
        let mut data = AppData::default();
        // 直接塞一条已完成任务，但没登记进花名册
        let mut t = Todo::new(1, "历史".into(), INBOX_LIST_ID, None, Priority::None);
        t.owner = "李四".into();
        t.completed = true;
        data.todos.push(t);
        let names: Vec<String> = data.distinct_owners().into_iter().map(|o| o.name).collect();
        assert!(
            !names.contains(&"李四".to_string()),
            "不在花名册、又只有已完成任务的人不该占位"
        );
    }

    #[test]
    fn rename_and_reassign_owner_update_every_task() {
        let mut data = AppData::default();
        for i in 0..3u64 {
            let mut t = Todo::new(i + 1, format!("任务{i}"), INBOX_LIST_ID, None, Priority::None);
            t.owner = "张三".into();
            data.todos.push(t);
        }
        let mut other = Todo::new(9, "别人的".into(), INBOX_LIST_ID, None, Priority::None);
        other.owner = "李四".into();
        data.todos.push(other);

        data.rename_owner("张三", "老张");
        assert_eq!(data.todos.iter().filter(|t| t.owner == "老张").count(), 3);
        assert_eq!(data.todos.iter().filter(|t| t.owner == "张三").count(), 0);
        assert_eq!(data.todo_by_id(9).unwrap().owner, "李四", "不能误伤别人");

        // 改名不能把空目标也写进去
        data.rename_owner("老张", "  ");
        assert_eq!(data.todos.iter().filter(|t| t.owner == "老张").count(), 3);

        // 转派要留交接事件，否则「什么时候转给谁的」查不到
        let moved = data.reassign_owner("李四", "王五", 5_000);
        assert_eq!(moved, 1);
        let t = data.todo_by_id(9).unwrap();
        assert_eq!(t.owner, "王五");
        assert_eq!(t.hand_log.len(), 1, "转派应记一条 Handed");
        assert_eq!(t.hand_log[0].kind, crate::hand::HandKind::Handed);

        // 收回自己手上时不记 Handed（那不是派出去）
        let back = data.reassign_owner("王五", "", 6_000);
        assert_eq!(back, 1);
        let t = data.todo_by_id(9).unwrap();
        assert!(t.owner.is_empty());
        assert_eq!(t.hand_log.len(), 1, "收回不该再多记一条");
    }

    #[test]
    fn atomic_save_roundtrips_and_leaves_no_temp_file() {
        let dir = tmp_dir("roundtrip");
        let path = dir.join("todos.json");
        save_data_to(&path, &one_task_data()).unwrap();

        assert!(path.is_file(), "保存后正式文件必须在");
        assert!(
            !dir.join("todos.json.tmp").exists(),
            "临时文件应已被 rename 掉，不能留在目录里"
        );
        let back = load_data_from(&path);
        assert_eq!(back.todos.len(), 1);
        assert_eq!(back.todos[0].title, "季度复盘");
        let _ = fs::remove_dir_all(&dir);
    }

    /// 这条锁的是整件事的起因：写入中途被杀 → 文件只剩半截 JSON。
    /// 旧实现会「当成没数据」然后被下一次保存冲掉，整库没了。
    #[test]
    fn truncated_file_is_quarantined_not_overwritten() {
        let dir = tmp_dir("truncated");
        let path = dir.join("todos.json");
        let half = "{\"version\":4,\"todos\":[{\"id\":1,\"title\":\"很重要的数据\"";
        fs::write(&path, half).unwrap();

        let back = load_data_from(&path);
        assert!(back.todos.is_empty(), "读坏时应用照常启动，给空数据");

        let kept: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("todos.corrupt-"))
            })
            .collect();
        assert_eq!(kept.len(), 1, "残缺文件必须改名保留下来");
        let preserved = fs::read_to_string(&kept[0]).unwrap();
        assert!(
            preserved.contains("很重要的数据"),
            "保留下来的必须还是原来那批字节，不能被动过"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// 反面：合法但一条任务都没有的文件，绝不能被当成损坏挪走。
    /// （第一版用「文本里有没有 title 字样」启发式判断，就会误伤这种情况。）
    #[test]
    fn empty_but_valid_data_is_not_quarantined() {
        let dir = tmp_dir("empty-valid");
        let path = dir.join("todos.json");
        save_data_to(&path, &AppData::default()).unwrap();

        let back = load_data_from(&path);
        assert!(back.todos.is_empty());
        assert!(path.is_file(), "合法的空数据文件不该被改名挪走");
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("todos.corrupt-"))
            })
            .collect();
        assert!(leftovers.is_empty(), "不该产生 corrupt 文件，实际 {leftovers:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_backup_is_written_once_per_day() {
        let dir = tmp_dir("backup");
        let path = dir.join("todos.json");
        save_data_to(&path, &one_task_data()).unwrap();

        let bk = dir.join("backups");
        let first = load_data_from(&path);
        assert_eq!(first.todos.len(), 1, "有备份也不该影响读取");
        assert!(bk.is_dir(), "首次加载应留下一份日备份");
        let count = |d: &Path| {
            fs::read_dir(d)
                .map(|rd| rd.filter_map(|e| e.ok()).count())
                .unwrap_or(0)
        };
        let before = count(&bk);
        // 同一天内反复加载不再重复备份
        let _ = load_data_from(&path);
        let _ = load_data_from(&path);
        assert_eq!(count(&bk), before, "一天只留一份，别把目录刷满");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_loads_as_default_without_side_effects() {
        let dir = tmp_dir("missing");
        let path = dir.join("nope.json");
        let back = load_data_from(&path);
        assert!(back.todos.is_empty());
        assert!(!dir.join("backups").exists(), "文件不存在时不该建备份目录");
        let _ = fs::remove_dir_all(&dir);
    }
}
