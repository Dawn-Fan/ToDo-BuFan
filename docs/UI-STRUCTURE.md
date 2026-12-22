# 页面框架地图（UI Structure）

> 面向「后续想调整某个页面」。先给顶层骨架，再逐视图列出分区、对应 `源文件:函数`，
> 以及常见改动该动哪里。所有布局都是 GPUI 的 `div().flex()` 链——改一个区域基本就是在
> 对应函数里增删 / 移动 `.child(...)`，或调整 `flex_row` / `flex_col` 方向。

![页面框架图：顶层框架 + 任务视图内部布局](ui-structure.png)

> 上图为框架总览（源文件 `docs/ui-structure.png`）；细节与「改哪」见下方各节与速查表。

## 0. 窗口与关键常量
- 默认窗口 **1280×800**，最小 **1040×620**（`main.rs` 的 `main()` → `WindowOptions`）。
- 图标栏宽度 = `gantt::RAIL_W`；右侧详情面板主体宽约 **248px**（`detail.rs`）。
- 颜色 / 主题变量集中在 `view/palette.rs`（浅色 / 深色两套）。根背景是 `main.rs render()` 里的 `linear_gradient`（GPUI 只接两个色标）；`Palette.is_dark` / `Palette.smooth` 两个标志驱动配色与阴影——**流畅模式**（`Settings.smooth_mode`）开启时 `Palette::smooth()` 把面板改不透明、`card_shadow/panel_shadow` 返回空，省每帧合成。滚动条宽度来自 vendored `gpui-component`（见 IMPLEMENTATION-NOTES §38）。

## 1. 顶层框架（`main.rs` 的 `render()`）
整棵树（自上而下、从左到右）：

```
root (flex_col)
├─ rem_backdrop        提醒面板的「点外部关闭」遮罩（仅打开提醒时，绝对定位铺满）
├─ title_bar           标题栏
├─ digest 横幅          每日摘要（仅当天首次，全宽一条：逾期/等我验收/阻塞 + 查看提醒 / ×）
├─ 主行 (flex_row)
│  ├─ rail             图标栏：视图切换、侧栏开关、主题、设置齿轮、铃铛   → view/rail.rs
│  ├─ sidebar          清单导航（可折叠；**人员视图下不显示**，见 §3 人员） → view/sidebar.rs
│  ├─ main_area        主内容区，按当前视图渲染                          → view/main_area.rs
│  ├─ settings 面板     右侧栏（show_settings 时）                        → view/settings_view.rs
│  └─ detail 面板       右侧栏（未开设置 且 当前是「任务」视图 时）        → view/detail.rs
└─ reminder_panel      提醒中心面板本体（仅打开时，绝对定位，画在最上层）  → view/rail.rs
```

**右侧栏规则**（`main.rs` render 里那两个 `.when`）：同一时刻**只放一个**右侧面板——
`show_settings` 优先；否则**只在任务视图**显示详情面板。设置面板在**任何视图**都能打开。
→ 想让别的视图也带右侧面板 / 改优先级，就动这两个 `.when` 条件。

## 2. 主内容区路由（`view/main_area.rs`）
`ViewMode` → 各视图 `render`：
`Tasks→task_list` ｜ `Calendar→calendar_view` ｜ `Gantt→gantt_view` ｜ `Stats→stats_view` ｜ `People→people_view`。
`main_area` 本身只是 `flex_col` 包一层背景，真正布局在各视图文件里。

## 3. 逐视图分区

### 任务 / 清单页（`view/task_list.rs` → `render`）
外层 `flex_col`，顺序：
1. `header`：当前清单名 + 计数 + 右侧操作图标按钮（**顶部**）。
2. `add_row`：**新建任务输入行**（含优先级选择）——即「上面是新建任务」。
3. `hint` / `owner_scope`：可选提示行、"只看某人"范围条。
4. `list`：任务行，按时间分组（`group_header` + 每行：勾选框 `lead` + 标题 + `meta`(标签/日期) + 行内操作按钮）。
5. `trash_bar`：回收站模式才有的恢复 / 彻底删除条。
6. `list_files`：**清单级附件区**（列表底部）→ `view/attachments.rs section`。

> 移动「新建任务」位置 = 调整 `add_row` 在外层 `flex_col` 里的顺序；
> 给任务行加/减信息 = 改行构造（约 355–377 行）。

### 右侧详情面板（`view/detail.rs` → `render`）
一个 `overflow_y_scrollbar` 的 `flex_col`，自上而下是若干 `field(名称, pal, 内容)` 块：
**标题 → 时间 → 子任务 → 优先级 / 清单 / 标签 → 负责人 / 交接 → 依赖 → 附件 → 备注**。
每块的内容先在上方 build 成变量（`sub_section` / `owner_col` / `dep_row` / `notes` …）再塞进 `field`。
→ 加 / 删一个编辑项 = 增删一个 `.child(field("名字", pal, 那块))`。

### 日历（`view/calendar_view.rs`）
6×7 月历网格；每格列当天任务（≤3，多余折成「还有 N 项」）；今天有标记；底部「本月 N 个带日期 / M 天空着」摘要。

### 甘特图（`view/gantt_view.rs` + `gantt.rs` 布局计算）
左任务树 + 右时间轴条形，共用同一纵向滚动容器；顶部**两行**：`toolbar`（缩放 / 导航 / 跳日期）+ `filter_bar`（筛选，按状态/优先级/清单/标签分块、`flex_wrap` 自动换行，不再是单行横向滚动）。条形颜色**跟随任务标签色**（`Bar.tag_color`，视图里按 `todo.tags→TagDef.color` 解析，无标签回落品牌蓝）。条形拖拽的实时预览走 `view/drag_overlay.rs`。

### 统计（`view/stats_view.rs`）
概览卡片 → 总体完成率 → 时间分布 → 优先级构成 → 清单负载 → 按负责人负荷条 → **团队负荷看板**（每人一卡：在办/逾期/等我验收/阻塞 + 空闲/正常/过载）。

### 人员（`view/people_view.rs`）
台账表格：列可自定义、单元格就地编辑（✓ 保存 / ✗ 取消，不绑回车）、身份证/密码等敏感列默认打码。
**布局要点**（改版后）：
- 进入人员视图时 `main.rs` 收掉左侧「清单」列（`self.view_mode != ViewMode::People`），表格拿满整行宽度。
- 右侧「人物面板」由 `people_view.rs` 内部渲染，且**只在选中某人时才拼上**（`side: Option<AnyElement>`，`selected_person` 为 `None` 时整块不渲染）。
- 表格外层是可点击的 `pv_canvas`，点空白 → `select_person(None)` 收起面板；行 / 单元格点击各自 `stop_propagation`，不会误触发收起。

### 设置（`view/settings_view.rs`）
14 行可调项（分组：外观 / 启动 / 提醒 / 界面密度 / 数据）+ 数据位置区（当前目录、**附件目录**、更改保存位置、打开数据文件夹、导出 / 恢复）。

## 4. 浮层 / 覆盖层
- **提醒中心面板**：`view/rail.rs reminder_panel`，在 `main.rs` 里绝对定位弹出。
- **时间编辑浮层**：在 `view/detail.rs` 内（月历 + 时刻步进 + 自然语言输入）。
- **每日摘要横幅 / 顶部提示条 `hint`**：`main.rs`。

## 5. 常见改动定位速查
| 想改什么 | 去哪个文件:函数 |
|---|---|
| 新建任务输入的位置 / 样式 | `task_list.rs` `render`（`add_row`） |
| 任务行显示哪些信息 | `task_list.rs`（行构造 ~355–377） |
| 右侧详情面板的字段 | `detail.rs` `render`（各 `field` 块） |
| 右侧栏在哪些视图出现 / 优先级 | `main.rs` `render` 的两个 `.when` |
| 图标栏按钮 | `rail.rs` `render` |
| 侧边栏分组（清单/标签/负责人/回收站） | `sidebar.rs` |
| 附件区（行、按钮、展示） | `attachments.rs` `section` / `attachment_row` |
| 颜色 / 主题 | `palette.rs` |
| 视图切换 / 命名 / 悬停说明 | `views.rs` + `rail.rs` |
| 新增一个主视图 | `main.rs` 的 `ViewMode` + `views.rs` 的 `MainView` + `main_area.rs` 路由 + `rail.rs` 图标 |

> 改完记得按 CONTRIBUTING「界面验收的边界」：`cargo build` 出新产物 → 真界面模拟点击 + 截图核对结果态，别只看单测绿灯。
