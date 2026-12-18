//! 任务依赖（前置关系）的纯逻辑，可单测。
//!
//! 依赖只存「前置」不存「后置」：后置可以反查，双向存一旦不同步就很难修。
//! 本模块负责三件事——把数据收拾成合法的 DAG、算连线端点、找时间冲突。

use crate::model::Todo;

/// 一条依赖连线在甘特图上的端点。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkPoint {
    /// 前置条形右端 x
    pub from_x: f32,
    /// 前置所在行的垂直中心 y
    pub from_y: f32,
    /// 后置条形左端 x
    pub to_x: f32,
    /// 后置所在行的垂直中心 y
    pub to_y: f32,
    /// 两端时间是否冲突
    pub conflict: bool,
}

/// 正交折线的拐点横坐标：从前置右端向右让出 `stub` 后垂直走，再接到后置左端。
pub fn link_bend_x(from_x: f32, to_x: f32, stub: f32) -> f32 {
    let mid = from_x + stub;
    // 后置在前面时，折线要绕到它左边一点，不能压住条形
    if to_x <= from_x {
        from_x + stub.max(to_x - from_x + stub)
    } else {
        mid
    }
}

/// 找出 `todos` 里是否存在依赖环，返回构成环的 ID 序列（找不到返回 None）。
///
/// 用迭代式 DFS，避免深链把栈打爆。
pub fn find_cycle(todos: &[Todo]) -> Option<Vec<u64>> {
    use std::collections::HashMap;

    let ids: Vec<u64> = todos.iter().map(|t| t.id).collect();
    let mut preds: HashMap<u64, Vec<u64>> = HashMap::new();
    for t in todos {
        preds.insert(
            t.id,
            t.deps.iter().copied().filter(|d| ids.contains(d)).collect(),
        );
    }

    // 0=未访问 1=在当前路径上 2=已完成
    let mut state: HashMap<u64, u8> = HashMap::new();
    let mut path: Vec<u64> = Vec::new();

    for &root in &ids {
        if state.get(&root).copied().unwrap_or(0) != 0 {
            continue;
        }
        // 栈元素：(节点, 下一个要访问的前置下标)
        let mut stack: Vec<(u64, usize)> = vec![(root, 0)];
        state.insert(root, 1);
        path.push(root);

        while let Some((node, idx)) = stack.last_mut().cloned() {
            let list = preds.get(&node).cloned().unwrap_or_default();
            if idx < list.len() {
                stack.last_mut().unwrap().1 += 1;
                let next = list[idx];
                match state.get(&next).copied().unwrap_or(0) {
                    1 => {
                        // 回到路径上的节点，说明成环
                        let start = path.iter().position(|p| *p == next).unwrap_or(0);
                        let mut cyc = path[start..].to_vec();
                        cyc.push(next);
                        return Some(cyc);
                    }
                    0 => {
                        state.insert(next, 1);
                        path.push(next);
                        stack.push((next, 0));
                    }
                    _ => {}
                }
            } else {
                state.insert(node, 2);
                path.pop();
                stack.pop();
            }
        }
    }
    None
}

/// 把依赖关系收拾成合法 DAG：去重、去自环、去悬挂引用、破环。
///
/// 破环策略是「保留 ID 较小的那条依赖」——即按 ID 序尝试加入，能让图成环的那条
/// 直接丢弃。策略确定且可复现，`normalize()` 因此保持幂等。
pub fn sanitize(todos: &mut [Todo]) {
    let ids: Vec<u64> = todos.iter().map(|t| t.id).collect();
    for t in todos.iter_mut() {
        t.deps.retain(|d| *d != t.id && ids.contains(d));
        let mut seen: Vec<u64> = Vec::new();
        t.deps.retain(|d| {
            if seen.contains(d) {
                false
            } else {
                seen.push(*d);
                true
            }
        });
        t.deps.sort_unstable();
    }

    // 逐条试探：每次只破掉「最后加入的那条」，直到无环
    loop {
        if find_cycle(todos).is_none() {
            break;
        }
        let mut removed = false;
        'outer: for i in 0..todos.len() {
            let id = todos[i].id;
            for j in 0..todos[i].deps.len() {
                let dep = todos[i].deps[j];
                // 只删 ID 较大的那一端，保证保留较早的任务依赖
                if id <= dep {
                    continue;
                }
                let mut probe: Vec<Todo> = todos.to_vec();
                probe[i].deps.remove(j);
                if find_cycle(&probe).is_none() || probe_len_changed(todos, &probe) {
                    todos[i].deps.remove(j);
                    removed = true;
                    break 'outer;
                }
            }
        }
        if !removed {
            // 兜底：理论上到不了这里，防止死循环
            break;
        }
    }
}

fn probe_len_changed(before: &[Todo], after: &[Todo]) -> bool {
    let b: usize = before.iter().map(|t| t.deps.len()).sum();
    let a: usize = after.iter().map(|t| t.deps.len()).sum();
    a < b
}

/// 删除任务后，清掉其它任务对它的引用。
pub fn drop_reference(todos: &mut [Todo], gone: u64) {
    for t in todos.iter_mut() {
        t.deps.retain(|d| *d != gone);
    }
}

/// 时间冲突：前置的截止晚于后置的开始（后置无开始时间时看它的截止）。
///
/// 只报告，不自动改时间——已确认的产品决策。
pub fn conflicts(todos: &[Todo]) -> Vec<(u64, u64)> {
    use chrono::{DateTime, Local};

    let date = |ts: i64| -> Option<chrono::NaiveDate> {
        DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&Local).date_naive())
    };
    let by_id: std::collections::HashMap<u64, &Todo> =
        todos.iter().map(|t| (t.id, t)).collect();
    let mut out = Vec::new();
    for t in todos {
        let Some(_mine) = t.due_at.or(t.start_at) else { continue };
        let my_start = t.start_at.or(t.due_at).and_then(date);
        for d in &t.deps {
            let Some(p) = by_id.get(d) else { continue };
            let Some(p_due) = p.due_at.or(p.start_at) else { continue };
            let pd = date(p_due);
            if let (Some(ms), Some(pd)) = (my_start, pd) {
                if pd > ms {
                    out.push((p.id, t.id));
                }
            }
        }
    }
    out
}

/// 判断 `id` 是否已经是 `dep` 的（传递）前置——用于阻止加依赖时成环。
pub fn would_cycle(todos: &[Todo], id: u64, dep: u64) -> bool {
    if id == dep {
        return true;
    }
    let by_id: std::collections::HashMap<u64, &Todo> =
        todos.iter().map(|t| (t.id, t)).collect();
    // 从 dep 出发沿前置链走，能到 id 就说明加上后会成环
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![dep];
    while let Some(cur) = stack.pop() {
        if cur == id {
            return true;
        }
        if !seen.insert(cur) {
            continue;
        }
        if let Some(t) = by_id.get(&cur) {
            stack.extend(t.deps.iter().copied());
        }
    }
    false
}

/// 一个可点击的前置候选。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// 点击时实际使用的任务 ID（同名多个时取最早创建的那个）
    pub id: u64,
    /// 芯片上显示的文字
    pub label: String,
    /// 同名任务数量，>1 时点击要提示用户
    pub same_title: usize,
}

/// 标题归并用的键：去掉首尾空白，并把内部连续的空白压成一个空格。
///
/// 「22点 签到」和「22点  签到」在界面上看起来完全一样，按精确字符串归并
/// 会留下两个一模一样的芯片，用户只会认为程序坏了。
pub fn title_key(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut in_space = false;
    for ch in title.trim().chars() {
        if ch.is_whitespace() {
            in_space = true;
            continue;
        }
        if in_space && !out.is_empty() {
            out.push(' ');
        }
        in_space = false;
        out.push(ch);
    }
    out
}

/// 按标题归并候选，避免界面上出现多个一模一样的芯片。
///
/// 输入是 `(任务 ID, 标题)`，按 `title_key` 分组（忽略空白差异）：
/// - 只出现一次 → 芯片就是标题
/// - 出现多次 → 合并成一个芯片，标注 `标题 ×N`，ID 取最小的那个（即最早创建的）
pub fn dedup_candidates(items: &[(u64, String)]) -> Vec<Candidate> {
    let mut out: Vec<(String, Candidate)> = Vec::new();
    for (id, title) in items {
        let key = title_key(title);
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some((_, existing)) => {
                existing.same_title += 1;
                // 取更早创建（ID 更小）的那个作为目标
                if *id < existing.id {
                    existing.id = *id;
                }
            }
            None => out.push((
                key,
                Candidate { id: *id, label: title.trim().to_string(), same_title: 1 },
            )),
        }
    }
    // 归并完再统一标注数量，避免第一遍不知道有几条
    out.into_iter()
        .map(|(_, mut c)| {
            if c.same_title > 1 {
                c.label = format!("{} ×{}", c.label, c.same_title);
            }
            c
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{INBOX_LIST_ID, Priority};

    fn t(id: u64, deps: &[u64]) -> Todo {
        let mut todo = Todo::new(id, format!("任务{id}"), INBOX_LIST_ID, None, Priority::None);
        todo.deps = deps.to_vec();
        todo
    }

    #[test]
    fn dedup_collapses_same_title() {
        let items = vec![
            (7u64, "22点 签到".to_string()),
            (3, "22点 签到".to_string()),
            (11, "22点 签到".to_string()),
            (5, "写周报".to_string()),
        ];
        let got = dedup_candidates(&items);
        assert_eq!(got.len(), 2, "三个同名应合成一个芯片");
        assert_eq!(got[0].label, "22点 签到 ×3");
        assert_eq!(got[0].id, 3, "应取 ID 最小（最早创建）的那个");
        assert_eq!(got[0].same_title, 3);
        assert_eq!(got[1].label, "写周报", "不重复的标题不加数量");
        assert_eq!(got[1].same_title, 1);
    }

    #[test]
    fn title_key_ignores_whitespace_differences() {
        assert_eq!(title_key("22点 签到"), "22点 签到");
        assert_eq!(title_key("22点  签到"), "22点 签到", "连续空格应压成一个");
        assert_eq!(title_key("  写周报  "), "写周报", "首尾空白应去掉");
        assert_eq!(title_key("写\t周报"), "写 周报");
        // 真实数据里就出现过这种只差空白的同名任务
        assert_eq!(title_key("22点 签到"), title_key("22点  签到"));
    }

    #[test]
    fn dedup_groups_titles_that_differ_only_by_whitespace() {
        let items = vec![
            (1u64, "22点 签到".to_string()),
            (2, "22点  签到".to_string()),
            (3, " 22点 签到 ".to_string()),
        ];
        let got = dedup_candidates(&items);
        assert_eq!(got.len(), 1, "只差空白的标题应归并成一个芯片");
        assert_eq!(got[0].label, "22点 签到 ×3");
        assert_eq!(got[0].id, 1);
    }

    #[test]
    fn dedup_keeps_order_and_handles_empty() {
        assert!(dedup_candidates(&[]).is_empty());
        let items = vec![
            (2u64, "乙".to_string()),
            (1, "甲".to_string()),
        ];
        let got = dedup_candidates(&items);
        assert_eq!(
            got.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            vec!["乙", "甲"],
            "应保持首次出现的顺序"
        );
    }

    #[test]
    fn no_deps_has_no_cycle() {
        let todos = vec![t(1, &[]), t(2, &[]), t(3, &[1])];
        assert_eq!(find_cycle(&todos), None);
    }

    #[test]
    fn detects_self_loop() {
        let todos = vec![t(1, &[1])];
        let cyc = find_cycle(&todos).expect("自环应被检出");
        assert_eq!(cyc.first().copied(), Some(1));
    }

    #[test]
    fn detects_two_node_cycle() {
        let todos = vec![t(1, &[2]), t(2, &[1])];
        let cyc = find_cycle(&todos).expect("二元环应被检出");
        assert_eq!(cyc.len(), 3, "环路径应回到起点");
        assert_eq!(cyc.first(), cyc.last());
    }

    #[test]
    fn detects_long_cycle() {
        let todos = vec![t(1, &[3]), t(2, &[1]), t(3, &[2]), t(4, &[2])];
        let cyc = find_cycle(&todos).expect("三元环应被检出");
        assert_eq!(cyc.first(), cyc.last());
        assert!(cyc.len() >= 3);
    }

    #[test]
    fn ignores_dangling_reference_when_looking_for_cycles() {
        // 指向不存在任务的引用不该被当成环
        let todos = vec![t(1, &[999])];
        assert_eq!(find_cycle(&todos), None);
    }

    #[test]
    fn sanitize_removes_self_and_duplicate_refs() {
        let mut todos = vec![t(1, &[1, 2, 2, 3]), t(2, &[]), t(3, &[])];
        sanitize(&mut todos);
        assert_eq!(todos[0].deps, vec![2, 3], "自环与重复应被清掉并排序");
    }

    #[test]
    fn sanitize_removes_dangling_refs() {
        let mut todos = vec![t(1, &[77]), t(2, &[])];
        sanitize(&mut todos);
        assert!(todos[0].deps.is_empty(), "指向不存在任务的引用应被清掉");
    }

    #[test]
    fn sanitize_breaks_cycle_and_keeps_dag() {
        let mut todos = vec![t(1, &[2]), t(2, &[1]), t(3, &[1, 2])];
        sanitize(&mut todos);
        assert_eq!(find_cycle(&todos), None, "收拾完不应再有环");
    }

    #[test]
    fn sanitize_is_idempotent() {
        let mut todos = vec![t(1, &[2, 2, 1]), t(2, &[1, 3]), t(3, &[3, 1])];
        sanitize(&mut todos);
        let once = todos.clone();
        let mut again = once.clone();
        sanitize(&mut again);
        assert_eq!(
            once.iter().map(|x| x.deps.clone()).collect::<Vec<_>>(),
            again.iter().map(|x| x.deps.clone()).collect::<Vec<_>>(),
            "重复收拾结果应一致"
        );
        assert_eq!(find_cycle(&again), None);
    }

    #[test]
    fn drop_reference_clears_back_edges() {
        // 任务 2 依赖 1；任务 3 依赖 1 和 2
        let mut todos = vec![t(1, &[]), t(2, &[1]), t(3, &[1, 2])];
        drop_reference(&mut todos, 1);
        assert_eq!(todos[1].deps, Vec::<u64>::new(), "只依赖 1 的任务引用应被清空");
        assert_eq!(todos[2].deps, vec![2], "对已删任务的引用清掉，其它保留");
    }

    #[test]
    fn would_cycle_catches_direct_and_transitive() {
        // 现有链：2 依赖 1，3 依赖 2
        let todos = vec![t(1, &[]), t(2, &[1]), t(3, &[2])];
        // 给 1 加前置 2：2 已经（间接）依赖 1，会成环
        assert!(would_cycle(&todos, 1, 2));
        assert!(would_cycle(&todos, 1, 3), "传递环也要拦住");
        assert!(would_cycle(&todos, 5, 5), "自环应拒绝");
        // 3 已经是 2 的后置，反过来让 3 成为 2 的前置同样成环
        assert!(would_cycle(&todos, 2, 3), "反向加依赖会成环");
        // 给 3 加前置 1 是安全的（1 不依赖任何人）
        assert!(!would_cycle(&todos, 3, 1));
    }

    #[test]
    fn link_bend_x_stays_right_of_predecessor() {
        let bend = link_bend_x(100.0, 260.0, 12.0);
        assert!(bend > 100.0 && bend < 260.0, "正常情况拐点应在两条形之间");
        // 后置在前（跨行回指）时拐点要绕出去，不能落在两者优先级之间
        let back = link_bend_x(300.0, 120.0, 12.0);
        assert!(back > 300.0, "回指时拐点应越过前置右端，实际 {back}");
    }

    #[test]
    fn conflicts_reports_only_real_overlap() {
        use crate::model::parse_due;
        let mut a = t(1, &[]);
        a.due_at = Some(parse_due("2026-12-20 18:00").unwrap());
        let mut b = t(2, &[1]);
        b.start_at = Some(parse_due("2026-12-15 09:00").unwrap());
        b.due_at = Some(parse_due("2026-12-16 18:00").unwrap());
        // a 的截止(12-20) 晚于 b 的开始(12-15) → 冲突
        let c = conflicts(&[a.clone(), b.clone()]);
        assert_eq!(c, vec![(1, 2)]);

        // 顺序合理时不该报冲突
        let mut b2 = b.clone();
        b2.start_at = Some(parse_due("2026-12-22 09:00").unwrap());
        b2.due_at = Some(parse_due("2026-12-23 18:00").unwrap());
        assert!(conflicts(&[a, b2]).is_empty());
    }

    #[test]
    fn conflicts_skip_tasks_without_dates() {
        let a = t(1, &[]);
        let mut b = t(2, &[1]);
        b.due_at = None;
        assert!(conflicts(&[a, b]).is_empty(), "没有日期的任务不该报时间冲突");
    }
}
