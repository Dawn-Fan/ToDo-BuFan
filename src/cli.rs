//! 启动参数解析（纯逻辑，不依赖 GPUI，便于单元测试）。
//!
//! 支持的写法：`--key=value` 与 `--key value` 两种形式等价。
//!
//! ```text
//! --view=tasks|calendar|gantt|pipeline|stats|people   启动后直接进入指定视图
//! --nav=all|today|overdue|awaiting|next7|inbox|done|trash|list:<id>|tag:<名称>
//! --data=<路径>                改用指定的数据文件（不写则用默认位置）
//! --dark                       以深色主题启动
//! --help, -h                   显示用法
//! ```
//!
//! 解析失败返回 `Err(中文说明)`，由调用方降级为默认参数并把说明显示在提示条里，
//! 避免因为一个拼错的参数导致程序起不来。

/// 启动后要进入的视图。定义在 [`crate::views`]，图标栏与主区路由共用同一份。
pub use crate::views::MainView as ViewArg;

/// 启动后要选中的导航项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavArg {
    /// 智能清单，名称由 [`crate::logic::SmartList::from_name`] 校验
    Smart(String),
    /// 自定义清单 ID
    List(u64),
    /// 标签名
    Tag(String),
}

impl NavArg {
    /// 解析导航参数。`list:` 与 `tag:` 前缀区分自定义清单与标签。
    pub fn parse(raw: &str) -> Result<NavArg, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("--nav 的值不能为空".to_string());
        }
        if let Some(rest) = raw.strip_prefix("list:") {
            let id: u64 = rest
                .trim()
                .parse()
                .map_err(|_| format!("--nav=list: 后面应为清单 ID（数字），收到「{rest}」"))?;
            return Ok(NavArg::List(id));
        }
        if let Some(rest) = raw.strip_prefix("tag:") {
            let name = rest.trim();
            if name.is_empty() {
                return Err("--nav=tag: 后面应为标签名".to_string());
            }
            return Ok(NavArg::Tag(name.to_string()));
        }
        Ok(NavArg::Smart(raw.to_ascii_lowercase()))
    }
}

/// 解析后的启动参数。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchArgs {
    pub view: Option<ViewArg>,
    pub nav: Option<NavArg>,
    pub data: Option<String>,
    /// 甘特图缩放档位：0=日 1=周 2=月
    pub zoom: Option<u8>,
    /// 甘特图窗口锚点日期原文，交给时间解析处理
    pub date: Option<String>,
    /// 甘特图显示已完成任务（关掉默认的「隐藏已完成」）
    pub show_completed: bool,
    /// 甘特图只显示逾期未完成
    pub only_overdue: bool,
    /// 甘特图优先级白名单，逗号分隔：high / medium / low / none（也接受高中低无）
    pub priorities: Option<Vec<String>>,
    pub dark: bool,
    /// 启动即打开设置面板。除了方便，更重要的是它让
    /// 「面板渲染是否正确」这件事可以不依赖鼠标点击来验证。
    pub settings: bool,
    pub help: bool,
}

/// 把缩放档位文本换算成内部编号。
pub fn parse_zoom(text: &str) -> Option<u8> {
    match text.trim().to_ascii_lowercase().as_str() {
        "day" | "0" | "日" => Some(0),
        "week" | "1" | "周" => Some(1),
        "month" | "2" | "月" => Some(2),
        _ => None,
    }
}

/// 把优先级写法归一成 high / medium / low / none，无法识别返回 None。
pub fn normalize_priority(text: &str) -> Option<&'static str> {
    match text.trim().to_ascii_lowercase().as_str() {
        "high" | "h" | "高" | "紧急" => Some("high"),
        "medium" | "mid" | "m" | "中" => Some("medium"),
        "low" | "l" | "低" => Some("low"),
        "none" | "n" | "无" | "没有" => Some("none"),
        _ => None,
    }
}

/// 解析逗号分隔的优先级列表，去重并保持出现顺序。
pub fn parse_priority_list(text: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split(',') {
        if part.trim().is_empty() {
            return Err("--priority 里有空的取值".to_string());
        }
        let name = normalize_priority(part)
            .ok_or_else(|| format!("未知的优先级「{}」", part.trim()))?;
        if !out.iter().any(|x| x == name) {
            out.push(name.to_string());
        }
    }
    if out.is_empty() {
        return Err("--priority 至少要给一个档位".to_string());
    }
    Ok(out)
}

/// 用法说明文本。
pub const USAGE: &str = "\
用法：todo-bufan [参数]

  --view=tasks|calendar|gantt|pipeline|stats|people  启动后直接进入指定视图
  --settings                  启动即打开设置面板
  --nav=<导航>                all | today | overdue | awaiting | next7 | inbox
                              | done | trash | list:<ID> | tag:<名称>
  --zoom=day|week|month       甘特图缩放档位（配合 --view=gantt 使用）
  --date=<日期>               甘特图窗口锚点，支持 2027-01-05 或「下周一」这类写法
  --show-completed            甘特图显示已完成任务（默认隐藏）
  --only-overdue              甘特图只显示逾期未完成
  --priority=<列表>           甘特图优先级白名单，逗号分隔：high,medium,low,none
  --data=<路径>               改用指定的数据文件
  --dark                      以深色主题启动
  --help, -h                  显示本说明

参数也可写成「--key value」的形式。";

/// 解析命令行参数（不含程序名）。
pub fn parse<I, S>(args: I) -> Result<LaunchArgs, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = LaunchArgs::default();
    let mut iter = args.into_iter().peekable();

    while let Some(raw) = iter.next() {
        let raw = raw.as_ref();
        if raw == "-h" || raw == "--help" {
            out.help = true;
            continue;
        }
        if raw == "--dark" {
            out.dark = true;
            continue;
        }
        if raw == "--settings" {
            out.settings = true;
            continue;
        }
        if raw == "--show-completed" {
            out.show_completed = true;
            continue;
        }
        if raw == "--only-overdue" {
            out.only_overdue = true;
            continue;
        }
        if !raw.starts_with("--") {
            return Err(format!("无法识别的参数「{raw}」，参数应以 -- 开头"));
        }

        // 拆成 --key / value 两种来源：内联等号，或下一个参数
        let (key, inline) = match raw.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (raw, None),
        };

        // 需要取值的参数：内联优先，否则吃掉下一个参数
        let mut take_value = |key: &str| -> Result<String, String> {
            if let Some(v) = inline.clone() {
                return Ok(v);
            }
            iter.next()
                .map(|s| s.as_ref().to_string())
                .ok_or_else(|| format!("参数 {key} 缺少取值"))
        };

        match key {
            "--view" => {
                let v = take_value(key)?;
                let view = ViewArg::parse(&v)
                    .ok_or_else(|| format!("未知的视图「{v}」，可选 tasks / calendar / gantt / pipeline / stats / people"))?;
                out.view = Some(view);
            }
            "--nav" => {
                let v = take_value(key)?;
                out.nav = Some(NavArg::parse(&v)?);
            }
            "--data" => {
                let v = take_value(key)?;
                if v.trim().is_empty() {
                    return Err("--data 缺少文件路径".to_string());
                }
                out.data = Some(v);
            }
            "--zoom" => {
                let v = take_value(key)?;
                out.zoom = Some(
                    parse_zoom(&v)
                        .ok_or_else(|| format!("未知的缩放档位「{v}」，可选 day / week / month"))?,
                );
            }
            "--date" => {
                let v = take_value(key)?;
                if v.trim().is_empty() {
                    return Err("--date 缺少日期".to_string());
                }
                out.date = Some(v);
            }
            "--priority" => {
                let v = take_value(key)?;
                out.priorities = Some(parse_priority_list(&v)?);
            }
            other => return Err(format!("未知的参数「{other}」")),
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<LaunchArgs, String> {
        parse(args.iter().copied())
    }

    #[test]
    fn empty_args_yield_defaults() {
        let a = p(&[]).expect("空参数应解析成功");
        assert_eq!(a, LaunchArgs::default());
        assert!(!a.dark && !a.help);
    }

    #[test]
    fn parses_inline_view() {
        let a = p(&["--view=gantt"]).unwrap();
        assert_eq!(a.view, Some(ViewArg::Gantt));
    }

    #[test]
    fn parses_spaced_view() {
        let a = p(&["--view", "stats"]).unwrap();
        assert_eq!(a.view, Some(ViewArg::Stats));
    }

    #[test]
    fn view_name_is_case_insensitive_and_accepts_aliases() {
        assert_eq!(ViewArg::parse("GANTT"), Some(ViewArg::Gantt));
        assert_eq!(ViewArg::parse(" task "), Some(ViewArg::Tasks));
        assert_eq!(ViewArg::parse("statistics"), Some(ViewArg::Stats));
        assert_eq!(ViewArg::parse("chart"), Some(ViewArg::Gantt));
    }

    #[test]
    fn view_names_are_all_recognized() {
        for expect in ViewArg::ALL {
            assert_eq!(
                ViewArg::parse(expect.key()),
                Some(expect),
                "{} 应可解析",
                expect.key()
            );
            assert!(
                USAGE.contains(expect.key()),
                "用法说明里应列出 --view={}",
                expect.key()
            );
        }
    }

    #[test]
    fn view_labels_are_distinct_and_chinese() {
        let labels = ViewArg::ALL.map(|v| v.formal_name());
        assert_eq!(
            labels,
            ["任务列表", "日历", "甘特图", "流水线看板", "统计", "人员档案"]
        );
        // 提示条里出现的是正式名，不能和图标栏小字混用
        assert_ne!(ViewArg::Tasks.formal_name(), ViewArg::Tasks.rail_label());
    }

    #[test]
    fn unknown_view_is_rejected() {
        let err = p(&["--view=kanban"]).unwrap_err();
        assert!(err.contains("kanban"), "错误信息应带上原始取值：{err}");
    }

    #[test]
    fn unknown_flag_is_rejected() {
        let err = p(&["--nope"]).unwrap_err();
        assert!(err.contains("--nope"));
    }

    #[test]
    fn bare_positional_is_rejected() {
        let err = p(&["gantt"]).unwrap_err();
        assert!(err.contains("gantt"));
    }

    #[test]
    fn missing_value_is_rejected() {
        let err = p(&["--view"]).unwrap_err();
        assert!(err.contains("缺少取值"), "{err}");
    }

    #[test]
    fn dark_and_help_flags() {
        let a = p(&["--dark", "-h"]).unwrap();
        assert!(a.dark);
        assert!(a.help);

        let b = p(&["--help"]).unwrap();
        assert!(b.help);
    }

    #[test]
    fn parses_smart_nav() {
        assert_eq!(
            p(&["--nav=today"]).unwrap().nav,
            Some(NavArg::Smart("today".into()))
        );
        // 大写应被归一化
        assert_eq!(
            p(&["--nav=Next7"]).unwrap().nav,
            Some(NavArg::Smart("next7".into()))
        );
    }

    #[test]
    fn parses_list_nav() {
        assert_eq!(
            p(&["--nav=list:12"]).unwrap().nav,
            Some(NavArg::List(12))
        );
    }

    #[test]
    fn rejects_non_numeric_list_id() {
        let err = p(&["--nav=list:abc"]).unwrap_err();
        assert!(err.contains("abc"), "{err}");
    }

    #[test]
    fn parses_tag_nav_keeping_case() {
        assert_eq!(
            p(&["--nav=tag:工作"]).unwrap().nav,
            Some(NavArg::Tag("工作".into()))
        );
    }

    #[test]
    fn rejects_empty_nav() {
        assert!(p(&["--nav="]).is_err());
        assert!(NavArg::parse("  ").is_err());
        assert!(NavArg::parse("tag:  ").is_err());
    }

    #[test]
    fn parses_data_path() {
        let a = p(&["--data=D:/tmp/fixture.json"]).unwrap();
        assert_eq!(a.data.as_deref(), Some("D:/tmp/fixture.json"));
    }

    #[test]
    fn rejects_empty_data_path() {
        assert!(p(&["--data="]).is_err());
    }

    #[test]
    fn combines_all_options() {
        let a = p(&["--view=gantt", "--nav=list:3", "--data=/tmp/a.json", "--dark"]).unwrap();
        assert_eq!(a.view, Some(ViewArg::Gantt));
        assert_eq!(a.nav, Some(NavArg::List(3)));
        assert_eq!(a.data.as_deref(), Some("/tmp/a.json"));
        assert!(a.dark);
    }

    #[test]
    fn last_option_wins() {
        let a = p(&["--view=tasks", "--view=stats"]).unwrap();
        assert_eq!(a.view, Some(ViewArg::Stats), "重复参数以最后一次为准");
    }

    #[test]
    fn inline_value_may_contain_equals() {
        let a = p(&["--data=C:/a=b/todos.json"]).unwrap();
        assert_eq!(a.data.as_deref(), Some("C:/a=b/todos.json"));
    }

    #[test]
    fn zoom_accepts_names_numbers_and_chinese() {
        assert_eq!(parse_zoom("day"), Some(0));
        assert_eq!(parse_zoom("WEEK"), Some(1));
        assert_eq!(parse_zoom(" month "), Some(2));
        assert_eq!(parse_zoom("0"), Some(0));
        assert_eq!(parse_zoom("2"), Some(2));
        assert_eq!(parse_zoom("日"), Some(0));
        assert_eq!(parse_zoom("月"), Some(2));
        assert_eq!(parse_zoom("quarter"), None);
    }

    #[test]
    fn zoom_and_date_parse_from_args() {
        let a = p(&["--zoom=day"]).unwrap();
        assert_eq!(a.zoom, Some(0));
        let b = p(&["--zoom", "month", "--date", "2027-01-05"]).unwrap();
        assert_eq!(b.zoom, Some(2));
        assert_eq!(b.date.as_deref(), Some("2027-01-05"));
    }

    #[test]
    fn unknown_zoom_and_empty_date_are_rejected() {
        let err = p(&["--zoom=quarter"]).unwrap_err();
        assert!(err.contains("quarter"), "报错应带上收到的值：{err}");
        assert!(p(&["--date="]).is_err());
        assert!(p(&["--date"]).is_err());
    }

    #[test]
    fn filter_flags_are_opt_in() {
        let a = p(&[]).unwrap();
        assert!(!a.show_completed && !a.only_overdue, "默认隐藏已完成、不只看逾期");
        let b = p(&["--show-completed", "--only-overdue"]).unwrap();
        assert!(b.show_completed && b.only_overdue);
    }

    #[test]
    fn priority_normalizes_aliases_and_dedups() {
        assert_eq!(normalize_priority("HIGH"), Some("high"));
        assert_eq!(normalize_priority(" 中 "), Some("medium"));
        assert_eq!(normalize_priority("l"), Some("low"));
        assert_eq!(normalize_priority("没有"), Some("none"));
        assert_eq!(normalize_priority("urgent"), None);

        let got = parse_priority_list("high, 高 ,medium").unwrap();
        assert_eq!(got, vec!["high".to_string(), "medium".to_string()], "重复项应合并");
    }

    #[test]
    fn priority_flag_parses_and_rejects_bad_values() {
        let a = p(&["--priority=none,low"]).unwrap();
        assert_eq!(
            a.priorities,
            Some(vec!["none".to_string(), "low".to_string()])
        );
        assert!(p(&["--priority=urgent"]).is_err());
        assert!(p(&["--priority=high,,low"]).is_err(), "空取值应报错而不是静默忽略");
        assert!(p(&["--priority="]).is_err());
    }

    #[test]
    fn usage_mentions_every_option() {
        for key in [
            "--view",
            "--nav",
            "--data",
            "--zoom",
            "--date",
            "--show-completed",
            "--only-overdue",
            "--priority",
            "--dark",
            "--help",
        ] {
            assert!(USAGE.contains(key), "用法说明应提到 {key}");
        }
    }

    /// 阶段 B 加「已过期」时漏了这行说明，补一道锁：智能清单增减必须同步用法文本。
    #[test]
    fn usage_lists_every_smart_list() {
        for list in crate::logic::SmartList::all() {
            assert!(
                USAGE.contains(list.key()),
                "用法说明应提到 --nav={}",
                list.key()
            );
        }
    }
}
