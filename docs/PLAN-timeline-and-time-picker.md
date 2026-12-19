# 时间轴重做与滚轮选时间 —— 设计方案

日期：2026-12-19 · 分支：`feat/timeline-and-wheel` · 目标仓库：ToDo-BuFan

四条需求，其中第 4 条是横切的（改名），单独一个提交。

## 0. 现状核实（动手前先看清，别照着想象改）

| # | 需求 | 核实结果 |
|---|---|---|
| 1 | 只能设截止，不能设开始 | **纯 UI 缺口**。`TodoApp::set_todo_time(id, start, due)` 两个都收，`normalize_time_pair` 也会纠正倒挂；但浮层里 `time_pop_pick_day` 永远只改 `due_at`，`start` 只是跟着平移同样天数 |
| 2 | 周视图一屏显示 3 个窗口 | **实现与命名不符**。`Zoom::Week::span_days() = 42`（6 周），`nav_step = 21`。而且 `REQUIREMENTS` GANTT-02 当初就是照着这个错误实现写的（「周 = 6 个自然周」），所以需求文档也要一起改 |
| 3 | 月视图拥挤、要滑动条 | 横向滚动**已经挂了**（`overflow_x_scrollbar`），真正的问题是每天只有 34px：31 天 ≈ 1054px，挤成一团又不太需要滚，两头不占 |
| 4 | dida → ToDo-BuFan | 真·`dida` 28 处 / 11 个文件；「滴答清单」7 个文件的注释里。**两个坑**：`LEGACY_APP_DIR = "dida-gpui"` 是数据迁移的源目录名，改了老数据就找不回；`Candidate` / `dedup_candidates` 等标识符含 "dida" 子串，必须用词边界匹配绕开 |

## 1. 已确认的决策

| 决策 | 选择 |
|---|---|
| 周视图跨度 | **真 7 天**（锚点所在自然周的周一 → 周日） |
| 原 42 天概览 | **直接删掉**，不留第四档 |
| 月视图日宽 | **按当月最长任务标题自适应**，超出可视宽度就走横向滚动 |
| 开始时间入口 | 浮层顶部加「截止 / 开始」切换，日期格与时分滚轮都作用于当前选中端 |
| 时间选择控件 | **滚轮**（替换现在的 ±步进按钮 + 7 个预设时刻 chips） |
| 改名范围 | 彻底改：包名、二进制名、目录名、注释、文档文案 |

## 2. 周视图（P1）

```rust
Zoom::Week => span_days: 7, nav_step: 7, px_per_day: 自适应
```

`align_start(Week)` 本来就对齐到周一，所以只改跨度和步长即可得到「本周一~本周日」。

**日宽不能再写死 30px。** 7 天 × 30 = 210px，会剩一大片空白。改成和日档同思路：

```
px_per_day = (avail_w / 7).max(WEEK_MIN_DAY_W)   // 保底 96px，太窄时交给横向滚动
```

`nav_step = 7` = 整周翻页，不再「跳半个窗口保持上下文」——7 天窗口没有上下文可言。

**删掉的东西**：`span_days=42` 相关的一切、`build_head_groups` 里为 6 周准备的分组逻辑、
以及 38 处 `Zoom::Week` 引用里断言 42 天的那些测试。测试要逐条改，不能删了事。

## 3. 月视图自适应日宽（P2）

难点：`Timeline::new` 是**纯函数**（不依赖 GPUI，testkit 能直接断言），
而真实文本测量要 `window.text_system()`。

**决定用可测的估算，不引入 Window 依赖。** 新增纯函数：

```rust
/// 估算一行标题的像素宽度：CJK 全角按 1em，ASCII 按 0.55em。
pub fn estimate_text_width(text: &str, font_size: f32) -> f32

/// 月档每天多宽：取当月最长标题，clamp 到 [MIN, MAX]。
pub fn month_day_width(titles: &[&str], font_size: f32) -> f32
```

- 下限 56px：再窄就退回「挤成一团」的老问题
- 上限 160px：防止一条超长标题把整月拉成 5000px 宽
- 标题右侧要留条形与内边距，估算值再加固定余量

**必须承认的局限**（写进代码注释，别让它看起来像精确布局）：
这是**估算**，字体实际度量、字距、粗体都会偏。所以：
① 有上下限兜底，不会失控；② 条形标题本来就在条形外部（GANTT-05），
格子宽度只影响「看起来挤不挤」，不影响可读性；③ 真出现偏差，用户仍然能横向滚动。

## 4. 开始/截止切换 + 滚轮选时间（P3）

### 4.1 两端切换

浮层顶部一个分段控件「截止 | 开始」，默认「截止」（保持肌肉记忆）。
选中端记在 `TodoApp.time_pop_target: PopTarget`（新枚举）。
点日期格、转滚轮都只改这一端；另一端不动。

**倒挂怎么办**：`normalize_time_pair` 已经会把「开始晚于截止」的开始挪到截止前一天并提示。
保留这个行为，但提示语要说清是哪端被挪了。

### 4.2 滚轮组件

可行性已核实：`gpui-pre 0.3.9` 的 `InteractiveElement::on_scroll_wheel(self, ...) -> Self`
（`elements/div.rs:1060`）可直接链式挂在 stateful div 上，事件体是
`ScrollWheelEvent { delta: ScrollDelta::Lines{y} | Pixels{y}, .. }`。

组件签名：

```rust
/// 一列滚轮：items 循环滚动，选中项居中，上下各露两项并渐隐。
fn wheel_column(
    id, unit: WheelUnit, selected: u32, count: u32,
    pal, cx, on_change: impl Fn(&mut TodoApp, u32, &mut Context<TodoApp>)
) -> impl IntoElement
```

交互定义：

- **滚轮**：一格 = ±1（`Pixels` delta 按 24px 折算成格数），到边界**环绕**（23→0、0→23）
- **点击某一行**：直接设为该行（这是「精确到分」不用滚 40 下的关键）
- 时列 0–23，分列 0–59，各 5 行可见
- 保留一个「现在」按钮（跳到当前时分）——它不是「挑选」控件，不违背这次改的初衷

**删掉的**：7 个预设时刻 chips（06/09/12/14/16/18/21）和 ±步进按钮。

### 4.3 已知风险（要实测，不能想当然）

- 浮层是 deferred / overlay 层。本仓库已经栽过一次：**overlay 层收不到全局键盘绑定**
  （§4.23，Enter 在浮层里会关掉浮层而不是触发提交）。滚轮事件是按 hit-test 派发的，
  理论上不受这个限制影响，但**必须实机滚一下确认**，不能推断成功。
- `on_scroll_wheel` 内部有 `hitbox.should_handle_scroll(window)` 判定，
  元素得真的「可滚动」才收得到。如果收不到，退路是给这列套一个
  `overflow_y_scroll()` 的容器，或者改用 `window.on_mouse_event` 全局监听 + 命中区域自算。
- 合成输入的滚轮事件能不能发进去，是这套验证方法的老问题。
  所以滚轮的**值变化逻辑必须抽成纯函数** `wheel_step(current, count, delta_lines) -> u32`
  并单测覆盖，界面只负责调用。这样即使我这边滚不动，也能确定是输入通道的问题而不是逻辑错。

## 5. 改名（P4）

顺序上放在**最后**单独一个提交，避免和前三条的改动互相打架。

改动清单：

| 位置 | 现在 | 改成 |
|---|---|---|
| `Cargo.toml` package name | `dida-gpui` | `todo-bufan` |
| 二进制名 | `dida-gpui.exe` | `todo-bufan.exe` |
| `Cargo.toml` description | `A minimal Dida365-style todo app…` | 去掉 Dida365，改为中性描述 |
| `main.rs` 模块注释 / `app_id` | `dida-gpui` / `dida-todo` | `todo-bufan` |
| `cli.rs` 用法行 | `用法：dida-gpui [参数]` | `用法：todo-bufan [参数]` |
| README / docs 全部 | `dida-gpui` | `todo-bufan` |
| 工作区目录 | `dida-gpui/` | `todo-bufan/` |
| 注释里的「滴答清单」 | 7 处 | 改写成中性表述（如「主流待办应用的常见做法」），**不保留品牌名** |

**保留不动**：

```rust
/// 改名前的旧数据目录名。**不要改这一行**——它是启动时自动搬迁老数据的源路径，
/// 改了以后 `%APPDATA%\dida-gpui\` 里的历史数据就再也找不到了。
pub const LEGACY_APP_DIR: &str = "dida-gpui";
```

改名脚本必须用词边界匹配（`(^|[^a-z])dida([^a-z]|$)`），
否则会连 `Candidate` / `dedup_candidates` / `apply_candidate` 一起改坏。

## 6. 验收标准

**自动测试**

- 周档：窗口恰好 7 天、起点是周一、终点是周日；`nav_step` 翻页不重不漏
- 月档：`month_day_width` 在空标题 / 超长标题 / 中英混排下的边界值；clamp 上下限生效
- 滚轮：`wheel_step` 的环绕（上越界到下、下越界到上）、0 与最大值、负 delta
- 两端切换：改开始不影响截止，反之亦然；倒挂时纠正的是**开始**端
- 改名后全量测试仍通过，且 `Candidate` 系列标识符未被误改

**真实界面逐项点过**

- 周视图一屏只有 7 天，且铺满宽度无大片空白
- 月视图能横向滚动，格子宽度确实随标题变化
- 浮层里切到「开始」，滚轮转时分，日期点一下只改开始端
- **滚轮在浮层里真的滚得动**（这是本次最大的不确定项）
- 改名后程序能启动、旧数据能读到、`--data=` 参数仍生效

## 7. 明确不做

- 不做秒级精度（分钟已是最细粒度）
- 不做滚轮的惯性滚动 / 拖拽（先验证滚轮与点击两条路径够用）
- 不保留 42 天概览的任何变体（用户已确认删掉）
- 不改数据格式（本轮无新增字段，`DATA_VERSION` 保持 5）
