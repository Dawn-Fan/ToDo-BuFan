# 实现说明（配套 `REQUIREMENTS.md`）

> `REQUIREMENTS.md` 描述「要做什么」，本文描述「本项目是怎么做的」以及踩过的坑。
> 换一个技术栈重做时，本文可以直接跳过；但如果用 Rust + GPUI，本文能省掉大量摸索。

---

## 1. 技术选型

| 层 | 选择 | 说明 |
|----|------|------|
| 语言 | Rust（edition 2021） | |
| UI 框架 | GPUI（经 `gpui-kit 0.7.3` 门面引入） | GPUI 生态目前 pre-1.0，版本组合必须锁定 |
| 组件库 | `gpui-apple-hig`（git main） | 提供 macOS HIG 风格控件，但有 Windows 字体缺陷（见 §4.1） |
| 输入组件 | `gpui-component` 的 `InputState` / `Input` | 没有变更回调，这是备注落盘问题的根源 |
| 图标 | `gpui-kit-assets`（Lucide 图标集） | SVG 文件名 kebab-case 自动转 PascalCase 枚举 |
| 文件对话框 | `rfd 0.18`（`default-features = false`） | Windows 走 Shell API，无需 GTK |
| 序列化 | `serde` + `serde_json` | |
| 时间 | `chrono` | |
| 配置目录 | `dirs` | |

---

## 2. 代码结构

```
src/
├── main.rs        应用状态、交互逻辑、入口、窗口与标题栏
├── model.rs       数据模型与持久化（v1 → v2 → v3 迁移）
├── files.rs       附件存储（复制、列举、删除、格式化）—— 纯逻辑
├── nl_time.rs     中文自然语言时间解析 —— 纯逻辑
├── logic.rs       导航筛选、分组、排序、时间格式化 —— 纯逻辑
├── gantt.rs       甘特图布局计算 —— 纯逻辑
├── cli.rs         启动参数解析 —— 纯逻辑
└── view/
    ├── mod.rs
    ├── palette.rs      浅色 / 深色调色板
    ├── widgets.rs      公共小部件
    ├── rail.rs         图标栏
    ├── sidebar.rs      清单导航
    ├── main_area.rs    主内容区容器
    ├── task_list.rs    任务列表（含清单级附件区）
    ├── detail.rs       任务详情（含任务级附件区）
    ├── attachments.rs  附件区（清单与任务共用）
    ├── gantt_view.rs   甘特图
    └── stats_view.rs   统计
```

**分层原则**：除 `main.rs` 与 `view/` 外，其余模块都不依赖 GPUI，可以直接在无 GUI 的
测试工程里通过 `#[path]` 引入并单元测试。这条约束是「逻辑与 UI 解耦」的具体落地方式。

---

## 3. 数据模型演进

| 版本 | 变化 |
|------|------|
| v1 | 顶层就是任务数组 |
| v2 | 顶层升级为对象：`lists` / `tags` / `todos` + 三个 ID 计数器；任务新增所属清单、开始时间、备注、子任务、完成时间；优先级从三档扩为四档 |
| v3 | 清单与任务新增 `attachments`；顶层新增 `next_attachment_id` |

**兼容策略**：所有新增字段都带 `serde(default)`，`parse_data` 先按新格式解析，
失败再按 v1 裸数组解析。读取后统一走 `normalize()`（幂等）与 `sync_tags()`。

**关键约束**：`normalize()` 必须是幂等的——有专门的测试断言「连续调用两次结果不变」。

---

## 4. 踩过的坑（按代价排序）

### 4.1 组件库在 Windows 上字体回退

`gpui-apple-hig` 硬编码了 macOS 专有的 `.AppleSystemUIFont`，在 Windows 上会回退到
系统默认字体，界面粗糙。**做法**：不依赖组件库的动态主题，自己定义一套浅/深色调色板
（`view/palette.rs`）并显式指定 `Microsoft YaHei UI`，控件全部自绘。

### 4.2 输入组件没有变更回调 → 备注从不落盘

`gpui-component` 的 `InputState` 既没有 `on_change` 也没有 `on_blur`。最初的
`commit_notes` 函数写了但**没有任何调用点**，结果是改备注完全不保存。

**做法**：
- 渲染时比对输入框内容与任务 `notes`，有差异才写盘（避免每次渲染都 I/O）；
- 在切换任务、切换导航、关闭详情面板**之前**先显式同步一次。

### 4.3 输入框被卸载时留残影

输入框仍持有焦点时被卸载，会在原位置留下一块擦不掉的空白，直到下次重绘才消失。
**做法**：卸载输入框（关闭表单、收起详情面板、切换任务）之前先 `window.blur(cx)`。

### 4.4 绝对定位的悬停按钮点不到

清单的铅笔按钮、标签的改色/删除按钮用 `absolute` 叠在导航行上，点击会被下层导航行抢走，
表现是「点铅笔没反应但导航变了」。

**做法**：改成 flex 兄弟节点排在行尾，不要叠在可点击区域上。

### 4.5 窗口控制按钮消失

`WindowOptions` 里只设置了 `TitleBar::title_bar_options()`（`appears_transparent: true`），
但**没有把 `TitleBar` 元素渲染进窗口树**。系统标题栏被隐藏后，就再也没有
最小化 / 最大化 / 关闭按钮。

**做法**：在根布局顶部渲染 `TitleBar::new().child(...)`，内容区改为纵向两段
（标题栏 + 四栏区）。

### 4.6 甘特图条形文字不可读

条形内同时存在「实心进度」与「浅色轨道」两种底色，白色标题在轨道部分几乎看不见，
窄条还会把标题裁掉。

**做法**：标题移到条形**外部**右侧、用次要文字色；轨道改用主色 22% 透明度，
进度用主色实心；今天红线改为先画，避免把标题劈成两半。

### 4.7 ElementId 的元组形式有限

`ElementId` 支持 `(&'static str, u64/usize/u32)`、`(SharedString, usize)`，
**不支持**三元组 `(&str, u64, usize)` 和 `(&str, String)`。需要唯一 ID 时用索引或
`SharedString` 拼字符串。

### 4.8 `Stateful<Div>` 上不能链式 `.when()`

`div().id(...)` 之后变成 `Stateful<Div>`，直接 `.when()` 会报 `E0599`。
**做法**：用 if/else 先构造好 `styled`，再统一 `.on_click()`。

### 4.9 沙盒构建稳定性

默认并行度下 rustc 会 `STATUS_ACCESS_VIOLATION` 崩溃。
**做法**：`cargo build -j 2` + `CARGO_PROFILE_DEV_DEBUG=0`。

### 4.10 进程存活

工具直接启动的进程是工具会话的子进程，调用结束即被回收。
**做法**：用 `Start-Process explorer.exe -ArgumentList "<exe>"` 让进程脱离工具进程树。

### 4.11 PowerShell 工具的命令行长度上限

命令行过长会报 `CreateProcessW 失败: 文件名或扩展名太长`。
**做法**：长脚本写成文件再执行。

### 4.12 甘特图阶段 0 spike 结论（2026-12-18）

环境：本机 Windows，gpui-kit 0.7.3 / gpui-pre 0.3.9，125% 缩放，输入由
computer-use 合成。spike 代码留在分支 `chore/gantt-spike`，不合并进 main。

**① 连线自绘：可行，不必退回 div 拼线。**

`canvas(prepaint, paint)` + `PathBuilder::stroke(px(1.5))` / `PathBuilder::fill()`
+ `window.paint_path(path, hsla)` 能正确画出正交折线、三角箭头，以及整列的周末
底色。四个要点：

- paint 闭包拿到的是元素自身的 `Bounds`，坐标必须写成 `bounds.origin + 偏移`，
  不能假设从 (0,0) 起画；
- `PathBuilder::build()` 返回 `Result`，失败要跳过而不是 unwrap；
- 覆盖层排在条形之后（同层靠后＝画在上层），实测**不会抢走条形的点击命中**，
  条形选中依旧正常，不需要额外的 pointer-events 开关；
- 背景网格从「每行重复」改成「一层画完」后，月档 行数 × 刻度数 的 div 爆炸消失。

**② 表头跟随滚动：机制能跑，但这个需求本身是多余的。**

`ScrollHandle::offset()` 在此版本读到的不是「已滚动像素」——一次滚轮后实测返回
`-9360`，内容直接被滚出可视区。诱因很可能是同时挂了原生 `overflow_x_scroll` +
`track_scroll(&自有句柄)` + `horizontal_scrollbar(&句柄)`，两套滚动状态叠加。

更关键的判断：**根本不需要让表头反向跟随**。原方案里的问题 7 是「纵向错位」
（任务树与条形各滚各的），横向其实一直是对齐的——原实现把表头和主体放在同一个
横向滚动容器里，天然同步。所以阶段 1 只要改成「单一纵向滚动容器包住
[任务树 | 横向滚动区(表头 + 条形)]」，横向继续交给同一个容器，完全不必碰
`ScrollHandle`。

**③ 条形拖拽：`on_drag` 这条路不通，改用窗口级鼠标监听。**

- `on_drag` + `on_drag_move` + `on_mouse_up` 编译通过、注册无误（顺带确认
  `cx.new(|_| Ghost)` 在 `&mut App` 上可用），但合成拖拽输入下 `on_drag_move`
  始终没触发；
- 同一次输入下，窗口级监听立刻收到 按下→移动→抬起，位移正负都算得对
  （实测 +151 / −223）；
- 最大的坑：`window.on_mouse_event` **只能在元素 paint 阶段调用**，在视图
  `render()` 里直接调会 panic `this method can only be called during paint`。
  解决办法是把它塞进 `canvas` 的 paint 闭包里注册（见 spike 分支的
  `spike_mouse_probe`）；
- 阶段 3 的做法因此定了：在 canvas 探针里挂 `MouseDown` / `MouseMove` /
  `MouseUp`，用 `hitbox.is_hovered_at(ev.position, window)` 判定落在哪根条形、
  哪个边缘热区，位移自己累加，松手调 `set_todo_time` 写盘。这也是本依赖里
  `resizable` 组件自身的实现方式。

**验证手法上的教训**：第一版 spike 把结果写进 `hint`，但 `hint` 只在任务列表视图
渲染，甘特图里看不到，于是「没反应」其实是「没地方显示」。改成把状态直接回显在
甘特图工具栏后才拿到有效结论。做界面验证时，先确认证据通道本身是可见的。

### 4.13 甘特图滚动容器的取舍（阶段 1 实施记录）

原方案想让表头「纵向固定 + 横向跟随」，这需要读滚动句柄再反向偏移。§4.12 已经
证明这条路在这套依赖上不可靠，而且细看之下需求本身站不住：真正坏掉的是**纵向**
对齐（任务树和条形各有一个纵向滚动容器），横向一直是对的（表头和条形在同一个
横向容器里）。

最终布局：

```
纵向滚动容器（唯一）
  └── 行：[ 任务树（固定宽，不参与横向滚动） | 横向滚动容器 ]
                                              └── 表头 + 条形（同一个横向容器）
```

- 左右行共用一个纵向滚动 → 任意位置都对齐；
- 表头与条形共用一个横向滚动 → 天然同步，不需要句柄；
- 代价：表头会随内容纵向滚走。用工具栏常驻的「窗口日期范围」补回上下文
  （见需求 GANTT-13）。

这套依赖的 `Position` 只有 `Relative` / `Absolute`，没有 sticky，所以「固定表头 +
冻结首列 + 双向滚动」三者只能取二。若将来一定要三者齐全，得自己实现自定义元素
接管滚动，而不是继续在句柄上想办法。

### 4.14 输入通道不可用时，把判定从视图挪进纯函数

阶段 2 的空态文案原本是视图里的 `if/else`。要逐条验证它，就得真的把界面点到那
三种状态上；而一旦模拟输入送不进窗口（本机隔几分钟就自动锁屏，锁屏后合成鼠标
和键盘都不再送达目标窗口，连窗口自己的最小化按钮都点不动），这条验证就整体失效。

做法是把判定下沉成 `gantt::empty_reason(dated_in_window, dated_total, any_dated)`
并用单测覆盖，视图只调 `.message()`；同时补 `--priority` 之类的启动参数，让
「筛选后无结果」这种状态可以不靠点击直接复现。

**可复用的原则**：凡是「只有点进去才看得到」的分支判断，优先写成不依赖 UI 的纯
函数并配单测；界面只负责显示结果。这样即使自动化输入不可用，逻辑仍然可验证，
剩下的只是像素层面的观感核对。

### 4.15 条形拖拽的实现方式与一个热区陷阱（阶段 3）

按 §4.12 的结论，拖拽走窗口级鼠标监听，注册在条形区那层画布的 paint 闭包里。
换算关系：画布 `prepaint` 给的 `bounds.origin` 就是条形区在窗口里的实际原点，
滚动之后依然正确，用 `事件位置 − origin` 得到内容坐标，再除以行高定位行、
用条形的 `x / width` 判断落在中部还是边缘。命中表用 `Rc<Vec<..>>` 共享给三个
监听闭包——闭包是 `'static` 的，直接借用局部变量编译不过。

**踩到的坑**：边缘热区一开始写成固定 8px。周档一天只有 14px，一根一天宽的条形
左右两个热区直接重叠，中间还挤不出平移区，实测几乎点不中（我连试两次都落空）。
改成按条形宽度自适应 `clamp(宽×0.22, 5, 12)`，并且窄于 28px 的条形整根按平移处理。
这个判定同样放进了 `gantt.rs`（`drag_mode_at`）并配了单测，而不是留在视图里。

实机验证结果：平移、拖左边缘、拖右边缘三种都改期成功并落盘，时:分完整保留
（17:00 / 02:00 没被抹成 00:00），无开始时间的任务拖右边缘后 `start_at` 仍为
`null`，已完成任务拖不动。

---

## 5. 附件模块的实现要点

### 5.1 为什么复制而不是引用

引用原路径更轻量，但原文件被移动或删除后附件就失效了。用户选的是「复制」，
所以附件实体落在 `<数据目录>/files/<附件ID>/<原文件名>`。

### 5.2 路径安全

三层防护，缺一不可：

1. 导入时把文件名里的 `/` `\` 替换成 `_`；
2. 删除时校验目标目录仍在 `files_root` 之内（`starts_with`）；
3. 附件元数据只存**相对路径** `rel`，绝对路径由 `files_root().join(rel)` 现算。

### 5.3 符号链接

递归复制时用 `symlink_metadata`（不是 `metadata`）判断，遇到软链接直接跳过。
用 `metadata` 会跟随链接，遇到环状引用直接无限递归。

### 5.4 不阻塞 UI

`rfd` 的异步接口在 Windows 上会自己起线程跑对话框；文件复制用
`cx.background_executor().spawn(...)`，完成后回到主线程更新状态：

```rust
cx.spawn(async move |this, cx| {
    let picked = rfd::AsyncFileDialog::new().set_title(title).pick_file().await;
    let Some(handle) = picked else { return };   // 用户取消
    let src = handle.path().to_path_buf();
    let imported = cx.background_executor()
        .spawn(async move { files::import(&src, att_id, now) })
        .await;
    let _ = this.update(cx, |this, cx| this.finish_add_attachment(target, imported, cx));
}).detach();
```

### 5.5 生命周期清理

删除清单 / 任务时连带删掉附件的磁盘副本。**模型层只摘元数据、不做 I/O**
（`take_list_attachments` / `take_todo_attachments`），磁盘清理由 `main.rs` 负责——
避免模型层产生副作用，测试里也不需要碰真实文件系统。

---

## 6. 测试策略

### 6.1 纯逻辑单测

`model` / `files` / `nl_time` / `logic` / `gantt` / `cli` 六个模块都不依赖 GPUI，
在独立的 `dida-core-test` 工程里通过 `#[path]` 引入同一份源码测试——**测的就是项目真实代码**，
不是复制一份。

测试工程需要单独维护一份 `Cargo.toml`，只列纯逻辑依赖（`serde` / `serde_json` /
`chrono` / `dirs` / `regex`）。

### 6.2 「不 panic」测试

时间解析器对真实用户会输入的各种标题做遍历测试：空串、纯符号、超大数字、非法日期、
emoji、多字节字符。只要不 panic 就算通过。

### 6.3 附件模块测试

用独立的临时目录（带 `Drop` 清理）测试复制、覆盖、跳过符号链接、排序、缺失路径。
**注意**：测试源路径与目标路径不能是同一个，否则 `fs::copy` 会报错。

### 6.4 运行期验证

纯逻辑测试覆盖不到 UI 交互。做法是：

1. 给程序加启动参数（`--view` / `--nav` / `--data` / `--dark`），能确定性进入任意状态；
2. 在隔离桌面里启动并截图核对；
3. 需要系统对话框的交互，直接往对话框里键入路径。

> 隔离桌面里 `open_app` **不会把 args 传给进程**（进程命令行是空的），
> 要带参数得写一个 `.cmd` 包装脚本再启动那个脚本。

---

## 7. 提交规范

- `commit-msg` 钩子强制 Conventional Commits：`^(feat|fix|docs|style|refactor|perf|test|build|ci|chore|revert)(\([a-z0-9._/-]+\))?!?: .+$`
- 标题 ≤ 72 字符、不以句号结尾；`Merge` / `Revert` 原样放行。
- `pre-commit` 钩子提交前自动跑核心逻辑单测，失败则拒绝提交。

克隆后需启用钩子：

```bash
git config core.hooksPath .githooks
```

**建议的提交粒度**：一个提交只做一件事。数据模型与存储模块一个提交、UI 接入一个提交、
文档一个提交——不要把「新增功能」和「修 bug」混在同一个提交里。

---

## 8. 复用到其他项目时的检查表

1. 组件库是否硬编码了平台专有字体？→ 自绘 + 显式指定字体
2. 输入组件有没有变更回调？→ 没有的话必须在状态切换前手动同步
3. 悬浮按钮是不是叠在可点击区域上？→ 改成 flex 兄弟节点
4. 自绘标题栏时，标题栏组件真的渲染进窗口树了吗？
5. 进度条 / 甘特图条形上的文字，在两种底色上都能读吗？
6. 递归文件操作用的是 `symlink_metadata` 还是 `metadata`？
7. 删除操作是幂等的吗（目标已不存在时）？
8. 路径拼接前有没有校验不越出根目录？
9. 长时间 I/O 是否阻塞了 UI 线程？
10. 纯逻辑模块能否脱离 UI 框架单独测试？
11. 需要自绘（连线、曲线、整层网格）时，有没有先确认框架提供 path/canvas 级
    绘制入口，以及它只能在哪个阶段调用？
12. 滚动同步是「同一容器天然同步」还是「两个容器手动跟随」？能合并容器就
    不要去读滚动句柄。
13. 做界面验证时，证据通道（提示条 / 状态回显）在当前视图里真的可见吗？
