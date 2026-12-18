//! 甘特图布局计算（纯逻辑，可单测）。
//!
//! 把任务映射到时间轴上的条形区间：给定时间窗口与缩放档位，
//! 计算每条任务的条形位置、宽度与今天红线位置。

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};

use crate::model::Todo;

/// 缩放档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    /// 按天：每天一格
    Day,
    /// 按周：每周一格
    Week,
    /// 按月：每月一格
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

    /// 每格宽度（像素）。
    pub fn cell_width(self) -> f32 {
        match self {
            Zoom::Day => 44.0,
            Zoom::Week => 96.0,
            Zoom::Month => 120.0,
        }
    }

    /// 时间窗口跨度（天）。
    pub fn span_days(self) -> i64 {
        match self {
            Zoom::Day => 21,
            Zoom::Week => 84,
            Zoom::Month => 180,
        }
    }
}

/// 时间轴上的一个刻度（表头单元格）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tick {
    /// 该刻度起始日
    pub date: NaiveDate,
    /// 表头显示文本
    pub label: String,
    /// 是否为周末（仅按天视图有意义）
    pub is_weekend: bool,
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

/// 时间窗口与刻度。
#[derive(Debug, Clone)]
pub struct Timeline {
    /// 窗口起始日
    pub start: NaiveDate,
    /// 窗口结束日（含）
    pub end: NaiveDate,
    pub zoom: Zoom,
    /// 刻度列表
    pub ticks: Vec<Tick>,
    /// 今天红线左边距（像素）；今天不在窗口内时为 None
    pub today_x: Option<f32>,
}

impl Timeline {
    /// 以 `now` 为基准构建时间窗口：向前留 3 天余量。
    pub fn build(now: i64, zoom: Zoom) -> Timeline {
        let today = DateTime::from_timestamp(now, 0)
            .map(|d| d.with_timezone(&Local).date_naive())
            .unwrap_or_else(|| Local::now().date_naive());

        let lead = match zoom {
            Zoom::Day => 3,
            Zoom::Week => 7,
            Zoom::Month => 15,
        };
        let start = today - Duration::days(lead);
        let end = start + Duration::days(zoom.span_days());

        let ticks = build_ticks(start, end, zoom);
        // 今天落在窗口内才画红线
        let today_x = if today >= start && today <= end {
            Some(date_to_x(today, start, zoom))
        } else {
            None
        };

        Timeline {
            start,
            end,
            zoom,
            ticks,
            today_x,
        }
    }

    /// 时间轴总宽度（像素）。
    pub fn total_width(&self) -> f32 {
        self.ticks.len() as f32 * self.zoom.cell_width()
    }

    /// 把日期换算成像素位置。
    pub fn x_of(&self, date: NaiveDate) -> f32 {
        date_to_x(date, self.start, self.zoom)
    }
}

/// 把日期换算成相对窗口起点的像素位置。
pub fn date_to_x(date: NaiveDate, start: NaiveDate, zoom: Zoom) -> f32 {
    let days = (date - start).num_days() as f32;
    match zoom {
        Zoom::Day => days * zoom.cell_width(),
        Zoom::Week => (days / 7.0) * zoom.cell_width(),
        Zoom::Month => (days / 30.0) * zoom.cell_width(),
    }
}

/// 生成表头刻度。
pub fn build_ticks(start: NaiveDate, end: NaiveDate, zoom: Zoom) -> Vec<Tick> {
    let mut ticks = Vec::new();
    match zoom {
        Zoom::Day => {
            let mut d = start;
            while d <= end {
                let wd = d.weekday();
                ticks.push(Tick {
                    date: d,
                    label: format!("{}", d.day()),
                    is_weekend: wd == chrono::Weekday::Sat || wd == chrono::Weekday::Sun,
                });
                d += Duration::days(1);
            }
        }
        Zoom::Week => {
            // 对齐到周一
            let mut d = start;
            while d.weekday() != chrono::Weekday::Mon {
                d -= Duration::days(1);
            }
            while d <= end {
                ticks.push(Tick {
                    date: d,
                    label: format!("{}月{}日", d.month(), d.day()),
                    is_weekend: false,
                });
                d += Duration::days(7);
            }
        }
        Zoom::Month => {
            let mut y = start.year();
            let mut m = start.month();
            loop {
                let Some(d) = NaiveDate::from_ymd_opt(y, m, 1) else {
                    break;
                };
                if d > end {
                    break;
                }
                ticks.push(Tick {
                    date: d,
                    label: format!("{}年{}月", y, m),
                    is_weekend: false,
                });
                if m == 12 {
                    m = 1;
                    y += 1;
                } else {
                    m += 1;
                }
            }
        }
    }
    ticks
}

/// 把任务换算成条形。只保留与时间窗口有交集的任务。
pub fn build_bars(todos: &[&Todo], timeline: &Timeline) -> Vec<Bar> {
    let mut bars = Vec::new();
    for t in todos {
        let Some(due_ts) = t.due_at else { continue };
        let Some(due) = DateTime::from_timestamp(due_ts, 0).map(|d| d.with_timezone(&Local).date_naive())
        else {
            continue;
        };
        let start_date = t
            .start_at
            .and_then(|s| DateTime::from_timestamp(s, 0).map(|d| d.with_timezone(&Local).date_naive()))
            .unwrap_or(due);

        // 与窗口无交集则跳过
        if due < timeline.start || start_date > timeline.end {
            continue;
        }

        let x0 = timeline.x_of(start_date.max(timeline.start));
        let x1 = timeline.x_of(due.min(timeline.end)) + timeline.zoom.cell_width() * 0.6;
        let width = (x1 - x0).max(8.0);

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{INBOX_LIST_ID, Priority};
    use chrono::Datelike;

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
    fn day_ticks_cover_whole_window() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let end = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let ticks = build_ticks(start, end, Zoom::Day);
        assert_eq!(ticks.len(), 21, "12月1日到21日应共 21 个刻度");
        assert_eq!(ticks[0].date, start);
        assert_eq!(ticks[20].date, end);
    }

    #[test]
    fn day_ticks_mark_weekends() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let end = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let ticks = build_ticks(start, end, Zoom::Day);
        let weekend: Vec<_> = ticks.iter().filter(|t| t.is_weekend).map(|t| t.date).collect();
        assert_eq!(weekend.len(), 2, "一周内应有 2 个周末日");
    }

    #[test]
    fn week_ticks_align_to_monday() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(); // 周四
        let end = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let ticks = build_ticks(start, end, Zoom::Week);
        for t in &ticks {
            assert_eq!(
                t.date.weekday(),
                chrono::Weekday::Mon,
                "周视图刻度应对齐周一"
            );
        }
        assert!(ticks[0].date <= start, "首个刻度应不晚于窗口起点");
    }

    #[test]
    fn month_ticks_start_at_first_of_month() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let end = NaiveDate::from_ymd_opt(2027, 3, 10).unwrap();
        let ticks = build_ticks(start, end, Zoom::Month);
        for t in &ticks {
            assert_eq!(t.date.day(), 1, "月视图刻度应在每月 1 日");
        }
        assert_eq!(ticks.len(), 4, "12月到次年3月应共 4 个刻度");
    }

    #[test]
    fn month_ticks_cross_year_boundary() {
        let start = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let end = NaiveDate::from_ymd_opt(2027, 2, 1).unwrap();
        let ticks = build_ticks(start, end, Zoom::Month);
        assert_eq!(ticks[0].label, "2026年11月");
        assert_eq!(ticks[1].label, "2026年12月");
        assert_eq!(ticks[2].label, "2027年1月", "跨年应正确进位");
    }

    #[test]
    fn date_to_x_is_monotonic() {
        let start = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let a = date_to_x(NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(), start, Zoom::Day);
        let b = date_to_x(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(), start, Zoom::Day);
        assert!(b > a, "日期越靠后像素位置越大");
        assert_eq!(date_to_x(start, start, Zoom::Day), 0.0, "起点应为 0");
    }

    #[test]
    fn timeline_today_x_within_window() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        let x = tl.today_x.expect("今天应在窗口内");
        assert!(x >= 0.0, "今天红线不应为负");
        assert!(x <= tl.total_width(), "今天红线应在时间轴宽度内");
    }

    #[test]
    fn timeline_width_matches_ticks() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        assert_eq!(
            tl.total_width(),
            tl.ticks.len() as f32 * Zoom::Day.cell_width()
        );
    }

    #[test]
    fn bars_skip_tasks_without_due() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        let t = make_todo(1, None, None);
        let bars = build_bars(&[&t], &tl);
        assert!(bars.is_empty(), "没有截止时间的任务不应出现在甘特图");
    }

    #[test]
    fn bars_skip_tasks_outside_window() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        let far = make_todo(1, None, Some(ts("2028-06-01 10:00")));
        let bars = build_bars(&[&far], &tl);
        assert!(bars.is_empty(), "窗口外的任务应被过滤");
    }

    #[test]
    fn bars_have_positive_width() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        let t = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-18 18:00")),
        );
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars.len(), 1);
        assert!(bars[0].width > 0.0, "条形宽度应为正");
        assert!(bars[0].x >= 0.0, "条形左边距不应为负");
    }

    #[test]
    fn bars_clamp_to_window_edges() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        // 开始时间早于窗口起点
        let t = make_todo(
            1,
            Some(ts("2020-01-01 09:00")),
            Some(ts("2026-12-18 18:00")),
        );
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars.len(), 1);
        assert_eq!(bars[0].x, 0.0, "超出窗口的部分应被裁到起点");
    }

    #[test]
    fn bars_carry_progress_and_flags() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        let mut t = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-18 18:00")),
        );
        t.subtasks.push(crate::model::Subtask::new(1, "a".into()));
        t.subtasks.push(crate::model::Subtask::new(2, "b".into()));
        t.subtasks[0].completed = true;
        let bars = build_bars(&[&t], &tl);
        assert_eq!(bars[0].progress, 50);
        assert!(!bars[0].completed);

        // 逾期任务应被标记
        let overdue = make_todo(2, None, Some(ts("2026-12-16 10:00")));
        let bars = build_bars(&[&overdue], &tl);
        assert!(bars[0].overdue, "早于今天的未完成任务应标记逾期");
    }

    #[test]
    fn bars_use_start_when_present() {
        let now = ts("2026-12-17 10:00");
        let tl = Timeline::build(now, Zoom::Day);
        let with_start = make_todo(
            1,
            Some(ts("2026-12-17 09:00")),
            Some(ts("2026-12-20 18:00")),
        );
        let no_start = make_todo(2, None, Some(ts("2026-12-20 18:00")));
        let b1 = build_bars(&[&with_start], &tl);
        let b2 = build_bars(&[&no_start], &tl);
        assert!(
            b1[0].width > b2[0].width,
            "有开始时间的任务条形应更长"
        );
    }
}
