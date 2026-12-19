//! 委派 / 交接（纯逻辑，不依赖 GPUI，便于单元测试）。
//!
//! 这个应用是单机无账号的，所以「指派给别人」**不是**把任务送到对方设备上，
//! 而是我自己的一本交接台账：这件事现在不归我做，我在等谁、等到什么时候、
//! 他回了没有。设计取舍都从这一点出发。
//!
//! 核心概念是**球在谁手上**：
//!
//! ```text
//!   我的 ──派给张三──▶ 等张三 ──张三说做完了──▶ 等我验收 ──我确认──▶ 完成
//!                       ▲                        │
//!                       └────────我退回──────────┘
//! ```
//!
//! 状态**不存字段**，全部从事件日志推导。原因是这个仓库真踩过两套定义对不上的坑
//! （见 IMPLEMENTATION-NOTES §4.17「逾期」）：状态一旦存成字段，就会和 `completed`
//! 各自演化、迟早矛盾。

use serde::{Deserialize, Serialize};

/// 一条交接事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandKind {
    /// 我把它交出去（换人也记一条，日志里能看到转手了几次）
    Handed,
    /// 对方反馈做完了，等我验收
    Reported,
    /// 我验收不通过，退回给对方
    Rejected,
}

impl HandKind {
    pub fn label(self) -> &'static str {
        match self {
            HandKind::Handed => "已指派",
            HandKind::Reported => "对方已反馈",
            HandKind::Rejected => "已退回",
        }
    }
}

/// 交接事件。日志按时间追加，最后一条是当前状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandEvent {
    pub at: i64,
    pub kind: HandKind,
    /// 一句话：派给谁、对方说了什么、我为什么不通过
    #[serde(default)]
    pub note: String,
}

/// 事件日志上限。
///
/// 台账记的是「谁欠我什么」，不是聊天记录，留最近 30 条足够回溯；
/// 不设上限的话一个反复退回的任务会无限撑大 JSON 文件。
pub const LOG_CAP: usize = 30;

/// 追加一条事件并裁剪到上限。
pub fn push_event(log: &mut Vec<HandEvent>, ev: HandEvent) {
    log.push(ev);
    if log.len() > LOG_CAP {
        let excess = log.len() - LOG_CAP;
        log.drain(..excess);
    }
}

/// 球在谁手上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandState {
    /// 没有负责人，是我自己的事
    Mine,
    /// 在别人手上，我在等
    Waiting,
    /// 对方说做完了，**等我验收**——委派最容易烂尾的一环
    AwaitingMe,
    /// 已完成
    Done,
}

impl HandState {
    pub fn label(self) -> &'static str {
        match self {
            HandState::Mine => "我的",
            HandState::Waiting => "等对方",
            HandState::AwaitingMe => "等我验收",
            HandState::Done => "已完成",
        }
    }
}

/// 从事件日志推导当前交接状态。
///
/// `owner` 为空白时一律算「我的」，哪怕历史上派过给别人——因为负责人字段被清空
/// 就意味着这件事已经回到我自己手上。
pub fn hand_state(owner: &str, completed: bool, log: &[HandEvent]) -> HandState {
    if completed {
        return HandState::Done;
    }
    if owner.trim().is_empty() {
        return HandState::Mine;
    }
    match log.last().map(|e| e.kind) {
        Some(HandKind::Reported) => HandState::AwaitingMe,
        _ => HandState::Waiting,
    }
}

/// 该催了没有。
///
/// 只在「等对方」时判断，两种触发条件任一成立即可：
/// - 截止时间已经过了；
/// - 距最近一次交接事件超过 `grace_days` 天还没回音（没填截止时靠这条兜底，
///   因为派活不给 deadline 是常态）。
///
/// 「等我验收」不算催——那是我自己欠的，走 `hand_state` 的另一条清单。
pub fn needs_chase(
    owner: &str,
    completed: bool,
    log: &[HandEvent],
    due_at: Option<i64>,
    now: i64,
    grace_days: i64,
) -> bool {
    if hand_state(owner, completed, log) != HandState::Waiting {
        return false;
    }
    if due_at.is_some_and(|d| d < now) {
        return true;
    }
    let grace = grace_days.max(0) * 86_400;
    match log.last() {
        Some(ev) => now - ev.at > grace,
        // 有负责人却没有任何事件：说明是旧数据或手工填的，按「刚派出去」处理，
        // 不因为缺日志就立刻判定该催
        None => false,
    }
}

/// 生成「指派话术」，粘到微信 / 钉钉就能发。
///
/// 这是单机应用能做的那一半：发不出去消息，但可以把措辞组织好。
pub fn assign_text(title: &str, owner: &str, due_text: &str, notes: &str) -> String {
    let mut out = format!("【事项】{title}\n【负责人】{owner}");
    if !due_text.trim().is_empty() {
        out.push_str(&format!("\n【截止】{due_text}"));
    }
    let notes = notes.trim();
    if !notes.is_empty() {
        out.push_str(&format!("\n【说明】{notes}"));
    }
    out.push_str("\n\n完成后回复我一下。");
    out
}

/// 生成「催办话术」。带上原截止日和已等待天数，省得自己翻。
pub fn chase_text(title: &str, owner: &str, due_text: &str, waited_days: i64) -> String {
    let mut out = format!("【事项】{title}\n【负责人】{owner}");
    if !due_text.trim().is_empty() {
        out.push_str(&format!("\n【原定截止】{due_text}"));
    }
    if waited_days > 0 {
        out.push_str(&format!("\n【已等待】{waited_days} 天"));
    }
    out.push_str("\n\n现在进展如何，预计什么时候能好？");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(at: i64, kind: HandKind) -> HandEvent {
        HandEvent { at, kind, note: String::new() }
    }

    #[test]
    fn no_owner_means_mine_even_with_history() {
        // 负责人被清空 = 这件事回到我手上，旧日志不该还把它算成「等别人」
        let log = vec![ev(1000, HandKind::Handed)];
        assert_eq!(hand_state("", false, &log), HandState::Mine);
        assert_eq!(hand_state("   ", false, &log), HandState::Mine);
    }

    #[test]
    fn fresh_assignment_is_waiting() {
        let log = vec![ev(1000, HandKind::Handed)];
        assert_eq!(hand_state("张三", false, &log), HandState::Waiting);
        // 手工填了负责人但没有任何事件，也算在等
        assert_eq!(hand_state("张三", false, &[]), HandState::Waiting);
    }

    #[test]
    fn report_moves_the_ball_to_me() {
        let log = vec![ev(1000, HandKind::Handed), ev(2000, HandKind::Reported)];
        assert_eq!(hand_state("张三", false, &log), HandState::AwaitingMe);
    }

    #[test]
    fn reject_sends_it_back_to_them() {
        let log = vec![
            ev(1000, HandKind::Handed),
            ev(2000, HandKind::Reported),
            ev(3000, HandKind::Rejected),
        ];
        assert_eq!(hand_state("张三", false, &log), HandState::Waiting);
    }

    #[test]
    fn completed_wins_over_the_log() {
        let log = vec![ev(1000, HandKind::Handed), ev(2000, HandKind::Reported)];
        assert_eq!(hand_state("张三", true, &log), HandState::Done);
    }

    #[test]
    fn chase_triggers_on_overdue_or_silence() {
        let now = 10 * 86_400;
        let log = vec![ev(now - 10 * 86_400, HandKind::Handed)];
        // 截止已过 → 该催
        assert!(needs_chase("张三", false, &log, Some(now - 1), now, 7));
        // 没截止但已等 10 天 → 该催
        assert!(needs_chase("张三", false, &log, None, now, 7));
        // 刚派出去 → 不催
        let fresh = vec![ev(now - 86_400, HandKind::Handed)];
        assert!(!needs_chase("张三", false, &fresh, None, now, 7));
    }

    #[test]
    fn never_chase_tasks_that_are_not_waiting() {
        let now = 10 * 86_400;
        let old = vec![ev(0, HandKind::Handed)];
        // 等我验收的事，欠的是我自己，不该进「该催了」
        let reported = vec![ev(0, HandKind::Handed), ev(1, HandKind::Reported)];
        assert!(!needs_chase("张三", false, &reported, Some(2), now, 7));
        assert!(!needs_chase("张三", true, &old, Some(2), now, 7));
        assert!(!needs_chase("", false, &old, Some(2), now, 7));
    }

    #[test]
    fn log_is_capped_oldest_first() {
        let mut log = Vec::new();
        for i in 0..(LOG_CAP as i64 + 10) {
            push_event(&mut log, ev(i, HandKind::Handed));
        }
        assert_eq!(log.len(), LOG_CAP);
        assert_eq!(log.first().unwrap().at, 10, "应丢最旧的，保留最近 30 条");
        assert_eq!(log.last().unwrap().at, LOG_CAP as i64 + 9);
    }

    #[test]
    fn assign_text_includes_everything_needed() {
        let t = assign_text("交付接口文档", "张三", "12月25日 18:00", "按新版模板写");
        assert!(t.contains("交付接口文档"));
        assert!(t.contains("张三"));
        assert!(t.contains("12月25日 18:00"));
        assert!(t.contains("按新版模板写"));
    }

    #[test]
    fn assign_text_skips_empty_sections() {
        let t = assign_text("买猫粮", "李四", "", "   ");
        assert!(!t.contains("【截止】"), "没填截止就不该留一行空的");
        assert!(!t.contains("【说明】"));
        assert!(t.contains("买猫粮"));
    }

    #[test]
    fn chase_text_mentions_wait_time_only_when_positive() {
        let t = chase_text("季度复盘", "王五", "12月20日", 12);
        assert!(t.contains("12 天"));
        assert!(t.contains("12月20日"));
        let t2 = chase_text("季度复盘", "王五", "", 0);
        assert!(!t2.contains("已等待"));
        assert!(!t2.contains("原定截止"));
    }

    #[test]
    fn state_labels_are_distinct() {
        let labels: Vec<_> = [
            HandState::Mine,
            HandState::Waiting,
            HandState::AwaitingMe,
            HandState::Done,
        ]
        .into_iter()
        .map(|s| s.label())
        .collect();
        let mut uniq = labels.clone();
        uniq.sort();
        uniq.dedup();
        assert_eq!(uniq.len(), labels.len(), "状态文案不能撞车，否则清单和提示会混");
    }
}
