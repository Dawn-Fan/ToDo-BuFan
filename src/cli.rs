//! 启动参数解析（纯逻辑，不依赖 GPUI，便于单元测试）。
//!
//! 支持的写法：`--key=value` 与 `--key value` 两种形式等价。
//!
//! ```text
//! --view=tasks|gantt|stats     启动后直接进入指定视图
//! --nav=all|today|next7|inbox|done|list:<id>|tag:<名称>
//! --data=<路径>                改用指定的数据文件（不写则用默认位置）
//! --dark                       以深色主题启动
//! --help, -h                   显示用法
//! ```
//!
//! 解析失败返回 `Err(中文说明)`，由调用方降级为默认参数并把说明显示在提示条里，
//! 避免因为一个拼错的参数导致程序起不来。

/// 启动后要进入的视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewArg {
    Tasks,
    Gantt,
    Stats,
}

impl ViewArg {
    /// 解析视图名；未知名称返回 `None`。
    pub fn parse(name: &str) -> Option<ViewArg> {
        match name.trim().to_ascii_lowercase().as_str() {
            "tasks" | "task" | "list" => Some(ViewArg::Tasks),
            "gantt" | "chart" => Some(ViewArg::Gantt),
            "stats" | "stat" | "statistics" => Some(ViewArg::Stats),
            _ => None,
        }
    }

    /// 界面展示用的中文名。
    pub fn label(self) -> &'static str {
        match self {
            ViewArg::Tasks => "任务列表",
            ViewArg::Gantt => "甘特图",
            ViewArg::Stats => "统计",
        }
    }
}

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
    pub dark: bool,
    pub help: bool,
}

/// 用法说明文本。
pub const USAGE: &str = "\
用法：dida-gpui [参数]

  --view=tasks|gantt|stats    启动后直接进入指定视图
  --nav=<导航>                all | today | next7 | inbox | done | list:<ID> | tag:<名称>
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
                    .ok_or_else(|| format!("未知的视图「{v}」，可选 tasks / gantt / stats"))?;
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
        for (name, expect) in [
            ("tasks", ViewArg::Tasks),
            ("gantt", ViewArg::Gantt),
            ("stats", ViewArg::Stats),
        ] {
            assert_eq!(ViewArg::parse(name), Some(expect), "{name} 应可解析");
        }
    }

    #[test]
    fn view_labels_are_distinct_and_chinese() {
        let labels = [
            ViewArg::Tasks.label(),
            ViewArg::Gantt.label(),
            ViewArg::Stats.label(),
        ];
        assert_eq!(labels, ["任务列表", "甘特图", "统计"]);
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
    fn usage_mentions_every_option() {
        for key in ["--view", "--nav", "--data", "--dark", "--help"] {
            assert!(USAGE.contains(key), "用法说明应提到 {key}");
        }
    }
}
