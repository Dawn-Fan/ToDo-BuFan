#![windows_subsystem = "windows"]

//! todo-bufan（应用名「Todo不烦」）—— 用 Rust + GPUI 构建的四栏待办应用。
//!
//! 四栏布局：
//! 1. 最左窄图标栏：视图切换（任务 / 甘特图 / 统计）与全局操作；
//! 2. 清单导航栏：智能清单、自定义清单、标签；
//! 3. 任务列表：分组、优先级色条、圆形复选框；
//! 4. 任务详情：标题、子任务、时间、优先级、标签、备注。
//!
//! 支持中文自然语言时间（如「今天10点」）、子任务进度、开始时间与本地 JSON 持久化。
//! 清单与任务都可以挂附件：按钮选择、Ctrl+V 粘贴、文件拖入三种方式。

mod autostart;
mod cli;
mod deps;
mod drag_overlay;
mod files;
mod gantt;
mod hand;
mod logic;
mod model;
mod nl_time;
mod people;
mod pipeline_drag;
mod pipeline_hit;
mod single_instance;
mod theme;
mod tray;
mod view;
mod views;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration as StdDuration;

use chrono::{Datelike, Duration, Local, NaiveDate, Timelike};
use gpui_kit::component::input::InputState;
use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_apple_hig::{MacAccentColor, apply_apple_theme};
use cli::{LaunchArgs, NavArg};
use files::Attachment;
use model::{AppData, INBOX_LIST_ID, Priority, Requirement, Subtask, TaskList, Todo, load_data, save_data};
use nl_time::parse_natural;

pub use logic::{Group, SmartList, due_label, group_of, start_of_day, truncate};
use view::palette::Palette;

/// 附件挂在哪一级上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachTarget {
    /// 挂在清单上
    List(u64),
    /// 挂在任务上
    Todo(u64),
}

/// 自己实现 u_strlen（计算以 0 结尾的 UTF-16 字符串长度），覆盖 GPUI 上游
/// 经 windows crate 引入的同名导入。
#[no_mangle]
pub unsafe extern "system" fn u_strlen(s: *const u16) -> i32 {
    let mut p = s;
    let mut len: i32 = 0;
    while *p != 0 {
        len += 1;
        p = p.add(1);
    }
    len
}

/// 主视图：任务列表 / 日历 / 甘特图 / 统计。
///
/// 定义在 [`views`]（那里还带了图标栏小字和悬停说明），这里沿用 `ViewMode`
/// 这个名字，免得一次改名铺满整个 `src/view`。
pub use views::MainView as ViewMode;

/// 左侧导航选中项。定义在 [`logic`]（那里同时推导它在各视图里的作用），
/// 这里沿用旧名字，免得视图层跟着搬家。
pub use logic::Nav;

/// 优先级对应的旗子颜色。
pub fn priority_color(p: Priority) -> u32 {
    match p {
        Priority::High => view::palette::FLAG_HIGH,
        Priority::Medium => view::palette::FLAG_MEDIUM,
        Priority::Low => view::palette::FLAG_LOW,
        Priority::None => view::palette::FLAG_NONE,
    }
}

/// 时间浮层当前编辑的是哪一端。
///
/// 浮层里只有一套日期格和一组时分滚轮，靠这个开关决定作用在开始还是截止上——
/// 复制两套控件既放不下，也会让「改了哪个」变得含糊。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopTarget {
    Start,
    Due,
}

impl PopTarget {
    pub fn label(self) -> &'static str {
        match self {
            PopTarget::Start => "开始",
            PopTarget::Due => "截止",
        }
    }

    /// 默认编辑截止：这是用得最多的一端，也保持老用户的肌肉记忆。
    pub fn default_target() -> PopTarget {
        PopTarget::Due
    }
}

/// 应用主状态。
/// 甘特图进行中的拖拽。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GanttDrag {
    pub todo_id: u64,
    pub mode: gantt::DragMode,
    /// 鼠标按下时的窗口客户区 X 坐标。
    pub grab_x: f32,
    /// 拖拽产生的时间位移（秒）。overlay 每帧只更新它。
    pub delta_secs: i64,
}

/// 看板一次跨列拖拽的状态。
///
/// `hover` 只在 overlay 里跟着鼠标移动同步，松手时 `commit_pipeline_drag` 按它落阶段。
/// 外层 `None` = 指针不在任何列上（取消）；`Some(None)` = 悬停未归类列；`Some(Some(id))` = 阶段列。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PipelineDrag {
    pub req_id: u64,
    pub hover: Option<Option<u64>>,
}

pub struct TodoApp {
    pub data: AppData,
    pub view_mode: ViewMode,
    pub nav: Nav,
    /// 新建任务输入框
    pub title_input: Entity<InputState>,
    /// 详情面板：备注输入框
    pub notes_input: Entity<InputState>,
    /// 详情面板：新增子任务输入框
    pub subtask_input: Entity<InputState>,
    /// 详情面板：新增标签输入框
    pub tag_input: Entity<InputState>,
    /// 详情面板：添加前置任务输入框
    pub dep_input: Entity<InputState>,
    /// 时间浮层里的自然语言输入框
    pub time_input: Entity<InputState>,
    /// 详情面板里的负责人输入框
    pub owner_input: Entity<InputState>,
    /// 时间浮层当前展示的月份。`None` 表示跟随该任务的截止时间。
    pub time_pop_month: Option<NaiveDate>,
    /// 时间浮层当前在编辑哪一端。需求：开始时间也要能单独设，
    /// 而浮层只有一个日期格 + 一组滚轮，所以用「切端」而不是复制两套控件。
    pub time_pop_target: PopTarget,
    /// 新建任务时选中的优先级
    pub new_priority: Priority,
    /// 「添加任务」下方是否展开时间/标签设置
    pub add_expanded: bool,
    /// 右侧详情面板当前选中的任务
    pub selected: Option<u64>,
    /// 清单管理：正在编辑的清单 ID；None 表示未在编辑
    pub editing_list: Option<u64>,
    /// 新建清单的名称输入框
    pub list_name_input: Entity<InputState>,
    /// 新建清单时选中的颜色
    pub new_list_color: u32,
    /// 是否显示「新建清单」表单
    pub show_new_list: bool,
    /// 甘特图缩放档位：0=日 1=周 2=月
    pub gantt_zoom: u8,
    /// 甘特图窗口锚点日；None 表示跟随今天
    pub gantt_anchor: Option<NaiveDate>,
    /// 甘特图自带的筛选条件（仅内存，不写数据文件）
    pub gantt_filter: gantt::GanttFilter,
    /// 日历视图展示的月份（当月 1 日）。`None` 表示跟随今天。
    pub calendar_month: Option<NaiveDate>,
    /// 提醒中心面板是否展开（图标栏铃铛）
    pub reminder_open: bool,
    /// 提醒面板的顶部位置：按窗口高度倒推，让它贴在铃铛上方，
    /// 又不会因为 GPUI 的 `bottom` 在这里不生效而被窗口下缘裁掉。
    pub reminder_top: f32,
    /// 每日摘要横幅内容；`Some` 时主区顶部显示一条可关闭的「今天该看的」。
    /// 是否自动出现由 `settings.daily_digest` 决定，`data.last_digest` 保证一天只弹一次。
    pub digest: Option<crate::logic::Digest>,
    /// 甘特图时间轴可用像素宽，由 render 每帧按窗口宽度推算。
    /// 日档要用它把 24 小时铺满，而不是留一堆空白或凭空多出横向滚动。
    pub gantt_avail_w: f32,
    /// 甘特图进行中的拖拽；None 表示没在拖
    pub gantt_drag: Option<GanttDrag>,
    /// 拖拽预览的共享状态：overlay 每帧读它，主视图不需要重建。
    pub gantt_preview: Rc<RefCell<Option<drag_overlay::GanttPreview>>>,
    /// 预览 overlay 的弱引用，避免 TodoApp ↔ overlay 形成强引用环。
    pub gantt_overlay: Option<WeakEntity<drag_overlay::GanttDragOverlay>>,
    /// 甘特图左右两列的纵向滚动句柄：任务树与条形列各一个 uniform_list
    /// 共享它，保证两列同步滚动、且滚动只惰性合成可见行而不是重建整树。
    pub gantt_scroll: UniformListScrollHandle,
    /// 刚提交过拖拽的条形 id，用于吃掉拖拽收尾时补发的那次 click。
    pub gantt_drag_moved: Option<u64>,
    /// 甘特图「跳到指定日期」输入框
    pub gantt_jump_input: Entity<InputState>,
    /// 看板跨列拖拽的当前拖拽（None = 没在拖）
    pub pipeline_drag: Option<PipelineDrag>,
    /// 拖拽预览（overlay 与主视图共享；`None` 时 overlay 渲染空、不拦命中）
    pub pipeline_preview: Rc<RefCell<Option<pipeline_drag::PipelinePreview>>>,
    /// overlay 实体弱引用，按下起拖时 notify 它，与 gantt_overlay 同构
    pub pipeline_overlay: Option<WeakEntity<pipeline_drag::PipelineDragOverlay>>,
    /// 每列在 prepaint 阶段回填的真实绘制矩形（stage 键），松手时据此命中落点列
    pub pipeline_col_bounds: Rc<RefCell<HashMap<Option<u64>, pipeline_hit::ColRect>>>,
    /// 刚拖完的需求 id，让紧随其后的那次 click 认账并跳过（别顺带选中详情面板）
    pub pipeline_drag_moved: Option<u64>,
    /// 侧边栏是否收起
    pub sidebar_collapsed: bool,
    /// 已展开的目录型附件 ID
    pub expanded_attachments: Vec<u64>,
    pub focus_handle: FocusHandle,
    /// 输入解析反馈（成功/失败提示）。
    pub hint: Option<SharedString>,
    pub is_dark: bool,
    /// 滚动条显示模式：0 = 滚动时、1 = 悬停、2 = 常驻（默认）。
    /// 用 u8 而不是直接存库枚举，是为了持久化时不依赖第三方类型的 serde 实现。
    /// 回收站里等待二次确认的那条。切换导航 / 视图时清掉，
    /// 免得「确认删除」的待命状态悄悄留到别的列表上。
    pub pending_purge: Option<u64>,
    /// 回收站「清空」的二次确认待命状态。
    pub pending_empty_trash: bool,
    /// 设置面板是否展开（占用右侧详情栏，与选中任务互斥）。
    pub show_settings: bool,
    /// 等用户重启生效（搬家 / 恢复之后置位），用来显示「立即重启」按钮。
    pub pending_restart: bool,
    /// 已验货、等待二次确认的备份文件夹。
    pub pending_import: Option<PathBuf>,
    // ── 人员档案视图（v9）────────────────────────────────
    pub selected_person: Option<u64>,
    /// 正在就地编辑的单元格：(人员 ID, 列 key)。同一时刻只允许一格，
    /// 否则每格都要一个 InputState，实体数量随表格增长。
    pub editing_cell: Option<(u64, String)>,
    pub cell_input: Entity<InputState>,
    /// 已展开的敏感单元格。30 秒后整体收回，见 `expire_reveals`。
    pub revealed_cells: std::collections::HashSet<(u64, String)>,
    pub reveals_at: i64,
    pub show_field_dialog: bool,
    pub new_field_input: Entity<InputState>,
    pub new_field_secret: bool,
    /// 二次确认待命：删除档案 / 删除自定义列都是不可逆的。
    pub pending_person_delete: Option<u64>,
    pub pending_field_delete: Option<String>,
    // ── 流水线看板（v10）────────────────────────────────
    /// 阶段管理面板是否展开（内联在看板顶部，不用弹窗）。
    pub show_stage_manage: bool,
    /// 正在就地改名的阶段 ID。
    pub editing_stage: Option<u64>,
    /// 阶段改名输入框（一格共用一个，进编辑态灌入当前名）。
    pub stage_name_input: Entity<InputState>,
    /// 新建阶段名称输入框。
    pub new_stage_input: Entity<InputState>,
    /// 是否展开「新建阶段」表单。
    pub show_new_stage: bool,
    /// 新建阶段选中的颜色。
    pub new_stage_color: u32,
    /// 二次确认待删的阶段 ID（删除不可逆，先把其任务退回未归类）。
    pub pending_stage_delete: Option<u64>,
    // ── 流水线看板 · 需求（B 方案）──────────────────────
    /// 看板右侧详情面板当前选中的需求。
    pub selected_requirement: Option<u64>,
    /// ＋新需求 标题输入框。
    pub new_req_input: Entity<InputState>,
    /// 需求详情里「＋开发任务」输入框。
    pub dev_task_input: Entity<InputState>,
    /// 需求字段就地编辑输入框（title/owner/source/due 共用一个）。
    pub req_field_input: Entity<InputState>,
    /// 正在编辑的需求字段：(需求 ID, 字段名)。
    pub editing_req_field: Option<(u64, &'static str)>,
    // ── 开发任务就地编辑（需求详情内）──────────────────
    /// 正在展开编辑的开发任务 ID。
    pub editing_dev_task: Option<u64>,
    /// 编辑态的标题 / 期望完成 / 备注三个输入（负责人、优先级点击即时生效，不需输入）。
    pub dev_title_input: Entity<InputState>,
    pub dev_due_input: Entity<InputState>,
    pub dev_notes_input: Entity<InputState>,
    pub scrollbar_mode: u8,
    /// 关闭行为的镜像。关闭钩子的闭包在实体建好之前就要注册，
    /// 里面读不到 `self.data.settings`，所以用共享 Cell 传值。
    pub close_mode: Rc<std::cell::Cell<CloseMode>>,
    /// 托盘图标是否真的挂上了。为 false 时关闭只能降级成最小化。
    pub tray_ready: bool,
    /// 当前时间戳缓存，避免一次渲染内多次系统调用导致分组不一致。
    pub now: i64,
}

/// 窗口根视图：主界面缓存复用，拖拽 overlay 独立刷新。
///
/// GPUI 0.3.9 的 root 每次 draw 都会重新执行 render；把重型 TodoApp 放到
/// `Entity::cached` 后，overlay 的 notify 只会让这层轻量 root 重建，TodoApp
/// 的整棵元素树会复用旧 paint/layout，直到拖拽结束提交时再失效一次。
struct AppRoot {
    app: Entity<TodoApp>,
    overlay: Entity<drag_overlay::GanttDragOverlay>,
    pipeline_overlay: Entity<pipeline_drag::PipelineDragOverlay>,
}

impl Render for AppRoot {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(self.app.clone().cached(StyleRefinement::default().size_full()))
            .child(self.overlay.clone())
            .child(self.pipeline_overlay.clone())
    }
}

impl Focusable for TodoApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// 点关闭按钮时怎么办。
///
/// 刻意做成**一个**状态而不是「设置值 + 托盘是否可用」两个布尔：
/// 后者要在关闭回调里现算组合，两处能改同一个决定就一定会漂（§4.20）。
/// 启动时算一次，设置变化时重算一次。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseMode {
    /// 直接退出
    Quit,
    /// 退到右下角托盘，程序继续活着
    Tray,
    /// 托盘没起来时的降级：最小化到任务栏。
    /// 绝不能降级成「隐藏但没有托盘」——那是找不回来的死局。
    Minimize,
}

/// 设置面板里可操作的项。用一个枚举而不是字符串，
/// 免得界面和状态之间靠拼写对得上、拼错了静默无效。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKey {
    Dark,
    ScrollbarMode,
    DefaultView,
    DefaultZoom,
    ReminderPerGroup,
    ChaseGraceDays,
    BarTitleChars,
    CalendarCellMax,
    TrashKeepDays,
    TrashKeepCount,
    BackupKeep,
    TagsPerRow,
    Autostart,
    CloseToTaskbar,
    SmoothMode,
}

/// 把设置里存的视图编号还原成 `MainView`。越界值返回 `None`，
/// 让调用方回落到默认，而不是 panic 或乱映射到一个没见过的视图。
fn view_from_setting(v: u8) -> Option<ViewMode> {
    ViewMode::ALL.get(v as usize).copied()
}

impl TodoApp {
    fn new(window: &mut Window, cx: &mut Context<Self>, args: &LaunchArgs) -> Self {
        let mut data = load_data();
        let gantt_preview = Rc::new(RefCell::new(None));
        let pipeline_preview = Rc::new(RefCell::new(None));
        let pipeline_col_bounds = Rc::new(RefCell::new(HashMap::new()));
        // 自启动的真实状态在注册表里，不在我们存的那个布尔里。
        // 用户可能手动删了 Run 键、换了 exe 位置、或上次写入被拦。
        // 不回读的话界面会长期显示「已开启」而实际不会自启。
        if let Ok(exe) = std::env::current_exe() {
            data.settings.autostart = autostart::is_enabled(&exe);
        }
        // 启动时回收超期 / 超量的条目。放在加载而不是每次删除时做：
        // 回收站的清理是「慢慢堆积」的问题，没必要为每条删除都扫一遍全表。
        // 保留策略本身来自设置
        let purged = data.prune_trash(
            Local::now().timestamp(),
            data.settings.trash_keep_days,
            data.settings.trash_keep_count,
        );
        let mut purged_note: Option<String> = None;
        if purged > 0 {
            // 落盘失败不影响本次运行（内存里已经是对的），但必须说出来——
            // 否则下次启动又会清一遍，用户看到的是「回收站自己反复少东西」
            match save_data(&data) {
                Ok(()) => {
                    purged_note =
                        Some(format!("回收站已自动清理 {purged} 项（超过保留期或数量上限）"));
                }
                Err(e) => {
                    purged_note = Some(format!("回收站自动清理后保存失败：{e}"));
                }
            }
        }
        // `data` 会被 move 进下面的结构体，所以要先把它影响的几个初始值取出来
        let init_dark = data.settings.dark;
        let init_scrollbar = data.settings.scrollbar_mode;
        let init_default_view = view_from_setting(data.settings.default_view);
        let init_default_zoom = match data.settings.default_zoom {
            0 => 0,
            2 => 2,
            _ => 1,
        };
        // 托盘：GPUI 0.3.9 没有任何 tray API（gpui-pre / gpui-base / gpui-kit 里
        // grep 'tray' 命中 0 个文件），所以 `tray.rs` 自己开线程调 Shell_NotifyIcon。
        // 返回值必须当回事——图标没挂上却把窗口藏了，用户就找不回来了。
        let tray_ready = tray::spawn();
        // 失败阶段直接打到提示条上。没有这一行，外部只能看到「托盘没起来」，
        // 猜不出是注册窗口类、建消息窗口、造图标还是 Shell_NotifyIcon 被拒——
        // 而这四种的原因和修法完全不同。
        let tray_hint: Option<SharedString> = if tray_ready {
            None
        } else {
            Some(SharedString::from(format!(
                "托盘不可用：{}（Win32 错误 {}）",
                tray::failure_hint(tray::last_failure()),
                tray::last_win32_error()
            )))
        };
        let init_close_mode = if !data.settings.close_to_taskbar {
            CloseMode::Quit
        } else if tray_ready {
            CloseMode::Tray
        } else {
            CloseMode::Minimize
        };
        // 拦截关闭按钮。用共享 Cell 传值，因为关闭钩子的闭包在实体建好之前就要注册。
        let close_cell = Rc::new(std::cell::Cell::new(init_close_mode));
        {
            let cell = Rc::clone(&close_cell);
            window.on_window_should_close(cx, move |window, _cx| match cell.get() {
                CloseMode::Quit => true,
                CloseMode::Minimize => {
                    window.minimize_window();
                    false
                }
                CloseMode::Tray => {
                    // 隐藏失败时宁可退出，也不要留下一个看不见又没托盘入口的窗口
                    if tray::hide_main() {
                        false
                    } else {
                        true
                    }
                }
            });
        }

        let title_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("添加任务，例如：今天10点开会")
        });
        let notes_input = cx.new(|cx| InputState::new(window, cx).placeholder("添加备注…"));
        let subtask_input = cx.new(|cx| InputState::new(window, cx).placeholder("添加子任务"));
        let tag_input = cx.new(|cx| InputState::new(window, cx).placeholder("添加标签"));
        let dep_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索前置任务"));
        let time_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("如：下周三下午3点 / 12月25日 09:30"));
        let owner_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("输入负责人姓名后点指派"));
        // 人员视图：一格共用一个输入实体，进入编辑态时把该格的值灌进去。
        let cell_input = cx.new(|cx| InputState::new(window, cx));
        let new_field_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("新字段名，例如：工位"));
        let list_name_input = cx.new(|cx| InputState::new(window, cx).placeholder("清单名称"));
        let gantt_jump_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("跳到：下周一 / 2027-01-05"));
        // 流水线：改名一格共用一个输入实体；新建阶段一个独立输入。
        let stage_name_input = cx.new(|cx| InputState::new(window, cx));
        let new_stage_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("新阶段名，例如：灰度中"));
        // 流水线需求：新建需求 / 加开发任务 / 就地改字段各用一个输入实体。
        let new_req_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("新需求标题，回车创建"));
        let dev_task_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("开发任务标题，回车添加"));
        let req_field_input = cx.new(|cx| InputState::new(window, cx));
        // 开发任务就地编辑：标题 / 期望完成 / 备注各一个输入。
        let dev_title_input = cx.new(|cx| InputState::new(window, cx));
        let dev_due_input = cx.new(|cx| InputState::new(window, cx).placeholder("期望完成，如 2027-01-05 18:00"));
        let dev_notes_input = cx.new(|cx| InputState::new(window, cx).placeholder("备注 / 验收要点"));

        // 启动参数里的导航项可能已经不存在（比如清单被删了），降级到「所有」并给出提示
        let mut hint: Option<SharedString> = None;
        let nav = match &args.nav {
            None => Nav::Smart(SmartList::All),
            Some(NavArg::Smart(name)) => match SmartList::from_name(name) {
                Some(s) => Nav::Smart(s),
                None => {
                    hint = Some(SharedString::from(format!(
                        "未知的智能清单「{name}」，已改为「所有」"
                    )));
                    Nav::Smart(SmartList::All)
                }
            },
            Some(NavArg::List(id)) => {
                if data.list_by_id(*id).is_some() {
                    Nav::List(*id)
                } else {
                    hint = Some(SharedString::from(format!(
                        "找不到清单 #{id}，已改为「所有」"
                    )));
                    Nav::Smart(SmartList::All)
                }
            }
            Some(NavArg::Tag(name)) => Nav::Tag(name.clone()),
        };

        // 甘特图的档位与锚点同样可由启动参数指定，便于直接复核某一档的渲染
        // 启动参数优先，其次用户设置，最后才是硬编码默认——
        // 否则「设置里改了默认视图但下次打开还是任务列表」就成了改了没反应
        let gantt_zoom = args.zoom.unwrap_or_else(|| init_default_zoom);
        let gantt_anchor = args.date.as_deref().and_then(|text| {
            parse_natural(text)
                .or_else(|| model::parse_due(text))
                .map(gantt::today_from_ts)
        });
        if args.date.is_some() && gantt_anchor.is_none() {
            hint = Some(
                format!(
                    "无法识别 --date 里的日期「{}」，已按今天显示",
                    args.date.as_deref().unwrap_or_default()
                )
                .into(),
            );
        }

        // 回收站自动清理的结果优先显示：它是「数据少了」的解释，
        // 比启动参数那类提示更要紧，不写清楚用户会以为东西被删丢了
        if let Some(note) = purged_note {
            hint = Some(SharedString::from(note));
        }

        // 甘特图初始筛选：默认隐藏已完成，两个开关可按启动参数翻转
        let mut gantt_filter = gantt::GanttFilter::default();
        if args.show_completed {
            gantt_filter.hide_completed = false;
        }
        if args.only_overdue {
            gantt_filter.only_overdue = true;
        }
        if let Some(names) = &args.priorities {
            let mut bits = 0u8;
            for name in names {
                bits |= match name.as_str() {
                    "high" => gantt::priority_bit(Priority::High),
                    "medium" => gantt::priority_bit(Priority::Medium),
                    "low" => gantt::priority_bit(Priority::Low),
                    _ => gantt::priority_bit(Priority::None),
                };
            }
            gantt_filter.priorities = bits;
        }
        // 清单筛选的唯一入口是侧边栏（阶段 D），所以初始值也从导航项推导，
        // 这样 `--nav=list:3 --view=gantt` 能直接复核「只看某个清单的排期」。
        gantt_filter.list_ids = logic::list_ids_from_nav(&nav);

        let mut app = Self {
            data,
            view_mode: args.view.or_else(|| init_default_view).unwrap_or(ViewMode::Tasks),
            nav,
            title_input,
            notes_input,
            subtask_input,
            tag_input,
            dep_input,
            time_input,
            owner_input,
            time_pop_month: None,
            time_pop_target: PopTarget::default_target(),
            new_priority: Priority::None,
            add_expanded: false,
            selected: None,
            editing_list: None,
            list_name_input,
            new_list_color: view::palette::LIST_COLORS[0],
            show_new_list: false,
            gantt_zoom,
            gantt_anchor,
            gantt_filter,
            reminder_open: false,
            calendar_month: None,
            reminder_top: 480.0,
            digest: None,
            // 首帧的占位值，真正的宽度在 render 里按窗口实测刷新
            gantt_avail_w: gantt::Zoom::DAY_MIN_WIDTH,
            gantt_drag: None,
            gantt_preview,
            gantt_overlay: None,
            gantt_scroll: UniformListScrollHandle::new(),
            gantt_drag_moved: None,
            gantt_jump_input,
            pipeline_drag: None,
            pipeline_preview,
            pipeline_overlay: None,
            pipeline_col_bounds,
            pipeline_drag_moved: None,
            sidebar_collapsed: false,
            expanded_attachments: Vec::new(),
            focus_handle: cx.focus_handle(),
            // 托盘失败优先显示：它意味着一个功能整个不可用，比导航降级更该被看到
            hint: tray_hint.or(hint),
            is_dark: args.dark || init_dark,
            scrollbar_mode: init_scrollbar,
            close_mode: close_cell,
            tray_ready,
            pending_purge: None,
            pending_empty_trash: false,
            show_settings: args.settings,
            pending_restart: false,
            pending_import: None,
            selected_person: None,
            editing_cell: None,
            cell_input,
            revealed_cells: std::collections::HashSet::new(),
            reveals_at: 0,
            show_field_dialog: false,
            new_field_input,
            new_field_secret: false,
            pending_person_delete: None,
            pending_field_delete: None,
            show_stage_manage: false,
            editing_stage: None,
            stage_name_input,
            new_stage_input,
            show_new_stage: false,
            new_stage_color: view::palette::LIST_COLORS[0],
            pending_stage_delete: None,
            selected_requirement: None,
            new_req_input,
            dev_task_input,
            req_field_input,
            editing_req_field: None,
            editing_dev_task: None,
            dev_title_input,
            dev_due_input,
            dev_notes_input,
            now: Local::now().timestamp(),
        };
        // 托盘线程只能通过原子标志说话，主线程这边用短周期定时器轮询。
        // 200ms：点完菜单感觉不到延迟，空闲时的开销也可以忽略。
        // 不用现成的 30 秒 ticker —— 那意味着点「退出」后最长要等半分钟。
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(StdDuration::from_millis(200))
                    .await;
                if tray::take_restore() {
                    tray::restore_main();
                }
                if tray::take_quit() {
                    // 先撤图标再退：留着会在通知区域变成僵尸图标，
                    // 要等用户悬停触发一次清理才消失。
                    tray::remove();
                    let _ = this.update(cx, |_this, cx| cx.quit());
                    return;
                }
            }
        })
        .detach();
        // 每日摘要：今天第一次打开就弹一次（设置里可关）。`last_digest` 记着上次弹的日期，
        // 保证一天只骚扰一次；长时间不关、跨了午夜的情况交给下面的定时器补弹。
        app.maybe_show_digest();
        // 10 分钟看一次是否换了天。不追求准点——开机弹一次已覆盖绝大多数场景，
        // 这里只是让常开的人在新的一天也能看到摘要。实体被释放时退出循环。
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(StdDuration::from_secs(600))
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        this.now = Local::now().timestamp();
                        this.maybe_show_digest();
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    return;
                }
            }
        })
        .detach();
        app
    }

    /// 若开了每日摘要且今天还没弹过，就算一次、记下日期、有内容就显示横幅。
    /// 即使三类都为 0 也把 `last_digest` 记到今天，避免每次启动/跨天重复计算与落盘。
    pub fn maybe_show_digest(&mut self) {
        if !self.data.settings.daily_digest {
            return;
        }
        let today = Local::now().format("%Y-%m-%d").to_string();
        if self.data.last_digest.as_deref() == Some(today.as_str()) {
            return;
        }
        let d = crate::logic::digest(&self.data.todos, self.now);
        self.data.last_digest = Some(today);
        self.persist();
        if !d.is_empty() {
            self.digest = Some(d);
        }
    }

    /// 关掉每日摘要横幅（今天不再自动弹，因为 last_digest 已记到今天）。
    pub fn dismiss_digest(&mut self, cx: &mut Context<Self>) {
        self.digest = None;
        cx.notify();
    }

    /// 持久化当前数据；失败时把错误写进提示条。
    pub fn persist(&mut self) {
        if let Err(e) = save_data(&self.data) {
            self.hint = Some(SharedString::from(format!("保存失败：{e}")));
        }
    }

    /// 刷新时间戳缓存。
    pub fn touch_now(&mut self) {
        self.now = Local::now().timestamp();
    }

    /// 当前导航下可见的任务（已按分组与优先级排序）。
    ///
    /// 除了导航（智能清单 / 清单 / 标签），还要过一遍**负责人范围**：
    /// 侧边栏点某个负责人，四个视图 + 清单计数都要一起收窄，否则就会出现
    /// 「甘特图只剩张三、任务列表还是所有人」——同一个名字在两个地方含义不同，
    /// 这类漂移在本仓库已经栽过两次（IMPLEMENTATION-NOTES §4.20 / §4.21）。
    pub fn visible_todos(&self) -> Vec<&Todo> {
        let mut v: Vec<&Todo> = self
            .data
            .todos
            .iter()
            .filter(|t| logic::in_scope_for_nav(&self.nav, t, self.now))
            .filter(|t| self.gantt_filter.accepts_owner(&t.owner) || self.is_trash_nav())
            .collect();
        logic::sort_todos(&mut v, self.now);
        v
    }

    /// 当前导航是不是回收站。
    pub fn is_trash_nav(&self) -> bool {
        matches!(self.nav, Nav::Smart(logic::SmartList::Trash))
    }

    /// 当前导航的标题。
    pub fn nav_title(&self) -> String {
        match &self.nav {
            Nav::Smart(s) => s.title().to_string(),
            Nav::List(id) => self
                .data
                .list_by_id(*id)
                .map(|l| l.name.clone())
                .unwrap_or_else(|| "未知清单".to_string()),
            Nav::Tag(name) => format!("#{name}"),
        }
    }

    /// 智能清单的未完成计数（同样受负责人范围影响，好让侧边栏的数字
    /// 和点进去看到的列表对得上）。回收站那档数的是被删的条数。
    pub fn smart_count(&self, s: SmartList) -> usize {
        self.data
            .todos
            .iter()
            .filter(|t| logic::in_scope_for_nav(&Nav::Smart(s), t, self.now))
            .filter(|t| self.gantt_filter.accepts_owner(&t.owner) || s == SmartList::Trash)
            .count()
    }

    /// 添加任务。标题里若含可识别的时间，会自动设为截止时间。
    pub fn add_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.title_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        // 标题里的时间表达式会被识别为截止时间
        let (due_at, hint) = match parse_natural(&title) {
            Some(ts) => (
                Some(ts),
                Some(format!("已智能识别时间：{}", due_label(ts, self.now))),
            ),
            None => (None, None),
        };

        let list_id = match &self.nav {
            Nav::List(id) => *id,
            Nav::Smart(SmartList::Inbox) => INBOX_LIST_ID,
            _ => INBOX_LIST_ID,
        };

        let id = self.data.next_id;
        self.data.next_id += 1;
        let mut todo = Todo::new(id, title, list_id, due_at, self.new_priority);
        if let Some(ts) = due_at {
            todo.start_at = Some(ts - 3600);
        }
        self.data.todos.push(todo);
        self.data.normalize();
        self.persist();

        self.title_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.hint = hint.map(SharedString::from);
        self.add_expanded = false;
        self.selected = Some(id);
        self.touch_now();
        cx.notify();
    }

    pub fn toggle_todo(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.data.todo_by_id_mut(id) {
            t.completed = !t.completed;
            t.completed_at = if t.completed {
                Some(Local::now().timestamp())
            } else {
                None
            };
        }
        self.persist();
        cx.notify();
    }

    /// 删除任务 = 进回收站（软删除）。
    ///
    /// 附件实体**保留在磁盘**：删掉的话恢复回来就是个空壳，
    /// 那比不能恢复更糟。真正清磁盘只发生在彻底删除与超期清理时。
    pub fn remove_todo(&mut self, id: u64, cx: &mut Context<Self>) {
        let now = Local::now().timestamp();
        let Some(t) = self.data.todo_by_id_mut(id) else {
            return;
        };
        if t.is_deleted() {
            return;
        }
        t.deleted_at = Some(now);
        if self.selected == Some(id) {
            self.selected = None;
        }
        self.data.sync_tags();
        self.persist();
        self.hint = Some(SharedString::from("已移入回收站，可在「回收站」里恢复"));
        cx.notify();
    }

    /// 从回收站恢复。原清单已经不在了就落到收集箱，并告知用户。
    pub fn restore_todo(&mut self, id: u64, cx: &mut Context<Self>) {
        // 先读一遍：`todo_by_id_mut` 会可变借用整个 data，之后再读 lists 就冲突了
        let (title, list_id) = match self.data.todo_by_id(id) {
            Some(t) => (t.title.clone(), t.list_id),
            None => return,
        };
        let moved = !self.data.lists.iter().any(|l| l.id == list_id);
        let Some(t) = self.data.todo_by_id_mut(id) else {
            return;
        };
        t.deleted_at = None;
        if moved {
            t.list_id = model::INBOX_LIST_ID;
        }
        self.data.sync_tags();
        self.persist();
        self.hint = Some(SharedString::from(if moved {
            format!("已恢复「{title}」，原清单不存在，已放入收集箱")
        } else {
            format!("已恢复「{title}」")
        }));
        cx.notify();
    }

    /// **不可逆**地删除一条：连同附件实体一起从磁盘抹掉。只应由二次确认后
    /// 的按钮调用；回收站里的条目走这里，正常任务走 `remove_todo`。
    pub fn purge_todo(&mut self, id: u64, cx: &mut Context<Self>) {
        for att in self.data.take_todo_attachments(id) {
            let _ = files::remove(&att);
            self.expanded_attachments.retain(|x| *x != att.id);
        }
        self.data.remove_todo(id);
        if self.selected == Some(id) {
            self.selected = None;
        }
        self.data.sync_tags();
        self.persist();
        cx.notify();
    }

    /// 清空回收站（不可逆）。
    pub fn empty_trash(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.data.trash_todos().into_iter().map(|t| t.id).collect();
        let n = ids.len();
        for id in ids {
            self.purge_todo(id, cx);
        }
        self.hint = Some(SharedString::from(format!("已永久删除 {n} 项")));
        cx.notify();
    }

    pub fn set_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        self.sync_notes(cx);
        // 清单筛选跟随导航（阶段 D）：侧边栏是唯一的清单选择入口，
        // 甘特图 / 日历 / 统计不再各存一份清单状态。
        self.gantt_filter.list_ids = logic::list_ids_from_nav(&nav);
        self.nav = nav;
        self.selected = None;
        // 「确认删除」的待命状态不能跨导航留着
        self.pending_purge = None;
        self.show_new_list = false;
        self.editing_list = None;
        self.hint = None;
        self.reminder_open = false;
        cx.notify();
    }

    /// 侧边栏被点击时走这里，而不是直接 `set_nav`。
    ///
    /// 两条额外规则：再点一次已选中的清单等于取消；在非任务视图里点到
    /// 时间类清单 / 标签要给明确说明，不能静默无反应——那正是需求 7 抱怨的
    /// 「点了没反应，以为程序坏了」。
    pub fn click_sidebar_nav(&mut self, nav: Nav, cx: &mut Context<Self>) {
        if self.view_mode != ViewMode::Tasks {
            if let logic::NavEffect::Blocked(tip) = logic::nav_effect(&nav) {
                self.hint = Some(SharedString::from(tip));
                cx.notify();
                return;
            }
        }
        let target = logic::next_nav_on_click(&self.nav, &nav);
        self.set_nav(target, cx);
    }

    pub fn set_view_mode(&mut self, mode: ViewMode, cx: &mut Context<Self>) {
        // 流水线被设置关掉时不进入（图标栏已隐藏，这里兜住 CLI / 默认视图 / 其它入口）
        if mode == ViewMode::Pipeline && !self.data.settings.pipeline_enabled {
            return;
        }
        self.view_mode = mode;
        self.hint = None;
        self.reminder_open = false;
        cx.notify();
    }

    /// 侧边栏点负责人：切换「只看这个人」的范围，再点一次取消。
    ///
    /// 和清单一样只允许这一个写入口（NAV-04 的延伸），否则又会漂出第二份状态。
    /// 空字符串代表「我自己」这一档，不能当成「不限」。
    pub fn toggle_owner_filter(&mut self, owner: Option<String>, cx: &mut Context<Self>) {
        self.gantt_filter.owner = if self.gantt_filter.owner == owner {
            None
        } else {
            owner
        };
        self.hint = None;
        cx.notify();
    }

    pub fn clear_scope(&mut self, cx: &mut Context<Self>) {
        if self.gantt_filter.is_scoped() {
            self.gantt_filter.list_ids = Vec::new();
            self.gantt_filter.owner = None;
            self.nav = Nav::Smart(SmartList::All);
            cx.notify();
        }
    }

    /// 提醒中心面板是否展开
    /// 显式设完成状态（验收通过走这里，而不是 toggle——toggle 会把已完成的又打开）。
    pub fn set_todo_done(&mut self, id: u64, done: bool, cx: &mut Context<Self>) {
        let now = Local::now().timestamp();
        let Some(t) = self.data.todo_by_id_mut(id) else {
            return;
        };
        t.completed = done;
        t.completed_at = if done { Some(now) } else { None };
        self.touch_now();
        self.persist();
        cx.notify();
    }

    /// 把负责人输入框里的名字应用上去，并清空输入框。
    pub fn apply_owner_input(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.owner_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        self.set_todo_owner(id, &name, cx);
        self.owner_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.hint = Some(format!("已指派给「{name}」").into());
        cx.notify();
    }

    // ── 交接 / 委派 ───────────────────────────────────────

    /// 把任务派给某人（或收回到自己手上）。会追加一条交接事件。
    pub fn set_todo_owner(&mut self, id: u64, owner: &str, cx: &mut Context<Self>) {
        let now = Local::now().timestamp();
        let owner = owner.trim().to_string();
        let changed = {
            let Some(t) = self.data.todo_by_id_mut(id) else {
                return;
            };
            let changed = t.owner != owner;
            t.owner = owner.clone();
            if changed {
                let kind = if owner.is_empty() {
                    // 收回自己手上不算「派出去」，但也不能什么都不留，
                    // 否则日志里看不到这件事什么时候回到我这
                    hand::HandKind::Rejected
                } else {
                    hand::HandKind::Handed
                };
                hand::push_event(
                    &mut t.hand_log,
                    hand::HandEvent { at: now, kind, note: owner.clone() },
                );
            }
            changed
        };
        // 花名册的写入放在借用之外：`t` 是 self.data 的可变借用，
        // 在它还在的时候调 self.data.note_owner 就是双重借用。
        // 这是花名册唯一的写入时机——派给谁就记住谁，
        // 之后他手上没活了也仍然留在候选里（BUG-05）。
        if changed {
            self.data.note_owner(&owner);
        }
        self.touch_now();
        self.persist();
        cx.notify();
    }

    /// 从花名册里删掉一个空闲的人。忙的人删不掉——`forget_owner` 自己会挡，
    /// 这里只负责把结果说清楚，不用在视图里再判一次（§4.20 同一判断只留一处）。
    pub fn forget_owner(&mut self, name: &str, cx: &mut Context<Self>) {
        let removed = self.data.forget_owner(name);
        self.hint = Some(SharedString::from(if removed {
            format!("已从负责人名单移除「{name}」")
        } else {
            format!("「{name}」手上还有未完成的任务，不能移除")
        }));
        self.persist();
        cx.notify();
    }

    // ── 人员档案（v9）────────────────────────────────────

    pub fn select_person(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        // 这里**不能**清掉 editing_cell。
        // 点击会从最内层元素向祖先冒泡：点行末的 ✎ 时，先跑 ✎ 的 handler 设好编辑态，
        // 紧接着父行的 handler 也会跑过来。上一版在这里写了 `editing_cell = None`，
        // 于是编辑态刚建立就被抹掉，表现就是「点 ✎ 完全没反应」（用户实测到的缺陷）。
        //
        // 原来加这句是担心「换人后把 A 的内容提交到 B」——但不会：
        // commit_cell_edit 用的是开始编辑时捕获的 pid，跟当前选中项无关。
        // 一份状态只有一个写入点，别处再清一次迟早会漂（§4.20）。
        self.pending_person_delete = None;
        self.selected_person = id;
        cx.notify();
    }

    /// 进入某格的就地编辑。
    ///
    /// 姓名也可以进来：提交时 `commit_cell_edit` 会走 `rename_person`，
    /// 同步所有任务上的负责人并留交接记录——这个同步本来就有，
    /// 之前在这里拦一道等于把「能同步的能力」也一起拦掉了，
    /// 结果是新建的行连名字都填不了（用户实测到的缺陷）。
    pub fn begin_cell_edit(&mut self, pid: u64, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .data
            .person_by_id(pid)
            .map(|p| p.get(&key).to_string())
            .unwrap_or_default();
        self.editing_cell = Some((pid, key));
        self.cell_input.update(cx, |s, cx| s.set_value(value, window, cx));
        let inp = self.cell_input.clone();
        window.defer(cx, move |window, cx| inp.focus_handle(cx).focus(window, cx));
        cx.notify();
    }

    pub fn commit_cell_edit(&mut self, pid: u64, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.cell_input.read(cx).value().to_string();
        // 姓名走这里说明是「改名」入口进来的，需要连带同步任务负责人
        let n = if key == people::K_NAME {
            self.data.rename_person(pid, &value, Local::now().timestamp())
        } else {
            usize::from(
                self.data
                    .person_by_id_mut(pid)
                    .map(|p| p.set(&key, &value))
                    .unwrap_or(false),
            )
        };
        self.editing_cell = None;
        let _ = self.cell_input.update(cx, |s, cx| s.set_value("", window, cx));
        self.persist();
        self.hint = Some(SharedString::from(if key == people::K_NAME {
            if n > 0 { format!("已改名，同步更新 {n} 件任务的负责人") } else { "名字没变或为空，未改动".to_string() }
        } else if n > 0 {
            "已保存".to_string()
        } else {
            "这一列不可直接修改".to_string()
        }));
        cx.notify();
    }

    pub fn cancel_cell_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_cell = None;
        let _ = self.cell_input.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn toggle_reveal(&mut self, pid: u64, key: String, cx: &mut Context<Self>) {
        let cell = (pid, key);
        if self.revealed_cells.contains(&cell) {
            self.revealed_cells.remove(&cell);
        } else {
            self.revealed_cells.insert(cell);
            self.reveals_at = Local::now().timestamp();
        }
        cx.notify();
    }

    /// 敏感值展开久了自动收回。这类页面常一开几小时，明文一直挂着不合适。
    pub fn expire_reveals(&mut self, cx: &mut Context<Self>) {
        if self.revealed_cells.is_empty() {
            return;
        }
        if Local::now().timestamp() - self.reveals_at >= 30 {
            self.revealed_cells.clear();
            cx.notify();
        }
    }

    pub fn copy_person_field(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.hint = Some(SharedString::from(
            "已复制到剪贴板。剪贴板归系统管，之后被粘到哪里、留存多久本程序控制不了",
        ));
        cx.notify();
    }

    pub fn add_person_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.data.add_person("");
        self.selected_person = Some(id);
        self.persist();
        // 直接进姓名编辑：新建的第一件事就是给它起名，
        // 让用户再去点一格是多余的一步。
        self.begin_cell_edit(id, people::K_NAME.to_string(), window, cx);
    }

    pub fn ask_delete_person(&mut self, pid: u64, cx: &mut Context<Self>) {
        if self.pending_person_delete == Some(pid) {
            let name = self.data.person_by_id(pid).map(|p| p.name.clone()).unwrap_or_default();
            if self.data.remove_person(pid) {
                self.selected_person = None;
                self.pending_person_delete = None;
                self.persist();
                self.hint = Some(SharedString::from(format!(
                    "已删除「{name}」的档案。任务上已记录的负责人不受影响"
                )));
            }
        } else {
            self.pending_person_delete = Some(pid);
            self.hint = Some(SharedString::from("再点一次「删除档案」确认"));
        }
        cx.notify();
    }

    pub fn toggle_field_dialog(&mut self, cx: &mut Context<Self>) {
        self.show_field_dialog = !self.show_field_dialog;
        self.pending_field_delete = None;
        cx.notify();
    }

    pub fn toggle_new_field_secret(&mut self, cx: &mut Context<Self>) {
        self.new_field_secret = !self.new_field_secret;
        cx.notify();
    }

    pub fn add_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = self.new_field_input.read(cx).value().trim().to_string();
        let kind = if self.new_field_secret { people::FieldKind::Secret } else { people::FieldKind::Text };
        match self.data.add_person_field(&label, kind) {
            Ok(_) => {
                let _ = self.new_field_input.update(cx, |s, cx| s.set_value("", window, cx));
                self.new_field_secret = false;
                self.persist();
                self.hint = Some(SharedString::from(format!("已添加列「{label}」")));
            }
            Err(e) => self.hint = Some(SharedString::from(e)),
        }
        cx.notify();
    }

    /// 删列两步确认。第一次就报出会影响几条——静默删列等于静默删数据，
    /// 代价必须在点之前看见。
    pub fn request_delete_field(&mut self, key: String, cx: &mut Context<Self>) {
        if self.pending_field_delete.as_deref() == Some(key.as_str()) {
            let filled = self.data.remove_person_field(&key).unwrap_or(0);
            self.pending_field_delete = None;
            self.persist();
            self.hint = Some(SharedString::from(format!("已删除该列，连带清掉 {filled} 条填写值")));
        } else {
            let filled = people::filled_count(&self.data.persons, &key);
            self.pending_field_delete = Some(key);
            self.hint = Some(SharedString::from(format!(
                "再点一次「删除」确认；该列有 {filled} 条内容会被清掉"
            )));
        }
        cx.notify();
    }

    /// 导出 CSV。**没有**「要不要带敏感列」这个参数——过滤在 `people::to_csv` 里，
    /// 所以也不存在选错的可能。
    pub fn export_people(&mut self, cx: &mut Context<Self>) {
        if self.data.persons.is_empty() {
            self.hint = Some(SharedString::from("还没有人员档案可导出"));
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new().set_title("选择导出位置").pick_folder().await
            else {
                return;
            };
            let root = handle.path().to_path_buf();
            let _ = this.update(cx, |this, cx| this.write_people_csv(&root, cx));
        })
        .detach();
    }

    fn write_people_csv(&mut self, root: &std::path::Path, cx: &mut Context<Self>) {
        let name = format!("人员档案-{}.csv", Local::now().format("%Y%m%d-%H%M%S"));
        let path = root.join(&name);
        let csv = people::to_csv(&self.data.persons, &self.data.person_fields, |who| {
            self.data.open_count_of_owner(who)
        });
        match model::atomic_write(&path, csv.as_bytes()) {
            Ok(_) => self.hint = Some(SharedString::from(format!(
                "已导出 {}（{} 人，不含身份证与密码）",
                name,
                self.data.persons.len()
            ))),
            Err(e) => self.hint = Some(SharedString::from(format!("导出失败：{e}"))),
        }
        cx.notify();
    }

    /// 记录对方反馈（做完了）→ 球转到我这边，进「等我验收」。
    pub fn log_hand_report(&mut self, id: u64, note: String, cx: &mut Context<Self>) {
        let now = Local::now().timestamp();
        let Some(t) = self.data.todo_by_id_mut(id) else {
            return;
        };
        hand::push_event(
            &mut t.hand_log,
            hand::HandEvent { at: now, kind: hand::HandKind::Reported, note },
        );
        self.touch_now();
        self.persist();
        cx.notify();
    }

    /// 验收不通过 → 退回给对方，同时把完成状态清掉并顺延截止（不然它一直挂着逾期）。
    /// `extra_days` 是给对方的宽限天数。
    pub fn reject_hand(&mut self, id: u64, note: String, extra_days: i64, cx: &mut Context<Self>) {
        let now = Local::now().timestamp();
        let Some(t) = self.data.todo_by_id_mut(id) else {
            return;
        };
        hand::push_event(
            &mut t.hand_log,
            hand::HandEvent { at: now, kind: hand::HandKind::Rejected, note },
        );
        t.completed = false;
        t.completed_at = None;
        if let Some(due) = t.due_at {
            t.due_at = Some(due + extra_days.max(0) * 86_400);
        }
        self.touch_now();
        self.persist();
        cx.notify();
    }

    /// 当前负责人候选：已出现过的 + 任务上正在用的，去重后按使用频次排序。
    pub fn owner_candidates(&self, query: &str) -> Vec<String> {
        let q = query.trim().to_lowercase();
        self.data
            .distinct_owners()
            .into_iter()
            .map(|o| o.name)
            .filter(|n| q.is_empty() || n.to_lowercase().contains(&q))
            .collect()
    }

    /// 生成并复制「指派话术」，粘到微信 / 钉钉就能发。
    pub fn copy_assign_text(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(t) = self.data.todo_by_id(id) else {
            return;
        };
        if t.owner.trim().is_empty() {
            self.hint = Some("先填负责人再复制指派话术".into());
            cx.notify();
            return;
        }
        let text = hand::assign_text(
            &t.title,
            t.owner.trim(),
            &t.due_at.map(|d| due_label(d, self.now)).unwrap_or_default(),
            &t.notes,
        );
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.hint = Some(format!("已复制指派话术，可直接发给「{}」", t.owner.trim()).into());
        cx.notify();
    }

    /// 生成并复制「催办话术」。
    pub fn copy_chase_text(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(t) = self.data.todo_by_id(id) else {
            return;
        };
        if t.owner.trim().is_empty() {
            self.hint = Some("这条任务还没有负责人，没什么可催的".into());
            cx.notify();
            return;
        }
        let now_ts = Local::now().timestamp();
        let waited = t
            .hand_log
            .last()
            .map(|e| (now_ts - e.at) / 86_400)
            .unwrap_or(0);
        let text = hand::chase_text(
            &t.title,
            t.owner.trim(),
            &t.due_at.map(|d| due_label(d, self.now)).unwrap_or_default(),
            waited,
        );
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.hint = Some(format!("已复制催办话术，可发给「{}」", t.owner.trim()).into());
        cx.notify();
    }

    /// 铃铛开合提醒面板。切换视图 / 导航时一并收起，避免面板悬在别的界面上。
    pub fn toggle_reminders(&mut self, cx: &mut Context<Self>) {
        self.reminder_open = !self.reminder_open;
        cx.notify();
    }

    // ── 日历视图 ──────────────────────────────────────────

    /// 日历当前展示的月份（当月 1 日）。
    pub fn calendar_anchor(&self) -> NaiveDate {
        self.calendar_month.unwrap_or_else(|| {
            let t = gantt::today_from_ts(self.now);
            NaiveDate::from_ymd_opt(t.year(), t.month(), 1).unwrap_or(t)
        })
    }

    /// 翻月。锚点固定用「当月 1 日」，避免 31 日翻页时被夹出奇怪月份。
    pub fn calendar_page(&mut self, months: i32, cx: &mut Context<Self>) {
        let base = self.calendar_anchor();
        self.calendar_month = Some(gantt::add_months_signed(base, months));
        cx.notify();
    }

    pub fn calendar_back_to_today(&mut self, cx: &mut Context<Self>) {
        self.calendar_month = None;
        cx.notify();
    }

    /// 点格子标题栏的「看这天」：跳到甘特图日档并定位到那一天。
    /// 日历负责「这个月排得怎么样」，具体时刻安排交给日档，两边不重复做。
    pub fn calendar_open_day(&mut self, day: NaiveDate, cx: &mut Context<Self>) {
        self.gantt_anchor = Some(day);
        self.gantt_zoom = gantt::Zoom::Day.to_u8();
        self.hint = Some(
            format!(
                "已跳到甘特图 24 小时视图：{}月{}日",
                day.month(),
                day.day()
            )
            .into(),
        );
        self.view_mode = ViewMode::Gantt;
        cx.notify();
    }

    pub fn close_reminders(&mut self, cx: &mut Context<Self>) {
        if self.reminder_open {
            self.reminder_open = false;
            cx.notify();
        }
    }

    pub fn set_new_priority(&mut self, p: Priority, cx: &mut Context<Self>) {
        self.new_priority = p;
        cx.notify();
    }

    /// 修改已存在任务的优先级。
    pub fn set_todo_priority(&mut self, id: u64, p: Priority, cx: &mut Context<Self>) {
        if let Some(t) = self.data.todo_by_id_mut(id) {
            t.priority = p;
        }
        self.persist();
        cx.notify();
    }

    /// 修改任务所属清单。
    pub fn set_todo_list(&mut self, id: u64, list_id: u64, cx: &mut Context<Self>) {
        if self.data.list_by_id(list_id).is_none() {
            return;
        }
        if let Some(t) = self.data.todo_by_id_mut(id) {
            t.list_id = list_id;
        }
        self.persist();
        cx.notify();
    }

    /// 给任务增删标签。
    pub fn toggle_todo_tag(&mut self, id: u64, tag: &str, cx: &mut Context<Self>) {
        let tag = tag.trim();
        if tag.is_empty() {
            return;
        }
        if let Some(t) = self.data.todo_by_id_mut(id) {
            if let Some(pos) = t.tags.iter().position(|x| x == tag) {
                t.tags.remove(pos);
            } else {
                t.tags.push(tag.to_string());
            }
        }
        self.data.sync_tags();
        self.persist();
        cx.notify();
    }

    /// 新增子任务。
    pub fn add_subtask(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.subtask_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let sub_id = self.data.next_subtask_id;
        self.data.next_subtask_id += 1;
        if let Some(t) = self.data.todo_by_id_mut(id) {
            t.subtasks.push(Subtask::new(sub_id, title));
        }
        self.subtask_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.persist();
        cx.notify();
    }

    /// 给任务新增标签（已存在时不重复添加）。新标签会自动出现在侧边栏。
    pub fn add_tag(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.tag_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(t) = self.data.todo_by_id_mut(id) {
            if !t.tags.iter().any(|x| *x == name) {
                t.tags.push(name.clone());
            }
        }
        self.data.sync_tags();
        self.tag_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.persist();
        cx.notify();
    }

    pub fn toggle_subtask(&mut self, todo_id: u64, sub_id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.data.todo_by_id_mut(todo_id) {
            if let Some(s) = t.subtasks.iter_mut().find(|s| s.id == sub_id) {
                s.completed = !s.completed;
            }
        }
        self.persist();
        cx.notify();
    }

    pub fn remove_subtask(&mut self, todo_id: u64, sub_id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.data.todo_by_id_mut(todo_id) {
            t.subtasks.retain(|s| s.id != sub_id);
        }
        self.persist();
        cx.notify();
    }

    /// 把备注输入框的内容同步回当前选中的任务。
    ///
    /// 输入组件没有 on_change / on_blur 回调，所以每次渲染都做一次比对：
    /// 内容有变化才写盘，这样即使直接关窗口也不会丢备注。
    pub fn sync_notes(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected else { return };
        let text = self.notes_input.read(cx).value().to_string();
        if let Some(t) = self.data.todo_by_id_mut(id) {
            if t.notes != text {
                t.notes = text;
                self.persist();
            }
        }
    }

    /// 让所有输入框失去焦点。
    ///
    /// 输入组件在仍持有焦点时被卸载，会在原位置留下一块擦不掉的空白，
    /// 所以在卸载输入框（关闭表单、收起详情面板）之前先把焦点移走。
    pub fn blur_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.blur(cx);
    }

    /// 关闭详情面板（先把备注落盘，避免编辑内容随选中态一起消失）。
    pub fn close_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_notes(cx);
        self.blur_inputs(window, cx);
        self.selected = None;
        cx.notify();
    }

    /// 设置任务的开始 / 截止时间。传 None 表示清除。
    pub fn set_todo_time(
        &mut self,
        id: u64,
        start_at: Option<i64>,
        due_at: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let (start_at, due_at, corrected) = model::normalize_time_pair(start_at, due_at);
        if let Some(t) = self.data.todo_by_id_mut(id) {
            t.start_at = start_at;
            t.due_at = due_at;
        }
        if corrected {
            self.hint = Some(SharedString::from(
                "开始时间晚于截止时间，已把开始时间挪到截止前一天",
            ));
        }
        self.touch_now();
        self.persist();
        cx.notify();
    }

    /// 时间浮层该显示哪个月：手动翻过就记住，否则跟随任务的截止时间。
    pub fn time_pop_anchor(&self, due_at: Option<i64>) -> NaiveDate {
        self.time_pop_month.unwrap_or_else(|| match due_at {
            Some(ts) => gantt::date_of_ts(ts),
            None => gantt::today_from_ts(self.now),
        })
    }

    /// 浮层里的 ‹ › 翻月。翻过的月份要记住，否则重绘时会被任务的截止时间拽回去。
    pub fn time_pop_shift(&mut self, months: i32, cx: &mut Context<Self>) {
        let base = self.time_pop_anchor(None);
        // 用「年月总数」做线性偏移，负数与跨年都走同一条公式
        let total = base.year() * 12 + base.month0() as i32 + months;
        let (y, m) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
        let first = NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(base);
        self.time_pop_month = Some(first);
        cx.notify();
    }

    /// 切换浮层编辑的是开始还是截止。
    pub fn time_pop_set_target(&mut self, target: PopTarget, cx: &mut Context<Self>) {
        if self.time_pop_target != target {
            self.time_pop_target = target;
            // 翻过的月份是跟着另一端记的，换端后不重置的话会停在错误的月份
            self.time_pop_month = None;
            cx.notify();
        }
    }

    /// 浮层当前编辑端的时间戳。
    ///
    /// 那一端还没有值时给一个当天兜底——否则滚轮无从起步，
    /// 用户打开浮层看到的会是空白而不是能转的东西。
    /// 截止兜 18:00（与「今天 / 明天 / 下周」快捷按钮一致），开始兜 09:00。
    pub fn pop_endpoint(&self, id: u64) -> Option<i64> {
        let todo = self.data.todo_by_id(id)?;
        let (cur, fallback_hour) = match self.time_pop_target {
            PopTarget::Start => (todo.start_at, 9),
            PopTarget::Due => (todo.due_at, 18),
        };
        Some(cur.unwrap_or_else(|| {
            // 编辑开始时若已有截止，就以截止那天为起点，而不是硬跳到今天
            let day = match self.time_pop_target {
                PopTarget::Start => todo
                    .due_at
                    .map(gantt::date_of_ts)
                    .unwrap_or_else(|| gantt::today_from_ts(self.now)),
                _ => gantt::today_from_ts(self.now),
            };
            gantt::day_span_start(day) + (fallback_hour as i64) * 3600
        }))
    }

    /// 写回编辑端，另一端原样保留。倒挂由 `set_todo_time` 里的
    /// `normalize_time_pair` 统一处理，这里不再各写一份。
    fn write_pop_endpoint(&mut self, id: u64, new_ts: i64, cx: &mut Context<Self>) {
        let (mut start, mut due) = self
            .data
            .todo_by_id(id)
            .map(|t| (t.start_at, t.due_at))
            .unwrap_or((None, None));
        match self.time_pop_target {
            PopTarget::Start => start = Some(new_ts),
            PopTarget::Due => due = Some(new_ts),
        }
        self.set_todo_time(id, start, due, cx);
    }

    /// 点月历格子：只换被编辑那一端的**日期**，保留原来的时分；另一端原样不动。
    ///
    /// 改截止 = 只挪截止，开始保持（用户反馈：改截止把开始也带着走是缺陷）。
    /// 若新截止早于开始，由 `set_todo_time` 里的 `normalize_time_pair` 兜底并提示。
    pub fn time_pop_pick_day(&mut self, id: u64, day: NaiveDate, cx: &mut Context<Self>) {
        let Some(todo) = self.data.todo_by_id(id) else {
            return;
        };
        let (start, due) = (todo.start_at, todo.due_at);
        match self.time_pop_target {
            PopTarget::Due => {
                let Some(new_due) = gantt::keep_time_on(day, due.or(start), 18) else {
                    return;
                };
                self.set_todo_time(id, start, Some(new_due), cx);
            }
            PopTarget::Start => {
                let Some(new_start) = gantt::keep_time_on(day, start.or(due), 9) else {
                    return;
                };
                self.set_todo_time(id, Some(new_start), due, cx);
            }
        }
    }

    /// 浮层里把某端定到指定的 时:分，日期不动。
    pub fn time_pop_set_clock(&mut self, id: u64, hour: u32, minute: u32, cx: &mut Context<Self>) {
        let Some(cur) = self.pop_endpoint(id) else {
            return;
        };
        let Some(new_ts) = gantt::set_clock(cur, hour, minute) else {
            return;
        };
        self.write_pop_endpoint(id, new_ts, cx);
    }

    /// 滚轮转了一格：`notches` 正数向下。只动时或分，另一端和日期都不碰。
    pub fn time_pop_wheel(
        &mut self,
        id: u64,
        hour: bool,
        notches: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.pop_endpoint(id) else {
            return;
        };
        let Some(dt) = chrono::DateTime::from_timestamp(cur, 0) else {
            return;
        };
        let local = dt.with_timezone(&chrono::Local);
        let h = if hour {
            gantt::wheel_step(local.hour(), 24, notches)
        } else {
            local.hour()
        };
        let m = if hour {
            local.minute()
        } else {
            gantt::wheel_step(local.minute(), 60, notches)
        };
        self.time_pop_set_clock(id, h, m, cx);
    }

    /// 点滚轮里露出来的某一行：直接跳到那个值（比滚 40 格快得多）。
    pub fn time_pop_pick_value(&mut self, id: u64, hour: bool, value: u32, cx: &mut Context<Self>) {
        let Some(cur) = self.pop_endpoint(id) else {
            return;
        };
        let Some(dt) = chrono::DateTime::from_timestamp(cur, 0) else {
            return;
        };
        let local = dt.with_timezone(&chrono::Local);
        let (h, m) = if hour {
            (value, local.minute())
        } else {
            (local.hour(), value)
        };
        self.time_pop_set_clock(id, h, m, cx);
    }

    /// 浮层里的时 / 分步进。钳在当天之内，不会把日期悄悄改掉。
    pub fn time_pop_nudge(
        &mut self,
        id: u64,
        delta_hours: i32,
        delta_minutes: i32,
        cx: &mut Context<Self>,
    ) {
        let Some(cur) = self.pop_endpoint(id) else {
            return;
        };
        let Some(new_ts) = gantt::nudge_clock(cur, delta_hours, delta_minutes) else {
            return;
        };
        self.write_pop_endpoint(id, new_ts, cx);
    }

    /// 浮层里的自然语言框：解析失败**不关闭浮层也不丢输入**，只在提示条说明。
    ///
    /// 和日期格、滚轮一样作用于**当前选中的那一端**——浮层里所有控件都服从同一个
    /// 开关，否则「切到开始，然后打字却改了截止」会比没有这个开关更让人困惑。
    pub fn time_pop_apply_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected else { return };
        let text = self.time_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(ts) = parse_natural(&text).or_else(|| model::parse_due(&text)) else {
            self.hint = Some(SharedString::from(format!("看不懂「{text}」这个时间写法")));
            cx.notify();
            return;
        };
        let (start, old_due) = match self.data.todo_by_id(id) {
            Some(t) => (t.start_at, t.due_at),
            None => return,
        };
        let (new_start, new_due) = if self.time_pop_target == PopTarget::Due {
            // 改截止只动截止，开始原样保留（不再整段平移；倒挂由 normalize_time_pair 兜底）
            (start, Some(ts))
        } else {
            (Some(ts), old_due)
        };
        self.set_todo_time(id, new_start, new_due, cx);
        self.time_pop_month = None;
        self.time_input
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// 新建清单。
    pub fn create_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.list_name_input.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let id = self.data.next_list_id;
        self.data.next_list_id += 1;
        let order = self.data.lists.iter().map(|l| l.order).max().unwrap_or(0) + 1;
        self.data.lists.push(TaskList::new(
            id,
            name,
            self.new_list_color,
            "folder".to_string(),
            order,
        ));
        self.data.normalize();
        self.persist();

        self.list_name_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.show_new_list = false;
        self.nav = Nav::List(id);
        self.hint = None;
        // 表单连同输入框一起卸载，先让输入框失焦，否则会留下擦不掉的空白
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 重命名清单。
    pub fn rename_list(
        &mut self,
        id: u64,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if let Some(l) = self.data.lists.iter_mut().find(|l| l.id == id) {
            l.name = name.to_string();
        }
        self.editing_list = None;
        self.persist();
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 取消清单编辑 / 新建表单。
    pub fn cancel_list_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_list = None;
        self.show_new_list = false;
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 修改清单颜色。
    pub fn recolor_list(&mut self, id: u64, color: u32, cx: &mut Context<Self>) {
        if let Some(l) = self.data.lists.iter_mut().find(|l| l.id == id) {
            l.color = color;
        }
        self.persist();
        cx.notify();
    }

    // ── 流水线看板处理（v11 · B 方案：阶段挂在需求上）─────
    // 第一期用「卡片 ◀▶ 相邻移列」改阶段：gpui_kit 无原生拖拽，指针拖拽作 fast-follow。

    /// 看板要显示的需求：全部未删除、尊重负责人范围过滤；**不**按智能清单过滤——
    /// 交付看板看的是全流程，跟着「已过期」这类导航过滤会漏掉别的阶段。
    pub fn pipeline_requirements(&self) -> Vec<&Requirement> {
        // 跟随侧栏清单：选中具体清单时只看该清单的需求（其开发任务本就继承同一清单）；
        // 「所有 / 收集箱 / 智能清单」等一律显示全部，避免把交付全流程误切窄。
        let list_filter = match &self.nav {
            Nav::List(id) => Some(*id),
            _ => None,
        };
        self.data
            .requirements
            .iter()
            .filter(|r| !r.is_deleted())
            .filter(|r| self.gantt_filter.accepts_owner(&r.owner))
            .filter(|r| list_filter.is_none_or(|lid| r.list_id == lid))
            .collect()
    }

    /// 看板标题：选中具体清单时回显「流水线 · 清单名」，否则「流水线」。
    pub fn pipeline_scope_label(&self) -> String {
        match &self.nav {
            Nav::List(_) => format!("流水线 · {}", self.nav_title()),
            _ => "流水线".to_string(),
        }
    }

    /// 设置里的「流水线看板」开关：关掉时若正停在看板，切回任务视图，避免停在空白页。
    pub fn toggle_pipeline_enabled(&mut self, cx: &mut Context<Self>) {
        self.data.settings.pipeline_enabled = !self.data.settings.pipeline_enabled;
        if !self.data.settings.pipeline_enabled && self.view_mode == ViewMode::Pipeline {
            self.view_mode = ViewMode::Tasks;
        }
        self.persist();
        cx.notify();
    }

    /// 需求卡片 ◀▶：沿阶段顺序相邻移动，成功则留痕 + 落盘。
    pub fn board_move_req_stage(&mut self, req_id: u64, dir: i64, cx: &mut Context<Self>) {
        let now = Local::now().timestamp();
        if self.data.move_requirement_stage(req_id, dir, now) {
            self.persist();
            cx.notify();
        }
    }

    /// 直接设需求阶段（详情下拉 / 将来拖拽落点都用它）。
    pub fn board_set_req_stage(&mut self, req_id: u64, stage: Option<u64>, cx: &mut Context<Self>) {
        let now = Local::now().timestamp();
        if self.data.set_requirement_stage(req_id, stage, now) {
            self.persist();
            cx.notify();
        }
    }

    /// 选中需求（看板右侧详情面板）。
    pub fn select_requirement(&mut self, id: u64, cx: &mut Context<Self>) {
        // 刚拖完这张卡 → 这次 click 是拖拽的收尾，别顺带弹详情（同甘特 GANTT-33）。
        if self.pipeline_drag_moved == Some(id) {
            self.pipeline_drag_moved = None;
            return;
        }
        self.selected_requirement = Some(id);
        self.show_settings = false;
        cx.notify();
    }

    pub fn close_requirement_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_requirement = None;
        self.editing_req_field = None;
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 新建需求：标题来自输入框，归属当前导航清单，默认未归类。
    pub fn create_requirement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.new_req_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let list_id = match &self.nav {
            Nav::List(id) => *id,
            _ => INBOX_LIST_ID,
        };
        let id = self.data.add_requirement(&title, list_id, Priority::None);
        self.data.normalize();
        self.persist();
        self.new_req_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.selected_requirement = Some(id);
        self.hint = Some(SharedString::from(format!("已创建需求「{title}」")));
        cx.notify();
    }

    /// 删除选中需求：其下开发任务解除关联（任务保留）。
    pub fn delete_selected_requirement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected_requirement else {
            return;
        };
        let title = self
            .data
            .req_by_id(id)
            .map(|r| r.title.clone())
            .unwrap_or_default();
        let unlinked = self.data.remove_requirement(id);
        self.selected_requirement = None;
        self.persist();
        self.hint = Some(SharedString::from(format!(
            "已删除需求「{title}」，{unlinked} 个开发任务解除关联"
        )));
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 给选中需求加一个开发任务（标题来自输入框）。
    pub fn add_dev_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rid) = self.selected_requirement else {
            return;
        };
        let title = self.dev_task_input.read(cx).value().trim().to_string();
        if title.is_empty() {
            return;
        }
        let list_id = self
            .data
            .req_by_id(rid)
            .map(|r| r.list_id)
            .unwrap_or(INBOX_LIST_ID);
        let id = self.data.next_id;
        self.data.next_id += 1;
        let mut todo = Todo::new(id, title, list_id, None, Priority::None);
        todo.requirement_id = Some(rid);
        self.data.todos.push(todo);
        self.data.normalize();
        self.persist();
        self.dev_task_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// 把某个已有任务挂到需求 / 摘出（任务详情「归属需求」用）。
    pub fn set_task_requirement(&mut self, todo_id: u64, req: Option<u64>, cx: &mut Context<Self>) {
        if let Some(t) = self.data.todo_by_id_mut(todo_id) {
            t.requirement_id = req;
        }
        self.data.normalize();
        self.persist();
        cx.notify();
    }

    /// 进入需求字段就地编辑（field = title/owner/source/due）。
    pub fn start_edit_req_field(&mut self, field: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rid) = self.selected_requirement else {
            return;
        };
        let cur = match field {
            "owner" => self.data.req_by_id(rid).map(|r| r.owner.clone()).unwrap_or_default(),
            "source" => self.data.req_by_id(rid).map(|r| r.source.clone()).unwrap_or_default(),
            "due" => self
                .data
                .req_by_id(rid)
                .and_then(|r| r.due_at)
                .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default(),
            _ => self.data.req_by_id(rid).map(|r| r.title.clone()).unwrap_or_default(),
        };
        self.editing_req_field = Some((rid, field));
        self.req_field_input
            .update(cx, |s, cx| s.set_value(cur, window, cx));
        cx.notify();
    }

    /// 提交需求字段编辑。
    pub fn commit_edit_req_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((rid, field)) = self.editing_req_field else {
            return;
        };
        let val = self.req_field_input.read(cx).value().trim().to_string();
        match field {
            "title" => {
                if !val.is_empty() {
                    if let Some(r) = self.data.req_by_id_mut(rid) {
                        r.title = val;
                    }
                }
            }
            "owner" => {
                if let Some(r) = self.data.req_by_id_mut(rid) {
                    r.owner = val.clone();
                }
                if !val.is_empty() {
                    self.data.note_owner(&val);
                }
            }
            "source" => {
                if let Some(r) = self.data.req_by_id_mut(rid) {
                    r.source = val;
                }
            }
            "due" => {
                let parsed = model::parse_due(&val);
                if let Some(r) = self.data.req_by_id_mut(rid) {
                    r.due_at = parsed;
                }
            }
            _ => {}
        }
        self.editing_req_field = None;
        self.persist();
        self.blur_inputs(window, cx);
        cx.notify();
    }

    pub fn cancel_edit_req_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_req_field = None;
        self.blur_inputs(window, cx);
        cx.notify();
    }

    // ── 开发任务就地编辑（需求详情内）────────────────────

    /// 展开某条开发任务：把标题 / 期望完成 / 备注灌进输入框。负责人、优先级点击即时生效。
    pub fn start_edit_dev_task(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.data.todo_by_id(id) else {
            return;
        };
        let title = t.title.clone();
        let notes = t.notes.clone();
        let due = t
            .due_at
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default();
        self.editing_dev_task = Some(id);
        self.editing_req_field = None;
        self.dev_title_input
            .update(cx, |s, cx| s.set_value(title, window, cx));
        self.dev_due_input
            .update(cx, |s, cx| s.set_value(due, window, cx));
        self.dev_notes_input
            .update(cx, |s, cx| s.set_value(notes, window, cx));
        cx.notify();
    }

    pub fn cancel_edit_dev_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_dev_task = None;
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 保存就地编辑：写回标题 / 备注 / 期望完成，进度与清单计数随 normalize 联动。
    pub fn commit_edit_dev_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing_dev_task else {
            return;
        };
        let title = self.dev_title_input.read(cx).value().trim().to_string();
        let notes = self.dev_notes_input.read(cx).value().to_string();
        let due_raw = self.dev_due_input.read(cx).value().trim().to_string();
        let due = if due_raw.is_empty() {
            None
        } else {
            model::parse_due(&due_raw)
        };
        if let Some(t) = self.data.todo_by_id_mut(id) {
            if !title.is_empty() {
                t.title = title;
            }
            t.notes = notes;
            t.due_at = due;
        }
        self.data.normalize();
        self.persist();
        self.editing_dev_task = None;
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 开发任务负责人（点芯片即时生效，同步进花名册）。
    pub fn set_dev_task_owner(&mut self, id: u64, owner: String, cx: &mut Context<Self>) {
        if let Some(t) = self.data.todo_by_id_mut(id) {
            t.owner = owner.clone();
        }
        if !owner.trim().is_empty() {
            self.data.note_owner(&owner);
        }
        self.persist();
        cx.notify();
    }

    /// 开发任务优先级（点击即时生效）。
    pub fn set_dev_task_priority(&mut self, id: u64, pri: Priority, cx: &mut Context<Self>) {
        if let Some(t) = self.data.todo_by_id_mut(id) {
            t.priority = pri;
        }
        self.persist();
        cx.notify();
    }

    /// 「完整编辑」：跳到任务视图并选中该开发任务（子任务 / 标签 / 依赖 / 附件在那儿改）。
    pub fn open_task_full_edit(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_dev_task = None;
        self.focus_todo(id, window, cx);
    }

    /// 展开 / 收起阶段管理面板（内联，不是弹窗）。收起时清掉编辑与删除待命。
    pub fn toggle_stage_manage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_stage_manage = !self.show_stage_manage;
        if !self.show_stage_manage {
            self.editing_stage = None;
            self.show_new_stage = false;
            self.pending_stage_delete = None;
            self.blur_inputs(window, cx);
        }
        cx.notify();
    }

    /// 展开「新建阶段」表单。
    pub fn start_new_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_new_stage = true;
        self.editing_stage = None;
        self.new_stage_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    /// 取消新建 / 改名表单。
    pub fn cancel_stage_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_new_stage = false;
        self.editing_stage = None;
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 提交新建阶段。重名 / 空名给提示、不关表单（让用户能直接改）。
    pub fn create_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.new_stage_input.read(cx).value().trim().to_string();
        match self.data.add_stage(&name, self.new_stage_color) {
            Ok(_) => {
                self.new_stage_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.show_new_stage = false;
                self.persist();
                self.hint = Some(SharedString::from(format!("已添加阶段「{name}」")));
            }
            Err(e) => self.hint = Some(SharedString::from(e)),
        }
        cx.notify();
    }

    /// 进入某阶段改名：把当前名灌进输入框。
    pub fn start_rename_stage(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.data.stage_name(id).unwrap_or_default();
        self.editing_stage = Some(id);
        self.show_new_stage = false;
        self.pending_stage_delete = None;
        self.stage_name_input
            .update(cx, |s, cx| s.set_value(name, window, cx));
        cx.notify();
    }

    /// 提交改名。
    pub fn commit_rename_stage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.editing_stage else {
            return;
        };
        let name = self.stage_name_input.read(cx).value().trim().to_string();
        match self.data.rename_stage(id, &name) {
            Ok(()) => {
                self.editing_stage = None;
                self.persist();
            }
            Err(e) => self.hint = Some(SharedString::from(e)),
        }
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 相邻排序（↑↓）。
    pub fn reorder_stage(&mut self, id: u64, delta: i64, cx: &mut Context<Self>) {
        if self.data.move_stage_order(id, delta) {
            self.persist();
            cx.notify();
        }
    }

    /// 点删除：进入二次确认待命（同列只能待命一条）。
    pub fn ask_delete_stage(&mut self, id: u64, cx: &mut Context<Self>) {
        self.pending_stage_delete = if self.pending_stage_delete == Some(id) {
            None
        } else {
            Some(id)
        };
        self.editing_stage = None;
        cx.notify();
    }

    /// 确认删除阶段：其任务退回未归类，返回受影响条数写进提示。
    pub fn confirm_delete_stage(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.pending_stage_delete else {
            return;
        };
        let name = self.data.stage_name(id).unwrap_or_default();
        let moved = self.data.remove_stage(id);
        self.pending_stage_delete = None;
        self.persist();
        self.hint = Some(SharedString::from(format!(
            "已删除阶段「{name}」，{moved} 条退回未归类"
        )));
        cx.notify();
    }

    /// 改阶段颜色。
    pub fn recolor_stage(&mut self, id: u64, color: u32, cx: &mut Context<Self>) {
        if let Some(s) = self.data.stages.iter_mut().find(|s| s.id == id) {
            s.color = color;
        }
        self.persist();
        cx.notify();
    }

    /// 归档 / 取消归档清单。
    pub fn toggle_archive_list(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if id == INBOX_LIST_ID {
            return;
        }
        if let Some(l) = self.data.lists.iter_mut().find(|l| l.id == id) {
            l.archived = !l.archived;
        }
        if matches!(self.nav, Nav::List(n) if n == id) {
            self.nav = Nav::Smart(SmartList::All);
        }
        self.editing_list = None;
        self.persist();
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 删除清单，任务回落到收集箱。
    pub fn delete_list(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.data.remove_list(id) {
            self.hint = Some(SharedString::from("收集箱不可删除"));
            cx.notify();
            return;
        }
        // 清单上的附件实体一并清掉
        for att in self.data.take_list_attachments(id) {
            let _ = files::remove(&att);
            self.expanded_attachments.retain(|x| *x != att.id);
        }
        if matches!(self.nav, Nav::List(n) if n == id) {
            self.nav = Nav::Smart(SmartList::All);
        }
        self.editing_list = None;
        self.persist();
        self.blur_inputs(window, cx);
        cx.notify();
    }

    /// 删除标签。
    pub fn delete_tag(&mut self, name: &str, cx: &mut Context<Self>) {
        self.data.remove_tag(name);
        if matches!(&self.nav, Nav::Tag(n) if n == name) {
            self.nav = Nav::Smart(SmartList::All);
        }
        self.persist();
        cx.notify();
    }

    /// 给标签换色。
    pub fn recolor_tag(&mut self, name: &str, color: u32, cx: &mut Context<Self>) {
        if let Some(t) = self.data.tags.iter_mut().find(|t| t.name == name) {
            t.color = color;
        }
        self.persist();
        cx.notify();
    }

    /// 标签颜色（找不到定义时返回默认灰）。
    pub fn tag_color(&self, name: &str) -> u32 {
        self.data
            .tags
            .iter()
            .find(|t| t.name == name)
            .map(|t| t.color)
            .unwrap_or(view::palette::FLAG_NONE)
    }

    pub fn switch_theme(&mut self, cx: &mut Context<Self>) {
        self.is_dark = !self.is_dark;
        apply_apple_theme(self.is_dark, MacAccentColor::Blue, cx);
        // apply_apple_theme 会整份重写主题，滚动条模式必须跟着重新盖一次，
        // 否则切完主题滚动条又退回「滚动时才浮现」。
        self.apply_scrollbar_mode(cx);
        cx.notify();
    }

    // ── 设置 ──────────────────────────────────────────────

    /// 设置面板是否展开。展开时占用右侧详情栏，与选中任务互斥。
    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.show_settings = !self.show_settings;
        if self.show_settings {
            self.selected = None;
            self.reminder_open = false;
        }
        cx.notify();
    }

    /// 改一项设置：钳边界 → 落盘 → 应用有即时副作用的项 → 通知。
    ///
    /// 所有设置改动都走这里，避免某条改了忘了存盘、或者忘了 `clamp`。
    pub fn update_settings(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut model::Settings),
    ) {
        f(&mut self.data.settings);
        self.data.settings.clamp();
        let s = self.data.settings.clone();
        // 主题与滚动条是全局状态，改完必须立刻盖上去，否则要等重启才生效
        self.is_dark = s.dark;
        apply_apple_theme(self.is_dark, MacAccentColor::Blue, cx);
        self.scrollbar_mode = s.scrollbar_mode;
        self.apply_scrollbar_mode(cx);
        // 关闭行为的镜像。集中在这里重算，不在每个调用点各写一遍（§4.20）。
        self.close_mode.set(self.compute_close_mode());
        self.persist();
        cx.notify();
    }

    /// 设置面板里给用户的落盘反馈。
    pub fn settings_saved_hint(&mut self) {
        self.hint = Some(SharedString::from("设置已保存，立即生效"));
    }

    pub fn set_setting(&mut self, cx: &mut Context<Self>, key: SettingKey, delta: i32) {
        self.update_settings(cx, |s| match key {
            SettingKey::ReminderPerGroup => {
                s.reminder_per_group = (s.reminder_per_group as i32 + delta).max(0) as usize
            }
            SettingKey::ChaseGraceDays => s.chase_grace_days += delta as i64,
            SettingKey::BarTitleChars => {
                s.bar_title_chars = (s.bar_title_chars as i32 + delta).max(0) as usize
            }
            SettingKey::CalendarCellMax => {
                s.calendar_cell_max = (s.calendar_cell_max as i32 + delta).max(0) as usize
            }
            SettingKey::TrashKeepDays => s.trash_keep_days += delta as i64,
            SettingKey::TrashKeepCount => {
                s.trash_keep_count = (s.trash_keep_count as i32 + delta * 50).max(0) as usize
            }
            SettingKey::BackupKeep => {
                s.backup_keep = (s.backup_keep as i32 + delta).max(0) as usize
            }
            SettingKey::TagsPerRow => {
                s.tags_per_row = (s.tags_per_row as i32 + delta).max(0) as usize
            }
            // 开关型的不走步进
            SettingKey::Autostart | SettingKey::CloseToTaskbar => {}
            _ => {}
        });
    }

    /// 由设置值与托盘可用性算出关闭行为。唯一计算点。
    fn compute_close_mode(&self) -> CloseMode {
        if !self.data.settings.close_to_taskbar {
            return CloseMode::Quit;
        }
        if self.tray_ready {
            CloseMode::Tray
        } else {
            CloseMode::Minimize
        }
    }

    /// 切换「点关闭时退到托盘」。
    ///
    /// 设置项的名字还叫 `close_to_taskbar`（v8 字段，改 serde 名会让已有文件丢设置），
    /// 但语义已经是托盘。加 alias 而不是改名，见 model.rs。
    pub fn toggle_close_to_taskbar(&mut self, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| s.close_to_taskbar = !s.close_to_taskbar);
        let mode = self.compute_close_mode();
        self.hint = Some(SharedString::from(match mode {
            CloseMode::Quit => "关闭按钮现在会直接退出程序",
            CloseMode::Tray => "关闭按钮现在会退到右下角托盘，双击托盘图标即回",
            CloseMode::Minimize => {
                "托盘未能启动，关闭时改为最小化到任务栏（不然窗口会找不回来）"
            }
        }));
    }

    /// 切换「每天第一次打开弹一条今日摘要」。关掉后横幅不再自动出现，铃铛提醒中心仍可用。
    pub fn toggle_daily_digest(&mut self, cx: &mut Context<Self>) {
        self.update_settings(cx, |s| s.daily_digest = !s.daily_digest);
        if self.data.settings.daily_digest {
            // 刚打开：今天还没弹过的话立刻算一次并显示，给用户即时反馈。
            self.maybe_show_digest();
        } else {
            self.digest = None;
        }
        cx.notify();
    }

    /// 切换开机自启动。
    ///
    /// 注册表才是事实来源，设置里的布尔只是意图。写完之后**回读一次**，
    /// 用回读结果覆盖设置——否则权限被拒、杀软拦下 Run 键时，
    /// 界面会一直显示「已开启」而实际没生效，那是骗人。
    pub fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        let want = !self.data.settings.autostart;
        let exe = std::env::current_exe().ok();
        let result = match (&exe, want) {
            (Some(path), true) => autostart::enable(path),
            (_, true) => Err("拿不到自己的可执行文件路径".to_string()),
            (Some(path), false) => autostart::disable(path),
            (None, false) => Ok(()),
        };
        // 以实际状态为准，而不是以「我以为我写了」为准
        let actual = exe.as_deref().map(autostart::is_enabled).unwrap_or(false);
        self.update_settings(cx, |s| s.autostart = actual);
        self.hint = Some(match result {
            Ok(_) if actual => SharedString::from("已开启开机自启动"),
            Ok(_) => SharedString::from("已关闭开机自启动"),
            Err(e) => SharedString::from(format!("自启动设置未生效：{e}")),
        });
    }

    /// 切换枚举型设置（主题 / 滚动条 / 默认视图 / 默认缩放）。
    pub fn cycle_setting(&mut self, cx: &mut Context<Self>, key: SettingKey) {
        self.update_settings(cx, |s| match key {
            SettingKey::Dark => s.dark = !s.dark,
            SettingKey::ScrollbarMode => s.scrollbar_mode = (s.scrollbar_mode + 1) % 3,
            SettingKey::DefaultView => s.default_view = (s.default_view + 1) % 4,
            SettingKey::DefaultZoom => s.default_zoom = (s.default_zoom + 1) % 3,
            SettingKey::SmoothMode => s.smooth_mode = !s.smooth_mode,
            _ => {}
        });
        if matches!(key, SettingKey::SmoothMode) {
            self.hint = Some(SharedString::from(if self.data.settings.smooth_mode {
                "流畅模式已开启：面板不透明、无阴影（渐变保留），更省 CPU"
            } else {
                "流畅模式已关闭：恢复玻璃质感与卡片柔影"
            }));
            cx.notify();
        }
    }

    /// 应用设置里的回收站保留策略（改完立刻清一次，用户能马上看到条数变化）。
    pub fn apply_trash_policy(&mut self, cx: &mut Context<Self>) {
        let (days, cap) = (self.data.settings.trash_keep_days, self.data.settings.trash_keep_count);
        let n = self.data.prune_trash(Local::now().timestamp(), days, cap);
        if n > 0 {
            self.persist();
            self.hint = Some(SharedString::from(format!(
                "按新的保留策略清理了 {n} 项"
            )));
        } else {
            self.hint = Some(SharedString::from("当前没有超出保留策略的条目"));
        }
        cx.notify();
    }

    /// 把当前选择的滚动条模式写进主题。
    ///
    /// 默认 **常驻**：甘特图月档的横向滚动条在 `Scrolling` 模式下不滚就看不见，
    /// 而普通鼠标滚轮又被外层纵向容器吃掉，结果就是用户完全没有横向操作入口
    /// （见 PLAN-scroll-trash-settings §1）。
    pub fn apply_scrollbar_mode(&self, cx: &mut Context<Self>) {
        let mode = match self.scrollbar_mode {
            0 => gpui_kit::component::scroll::ScrollbarMode::Scrolling,
            1 => gpui_kit::component::scroll::ScrollbarMode::Hover,
            _ => gpui_kit::component::scroll::ScrollbarMode::Always,
        };
        gpui_kit::component::theme::Theme::set_scrollbar_mode(mode, cx);
    }

    // ── 甘特图时间导航 ────────────────────────────────────

    /// 当前窗口锚点日；未翻页时为今天。
    pub fn gantt_anchor_date(&self) -> NaiveDate {
        self.gantt_anchor
            .unwrap_or_else(|| gantt::today_from_ts(self.now))
    }

    /// 按半个窗口翻页：`dir` 为负向前、为正向后。
    pub fn gantt_page(&mut self, dir: i32, cx: &mut Context<Self>) {
        let zoom = gantt::Zoom::from_u8(self.gantt_zoom);
        let base = self.gantt_anchor_date();
        // 月档整月翻页：按天数加会因大小月漂到隔月，锚点必须落在同月的 1 号
        self.gantt_anchor = Some(match zoom {
            gantt::Zoom::Month => gantt::add_months_signed(base, dir),
            _ => base + Duration::days(zoom.nav_step() * dir as i64),
        });
        cx.notify();
    }

    /// 回到今天（清除锚点）。
    pub fn gantt_back_to_today(&mut self, cx: &mut Context<Self>) {
        if self.gantt_anchor.take().is_some() {
            cx.notify();
        }
    }

    /// 切换缩放档位，同时把窗口重新对齐到新档位的刻度边界。
    pub fn set_gantt_zoom(&mut self, level: u8, cx: &mut Context<Self>) {
        if self.gantt_zoom != level {
            self.gantt_zoom = level;
            cx.notify();
        }
    }

    /// 甘特图要画的任务：**全部任务**经筛选器过滤，不跟随左侧导航。
    ///
    /// 跟随导航会让跨清单的排期看不全，依赖连线两端也可能被切掉。
    pub fn gantt_todos(&self) -> Vec<&Todo> {
        let all: Vec<&Todo> = self.data.todos.iter().collect();
        gantt::filter_todos(&all, &self.gantt_filter, self.now)
    }

    pub fn gantt_toggle_hide_completed(&mut self, cx: &mut Context<Self>) {
        self.gantt_filter.hide_completed = !self.gantt_filter.hide_completed;
        cx.notify();
    }

    pub fn gantt_toggle_only_overdue(&mut self, cx: &mut Context<Self>) {
        self.gantt_filter.only_overdue = !self.gantt_filter.only_overdue;
        cx.notify();
    }

    pub fn gantt_toggle_priority(&mut self, p: Priority, cx: &mut Context<Self>) {
        self.gantt_filter.toggle_priority(p);
        cx.notify();
    }

    pub fn gantt_toggle_tag(&mut self, tag: String, cx: &mut Context<Self>) {
        self.gantt_filter.toggle_tag(&tag);
        cx.notify();
    }

    pub fn gantt_reset_filter(&mut self, cx: &mut Context<Self>) {
        if !self.gantt_filter.is_default() {
            self.gantt_filter = gantt::GanttFilter::default();
            // 清单筛选的真相在侧边栏，重置只该清掉「筛选行里能改的那些」，
            // 否则侧边栏还高亮着某个清单、甘特图却把它放回来了。
            self.gantt_filter.list_ids = logic::list_ids_from_nav(&self.nav);
            cx.notify();
        }
    }

    /// 松手提交拖拽：算出新时间、写盘、给反馈。
    ///
    /// 拖动过程中只改内存里的预览位移，不碰 `self.data`，避免每帧都落盘。
    /// 时间轴条形的点击 / 拖拽分工（需求 GANTT-33）。
    ///
    /// 拖完抬手时 GPUI 会先派发 MouseUp（提交改期）、紧接着再派发 div 的
    /// `on_click`。如果不加这道闸，用户「只想把条形挪两天」就会被顺带
    /// 跳到任务列表，还会把「已改期」的提示覆盖成选中提示。
    /// 这里记下刚拖过的任务 id，让紧随其后的那次 click 认账并跳过。
    pub fn pick_gantt_bar(&mut self, id: u64, cx: &mut Context<Self>) {
        if gantt::swallow_bar_click(self.gantt_drag_moved, id) {
            self.gantt_drag_moved = None;
            return;
        }
        // 只就地选中，不切视图——「跳去任务列表编辑」是左侧任务树的职责
        self.selected = Some(id);
        if let Some(t) = self.data.todo_by_id(id) {
            let title = truncate(&t.title.clone(), 14);
            self.hint = Some(
                format!("已选中「{title}」· 拖条形改时间，点左侧任务名去编辑详情")
                    .into(),
            );
        }
        cx.notify();
    }

    pub fn commit_gantt_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.gantt_drag.take() else {
            return;
        };
        if drag.delta_secs == 0 {
            cx.notify();
            return;
        }
        let Some(todo) = self.data.todos.iter().find(|t| t.id == drag.todo_id) else {
            cx.notify();
            return;
        };
        let Some((start, due)) = gantt::apply_drag(todo, drag.mode, drag.delta_secs) else {
            cx.notify();
            return;
        };
        let title = todo.title.clone();
        self.set_todo_time(drag.todo_id, start, Some(due), cx);
        // 让紧随其后的 click 知道自己其实是拖拽的收尾，别再叠加选中逻辑
        self.gantt_drag_moved = Some(drag.todo_id);
        let verb = match drag.mode {
            gantt::DragMode::Move => "改期",
            gantt::DragMode::ResizeStart => "调整开始",
            gantt::DragMode::ResizeEnd => "调整截止",
        };
        self.hint = Some(
            format!(
                "已{verb}「{}」→ {}",
                truncate(&title, 14),
                model::format_datetime(due)
            )
            .into(),
        );
        cx.notify();
    }

    /// 看板：按下卡片起拖（P1 跨列改阶段）。
    ///
    /// 与甘特按下起拖同构：置状态 + 填预览 + notify 主视图（让原卡淡出）+ notify overlay
    /// （开始每帧重画拖影）。拖影尺寸取源列的实际宽度（列矩形已由 prepaint 回填），
    /// 列宽之外再夹一下，别让拖影比屏幕还宽。命中判定交给 overlay。
    pub fn start_pipeline_drag(
        &mut self,
        req_id: u64,
        pos: Point<Pixels>,
        accent: Hsla,
        cx: &mut Context<Self>,
    ) {
        // 重入保护：上一次拖拽尚未收尾时不叠新的（同甘特按下起拖）。
        if self.pipeline_drag.is_some() {
            return;
        }
        let stage = self.data.req_by_id(req_id).and_then(|r| r.stage_id);
        let gw = {
            let cols = self.pipeline_col_bounds.borrow();
            cols.get(&stage)
                .map(|c| c.w)
                .unwrap_or(240.0)
                .clamp(180.0, 320.0)
        };
        let gh = 96.0;
        let px = f32::from(pos.x);
        let py = f32::from(pos.y);
        let gx = px - gw * 0.5;
        let gy = py - gh * 0.5;
        self.pipeline_drag = Some(PipelineDrag { req_id, hover: None });
        *self.pipeline_preview.borrow_mut() = Some(pipeline_drag::PipelinePreview {
            req_id,
            gx,
            gy,
            gw,
            gh,
            accent,
            hover: None,
            moved: false,
            start_x: px,
            start_y: py,
        });
        cx.notify();
        if let Some(overlay) = self.pipeline_overlay.as_ref().and_then(|w| w.upgrade()) {
            overlay.update(cx, |_, cx| cx.notify());
        }
    }

    /// 看板：松手提交落点列的阶段变更。
    ///
    /// `hover` 是 overlay 在移动中同步过来的落点列；空（拖出看板）则只清状态、不改阶段。
    /// 成功后记下 `pipeline_drag_moved`，让紧随其后的 click 认账跳过选中（避免拖完顺带弹详情）。
    pub fn commit_pipeline_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.pipeline_drag.take() else {
            return;
        };
        let Some(target) = drag.hover else {
            cx.notify();
            return;
        };
        let now = Local::now().timestamp();
        let title = self
            .data
            .req_by_id(drag.req_id)
            .map(|r| truncate(&r.title, 14))
            .unwrap_or_default();
        if self.data.set_requirement_stage(drag.req_id, target, now) {
            // 让紧随其后的 click 知道自己其实是拖拽的收尾，别再叠加选中。
            self.pipeline_drag_moved = Some(drag.req_id);
            let to = target
                .and_then(|sid| self.data.stage_name(sid))
                .unwrap_or_else(|| "未归类".to_string());
            self.hint = Some(format!("已把「{title}」移到 {to}").into());
            self.persist();
        }
        cx.notify();
    }

    // ── 任务依赖 ──────────────────────────────────────────

    /// 按标题模糊匹配可用作前置的其它任务，同名归并后最多 6 条。
    pub fn dep_candidates(&self, id: u64, query: &str) -> Vec<deps::Candidate> {
        let q = query.trim().to_lowercase();
        let taken: Vec<u64> = self
            .data
            .todos
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.deps.clone())
            .unwrap_or_default();
        let raw: Vec<(u64, String)> = self
            .data
            .todos
            .iter()
            .filter(|t| t.id != id && !taken.contains(&t.id) && !t.is_deleted())
            .filter(|t| q.is_empty() || t.title.to_lowercase().contains(&q))
            .filter(|t| !deps::would_cycle(&self.data.todos, id, t.id))
            .map(|t| (t.id, t.title.clone()))
            .collect();
        // 同名任务合并成一个芯片，否则界面上看着像重复渲染的 bug
        let mut out = deps::dedup_candidates(&raw);
        out.truncate(6);
        out
    }

    /// 按输入框里的标题添加：唯一命中直接加，多个命中提示说得更准。
    pub fn add_dep_by_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.selected else { return };
        let text = self.dep_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let hits: Vec<deps::Candidate> = self
            .dep_candidates(id, &text)
            .into_iter()
            .filter(|c| c.label == text)
            .collect();
        match hits.len() {
            0 => {
                self.hint = Some(format!("没有找到标题为「{text}」的可依赖任务").into());
            }
            1 => self.apply_candidate(id, &hits[0], window, cx),
            n => {
                self.hint = Some(format!("「{text}」匹配到 {n} 个不同任务，请用更完整的标题").into());
            }
        }
        cx.notify();
    }

    /// 应用一个候选：加依赖、清空输入、同名多个时在提示里说明。
    pub fn apply_candidate(
        &mut self,
        id: u64,
        cand: &deps::Candidate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.data.add_dep(id, cand.id) {
            return;
        }
        self.persist();
        self.dep_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        let base = cand.label.split(" ×").next().unwrap_or(&cand.label);
        self.hint = Some(if cand.same_title > 1 {
            format!("已添加前置「{base}」（有 {} 个同名，取了最早的那个）", cand.same_title).into()
        } else {
            format!("已添加前置「{base}」").into()
        });
    }

    pub fn remove_dep(&mut self, id: u64, dep: u64, cx: &mut Context<Self>) {
        if self.data.remove_dep(id, dep) {
            self.persist();
            cx.notify();
        }
    }

    /// 解析输入框里的日期并跳转。解析失败只提示，不改变当前窗口。
    pub fn gantt_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.gantt_jump_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        // 先按自然语言解析（「下周一」「明天」），再退回显式日期格式
        let ts = parse_natural(&text).or_else(|| model::parse_due(&text));
        match ts {
            Some(ts) => {
                let anchor = gantt::today_from_ts(ts);
                self.gantt_anchor = Some(anchor);
                self.gantt_jump_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.hint = Some(format!("已跳转到 {anchor}").into());
            }
            None => {
                self.hint = Some(format!("无法识别「{text}」这个日期").into());
            }
        }
        cx.notify();
    }

    // ── 附件 ──────────────────────────────────────────────

    /// 取出某个挂载点上的全部附件（只读）。
    pub fn attachments_of(&self, target: AttachTarget) -> &[Attachment] {
        match target {
            AttachTarget::List(id) => self
                .data
                .list_by_id(id)
                .map(|l| l.attachments.as_slice())
                .unwrap_or(&[]),
            AttachTarget::Todo(id) => self
                .data
                .todo_by_id(id)
                .map(|t| t.attachments.as_slice())
                .unwrap_or(&[]),
        }
    }

    /// 按 ID 找一个附件（清单与任务两侧共用同一个 ID 空间）。
    pub fn find_attachment(&self, att_id: u64) -> Option<Attachment> {
        self.data
            .lists
            .iter()
            .flat_map(|l| l.attachments.iter())
            .chain(self.data.todos.iter().flat_map(|t| t.attachments.iter()))
            .find(|a| a.id == att_id)
            .cloned()
    }

    /// 弹出系统对话框选文件 / 目录，选中后导入并挂到 `target` 上。
    ///
    /// 对话框与文件复制都跑在后台线程，不阻塞界面。
    pub fn pick_attachment(&mut self, target: AttachTarget, dir: bool, cx: &mut Context<Self>) {
        let title = if dir { "选择要插入的文件夹" } else { "选择要插入的文件" };
        // 先分配 ID：即使导入失败也只是浪费一个编号，不影响正确性
        let att_id = self.data.next_attachment_id;
        self.data.next_attachment_id += 1;
        let now = Local::now().timestamp();

        cx.spawn(async move |this, cx| {
            let dialog = rfd::AsyncFileDialog::new().set_title(title);
            let picked = if dir {
                dialog.pick_folder().await
            } else {
                dialog.pick_file().await
            };
            let Some(handle) = picked else {
                return; // 用户取消
            };
            let src: PathBuf = handle.path().to_path_buf();

            // 复制可能很慢（大目录），放后台线程
            let imported = cx
                .background_executor()
                .spawn(async move { files::import(&src, att_id, now) })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.finish_add_attachment(target, imported, cx)
            });
        })
        .detach();
    }

    /// 当前可以把附件挂到哪里：优先挂在选中的任务上，其次是当前自定义清单。
    ///
    /// 智能清单（所有 / 今天 / 最近 7 天 / 已完成）与标签视图没有对应的清单实体，
    /// 这时返回 `None`，粘贴时提示用户先选一个任务或清单。
    pub fn current_attach_target(&self) -> Option<AttachTarget> {
        if let Some(id) = self.selected {
            if self.data.todo_by_id(id).is_some() {
                return Some(AttachTarget::Todo(id));
            }
        }
        match self.nav {
            Nav::List(id) => Some(AttachTarget::List(id)),
            _ => None,
        }
    }

    /// 把一批本地路径导入为附件（粘贴 / 拖入共用）。
    ///
    /// ID 先一次性分配好，复制放到后台线程，导入期间界面不会被卡住。
    pub fn import_paths(
        &mut self,
        target: AttachTarget,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        let now = Local::now().timestamp();
        let first_id = self.data.next_attachment_id;
        self.data.next_attachment_id += paths.len() as u64;

        cx.spawn(async move |this, cx| {
            let results = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .iter()
                        .enumerate()
                        .map(|(i, p)| files::import(p, first_id + i as u64, now))
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_add_attachments(target, results, cx)
            });
        })
        .detach();
    }

    /// 一批导入结果落地到数据里，只给一条汇总提示。
    fn finish_add_attachments(
        &mut self,
        target: AttachTarget,
        results: Vec<std::io::Result<Attachment>>,
        cx: &mut Context<Self>,
    ) {
        let mut ok = 0usize;
        let mut last_err: Option<String> = None;
        for result in results {
            match result {
                Ok(att) => {
                    let attached = match target {
                        AttachTarget::List(id) => self
                            .data
                            .lists
                            .iter_mut()
                            .find(|l| l.id == id)
                            .map(|l| l.attachments.push(att))
                            .is_some(),
                        AttachTarget::Todo(id) => self
                            .data
                            .todo_by_id_mut(id)
                            .map(|t| t.attachments.push(att))
                            .is_some(),
                    };
                    if attached {
                        ok += 1;
                    }
                }
                Err(e) => last_err = Some(e.to_string()),
            }
        }

        self.hint = Some(SharedString::from(match (ok, last_err) {
            (0, Some(e)) => format!("插入附件失败：{e}"),
            (0, None) => "插入失败：目标已不存在".to_string(),
            (n, Some(e)) => format!("已插入 {n} 个附件，另有失败：{e}"),
            (1, None) => "已插入 1 个附件".to_string(),
            (n, None) => format!("已插入 {n} 个附件"),
        }));
        self.data.normalize();
        self.persist();
        cx.notify();
    }

    /// Ctrl+V：剪贴板里是文件 / 目录时导入为附件。
    ///
    /// 剪贴板里只有文本时什么都不做，文本粘贴照常交给输入框。
    pub fn paste_attachments(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let paths: Vec<PathBuf> = item
            .entries
            .iter()
            .filter_map(|entry| match entry {
                ClipboardEntry::ExternalPaths(p) => Some(p.paths().to_vec()),
                _ => None,
            })
            .flatten()
            .collect();
        if paths.is_empty() {
            return;
        }

        let Some(target) = self.current_attach_target() else {
            self.hint = Some(SharedString::from(
                "请先选中一个任务，或进入一个自定义清单，再粘贴附件",
            ));
            cx.notify();
            return;
        };
        self.import_paths(target, paths, cx);
    }

    /// 系统文件被拖进附件区时调用。
    pub fn drop_attachments(
        &mut self,
        target: AttachTarget,
        paths: &ExternalPaths,
        cx: &mut Context<Self>,
    ) {
        self.import_paths(target, paths.paths().to_vec(), cx);
    }

    /// 导入结果落地到数据里。导入失败时把原因写进提示条。
    fn finish_add_attachment(
        &mut self,
        target: AttachTarget,
        result: std::io::Result<Attachment>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(att) => {
                let name = att.name.clone();
                let attached = match target {
                    AttachTarget::List(id) => self
                        .data
                        .lists
                        .iter_mut()
                        .find(|l| l.id == id)
                        .map(|l| l.attachments.push(att))
                        .is_some(),
                    AttachTarget::Todo(id) => self
                        .data
                        .todo_by_id_mut(id)
                        .map(|t| t.attachments.push(att))
                        .is_some(),
                };
                self.hint = Some(SharedString::from(if attached {
                    format!("已插入「{name}」")
                } else {
                    "插入失败：目标已不存在".to_string()
                }));
            }
            Err(e) => {
                self.hint = Some(SharedString::from(format!("插入附件失败：{e}")));
            }
        }
        self.data.normalize();
        self.persist();
        cx.notify();
    }

    /// 移除附件：同时删掉磁盘上的副本。
    pub fn remove_attachment(&mut self, target: AttachTarget, att_id: u64, cx: &mut Context<Self>) {
        let removed = match target {
            AttachTarget::List(id) => self
                .data
                .lists
                .iter_mut()
                .find(|l| l.id == id)
                .and_then(|l| {
                    let pos = l.attachments.iter().position(|a| a.id == att_id)?;
                    Some(l.attachments.remove(pos))
                }),
            AttachTarget::Todo(id) => self.data.todo_by_id_mut(id).and_then(|t| {
                let pos = t.attachments.iter().position(|a| a.id == att_id)?;
                Some(t.attachments.remove(pos))
            }),
        };
        let Some(att) = removed else { return };

        if let Err(e) = files::remove(&att) {
            self.hint = Some(SharedString::from(format!("删除附件文件失败：{e}")));
        }
        self.expanded_attachments.retain(|id| *id != att_id);
        self.data.normalize();
        self.persist();
        cx.notify();
    }

    /// 展开 / 收起目录型附件。
    pub fn toggle_attachment(&mut self, att_id: u64, cx: &mut Context<Self>) {
        if let Some(pos) = self.expanded_attachments.iter().position(|x| *x == att_id) {
            self.expanded_attachments.remove(pos);
        } else {
            self.expanded_attachments.push(att_id);
        }
        cx.notify();
    }

    pub fn is_attachment_expanded(&self, att_id: u64) -> bool {
        self.expanded_attachments.contains(&att_id)
    }

    /// 用系统默认程序打开附件。
    pub fn open_attachment(&mut self, att_id: u64, cx: &mut Context<Self>) {
        let Some(att) = self.find_attachment(att_id) else {
            return;
        };
        if !att.exists() {
            self.hint = Some(SharedString::from(format!(
                "「{}」已不在磁盘上。应在：{}",
                att.name,
                att.path().display()
            )));
            cx.notify();
            return;
        }
        if let Err(e) = files::open_with_system(&att.path()) {
            self.hint = Some(SharedString::from(format!("打开失败：{e}")));
        }
        cx.notify();
    }

    /// 在资源管理器中定位附件（打开所在文件夹并选中它）。
    /// 文件已丢失时退而打开附件根目录，并把"应在的完整路径"显示出来方便核对。
    pub fn reveal_attachment(&mut self, att_id: u64, cx: &mut Context<Self>) {
        let Some(att) = self.find_attachment(att_id) else {
            return;
        };
        let path = att.path();
        if path.exists() {
            if let Err(e) = files::reveal_in_explorer(&path) {
                self.hint = Some(SharedString::from(format!("无法打开所在位置：{e}")));
            }
        } else {
            // 文件确实不在了：打开它本应在的那个 ID 目录（而不是笼统的 files 根），
            // 让用户能就地核对到底是没同步过来、还是数据目录变了。
            let parent = path
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(files::files_root);
            let open_dir = if parent.exists() { parent } else { files::files_root() };
            self.hint = Some(SharedString::from(format!(
                "「{}」已不在磁盘上，已打开它本应在的目录供你核对。应在：{}",
                att.name,
                path.display()
            )));
            let _ = files::open_with_system(&open_dir);
        }
        cx.notify();
    }

    /// 选中任务时把它的备注同步进输入框。
    pub fn select_todo(&mut self, id: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        // 先把上一个任务的备注落盘，否则输入框被覆盖后就找不回来了
        self.sync_notes(cx);
        // 详情面板会整体重建成另一个任务的表单，带着焦点的输入框必须先失焦
        self.blur_inputs(window, cx);
        self.selected = id;
        // 换任务时浮层要回到「跟随该任务的截止时间」，不能停在上一张翻到的月份
        self.time_pop_month = None;
        if let Some(id) = id {
            let notes = self
                .data
                .todo_by_id(id)
                .map(|t| t.notes.clone())
                .unwrap_or_default();
            self.notes_input
                .update(cx, |state, cx| state.set_value(notes, window, cx));
        }
        cx.notify();
    }
    /// 从甘特图 / 日历 / 统计 / 提醒中心点某个任务时走这里。
    ///
    /// 详情面板只在任务列表视图渲染（`main.rs` 的 `view_mode == Tasks` 判定），
    /// 所以光 `select_todo` 是不够的——状态设了、界面没变，用户看到的就是
    /// 「点了没反应」。这和之前「提示条只在任务列表渲染」是同一类 bug。
    ///
    /// 跳之前先算一遍 `plan_jump_to_todo`：导航或「只看某人」把它挡住了就解掉，
    /// 并把替他改了什么写进提示条，否则筛选器看起来像自己在乱跳。
    pub fn focus_todo(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(todo) = self.data.todo_by_id(id) else {
            return;
        };
        let plan = logic::plan_jump_to_todo(
            &self.nav,
            self.gantt_filter.owner.as_deref(),
            todo,
            self.now,
        );
        let notes: Vec<&'static str> = plan.reasons.clone();
        if plan.clear_owner {
            self.gantt_filter.owner = None;
        }
        if self.nav != plan.nav {
            // 走和 set_nav 同样的联动：清单筛选是导航的派生值，只写一个会漂
            let target = plan.nav.clone();
            self.nav = target.clone();
            self.gantt_filter.list_ids = logic::list_ids_from_nav(&target);
        }
        if !notes.is_empty() {
            self.hint = Some(SharedString::from(notes.join("；")));
        }
        if self.view_mode != ViewMode::Tasks {
            self.view_mode = ViewMode::Tasks;
        }
        self.reminder_open = false;
        self.select_todo(Some(id), window, cx);
    }
    // ── 数据位置与备份（需求 SET-06~09）────────────────────

    /// 换保存位置：选一个文件夹 → 校验 → **复制**成套数据进去 → 写指路牌 → 提示重启。
    ///
    /// 三个刻意的选择：
    /// - 复制而非移动：中途失败原数据仍在原地，最坏是白忙一场，不是数据没了；
    /// - 落到 `<选定目录>\todo-bufan\`：不往用户已有的文件夹里散文件；
    /// - 必须重启才生效：数据目录是进程级一次性解析的，热切换会让已发出的
    ///   附件路径、正在写的备份指向两个不同目录。
    pub fn change_data_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let current = model::data_dir();
        cx.spawn(async move |this, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("选择新的保存位置（会在里面建 todo-bufan 子文件夹）")
                .pick_folder()
                .await
            else {
                return;
            };
            let root = handle.path().to_path_buf();
            let exe_dir = std::env::current_exe().ok().and_then(|p| {
                p.parent().map(|d| d.to_path_buf())
            });
            let home = dirs::home_dir();
            let work = cx
                .background_executor()
                .spawn(async move {
                    match model::check_new_dir(
                        &root,
                        &current,
                        home.as_deref(),
                        exe_dir.as_deref(),
                    ) {
                        Err(p) => return (p.tip().to_string(), None),
                        Ok(()) => {}
                    }
                    if !root.is_dir() {
                        if let Err(e) = std::fs::create_dir_all(&root) {
                            return (format!("无法创建目录：{e}"), None);
                        }
                    }
                    if !model::probe_writable(&root) {
                        return ("这个目录写不进去，换一个试试".to_string(), None);
                    }
                    match model::copy_data_into(&current, &root) {
                        Ok(dir) => match model::write_location(&dir) {
                            Ok(()) => (String::new(), Some(dir)),
                            Err(e) => (format!("数据已复制，但指路牌写入失败：{e}"), None),
                        },
                        Err(e) => (format!("复制失败：{e}"), None),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (err, ok) = work;
                if let Some(dir) = ok {
                    this.pending_restart = true;
                    this.hint = Some(SharedString::from(format!(
                        "已复制到 {}，重启后生效",
                        dir.display()
                    )));
                } else {
                    this.hint = Some(SharedString::from(err));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 重启程序。只在搬家 / 恢复之后提供，避免用户以为「改了就得重启」。
    pub fn restart_app(&mut self, cx: &mut Context<Self>) {
        let Ok(exe) = std::env::current_exe() else {
            self.hint = Some(SharedString::from("找不到自身路径，请手动重启程序"));
            cx.notify();
            return;
        };
        match std::process::Command::new(&exe).spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => {
                self.hint = Some(SharedString::from(format!("启动新实例失败：{e}")));
                cx.notify();
            }
        }
    }

    /// 导出一套完整备份到用户选的文件夹。
    pub fn export_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let dir = model::data_dir();
        cx.spawn(async move |this, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("选择存放备份的文件夹")
                .pick_folder()
                .await
            else {
                return;
            };
            let root = handle.path().to_path_buf();
            let ts = Local::now().timestamp();
            let work = cx
                .background_executor()
                .spawn(async move { match model::export_to(&dir, &root, ts) {
                    Ok(p) => (String::new(), Some(p)),
                    Err(e) => (format!("导出失败：{e}"), None),
                } })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (err, ok) = work;
                this.hint = Some(SharedString::from(match ok {
                    Some(p) => format!("已导出到 {}", p.display()),
                    None => err,
                }));
                cx.notify();
            });
        })
        .detach();
    }

    /// 第一步：选备份文件夹并验货，把「有几个任务」报给用户确认。
    /// 真正执行放在 `confirm_import_data`，避免选错文件夹就直接覆盖现状。
    pub fn begin_import_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        cx.spawn(async move |this, cx| {
            let Some(handle) = rfd::AsyncFileDialog::new()
                .set_title("选择要恢复的备份文件夹")
                .pick_folder()
                .await
            else {
                return;
            };
            let src = handle.path().to_path_buf();
            let checked = src.clone();
            let work = cx
                .background_executor()
                .spawn(async move { match model::inspect_backup(&checked) {
                    Ok(info) => (String::new(), Some(info)),
                    Err(e) => (e, None),
                } })
                .await;
            let _ = this.update(cx, |this, cx| {
                let (err, info) = work;
                match info {
                    Some(i) => {
                        let files = if i.has_files { "含附件" } else { "无附件目录" };
                        this.pending_import = Some(src.clone());
                        this.hint = Some(SharedString::from(format!(
                            "备份：{} 个任务 / {} 个清单 / {files}。再点一次「确认恢复」才会执行，当前数据会先改名保留。",
                            i.tasks, i.lists
                        )));
                    }
                    None => {
                        this.pending_import = None;
                        this.hint = Some(SharedString::from(err));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 第二步：真正恢复。
    pub fn confirm_import_data(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = window;
        let Some(src) = self.pending_import.clone() else {
            return;
        };
        self.pending_import = None;
        let dir = model::data_dir();
        let ts = Local::now().timestamp();
        let work = model::import_from(&src, &dir, ts);
        match work {
            Ok(n) => {
                self.pending_restart = true;
                self.hint = Some(SharedString::from(format!(
                    "已恢复（{n} 项内容）。原数据已改名保留在数据目录里，重启后加载新数据"
                )));
            }
            Err(e) => {
                self.hint = Some(SharedString::from(e));
            }
        }
        cx.notify();
    }

    /// 打开当前数据目录（资源管理器）。
    pub fn open_data_dir(&mut self, cx: &mut Context<Self>) {
        let dir = model::data_dir();
        if let Err(e) = files::open_with_system(&dir) {
            self.hint = Some(SharedString::from(format!("打不开该目录：{e}")));
        }
        cx.notify();
    }

    /// 面板上显示的数据目录。`--data=` 指到具体文件时也要能看出在哪。
    pub fn data_dir_display(&self) -> PathBuf {
        model::data_dir()
    }

    /// 当前应用是不是在用搬家后的位置。
    pub fn is_relocated(&self) -> bool {
        model::data_dir() != model::default_data_dir()
    }

    /// 数据目录占用（限制文件数，附件多时不至于卡住界面）。
    pub fn data_usage(&self) -> model::DirUsage {
        model::dir_usage(&model::data_dir(), 4000)
    }
}

impl Render for TodoApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 输入组件没有变更回调，渲染时顺手把备注写回任务
        self.sync_notes(cx);
        // 日档要把 24 小时铺满，得先知道时间轴有多宽。布局是 flex，
        // 渲染前量不到，只能按已知列宽推算（见 gantt::timeline_avail_w）。
        let win_w = f32::from(window.viewport_size().width);
        let win_h = f32::from(window.viewport_size().height);
        self.gantt_avail_w = gantt::timeline_avail_w(win_w, !self.sidebar_collapsed);
        // 面板最高约 260px，贴在铃铛上方、留 40px 底边距
        self.reminder_top = (win_h - 300.0).max(60.0);
        let pal = if self.is_dark {
            Palette::dark()
        } else {
            Palette::light()
        }
        .smooth(self.data.settings.smooth_mode);

        // 标题栏必须真的渲染出来：窗口用的是自绘标题栏（appears_transparent），
        // 只设置 WindowOptions 而不渲染 TitleBar 元素的话，系统标题栏被隐藏后
        // 就再也没有最小化 / 最大化 / 关闭按钮了。
        let title_bar = TitleBar::new().child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .size(px(18.0))
                        .rounded_full()
                        .bg(pal.brand)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(0xFFFFFF))
                                .child("T"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(pal.text_secondary)
                        .child("Todo不烦"),
                ),
        );

        div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .font_family(view::palette::UI_FONT)
            // AURA 粉彩渐变底：上层 rail/侧栏/详情是半透明，透出这层渐变 → 玻璃感。
            // linear_gradient 只接两个色标，取淡紫→淡桃两端。
            .bg(linear_gradient(
                135.,
                linear_color_stop(pal.grad_top, 0.0),
                linear_color_stop(pal.grad_bottom, 1.0),
            ))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "enter" => {
                        let title_focused =
                            this.title_input.read(cx).focus_handle(cx).is_focused(window);
                        let sub_focused = this
                            .subtask_input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        let list_focused = this
                            .list_name_input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        let owner_focused = this
                            .owner_input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        let cell_focused = this
                            .cell_input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        let tag_focused =
                            this.tag_input.read(cx).focus_handle(cx).is_focused(window);
                        let jump_focused = this
                            .gantt_jump_input
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window);
                        let dep_focused =
                            this.dep_input.read(cx).focus_handle(cx).is_focused(window);
                        let time_focused =
                            this.time_input.read(cx).focus_handle(cx).is_focused(window);
                        if title_focused {
                            this.add_todo(window, cx);
                        } else if owner_focused {
                            // 指派负责人与标签同一种手感：回车即提交，不必再点「指派」。
                            if let Some(id) = this.selected {
                                this.apply_owner_input(id, window, cx);
                            }
                        } else if cell_focused {
                            // 人员表格的就地编辑：回车 = ✓。
                            // 原型里承诺的就是「Enter 保存」，这也是表格类交互的通用手感。
                            if let Some((pid, key)) = this.editing_cell.clone() {
                                this.commit_cell_edit(pid, key, window, cx);
                            }
                        } else if dep_focused {
                            this.add_dep_by_title(window, cx);
                        } else if time_focused {
                            this.time_pop_apply_text(window, cx);
                        } else if sub_focused {
                            if let Some(id) = this.selected {
                                this.add_subtask(id, window, cx);
                            }
                        } else if tag_focused {
                            if let Some(id) = this.selected {
                                this.add_tag(id, window, cx);
                            }
                        } else if jump_focused {
                            this.gantt_jump(window, cx);
                        } else if list_focused {
                            this.create_list(window, cx);
                        }
                    }
                    "escape" => {
                        this.close_detail(window, cx);
                        this.add_expanded = false;
                        this.show_new_list = false;
                        this.editing_list = None;
                        cx.notify();
                    }
                    // Ctrl+V：剪贴板里是文件 / 目录时导入为附件。
                    // 纯文本不受影响，照常由输入框处理。
                    "v" if event.keystroke.modifiers.control && !event.keystroke.modifiers.alt => {
                        this.paste_attachments(cx);
                    }
                    _ => {}
                }
            }))
            // 提醒面板的捕获区。必须排在最前面：GPUI 命中测试是「后画的先收到」，
            // 放在面板之后会把面板自己的点击吃掉。
            .when(self.reminder_open, |d| {
                d.child(
                    div()
                        .id("rem_backdrop")
                        .absolute()
                        .inset_0()
                        .on_click(cx.listener(|this, _, _, cx| this.close_reminders(cx))),
                )
            })
            .child(title_bar)
            // 每日摘要横幅：全宽一条，贴在标题栏下、主区上。可「查看提醒」直接打开提醒中心，
            // 也可 × 关掉（今天不再自动弹）。
            .when(self.digest.is_some(), |d| {
                let dg = match self.digest {
                    Some(x) => x,
                    None => return d,
                };
                d.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(16.0))
                        .py(px(8.0))
                        .bg(pal.brand_soft)
                        .border_b_1()
                        .border_color(pal.border)
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(13.0))
                                .text_color(pal.text_secondary)
                                .child(format!(
                                    "今天该看的：逾期 {} · 等我验收 {} · 被前置阻塞 {}",
                                    dg.overdue, dg.awaiting, dg.blocked
                                )),
                        )
                        .child(
                            div()
                                .id("digest_open")
                                .cursor_pointer()
                                .px(px(10.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .text_size(px(12.0))
                                .text_color(pal.brand)
                                .hover(|s| s.bg(pal.hover))
                                .child("查看提醒")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.digest = None;
                                    this.toggle_reminders(cx);
                                })),
                        )
                        .child(
                            div()
                                .id("digest_close")
                                .cursor_pointer()
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .text_size(px(13.0))
                                .text_color(pal.text_tertiary)
                                .hover(|s| s.bg(pal.hover).text_color(pal.danger))
                                .child("×")
                                .on_click(cx.listener(|this, _, _, cx| this.dismiss_digest(cx))),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_row()
                    .child(view::rail::render(self, &pal, cx))
                    // 人员页是全局台账，与"看哪个清单"无关；这里收掉左侧清单列，宽表格才能拿满整行。
                    .when(!self.sidebar_collapsed && self.view_mode != ViewMode::People, |d| {
                        d.child(view::sidebar::render(self, &pal, cx))
                    })
                    .child(view::main_area::render(self, &pal, cx))
                    // 右侧栏同一时刻只放一个面板：设置优先，否则任务视图放详情。
                    // 设置在任何视图都能打开，这样在甘特图里也能顺手调列宽。
                    .when(self.show_settings, |d| {
                        d.child(view::settings_view::render(self, &pal, cx))
                    })
                    .when(!self.show_settings && self.view_mode == ViewMode::Tasks, |d| {
                        d.child(view::detail::render(self, &pal, cx))
                    }),
            )
            // 提醒面板本体。放在捕获区之后 → 画在其上层，能收到自己的点击。
            // 用 top 而不是 bottom 定位：`bottom` 在这个 flex 根上没有按预期生效，
            // 面板底部会被窗口下缘切掉。
            .when(self.reminder_open, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(self.reminder_top))
                        .left(px(gantt::RAIL_W + 4.0))
                        .occlude()
                        .p(px(10.0))
                        .rounded(px(10.0))
                        .bg(pal.panel_bg)
                        .border_1()
                        .border_color(pal.border)
                        .child(view::rail::reminder_panel(self, &pal, cx.entity())),
                )
            })
    }
}

fn main() {
    // 单实例：已有实例在跑就提示并退出，避免多开导致同一份 todos.json 被来回覆盖。
    single_instance::ensure_single_instance();
    // 解析启动参数。解析失败不阻断启动：降级为默认行为并把原因显示在提示条里。
    let (args, parse_error) = match cli::parse(std::env::args().skip(1)) {
        Ok(args) => (args, None),
        Err(e) => (LaunchArgs::default(), Some(e)),
    };
    if let Some(path) = &args.data {
        model::set_data_path(path);
    }
    let startup_hint: Option<SharedString> = if args.help {
        Some(SharedString::from(cli::USAGE))
    } else if let Some(e) = parse_error {
        Some(SharedString::from(format!("启动参数无效：{e}")))
    } else {
        args.view
            .map(|v| SharedString::from(format!("已按启动参数进入「{}」视图", v.formal_name())))
    };

    application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            init(cx);
            apply_apple_theme(args.dark, MacAccentColor::Blue, cx);
            let bounds = Bounds::centered(None, size(px(1600.0), px(1000.0)), cx);
            let mut titlebar = TitleBar::title_bar_options();
            titlebar.title = Some("Todo不烦".into());
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1200.0), px(720.0))),
                window_background: WindowBackgroundAppearance::Opaque,
                titlebar: Some(titlebar),
                app_id: Some("todo-bufan".into()),
                focus: true,
                show: true,
                ..TitleBar::window_options()
            };
            open_window(options, cx, |window, cx| {
                let view = cx.new(|cx| TodoApp::new(window, cx, &args));
                let preview = view.read(cx).gantt_preview.clone();
                let overlay = cx.new(|_| drag_overlay::GanttDragOverlay::new(view.clone(), preview));
                view.update(cx, |this, _| this.gantt_overlay = Some(overlay.downgrade()));
                let pipeline_preview = view.read(cx).pipeline_preview.clone();
                let pipeline_cols = view.read(cx).pipeline_col_bounds.clone();
                let pipeline_overlay = cx.new(|_| {
                    pipeline_drag::PipelineDragOverlay::new(view.clone(), pipeline_preview, pipeline_cols)
                });
                view.update(cx, |this, _| this.pipeline_overlay = Some(pipeline_overlay.downgrade()));
                // 主题刚应用完就把滚动条模式盖上去，否则月档的横向滚动条
                // 在默认的 Scrolling 模式下不滚就看不见（见 apply_scrollbar_mode）
                view.update(cx, |this, cx| this.apply_scrollbar_mode(cx));
                if let Some(hint) = startup_hint {
                    view.update(cx, |this, cx| {
                        // 不覆盖已有的提示。`TodoApp::new` 可能已经写了托盘失败原因，
                        // 那比「按启动参数进入了哪个视图」重要得多——上一版这里无条件
                        // 赋值，直接把诊断信息冲掉了，害我误判成托盘起来了。
                        if this.hint.is_none() {
                            this.hint = Some(hint);
                            cx.notify();
                        }
                    });
                }
                let ticker = view.clone();
                // 每 30 秒刷新一次时间缓存与到期提醒。
                window
                    .spawn(cx, async move |cx: &mut AsyncWindowContext| {
                        loop {
                            cx.background_executor()
                                .timer(StdDuration::from_secs(30))
                                .await;
                            let _ = ticker.update_in(cx, |this, _win, cx| {
                                this.touch_now();
                                // 敏感值展开超时收回。30 秒的节拍正好等于自动遮罩的阈值。
                                this.expire_reveals(cx);
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                cx.new(|_| AppRoot { app: view, overlay, pipeline_overlay })
            })
            .expect("无法创建窗口");
            cx.activate(true);
        });
}
