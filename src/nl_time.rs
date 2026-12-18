//! 中文自然语言时间解析：把「今天10点」「下周一9点」「30分钟后」等表达
//! 转成 Unix 时间戳。纯本地规则 + 正则，不依赖网络、API Key 或大模型。
//!
//! 解析优先级：标准绝对格式 → 相对时长 → 时段词 + 日期词组合。

use chrono::{Datelike, DateTime, Duration, Local, NaiveDate, TimeZone, Weekday};
use regex::Regex;
use crate::model::parse_due;

/// 解析入口：使用当前本地时间作为参考。
pub fn parse_natural(input: &str) -> Option<i64> {
    parse_natural_at(input, Local::now())
}

/// 可指定参考时刻的解析实现，便于单元测试。
fn parse_natural_at(input: &str, now: DateTime<Local>) -> Option<i64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    // 1) 标准绝对格式：2026-12-20 18:00 / 2026-12-20
    if let Some(ts) = parse_due(s) {
        return Some(ts);
    }

    // 2) 相对时长：30分钟后 / 2小时后 / 3天后 / 1周后 / 半小时后
    if let Some(ts) = parse_relative_duration(s, &now) {
        return Some(ts);
    }

    // 3) 时段词 + 时间数字 + 日期词
    let parsed = extract_time(s)?;

    // 完全没有可识别信号时视为无效输入，避免把任意文本当成「今天 23:59」。
    if !parsed.has_time && parsed.day_hint.is_none() && !is_known_date_expr(&parsed.rest) {
        return None;
    }

    let date = resolve_date(&parsed.rest, &now, parsed.day_hint)?;
    let explicit_day = parsed.day_hint.is_some() || !parsed.rest.trim().is_empty();
    let mut naive = date.and_hms_opt(parsed.hour, parsed.minute, 0)?;
    let mut ts = Local.from_local_datetime(&naive).single()?.timestamp();

    // 仅给了时间（如「10点」）且今天该时刻已过，则顺延到明天。
    if !explicit_day && ts < now.timestamp() {
        naive = (date + Duration::days(1)).and_hms_opt(parsed.hour, parsed.minute, 0)?;
        ts = Local.from_local_datetime(&naive).single()?.timestamp();
    }

    Some(ts)
}

struct ParsedTime {
    hour: u32,
    minute: u32,
    /// 去掉时段词与时间数字后剩余的日期描述
    rest: String,
    /// 由「今天/明天/后天/今晚」等带来的相对天数提示
    day_hint: Option<i32>,
    /// 是否成功识别到明确的时间数字（H点/H:MM）
    has_time: bool,
}

/// 时段词表：(词, 是否PM, 相对今天天数)。
/// 长词在前，替换时逐词扫描，保证「明天晚上」被正确拆成两部分。
const PERIODS: &[(&str, Option<bool>, Option<i32>)] = &[
    ("大后天", None, Some(3)),
    ("后天", None, Some(2)),
    ("明晚", Some(true), Some(1)),
    ("明早", Some(false), Some(1)),
    ("明天", None, Some(1)),
    ("明日", None, Some(1)),
    ("今晚", Some(true), Some(0)),
    ("今早", Some(false), Some(0)),
    ("今天", None, Some(0)),
    ("今日", None, Some(0)),
    ("傍晚", Some(true), None),
    ("晚上", Some(true), None),
    ("下午", Some(true), None),
    ("中午", Some(true), None),
    ("清晨", Some(false), None),
    ("早上", Some(false), None),
    ("早晨", Some(false), None),
    ("上午", Some(false), None),
];

/// 从输入中提取时段、小时、分钟，返回剩余文本与相关提示。
fn extract_time(input: &str) -> Option<ParsedTime> {
    let mut work = input.to_string();
    let mut ampm: Option<bool> = None;
    let mut day_hint: Option<i32> = None;
    for (word, pm, dh) in PERIODS {
        let mut from = 0;
        while let Some(rel) = work[from..].find(word) {
            let pos = from + rel;
            if let Some(p) = pm {
                ampm = Some(*p);
            }
            if day_hint.is_none() {
                day_hint = *dh;
            }
            work.replace_range(pos..pos + word.len(), " ");
            from = pos + 1;
        }
    }

    // 匹配 H:MM / H点 / H点MM分 / H点半
    let re = Regex::new(r"(\d{1,2})\s*(?::|：|点)\s*(\d{1,2})?\s*(分|半)?").ok()?;
    let has_time = re.is_match(&work);
    let (hour, minute, rest) = if let Some(caps) = re.captures(&work) {
        let whole = caps.get(0)?.as_str();
        let mut h: u32 = caps.get(1)?.as_str().parse().ok()?;
        let m: u32 = match caps.get(2) {
            Some(v) if !v.as_str().is_empty() => v.as_str().parse().ok()?,
            _ if whole.contains('半') => 30,
            _ => 0,
        };
        // 上下午修正
        match ampm {
            Some(true) => {
                if h < 12 {
                    h += 12;
                }
            }
            Some(false) => {
                if h == 12 {
                    h = 0;
                }
            }
            None => {}
        }
        if h > 23 || m > 59 {
            return None;
        }
        // 用字节位置精确移除匹配到的时间片段，剩余部分交给日期解析
        let start = work.find(whole).unwrap_or(0);
        let mut r = work.clone();
        r.replace_range(start..start + whole.len(), " ");
        (h, m, r)
    } else {
        // 没有明确时间：日期型表达默认 23:59
        (23, 59, work)
    };

    Some(ParsedTime {
        hour,
        minute,
        rest,
        day_hint,
        has_time,
    })
}

/// 判断剩余文本是否含有可识别的日期表达（月日或星期）。
fn is_known_date_expr(rest: &str) -> bool {
    let r = rest.trim();
    if r.is_empty() {
        return false;
    }
    let re_md = match Regex::new(r"(\d{1,2})\s*[月\-/\.]\s*(\d{1,2})\s*[日号]?") {
        Ok(re) => re,
        Err(_) => return false,
    };
    if re_md.is_match(r) {
        return true;
    }
    parse_weekday(r).is_some()
}

/// 解析相对时长表达。
fn parse_relative_duration(s: &str, now: &DateTime<Local>) -> Option<i64> {
    if s.contains("半小时后") {
        return Some(now.timestamp() + 1800);
    }
    let re = Regex::new(r"(?:(\d+)\s*)?(分钟|分|小时|时|天|日|周|星期)\s*后").ok()?;
    let caps = re.captures(s)?;
    let n: i64 = caps
        .get(1)
        .and_then(|m| m.as_str().parse().ok())
        .unwrap_or(1);
    let unit = caps.get(2)?.as_str();
    let secs = match unit {
        "分钟" | "分" => n * 60,
        "小时" | "时" => n * 3600,
        "天" | "日" => n * 86400,
        "周" | "星期" => n * 7 * 86400,
        _ => return None,
    };
    Some(now.timestamp() + secs)
}

/// 根据剩余文本解析日期。
fn resolve_date(rest: &str, now: &DateTime<Local>, day_hint: Option<i32>) -> Option<NaiveDate> {
    let r = rest.trim();
    let today = now.date_naive();

    // 显式相对天数（来自时段词或独立日期词）
    if let Some(d) = day_hint {
        return Some(today + Duration::days(d as i64));
    }
    if r.contains("大后天") {
        return Some(today + Duration::days(3));
    }
    if r.contains("后天") {
        return Some(today + Duration::days(2));
    }
    if r.contains("明天") || r.contains("明日") {
        return Some(today + Duration::days(1));
    }
    if r.is_empty() || r.contains("今天") || r.contains("今日") {
        return Some(today);
    }

    // 具体月日：12月20日 / 12-20 / 12/20（优先于星期，避免把「20日」的「日」当周日）
    let re_md = Regex::new(r"(\d{1,2})\s*[月\-/\.]\s*(\d{1,2})\s*[日号]?").ok()?;
    if let Some(c) = re_md.captures(r) {
        let m: u32 = c.get(1)?.as_str().parse().ok()?;
        let d: u32 = c.get(2)?.as_str().parse().ok()?;
        return NaiveDate::from_ymd_opt(now.year(), m, d);
    }

    // 星期：下周一 / 周一 / 星期五 / 礼拜天
    if let Some((wd, next_week)) = parse_weekday(r) {
        let cur = now.weekday().num_days_from_monday() as i64;
        let tgt = wd.num_days_from_monday() as i64;
        let delta = if next_week {
            7 - cur + tgt
        } else {
            let d = tgt - cur;
            if d < 0 { d + 7 } else { d }
        };
        return Some(today + Duration::days(delta));
    }

    // 无法识别的日期词：宽容地当作今天处理。
    Some(today)
}

fn parse_weekday(s: &str) -> Option<(Weekday, bool)> {
    let next = s.contains("下周") || s.contains("下星期") || s.contains("下礼拜");
    let cleaned = s
        .replace("下周", "")
        .replace("下星期", "")
        .replace("下礼拜", "")
        .replace("本周", "")
        .replace("这周", "");
    let ch = cleaned
        .chars()
        .find(|c| "一二三四五六日天".contains(*c))?;
    let wd = match ch {
        '一' => Weekday::Mon,
        '二' => Weekday::Tue,
        '三' => Weekday::Wed,
        '四' => Weekday::Thu,
        '五' => Weekday::Fri,
        '六' => Weekday::Sat,
        '日' | '天' => Weekday::Sun,
        _ => return None,
    };
    Some((wd, next))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        // 2026-12-17 是周四，固定为上午 09:00 便于验证「已过顺延」逻辑
        Local
            .with_ymd_and_hms(2026, 12, 17, h, m, 0)
            .single()
            .unwrap()
    }

    fn fmt(ts: i64) -> String {
        DateTime::from_timestamp(ts, 0)
            .unwrap()
            .with_timezone(&Local)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    }

    #[test]
    fn today_and_ampm() {
        assert_eq!(fmt(parse_natural_at("今天10点", at(9, 0)).unwrap()), "2026-12-17 10:00");
        assert_eq!(fmt(parse_natural_at("今天下午3点", at(9, 0)).unwrap()), "2026-12-17 15:00");
        assert_eq!(fmt(parse_natural_at("今晚8点", at(9, 0)).unwrap()), "2026-12-17 20:00");
    }

    #[test]
    fn tomorrow_and_half() {
        assert_eq!(fmt(parse_natural_at("明天9点", at(9, 0)).unwrap()), "2026-12-18 09:00");
        assert_eq!(fmt(parse_natural_at("明早8点半", at(9, 0)).unwrap()), "2026-12-18 08:30");
        assert_eq!(fmt(parse_natural_at("后天10点", at(9, 0)).unwrap()), "2026-12-19 10:00");
    }

    #[test]
    fn weekday() {
        // 下周一：从周四算起是 12-21
        assert_eq!(fmt(parse_natural_at("下周一10点", at(9, 0)).unwrap()), "2026-12-21 10:00");
        // 本周一已过，取下一次 = 12-21
        assert_eq!(fmt(parse_natural_at("周一10点", at(9, 0)).unwrap()), "2026-12-21 10:00");
    }

    #[test]
    fn relative_duration() {
        assert_eq!(fmt(parse_natural_at("30分钟后", at(9, 0)).unwrap()), "2026-12-17 09:30");
        assert_eq!(fmt(parse_natural_at("2小时后", at(9, 0)).unwrap()), "2026-12-17 11:00");
        assert_eq!(fmt(parse_natural_at("3天后", at(9, 0)).unwrap()), "2026-12-20 09:00");
        assert_eq!(fmt(parse_natural_at("半小时后", at(9, 0)).unwrap()), "2026-12-17 09:30");
    }

    #[test]
    fn month_day_and_absolute() {
        assert_eq!(fmt(parse_natural_at("12月20日18点", at(9, 0)).unwrap()), "2026-12-20 18:00");
        assert_eq!(fmt(parse_natural_at("2026-12-25 09:30", at(9, 0)).unwrap()), "2026-12-25 09:30");
    }

    #[test]
    fn time_only_rolls_to_tomorrow_when_past() {
        // 现在 18:00，输入「10点」应顺延到次日
        assert_eq!(fmt(parse_natural_at("10点", at(18, 0)).unwrap()), "2026-12-18 10:00");
        // 现在 09:00，输入「10点」是今天
        assert_eq!(fmt(parse_natural_at("10点", at(9, 0)).unwrap()), "2026-12-17 10:00");
    }

    #[test]
    fn invalid_input() {
        assert!(parse_natural_at("不是时间", at(9, 0)).is_none());
        assert!(parse_natural_at("   ", at(9, 0)).is_none());
    }

    #[test]
    fn period_edge_cases() {
        // 中午/下午 12 点都应是 12:00，不应变成 0 点或 24 点
        assert_eq!(fmt(parse_natural_at("中午12点", at(9, 0)).unwrap()), "2026-12-17 12:00");
        assert_eq!(fmt(parse_natural_at("下午12点", at(9, 0)).unwrap()), "2026-12-17 12:00");
        // 晚上 11 点 = 23:00
        assert_eq!(fmt(parse_natural_at("晚上11点", at(9, 0)).unwrap()), "2026-12-17 23:00");
        // 上午 10 点保持不变
        assert_eq!(fmt(parse_natural_at("上午10点", at(9, 0)).unwrap()), "2026-12-17 10:00");
    }

    #[test]
    fn colon_format_and_minutes() {
        assert_eq!(fmt(parse_natural_at("今天10:30", at(9, 0)).unwrap()), "2026-12-17 10:30");
        assert_eq!(fmt(parse_natural_at("明天8:05", at(9, 0)).unwrap()), "2026-12-18 08:05");
        assert_eq!(fmt(parse_natural_at("今天10点45分", at(9, 0)).unwrap()), "2026-12-17 10:45");
    }

    #[test]
    fn big_hou_tian_and_weekdays() {
        assert_eq!(fmt(parse_natural_at("大后天10点", at(9, 0)).unwrap()), "2026-12-20 10:00");
        // 周日：周四(12-17)之后最近的周日是 12-20
        assert_eq!(fmt(parse_natural_at("周日9点", at(9, 0)).unwrap()), "2026-12-20 09:00");
        assert_eq!(fmt(parse_natural_at("星期天9点", at(9, 0)).unwrap()), "2026-12-20 09:00");
    }

    #[test]
    fn no_time_defaults_to_end_of_day() {
        // 只给日期、没有具体时刻时，默认当天 23:59
        assert_eq!(fmt(parse_natural_at("明天", at(9, 0)).unwrap()), "2026-12-18 23:59");
        assert_eq!(fmt(parse_natural_at("12月20日", at(9, 0)).unwrap()), "2026-12-20 23:59");
    }

    #[test]
    fn out_of_range_time_rejected() {
        assert!(parse_natural_at("今天25点", at(9, 0)).is_none());
        assert!(parse_natural_at("今天10点99分", at(9, 0)).is_none());
    }
}
