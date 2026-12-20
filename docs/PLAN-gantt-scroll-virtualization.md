# PLAN — 甘特图滚动卡顿的虚拟化改造

> 状态：**已实现并通过真机（Computer Use）验证，待合入**。根因 / 设计 / 踩坑 / 验证口径均在此，方便后续接手。
> 关联分支：`perf/gantt-canvas-drag`（拖拽预览 canvas 化，已合并）→ `perf/gantt-vlist`（本次虚拟化）。

## 1. 需求 / 根因

- 现象：甘特图上下 / 左右滚动明显卡顿；拖拽预览 canvas 化后拖拽已改善，但滚动仍卡。
- 根因：GPUI 0.3.9 的滚动容器在滚轮偏移变化时 `cx.notify(current_view)`
  （`gpui-pre-0.3.9/src/elements/div.rs:3382`），把当前视图标脏 → 整棵元素树重建 + 重新 taffy 布局。
- 甘特图把左侧任务树 + 右侧 100 根条形放在同一条纵向滚动容器里，每滚一下就要重建这 100 行 + 表头 + 网格 canvas。
- 这不是拖拽改动的回归；数据灌到 100 条后暴露出来。

## 2. 设计（已实现并验证渲染正确）

目标：把「每帧重建 100 行」降为「每帧只合成可见 ~20 行」。

- **两个 `uniform_list` 共享一个 `UniformListScrollHandle`**：
  - 左侧任务树 `uniform_list("gantt_tree")`、右侧条形 `uniform_list("gantt_bars")`，各自 `.track_scroll(&handle)`。
  - 表头（任务 / 日期刻度）改为固定元素，不再随内容纵向滚。
- **数据拥有化**：`filtered` 是 `Vec<&Todo>`（借用），不能进 `uniform_list` 的 `'static` 闭包；render 时克隆成
  `Rc<Vec<TreeCell>>` 与 `Rc<Vec<Bar>>` 两份对齐数据。render 在滚动时不再触发，所以这份 O(n) 克隆只在真实状态变化时发生。
- **交互 handler 迁移**：`uniform_list` 子项回调只给 `&mut App`，原代码的 `cx.listener` 需包一层 `entity.update(cx, |_, cx| …)`
  才能在子项里拿到 `Context<TodoApp>` 继续用 `cx.listener`（树点击 `focus_todo`、复选框、条形点击）。
- **网格底色固定背景**：周末底色 / 网格线 / 今天红线都是竖向条纹，与纵向滚动无关，改画成视口高度固定 canvas，只随右侧横向滚动。
- **依赖连线 decoration**：连线跨行、必须随内容纵向滚，做成 `uniform_list` 的 `with_decoration`（`LinksDecoration`），
  其 canvas 的 `bounds.origin` 已含纵向滚动偏移，画在内容坐标即可跟条对齐。
- **拖拽命中**：`hit_test` 增加 `scroll_top` 参数，从共享滚动句柄读实时纵向偏移，把视口 y 换算回内容行号。

> 该实现的渲染结果已用截图验证：任务树 + 条形对齐、今天红线正常、任务数 21 正确显示。

## 3. 验证结论：所谓"死锁"是自动化注入误判

- 早期用 PowerShell 合成滚轮（`mouse_event MOUSEEVENTF_WHEEL` / `SendMessage` / `PostMessage WM_MOUSEWHEEL`）
  测试，脚本卡在 `$p.Responding`（同步 ping），一度判定为"滚动死锁"并回退。
- **对照实验证伪**：把同一套合成滚轮脚本跑在 `perf/gantt-canvas-drag`（无虚拟化的基线）上，同样卡住。
  说明卡顿来自注入通道本身，与虚拟化无关。
- **改用 Computer Use 真实滚轮（无障碍 `scroll` 工具）验证，全部通过**：
  - 向下滚动：左侧任务树与右侧条形**同步移动、逐行对齐**，无卡顿、无崩溃。
  - 横向无溢出（当前周视图已铺满）——非缺陷。
  - 滚动后拖拽某根条形：改期命中正确、条形右移、依赖连线随之重连 → 证明 `hit_test` 的滚动偏移换算无误。
  - 全程 `todo-bufan` 进程存活、窗口保持响应。

## 4. 落地状态与后续

- 代码在 `perf/gantt-vlist` 分支，`main.rs` 新增 `gantt_scroll: UniformListScrollHandle`，
  `gantt_view.rs` 完成两列 `uniform_list` + 固定网格背景 + `LinksDecoration` + 滚动感知命中。
  `cargo build` 通过、`testkit` 357 全绿、渲染 + 滚动 + 滚动后拖拽均真机验证通过。
- 合入：`perf/gantt-vlist` 领先 `main` 4 个提交（O(n) 查表 → canvas 拖拽 → 本文档 → 虚拟化），
  `main` 无分叉，合入为 **fast-forward**。
- 遗留说明：本次为验证滚动+拖拽命中，对演示数据 `写测试用例`(id=22) 改了一天 due（可重新生成，未精确回滚；应用当前无撤销）。

## 5. CPU 量化：自动化受阻，改用手动脚本

- 尝试用自动化在沙箱内对比 baseline / vlist 的滚动 CPU，**两条路都被环境卡住**：
  1. 合成滚轮（`mouse_event MOUSEEVENTF_WHEEL` / `PostMessage WM_MOUSEWHEEL`）会让前台 app 的
     输入队列阻塞，采样脚本随之挂起；且被冻住的 app 持有 shell 的 stdout 管道，导致后续命令级联超时。
  2. 真实滚轮（Computer Use）能正常滚动、app 不冻，但需要 app 跨多次工具调用保持存活，
     与"脚本内必须杀进程否则管道不关"的约束冲突。
- 结论：**沙箱内无法可靠地自动量化滚动 CPU**。功能层面已用真实滚轮验证（同步、跟手、不卡死）。
- 交付：`outputs/gantt_cpu_probe.ps1` —— 真机手动采样脚本。对两个分支各跑一次、用真实滚轮匀速滚动，
  比较 `cpu_per_sec`（越低越好）。预期 vlist 因每帧只合成可见行而显著低于 canvas-drag 基线。
- 结构性依据：基线每次滚动 notify → 重建全部 ~100 行 + 表头 + 网格 canvas；vlist 每次滚动只重建
  可见约 20 行的子项（`uniform_list` 惰性合成），渲染/布局工作量随可见行数而非总行数缩放。
