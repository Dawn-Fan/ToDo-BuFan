# PLAN — 甘特图滚动卡顿的虚拟化改造（尝试记录 / 未完成）

> 状态：**阻塞，已回退**。记录根因、设计与踩坑，方便后续接手者不重复推导。
> 关联分支：`perf/gantt-canvas-drag`（拖拽预览 canvas 化，已合并）→ `perf/gantt-vlist`（本次尝试，已回退，仅保留本设计文档）。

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

## 3. 阻塞（未解决）

- 合成滚轮后，应用主线程失去响应（`Process.Responding` 阻塞），未产生 panic 日志。
- 高度怀疑：**两个 `uniform_list` 共享同一 `UniformListScrollHandle` 在滚动时触发死锁/重入**
  （GPUI 0.3.9 对多列表共享滚动句柄的支持可能不完整）。
- 次要怀疑：合成滚轮注入通道在本机不可靠（点击/滚轮类 UI 自动化脚本会卡，独立于本项目代码），
  可能掩盖了真实行为——需要真机滚轮复核。

## 4. 下一步建议（给接手者）

1. 先在真机上用真实鼠标滚轮复核「滚动是否真死锁」，排除自动化注入通道的干扰。
2. 若确认死锁，最小化复现：单独一个 `uniform_list` 滚动是否正常？加第二个共享句柄后是否复现？
3. 备选方案 A：**单列表**——把每行做成「树格 + 条形」整体，放单个 `uniform_list`，但树列会随横向滚动（UX 折中）。
4. 备选方案 B：两列表**不共享句柄**，改用读偏移手动同步（复杂，需处理两个滚动源的互斥）。
5. 备选方案 C：升级 GPUI 版本，若其已修复共享滚动句柄 / 提供官方多列同步 API。
6. 验证口径：`cargo build`（不是仅 test）→ 真机滚动 → 检查两列同步、连线跟手、拖拽命中、以及滚动 CPU 下降幅度
   （对照 `perf/gantt-canvas-drag` 基线）。
