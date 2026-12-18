//! 数据规模基准：验证「单文件 JSON 够不够用」这个问题，用数字回答而不是感觉。
//!
//! 跑法（仓库根目录）：
//!
//! ```bash
//! cd testkit && cargo test --release --bench_scale -- --ignored --nocapture
//! ```
//!
//! 这些用例标了 `#[ignore]`：它们断言的是**很宽松的上界**，目的是别在 pre-commit
//! 里因为机器负载抖动而偶发失败；真正要看的是打印出来的数字。

use std::time::Instant;

use testkit::model::{AppData, Priority, Subtask, TagDef, TaskList, Todo};

/// 造一批贴近真实使用形态的任务：中文标题、部分有备注、部分有子任务和标签。
fn fixture(count: usize) -> AppData {
    let mut data = AppData::default();
    data.lists = (1..=6u64)
        .map(|i| TaskList {
            id: i,
            name: format!("清单{i}"),
            color: 0x4A7BF7,
            icon: "folder".into(),
            archived: false,
            order: i as i64,
            attachments: Vec::new(),
        })
        .collect();
    data.tags = (0..12u64)
        .map(|i| TagDef {
            name: format!("标签{i}"),
            color: 0x4A7BF7,
        })
        .collect();

    let base = 1_700_000_000i64;
    for i in 0..count {
        let mut t = Todo::new(
            i as u64 + 1,
            format!("任务{i}：需要跟进一下这个季度的复盘材料并交付给相关同事"),
            (i % 6) as u64 + 1,
            Some(base + (i as i64 % 400) * 86_400),
            [Priority::High, Priority::Medium, Priority::Low, Priority::None][i % 4],
        );
        t.start_at = t.due_at.map(|d| d - 3 * 86_400);
        if i % 3 == 0 {
            t.notes = "这是一段中等长度的备注，实际使用中往往还会粘贴会议记录和链接，\
所以按几百字节来估比较接近真实情况。"
                .repeat(2);
        }
        if i % 4 == 0 {
            t.subtasks = (0..3)
                .map(|s| Subtask::new(s, format!("子任务{s}")))
                .collect();
        }
        if i % 5 == 0 {
            t.tags = vec!["重要".into(), "汇报".into()];
        }
        if i % 7 == 0 {
            t.completed = true;
        }
        if i > 0 {
            t.deps = vec![(i - 1) as u64];
        }
        data.todos.push(t);
    }
    data.next_id = count as u64 + 1;
    data.normalize();
    data
}

fn report(count: usize) {
    let data = fixture(count);

    let t = Instant::now();
    let text = serde_json::to_string_pretty(&data).unwrap();
    let ser = t.elapsed();

    let t = Instant::now();
    let back: AppData = serde_json::from_str(&text).unwrap();
    let de = t.elapsed();
    assert_eq!(back.todos.len(), count, "往返后任务数必须一致");

    let t = Instant::now();
    let mut hits = 0usize;
    for day in 0..42i64 {
        let target = 1_700_000_000i64 + day * 86_400;
        hits += data
            .todos
            .iter()
            .filter(|x| x.due_at == Some(target))
            .count();
    }
    let scan = t.elapsed();

    println!(
        "  {:>6} 条 | 文件 {:>7.1} KB | 序列化 {:>8.2} ms | 反序列化 {:>8.2} ms | \
         42 次全表扫描 {:>7.3} ms | 命中 {hits}",
        count,
        text.len() as f64 / 1024.0,
        ser.as_secs_f64() * 1000.0,
        de.as_secs_f64() * 1000.0,
        scan.as_secs_f64() * 1000.0,
    );
}

#[test]
#[ignore = "基准测试，手动跑：cargo test --release bench_scale -- --ignored --nocapture"]
fn bench_scale() {
    println!("单文件 JSON 规模基准（release）\n");
    for n in [500usize, 2_000, 5_000, 10_000, 30_000] {
        report(n);
    }

    // 宽松上界：只挡「量级失控」，不做精确计时断言，免得在 pre-commit 里偶发误报
    let data = fixture(10_000);
    let text = serde_json::to_string_pretty(&data).unwrap();
    assert!(text.len() < 40 * 1024 * 1024, "10k 任务的文件不应超过 40MB");

    let t = Instant::now();
    let _: AppData = serde_json::from_str(&text).unwrap();
    assert!(
        t.elapsed().as_millis() < 3_000,
        "10k 任务加载不应超过 3 秒"
    );
}
