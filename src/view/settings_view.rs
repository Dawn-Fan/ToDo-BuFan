//! 设置面板：占用右侧详情栏，改完立即生效并落盘。
//!
//! 刻意不做「保存 / 取消」按钮——每一项点下去就写盘并生效，界面上立刻能看到
//! 效果（主题、滚动条、列宽都是这样）。带保存按钮的设置反而会出现
//! 「改了但忘了保存」这种状态不一致。

use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::*;

use super::palette::Palette;
use crate::model::Settings;
use crate::{SettingKey, TodoApp};

/// 整行可点的动作按钮（搬家 / 导出 / 恢复这类要弹系统对话框的操作）。
fn action_row(
    n: usize,
    label: &'static str,
    desc: &'static str,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Window, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(("set_act", n))
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(pal.border)
        .cursor_pointer()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(pal.brand)
                .child(label),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(pal.text_tertiary)
                .child(desc),
        )
}

/// 字节数转可读单位。附件多起来目录能到几百 MB，不换算看不出体量。
fn human_bytes(b: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// 一行设置：左侧名称 + 当前值说明，右侧操作控件。
fn setting_row(
    n: usize,
    label: &'static str,
    desc: &'static str,
    value: String,
    pal: &Palette,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .id(("set_row", n))
        .w_full()
        .py(px(9.0))
        .px(px(10.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .border_1()
        .border_color(pal.border)
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.text)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_tertiary)
                        .child(desc),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(pal.brand)
                        .child(value),
                )
                .child(control),
        )
}

/// 小方按钮（− / + / 切换）。
fn mini_btn(
    id: (&'static str, usize),
    glyph: &'static str,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
    on_click: impl Fn(&mut TodoApp, &mut Context<TodoApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(24.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .border_1()
        .border_color(pal.border)
        .hover(|s| s.bg(pal.hover))
        .on_click(cx.listener(move |this, _, _window, cx| on_click(this, cx)))
        .child(
            div()
                .text_size(px(13.0))
                .text_color(pal.text_secondary)
                .child(glyph),
        )
}

fn stepper(
    n: usize,
    key: SettingKey,
    delta: i32,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(mini_btn(
            ("set_dn", n),
            "−",
            pal,
            cx,
            move |this, cx| this.set_setting(cx, key, delta),
        ))
        .child(mini_btn(
            ("set_up", n),
            "＋",
            pal,
            cx,
            move |this, cx| this.set_setting(cx, key, -delta),
        ))
}

fn section(title: &'static str, pal: &Palette) -> impl IntoElement {
    div()
        .w_full()
        .pt(px(10.0))
        .pb(px(4.0))
        .text_size(px(11.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(pal.text_quaternary)
        .child(title)
}

const SCROLLBAR_NAMES: [&str; 3] = ["滚动时浮现", "悬停时浮现", "常驻可见"];
const VIEW_NAMES: [&str; 4] = ["任务列表", "日历", "甘特图", "统计"];
const ZOOM_NAMES: [&str; 3] = ["日", "周", "月"];

fn toggle_btn(
    n: usize,
    key: SettingKey,
    pal: &Palette,
    cx: &mut Context<TodoApp>,
) -> impl IntoElement {
    mini_btn(("set_cyc", n), "切换", pal, cx, move |this, cx| {
        this.cycle_setting(cx, key);
    })
}

/// 回收站策略的「立即应用」按钮：改完天数 / 条数后点一下，
/// 马上按新策略清一次，用户能立刻看到条数变化而不是等下次启动。
fn apply_btn(pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    div()
        .id("set_apply_trash")
        .h(px(24.0))
        .px(px(9.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .bg(pal.brand_soft)
        .text_size(px(11.5))
        .text_color(pal.brand)
        .hover(|s| s.bg(pal.brand_soft))
        .on_click(cx.listener(|this, _, _window, cx| this.apply_trash_policy(cx)))
        .child("立即清理")
}

pub fn render(app: &TodoApp, pal: &Palette, cx: &mut Context<TodoApp>) -> impl IntoElement {
    let s: &Settings = &app.data.settings;

    let mut body = div()
        .flex_1()
        .min_h(px(0.0))
        .px(px(14.0))
        .pb(px(18.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .overflow_y_scrollbar();

    body = body.child(section("外观", pal));
    body = body.child(setting_row(
        0,
        "主题",
        "深色在夜间更省眼，图表对比度已单独调过",
        if s.dark { "深色" } else { "浅色" }.to_string(),
        pal,
        toggle_btn(0, SettingKey::Dark, pal, cx),
    ));
    body = body.child(setting_row(
        1,
        "滚动条",
        "常驻可见最容易发现还有横向内容——月视图曾因看不见滚动条而被当成拖不动",
        SCROLLBAR_NAMES[s.scrollbar_mode.min(2) as usize].to_string(),
        pal,
        toggle_btn(1, SettingKey::ScrollbarMode, pal, cx),
    ));
    body = body.child(setting_row(
        20,
        "流畅模式",
        "开启后面板改回不透明、去掉卡片阴影，只保留渐变——机器弱或觉得卡时打开，能明显省每帧合成开销",
        if s.smooth_mode { "开" } else { "关" }.to_string(),
        pal,
        toggle_btn(20, SettingKey::SmoothMode, pal, cx),
    ));
    body = body.child(setting_row(
        21,
        "流水线看板",
        "关闭后隐藏图标栏的「流水线」、不再渲染看板列与拖拽层，省每帧开销；需求数据不受影响，随时可再开",
        if s.pipeline_enabled { "开" } else { "关" }.to_string(),
        pal,
        mini_btn(("set_pipeline", 21usize), "切换", pal, cx, |this, cx| {
            this.toggle_pipeline_enabled(cx);
        }),
    ));

    body = body.child(section("启动", pal));
    body = body.child(setting_row(
        2,
        "默认视图",
        "下次打开时进入哪个视图；命令行 --view 优先",
        VIEW_NAMES[s.default_view.min(3) as usize].to_string(),
        pal,
        toggle_btn(2, SettingKey::DefaultView, pal, cx),
    ));
    body = body.child(setting_row(
        3,
        "甘特图默认缩放",
        "命令行 --zoom 优先",
        ZOOM_NAMES[s.default_zoom.min(2) as usize].to_string(),
        pal,
        toggle_btn(3, SettingKey::DefaultZoom, pal, cx),
    ));
    body = body.child(setting_row(
        12,
        "开机自启动",
        "写当前用户的注册表 Run 键。状态以注册表实际内容为准——\
         被组策略或杀软拦下时这里会显示未开启，不会假装成功",
        if s.autostart { "已开启" } else { "未开启" }.to_string(),
        pal,
        mini_btn(("set_autostart", 12usize), "切换", pal, cx, |this, cx| {
            this.toggle_autostart(cx);
        }),
    ));
    body = body.child(setting_row(
        13,
        "点关闭按钮时",
        if s.close_to_taskbar {
            "退到右下角托盘，程序继续运行；双击托盘图标即回，右键有菜单"
        } else {
            "直接退出程序"
        },
        if s.close_to_taskbar { "退到托盘" } else { "直接退出" }.to_string(),
        pal,
        mini_btn(("set_taskbar", 13usize), "切换", pal, cx, |this, cx| {
            this.toggle_close_to_taskbar(cx);
        }),
    ));
    body = body.child(setting_row(
        14,
        "每日摘要",
        "每天第一次打开时，在顶部弹一条「今天该看的」：逾期 / 等我验收 / 被前置阻塞，可一键关",
        if s.daily_digest { "开" } else { "关" }.to_string(),
        pal,
        mini_btn(("set_digest", 14usize), "切换", pal, cx, |this, cx| {
            this.toggle_daily_digest(cx);
        }),
    ));

    body = body.child(section("提醒", pal));
    body = body.child(setting_row(
        4,
        "提醒每档条数",
        "铃铛面板里「等我验收 / 该催了 / 已过期 / 今天 / 未来 7 天」每档最多几条",
        s.reminder_per_group.to_string(),
        pal,
        stepper(4, SettingKey::ReminderPerGroup, -1, pal, cx),
    ));
    body = body.child(setting_row(
        5,
        "催办宽限天数",
        "派出去超过这么多天没回音，就进「该催了」；已过期则不受此限制",
        format!("{} 天", s.chase_grace_days),
        pal,
        stepper(5, SettingKey::ChaseGraceDays, -1, pal, cx),
    ));

    body = body.child(section("界面密度", pal));
    body = body.child(setting_row(
        6,
        "条形标题字数",
        "甘特图条形右侧显示几个字，同时决定月档列宽的估算依据",
        format!("{} 字", s.bar_title_chars),
        pal,
        stepper(6, SettingKey::BarTitleChars, -1, pal, cx),
    ));
    body = body.child(setting_row(
        7,
        "日历每格条数",
        "月历格子里最多列几条，超出显示「+N」",
        s.calendar_cell_max.to_string(),
        pal,
        stepper(7, SettingKey::CalendarCellMax, -1, pal, cx),
    ));
    body = body.child(setting_row(
        11,
        "行内标签上限",
        "任务行直接显示几个标签，其余折成「+N」。标签本身没有上限，但那一行不换行，\
         不折就会把截止日期顶出可视区",
        format!("{} 个", s.tags_per_row),
        pal,
        stepper(11, SettingKey::TagsPerRow, -1, pal, cx),
    ));

    body = body.child(section("数据与回收站", pal));
    body = body.child(setting_row(
        8,
        "回收站保留天数",
        "超出的条目会被永久删除，附件实体一并清掉",
        format!("{} 天", s.trash_keep_days),
        pal,
        stepper(8, SettingKey::TrashKeepDays, -1, pal, cx),
    ));
    body = body.child(setting_row(
        9,
        "回收站保留条数",
        "两个上限同时生效：只按天数会被批量删除撑爆，只按条数会让误删悄悄过期",
        s.trash_keep_count.to_string(),
        pal,
        stepper(9, SettingKey::TrashKeepCount, -1, pal, cx),
    ));
    body = body.child(setting_row(
        10,
        "备份保留份数",
        "每天第一次启动留一份 todos-YYYYMMDD.json",
        format!("{} 份", s.backup_keep),
        pal,
        stepper(10, SettingKey::BackupKeep, -1, pal, cx),
    ));

    body = body.child(section("数据位置与备份", pal));

    // 数据目录单独一块：路径可能很长，需要完整显示 + 换行，不适合塞进 setting_row
    let (dir, relocated) = (app.data_dir_display(), app.is_relocated());
    let usage = app.data_usage();
    body = body.child(
        div()
            .w_full()
            .p(px(10.0))
            .rounded(px(8.0))
            .border_1()
            .border_color(pal.border)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(pal.text_quaternary)
                    .child("当前保存位置"),
            )
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(pal.text)
                    .child(dir.display().to_string()),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(pal.text_tertiary)
                    .child(format!(
                        "{} · {} 个文件{}",
                        human_bytes(usage.bytes),
                        usage.files,
                        if usage.capped { "（数量已达统计上限）" } else { "" }
                    )),
            )
            // 云桌面上最常被问"我导入的附件到底存哪了"——把附件根目录直接摊开显示
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(pal.text_quaternary)
                    .child(format!("附件目录：{}", crate::files::files_root().display())),
            )
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(if relocated { pal.brand } else { pal.text_quaternary })
                    .child(if relocated {
                        "已搬家。指路牌在默认目录的 location.json，别删它；删了会退回读默认位置那份旧数据。"
                            .to_string()
                    } else {
                        "默认位置（%APPDATA%\\todo-bufan）。搬家会复制一份到新目录并保留原件。"
                            .to_string()
                    }),
            ),
    );

    body = body.child(action_row(
        20,
        "更改保存位置…",
        "复制一份到新目录后重启生效；原数据保留不动，失败也不会丢",
        pal,
        cx,
        move |this, window, cx| this.change_data_dir(window, cx),
    ));
    body = body.child(action_row(
        21,
        "打开数据文件夹",
        "在资源管理器里查看，便于自行备份或拷到别的机器",
        pal,
        cx,
        move |this, _window, cx| this.open_data_dir(cx),
    ));
    body = body.child(action_row(
        22,
        "导出备份到…",
        "把数据 + 附件整套复制成一个带时间戳的文件夹",
        pal,
        cx,
        move |this, window, cx| this.export_data(window, cx),
    ));
    body = body.child(action_row(
        23,
        if app.pending_import.is_some() {
            "确认恢复（会先保留当前数据）"
        } else {
            "从备份恢复…"
        },
        "恢复前当前数据会改名保留，选错文件夹也能退回去",
        pal,
        cx,
        move |this, window, cx| {
            if this.pending_import.is_some() {
                this.confirm_import_data(window, cx);
            } else {
                this.begin_import_data(window, cx);
            }
        },
    ));
    if app.pending_restart {
        body = body.child(action_row(
            24,
            "立即重启生效",
            "搬家 / 恢复之后必须重启，数据目录在进程内只解析一次",
            pal,
            cx,
            move |this, _window, cx| this.restart_app(cx),
        ));
    }

    body = body
        .child(
            div()
                .w_full()
                .pt(px(10.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(pal.text_quaternary)
                        .child(format!("回收站现有 {} 项", app.data.trash_count())),
                )
                .child(apply_btn(pal, cx)),
        )
        .child(
            div()
                .w_full()
                .pt(px(6.0))
                .text_size(px(11.0))
                .text_color(pal.text_quaternary)
                .child("所有改动即时生效并写入数据文件，无需保存。"),
        );

    div()
        // 必须显式定宽：右侧栏在 flex 行里，`size_full()` 的宽度会塌成 0
        // ——面板「点了没反应」其实是被渲染成了 0 宽（和详情面板同一个坑）
        .w(px(340.0))
        .h_full()
        .flex_none()
        .flex()
        .flex_col()
        .bg(pal.detail_bg)
        .border_l_1()
        .border_color(pal.separator)
        .child(
            div()
                .h(px(52.0))
                .flex_none()
                .px(px(14.0))
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(pal.separator)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .child(
                            svg()
                                .path(IconName::Settings.path())
                                .size(px(15.0))
                                .flex_none()
                                .text_color(pal.text_secondary),
                        )
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(pal.text)
                                .child("设置"),
                        ),
                )
                .child(mini_btn(("set_close", 0usize), "✕", pal, cx, |this, cx| {
                    this.toggle_settings(cx);
                })),
        )
        .child(body)
}
