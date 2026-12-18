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

/// 可识别的中文数字字符。
const CN_DIGITS: &str = "零一二两三四五六七八九十";

/// 单个中文数字字符的值；`两` 按 2 处理。
fn cn_digit_value(c: char) -> Option<u32> {
    match c {
        '零' => Some(0),
        '一' => Some(1),
        '二' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

/// 把中文数字解析成 0–59 的整数，覆盖时间需要的全部写法。
///
/// 规则（写死并测试，避免歧义）：
/// - `十` = 10；`十X` = 10 + X（十一..十九）
/// - `X十` = X * 10（二十、三十…）；`X十Y` = X*10 + Y（二十三、四十五）
/// - 单个 `一..九` / `零` 直接取值
/// - 其它形态（如 `三三`、`十十`、超过 59）返回 None，由调用方保持原文不动
pub fn cn_numeral_to_int(text: &str) -> Option<u32> {
    let t = text.trim();
    if t.is_empty() || !t.chars().all(|c| CN_DIGITS.contains(c)) {
        return None;
    }
    // 单字符
    if t.chars().count() == 1 {
        return match t.chars().next()? {
            '十' => Some(10),
            c => cn_digit_value(c),
        };
    }
    let chars: Vec<char> = t.chars().collect();
    match chars.iter().position(|&c| c == '十') {
        // 没有「十」：只能是像「三三」这种非法组合
        None => None,
        Some(0) => {
            // 十X
            if chars.len() == 2 {
                Some(10 + cn_digit_value(chars[1])?)
            } else {
                None
            }
        }
        Some(1) => {
            // X十 或 X十Y
            let tens = cn_digit_value(chars[0])? * 10;
            if chars.len() == 2 {
                Some(tens)
            } else if chars.len() == 3 {
                Some(tens + cn_digit_value(chars[2])?)
            } else {
                None
            }
        }
        Some(_) => None,
    }
    .filter(|v| *v <= 59)
}

/// 把时间语境里的中文数字换成阿拉伯数字。
///
/// **只替换紧跟「点 / 时 / 分」的中文数字**，避免误伤「星期三」「二月三号」
/// 「一刻钟」这类文本——那些位置的数字换成阿拉伯数字后并不会命中时间正则，
/// 反而可能破坏后面的日期解析。
fn normalize_cn_time(input: &str) -> String {
    let out = replace_cn_before(input, "点");
    let out = replace_cn_before(&out, "时");
    let out = replace_cn_before(&out, "分");
    // 「九点四十五」这种分钟不带「分」字的说法也要认
    normalize_minutes_after_hour(&out)
}

/// 把「N点<中文数字>」补成「N点M分」，让通用时间正则能拿到分钟。
fn normalize_minutes_after_hour(input: &str) -> String {
    let re = match Regex::new(r"(\d{1,2})\s*点\s*([零一二两三四五六七八九十]{1,3})") {
        Ok(re) => re,
        Err(_) => return input.to_string(),
    };
    re.replace_all(input, |caps: &regex::Captures| match cn_numeral_to_int(&caps[2]) {
        Some(m) if m <= 59 => format!("{}点{}分", &caps[1], m),
        // 解析不出来的（如「点二十五十」）保持原样，不猜
        _ => caps[0].to_string(),
    })
    .to_string()
}

/// 把「中文数字 + 后缀」替换成「阿拉伯数字 + 后缀」，无法解析的保持原样。
fn replace_cn_before(input: &str, suffix: &str) -> String {
    let pattern = format!(r"([{cn}]{{1,3}})\s*{suffix}", cn = CN_DIGITS, suffix = suffix);
    let re = match Regex::new(&pattern) {
        Ok(re) => re,
        Err(_) => return input.to_string(),
    };
    re.replace_all(input, |caps: &regex::Captures| {
        let raw = &caps[1];
        match cn_numeral_to_int(raw) {
            Some(v) => format!("{}{}", v, suffix),
            // 解析不出来的组合（如「三三点」）原样保留，交给后续流程自然失败
            None => caps[0].to_string(),
        }
    })
    .to_string()
}

/// 从输入中提取时段、小时、分钟，返回剩余文本与相关提示。
fn extract_time(input: &str) -> Option<ParsedTime> {
    // 先把中文数字归一化，后面的正则只处理阿拉伯数字
    let mut work = normalize_cn_time(input);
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

    // 「差十分三点」= 3:00 差 10 分 = 2:50。必须在通用时间正则之前处理，
    // 否则「十分」会被当成独立时间片段干扰匹配。
    if let Some((h, m, rest)) = extract_diff_before(&work) {
        let mut hour = h;
        match ampm {
            Some(true) if hour < 12 => hour += 12,
            Some(false) if hour == 12 => hour = 0,
            _ => {}
        }
        if hour > 23 {
            return None;
        }
        return Some(ParsedTime {
            hour,
            minute: m,
            rest,
            day_hint,
            has_time: true,
        });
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

/// 解析「差 M 分 H 点」，返回 (小时, 分钟, 剩余文本)。
///
/// 中文数字此时已被归一化成阿拉伯数字，所以只需匹配数字。
fn extract_diff_before(work: &str) -> Option<(u32, u32, String)> {
    let re = Regex::new(r"差\s*(\d{1,2})\s*(?:分钟|分)\s*(\d{1,2})\s*[点时]").ok()?;
    let caps = re.captures(work)?;
    let m: u32 = caps.get(1)?.as_str().parse().ok()?;
    let h: u32 = caps.get(2)?.as_str().parse().ok()?;
    if h > 23 || m == 0 || m > 59 {
        return None;
    }
    // 差 M 分 H 点 = (H-1) 点的 (60-M) 分；H 为 0 点时退到前一天 23 点
    let (hour, minute) = if m == 0 {
        (h, 0)
    } else {
        (h.saturating_sub(1), 60 - m)
    };
    let whole = caps.get(0)?.as_str();
    let mut rest = work.to_string();
    if let Some(pos) = rest.find(whole) {
        rest.replace_range(pos..pos + whole.len(), " ");
    }
    Some((hour, minute, rest))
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
        let this_year = NaiveDate::from_ymd_opt(now.year(), m, d)?;
        // 不带年份的「3月5日」取**最近的未来那一天**：今年已经过掉就顺延到明年。
        // 星期解析本来就是这个口径（本周五已过 → 下周五），月日跟着走，
        // 否则 12 月里写「3月5日」会得到一个已经过去的日期，看起来就像时间调不动。
        // 真要写过去的日期，带上完整年份走绝对格式即可。
        if this_year < today {
            return Some(NaiveDate::from_ymd_opt(now.year() + 1, m, d).unwrap_or(this_year));
        }
        return Some(this_year);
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
    fn cn_numeral_parsing() {
        assert_eq!(cn_numeral_to_int("三"), Some(3));
        assert_eq!(cn_numeral_to_int("两"), Some(2));
        assert_eq!(cn_numeral_to_int("十"), Some(10));
        assert_eq!(cn_numeral_to_int("十一"), Some(11));
        assert_eq!(cn_numeral_to_int("十九"), Some(19));
        assert_eq!(cn_numeral_to_int("二十"), Some(20));
        assert_eq!(cn_numeral_to_int("二十三"), Some(23));
        assert_eq!(cn_numeral_to_int("四十五"), Some(45));
        assert_eq!(cn_numeral_to_int("五十"), Some(50));
        // 非法组合与越界一律不猜
        assert_eq!(cn_numeral_to_int("三三"), None);
        assert_eq!(cn_numeral_to_int("十十"), None);
        assert_eq!(cn_numeral_to_int("六十"), None, "超过 59 不认");
        assert_eq!(cn_numeral_to_int("一百"), None);
        assert_eq!(cn_numeral_to_int(""), None);
    }

    #[test]
    fn chinese_numeral_hours_parse() {
        // 这是「今天下午三点开会」此前被解析成 23:59 的回归测试
        assert_eq!(
            fmt(parse_natural_at("今天下午三点开会", at(9, 0)).unwrap()),
            "2026-12-17 15:00"
        );
        assert_eq!(fmt(parse_natural_at("上午九点", at(8, 0)).unwrap()), "2026-12-17 09:00");
        assert_eq!(fmt(parse_natural_at("十点", at(11, 0)).unwrap()), "2026-12-18 10:00");
        assert_eq!(fmt(parse_natural_at("下午十二点", at(9, 0)).unwrap()), "2026-12-17 12:00");
        assert_eq!(fmt(parse_natural_at("晚上十一点", at(9, 0)).unwrap()), "2026-12-17 23:00");
    }

    #[test]
    fn chinese_numeral_minutes_and_half() {
        // 无上下午标记时不猜：与裸写「10点」→ 10:00 的既有行为一致
        assert_eq!(fmt(parse_natural_at("两点半", at(1, 0)).unwrap()), "2026-12-17 02:30");
        assert_eq!(
            fmt(parse_natural_at("下午两点半", at(9, 0)).unwrap()),
            "2026-12-17 14:30"
        );
        assert_eq!(
            fmt(parse_natural_at("九点四十五", at(1, 0)).unwrap()),
            "2026-12-17 09:45"
        );
        assert_eq!(
            fmt(parse_natural_at("九点四十五分", at(1, 0)).unwrap()),
            "2026-12-17 09:45"
        );
        assert_eq!(
            fmt(parse_natural_at("下午三点半开会", at(9, 0)).unwrap()),
            "2026-12-17 15:30"
        );
    }

    #[test]
    fn diff_before_hour_pattern() {
        // 差十分三点 = 2:50
        assert_eq!(fmt(parse_natural_at("差十分三点", at(1, 0)).unwrap()), "2026-12-17 02:50");
        assert_eq!(
            fmt(parse_natural_at("差二十分下午三点", at(1, 0)).unwrap()),
            "2026-12-17 14:40"
        );
        // 阿拉伯数字写法同样支持
        assert_eq!(fmt(parse_natural_at("差10分9点", at(1, 0)).unwrap()), "2026-12-17 08:50");
    }

    #[test]
    fn chinese_normalization_does_not_mangle_other_text() {
        // 「星期三」里的数字不能被换成阿拉伯数字，否则星期解析会失效
        assert_eq!(normalize_cn_time("星期三"), "星期三");
        assert_eq!(normalize_cn_time("二月三号"), "二月三号");
        assert_eq!(normalize_cn_time("一刻钟后"), "一刻钟后");
        // 只有紧跟点/时/分的才被归一
        assert_eq!(normalize_cn_time("三点"), "3点");
        assert_eq!(normalize_cn_time("十五时"), "15时");
        assert_eq!(normalize_cn_time("四十五分"), "45分");
        // 无法解析的组合保持原样，不猜
        assert_eq!(normalize_cn_time("三三点"), "三三点");
    }

    #[test]
    fn weekday_still_works_with_chinese_digits() {
        // 2026-12-17 是周四，下周一是 12-21
        assert_eq!(
            fmt(parse_natural_at("下周一上午十点", at(9, 0)).unwrap()),
            "2026-12-21 10:00"
        );
    }

    #[test]
    fn out_of_range_chinese_hour_is_rejected() {
        // 二十五点不是合法时刻，不该被硬凑成某个时间
        assert!(parse_natural_at("二十五点", at(9, 0)).is_none());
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

    /// 不带年份的月日取「最近的未来那一天」——这是需求 1「时间无法调整」的根因之一：
    /// 12 月里写「3月5日」若解析成已经过去的 2026-03-05，任务立刻变成逾期，
    /// 用户看到的就是「我明明改了，怎么还是过期」。
    #[test]
    fn bare_month_day_rolls_forward_to_next_year_when_past() {
        assert_eq!(
            fmt(parse_natural_at("3月5日下午2点", at(9, 0)).unwrap()),
            "2027-03-05 14:00"
        );
        assert_eq!(
            fmt(parse_natural_at("1月1日", at(9, 0)).unwrap()),
            "2027-01-01 23:59"
        );
    }

    #[test]
    fn bare_month_day_stays_this_year_when_still_ahead() {
        assert_eq!(
            fmt(parse_natural_at("12月25日", at(9, 0)).unwrap()),
            "2026-12-25 23:59"
        );
        // 今天本身不算「已过」，不该被推到明年
        assert_eq!(
            fmt(parse_natural_at("12月17日", at(9, 0)).unwrap()),
            "2026-12-17 23:59"
        );
    }

    #[test]
    fn explicit_year_never_rolls_forward() {
        // 带完整年份就是明确要那一天，包括过去的日期
        assert_eq!(
            fmt(parse_natural_at("2026-03-05 14:00", at(9, 0)).unwrap()),
            "2026-03-05 14:00"
        );
    }

    #[test]
    fn out_of_range_time_rejected() {
        assert!(parse_natural_at("今天25点", at(9, 0)).is_none());
        assert!(parse_natural_at("今天10点99分", at(9, 0)).is_none());
    }
}
