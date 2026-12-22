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

/// 缩放档位。三档的窗口含义（对应需求 1 / 4 / 5）：
///
/// | 档 | 窗口 | 下层刻度 |
/// |----|------|----------|
/// | 日 | 锚点那**一天** | 24 个小时，宽度自适应容器 |
/// | 周 | 6 个自然周 | 逐日，标「14 / 周一」 |
/// | 月 | 锚点所在的**整个自然月** | 逐日，标「14 / 周一」 |
///
/// 周档和月档都落到「一天一格」，区别只在窗口长度与格宽——这样
/// 「周视图看不出周一周二」「月视图被画成一列一列的月份」两个问题一起解决。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    /// 单日 24 小时
    Day,
    /// 一个自然周（周一~周日），逐日
    Week,
    /// 当月，逐日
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

    /// 日档在容器太窄时的整窗保底宽度，保证 24 格还点得中。
    pub const DAY_MIN_WIDTH: f32 = 720.0;

    /// 周档每天保底格宽：7 × 96 = 672px，比多数窗口的可用宽度还小一点，
    /// 所以窄窗口下会退化成横向滚动而不是把「周一」两个字挤没。
    pub const WEEK_MIN_DAY_W: f32 = 96.0;

    /// 月档每天的上下限。见 [`month_day_width`]。
    pub const MONTH_MIN_DAY_W: f32 = 56.0;
    pub const MONTH_MAX_DAY_W: f32 = 160.0;

    /// 窗口跨度（天数）。月档由 [`window_end`] 按实际月份算。
    pub fn span_days(self) -> i64 {
        match self {
            Zoom::Day => 1,
            Zoom::Week => 7,
            Zoom::Month => 31,
        }
    }

    /// 翻页步长。日档一天一跳，周档整周跳，月档整月跳。
    ///
    /// 周档以前是 21（跳半个 42 天窗口保持上下文）。窗口只有 7 天之后
    /// 「半个窗口」没有意义，直接整周跳，翻页不重不漏。
    pub fn nav_step(self) -> i64 {
        match self {
            Zoom::Day => 1,
            Zoom::Week => 7,
            Zoom::Month => 31,
        }
    }
}

/// 条形标题最多显示多少个字符。
///
/// 视图截断和月档列宽估算**共用这一个常量**——否则「按最长标题定宽」算的是
/// 整条标题的宽度，画出来的却是截断后的，两边对不上就又变成两套定义。
pub const BAR_TITLE_CHARS: usize = 18;

/// 条形标题字号，宽度估算要用同一个值。
pub const BAR_TITLE_FONT: f32 = 11.5;

/// 把字符串按字符数截断（超出补 `…`）。
///
/// 不在 `view` 层复用 `crate::truncate`：`gantt.rs` 要能被 testkit 单独引入，
/// 挂到二进制 crate 的辅助函数上就会断掉。
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

/// 估算一段文字在 `font_size` 下的像素宽度。
///
/// **这是估算，不是排版**：非 ASCII（中日韩与全角标点）按 1em，ASCII 按 0.55em，
/// 不含字距、连字与粗体加成。之所以敢用估算：
/// ① 它只决定「每天那一格多宽」，不影响文字可读性（标题画在条形外部，见 GANTT-05）；
/// ② 上下限兜底，再偏也不会失控；
/// ③ 真实测量要 `window.text_system()`，会把纯函数拉进 GPUI，
///    这套布局就算不上测试了。
///
/// 非 ASCII 的拉丁字母（é 之类）会被算成全角，属于**偏保守的高估**——
/// 宁可格子宽一点，也不要挤。
pub fn estimate_text_width(text: &str, font_size: f32) -> f32 {
    text.chars()
        .map(|c| {
            if c.is_ascii() {
                font_size * 0.55
            } else {
                font_size
            }
        })
        .sum()
}

/// 月档每天多宽。
///
/// 需求：「按每月最长的标题长度自适应」。取当月所有任务标题**截断后**的最宽者，
/// 加固定余量（条形端点 + 左右内边距），再夹到 `[MONTH_MIN_DAY_W, MONTH_MAX_DAY_W]`。
///
/// 下限存在是因为没有标题、或全是短标题时，格子不该窄到又挤回去；
/// 上限存在是因为一条 60 字的长标题不该把整月拉成 5000px。
pub fn month_day_width(titles: &[&str], title_chars: usize) -> f32 {
    let longest = titles
        .iter()
        .map(|t| estimate_text_width(&truncate_chars(t, title_chars), BAR_TITLE_FONT))
        .fold(0.0_f32, f32::max);
    (longest + 26.0).clamp(Zoom::MONTH_MIN_DAY_W, Zoom::MONTH_MAX_DAY_W)
}

/// 某档位的每格像素宽。
///
/// 日档 / 周档按容器铺满（太窄时保底，交给横向滚动）；月档看内容。
pub fn day_width_for(zoom: Zoom, avail_w: f32, titles: &[&str], title_chars: usize) -> f32 {
    match zoom {
        Zoom::Day => avail_w.max(Zoom::DAY_MIN_WIDTH),
        Zoom::Week => (avail_w / Zoom::Week.span_days() as f32).max(Zoom::WEEK_MIN_DAY_W),
        Zoom::Month => month_day_width(titles, title_chars),
    }
}

/// 滚轮走一格后的新值。
///
/// `notches` 的**符号**决定方向（正数 → 值增大），幅度一律忽略：
/// 一次滚轮事件 = 一个值。这是刻意选的，理由有两条——
/// ① Windows 一格默认送 3 行，按幅度换算会让轻点一格就跳 3 个小时；
/// ② 快速拨动本来就会产生很多次事件，速度自然上得去，不需要靠幅度补。
///
/// 至于「向上还是向下滚算正」由视图决定，不在这里断言——实测 GPUI 在
/// 向下滚时给出负 y，于是本应用是「下滚 = 往前调」，与 Windows 原生时间
/// 微调控件一致（见 `view::detail::wheel_column` 里的注释）。
///
/// 到边界**环绕**（23 → 0、0 → 23），因为时和分本来就是环形的，
/// 钳在两端反而更难用。
///
/// 抽成纯函数是有原因的：这台机器的合成输入能不能把滚轮事件送进浮层，
/// 我没法先验保证（本仓库已经栽过 overlay 层收不到全局键盘绑定那次，
/// 见 IMPLEMENTATION-NOTES §4.23）。逻辑本身可测，界面只负责把 delta 递进来——
/// 万一滚不动，也能确定是输入通道的问题而不是算错。
pub fn wheel_step(current: u32, count: u32, notches: f32) -> u32 {
    if count == 0 {
        return 0;
    }
    if notches == 0.0 {
        return current;
    }
    let n = count as i64;
    let step: i64 = if notches > 0.0 { 1 } else { -1 };
    ((((current as i64 + step) % n) + n) % n) as u32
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

/// 窗口结束日（含）。
///
/// 月档是「锚点所在的整个自然月」，不是往后 12 个月——需求 5 要的
/// 「当前月 30 天这种」就是这个意思。
pub fn window_end(start: NaiveDate, zoom: Zoom) -> NaiveDate {
    match zoom {
        Zoom::Day => start,
        Zoom::Week => start + Duration::days(Zoom::Week.span_days() - 1),
        Zoom::Month => {
            start + Duration::days(days_in_month(start.year(), start.month()) - 1)
        }
    }
}

/// 拖拽提交后紧随而来的那次 click 是否该被吃掉。
///
/// GPUI 在鼠标抬起时会先派发 MouseUp（我们在那里提交改期），紧接着再派发
/// 元素自己的 `on_click`。于是「拖一下」在事件层面等于「拖一下 + 白送一次点击」，
/// 不区分就会让改时间顺带触发选中 / 跳转（GANTT-33 的由来）。
///
/// 只认「同一个任务」，避免拖完 A 之后去点 B 时把 B 的正常点击也吞掉。
pub fn swallow_bar_click(moved: Option<u64>, clicked: u64) -> bool {
    moved == Some(clicked)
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
///
/// 日档一格 = 一小时（`hour` 有值，`date` 是那一天）；周 / 月档一格 = 一天
/// （`hour` 为 `None`，`sub` 是「周一」这样的星期名）。
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// 该刻度起始日
    pub date: NaiveDate,
    /// 日档的小时（0–23）；其余档为 None
    pub hour: Option<u32>,
    /// 主文本：日＝「09:00」，周 / 月＝「14」
    pub label: String,
    /// 次要文本：周 / 月＝「周一」，日＝空
    pub sub: String,
    /// 是否周末（逐日档才有意义）
    pub is_weekend: bool,
    /// 左边距（像素）
    pub x: f32,
    /// 宽度（像素）
    pub width: f32,
}

/// 表头上层的分组单元格（年 / 月，或日档的那一整条日期）。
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
    /// 条形取色用的标签色（任务第一个有定义颜色的标签）；0 = 无标签，视图回落品牌蓝。
    pub tag_color: u32,
    /// 任务标题
    pub title: String,
}

/// 时间窗口、两层表头与今天 / 当前时刻红线。
#[derive(Debug, Clone)]
pub struct Timeline {
    pub start: NaiveDate,
    /// 窗口结束日（含）
    pub end: NaiveDate,
    pub zoom: Zoom,
    /// 窗口总天数（含首尾）
    pub days: i64,
    /// 每格（一天）多少像素。日档 = 容器宽度（铺满 24 小时）。
    pub px_per_day: f32,
    /// 上层分组
    pub top: Vec<HeadCell>,
    /// 下层刻度
    pub bottom: Vec<Tick>,
    /// 红线左边距。日档落在「当前时刻」，其余档落在今天 00:00；
    /// 那一天不在窗口内时为 None。
    pub today_x: Option<f32>,
}

impl Timeline {
    /// 同 [`Timeline::new`]，但月档会用 `titles` 决定列宽。视图走这个。
    pub fn new_with_titles(
        anchor: NaiveDate,
        zoom: Zoom,
        avail_w: f32,
        titles: &[&str],
        title_chars: usize,
    ) -> Timeline {
        Timeline::with_titles(anchor, zoom, avail_w, Local::now().timestamp(), titles, title_chars)
    }

    /// 以 `anchor` 所在日期构建窗口（自动对齐刻度边界）。
    ///
    /// `avail_w` 是时间轴可用像素宽。日档与周档要按它铺满，否则要么横向拖不到头、
    /// 要么在宽窗口下留一大片空白。月档不看它，看内容（见 [`with_titles`]）。
    ///
    /// 视图用的是 [`Timeline::new_with_titles`]；这两个不带 titles 的入口
    /// 只服务于「不关心列宽」的测试，所以在二进制里是 dead code。
    #[allow(dead_code)]
    pub fn new(anchor: NaiveDate, zoom: Zoom, avail_w: f32) -> Timeline {
        Timeline::at(anchor, zoom, avail_w, Local::now().timestamp())
    }

    /// 同 [`Timeline::new`]，但把「现在」也交进来，便于单测断言红线位置。
    #[allow(dead_code)]
    pub fn at(anchor: NaiveDate, zoom: Zoom, avail_w: f32, now: i64) -> Timeline {
        Timeline::with_titles(anchor, zoom, avail_w, now, &[], BAR_TITLE_CHARS)
    }

    /// 完整版：月档用 `titles` 里最长的标题决定列宽。
    ///
    /// 拆成两个入口是为了让「不带内容也能建窗口」这条路径保持可测——
    /// 大量单测只关心刻度对齐，不该被迫编一组假标题。
    pub fn with_titles(
        anchor: NaiveDate,
        zoom: Zoom,
        avail_w: f32,
        now: i64,
        titles: &[&str],
        title_chars: usize,
    ) -> Timeline {
        let start = align_start(anchor, zoom);
        let end = window_end(start, zoom);
        let days = (end - start).num_days() + 1;
        let px_per_day = day_width_for(zoom, avail_w, titles, title_chars);
        let bottom = build_ticks(start, end, zoom, px_per_day);
        let top = build_head_groups(&bottom, zoom, days as f32 * px_per_day);
        let now_dt = DateTime::from_timestamp(now, 0)
            .map(|d| d.with_timezone(&Local))
            .unwrap_or_else(|| Local::now());
        let today = now_dt.date_naive();
        let today_x = if today >= start && today <= end {
            Some(match zoom {
                // 日档：红线就是「现在几点」，需求 1 里的当前时间位置标识
                Zoom::Day => ts_to_x(now_dt.timestamp(), start, zoom, px_per_day),
                _ => (today - start).num_days() as f32 * px_per_day,
            })
        } else {
            None
        };

        Timeline {
            start,
            end,
            zoom,
            days,
            px_per_day,
            top,
            bottom,
            today_x,
        }
    }

    /// 时间轴总宽度（像素）。
    pub fn total_width(&self) -> f32 {
        self.days as f32 * self.px_per_day
    }

    /// 把日期换算成像素位置。
    pub fn x_of(&self, date: NaiveDate) -> f32 {
        date_to_x(date, self.start, self.px_per_day)
    }

    /// 时间戳 → 像素。日档精确到小时，其余档吸附到当天起点。
    pub fn x_of_ts(&self, ts: i64) -> f32 {
        ts_to_x(ts, self.start, self.zoom, self.px_per_day)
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

/// 把日期换算成相对窗口起点的像素位置。逐日档同一公式。
pub fn date_to_x(date: NaiveDate, start: NaiveDate, px_per_day: f32) -> f32 {
    (date - start).num_days() as f32 * px_per_day
}

/// 时间戳 → 像素。日档精确到小时，周 / 月档吸附到整天。
pub fn ts_to_x(
    ts: i64,
    start: NaiveDate,
    zoom: Zoom,
    px_per_day: f32,
) -> f32 {
    let Some(dt) = DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local)) else {
        return 0.0;
    };
    ts_to_x_for(dt.date_naive(), dt.hour(), dt.minute(), start, zoom, px_per_day)
}

fn ts_to_x_for(
    date: NaiveDate,
    hour: u32,
    minute: u32,
    start: NaiveDate,
    zoom: Zoom,
    px_per_day: f32,
) -> f32 {
    let day_x = (date - start).num_days() as f32 * px_per_day;
    match zoom {
        Zoom::Day => {
            day_x + (hour.min(23) as f32 + minute.min(59) as f32 / 60.0) * hour_width(px_per_day)
        }
        _ => day_x,
    }
}

/// 日档里一个小时占多少像素（一天 24 格）。
pub fn hour_width(px_per_day: f32) -> f32 {
    px_per_day / 24.0
}

/// 拖影像素位移 → 时间位移（秒）。
///
/// 日档吸附到整小时，周 / 月档吸附到整天。用「秒」而不是「天」做单位，
/// 是为了让日档也能拖——按天算的话拖满一格才 1 天、不到一格永远是 0。
pub fn drag_delta_secs(delta_px: f32, zoom: Zoom, px_per_day: f32) -> i64 {
    match zoom {
        Zoom::Day => (delta_px / hour_width(px_per_day)).round() as i64 * 3600,
        _ => (delta_px / px_per_day).round() as i64 * 86_400,
    }
}

/// 拖拽预览的像素位移。日档按小时，其余按天。
pub fn drag_preview_x(delta_secs: i64, zoom: Zoom, px_per_day: f32) -> f32 {
    match zoom {
        Zoom::Day => delta_secs as f32 / 3600.0 * hour_width(px_per_day),
        _ => delta_secs as f32 / 86_400.0 * px_per_day,
    }
}

/// 一根条形至少要多宽才算「看得见、点得中」。
pub fn min_bar_w(zoom: Zoom, px_per_day: f32) -> f32 {
    match zoom {
        Zoom::Day => hour_width(px_per_day),
        _ => px_per_day,
    }
}

/// 像素位移换算成整天位移。
#[allow(dead_code)]
pub fn px_to_day_delta(delta_px: f32, px_per_day: f32) -> i64 {
    (delta_px / px_per_day).round() as i64
}

/// 生成下层刻度。
pub fn build_ticks(
    start: NaiveDate,
    end: NaiveDate,
    zoom: Zoom,
    px_per_day: f32,
) -> Vec<Tick> {
    let mut ticks = Vec::new();
    match zoom {
        // 日档：单日 24 小时，每格一小时
        Zoom::Day => {
            let hw = hour_width(px_per_day);
            for h in 0..24u32 {
                ticks.push(Tick {
                    x: h as f32 * hw,
                    width: hw,
                    date: start,
                    hour: Some(h),
                    label: format!("{h:02}"),
                    sub: String::new(),
                    is_weekend: false,
                });
            }
        }
        // 周 / 月档：逐日一格，主文本是日号、副文本是星期（需求 4）
        Zoom::Week | Zoom::Month => {
            let mut d = start;
            while d <= end {
                let wd = d.weekday();
                ticks.push(Tick {
                    x: date_to_x(d, start, px_per_day),
                    width: px_per_day,
                    date: d,
                    hour: None,
                    label: format!("{}", d.day()),
                    sub: weekday_label(wd).to_string(),
                    is_weekend: wd == Weekday::Sat || wd == Weekday::Sun,
                });
                d += Duration::days(1);
            }
        }
    }
    ticks
}

/// 由下层刻度聚合成上层分组。
///
/// 日档只有一格「12月19日 周五」；周 / 月档按自然月分组。
pub fn build_head_groups(bottom: &[Tick], zoom: Zoom, total_w: f32) -> Vec<HeadCell> {
    if zoom == Zoom::Day {
        return match bottom.first() {
            Some(t) => vec![HeadCell {
                label: format!(
                    "{}月{}日 {} · 24 小时",
                    t.date.month(),
                    t.date.day(),
                    weekday_label(t.date.weekday())
                ),
                x: 0.0,
                width: total_w,
            }],
            None => Vec::new(),
        };
    }
    let mut groups: Vec<HeadCell> = Vec::new();
    for t in bottom {
        let label = format!("{}年{}月", t.date.year(), t.date.month());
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

/// 单字星期名，给月历表头这种一格只有几十字符宽的地方用。
pub fn weekday_label_cn(wd: Weekday) -> &'static str {
    match wd {
        Weekday::Mon => "一",
        Weekday::Tue => "二",
        Weekday::Wed => "三",
        Weekday::Thu => "四",
        Weekday::Fri => "五",
        Weekday::Sat => "六",
        Weekday::Sun => "日",
    }
}

/// 把任务换算成条形。只保留与时间窗口有交集的任务。
///
/// 日档按**实际时刻**裁剪到那一天（00:00–24:00），所以「今天 09:00–17:00」
/// 就是一段 8 小时的条，而不是占满一整格；周 / 月档仍按整天覆盖。
pub fn build_bars(todos: &[&Todo], timeline: &Timeline) -> Vec<Bar> {
    let pxd = timeline.px_per_day;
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

        let (x0, width) = match timeline.zoom {
            Zoom::Day => {
                // 只画落在这一天内的那一段：两端都夹到当天 00:00 / 24:00
                let lo = day_span_start(timeline.start);
                let hi = day_span_end(timeline.start);
                let s = t.start_at.unwrap_or(due_ts - 3600).max(lo);
                let e = due_ts.min(hi).max(s + 1);
                let x0 = timeline.x_of_ts(s);
                let x1 = timeline.x_of_ts(e);
                (x0, (x1 - x0).max(hour_width(pxd) * 0.5))
            }
            _ => {
                let clamped_start = start_date.max(timeline.start);
                let clamped_end = due.min(timeline.end);
                let x0 = timeline.x_of(clamped_start);
                // 条形覆盖 [开始日, 截止日] 整天，右端要补上一天的宽度
                let span = (clamped_end - clamped_start).num_days() as f32 + 1.0;
                (x0, (span * pxd).max(pxd.min(8.0) + 4.0))
            }
        };

        bars.push(Bar {
            todo_id: t.id,
            x: x0,
            width,
            progress: t.progress(),
            overdue: t.is_overdue(),
            completed: t.completed,
            priority: t.priority,
            tag_color: 0,
            title: t.title.clone(),
        });
    }
    bars
}

/// 在日期上加减 n 个自然月（可为负），日份超出时截到该月末。
pub fn add_months_signed(date: NaiveDate, n: i32) -> NaiveDate {
    let total = (date.year() as i64) * 12 + (date.month0() as i64) + n as i64;
    let year = total.div_euclid(12) as i32;
    let month = total.rem_euclid(12) as u32 + 1;
    let day = date.day().min(days_in_month(year, month) as u32);
    NaiveDate::from_ymd_opt(year, month, day).unwrap_or(date)
}

/// 界面列宽。放在这里是因为日档要把时间轴铺满，需要事先算出可用宽度，
/// 而这个宽度取决于图标栏 / 侧边栏 / 任务树各占多少——一处定义，三处引用。
pub const RAIL_W: f32 = 72.0;
pub const SIDEBAR_W: f32 = 216.0;
pub const TREE_W: f32 = 260.0;
/// 纵向滚动条与内边距的预留。
pub const CHROME_W: f32 = 28.0;

/// 时间轴可用的像素宽：窗口宽 − 图标栏 −（侧边栏）− 任务树 − 滚动条与内边距。
///
/// 布局是 flex，渲染前拿不到真实宽度，所以按已知列宽推算。宁可略窄也不要偏宽，
/// 偏宽会凭空多出横向滚动。
pub fn timeline_avail_w(window_w: f32, sidebar_open: bool) -> f32 {
    let used = RAIL_W + TREE_W + CHROME_W + if sidebar_open { SIDEBAR_W } else { 0.0 };
    (window_w - used).max(Zoom::DAY_MIN_WIDTH)
}

/// 把时间戳的「时刻」设成指定的时:分，日期不变。
///
/// 需求 3：点完日期还要能定到小时和分钟，否则只能选到天。
pub fn set_clock(ts: i64, hour: u32, minute: u32) -> Option<i64> {
    let dt = DateTime::from_timestamp(ts, 0)?.with_timezone(&Local);
    let naive = dt.date_naive().and_hms_opt(hour.min(23), minute.min(59), 0)?;
    Local.from_local_datetime(&naive).earliest().map(|d| d.timestamp())
}

/// 在当前时刻上加减小时 / 分钟，钳制在当天 00:00–23:59，不跨天。
///
/// 钳而不绕：用户点「−」把 00:30 再减一小时，得到的还是 00:00，
/// 而不是悄悄跳到昨天——那会让日期莫名其妙变了。
pub fn nudge_clock(ts: i64, delta_hours: i32, delta_minutes: i32) -> Option<i64> {
    let dt = DateTime::from_timestamp(ts, 0)?.with_timezone(&Local);
    let mins = (dt.hour() as i32) * 60
        + dt.minute() as i32
        + delta_hours * 60
        + delta_minutes;
    let clamped = mins.clamp(0, 23 * 60 + 59);
    set_clock(ts, (clamped / 60) as u32, (clamped % 60) as u32)
}

/// 某天的 00:00 时间戳（本地时区）。
pub fn day_span_start(date: NaiveDate) -> i64 {
    let naive = date.and_hms_opt(0, 0, 0).unwrap();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|d| d.timestamp())
        .unwrap_or(0)
}

/// 某天的 24:00 时间戳（即次日 00:00）。
pub fn day_span_end(date: NaiveDate) -> i64 {
    day_span_start(date + Duration::days(1))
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
    /// 只看某个负责人；`None` = 不限。
    ///
    /// 和 `list_ids` 一样，只能由侧边栏的负责人分组写入，筛选行不提供入口。
    pub owner: Option<String>,
}

impl Default for GanttFilter {
    fn default() -> Self {
        Self {
            hide_completed: true,
            only_overdue: false,
            priorities: ALL_PRIORITIES,
            list_ids: Vec::new(),
            tags: Vec::new(),
            owner: None,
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

    /// 负责人匹配。空字符串代表「我自己」这一档，不能当成「不限」。
    ///
    /// 判定本身住在 `model::owner_matches`，这里只是把字段拆开传过去，
    /// 好让侧边栏的清单 / 标签计数和筛选器共用同一份定义。
    pub fn accepts_owner(&self, owner: &str) -> bool {
        crate::model::owner_matches(owner, self.owner.as_deref())
    }

    /// 标签为空集合时表示不限；否则任务需命中其中任意一个。
    pub fn accepts_tag(&self, tags_on_task: &[String]) -> bool {
        self.tags.is_empty() || self.tags.iter().any(|t| tags_on_task.contains(t))
    }

    /// 筛选行是否处于出厂状态（决定「重置」要不要出现）。
    ///
    /// **不含 `list_ids` 和 `owner`**：这两项由侧边栏驱动（阶段 D），「重置」清不掉它们，
    /// 算进来就会出现「按钮亮着、点了没变化」。
    pub fn is_default(&self) -> bool {
        self.hide_completed
            && !self.only_overdue
            && self.priorities == ALL_PRIORITIES
            && self.tags.is_empty()
    }

    /// 当前是否被侧边栏收窄过（清单或负责人）。
    ///
    /// 日历和统计要据此在界面上写明范围——数字变了却不说是按什么算的，等于让人猜。
    pub fn is_scoped(&self) -> bool {
        !self.list_ids.is_empty() || self.owner.is_some()
    }

    /// 把当前范围写成一句人话，例如「只统计「工作」·「张三」」。
    ///
    /// 收在一个地方生成，免得日历、统计、甘特图各自拼一套措辞。
    pub fn scope_note(&self, lists: &[crate::model::TaskList]) -> Option<String> {
        if !self.is_scoped() {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        if !self.list_ids.is_empty() {
            if self.list_ids.len() == 1 {
                let name = lists
                    .iter()
                    .find(|l| l.id == self.list_ids[0])
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| format!("清单 {}", self.list_ids[0]));
                parts.push(format!("「{name}」"));
            } else {
                parts.push(format!("{} 个清单", self.list_ids.len()));
            }
        }
        if let Some(o) = self.owner.as_deref() {
            parts.push(format!("负责人「{}」", if o.is_empty() { "我" } else { o }));
        }
        Some(parts.join(" · "))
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
        .filter(|t| !t.is_deleted())
        .filter(|t| !(f.hide_completed && t.completed))
        .filter(|t| !f.only_overdue || is_overdue_at(t, now))
        .filter(|t| f.accepts_priority(t.priority))
        .filter(|t| f.accepts_list(t.list_id))
        .filter(|t| f.accepts_tag(&t.tags))
        .filter(|t| f.accepts_owner(&t.owner))
        .collect()
}

/// 只按侧边栏的范围（清单 + 负责人）收窄，**不**动已完成 / 优先级 / 标签。
///
/// 日历和统计用它而不是 [`filter_todos`]：这两处要保留已完成的任务
/// （完成率、月历里的「✓ 某任务」都依赖它们），直接套甘特图筛选器会把它们滤掉，
/// 完成率会被算成 100%。
pub fn scoped_todos<'a>(todos: &'a [Todo], f: &GanttFilter) -> Vec<&'a Todo> {
    todos
        .iter()
        .filter(|t| !t.is_deleted())
        .filter(|t| f.accepts_list(t.list_id))
        .filter(|t| f.accepts_owner(&t.owner))
        .collect()
}

/// `anchor` 所在月份里有多少个带截止日期的任务。
///
/// 日历视图（阶段 F）要给每个格子计数，占位页也先用它报个数。
/// 只看月份，不看是否完成——月历的职责是「摆出来」，不是「筛掉」。
pub fn dated_in_month<'a>(
    todos: impl IntoIterator<Item = &'a Todo>,
    anchor: NaiveDate,
) -> usize {
    let (y, m) = (anchor.year(), anchor.month());
    todos
        .into_iter()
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

/// 某一天要显示在月历格子里的任务：有截止日期、落在这一天，按截止时刻升序。
///
/// 已完成的任务也留在格子里（划掉显示），因为月历的职责是「这天排了什么」，
/// 不是「这天还剩什么」。
pub fn day_tasks<'a>(
    todos: impl IntoIterator<Item = &'a Todo>,
    day: NaiveDate,
) -> Vec<&'a Todo> {
    let mut picked: Vec<&Todo> = todos
        .into_iter()
        .filter(|t| t.due_at.is_some_and(|ts| date_of_ts(ts) == day))
        .collect();
    picked.sort_by_key(|t| (t.due_at.unwrap_or(0), t.id));
    picked
}

/// 月历每格最多摆几条，多出来的折成「+N」。
///
/// 格子高度有限，不截断的话月末那几周会被长任务列表撑得整页滚动。
pub const CELL_MAX_TASKS: usize = 3;

/// 格子里放不下的条数。
pub fn day_overflow(count: usize, max: usize) -> usize {
    count.saturating_sub(max)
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

/// 时间偏移（秒），保留原有的时:分。
fn shift_secs(ts: i64, secs: i64) -> Option<i64> {
    let dt = DateTime::from_timestamp(ts, 0)?.with_timezone(&Local);
    Some((dt + Duration::seconds(secs)).timestamp())
}

/// 计算拖拽后的新时间。返回 `None` 表示应当忽略这次拖动。
///
/// 规则（已确认的产品决策）：
/// - 已完成任务不允许改期，避免误改历史记录；
/// - 位移单位由档位决定：日档整小时、周 / 月档整天（见 [`drag_delta_secs`]）；
/// - 最小工期 1 天：拉伸时截止不得早于开始；
/// - 没有开始时间的任务：平移只改截止；只有拖左边缘才会创建开始时间
///   （默认取截止前一天再偏移）。
///
/// 返回 `(新的 start_at, 新的 due_at)`。
pub fn apply_drag(todo: &Todo, mode: DragMode, delta_secs: i64) -> Option<(Option<i64>, i64)> {
    if todo.completed || delta_secs == 0 {
        return None;
    }
    let due = todo.due_at?;
    let a_day = 86_400;

    match mode {
        DragMode::Move => {
            let new_due = shift_secs(due, delta_secs)?;
            let new_start = todo.start_at.and_then(|s| shift_secs(s, delta_secs));
            Some((new_start, new_due))
        }
        DragMode::ResizeEnd => {
            let mut new_due = shift_secs(due, delta_secs)?;
            if let Some(s) = todo.start_at {
                // 截止不得早于开始，同一天算最小工期
                if date_of_ts(new_due) < date_of_ts(s) {
                    new_due = s;
                }
            }
            Some((todo.start_at, new_due))
        }
        DragMode::ResizeStart => {
            // 无开始时间时，先按「截止前一天」造一个，再应用偏移
            let base = match todo.start_at {
                Some(s) => s,
                None => shift_secs(due, -a_day)?,
            };
            let mut new_start = shift_secs(base, delta_secs)?;
            if date_of_ts(new_start) > date_of_ts(due) {
                new_start = due;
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
    use crate::model::{INBOX_LIST_ID, Priority, TaskList};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// 拖拽位移的单位换算：`apply_drag` 收的是秒，测试里按天写更直观。
    fn days(n: i64) -> i64 {
        n * 86_400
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
    fn date_to_x_uses_the_shared_formula() {
        // 逐日档都是「天数 × 每格像素」，不存在 /7 /30 近似
        let start = d(2026, 12, 1);
        for pxd in [26.0, 34.0, 720.0] {
            let x = date_to_x(d(2026, 12, 11), start, pxd);
            assert!(
                (x - 10.0 * pxd).abs() < 1e-4,
                "{pxd}px/格 档换算应为天数×每格像素"
            );
        }
        assert_eq!(date_to_x(start, start, 26.0), 0.0);
    }

    #[test]
    fn date_to_x_is_monotonic() {
        let start = d(2026, 12, 1);
        let a = date_to_x(d(2026, 12, 5), start, 26.0);
        let b = date_to_x(d(2026, 12, 10), start, 26.0);
        assert!(b > a, "日期越靠后像素位置越大");
    }

    #[test]
    fn drag_delta_snaps_to_the_zoom_unit() {
        // 周档 26px/天：不到半格算 0 天，过半格算 1 天
        assert_eq!(drag_delta_secs(10.0, Zoom::Week, 26.0), 0);
        assert_eq!(drag_delta_secs(14.0, Zoom::Week, 26.0), 86_400);
        assert_eq!(drag_delta_secs(-27.0, Zoom::Week, 26.0), -86_400);
        // 日档 720px/天 = 30px/小时：拖 30px 就是一小时，拖整天在日档里毫无意义
        assert_eq!(drag_delta_secs(30.0, Zoom::Day, 720.0), 3600);
        assert_eq!(drag_delta_secs(44.0, Zoom::Day, 720.0), 3600);
        assert_eq!(drag_delta_secs(14.0, Zoom::Day, 720.0), 0);
        assert_eq!(drag_delta_secs(-61.0, Zoom::Day, 720.0), -7200);
    }

    #[test]
    fn day_window_is_one_day_split_into_24_hours() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day, 720.0);
        assert_eq!(tl.start, d(2026, 12, 17));
        assert_eq!(tl.end, d(2026, 12, 17), "日档窗口就是那一天");
        assert_eq!(tl.days, 1);
        assert_eq!(tl.bottom.len(), 24, "日档应有 24 个小时刻度");
        assert_eq!(tl.bottom[0].hour, Some(0));
        assert_eq!(tl.bottom[9].hour, Some(9));
        assert_eq!(tl.bottom[23].hour, Some(23));
        assert_eq!(tl.bottom[0].label, "00");
        assert_eq!(tl.bottom[9].label, "09");
        // 每格等宽，且铺满整个可用宽度
        assert!((tl.bottom[0].width - 30.0).abs() < 1e-3);
        assert!((tl.total_width() - 720.0).abs() < 1e-3);
        assert_eq!(tl.top.len(), 1, "日档上层就是那一天本身");
        assert!(tl.top[0].label.contains("24 小时"));
    }

    #[test]
    fn day_axis_widens_with_the_container_instead_of_staying_fixed() {
        // 需求 1：24 小时要铺满可用宽度，不能留一大片空白
        let narrow = Timeline::new(d(2026, 12, 17), Zoom::Day, 720.0);
        let wide = Timeline::new(d(2026, 12, 17), Zoom::Day, 1200.0);
        assert!(wide.px_per_day > narrow.px_per_day);
        assert!((wide.total_width() - 1200.0).abs() < 1e-3);
        // 容器太窄时保底，交给横向滚动，而不是把小时格压到点不中
        let tiny = Timeline::new(d(2026, 12, 17), Zoom::Day, 100.0);
        assert!((tiny.px_per_day - Zoom::DAY_MIN_WIDTH).abs() < 1e-3);
    }

    #[test]
    fn week_window_is_one_natural_week_of_daily_ticks() {
        // 需求：周档就是「一屏 7 天」。这里曾经是 42 天（六周），
        // 按钮写着「周」画的却是六周，属于实现和命名不符。
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 400.0);
        assert_eq!(tl.start, d(2026, 12, 14), "周档起点应对齐到周一");
        assert_eq!(tl.end, d(2026, 12, 20), "周档终点应是同一周的周日");
        assert_eq!(tl.days, 7);
        assert_eq!(tl.bottom.len(), 7, "逐日刻度，才能标出周一周二");
        assert_eq!(tl.bottom[0].sub, "周一");
        assert_eq!(tl.bottom[5].sub, "周六");
        assert_eq!(tl.bottom[6].sub, "周日");
        assert!(tl.bottom[5].is_weekend && tl.bottom[6].is_weekend);
        assert!(!tl.bottom[0].is_weekend);
        assert_eq!(tl.bottom[0].label, "14");
    }

    #[test]
    fn week_width_fills_the_container_and_keeps_a_floor() {
        // 7 天要铺满可用宽度，不能像旧的 30px 那样只占一小条
        let wide = Timeline::new(d(2026, 12, 17), Zoom::Week, 1400.0);
        assert!((wide.px_per_day - 200.0).abs() < 1e-3, "1400 / 7 = 200");
        // 容器太窄时保底，多出来的交给横向滚动，而不是把「周一」挤没
        let narrow = Timeline::new(d(2026, 12, 17), Zoom::Week, 200.0);
        assert!(
            (narrow.px_per_day - Zoom::WEEK_MIN_DAY_W).abs() < 1e-3,
            "窄窗口应落到保底格宽，实际 {}",
            narrow.px_per_day
        );
        assert!(narrow.total_width() > 200.0, "保底后应超出容器，交给滚动");
    }

    #[test]
    fn week_nav_steps_whole_weeks_without_gaps() {
        // 步长 7：连续翻页不重不漏。旧的 21 是「跳半个 42 天窗口」，
        // 窗口只有 7 天之后没有半个窗口可言。
        let mut cursor = d(2026, 12, 17);
        let mut starts = Vec::new();
        for _ in 0..4 {
            let tl = Timeline::new(cursor, Zoom::Week, 900.0);
            starts.push(tl.start);
            cursor = tl.end + Duration::days(1);
        }
        assert_eq!(
            starts,
            vec![d(2026, 12, 14), d(2026, 12, 21), d(2026, 12, 28), d(2027, 1, 4)],
            "每次翻页应正好前进 7 天"
        );
    }

    #[test]
    fn month_day_width_follows_the_longest_title() {
        // 需求：月档「按每月最长的标题长度自适应」
        let short = month_day_width(&["开会", "买菜"], BAR_TITLE_CHARS);
        let long = month_day_width(&["开会", "和下级对齐新版首页视觉规范细节"], BAR_TITLE_CHARS);
        assert!(
            long > short,
            "长标题应把列撑宽：short={short} long={long}"
        );
        // 空标题 / 无任务时落到下限，而不是窄到没法看
        assert!(
            (month_day_width(&[], BAR_TITLE_CHARS) - Zoom::MONTH_MIN_DAY_W).abs() < 1e-3,
            "没有标题时用下限"
        );
        // 上限：一条超长标题不能把整月拉成几千米宽
        let huge = month_day_width(&["一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十"], BAR_TITLE_CHARS);
        assert!(
            (huge - Zoom::MONTH_MAX_DAY_W).abs() < 1e-3,
            "超长标题应被夹到上限，实际 {huge}"
        );
    }

    #[test]
    fn month_day_width_uses_the_truncated_title() {
        // 画出来的是截断后的标题（GANTT-05 与 BAR_TITLE_CHARS），
        // 估算却按整条标题算的话，列会被撑得比实际需要宽
        let full = "一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十";
        let capped = "一二三四五六七八九十一二三四五六七八九十"; // 正好 BAR_TITLE_CHARS 个字
        assert_eq!(
            month_day_width(&[full], BAR_TITLE_CHARS),
            month_day_width(&[capped], BAR_TITLE_CHARS),
            "超过 BAR_TITLE_CHARS 的部分不该再影响列宽"
        );
    }

    #[test]
    fn text_width_estimate_distinguishes_fullwidth_from_halfwidth() {
        let f = 11.5;
        // 6 个全角 = 6em；12 个 ASCII = 6.6em。字符数不同但宽度接近，
        // 真正要验的是「全角按 1em、半角按 0.55em」这个比例关系
        let cjk = estimate_text_width("十个汉字测试", f);
        assert!(
            (cjk - 6.0 * f).abs() < 1e-3,
            "6 个全角字符应是 6em，实际 {cjk}"
        );
        let ascii = estimate_text_width("abcdefghijkl", f);
        assert!(
            (ascii - 12.0 * f * 0.55).abs() < 1e-3,
            "12 个 ASCII 应是 6.6em，实际 {ascii}"
        );
        // 同样 6 个字符，全角应明显宽于半角
        let six_ascii = estimate_text_width("abcdef", f);
        assert!(
            cjk > six_ascii,
            "6 个全角（{cjk}）应比 6 个半角（{six_ascii}）宽"
        );
        // 混排：1 全角 + 2 半角
        let mixed = estimate_text_width("ab日", f);
        assert!(
            (mixed - (f + 2.0 * f * 0.55)).abs() < 1e-3,
            "混排应按字符逐个加权，实际 {mixed}"
        );
        // 空串是 0，不能是负数或 NaN
        assert_eq!(estimate_text_width("", f), 0.0);
    }

    #[test]
    fn wheel_wraps_at_both_ends() {
        // 时：23 向下滚一格回到 0
        assert_eq!(wheel_step(23, 24, 1.0), 0, "向下越界应环绕到 0");
        assert_eq!(wheel_step(0, 24, -1.0), 23, "向上越界应环绕到最大");
        // 分同理
        assert_eq!(wheel_step(59, 60, 1.0), 0);
        assert_eq!(wheel_step(0, 60, -1.0), 59);
        // 中间正常走
        assert_eq!(wheel_step(9, 24, 1.0), 10);
        assert_eq!(wheel_step(9, 24, -1.0), 8);
    }

    #[test]
    fn wheel_ignores_magnitude_and_moves_one_step_per_event() {
        // 一次事件 = 一个值。Windows 一格默认送 3 行，按幅度换算会一次跳 3 个小时，
        // 那是最容易被用户骂成「不受控」的行为。
        assert_eq!(wheel_step(10, 24, 1.0), 11);
        assert_eq!(wheel_step(10, 24, 3.0), 11, "Windows 一格的 3 行也只能走一格");
        assert_eq!(wheel_step(10, 24, 999.0), 11, "幅度一律忽略");
        assert_eq!(wheel_step(10, 24, -0.0001), 9, "极小负值也只走一格");
        assert_eq!(wheel_step(10, 24, 0.0), 10, "完全没动就不该改");
    }

    #[test]
    fn wheel_is_degenerate_safe() {
        // count = 0 不能除零 panic；count = 1 时永远停在 0
        assert_eq!(wheel_step(5, 0, 1.0), 0);
        assert_eq!(wheel_step(0, 1, 7.0), 0);
        // 巨大的 delta 不溢出（幅度被忽略，只取方向）
        assert_eq!(wheel_step(1, 24, f32::MAX), 2);
        assert_eq!(wheel_step(1, 24, f32::MIN), 0);
    }

    #[test]
    fn drag_followup_click_is_swallowed_only_for_the_same_bar() {
        // 拖完 A 抬手会补发一次 A 的 click → 必须吃掉，否则改时间顺带跳转
        assert!(swallow_bar_click(Some(7), 7));
        // 没拖过就是普通点击，不能吞
        assert!(!swallow_bar_click(None, 7));
        // 拖完 A 之后去点 B，B 的点击必须正常生效
        assert!(
            !swallow_bar_click(Some(7), 8),
            "只认同一个任务，别把后续别的点击一起吞掉"
        );
    }

    #[test]
    fn month_window_is_the_calendar_month_not_a_year_of_cells() {
        // 需求 5：月档是「当前月 30 天这种」，不是一月、二月一格
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Month, 400.0);
        assert_eq!(tl.start, d(2026, 12, 1));
        assert_eq!(tl.end, d(2026, 12, 31));
        assert_eq!(tl.days, 31);
        assert_eq!(tl.bottom.len(), 31);
        assert_eq!(tl.bottom[0].label, "1");
        assert_eq!(tl.bottom[30].label, "31");
        assert_eq!(tl.top.len(), 1, "整月只落在一个自然月里");
        assert_eq!(tl.top[0].label, "2026年12月");
    }

    #[test]
    fn month_window_length_follows_the_real_month() {
        let feb = Timeline::new(d(2026, 2, 10), Zoom::Month, 400.0);
        assert_eq!(feb.days, 28, "平年 2 月");
        let leap = Timeline::new(d(2028, 2, 10), Zoom::Month, 400.0);
        assert_eq!(leap.days, 29, "闰年 2 月");
        let apr = Timeline::new(d(2026, 4, 30), Zoom::Month, 400.0);
        assert_eq!(apr.days, 30);
    }

    #[test]
    fn ticks_tile_contiguously_in_daily_zooms() {
        // 刻度必须首尾相接，否则条形和表头会随日期累积错位
        for zoom in [Zoom::Week, Zoom::Month] {
            let tl = Timeline::new(d(2026, 12, 17), zoom, 400.0);
            for i in 1..tl.bottom.len() {
                let prev = &tl.bottom[i - 1];
                let cur = &tl.bottom[i];
                assert!(
                    (cur.x - (prev.x + prev.width)).abs() < 1e-3,
                    "{zoom:?} 档第 {i} 格与上一格之间有缝"
                );
            }
        }
    }

    #[test]
    fn ticks_tile_the_window_without_gaps() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let tl = Timeline::new(d(2026, 11, 20), z, 900.0);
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
        // 12-28 是周一，7 天窗口正好跨到 1 月 3 日，上层才会出现两个月份分组
        let tl = Timeline::new(d(2026, 12, 28), Zoom::Week, 900.0);
        assert_eq!(tl.top.len(), 2, "跨年窗口应有 12 月与 1 月两个分组");
        let first = &tl.top[0];
        assert_eq!(first.x, 0.0, "首个分组应从 0 开始");
        let last = tl.top.last().unwrap();
        assert!(
            (first.width - last.width).abs() > 1.0,
            "12 月占 4 天、1 月占 3 天，分组宽度应不相等"
        );
        for g in &tl.top {
            assert!(g.width > 0.0);
        }
    }

    #[test]
    fn top_groups_cover_whole_axis_contiguously() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let tl = Timeline::new(d(2026, 12, 17), z, 900.0);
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
    fn week_groups_split_when_the_window_crosses_a_month() {
        let tl = Timeline::new(d(2026, 12, 28), Zoom::Week, 900.0);
        let labels: Vec<_> = tl.top.iter().map(|g| g.label.clone()).collect();
        assert!(
            labels.contains(&"2026年12月".to_string()) && labels.contains(&"2027年1月".to_string()),
            "跨年的那一周上层应出现两个月份分组，实际 {labels:?}"
        );
        // 反过来：整周都在同一个月内时不该被拆成两段
        let same = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
        assert_eq!(
            same.top.len(),
            1,
            "12-14~12-20 全在 12 月，上层应只有一个分组"
        );
    }

    #[test]
    fn nav_step_moves_anchor_and_takes_today_out_of_window() {
        let anchor = Local::now().date_naive();
        let tl = Timeline::new(anchor, Zoom::Week, 900.0);
        assert!(tl.today_x.is_some(), "默认锚点下今天应在窗口内");

        // 向后翻足够多页，今天应落到窗口外
        let later = Timeline::new(
            anchor + Duration::days(Zoom::Week.nav_step() * 4),
            Zoom::Week,
            900.0,
        );
        assert!(later.today_x.is_none(), "翻得足够远时今天应离开窗口");
    }

    #[test]
    fn day_red_line_sits_at_the_current_hour_not_midnight() {
        // 需求 1：日档要有「当前时间的位置标识」
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::at(d(2026, 12, 17), Zoom::Day, 720.0, now);
        let x = tl.today_x.expect("今天就是锚点日，红线必须在");
        assert!(
            (x - 300.0).abs() < 1e-2,
            "10 点的红线应落在 300px（10 × 30px/小时），实际 {x}"
        );
        assert!(x > 0.0, "红线不该贴死在 00:00 的左边界");

        // 周 / 月档仍然标在当天 00:00，那里红线表示「今天从哪儿开始」
        let wk = Timeline::at(d(2026, 12, 14), Zoom::Week, 900.0, now);
        assert!(
            (wk.today_x.unwrap() - 3.0 * wk.px_per_day).abs() < 1e-2,
            "周档红线应在 12-17 那一格起点"
        );
    }

    #[test]
    fn today_x_within_window_bounds() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let now = Local::now().date_naive();
            let tl = Timeline::new(now, z, 900.0);
            if let Some(x) = tl.today_x {
                assert!(
                    x >= 0.0 && x <= tl.total_width(),
                    "{z:?} 档红线应在轴内，实际 {x} / {}",
                    tl.total_width()
                );
            }
        }
    }

    #[test]
    fn timeline_width_matches_days_times_px() {
        for z in [Zoom::Day, Zoom::Week, Zoom::Month] {
            let tl = Timeline::new(d(2026, 12, 17), z, 900.0);
            assert!(
                (tl.total_width() - tl.days as f32 * tl.px_per_day).abs() < 1e-3,
                "{z:?} 档总宽应为天数×每格像素"
            );
        }
    }

    #[test]
    fn bars_skip_tasks_without_due() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
        let t = make_todo(1, None, None);
        assert!(
            build_bars(&[&t], &tl).is_empty(),
            "没有截止时间的任务不应出现"
        );
    }

    #[test]
    fn bars_skip_tasks_outside_window() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
        let far = make_todo(1, None, Some(ts("2028-06-01 10:00")));
        assert!(build_bars(&[&far], &tl).is_empty(), "窗口外的任务应被过滤");
    }

    #[test]
    fn single_day_bar_is_one_day_wide() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
        let t = make_todo(1, None, Some(ts("2026-12-18 18:00")));
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars.len(), 1);
        assert!(
            (bars[0].width - tl.px_per_day).abs() < 1e-3,
            "没有开始时间的单日任务，条形应正好一天宽"
        );
    }

    #[test]
    fn bar_width_counts_inclusive_days() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
        let t = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-19 18:00")),
        );
        let bars = build_bars(&[&t], &tl);
        assert!(
            (bars[0].width - 3.0 * tl.px_per_day).abs() < 1e-3,
            "17→19 共 3 天"
        );
    }

    #[test]
    fn bars_clamp_to_window_edges() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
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
        // 窗口只有 7 天了，锚点要落在截止日期那一周（12-14~12-20）才装得下
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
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
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Week, 900.0);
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

    /// 日档（需求 1）：条形按真实时刻铺开并裁剪到当天 00:00–24:00，
    /// 而不是每根都占满一整天。
    #[test]
    fn day_bars_use_hour_positions_and_widths() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day, 720.0);
        let t = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-17 17:00")),
        );
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars.len(), 1);
        assert!((bars[0].x - 9.0 * 30.0).abs() < 1e-2, "9 点应从 270px 起");
        assert!(
            (bars[0].width - 8.0 * 30.0).abs() < 1e-2,
            "09:00→17:00 应是 8 小时宽，实际 {}",
            bars[0].width
        );
    }

    #[test]
    fn day_bars_clip_a_span_that_leaves_the_day() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day, 720.0);
        let t = make_todo(
            1,
            Some(ts("2026-12-15 08:00")),
            Some(ts("2026-12-17 06:00")),
        );
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars.len(), 1, "截止落在当天，就该出现");
        assert_eq!(bars[0].x, 0.0, "开始早于当天，应裁到 00:00");
        assert!(
            (bars[0].width - 6.0 * 30.0).abs() < 1e-2,
            "只应画到 06:00，实际 {}",
            bars[0].width
        );
    }

    #[test]
    fn day_bars_skip_days_that_have_nothing_in_them() {
        let tl = Timeline::new(d(2026, 12, 17), Zoom::Day, 720.0);
        let before = make_todo(
            1,
            Some(ts("2026-12-10 08:00")),
            Some(ts("2026-12-11 18:00")),
        );
        assert!(
            build_bars(&[&before], &tl).is_empty(),
            "整天都没有排期就不该在日档里画出一根条"
        );
    }

    #[test]
    fn bar_positions_track_the_real_calendar() {
        // 逐日刻度必须严格按自然日推进——旧实现按 7/30 天近似时
        // 就是在这里累积错位，条形和表头会慢慢对不上
        // 注：这里用月档而不是周档。周档从 42 天改成 7 天之后装不下跨月场景，
        // 而「一格一格按自然日推进」这个不变量在 31 天的月档上更容易暴露。
        let tl = Timeline::new(d(2026, 1, 26), Zoom::Month, 900.0);
        let pxd = tl.px_per_day;
        assert_eq!(tl.start, d(2026, 1, 1), "月档起点应是当月 1 号");
        let jan31 = tl.bottom.iter().find(|t| t.date == d(2026, 1, 31)).unwrap();
        assert!(
            (jan31.x - 30.0 * pxd).abs() < 1e-3,
            "1 月 31 日是第 31 格（下标 30），实际 {}",
            jan31.x
        );
        assert_eq!(jan31.sub, "周六", "月档星期标签不能错位");
        for t in &tl.bottom {
            let expected = (t.date - tl.start).num_days() as f32 * pxd;
            assert!(
                (t.x - expected).abs() < 1e-3,
                "{} 的刻度位置应按自然日数算，期望 {expected} 实际 {}",
                t.date,
                t.x
            );
        }
        // 周档同样要逐日对齐（窗口只有一周，单独验一遍边界）
        let wk = Timeline::new(d(2026, 1, 26), Zoom::Week, 900.0);
        assert_eq!(wk.bottom.first().unwrap().date, d(2026, 1, 26));
        assert_eq!(wk.bottom.last().unwrap().date, d(2026, 2, 1));
        assert_eq!(wk.bottom.len(), 7);
        // 月末那格的下一格必须落到下月 1 号，而不是跳成 31 号 / 0 号
        let feb = Timeline::new(d(2026, 2, 20), Zoom::Month, 900.0);
        assert_eq!(feb.bottom.last().unwrap().date, d(2026, 2, 28));
        let leap = Timeline::new(d(2028, 2, 20), Zoom::Month, 900.0);
        assert_eq!(leap.bottom.last().unwrap().date, d(2028, 2, 29));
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
            only_overdue: false,
            priorities: priority_bit(Priority::High),
            list_ids: vec![3],
            tags: vec!["工作".to_string()],
            ..GanttFilter::default()
        };
        let out = filter_todos(&[&keep_ts, &wrong_list, &wrong_priority, &wrong_tag], &f, now);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, 1, "多个条件之间是且的关系");
        // 没有截止时间的任务虽然能通过筛选，但不会出现在甘特图上（由 build_bars 过滤）
        assert!(build_bars(&[&keep], &Timeline::new(Local::now().date_naive(), Zoom::Week, 900.0)).is_empty());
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
        let (ns, nd) = apply_drag(&t, DragMode::Move, days(3)).expect("应允许平移");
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
        let (ns, nd) = apply_drag(&t, DragMode::Move, days(5)).unwrap();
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
        let (ns, nd) = apply_drag(&t, DragMode::Move, days(2)).unwrap();
        assert!(ns.is_none(), "没有开始时间的任务平移不应凭空造出一个开始时间");
        assert_eq!(date_of_ts(nd), d(2026, 12, 17));
    }

    #[test]
    fn resize_start_without_start_creates_it_one_day_before_due() {
        let t = draggable(None, hm(d(2026, 12, 15), 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::ResizeStart, days(-2)).unwrap();
        // 基线是截止前一天（12-14），再往前拖 2 天 → 12-12
        assert_eq!(date_of_ts(ns.unwrap()), d(2026, 12, 12));
        assert_eq!(nd, t.due_at.unwrap(), "拖左边缘不应改动截止时间");
    }

    #[test]
    fn resize_end_moves_only_due() {
        let t = draggable(Some(hm(d(2026, 12, 10), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::ResizeEnd, days(4)).unwrap();
        assert_eq!(ns, t.start_at, "拖右边缘不应改动开始时间");
        assert_eq!(date_of_ts(nd), d(2026, 12, 19));
    }

    #[test]
    fn resize_end_cannot_push_due_before_start() {
        let t = draggable(Some(hm(d(2026, 12, 10), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        let (_ns, nd) = apply_drag(&t, DragMode::ResizeEnd, days(-20)).unwrap();
        assert_eq!(
            date_of_ts(nd),
            d(2026, 12, 10),
            "截止最多收到与开始同一天，不能倒挂"
        );
    }

    #[test]
    fn resize_start_cannot_pass_due() {
        let t = draggable(Some(hm(d(2026, 12, 10), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        let (ns, _nd) = apply_drag(&t, DragMode::ResizeStart, days(30)).unwrap();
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
            assert!(apply_drag(&t, m, days(3)).is_none(), "已完成任务不应允许改期");
        }
    }

    #[test]
    fn zero_delta_and_missing_due_are_ignored() {
        let t = draggable(None, hm(d(2026, 12, 15), 18, 0));
        assert!(apply_drag(&t, DragMode::Move, 0).is_none(), "没移动就不该写盘");
        let nodue = Todo::new(2, "无截止".into(), INBOX_LIST_ID, None, Priority::None);
        assert!(apply_drag(&nodue, DragMode::Move, days(3)).is_none());
    }

    #[test]
    fn drag_across_month_boundary_uses_calendar_days() {
        // 12-30 往后拖 3 天要跨到次年 1 月，且时分不变
        let t = draggable(None, hm(d(2026, 12, 30), 23, 30));
        let (_ns, nd) = apply_drag(&t, DragMode::Move, days(3)).unwrap();
        assert_eq!(date_of_ts(nd), d(2027, 1, 2));
        assert_eq!(nd - midnight(date_of_ts(nd)), 23 * 3600 + 30 * 60);
    }

    /// 日档拖的是小时，不是天——同一条规则换个单位也要成立
    #[test]
    fn month_grid_first_in_month_cell_is_the_first_of_the_month() {
        // 视图直接拿 day() 当格子里的数字，这里断言「当月第一格」确实是 1 号，
        // 防止有人用 day0() 渲染出 0 / 29 这种差一天的日期
        for anchor in [d(2026, 12, 17), d(2026, 6, 15), d(2027, 2, 10)] {
            let grid = month_grid(anchor);
            let first = grid
                .into_iter()
                .find(|x| x.month() == anchor.month() && x.year() == anchor.year())
                .expect("网格里一定有当月日期");
            assert_eq!(first.day(), 1, "{} 月的第一格应是 1 号", anchor.month());
        }
    }

    #[test]
    fn scoped_todos_follows_list_and_owner_but_keeps_completed() {
        let a = todo_with(1, Priority::None, 7, &[]);
        let mut b = todo_with(2, Priority::None, 7, &[]);
        b.completed = true;
        let mut c = todo_with(3, Priority::None, 9, &[]);
        c.owner = "张三".into();
        let all = vec![a, b, c];
        let f = GanttFilter::default();
        // 不收窄时全给，且已完成的必须在（否则完成率算成 100%）
        let open = scoped_todos(&all, &f);
        assert_eq!(open.len(), 3);
        assert!(open.iter().any(|t| t.completed));
        // 只按清单收窄
        let f = GanttFilter { list_ids: vec![7], ..GanttFilter::default() };
        assert_eq!(scoped_todos(&all, &f).len(), 2);
        // 只按负责人收窄：空 owner 是「我自己」，不能被当成不限
        let f = GanttFilter { owner: Some("张三".into()), ..GanttFilter::default() };
        let got = scoped_todos(&all, &f);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, 3);
        let f = GanttFilter { owner: Some(String::new()), ..GanttFilter::default() };
        assert_eq!(scoped_todos(&all, &f).len(), 2, "「我」这一档要能单独筛出来");
    }

    #[test]
    fn scope_note_only_appears_when_actually_narrowed() {
        let lists = vec![TaskList::inbox()];
        let f = GanttFilter::default();
        assert!(!f.is_scoped());
        assert!(f.scope_note(&lists).is_none(), "没收窄就别在界面上多嘴");
        let f = GanttFilter { owner: Some("张三".into()), ..GanttFilter::default() };
        assert!(f.is_scoped());
        assert!(f.scope_note(&lists).unwrap().contains("张三"));
        // 负责人和清单同时收窄时两条都要提到，不能只报一个
        let f = GanttFilter {
            list_ids: vec![1],
            owner: Some("李四".into()),
            ..GanttFilter::default()
        };
        let note = f.scope_note(&lists).unwrap();
        assert!(note.contains("收集箱") && note.contains("李四"), "实际 {note}");
        // scope_note 不受「隐藏已完成」这类筛选行开关影响，它只描述侧边栏范围
        let f = GanttFilter { hide_completed: false, ..GanttFilter::default() };
        assert!(f.scope_note(&lists).is_none());
    }

    #[test]
    fn day_tasks_only_picks_that_calendar_day_and_sorts_by_time() {
        let todos = vec![
            make_todo(1, None, Some(ts("2026-12-17 18:00"))),
            make_todo(2, None, Some(ts("2026-12-17 09:00"))),
            make_todo(3, None, Some(ts("2026-12-18 09:00"))),
            make_todo(4, None, None),
        ];
        let got: Vec<u64> = day_tasks(&todos, d(2026, 12, 17))
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(got, vec![2, 1], "同一天按截止时刻升序，跨天与无截止的不算");
        assert!(day_tasks(&todos, d(2026, 12, 31)).is_empty());
    }

    #[test]
    fn day_tasks_keep_completed_tasks_in_the_cell() {
        let mut done = make_todo(1, None, Some(ts("2026-12-17 09:00")));
        done.completed = true;
        assert_eq!(
            day_tasks(&[done], d(2026, 12, 17)).len(),
            1,
            "月历要显示这天排过什么，完成的也该在格子里"
        );
    }

    #[test]
    fn cell_overflow_counts_what_does_not_fit() {
        assert_eq!(day_overflow(CELL_MAX_TASKS, CELL_MAX_TASKS), 0);
        assert_eq!(day_overflow(CELL_MAX_TASKS + 2, CELL_MAX_TASKS), 2);
        assert_eq!(day_overflow(1, CELL_MAX_TASKS), 0, "少于上限不该出现负数");
    }

    #[test]
    fn day_drag_moves_whole_hours() {
        let t = draggable(Some(hm(d(2026, 12, 15), 9, 0)), hm(d(2026, 12, 15), 18, 0));
        let (ns, nd) = apply_drag(&t, DragMode::Move, 3 * 3600).unwrap();
        assert_eq!(nd - t.due_at.unwrap(), 3 * 3600);
        assert_eq!(ns.unwrap() - t.start_at.unwrap(), 3 * 3600);
        assert_eq!(nd - midnight(date_of_ts(nd)), 21 * 3600, "18 点拖到 21 点");
    }

    #[test]
    fn set_clock_changes_only_the_time_of_day() {
        let base = ts("2026-12-17 09:30");
        let got = set_clock(base, 21, 5).unwrap();
        assert_eq!(date_of_ts(got), d(2026, 12, 17), "日期不该被改动");
        assert_eq!(got - midnight(date_of_ts(got)), 21 * 3600 + 5 * 60);
    }

    #[test]
    fn nudge_clock_clamps_inside_the_day() {
        let early = ts("2026-12-17 00:30");
        // 再往前一小时不能跳到昨天
        assert_eq!(nudge_clock(early, -1, 0).unwrap(), ts("2026-12-17 00:00"));
        let late = ts("2026-12-17 23:30");
        assert_eq!(nudge_clock(late, 1, 0).unwrap(), ts("2026-12-17 23:59"));
        assert_eq!(nudge_clock(early, 0, 90).unwrap(), ts("2026-12-17 02:00"));
        assert_eq!(nudge_clock(late, 0, -210).unwrap(), ts("2026-12-17 20:00"));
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
