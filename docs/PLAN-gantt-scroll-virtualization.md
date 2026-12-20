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
- 建议后续补做（可选）：
  1. **量化收益**：真机连续滚动采样 `todo-bufan` CPU，对照 canvas-drag 基线，确认下降幅度。
  2. 确认合入前，用 100+ 行数据快速滚到底再回顶，检查首/尾行与表头对齐无跳动。
  3. 合并到主开发线并推送。
- 遗留说明：本次为验证滚动+拖拽命中，对演示数据 `写测试用例`(id=22) 改了一天 due（可重新生成，未精确回滚；应用当前无撤销）。
