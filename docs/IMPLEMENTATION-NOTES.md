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
