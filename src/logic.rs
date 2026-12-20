//! 界面无关的应用逻辑：导航筛选、分组排序、时间格式化。
//!
//! 抽出来是为了能在不启动 GPUI 的情况下做单元测试（`testkit/`）。

use chrono::{DateTime, Datelike, Local};

use crate::model::{INBOX_LIST_ID, Todo};
use crate::hand;

/// 智能清单：按时间或状态自动筛选，无需用户维护。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartList {
    All,
    Today,
    Overdue,
    /// 派出去且对方已反馈做完、等我验收的
    AwaitingMe,
    Next7Days,
    Inbox,
    Done,
    /// 回收站（软删除的任务）
    Trash,
}

impl SmartList {
    pub fn title(self) -> &'static str {
        match self {
            SmartList::All => "所有",
            SmartList::Today => "今天",
            SmartList::Overdue => "已过期",
            SmartList::AwaitingMe => "等我验收",
            SmartList::Next7Days => "最近 7 天",
            SmartList::Inbox => "收集箱",
            SmartList::Done => "已完成",
            SmartList::Trash => "回收站",
        }
    }

    pub fn all() -> [SmartList; 8] {
        [
            SmartList::All,
            SmartList::Today,
            SmartList::Overdue,
            SmartList::AwaitingMe,
            SmartList::Next7Days,
            SmartList::Inbox,
            SmartList::Done,
            SmartList::Trash,
        ]
    }

    /// 导航图标名（kebab-case），由界面层映射为具体图标。
    pub fn icon_name(self) -> &'static str {
        match self {
            SmartList::All => "list-todo",
            SmartList::Today => "calendar-days",
            SmartList::Overdue => "triangle-alert",
            SmartList::AwaitingMe => "clipboard-check",
            SmartList::Next7Days => "calendar-range",
            SmartList::Inbox => "inbox",
            SmartList::Done => "circle-check",
            SmartList::Trash => "trash",
        }
    }

    /// 命令行里使用的短名。
    pub fn key(self) -> &'static str {
        match self {
            SmartList::All => "all",
            SmartList::Today => "today",
            SmartList::Overdue => "overdue",
            SmartList::AwaitingMe => "awaiting",
            SmartList::Next7Days => "next7",
            SmartList::Inbox => "inbox",
            SmartList::Done => "done",
            SmartList::Trash => "trash",
        }
    }

    /// 按短名反查智能清单；接受英文短名与中文别名，未知名称返回 `None`。
    pub fn from_name(name: &str) -> Option<SmartList> {
        let raw = name.trim();
        let lower = raw.to_ascii_lowercase();
        // 中文别名：用户更可能直接打「已过期」而不是 overdue
        match raw {
            "所有" => return Some(SmartList::All),
            "今天" => return Some(SmartList::Today),
            "已过期" | "过期" | "逾期" => return Some(SmartList::Overdue),
            "等我验收" | "待验收" | "待我验收" | "验收" => return Some(SmartList::AwaitingMe),
            "最近7天" | "最近 7 天" | "未来7天" => return Some(SmartList::Next7Days),
            "收集箱" => return Some(SmartList::Inbox),
            "已完成" => return Some(SmartList::Done),
            "回收站" | "已删除" | "垃圾桶" => return Some(SmartList::Trash),
            _ => {}
        }
        Self::all().into_iter().find(|s| s.key() == lower)
    }

    /// 判断任务是否属于该智能清单。`now` 为当前时间戳，便于测试。
    pub fn matches(self, t: &Todo, now: i64) -> bool {
        match self {
            // 回收站是唯一一个「只要被删掉的」，其余各档都只看活着的任务；
            // 这层区分由 [`in_scope_for_nav`] 统一负责，别在这里各写一遍
            SmartList::Trash => t.is_deleted(),
            SmartList::All => !t.completed,
            SmartList::Overdue => group_of(t, now) == Group::Overdue,
            // 判定与提醒中心、侧边栏计数共用同一个函数，避免三处数字对不上
            SmartList::AwaitingMe => {
                hand::hand_state(&t.owner, t.completed, &t.hand_log) == hand::HandState::AwaitingMe
            }
            SmartList::Today => {
                if t.completed {
                    return false;
                }
                match t.due_at {
                    // 今天及之前逾期未完成的都算
                    Some(ts) => ts < start_of_day(now) + 86400,
                    None => false,
                }
            }
            SmartList::Next7Days => {
                if t.completed {
                    return false;
                }
                match t.due_at {
                    Some(ts) => {
                        let from = start_of_day(now);
                        ts >= from && ts < from + 7 * 86400
                    }
                    None => false,
                }
            }
            SmartList::Inbox => t.list_id == INBOX_LIST_ID && !t.completed,
            SmartList::Done => t.completed,
        }
    }

    /// 这一项在「任务列表以外」的视图里能不能表达成清单筛选。
    ///
    /// 只有「所有」和「收集箱」可以——其余四个是按时间 / 状态切的，
    /// 和时间轴语义重复，硬套到甘特图上只会让人以为筛选坏了。
    pub fn as_list_filter(self) -> Option<Option<u64>> {
        match self {
            SmartList::All => Some(None),
            SmartList::Inbox => Some(Some(INBOX_LIST_ID)),
            _ => None,
        }
    }
}

/// 左侧导航选中项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nav {
    /// 智能清单
    Smart(SmartList),
    /// 自定义清单
    List(u64),
    /// 标签
    Tag(String),
}

/// 侧边栏某一项被点击后，在非任务视图里应当产生的效果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavEffect {
    /// 驱动该视图的清单筛选；`None` 表示清空（回到全部清单）
    FilterLists(Vec<u64>),
    /// 这一项在任务视图之外没有意义，置灰并说明原因
    Blocked(&'static str),
}

/// 推导非任务视图里侧边栏一项的作用。
///
/// 阶段 D 的目标是「侧边栏成为唯一的清单选择入口」：清单点击直接驱动甘特图 /
/// 日历 / 统计的清单筛选，时间类智能清单则明确置灰，不再出现「点了没反应」。
pub fn nav_effect(nav: &Nav) -> NavEffect {
    match nav {
        Nav::List(id) => NavEffect::FilterLists(vec![*id]),
        Nav::Smart(s) => match s.as_list_filter() {
            Some(Some(id)) => NavEffect::FilterLists(vec![id]),
            Some(None) => NavEffect::FilterLists(Vec::new()),
            None => NavEffect::Blocked(BLOCKED_SMART_TIP),
        },
        Nav::Tag(_) => NavEffect::Blocked(BLOCKED_TAG_TIP),
    }
}

/// 时间类智能清单在甘特图 / 日历 / 统计里的置灰说明。
pub const BLOCKED_SMART_TIP: &str = "这一项只筛选任务列表；甘特图按清单和上方筛选器组织";
/// 标签在甘特图 / 日历 / 统计里的置灰说明（标签入口保留在筛选行）。
pub const BLOCKED_TAG_TIP: &str = "标签筛选在甘特图顶部的筛选行里，这里只切换任务列表";

/// 把导航项翻译成甘特图筛选器的清单白名单（空 = 不限制清单）。
///
/// 时间类清单与标签都不限制清单，返回空即可——「今天」不该把某个清单整个排掉。
pub fn list_ids_from_nav(nav: &Nav) -> Vec<u64> {
    match nav_effect(nav) {
        NavEffect::FilterLists(ids) => ids,
        NavEffect::Blocked(_) => Vec::new(),
    }
}

/// 再点一次已选中的清单 = 取消筛选，回到「所有」。
///
/// 只对清单生效：重复点「今天」没有取消语义，点「所有」本身已是取消。
pub fn next_nav_on_click(current: &Nav, clicked: &Nav) -> Nav {
    let clearable = matches!(clicked, Nav::List(_) | Nav::Smart(SmartList::Inbox));
    if clearable && current == clicked {
        Nav::Smart(SmartList::All)
    } else {
        clicked.clone()
    }
}

/// 提醒的分档。顺序即展示顺序：**先我该动手的，再我自己要做的**。
///
/// 带人之后这个顺序才说得通——「催谁」和「谁在等我验收」都是别人停在那儿等我，
/// 比「我自己还有几件没做」更容易被忘掉，也更耽误事。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderKind {
    /// 派出去了但对方没动静 / 已超期，该我去催
    Chase,
    /// 对方说做完了，等我验收
    AwaitingMe,
    /// 我自己的事，已经逾期
    Overdue,
    Today,
    Upcoming,
}

impl ReminderKind {
    pub fn title(self) -> &'static str {
        match self {
            ReminderKind::Chase => "该催了",
            ReminderKind::AwaitingMe => "等我验收",
            ReminderKind::Overdue => "已过期",
            ReminderKind::Today => "今天",
            ReminderKind::Upcoming => "未来 7 天",
        }
    }
}

/// 派出去超过这么多天没回音就算「该催」。
pub const CHASE_GRACE_DAYS: i64 = 3;

/// 任务列表取数判定：这个任务在当前导航下该不该出现。
///
/// 把「活着的」和「属于这个导航」合成**一个**函数，是因为回收站是唯一的例外——
/// 它只显示被删的。如果各处自己拼 `!deleted && nav_matches`，
/// 迟早有一处忘了加过滤，已删任务就从某个角落冒出来（NOTES §4.20）。
pub fn in_scope_for_nav(nav: &Nav, t: &Todo, now: i64) -> bool {
    if matches!(nav, Nav::Smart(SmartList::Trash)) {
        return t.is_deleted();
    }
    !t.is_deleted() && nav_shows(nav, t, now)
}

/// 从别的视图跳回任务列表看某个任务时，需要动哪些状态才能让它真的可见。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpPlan {
    /// 跳过去之后导航放在哪。
    pub nav: Nav,
    /// 是否要清掉「只看某人」的范围。
    pub clear_owner: bool,
    /// 给用户看的说明：替他改了什么。空表示什么都没动。
    pub reasons: Vec<&'static str>,
}

/// 某个导航会不会显示这个任务。**这是唯一的判定实现**——
/// 任务列表取数（`TodoApp::nav_matches`）和跳转前的可见性预判都走它。
///
/// 之前跳转逻辑自己写了一份，漏了「清单 / 标签导航也过滤已完成」，
/// 结果已完成的任务明明「在」那个清单里却根本不显示，跳过去还是看不见。
/// 两处一份定义就是这个下场（NOTES §4.20）。
pub fn nav_shows(nav: &Nav, t: &Todo, now: i64) -> bool {
    match nav {
        Nav::Smart(s) => s.matches(t, now),
        Nav::List(id) => t.list_id == *id && !t.completed,
        Nav::Tag(name) => !t.completed && t.tags.iter().any(|x| x == name),
    }
}

/// 计算跳转方案：能不动就不动，实在挡住才动，动过的全部记下来给用户看。
pub fn plan_jump_to_todo(current_nav: &Nav, owner: Option<&str>, t: &Todo, now: i64) -> JumpPlan {
    let mut reasons = Vec::new();
    let nav = if nav_shows(current_nav, t, now) {
        current_nav.clone()
    } else if t.completed {
        reasons.push("该任务已完成，已切到「已完成」");
        Nav::Smart(SmartList::Done)
    } else {
        reasons.push("该任务不在当前清单里，已切到「所有」");
        Nav::Smart(SmartList::All)
    };
    let clear_owner = owner.is_some_and(|want| !crate::model::owner_matches(&t.owner, Some(want)));
    if clear_owner {
        reasons.push("已取消「只看某人」的范围");
    }
    JumpPlan {
        nav,
        clear_owner,
        reasons,
    }
}

/// 提醒中心里的一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub id: u64,
    pub title: String,
    pub due: i64,
    pub kind: ReminderKind,
    /// 负责人；空 = 我自己的事
    pub owner: String,
}

/// 给一条未完成任务定档。返回 `None` 表示不该出现在提醒里。
fn reminder_kind(
    t: &Todo,
    now: i64,
    day_start: i64,
    day_end: i64,
    week_end: i64,
    grace_days: i64,
) -> Option<ReminderKind> {
    if hand::hand_state(&t.owner, t.completed, &t.hand_log) == hand::HandState::AwaitingMe {
        return Some(ReminderKind::AwaitingMe);
    }
    if hand::needs_chase(
        &t.owner,
        t.completed,
        &t.hand_log,
        t.due_at,
        now,
        grace_days,
    ) {
        return Some(ReminderKind::Chase);
    }
    let due = t.due_at?;
    if due < day_start {
        Some(ReminderKind::Overdue)
    } else if due < day_end {
        Some(ReminderKind::Today)
    } else if due < week_end {
        Some(ReminderKind::Upcoming)
    } else {
        None
    }
}

/// 组提醒：等我验收 → 该催了 → 已过期 → 今天 → 未来 7 天，
/// 每档最多 `per_group` 条，档内按截止升序。
///
/// 铃铛不等同于「已过期」（需求 2）：它该回答的是「我现在该管哪些事」。
/// 已完成的不进提醒。**没有截止时间但等我验收的**会进——那种事最容易漏，
/// 因为界面上没有任何日期在提醒我。
pub fn build_reminders(
    todos: &[Todo],
    now: i64,
    per_group: usize,
    grace_days: i64,
) -> Vec<Reminder> {
    let day_start = start_of_day(now);
    let day_end = day_start + 86_400;
    let week_end = day_start + 7 * 86_400;

    let mut picked: Vec<Reminder> = Vec::new();
    for kind in [
        ReminderKind::AwaitingMe,
        ReminderKind::Chase,
        ReminderKind::Overdue,
        ReminderKind::Today,
        ReminderKind::Upcoming,
    ] {
        let mut group: Vec<Reminder> = todos
            .iter()
            .filter(|t| !t.completed && !t.is_deleted())
            .filter_map(|t| {
                reminder_kind(t, now, day_start, day_end, week_end, grace_days)
                    .filter(|k| *k == kind)?;
                Some(Reminder {
                    id: t.id,
                    title: t.title.clone(),
                    // 没填截止的（等我验收那类）用 now 兜底，只为了有个可排序的键
                    due: t.due_at.unwrap_or(now),
                    kind,
                    owner: t.owner.trim().to_string(),
                })
            })
            .collect();
        // 同档内按截止升序：逾期越久、等得越久的越靠前
        group.sort_by_key(|r| (r.due, r.id));
        picked.extend(group.into_iter().take(per_group));
    }
    picked
}

/// 提醒总数（不受 `per_group` 截断影响），用于铃铛角标。
pub fn reminder_count(todos: &[Todo], now: i64, grace_days: i64) -> usize {
    let day_start = start_of_day(now);
    let day_end = day_start + 86_400;
    let week_end = day_start + 7 * 86_400;
    todos
        .iter()
        .filter(|t| !t.completed && !t.is_deleted())
        .filter(|t| reminder_kind(t, now, day_start, day_end, week_end, grace_days).is_some())
        .count()
}

/// 当天 00:00:00 的时间戳（本地时区）。
pub fn start_of_day(ts: i64) -> i64 {
    let Some(dt) = DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local)) else {
        return ts;
    };
    dt.date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|nd| nd.and_local_timezone(Local).single())
        .map(|d| d.timestamp())
        .unwrap_or(ts)
}

/// 一条未完成任务是否「被前置阻塞」：它依赖的前置里至少有一个还没完成。
/// 调用方应先过滤掉已完成 / 回收站里的任务。`completed` 是全部已完成任务的 id 集合。
pub fn is_blocked(t: &Todo, completed: &std::collections::HashSet<u64>) -> bool {
    t.deps.iter().any(|d| !completed.contains(d))
}

/// 每日摘要：今天该盯的三类事——逾期、等我验收、被前置阻塞。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digest {
    pub overdue: usize,
    pub awaiting: usize,
    pub blocked: usize,
}

impl Digest {
    pub fn is_empty(&self) -> bool {
        self.overdue == 0 && self.awaiting == 0 && self.blocked == 0
    }
}

/// 从任务集合算每日摘要。已完成、回收站一律排除。
/// 逾期用**日历日边界**（截止早于今天 00:00），与「已过期」智能清单同口径，
/// 而不是用此刻的时间戳——否则早上打开会因为「今天 09:00 还没到」而漏算。
pub fn digest(todos: &[Todo], now: i64) -> Digest {
    let day_start = start_of_day(now);
    let completed: std::collections::HashSet<u64> =
        todos.iter().filter(|t| t.completed).map(|t| t.id).collect();
    let mut d = Digest { overdue: 0, awaiting: 0, blocked: 0 };
    for t in todos.iter().filter(|t| !t.completed && !t.is_deleted()) {
        if t.due_at.map(|x| x < day_start).unwrap_or(false) {
            d.overdue += 1;
        }
        if hand::hand_state(&t.owner, t.completed, &t.hand_log) == hand::HandState::AwaitingMe {
            d.awaiting += 1;
        }
        if is_blocked(t, &completed) {
            d.blocked += 1;
        }
    }
    d
}

/// 团队负荷档位。空闲=没有在办，正常=在办不多，过载=在办堆太多。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadLevel {
    Idle,
    Normal,
    Heavy,
}

impl LoadLevel {
    pub fn title(self) -> &'static str {
        match self {
            LoadLevel::Idle => "空闲",
            LoadLevel::Normal => "正常",
            LoadLevel::Heavy => "过载",
        }
    }
}

/// 在办数达到此值即算「过载」。给单人一个合理上限，超了就该分担。
pub const HEAVY_THRESHOLD: usize = 6;

pub fn load_level(open: usize) -> LoadLevel {
    if open == 0 {
        LoadLevel::Idle
    } else if open < HEAVY_THRESHOLD {
        LoadLevel::Normal
    } else {
        LoadLevel::Heavy
    }
}

/// 一个负责人的负荷切片。`name` 为空串表示「我自己」（未指派）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerLoad {
    pub name: String,
    pub open: usize,
    pub overdue: usize,
    pub awaiting: usize,
    pub blocked: usize,
    pub level: LoadLevel,
}

/// 团队负荷看板数据：按负责人聚合在办 / 逾期 / 等我验收 / 阻塞，并定档。
/// 只统计不在回收站的任务；已完成的任务不计入在办，但参与「前置是否完成」的判定。
/// 排序：过载/在办多的在前，同负荷按名字稳定；空名（我自己）在同负荷时排最后。
pub fn team_load(todos: &[Todo], now: i64) -> Vec<OwnerLoad> {
    let day_start = start_of_day(now);
    let completed: std::collections::HashSet<u64> =
        todos.iter().filter(|t| t.completed).map(|t| t.id).collect();
    let mut map: std::collections::BTreeMap<String, OwnerLoad> = Default::default();
    for t in todos.iter().filter(|t| !t.is_deleted()) {
        let name = t.owner.trim().to_string();
        let e = map.entry(name.clone()).or_insert_with(|| OwnerLoad {
            name,
            open: 0,
            overdue: 0,
            awaiting: 0,
            blocked: 0,
            level: LoadLevel::Idle,
        });
        if t.completed {
            continue;
        }
        e.open += 1;
        if t.due_at.map(|x| x < day_start).unwrap_or(false) {
            e.overdue += 1;
        }
        if hand::hand_state(&t.owner, t.completed, &t.hand_log) == hand::HandState::AwaitingMe {
            e.awaiting += 1;
        }
        if is_blocked(t, &completed) {
            e.blocked += 1;
        }
    }
    let mut out: Vec<OwnerLoad> = map.into_values().collect();
    for o in &mut out {
        o.level = load_level(o.open);
    }
    out.sort_by(|a, b| {
        b.open
            .cmp(&a.open)
            .then_with(|| a.name.is_empty().cmp(&b.name.is_empty()))
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// 列表分组：按截止时间把任务归入不同区块。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Overdue,
    Today,
    Tomorrow,
    Next7,
    Later,
    NoDate,
    Done,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Overdue => "已过期",
            Group::Today => "今天",
            Group::Tomorrow => "明天",
            Group::Next7 => "最近 7 天",
            Group::Later => "以后",
            Group::NoDate => "无日期",
            Group::Done => "已完成",
        }
    }

    pub fn all() -> [Group; 7] {
        [
            Group::Overdue,
            Group::Today,
            Group::Tomorrow,
            Group::Next7,
            Group::Later,
            Group::NoDate,
            Group::Done,
        ]
    }
}

/// 依据截止时间判断任务所属分组。
pub fn group_of(t: &Todo, now: i64) -> Group {
    if t.completed {
        return Group::Done;
    }
    let Some(ts) = t.due_at else {
        return Group::NoDate;
    };
    let Some(dt) = DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local)) else {
        return Group::NoDate;
    };
    let today = DateTime::from_timestamp(now, 0)
        .map(|d| d.with_timezone(&Local).date_naive())
        .unwrap_or_else(|| Local::now().date_naive());
    let date = dt.date_naive();
    if date < today {
        Group::Overdue
    } else if date == today {
        Group::Today
    } else if Some(date) == today.succ_opt() {
        Group::Tomorrow
    } else if date <= today + chrono::Duration::days(7) {
        Group::Next7
    } else {
        Group::Later
    }
}

/// 把时间戳格式化成「今天 10:00」这类口语化相对日期写法。
pub fn due_label(ts: i64, now: i64) -> String {
    let Some(dt) = DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local)) else {
        return String::new();
    };
    let today = DateTime::from_timestamp(now, 0)
        .map(|d| d.with_timezone(&Local).date_naive())
        .unwrap_or_else(|| Local::now().date_naive());
    let date = dt.date_naive();
    let day = if date == today {
        "今天".to_string()
    } else if Some(date) == today.succ_opt() {
        "明天".to_string()
    } else if Some(date) == today.pred_opt() {
        "昨天".to_string()
    } else if date.year() == today.year() {
        dt.format("%m月%d日").to_string()
    } else {
        dt.format("%Y年%m月%d日").to_string()
    };
    format!("{} {}", day, dt.format("%H:%M"))
}

/// 截断过长文本并加省略号（按字符计，不切断多字节字符）。
pub fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let head: String = s.chars().take(max_chars).collect();
    format!("{head}…")
}

/// 排序：先按分组，再按优先级、截止时间、ID，保证结果稳定。
pub fn sort_todos(todos: &mut [&Todo], now: i64) {
    todos.sort_by(|a, b| {
        group_of(a, now)
            .cmp(&group_of(b, now))
            .then(a.priority.cmp(&b.priority))
            .then(a.due_at.cmp(&b.due_at))
            .then(a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Priority, parse_due};

    fn ts(text: &str) -> i64 {
        parse_due(text).expect("测试用时间应可解析")
    }

    fn todo(id: u64, due: Option<i64>, completed: bool) -> Todo {
        let mut t = Todo::new(id, format!("任务{id}"), INBOX_LIST_ID, due, Priority::None);
        t.completed = completed;
        t
    }

    #[test]
    fn jump_keeps_nav_when_task_is_already_visible() {
        let now = ts("2026-12-19 10:00");
        let t = todo(1, Some(ts("2026-12-19 18:00")), false);
        let plan = plan_jump_to_todo(&Nav::Smart(SmartList::Today), None, &t, now);
        assert_eq!(plan.nav, Nav::Smart(SmartList::Today), "本来就可见就别动导航");
        assert!(!plan.clear_owner);
        assert!(plan.reasons.is_empty(), "没动就不该有说明");
    }

    #[test]
    fn jump_to_completed_task_goes_to_done_list_not_all() {
        // 关键陷阱：`所有` 也过滤已完成，落到「所有」等于跳过去还是看不见
        let now = ts("2026-12-19 10:00");
        let t = todo(2, Some(ts("2026-12-19 18:00")), true);
        let plan = plan_jump_to_todo(&Nav::Smart(SmartList::Today), None, &t, now);
        assert_eq!(plan.nav, Nav::Smart(SmartList::Done));
        assert_eq!(plan.reasons.len(), 1, "要告诉用户切到哪了");
    }

    #[test]
    fn jump_from_list_nav_to_other_list_falls_back_to_all() {
        let now = ts("2026-12-19 10:00");
        let t = todo(3, None, false); // 在收集箱
        let plan = plan_jump_to_todo(&Nav::List(9), None, &t, now);
        assert_eq!(plan.nav, Nav::Smart(SmartList::All));
        // 未完成任务不该被丢进「已完成」
        assert_ne!(plan.nav, Nav::Smart(SmartList::Done));
    }

    #[test]
    fn nav_shows_matches_the_list_view_filter() {
        // 清单 / 标签导航会过滤已完成；跳转预判必须知道这件事，
        // 否则会以为「任务在这个清单里」而跳过去，结果列表是空的
        let now = ts("2026-12-19 10:00");
        let mut done = todo(9, None, true);
        done.list_id = 7;
        done.tags.push("汇报".into());

        assert!(
            !nav_shows(&Nav::List(7), &done, now),
            "已完成的任务不在清单导航里显示"
        );
        assert!(
            !nav_shows(&Nav::Tag("汇报".into()), &done, now),
            "已完成的任务不在标签导航里显示"
        );

        let plan = plan_jump_to_todo(&Nav::List(7), None, &done, now);
        assert_eq!(
            plan.nav,
            Nav::Smart(SmartList::Done),
            "从清单导航点已完成任务，应落到「已完成」而不是留在原清单"
        );
    }

    #[test]
    fn jump_clears_owner_only_when_it_blocks() {
        let now = ts("2026-12-19 10:00");
        let mut zhang = todo(4, None, false);
        zhang.owner = "张三".into();

        let blocked = plan_jump_to_todo(&Nav::Smart(SmartList::All), Some("李四"), &zhang, now);
        assert!(blocked.clear_owner, "范围指向别人时必须清掉");
        assert!(blocked.reasons.iter().any(|r| r.contains("只看某人")));

        let same = plan_jump_to_todo(&Nav::Smart(SmartList::All), Some("张三"), &zhang, now);
        assert!(!same.clear_owner, "范围正好是这个人就别动");

        // 「我自己」这一档（空串）同样算范围：有负责人的任务被挡住时要清
        let mine = plan_jump_to_todo(&Nav::Smart(SmartList::All), Some(""), &zhang, now);
        assert!(mine.clear_owner, "空串是「我自己」，不是「不限」");

        let none = plan_jump_to_todo(&Nav::Smart(SmartList::All), None, &zhang, now);
        assert!(!none.clear_owner);
    }

    #[test]
    fn overdue_list_uses_calendar_day_boundary() {
        let now = ts("2026-12-17 21:00");
        // 昨天到期 → 已过期
        let yest = todo(1, Some(ts("2026-12-16 23:00")), false);
        // 今天很晚到期 → 仍算今天，不算已过期（与列表分组口径一致）
        let today_late = todo(2, Some(ts("2026-12-17 23:30")), false);
        // 今天零点到期，时刻上已过，但日期没过 → 不算已过期
        let today_early = todo(3, Some(ts("2026-12-17 00:30")), false);
        // 明天 → 不算
        let tomorrow = todo(4, Some(ts("2026-12-18 09:00")), false);
        // 已完成即使日期已过也不算
        let done_old = todo(5, Some(ts("2026-12-10 09:00")), true);
        // 无截止时间 → 不算
        let nodue = todo(6, None, false);

        let all = [&yest, &today_late, &today_early, &tomorrow, &done_old, &nodue];
        let overdue: Vec<u64> = all
            .iter()
            .copied()
            .filter(|t| SmartList::Overdue.matches(t, now))
            .map(|t| t.id)
            .collect();
        assert_eq!(overdue, vec![1], "只有日期真正过去的才算已过期");
    }

    #[test]
    fn overdue_count_matches_group() {
        // 侧边栏计数必须和任务列表的「已过期」分组数量一致，否则看起来像坏了
        let now = ts("2026-12-17 21:00");
        let items = [
            todo(1, Some(ts("2026-12-15 09:00")), false),
            todo(2, Some(ts("2026-12-17 08:00")), false),
            todo(3, Some(ts("2026-12-16 18:00")), false),
            todo(4, Some(ts("2026-12-16 12:00")), true),
        ];
        let by_list: Vec<u64> = items
            .iter()
            .filter(|t| SmartList::Overdue.matches(t, now))
            .map(|t| t.id)
            .collect();
        let by_group: Vec<u64> = items
            .iter()
            .filter(|t| group_of(t, now) == Group::Overdue)
            .map(|t| t.id)
            .collect();
        assert_eq!(by_list, by_group, "两种口径必须给出同一批任务");
        assert_eq!(by_list, vec![1, 3]);
    }

    #[test]
    fn overdue_list_sorts_most_overdue_first() {
        let now = ts("2026-12-17 21:00");
        let a = todo(1, Some(ts("2026-12-16 23:00")), false);
        let b = todo(2, Some(ts("2026-12-10 09:00")), false);
        let c = todo(3, Some(ts("2026-12-14 09:00")), false);
        let mut refs: Vec<&Todo> = vec![&a, &b, &c];
        sort_todos(&mut refs, now);
        assert_eq!(
            refs.iter().map(|t| t.id).collect::<Vec<_>>(),
            vec![2, 3, 1],
            "逾期越久应越靠前"
        );
    }

    #[test]
    fn overdue_accepts_chinese_aliases() {
        for name in ["overdue", "OVERDUE", "已过期", "过期", "逾期"] {
            assert_eq!(
                SmartList::from_name(name),
                Some(SmartList::Overdue),
                "{name} 应能反查到已过期"
            );
        }
    }

    #[test]
    fn smart_list_key_roundtrip() {
        for s in SmartList::all() {
            assert_eq!(
                SmartList::from_name(s.key()),
                Some(s),
                "短名应能反查回自身：{}",
                s.key()
            );
        }
    }

    #[test]
    fn smart_list_from_name_is_case_insensitive() {
        assert_eq!(SmartList::from_name(" TODAY "), Some(SmartList::Today));
        assert_eq!(SmartList::from_name("Next7"), Some(SmartList::Next7Days));
    }

    #[test]
    fn smart_list_from_name_rejects_unknown() {
        assert_eq!(SmartList::from_name("kanban"), None);
        assert_eq!(SmartList::from_name(""), None);
    }

    #[test]
    fn start_of_day_is_midnight() {
        let t = ts("2026-12-17 15:30");
        let d = start_of_day(t);
        let dt = DateTime::from_timestamp(d, 0).unwrap().with_timezone(&Local);
        assert_eq!(dt.format("%H:%M:%S").to_string(), "00:00:00");
    }

    #[test]
    fn start_of_day_is_idempotent() {
        let t = ts("2026-12-17 15:30");
        let once = start_of_day(t);
        assert_eq!(start_of_day(once), once, "对当天零点再取一次应不变");
    }

    #[test]
    fn start_of_day_handles_bad_timestamp() {
        assert_eq!(start_of_day(i64::MAX), i64::MAX, "非法时间戳应原样返回");
    }

    #[test]
    fn smart_all_excludes_completed() {
        let now = ts("2026-12-17 10:00");
        assert!(SmartList::All.matches(&todo(1, None, false), now));
        assert!(!SmartList::All.matches(&todo(2, None, true), now));
    }

    #[test]
    fn smart_today_includes_overdue_and_today() {
        let now = ts("2026-12-17 10:00");
        assert!(
            SmartList::Today.matches(&todo(1, Some(ts("2026-12-16 09:00")), false), now),
            "逾期任务应出现在今天"
        );
        assert!(SmartList::Today.matches(&todo(2, Some(ts("2026-12-17 20:00")), false), now));
        assert!(
            !SmartList::Today.matches(&todo(3, Some(ts("2026-12-18 09:00")), false), now),
            "明天的不算今天"
        );
        assert!(!SmartList::Today.matches(&todo(4, None, false), now), "无日期不算今天");
    }

    #[test]
    fn smart_today_excludes_completed() {
        let now = ts("2026-12-17 10:00");
        assert!(!SmartList::Today.matches(&todo(1, Some(ts("2026-12-17 09:00")), true), now));
    }

    #[test]
    fn smart_next7_window() {
        let now = ts("2026-12-17 10:00");
        assert!(SmartList::Next7Days.matches(&todo(1, Some(ts("2026-12-17 09:00")), false), now));
        assert!(SmartList::Next7Days.matches(&todo(2, Some(ts("2026-12-23 09:00")), false), now));
        assert!(
            !SmartList::Next7Days.matches(&todo(3, Some(ts("2026-12-25 09:00")), false), now),
            "超出 7 天的不算"
        );
        assert!(
            !SmartList::Next7Days.matches(&todo(4, Some(ts("2026-12-16 09:00")), false), now),
            "过去的不算最近 7 天"
        );
    }

    #[test]
    fn smart_inbox_only_inbox_open_tasks() {
        let now = ts("2026-12-17 10:00");
        let mut other = todo(2, None, false);
        other.list_id = 99;
        assert!(SmartList::Inbox.matches(&todo(1, None, false), now));
        assert!(!SmartList::Inbox.matches(&other, now), "非收集箱任务不算");
        assert!(!SmartList::Inbox.matches(&todo(3, None, true), now), "已完成不算");
    }

    #[test]
    fn smart_done_only_completed() {
        let now = ts("2026-12-17 10:00");
        assert!(SmartList::Done.matches(&todo(1, None, true), now));
        assert!(!SmartList::Done.matches(&todo(2, None, false), now));
    }

    #[test]
    fn group_of_completed_goes_to_done() {
        let now = ts("2026-12-17 10:00");
        assert_eq!(group_of(&todo(1, Some(ts("2026-12-16 09:00")), true), now), Group::Done);
    }

    #[test]
    fn group_of_time_buckets() {
        let now = ts("2026-12-17 10:00");
        assert_eq!(group_of(&todo(1, Some(ts("2026-12-16 09:00")), false), now), Group::Overdue);
        assert_eq!(group_of(&todo(2, Some(ts("2026-12-17 20:00")), false), now), Group::Today);
        assert_eq!(group_of(&todo(3, Some(ts("2026-12-18 09:00")), false), now), Group::Tomorrow);
        assert_eq!(group_of(&todo(4, Some(ts("2026-12-22 09:00")), false), now), Group::Next7);
        assert_eq!(group_of(&todo(5, Some(ts("2027-02-01 09:00")), false), now), Group::Later);
        assert_eq!(group_of(&todo(6, None, false), now), Group::NoDate);
    }

    #[test]
    fn group_of_next7_boundary() {
        let now = ts("2026-12-17 10:00");
        // 恰好第 7 天
        assert_eq!(group_of(&todo(1, Some(ts("2026-12-24 23:00")), false), now), Group::Next7);
        // 第 8 天
        assert_eq!(group_of(&todo(2, Some(ts("2026-12-25 09:00")), false), now), Group::Later);
    }

    #[test]
    fn group_order_is_overdue_first() {
        let mut v = vec![Group::Done, Group::NoDate, Group::Overdue, Group::Today];
        v.sort();
        assert_eq!(v[0], Group::Overdue);
        assert_eq!(v[3], Group::Done);
    }

    #[test]
    fn due_label_relative_days() {
        let now = ts("2026-12-17 10:00");
        assert_eq!(due_label(ts("2026-12-17 15:30"), now), "今天 15:30");
        assert_eq!(due_label(ts("2026-12-18 09:00"), now), "明天 09:00");
        assert_eq!(due_label(ts("2026-12-16 09:00"), now), "昨天 09:00");
    }

    #[test]
    fn due_label_same_year_uses_month_day() {
        let now = ts("2026-12-17 10:00");
        assert_eq!(due_label(ts("2026-12-25 09:00"), now), "12月25日 09:00");
    }

    #[test]
    fn due_label_other_year_uses_full_date() {
        let now = ts("2026-12-17 10:00");
        assert_eq!(due_label(ts("2027-01-05 09:00"), now), "2027年01月05日 09:00");
    }

    #[test]
    fn due_label_handles_bad_timestamp() {
        assert_eq!(due_label(i64::MAX, 0), "", "非法时间戳应返回空串");
    }

    #[test]
    fn truncate_short_string_unchanged() {
        assert_eq!(truncate("短文本", 10), "短文本");
        assert_eq!(truncate("", 5), "");
    }

    #[test]
    fn truncate_long_string_adds_ellipsis() {
        assert_eq!(truncate("一二三四五六七八九十", 5), "一二三四五…");
    }

    #[test]
    fn truncate_counts_chars_not_bytes() {
        // 每个中文字符 3 字节，按字节截断会切坏 UTF-8
        let s = "中文测试任务名称";
        let out = truncate(s, 4);
        assert_eq!(out, "中文测试…");
        assert_eq!(out.chars().count(), 5);
    }

    #[test]
    fn truncate_does_not_split_emoji() {
        let s = "🎉🎊🎈🎁🎂🎃";
        let out = truncate(s, 3);
        assert_eq!(out, "🎉🎊🎈…");
    }

    #[test]
    fn sort_puts_overdue_first_then_priority() {
        let now = ts("2026-12-17 10:00");
        let mut low = todo(1, Some(ts("2026-12-17 20:00")), false);
        low.priority = Priority::Low;
        let mut high = todo(2, Some(ts("2026-12-17 21:00")), false);
        high.priority = Priority::High;
        let overdue = todo(3, Some(ts("2026-12-10 09:00")), false);
        let no_date = todo(4, None, false);

        let mut v = vec![&no_date, &low, &overdue, &high];
        sort_todos(&mut v, now);

        assert_eq!(v[0].id, 3, "逾期应排最前");
        assert_eq!(v[1].id, 2, "同组内高优先级在前");
        assert_eq!(v[2].id, 1);
        assert_eq!(v[3].id, 4, "无日期沉底");
    }

    #[test]
    fn sort_is_stable_for_equal_keys() {
        let now = ts("2026-12-17 10:00");
        let a = todo(1, None, false);
        let b = todo(2, None, false);
        let mut v = vec![&b, &a];
        sort_todos(&mut v, now);
        assert_eq!(v[0].id, 1, "同条件下按 ID 升序，结果稳定");
        assert_eq!(v[1].id, 2);
    }

    #[test]
    fn sort_puts_completed_last() {
        let now = ts("2026-12-17 10:00");
        let open = todo(1, Some(ts("2026-12-20 09:00")), false);
        let done = todo(2, Some(ts("2026-12-20 09:00")), true);
        let mut v = vec![&done, &open];
        sort_todos(&mut v, now);
        assert_eq!(v[0].id, 1, "未完成应排在已完成之前");
    }

    #[test]
    fn smart_list_titles_are_distinct() {
        let titles: Vec<_> = SmartList::all().into_iter().map(|s| s.title()).collect();
        let mut sorted = titles.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), titles.len(), "智能清单标题不应重复");
    }

    #[test]
    fn group_titles_are_distinct() {
        let titles: Vec<_> = Group::all().into_iter().map(|g| g.title()).collect();
        let mut sorted = titles.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), titles.len(), "分组标题不应重复");
    }

    #[test]
    fn only_list_like_nav_drives_the_view_filter() {
        assert_eq!(
            nav_effect(&Nav::List(7)),
            NavEffect::FilterLists(vec![7]),
            "自定义清单应直接成为甘特图的清单筛选"
        );
        assert_eq!(
            nav_effect(&Nav::Smart(SmartList::All)),
            NavEffect::FilterLists(Vec::new()),
            "「所有」= 清空清单筛选"
        );
        assert_eq!(
            nav_effect(&Nav::Smart(SmartList::Inbox)),
            NavEffect::FilterLists(vec![INBOX_LIST_ID]),
            "收集箱本身就是一个清单"
        );
    }

    #[test]
    fn time_based_nav_is_blocked_with_an_explanation() {
        for s in [
            SmartList::Today,
            SmartList::Overdue,
            SmartList::Next7Days,
            SmartList::Done,
        ] {
            let effect = nav_effect(&Nav::Smart(s));
            let NavEffect::Blocked(tip) = effect else {
                panic!("{} 在甘特图里不该改变清单筛选，实际 {effect:?}", s.title());
            };
            assert!(!tip.is_empty(), "{} 的置灰说明不能是空的", s.title());
        }
        assert!(matches!(
            nav_effect(&Nav::Tag("工作".into())),
            NavEffect::Blocked(_)
        ));
        assert!(matches!(
            nav_effect(&Nav::List(1)),
            NavEffect::FilterLists(_)
        ));
    }

    #[test]
    fn list_ids_from_nav_matches_nav_effect() {
        assert_eq!(list_ids_from_nav(&Nav::List(3)), vec![3]);
        assert_eq!(list_ids_from_nav(&Nav::Smart(SmartList::All)), Vec::<u64>::new());
        assert_eq!(
            list_ids_from_nav(&Nav::Smart(SmartList::Inbox)),
            vec![INBOX_LIST_ID]
        );
        // 时间类清单不限制清单，而不是排掉所有清单
        assert_eq!(
            list_ids_from_nav(&Nav::Smart(SmartList::Today)),
            Vec::<u64>::new()
        );
        assert_eq!(list_ids_from_nav(&Nav::Tag("阅读".into())), Vec::<u64>::new());
    }

    #[test]
    fn clicking_selected_list_again_clears_the_filter() {
        let list = Nav::List(4);
        assert_eq!(next_nav_on_click(&list, &list), Nav::Smart(SmartList::All));
        assert_eq!(
            next_nav_on_click(&Nav::List(4), &Nav::List(5)),
            Nav::List(5),
            "点另一个清单是切换，不是取消"
        );
        let inbox = Nav::Smart(SmartList::Inbox);
        assert_eq!(
            next_nav_on_click(&inbox, &inbox),
            Nav::Smart(SmartList::All),
            "收集箱也是一个清单，同样可取消"
        );
    }

    #[test]
    fn non_list_nav_has_no_toggle_off_semantics() {
        for s in [SmartList::All, SmartList::Today, SmartList::Done] {
            let nav = Nav::Smart(s);
            assert_eq!(
                next_nav_on_click(&nav, &nav),
                nav,
                "{} 重复点击应保持原样",
                s.title()
            );
        }
        let tag = Nav::Tag("工作".into());
        assert_eq!(next_nav_on_click(&tag, &tag), tag);
    }

    #[test]
    fn reminders_group_by_urgency_and_sort_within_group() {
        let now = ts("2026-12-17 10:00");
        let mk = |id: u64, due: &str, done: bool| {
            let mut t = todo(id, Some(ts(due)), done);
            t.title = format!("任务{id}");
            t
        };
        let todos = vec![
            mk(1, "2026-12-20 09:00", false), // upcoming
            mk(2, "2026-12-10 08:00", false), // overdue，更久
            mk(3, "2026-12-17 20:00", false), // today
            mk(4, "2026-12-15 12:00", false), // overdue，较近
            mk(5, "2026-12-17 09:00", true),  // 已完成，不该出现
            mk(6, "2027-06-01 09:00", false), // 7 天以外，不该出现
        ];
        let got = build_reminders(&todos, now, 10, CHASE_GRACE_DAYS);
        let ids: Vec<_> = got.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![2, 4, 3, 1], "先逾期（久的在前）、再今天、再未来");
        assert_eq!(got[0].kind, ReminderKind::Overdue);
        assert_eq!(got[2].kind, ReminderKind::Today);
        assert_eq!(got[3].kind, ReminderKind::Upcoming);
    }

    #[test]
    fn reminders_cap_each_group() {
        let now = ts("2026-12-17 10:00");
        let todos: Vec<Todo> = (0..6)
            .map(|i| todo(i, Some(ts(&format!("2026-12-1{} 09:00", i + 1))), false))
            .collect();
        let got = build_reminders(&todos, now, 2, CHASE_GRACE_DAYS);
        let overdue = got
            .iter()
            .filter(|r| r.kind == ReminderKind::Overdue)
            .count();
        assert_eq!(overdue, 2, "每档只留最紧的两条，提醒中心不是任务列表副本");
    }

    #[test]
    fn reminder_count_ignores_the_per_group_cap() {
        let now = ts("2026-12-17 10:00");
        // 六条全部落在 12-11 ~ 12-16，都属于「已过期」一档
        let todos: Vec<Todo> = (0..6)
            .map(|i| todo(i, Some(ts(&format!("2026-12-1{} 09:00", i + 1))), false))
            .collect();
        assert_eq!(reminder_count(&todos, now, CHASE_GRACE_DAYS), 6, "角标要数全部，不能被截断");
        assert_eq!(
            build_reminders(&todos, now, 2, CHASE_GRACE_DAYS).len(),
            2,
            "面板里每档只留两条"
        );
        assert_eq!(reminder_count(&[], now, CHASE_GRACE_DAYS), 0);
    }

    #[test]
    fn reminder_kinds_have_distinct_titles() {
        let titles: Vec<_> = [
            ReminderKind::AwaitingMe,
            ReminderKind::Chase,
            ReminderKind::Overdue,
            ReminderKind::Today,
            ReminderKind::Upcoming,
        ]
        .into_iter()
        .map(|k| k.title())
        .collect();
        let mut uniq = titles.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), titles.len(), "五档标题不能撞车");
    }

    #[test]
    fn delegated_tasks_split_into_chase_and_awaiting_me() {
        let now = ts("2026-12-17 10:00");
        let mut mine = todo(1, Some(ts("2026-12-16 09:00")), false);
        mine.owner = "张三".into();
        // 派出去 10 天没回音 → 该催
        mine.hand_log.push(hand::HandEvent {
            at: now - 10 * 86_400,
            kind: hand::HandKind::Handed,
            note: String::new(),
        });
        let mut reported = todo(2, Some(ts("2026-12-16 09:00")), false);
        reported.owner = "李四".into();
        // 对方说做完了 → 哪怕已经逾期，也算「等我验收」而不是「已过期」：
        // 欠的是我，不是他
        reported.hand_log.push(hand::HandEvent {
            at: now - 86_400,
            kind: hand::HandKind::Handed,
            note: String::new(),
        });
        reported.hand_log.push(hand::HandEvent {
            at: now - 3600,
            kind: hand::HandKind::Reported,
            note: "已交付".into(),
        });
        let plain = todo(3, Some(ts("2026-12-16 09:00")), false);
        let todos = vec![mine, reported, plain];

        let got = build_reminders(&todos, now, 10, CHASE_GRACE_DAYS);
        let kinds: Vec<(u64, ReminderKind)> =
            got.iter().map(|r| (r.id, r.kind)).collect();
        assert_eq!(
            kinds,
            vec![(2, ReminderKind::AwaitingMe), (1, ReminderKind::Chase), (3, ReminderKind::Overdue)],
            "顺序应是 等我验收 → 该催了 → 已过期"
        );
        // 侧边栏「等我验收」计数必须和提醒中心同一判定，不能各算各的
        assert_eq!(
            todos
                .iter()
                .filter(|t| SmartList::AwaitingMe.matches(t, now))
                .count(),
            1
        );
    }

    #[test]
    fn awaiting_me_shows_up_even_without_a_due_date() {
        let now = ts("2026-12-17 10:00");
        let mut t = todo(1, None, false);
        t.owner = "张三".into();
        t.hand_log.push(hand::HandEvent {
            at: now - 3600,
            kind: hand::HandKind::Reported,
            note: String::new(),
        });
        // 没填截止的「等我验收」必须还在提醒里——否则它就彻底隐身了
        let got = build_reminders(&[t], now, 10, CHASE_GRACE_DAYS);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].kind, ReminderKind::AwaitingMe);
        assert_eq!(reminder_count(&[todo(1, None, false)], now, CHASE_GRACE_DAYS), 0, "普通无截止任务不该进提醒");
    }

    #[test]
    fn chase_needs_an_owner_and_silence() {
        let now = ts("2026-12-17 10:00");
        let is_chase = |t: Todo| {
            build_reminders(&[t], now, 10, CHASE_GRACE_DAYS)
                .first()
                .is_some_and(|r| r.kind == ReminderKind::Chase)
        };
        // 刚派出去、又没到期 → 不该催
        let mut fresh = todo(1, Some(ts("2026-12-20 09:00")), false);
        fresh.owner = "张三".into();
        fresh.hand_log.push(hand::HandEvent {
            at: now - 86_400,
            kind: hand::HandKind::Handed,
            note: String::new(),
        });
        assert!(!is_chase(fresh.clone()), "才派一天、也没到期，不该催");
        // 同样的任务但派出去 10 天 → 该催
        let mut stale = fresh;
        stale.hand_log[0].at = now - 10 * 86_400;
        assert!(is_chase(stale), "等了一周没回音就该催了");
    }

    #[test]
    fn digest_counts_overdue_awaiting_blocked() {
        let now = ts("2026-12-20 10:00");
        let o = todo(1, Some(ts("2026-12-19 09:00")), false); // 逾期（截止过了今天 00:00）
        let mut a = todo(2, None, false);
        a.owner = "张三".into();
        a.hand_log.push(hand::HandEvent { at: now - 100, kind: hand::HandKind::Reported, note: String::new() });
        let mut b = todo(4, None, false);
        b.deps = vec![3]; // 依赖 3，而 3 未完成 → 阻塞
        let dep = todo(3, None, false);
        let d = digest(&[o, a, b, dep], now);
        assert_eq!(d.overdue, 1, "只有截止真正过了今天的才算逾期");
        assert_eq!(d.awaiting, 1);
        assert_eq!(d.blocked, 1);
    }

    #[test]
    fn digest_ignores_completed_and_trash() {
        let now = ts("2026-12-20 10:00");
        let mut done = todo(1, Some(ts("2026-12-19 09:00")), true);
        done.completed_at = Some(now);
        let mut trashed = todo(2, Some(ts("2026-12-19 09:00")), false);
        trashed.deleted_at = Some(now);
        assert!(digest(&[done, trashed], now).is_empty(), "已完成与回收站都不该进摘要");
    }

    #[test]
    fn blocked_when_a_prerequisite_is_unfinished() {
        let mut t = todo(2, None, false);
        t.deps = vec![1];
        let done: std::collections::HashSet<u64> = [1u64].into_iter().collect();
        assert!(!is_blocked(&t, &done), "前置都完成了就不算阻塞");
        assert!(is_blocked(&t, &Default::default()), "前置没完成就是阻塞");
    }

    #[test]
    fn load_level_boundaries() {
        assert_eq!(load_level(0), LoadLevel::Idle);
        assert_eq!(load_level(1), LoadLevel::Normal);
        assert_eq!(load_level(HEAVY_THRESHOLD - 1), LoadLevel::Normal);
        assert_eq!(load_level(HEAVY_THRESHOLD), LoadLevel::Heavy);
    }

    #[test]
    fn team_load_groups_by_owner_and_sorts_heaviest_first() {
        let now = ts("2026-12-20 10:00");
        let mut todos = Vec::new();
        for i in 0..3u64 {
            let mut t = todo(10 + i, None, false);
            t.owner = "张三".into();
            todos.push(t);
        }
        for i in 0..2u64 {
            todos.push(todo(20 + i, None, false)); // 空 owner = 我自己
        }
        let load = team_load(&todos, now);
        assert_eq!(load.len(), 2);
        assert_eq!(load[0].name, "张三");
        assert_eq!(load[0].open, 3);
        assert_eq!(load[0].level, LoadLevel::Normal);
        assert!(load[1].name.is_empty(), "我自己（空名）应排在负荷相同者的后面");
        assert_eq!(load[1].open, 2);
    }
}
