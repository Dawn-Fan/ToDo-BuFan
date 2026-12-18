//! 甘特图布局计算（纯逻辑，可单测）。
//!
//! 时间轴用「每天多少像素」这一个量统一三档缩放，日期到像素的换算在
//! 日 / 周 / 月三档完全一致，不再按 7 天、30 天做近似——那会让 2 月和
//! 大小月的条形与表头刻度错位。
//!
//! 窗口由锚点日推导并对齐到刻度边界（日＝当天、周＝周一、月＝当月 1 日），
//! 配合 [`Zoom::nav_step`] 实现翻页；表头分上下两层，上层是年 / 月分组。

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Timelike, Weekday};

use crate::model::Todo;

/// 缩放档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    /// 按天：每天一格
    Day,
    /// 按周：每周一格
    Week,
    /// 按月：每月一格，格宽＝该月实际天数
    Month,
}

impl Zoom {
    pub fn from_u8(v: u8) -> Zoom {
        match v {
            0 => Zoom::Day,
            2 => Zoom::Month,
            _ => Zoom::Week,
        }
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Zoom::Day => 0,
            Zoom::Week => 1,
            Zoom::Month => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Zoom::Day => "日",
            Zoom::Week => "周",
            Zoom::Month => "月",
        }
    }

    /// 每天占多少像素。三档共用同一个 `date_to_x` 公式的关键。
    pub fn px_per_day(self) -> f32 {
        match self {
            Zoom::Day => 44.0,
            Zoom::Week => 14.0,
            Zoom::Month => 4.2,
        }
    }

    /// 窗口跨度（天数）。月档按锚点所在月向后取满 12 个自然月，
    /// 实际天数由 [`window_end`] 算出。
    pub fn span_days(self) -> i64 {
        match self {
            Zoom::Day => 21,
            Zoom::Week => 84,
            Zoom::Month => 365,
        }
    }

    /// 翻页步长：半个窗口，保证相邻两页有重叠，翻看时不丢上下文。
    pub fn nav_step(self) -> i64 {
        match self {
            Zoom::Day => 10,
            Zoom::Week => 42,
            Zoom::Month => 182,
        }
    }
}

/// 把日期对齐到该档位的窗口起点。
pub fn align_start(anchor: NaiveDate, zoom: Zoom) -> NaiveDate {
    match zoom {
        Zoom::Day => anchor,
        Zoom::Week => {
            let mut d = anchor;
            while d.weekday() != Weekday::Mon {
                d -= Duration::days(1);
            }
            d
        }
        Zoom::Month => NaiveDate::from_ymd_opt(anchor.year(), anchor.month(), 1).unwrap_or(anchor),
    }
}

/// 窗口结束日（含）。月档取满 12 个自然月，因此天数随起止月份变化。
pub fn window_end(start: NaiveDate, zoom: Zoom) -> NaiveDate {
    match zoom {
        Zoom::Day => start + Duration::days(Zoom::Day.span_days() - 1),
        Zoom::Week => start + Duration::days(Zoom::Week.span_days() - 1),
        // 起点必为当月 1 日；向后 12 个月的 1 日减一天＝第 12 个月的月末
        Zoom::Month => add_months(start, 12) - Duration::days(1),
    }
}

/// 在日期上加 n 个自然月，日份超出时截到该月末。
pub fn add_months(date: NaiveDate, n: u32) -> NaiveDate {
    let total = (date.year() as u64) * 12 + (date.month0() as u64) + n as u64;
    let year = (total / 12) as i32;
    let month = (total % 12) as u32 + 1;
    let day = date.day().min(days_in_month(year, month) as u32);
    NaiveDate::from_ymd_opt(year, month, day).unwrap_or(date)
}

/// 某年某月有多少天（含闰年 2 月）。
pub fn days_in_month(year: i32, month: u32) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// 时间轴上的一个下层刻度（表头单元格）。
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// 该刻度起始日
    pub date: NaiveDate,
    /// 主文本：日＝「17」，周＝「12/14」，月＝「1月」
    pub label: String,
    /// 次要文本：日＝「周四」，其余为空
    pub sub: String,
    /// 是否周末（仅日档为真）
    pub is_weekend: bool,
    /// 左边距（像素）
    pub x: f32,
    /// 宽度（像素）：日＝1 天，周＝7 天，月＝该月实际天数
    pub width: f32,
}

/// 表头上层的分组单元格（年或月）。
#[derive(Debug, Clone, PartialEq)]
pub struct HeadCell {
    pub label: String,
    pub x: f32,
    pub width: f32,
}

/// 一条任务在时间轴上的条形。
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub todo_id: u64,
    /// 条形左边距（像素）
    pub x: f32,
    /// 条形宽度（像素）
    pub width: f32,
    /// 进度百分比
    pub progress: u8,
    /// 是否逾期
    pub overdue: bool,
    /// 是否已完成
    pub completed: bool,
    /// 优先级
    pub priority: crate::model::Priority,
    /// 任务标题
    pub title: String,
}

/// 时间窗口、两层表头与今天红线。
#[derive(Debug, Clone)]
pub struct Timeline {
    pub start: NaiveDate,
    /// 窗口结束日（含）
    pub end: NaiveDate,
    pub zoom: Zoom,
    /// 窗口总天数（含首尾）
    pub days: i64,
    /// 上层分组
    pub top: Vec<HeadCell>,
    /// 下层刻度
    pub bottom: Vec<Tick>,
    /// 今天红线左边距；今天不在窗口内时为 None
    pub today_x: Option<f32>,
}

impl Timeline {
    /// 以 `anchor` 所在日期构建窗口（自动对齐刻度边界）。
    pub fn new(anchor: NaiveDate, zoom: Zoom) -> Timeline {
        let start = align_start(anchor, zoom);
        let end = window_end(start, zoom);
        let days = (end - start).num_days() + 1;
        let bottom = build_ticks(start, end, zoom);
        let top = build_head_groups(&bottom, zoom);
        let today = Local::now().date_naive();
        let today_x = if today >= start && today <= end {
            Some(date_to_x(today, start, zoom))
        } else {
            None
        };

        Timeline {
            start,
            end,
            zoom,
            days,
            top,
            bottom,
            today_x,
        }
    }

    /// 时间轴总宽度（像素）。
    pub fn total_width(&self) -> f32 {
        self.days as f32 * self.zoom.px_per_day()
    }

    /// 把日期换算成像素位置。
    pub fn x_of(&self, date: NaiveDate) -> f32 {
        date_to_x(date, self.start, self.zoom)
    }
}

/// 时间戳（秒）→ 本地日期；无法换算时返回 None。
pub fn date_of_ts_opt(ts: i64) -> Option<NaiveDate> {
    DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local).date_naive())
}

/// 时间戳（秒）→ 本地日期。
pub fn date_of_ts(ts: i64) -> NaiveDate {
    DateTime::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&Local).date_naive())
        .unwrap_or_else(|| Local::now().date_naive())
}

/// 时间戳（秒）→ 本地日期。
pub fn today_from_ts(now: i64) -> NaiveDate {
    date_of_ts(now)
}

/// 把日期换算成相对窗口起点的像素位置。三档同一公式。
pub fn date_to_x(date: NaiveDate, start: NaiveDate, zoom: Zoom) -> f32 {
    (date - start).num_days() as f32 * zoom.px_per_day()
}

/// 像素位置反推日期，四舍五入吸附到整天。
///
/// 阶段 3（拖拽改期）才会用到，先随时间轴一起实现并覆盖单测。
#[allow(dead_code)]
pub fn x_to_date(x: f32, start: NaiveDate, zoom: Zoom) -> NaiveDate {
    start + Duration::days(px_to_day_delta(x, zoom))
}

/// 像素位移换算成整天位移。
#[allow(dead_code)]
pub fn px_to_day_delta(delta_px: f32, zoom: Zoom) -> i64 {
    (delta_px / zoom.px_per_day()).round() as i64
}

/// 生成下层刻度。
pub fn build_ticks(start: NaiveDate, end: NaiveDate, zoom: Zoom) -> Vec<Tick> {
    let pxd = zoom.px_per_day();
    let mut ticks = Vec::new();
    match zoom {
        Zoom::Day => {
            let mut d = start;
            while d <= end {
                let wd = d.weekday();
                ticks.push(Tick {
                    x: date_to_x(d, start, zoom),
                    width: pxd,
                    date: d,
                    label: format!("{}", d.day()),
                    sub: weekday_label(wd).to_string(),
                    is_weekend: wd == Weekday::Sat || wd == Weekday::Sun,
                });
                d += Duration::days(1);
            }
        }
        Zoom::Week => {
            let mut d = align_start(start, Zoom::Week);
            while d <= end {
                ticks.push(Tick {
                    x: date_to_x(d, start, zoom),
                    width: 7.0 * pxd,
                    date: d,
                    label: format!("{}/{}", d.month(), d.day()),
                    sub: String::new(),
                    is_weekend: false,
                });
                d += Duration::days(7);
            }
        }
        Zoom::Month => {
            let mut cur =
                NaiveDate::from_ymd_opt(start.year(), start.month(), 1).unwrap_or(start);
            while cur <= end {
                let len = days_in_month(cur.year(), cur.month());
                ticks.push(Tick {
                    x: date_to_x(cur, start, zoom),
                    width: len as f32 * pxd,
                    date: cur,
                    label: format!("{}月", cur.month()),
                    sub: String::new(),
                    is_weekend: false,
                });
                cur = add_months(cur, 1);
            }
        }
    }
    ticks
}

/// 由下层刻度聚合成上层分组。
///
/// 日 / 周档按「月」分组，月档按「年」分组。分组宽度取该组覆盖的实际
/// 像素跨度，因此窗口两端被截断时宽度依然正确。
pub fn build_head_groups(bottom: &[Tick], zoom: Zoom) -> Vec<HeadCell> {
    let mut groups: Vec<HeadCell> = Vec::new();
    for t in bottom {
        let label = match zoom {
            Zoom::Day | Zoom::Week => format!("{}年{}月", t.date.year(), t.date.month()),
            Zoom::Month => format!("{}年", t.date.year()),
        };
        let right = t.x + t.width;
        match groups.last_mut() {
            Some(g) if g.label == label => g.width = right - g.x,
            _ => groups.push(HeadCell {
                label,
                x: t.x,
                width: t.width,
            }),
        }
    }
    groups
}

fn weekday_label(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "周一",
        Weekday::Tue => "周二",
        Weekday::Wed => "周三",
        Weekday::Thu => "周四",
        Weekday::Fri => "周五",
        Weekday::Sat => "周六",
        Weekday::Sun => "周日",
    }
}

/// 把任务换算成条形。只保留与时间窗口有交集的任务。
pub fn build_bars(todos: &[&Todo], timeline: &Timeline) -> Vec<Bar> {
    let pxd = timeline.zoom.px_per_day();
    let mut bars = Vec::new();
    for t in todos {
        let Some(due_ts) = t.due_at else { continue };
        let Some(due) =
            DateTime::from_timestamp(due_ts, 0).map(|d| d.with_timezone(&Local).date_naive())
        else {
            continue;
        };
        let start_date = t
            .start_at
            .and_then(|s| {
                DateTime::from_timestamp(s, 0).map(|d| d.with_timezone(&Local).date_naive())
            })
            .unwrap_or(due);

        // 与窗口无交集则跳过
        if due < timeline.start || start_date > timeline.end {
            continue;
        }

        let clamped_start = start_date.max(timeline.start);
        let clamped_end = due.min(timeline.end);
        let x0 = timeline.x_of(clamped_start);
        // 条形覆盖 [开始日, 截止日] 整天，右端要补上一天的宽度
        let span = (clamped_end - clamped_start).num_days() as f32 + 1.0;
        let width = (span * pxd).max(pxd.min(8.0) + 4.0);

        bars.push(Bar {
            todo_id: t.id,
            x: x0,
            width,
            progress: t.progress(),
            overdue: t.is_overdue(),
            completed: t.completed,
            priority: t.priority,
            title: t.title.clone(),
        });
    }
    bars
}

/// 全部优先级都选中的位图值。
pub const ALL_PRIORITIES: u8 = 0b1111;

/// 优先级在位图里的位置。
pub fn priority_bit(p: crate::model::Priority) -> u8 {
    use crate::model::Priority;
    match p {
        Priority::High => 0b0001,
        Priority::Medium => 0b0010,
        Priority::Low => 0b0100,
        Priority::None => 0b1000,
    }
}

/// 以 `now` 为参考判断是否逾期。
///
/// `Todo::is_overdue()` 读的是真实时钟，无法注入，筛选逻辑要能单测就得自己算。
pub fn is_overdue_at(todo: &Todo, now: i64) -> bool {
    !todo.completed && todo.due_at.is_some_and(|ts| ts < now)
}

/// 甘特图自带的筛选条件。
///
/// 甘特图是跨清单的时间视图，不跟随左侧导航，否则依赖连线会断链、切换导航时
/// 整张图还会跳变（见 `docs/REQUIREMENTS.md` GANTT-16 起的筛选需求）。
///
/// 这些状态只在内存里，**不写进数据文件**，重启回到默认值。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GanttFilter {
    /// 隐藏已完成任务（默认开，否则历史任务会长期占行）
    pub hide_completed: bool,
    /// 只保留逾期未完成
    pub only_overdue: bool,
    /// 勾选的优先级位图
    pub priorities: u8,
    /// 为空表示不限清单
    pub list_ids: Vec<u64>,
    /// 为空表示不限标签
    pub tags: Vec<String>,
}

impl Default for GanttFilter {
    fn default() -> Self {
        Self {
            hide_completed: true,
            only_overdue: false,
            priorities: ALL_PRIORITIES,
            list_ids: Vec::new(),
            tags: Vec::new(),
        }
    }
}

impl GanttFilter {
    pub fn accepts_priority(&self, p: crate::model::Priority) -> bool {
        self.priorities & priority_bit(p) != 0
    }

    pub fn accepts_list(&self, id: u64) -> bool {
        self.list_ids.is_empty() || self.list_ids.contains(&id)
    }

    /// 标签为空集合时表示不限；否则任务需命中其中任意一个。
    pub fn accepts_tag(&self, tags_on_task: &[String]) -> bool {
        self.tags.is_empty() || self.tags.iter().any(|t| tags_on_task.contains(t))
    }

    /// 筛选行是否处于出厂状态（决定「重置」要不要出现）。
    ///
    /// **不含 `list_ids`**：清单由侧边栏驱动（阶段 D），「重置」清不掉它，
    /// 把它算进来就会出现「按钮亮着、点了没变化」。
    pub fn is_default(&self) -> bool {
        self.hide_completed
            && !self.only_overdue
            && self.priorities == ALL_PRIORITIES
            && self.tags.is_empty()
    }

    /// 切换某个优先级的选中状态。全部取消时回落到「全选」，避免出现空视图。
    pub fn toggle_priority(&mut self, p: crate::model::Priority) {
        let bit = priority_bit(p);
        if self.priorities & bit != 0 {
            self.priorities &= !bit;
            if self.priorities == 0 {
                self.priorities = ALL_PRIORITIES;
            }
        } else {
            self.priorities |= bit;
        }
    }

    pub fn toggle_tag(&mut self, tag: &str) {
        if let Some(pos) = self.tags.iter().position(|x| x == tag) {
            self.tags.remove(pos);
        } else {
            self.tags.push(tag.to_string());
        }
    }

    /// 工具栏摘要，例如「3 个清单 · 隐藏已完成」。
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.list_ids.is_empty() {
            parts.push(format!("{} 个清单", self.list_ids.len()));
        }
        if !self.tags.is_empty() {
            parts.push(format!("{} 个标签", self.tags.len()));
        }
        if self.priorities != ALL_PRIORITIES {
            parts.push(format!(
                "{} 档优先级",
                (0..4).filter(|i| self.priorities & (1 << i) != 0).count()
            ));
        }
        if self.hide_completed {
            parts.push("隐藏已完成".to_string());
        }
        if self.only_overdue {
            parts.push("只看逾期".to_string());
        }
        if parts.is_empty() {
            "全部任务".to_string()
        } else {
            parts.join(" · ")
        }
    }
}

/// 按筛选条件保留任务。
pub fn filter_todos<'a>(todos: &[&'a Todo], f: &GanttFilter, now: i64) -> Vec<&'a Todo> {
    todos
        .iter()
        .copied()
        .filter(|t| !(f.hide_completed && t.completed))
        .filter(|t| !f.only_overdue || is_overdue_at(t, now))
        .filter(|t| f.accepts_priority(t.priority))
        .filter(|t| f.accepts_list(t.list_id))
        .filter(|t| f.accepts_tag(&t.tags))
        .collect()
}

/// `anchor` 所在月份里有多少个带截止日期的任务。
///
/// 日历视图（阶段 F）要给每个格子计数，占位页也先用它报个数。
/// 只看月份，不看是否完成——月历的职责是「摆出来」，不是「筛掉」。
pub fn dated_in_month(todos: &[Todo], anchor: NaiveDate) -> usize {
    let (y, m) = (anchor.year(), anchor.month());
    todos
        .iter()
        .filter_map(|t| t.due_at.map(date_of_ts))
        .filter(|d| d.year() == y && d.month() == m)
        .count()
}

/// `anchor` 所在月份的日历网格：6 周 × 7 天，从该月 1 日所在周的周一起。
///
/// 固定 42 格而不是按实际周数变化，月历高度才不会被翻页撑得跳来跳去。
pub fn month_grid(anchor: NaiveDate) -> [NaiveDate; 42] {
    let first = NaiveDate::from_ymd_opt(anchor.year(), anchor.month(), 1).unwrap_or(anchor);
    let start = align_start(first, Zoom::Week);
    let mut out = [start; 42];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = start + Duration::days(i as i64);
    }
    out
}

/// 把时间戳换到新日期上，保留原来的时分秒。
///
/// 月历只负责改「哪一天」——用户点了 25 号，不该顺手把他精心选的 09:30 抹成 00:00。
/// 原来没有截止时间时用 `fallback_hour` 整点兜底。
pub fn keep_time_on(new_day: NaiveDate, old_ts: Option<i64>, fallback_hour: u32) -> Option<i64> {
    let (h, m, s) = match old_ts {
        Some(ts) => {
            let dt = DateTime::from_timestamp(ts, 0)?.with_timezone(&Local);
            (dt.hour(), dt.minute(), dt.second())
        }
        None => (fallback_hour, 0, 0),
    };
    let naive = new_day.and_hms_opt(h, m, s)?;
    // 夏令时切换时刻可能出现 0 个或 2 个本地时刻，取最早可行解，别直接放弃
    let local = Local.from_local_datetime(&naive).earliest()?;
    Some(local.timestamp())
}

/// 截止时间变了之后，开始时间该跟着怎么走。
///
/// 已经有「起止一对」时按同样的天数平移，保住工期——用户改截止日通常是想把整件事
/// 挪走，而不是把跨度拉长到几个月。只设了开始时间时，若它已经晚于新截止，
/// 退到截止前一小时，避免留下非法区间。
pub fn shift_start_for_new_due(start: Option<i64>, old_due: Option<i64>, new_due: i64) -> Option<i64> {
    match (start, old_due) {
        (Some(s), Some(od)) => {
            let delta = date_of_ts(new_due).signed_duration_since(date_of_ts(od));
            keep_time_on(date_of_ts(s) + delta, Some(s), 9).or(Some(s))
        }
        (Some(s), None) => Some(if s > new_due { new_due - 3600 } else { s }),
        (None, _) => None,
    }
}

/// 甘特图空态的原因。三种情况下一步动作不同，不能混成一句「没有任务」。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmptyReason {
    /// 压根没有带截止时间的任务
    NoDatedTasks,
    /// 有排期，但都落在当前时间窗口之外
    OutsideWindow,
    /// 有排期也在窗口内，但被筛选条件挡住了
    FilteredOut,
}

impl EmptyReason {
    pub fn message(self) -> &'static str {
        match self {
            EmptyReason::NoDatedTasks => {
                "还没有带日期的任务，给任务加上截止时间即可生成甘特图"
            }
            EmptyReason::OutsideWindow => {
                "当前时间窗口内没有任务，点「今天」或翻页看看别的时段"
            }
            EmptyReason::FilteredOut => "当前筛选条件下没有任务，试试放宽筛选或点「重置」",
        }
    }
}

/// 判定空态原因。
///
/// - `dated_in_window`：筛选后、且截止时间落在当前窗口内的任务数
/// - `dated_total`：筛选后带截止时间的任务数
/// - `any_dated_at_all`：未筛选前带截止时间的任务数
pub fn empty_reason(
    dated_in_window: usize,
    dated_total: usize,
    any_dated_at_all: usize,
) -> EmptyReason {
    if dated_in_window > 0 {
        // 不该出现空态，按最接近的情况返回，交由调用方决定是否显示
        EmptyReason::FilteredOut
    } else if any_dated_at_all == 0 {
        EmptyReason::NoDatedTasks
    } else if dated_total == 0 {
        EmptyReason::FilteredOut
    } else {
        EmptyReason::OutsideWindow
    }
}

/// 拖拽方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragMode {
    /// 按住条形中部整体平移，工期不变
    Move,
    /// 拖左边缘，只改开始时间
    ResizeStart,
    /// 拖右边缘，只改截止时间
    ResizeEnd,
}

/// 整天偏移，保留原有的时:分。
fn shift_days(ts: i64, days: i64) -> Option<i64> {
    let dt = DateTime::from_timestamp(ts, 0)?.with_timezone(&Local);
    Some((dt + Duration::days(days)).timestamp())
}

/// 计算拖拽后的新时间。返回 `None` 表示应当忽略这次拖动。
///
/// 规则（已确认的产品决策）：
/// - 已完成任务不允许改期，避免误改历史记录；
/// - 吸附到整天，保留任务原有的时:分（不会把「今天10点」拖成 00:00）；
/// - 最小工期 1 天：拉伸时截止不得早于开始；
/// - 没有开始时间的任务：平移只改截止；只有拖左边缘才会创建开始时间
///   （默认取截止前一天再偏移）。
///
/// 返回 `(新的 start_at, 新的 due_at)`。
pub fn apply_drag(todo: &Todo, mode: DragMode, delta_days: i64) -> Option<(Option<i64>, i64)> {
    if todo.completed || delta_days == 0 {
        return None;
    }
    let due = todo.due_at?;

    match mode {
        DragMode::Move => {
            let new_due = shift_days(due, delta_days)?;
            let new_start = todo.start_at.and_then(|s| shift_days(s, delta_days));
            Some((new_start, new_due))
        }
        DragMode::ResizeEnd => {
            let mut new_due = shift_days(due, delta_days)?;
            if let Some(s) = todo.start_at {
                // 截止不得早于开始，同一天算最小工期
                if date_of_ts(new_due) < date_of_ts(s) {
                    new_due = shift_days(s, 0)?;
                }
            }
            Some((todo.start_at, new_due))
        }
        DragMode::ResizeStart => {
            // 无开始时间时，先按「截止前一天」造一个，再应用偏移
            let base = match todo.start_at {
                Some(s) => s,
                None => shift_days(due, -1)?,
            };
            let mut new_start = shift_days(base, delta_days)?;
            if date_of_ts(new_start) > date_of_ts(due) {
                new_start = shift_days(due, 0)?;
            }
            Some((Some(new_start), due))
        }
    }
}

/// 边缘热区宽度上下限（像素）。
const EDGE_MAX: f32 = 12.0;
const EDGE_MIN: f32 = 5.0;
/// 条形至少要这么宽才区分左右拉伸热区，否则整根都算平移。
const RESIZABLE_MIN: f32 = 28.0;

/// 条形上某个水平位置对应的拖拽方式；不在条形范围内返回 None。
///
/// 热区宽度按条形宽度自适应。固定 8px 的话，一天宽的条形（约 14px）左右两个
/// 热区会重叠、中间挤不出「平移」区，几乎点不中；太窄的条形则干脆只响应平移。
pub fn drag_mode_at(x: f32, bx: f32, bw: f32) -> Option<DragMode> {
    if x < bx || x > bx + bw {
        return None;
    }
    if bw < RESIZABLE_MIN {
        return Some(DragMode::Move);
    }
    let edge = (bw * 0.22).clamp(EDGE_MIN, EDGE_MAX);
    if x <= bx + edge {
        Some(DragMode::ResizeStart)
    } else if x >= bx + bw - edge {
        Some(DragMode::ResizeEnd)
    } else {
        Some(DragMode::Move)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{INBOX_LIST_ID, Priority};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn ts(text: &str) -> i64 {
        crate::model::parse_due(text).expect("测试用时间应可解析")
    }

    fn make_todo(id: u64, start: Option<i64>, due: Option<i64>) -> Todo {
        let mut t = Todo::new(id, format!("任务{id}"), INBOX_LIST_ID, due, Priority::None);
        t.start_at = start;
        t
    }

    #[test]
    fn zoom_roundtrip() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            assert_eq!(Zoom::from_u8(z.to_u8()), z);
        }
    }

    #[test]
    fn zoom_from_u8_falls_back_to_week() {
        assert_eq!(Zoom::from_u8(0), Zoom::Day);
        assert_eq!(Zoom::from_u8(1), Zoom::Week);
        assert_eq!(Zoom::from_u8(2), Zoom::Month);
        assert_eq!(Zoom::from_u8(99), Zoom::Week, "未知档位应回落到周视图");
    }

    #[test]
    fn date_to_x_uses_same_formula_for_all_zooms() {
        // 同一日期差在三档下都应等于「天数 × 每天像素」，不存在 /7 /30 近似
        let start = d(2026, 12, 1);
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let x = date_to_x(d(2026, 12, 11), start, z);
            assert!(
                (x - 10.0 * z.px_per_day()).abs() < 1e-4,
                "{z:?} 档换算应为天数×每天像素"
            );
        }
        assert_eq!(date_to_x(start, start, Zoom::Day), 0.0);
    }

    #[test]
    fn date_to_x_is_monotonic() {
        let start = d(2026, 12, 1);
        let a = date_to_x(d(2026, 12, 5), start, Zoom::Day);
        let b = date_to_x(d(2026, 12, 10), start, Zoom::Day);
        assert!(b > a, "日期越靠后像素位置越大");
    }

    #[test]
    fn x_to_date_round_trips_to_day() {
        let start = d(2026, 12, 1);
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            for offset in 0..40 {
                let date = start + Duration::days(offset);
                let x = date_to_x(date, start, z);
                assert_eq!(x_to_date(x, start, z), date, "{z:?} 档往返应一致");
            }
        }
    }

    #[test]
    fn px_to_day_delta_rounds_to_whole_days() {
        // 日档 44px/天：不到半格算 0 天，超过算 1 天
        assert_eq!(px_to_day_delta(20.0, Zoom::Day), 0);
        assert_eq!(px_to_day_delta(24.0, Zoom::Day), 1);
        assert_eq!(px_to_day_delta(-44.0, Zoom::Day), -1);
        assert_eq!(px_to_day_delta(-46.0, Zoom::Day), -1);
        // 月档 4.2px/天：40px 约 9.5 天
        assert_eq!(px_to_day_delta(40.0, Zoom::Month), 10);
    }

    #[test]
    fn days_in_month_handles_leap_years() {
        assert_eq!(days_in_month(2026, 2), 28, "平年 2 月 28 天");
        assert_eq!(days_in_month(2024, 2), 29, "闰年 2 月 29 天");
        assert_eq!(
            days_in_month(1900, 2),
            28,
            "能被 100 整除但不是 400 倍数的年份不算闰"
        );
        assert_eq!(days_in_month(2000, 2), 29, "能被 400 整除算闰");
        assert_eq!(days_in_month(2026, 1), 31);
        assert_eq!(days_in_month(2026, 4), 30);
    }

    #[test]
    fn add_months_keeps_valid_day_and_crosses_year() {
        assert_eq!(add_months(d(2026, 12, 1), 1), d(2027, 1, 1), "跨年应进位");
        assert_eq!(
            add_months(d(2026, 1, 31), 1),
            d(2026, 2, 28),
            "日份超出应截到月末"
        );
        assert_eq!(add_months(d(2026, 12, 15), 12), d(2027, 12, 15));
    }

    #[test]
    fn align_start_snaps_to_cell_boundary() {
        assert_eq!(align_start(d(2026, 12, 17), Zoom::Day), d(2026, 12, 17));
        // 2026-12-17 是周四，周档应对齐到 12-14 周一
        assert_eq!(align_start(d(2026, 12, 17), Zoom::Week), d(2026, 12, 14));
        assert_eq!(align_start(d(2026, 12, 17), Zoom::Month), d(2026, 12, 1));
    }

    #[test]
    fn month_window_spans_exact_twelve_months() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Month);
        assert_eq!(tl.start, d(2026, 12, 1));
        assert_eq!(tl.end, d(2027, 11, 30), "12 个自然月应到次年末月");
        assert_eq!(tl.days, 365);
        assert_eq!(tl.bottom.len(), 12, "月档应有 12 个月刻度");
    }

    #[test]
    fn month_tick_width_uses_real_month_length() {
        let tl = Timeline::new(d(2026, 1, 15), Zoom::Month);
        let pxd = Zoom::Month.px_per_day();
        let feb = tl.bottom.iter().find(|t| t.date == d(2026, 2, 1)).unwrap();
        let mar = tl.bottom.iter().find(|t| t.date == d(2026, 3, 1)).unwrap();
        assert!(
            (feb.width - 28.0 * pxd).abs() < 1e-3,
            "2 月刻度应按 28 天算，而不是 30 天近似"
        );
        assert!(
            (mar.width - 31.0 * pxd).abs() < 1e-3,
            "3 月刻度应按 31 天算"
        );
        // 刻度首尾相接，因此 3 月起点相对 2 月起点的偏移就是 2 月的真实天数
        let gap = mar.x - feb.x;
        assert!(
            (gap - 28.0 * pxd).abs() < 1e-2,
            "3 月起点应按 2 月实际 28 天偏移"
        );
        assert!(
            (gap - 30.0 * pxd).abs() > 1.0,
            "不应再按旧的 30 天近似，否则大小月会累积错位"
        );
    }

    #[test]
    fn day_ticks_cover_window_and_mark_weekends() {
        let tl = Timeline::new(d(2026, 12, 1), Zoom::Day);
        assert_eq!(tl.bottom.len(), 21);
        assert_eq!(tl.bottom[0].date, d(2026, 12, 1));
        assert_eq!(tl.bottom[20].date, d(2026, 12, 21));
        let weekend = tl.bottom.iter().filter(|t| t.is_weekend).count();
        assert!(weekend >= 6, "三周窗口至少 6 个周末日");
        assert_eq!(tl.bottom[0].sub, "周二");
    }

    #[test]
    fn week_ticks_align_to_monday_and_are_seven_days_wide() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week);
        for t in &tl.bottom {
            assert_eq!(t.date.weekday(), Weekday::Mon, "周刻度应对齐周一");
            assert!(
                (t.width - 7.0 * Zoom::Week.px_per_day()).abs() < 1e-3,
                "周刻度宽度应为 7 天"
            );
        }
        assert!(tl.bottom[0].date <= tl.start);
    }

    #[test]
    fn ticks_tile_the_window_without_gaps() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let tl = Timeline::new(d(2026, 11, 20), z);
            let mut cursor = 0.0f32;
            for t in &tl.bottom {
                assert!(
                    (t.x - cursor).abs() < 1e-2,
                    "{z:?} 档刻度应首尾相接，期望 x={cursor} 实际 {}",
                    t.x
                );
                cursor += t.width;
            }
            assert!(
                (cursor - tl.total_width()).abs() < 1.0,
                "{z:?} 档刻度总宽应等于时间轴总宽"
            );
        }
    }

    #[test]
    fn top_groups_span_their_children() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week);
        assert!(tl.top.len() >= 2, "跨月窗口上层应有多个分组");
        let first = &tl.top[0];
        assert_eq!(first.x, 0.0, "首个分组应从 0 开始");
        let last = tl.top.last().unwrap();
        assert!(
            (first.width - last.width).abs() > 1.0,
            "跨月天数不同，分组宽度应不相等"
        );
        for g in &tl.top {
            assert!(g.width > 0.0);
        }
    }

    #[test]
    fn top_groups_cover_whole_axis_contiguously() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let tl = Timeline::new(d(2026, 12, 17), z);
            assert_eq!(tl.top[0].x, 0.0, "{z:?} 上层首组应从 0 开始");
            let mut cursor = 0.0f32;
            for g in &tl.top {
                assert!((g.x - cursor).abs() < 1e-2, "{z:?} 上层分组应连续");
                cursor += g.width;
            }
            assert!(
                (cursor - tl.total_width()).abs() < 1.0,
                "{z:?} 上层总宽应等于时间轴总宽"
            );
        }
    }

    #[test]
    fn top_groups_cross_year_boundary() {
        let tl = Timeline::new(d(2026, 11, 1), Zoom::Month);
        let labels: Vec<_> = tl.top.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(labels, vec!["2026年", "2027年"], "月档上层按年分组并跨年");
    }

    #[test]
    fn nav_step_moves_anchor_and_takes_today_out_of_window() {
        let anchor = Local::now().date_naive();
        let tl = Timeline::new(anchor, Zoom::Day);
        assert!(tl.today_x.is_some(), "默认锚点下今天应在窗口内");

        // 向后翻足够多页，今天应落到窗口外
        let later = Timeline::new(anchor + Duration::days(Zoom::Day.nav_step() * 4), Zoom::Day);
        assert!(later.today_x.is_none(), "翻得足够远时今天应离开窗口");
    }

    #[test]
    fn today_x_within_window_bounds() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::new(today_from_ts(now), Zoom::Day);
        if let Some(x) = tl.today_x {
            assert!(x >= 0.0 && x <= tl.total_width(), "红线应在轴内");
        }
    }

    #[test]
    fn timeline_width_matches_days_times_px() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let tl = Timeline::new(d(2026, 12, 17), z);
            assert!(
                (tl.total_width() - tl.days as f32 * z.px_per_day()).abs() < 1e-3,
                "{z:?} 档总宽应为天数×每天像素"
            );
        }
    }

    #[test]
    fn bars_skip_tasks_without_due() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day);
        let t = make_todo(1, None, None);
        assert!(
            build_bars(&[&t], &tl).is_empty(),
            "没有截止时间的任务不应出现"
        );
    }

    #[test]
    fn bars_skip_tasks_outside_window() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day);
        let far = make_todo(1, None, Some(ts("2028-06-01 10:00")));
        assert!(build_bars(&[&far], &tl).is_empty(), "窗口外的任务应被过滤");
    }

    #[test]
    fn single_day_bar_is_one_day_wide() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day);
        let t = make_todo(1, None, Some(ts("2026-12-18 18:00")));
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars.len(), 1);
        assert!(
            (bars[0].width - Zoom::Day.px_per_day()).abs() < 1e-3,
            "没有开始时间的单日任务，条形应正好一天宽"
        );
    }

    #[test]
    fn bar_width_counts_inclusive_days() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day);
        let t = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-19 18:00")),
        );
        let bars = build_bars(&[&t], &tl);
        assert!(
            (bars[0].width - 3.0 * Zoom::Day.px_per_day()).abs() < 1e-3,
            "17→19 共 3 天"
        );
    }

    #[test]
    fn bars_clamp_to_window_edges() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day);
        let t = make_todo(
            1,
            Some(ts("2020-01-01 09:00")),
            Some(ts("2026-12-18 18:00")),
        );
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars[0].x, 0.0, "超出窗口的部分应被裁到起点");
        assert!(bars[0].width > 0.0);
    }

    #[test]
    fn bars_carry_progress_and_flags() {
        // 锚点向前挪几天，让逾期任务的截止日期仍落在窗口内
        let tl = Timeline::new(d(2026, 12, 10), Zoom::Day);
        let mut t = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-18 18:00")),
        );
        t.subtasks.push(crate::model::Subtask::new(1, "a".into()));
        t.subtasks.push(crate::model::Subtask::new(2, "b".into()));
        t.subtasks[0].completed = true;
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].progress, 50);
        assert!(!bars[0].completed);

        let overdue = make_todo(2, None, Some(ts("2026-12-16 10:00")));
        let bars = build_bars(&[&overdue], &tl);
        assert_eq!(bars.len(), 1, "逾期任务在窗口内，应出现在甘特图上");
        assert!(bars[0].overdue, "早于今天的未完成任务应标记逾期");
    }

    #[test]
    fn bars_use_start_when_present() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day);
        let with_start = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-20 18:00")),
        );
        let no_start = make_todo(2, None, Some(ts("2026-12-20 18:00")));
        let b1 = build_bars(&[&with_start], &tl);
        let b2 = build_bars(&[&no_start], &tl);
        assert!(b1[0].width > b2[0].width, "有开始时间的任务条形应更长");
    }

    #[test]
    fn bar_positions_track_month_lengths() {
        // 跨 2 月的刻度起点必须按 28 天算——旧实现按 30 天近似时正是这里错开
        let tl = Timeline::new(d(2026, 1, 1), Zoom::Month);
        let mar = tl.bottom.iter().find(|t| t.date == d(2026, 3, 1)).unwrap();
        let expected = (31.0 + 28.0) * Zoom::Month.px_per_day();
        assert!(
            (mar.x - expected).abs() < 1e-2,
            "3 月起点应按 1 月 31 天 + 2 月 28 天计算"
        );
    }

    // ── 筛选 ──────────────────────────────────────────────

    fn todo_with(id: u64, priority: Priority, list_id: u64, tags: &[&str]) -> Todo {
        let mut t = Todo::new(id, format!("任务{id}"), list_id, None, priority);
        t.tags = tags.iter().map(|s| s.to_string()).collect();
        t
    }

    #[test]
    fn default_filter_hides_completed_and_keeps_the_rest() {
        let open = todo_with(1, Priority::None, 1, &[]);
        let mut done = todo_with(2, Priority::None, 1, &[]);
        done.completed = true;
        let out = filter_todos(&[&open, &done], &GanttFilter::default(), 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, 1, "默认应隐藏已完成");
    }

    #[test]
    fn showing_completed_restores_them() {
        let open = todo_with(1, Priority::None, 1, &[]);
        let mut done = todo_with(2, Priority::None, 1, &[]);
        done.completed = true;
        let f = GanttFilter { hide_completed: false, ..GanttFilter::default() };
        assert_eq!(filter_todos(&[&open, &done], &f, 0).len(), 2);
    }

    #[test]
    fn only_overdue_keeps_past_due_open_tasks() {
        let now = 1_000_000i64;
        let mut overdue = todo_with(1, Priority::None, 1, &[]);
        overdue.due_at = Some(now - 10);
        let mut future = todo_with(2, Priority::None, 1, &[]);
        future.due_at = Some(now + 1000);
        let mut nodate = todo_with(3, Priority::None, 1, &[]);
        nodate.due_at = None;
        // 已完成即使过期也不算逾期
        let mut done_past = todo_with(4, Priority::None, 1, &[]);
        done_past.due_at = Some(now - 10);
        done_past.completed = true;

        let f = GanttFilter { only_overdue: true, hide_completed: false, ..GanttFilter::default() };
        let out = filter_todos(&[&overdue, &future, &nodate, &done_past], &f, now);
        assert_eq!(out.len(), 1, "只留逾期未完成");
        assert_eq!(out[0].id, 1);
    }

    #[test]
    fn priority_filter_is_a_bitmap_intersection() {
        let high = todo_with(1, Priority::High, 1, &[]);
        let none = todo_with(2, Priority::None, 1, &[]);
        let f = GanttFilter { priorities: priority_bit(Priority::High), ..GanttFilter::default() };
        let out = filter_todos(&[&high, &none], &f, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].priority, Priority::High);
    }

    #[test]
    fn toggling_off_the_last_priority_falls_back_to_all() {
        let mut f = GanttFilter::default();
        for p in [Priority::High, Priority::Medium, Priority::Low, Priority::None] {
            f.toggle_priority(p);
        }
        assert_eq!(
            f.priorities, ALL_PRIORITIES,
            "全部取消后应回落全选，而不是留下空视图"
        );
    }

    #[test]
    fn toggling_one_priority_off_narrows_the_set() {
        let mut f = GanttFilter::default();
        f.toggle_priority(Priority::Low);
        assert!(!f.accepts_priority(Priority::Low));
        assert!(f.accepts_priority(Priority::High));
        f.toggle_priority(Priority::Low);
        assert!(f.accepts_priority(Priority::Low), "再点一次应恢复选中");
    }

    #[test]
    fn empty_list_selection_means_all_lists() {
        let a = todo_with(1, Priority::None, 1, &[]);
        let b = todo_with(2, Priority::None, 7, &[]);
        let f = GanttFilter::default();
        assert_eq!(filter_todos(&[&a, &b], &f, 0).len(), 2);
        // 阶段 D 起清单只能由侧边栏写入，这里直接赋值模拟那次同步
        let f = GanttFilter {
            list_ids: vec![7],
            ..GanttFilter::default()
        };
        let out = filter_todos(&[&a, &b], &f, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].list_id, 7);
        let f = GanttFilter {
            list_ids: Vec::new(),
            ..GanttFilter::default()
        };
        assert!(f.list_ids.is_empty(), "清空清单筛选 = 回到全部清单");
        assert_eq!(filter_todos(&[&a, &b], &f, 0).len(), 2);
    }

    #[test]
    fn tag_filter_matches_any_selected_tag() {
        let x = todo_with(1, Priority::None, 1, &["重要"]);
        let y = todo_with(2, Priority::None, 1, &["阅读", "汇报"]);
        let z = todo_with(3, Priority::None, 1, &[]);
        let mut f = GanttFilter::default();
        f.toggle_tag("汇报");
        f.toggle_tag("重要");
        let out = filter_todos(&[&x, &y, &z], &f, 0);
        assert_eq!(out.len(), 2, "命中任意一个标签即保留");
        assert!(out.iter().all(|t| t.id != 3), "无标签任务应被排除");
    }

    #[test]
    fn filters_combine_with_and() {
        let now = 500i64;
        let keep = todo_with(1, Priority::High, 3, &["工作"]);
        let keep_ts = {
            let mut t = keep.clone();
            t.due_at = Some(now + 10);
            t
        };
        let wrong_list = todo_with(2, Priority::High, 9, &["工作"]);
        let wrong_priority = todo_with(3, Priority::Low, 3, &["工作"]);
        let wrong_tag = todo_with(4, Priority::High, 3, &[]);

        let f = GanttFilter {
            hide_completed: true,
            only_overdue: false,
            priorities: priority_bit(Priority::High),
            list_ids: vec![3],
            tags: vec!["工作".to_string()],
        };
        let out = filter_todos(&[&keep_ts, &wrong_list, &wrong_priority, &wrong_tag], &f, now);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, 1, "多个条件之间是且的关系");
        // 没有截止时间的任务虽然能通过筛选，但不会出现在甘特图上（由 build_bars 过滤）
        assert!(build_bars(&[&keep], &Timeline::new(Local::now().date_naive(), Zoom::Day)).is_empty());
    }

    #[test]
    fn is_default_tracks_the_factory_state() {
        let f = GanttFilter::default();
        assert!(f.is_default());
        assert!(!GanttFilter { only_overdue: true, ..GanttFilter::default() }.is_default());
        assert!(!GanttFilter { hide_completed: false, ..GanttFilter::default() }.is_default());
        // 清单由侧边栏驱动、「重置」清不掉它，所以不能让它点亮重置按钮
        assert!(
            GanttFilter { list_ids: vec![3], ..GanttFilter::default() }.is_default(),
            "只选中清单时筛选行本身仍是出厂状态"
        );
    }

    #[test]
    fn summary_describes_the_active_scope() {
        assert_eq!(
            GanttFilter { hide_completed: false, ..GanttFilter::default() }.summary(),
            "全部任务"
        );
        // 默认开着「隐藏已完成」，所以摘要不是「全部任务」
        assert_eq!(GanttFilter::default().summary(), "隐藏已完成");
        let mut f = GanttFilter::default();
        f.list_ids = vec![1, 2];
        f.toggle_tag("重要");
        f.toggle_priority(Priority::Low);
        assert_eq!(f.summary(), "2 个清单 · 1 个标签 · 3 档优先级 · 隐藏已完成");
    }

    #[test]
    fn empty_reason_distinguishes_the_three_cases() {
        // 完全没有带日期的任务
        assert_eq!(empty_reason(0, 0, 0), EmptyReason::NoDatedTasks);
        // 有排期，但筛选后一条不剩
        assert_eq!(empty_reason(0, 0, 5), EmptyReason::FilteredOut);
        // 筛选后仍有排期任务，只是都落在窗口外
        assert_eq!(empty_reason(0, 3, 5), EmptyReason::OutsideWindow);
    }

    #[test]
    fn empty_messages_are_all_different_and_actionable() {
        use std::collections::HashSet;
        let msgs = [
            EmptyReason::NoDatedTasks.message(),
            EmptyReason::OutsideWindow.message(),
            EmptyReason::FilteredOut.message(),
        ];
        assert_eq!(
            msgs.iter().map(|s| s.to_string()).collect::<HashSet<_>>().len(),
            3,
            "三种空态文案必须互不相同"
        );
        // 后两种要给出下一步动作，否则用户会以为数据丢了
        assert!(msgs[1].contains("今天") || msgs[1].contains("翻页"));
        assert!(msgs[2].contains("筛选") || msgs[2].contains("重置"));
    }

    // ── 拖拽改期 ──────────────────────────────────────────

    /// 当天 0 点的时间戳，便于按天断言。
    fn midnight(day: NaiveDate) -> i64 {
        use chrono::TimeZone;
        Local
            .from_local_datetime(&day.and_hms_opt(0, 0, 0).unwrap())
            .single()
            .expect("测试用时刻应唯一")
            .timestamp()
    }

    fn hm(day: NaiveDate, hour: u32, min: u32) -> i64 {
        use chrono::TimeZone;
        Local
            .from_local_datetime(&day.and_hms_opt(hour, min, 0).unwrap())
            .single()
            .expect("测试用时刻应唯一")
            .timestamp()
    }

    fn draggable(start: Option<i64>, due: i64) -> Todo {
        let mut t = Todo::new(1, "拖我".into(), INBOX_LIST_ID, Some(due), Priority::None);
        t.start_at = start;
        t
    }

    #[test]
    fn move_shifts_both_ends_and_keeps_duration() {
        let s = d(2026, 12, 10);
        let e = d(2026, 12, 15);
        let t = draggable(Some(hm(s, 9, 30)), hm(e, 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::Move, 3).expect("应允许平移");
        assert_eq!(date_of_ts(nd), d(2026, 12, 18), "截止后移 3 天");
        assert_eq!(date_of_ts(ns.unwrap()), d(2026, 12, 13), "开始同步后移 3 天");
        assert_eq!(
            (date_of_ts(nd) - date_of_ts(ns.unwrap())).num_days(),
            (e - s).num_days(),
            "工期应保持不变"
        );
    }

    #[test]
    fn drag_preserves_time_of_day() {
        let t = draggable(Some(hm(d(2026, 12, 10), 9, 30)), hm(d(2026, 12, 15), 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::Move, 5).unwrap();
        assert_eq!(nd - midnight(date_of_ts(nd)), 18 * 3600, "截止应仍是 18:00");
        assert_eq!(
            ns.unwrap() - midnight(date_of_ts(ns.unwrap())),
            9 * 3600 + 30 * 60,
            "开始应仍是 09:30，不被抹成 00:00"
        );
    }

    #[test]
    fn move_without_start_only_changes_due() {
        let t = draggable(None, hm(d(2026, 12, 15), 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::Move, 2).unwrap();
        assert!(ns.is_none(), "没有开始时间的任务平移不应凭空造出一个开始时间");
        assert_eq!(date_of_ts(nd), d(2026, 12, 17));
    }

    #[test]
    fn resize_start_without_start_creates_it_one_day_before_due() {
        let t = draggable(None, hm(d(2026, 12, 15), 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::ResizeStart, -2).unwrap();
        // 基线是截止前一天（12-14），再往前拖 2 天 → 12-12
        assert_eq!(date_of_ts(ns.unwrap()), d(2026, 12, 12));
        assert_eq!(nd, t.due_at.unwrap(), "拖左边缘不应改动截止时间");
    }

    #[test]
    fn resize_end_moves_only_due() {
        let t = draggable(Some(hm(d(2026, 12, 10), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::ResizeEnd, 4).unwrap();
        assert_eq!(ns, t.start_at, "拖右边缘不应改动开始时间");
        assert_eq!(date_of_ts(nd), d(2026, 12, 19));
    }

    #[test]
    fn resize_end_cannot_push_due_before_start() {
        let t = draggable(Some(hm(d(2026, 12, 10), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        let (_ns, nd) = apply_drag(&t, DragMode::ResizeEnd, -20).unwrap();
        assert_eq!(
            date_of_ts(nd),
            d(2026, 12, 10),
            "截止最多收到与开始同一天，不能倒挂"
        );
    }

    #[test]
    fn resize_start_cannot_pass_due() {
        let t = draggable(Some(hm(d(2026, 12, 10), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        let (ns, _nd) = apply_drag(&t, DragMode::ResizeStart, 30).unwrap();
        assert_eq!(
            date_of_ts(ns.unwrap()),
            d(2026, 12, 15),
            "开始最多推到与截止同一天"
        );
    }

    #[test]
    fn completed_tasks_refuse_drag() {
        let mut t = draggable(Some(hm(d(2026, 12, 10), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        t.completed = true;
        for m in [DragMode::Move, DragMode::ResizeStart, DragMode::ResizeEnd] {
            assert!(apply_drag(&t, m, 3).is_none(), "已完成任务不应允许改期");
        }
    }

    #[test]
    fn zero_delta_and_missing_due_are_ignored() {
        let t = draggable(None, hm(d(2026, 12, 15), 18, 0));
        assert!(apply_drag(&t, DragMode::Move, 0).is_none(), "没移动就不该写盘");
        let nodue = Todo::new(2, "无截止".into(), INBOX_LIST_ID, None, Priority::None);
        assert!(apply_drag(&nodue, DragMode::Move, 3).is_none());
    }

    #[test]
    fn drag_across_month_boundary_uses_calendar_days() {
        // 12-30 往后拖 3 天要跨到次年 1 月，且时分不变
        let t = draggable(None, hm(d(2026, 12, 30), 23, 30));
        let (_ns, nd) = apply_drag(&t, DragMode::Move, 3).unwrap();
        assert_eq!(date_of_ts(nd), d(2027, 1, 2));
        assert_eq!(nd - midnight(date_of_ts(nd)), 23 * 3600 + 30 * 60);
    }

    #[test]
    fn hit_outside_the_bar_is_ignored() {
        assert_eq!(drag_mode_at(100.0, 120.0, 100.0), None, "条形左侧之外");
        assert_eq!(drag_mode_at(250.0, 120.0, 100.0), None, "条形右侧之外");
        assert_eq!(drag_mode_at(120.0, 120.0, 100.0), Some(DragMode::ResizeStart));
        assert_eq!(drag_mode_at(220.0, 120.0, 100.0), Some(DragMode::ResizeEnd));
    }

    #[test]
    fn wide_bar_has_three_zones() {
        // 100px 宽：热区 = 0.22*100 = 22，被上限压到 12
        assert_eq!(drag_mode_at(5.0, 0.0, 100.0), Some(DragMode::ResizeStart));
        assert_eq!(drag_mode_at(50.0, 0.0, 100.0), Some(DragMode::Move));
        assert_eq!(drag_mode_at(95.0, 0.0, 100.0), Some(DragMode::ResizeEnd));
        // 越过右界仍然是 None
        assert_eq!(drag_mode_at(125.0, 0.0, 100.0), None);
    }

    #[test]
    fn narrow_bar_only_moves_so_zones_never_overlap() {
        // 一天宽（14px）的条形若仍按固定 8px 分热区，左右会重叠且没有平移区
        for x in [0.0, 5.0, 7.0, 14.0] {
            assert_eq!(
                drag_mode_at(x, 0.0, 14.0),
                Some(DragMode::Move),
                "窄条形在 x={x} 处应整体可平移"
            );
        }
    }

    #[test]
    fn medium_bar_edge_scales_with_width() {
        // 30px 宽：热区 = 0.22*30 = 6.6px，中间仍留有平移区
        assert_eq!(drag_mode_at(3.0, 0.0, 30.0), Some(DragMode::ResizeStart));
        assert_eq!(drag_mode_at(15.0, 0.0, 30.0), Some(DragMode::Move));
        assert_eq!(drag_mode_at(28.0, 0.0, 30.0), Some(DragMode::ResizeEnd));
    }

    #[test]
    fn dated_in_month_counts_only_that_calendar_month() {
        let todos = vec![
            make_todo(1, None, Some(ts("2026-12-01 00:00"))),
            make_todo(2, None, Some(ts("2026-12-31 23:00"))),
            make_todo(3, None, Some(ts("2027-01-15 09:00"))),
            make_todo(4, None, Some(ts("2026-11-30 23:59"))),
            make_todo(5, None, None),
        ];
        assert_eq!(dated_in_month(&todos, d(2026, 12, 17)), 2);
        assert_eq!(dated_in_month(&todos, d(2027, 1, 1)), 1);
        // 月末日期的两端都不能被丢掉，这正是格子里最容易漏的任务
        assert_eq!(dated_in_month(&[], d(2026, 12, 17)), 0);
    }

    #[test]
    fn dated_in_month_ignores_completion_state() {
        let mut done = make_todo(1, None, Some(ts("2026-12-20 10:00")));
        done.completed = true;
        assert_eq!(
            dated_in_month(&[done], d(2026, 12, 5)),
            1,
            "月历要摆出整月安排，已完成的任务也占格子"
        );
    }

    #[test]
    fn month_grid_starts_on_monday_and_covers_the_whole_month() {
        let grid = month_grid(d(2026, 12, 18));
        assert_eq!(grid[0].weekday(), Weekday::Mon, "月历第一格必须是周一");
        assert!(grid[0] <= d(2026, 12, 1), "不能漏掉 1 号");
        assert!(grid[41] >= d(2026, 12, 31), "不能漏掉月末");
        for i in 1..42 {
            assert_eq!(
                (grid[i] - grid[i - 1]).num_days(),
                1,
                "格子必须连续，第 {i} 格断了"
            );
        }
    }

    #[test]
    fn month_grid_does_not_pad_when_the_month_starts_on_monday() {
        // 2026-06-01 正好是周一，此时第一格就应该是 1 号，不该再往前补一周
        let grid = month_grid(d(2026, 6, 15));
        assert_eq!(grid[0], d(2026, 6, 1));
    }

    #[test]
    fn month_grid_height_is_constant_across_months() {
        // 固定 42 格，翻页时浮层高度不能跳
        for anchor in [d(2027, 2, 10), d(2027, 1, 10), d(2026, 12, 31)] {
            assert_eq!(month_grid(anchor).len(), 42);
        }
    }

    #[test]
    fn keep_time_on_preserves_the_clock_reading() {
        let base = ts("2026-12-20 09:30");
        let moved = keep_time_on(d(2027, 1, 5), Some(base), 18).expect("换日应成功");
        assert_eq!(date_of_ts(moved), d(2027, 1, 5));
        let dt = DateTime::from_timestamp(moved, 0)
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(
            (dt.hour(), dt.minute()),
            (9, 30),
            "点月历只改哪一天，不该把 09:30 抹成 00:00"
        );
    }

    #[test]
    fn keep_time_on_falls_back_to_the_default_hour() {
        let moved = keep_time_on(d(2026, 12, 25), None, 18).expect("兜底应可用");
        let dt = DateTime::from_timestamp(moved, 0)
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(dt.date_naive(), d(2026, 12, 25));
        assert_eq!((dt.hour(), dt.minute()), (18, 0));
    }

    #[test]
    fn shifting_due_moves_start_by_the_same_days() {
        let start = ts("2026-12-20 09:00");
        let old_due = ts("2026-12-23 18:00");
        let new_due = ts("2027-01-10 14:00"); // 往后 18 天
        let moved = shift_start_for_new_due(Some(start), Some(old_due), new_due).unwrap();
        assert_eq!(date_of_ts(moved), d(2027, 1, 7), "开始时间应同步平移 18 天");
        let dt = DateTime::from_timestamp(moved, 0)
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(
            (dt.hour(), dt.minute()),
            (9, 0),
            "平移不该改掉开始时间的时分"
        );
    }

    #[test]
    fn shifting_due_without_an_old_due_only_repairs_an_illegal_start() {
        let new_due = ts("2026-12-25 10:00");
        let late = ts("2026-12-26 08:00");
        let fixed = shift_start_for_new_due(Some(late), None, new_due).unwrap();
        assert!(fixed < new_due, "没有旧截止时，至少要保证开始不晚于截止");
        let early = ts("2026-12-20 08:00");
        assert_eq!(
            shift_start_for_new_due(Some(early), None, new_due),
            Some(early),
            "本来就合法的开始时间不该被动"
        );
        assert_eq!(shift_start_for_new_due(None, Some(early), new_due), None);
    }
}
