# Todo不烦（dida-gpui）

用 Rust + GPUI 构建的四栏待办应用。包名与工程目录沿用 `dida-gpui`，应用显示名为 **Todo不烦**。

## 界面结构

四栏布局，从左到右：

| 栏位 | 内容 |
|------|------|
| 图标栏 | 视图切换（任务 / 甘特图 / 统计）、侧边栏开关、明暗主题、到期提醒角标 |
| 清单导航 | 智能清单、自定义清单、标签，均带未完成计数 |
| 主内容区 | 任务列表 / 甘特图 / 统计（随视图切换） |
| 详情面板 | 选中任务的标题、子任务、时间、优先级、清单、标签、备注 |

## 功能

### 任务
- 添加 / 勾选完成 / 删除
- 优先级四档：高 / 中 / 低 / 无，行首色条 + 旗子图标
- 智能时间：标题里直接写「今天10点开会」会自动识别为截止时间
- 开始时间 + 截止时间，支撑甘特图跨度
- 子任务清单，按完成度计算进度百分比
- 备注、标签（多标签）
- 到期提醒横幅

### 清单与标签
- 智能清单：所有 / 今天 / 最近 7 天 / 收集箱 / 已完成
- 自定义清单：新建、改名、改色、归档、删除（删除后任务回落收集箱）
- 标签：自动从任务收集，可改色、删除
- 收集箱为系统内置清单，不可删除

### 附件
- 清单与任务都可以插入**本地文件**或**本地文件夹**
- 三种插入方式：右侧按钮选择、`Ctrl+V` 粘贴（剪贴板里是文件时）、直接把文件拖进附件区
- 附件会被复制进应用数据目录，原文件移动或删除后依然可用
- 目录型附件可展开浏览一层（只读，目录在前、按名称排序）
- **双击**附件行用系统默认程序打开；也可用行内按钮打开或删除（磁盘副本同步清除）
- 粘贴 / 拖入多个路径时批量导入，只给一条汇总提示
- 删除清单 / 任务时连带清理其附件副本

### 甘特图
- 左侧任务树 + 右侧时间轴条形图，两者共用同一个纵向滚动容器，行不会错位
- 日 / 周 / 月三档缩放，统一按「每天多少像素」换算，月长按真实天数（2 月 28/29 天、大小月 30/31 天）计算
- 两层表头：上层是年 / 月分组，下层是日＋星期 / 周起始日 / 月份
- 时间导航：`‹` `›` 按半个窗口翻页、`今天` 回到当前、输入框支持「下周一」「2027-01-05」这类跳日期
- 今天红线、条形内进度填充、逾期标红、已完成置灰
- 周末底色、刻度分隔线、今天红线由一层画布绘制，与行数无关
- 只显示有截止时间且落在时间窗口内的任务

### 统计
- 概览卡片：全部 / 已完成 / 已逾期 / 进行中
- 总体完成率、时间分布、优先级构成、清单负载

### 其他
- 浅色 / 深色主题
- 本地 JSON 持久化，重启不丢数据
- 旧版数据自动迁移

## 智能时间写法

标题里可以直接写中文时间表达式，回车后自动解析为截止时间：

```
今天10点        明天上午9点      下周一9点
30分钟后        12月20日18点     2026-12-25 09:30
```

只写 `10点` 时，若今天该时刻已过则自动顺延到明天。解析完全在本地完成（正则规则），不联网、不需要 API Key。

## 数据存储

- Windows：`%APPDATA%\todo-bufan\todos.json`
- macOS：`~/Library/Application Support/todo-bufan/todos.json`
- Linux：`~/.config/todo-bufan/todos.json`

> 改名前的数据目录是 `dida-gpui`。启动时如果新目录里还没有数据，会自动把旧目录里的
> `todos.json` 与 `files/` 附件目录整体搬过来；新目录已有数据时不会覆盖。

数据格式为 v3 对象结构（`lists` / `tags` / `todos` / `next_attachment_id`）。
v1 的裸任务数组与 v2 对象都会自动识别并迁移，旧任务归入收集箱，优先级、标签、时间都不丢。

附件实体存放在数据文件同级的 `files/` 目录下，按附件 ID 分目录：

```
%APPDATA%\todo-bufan\
├── todos.json
└── files\
    ├── 1\提纲.txt
    └── 2\sample\        目录型附件保留完整目录树
        ├── data.csv
        └── 子目录\nested.txt
```

## 启动参数

参数写成 `--key=value` 或 `--key value` 均可。

| 参数 | 作用 |
|------|------|
| `--view=tasks\|gantt\|stats` | 启动后直接进入指定视图 |
| `--nav=<导航>` | `all` / `today` / `next7` / `inbox` / `done` / `list:<ID>` / `tag:<名称>` |
| `--data=<路径>` | 改用指定的数据文件（不写则用默认位置） |
| `--dark` | 以深色主题启动 |
| `--help`, `-h` | 在提示条里显示用法 |

参数写错不会导致程序起不来：会退回默认行为，并把原因显示在顶部提示条里。`--data` 适合拿一份演示数据验证界面，不影响正式数据。

## 编译与运行

需要 Rust 工具链（rustup）。GPUI 生态目前是 pre-1.0，依赖已锁定在验证过的组合：`gpui-kit 0.7.3` + `gpui-apple-hig`(git main)。

```bash
cd dida-gpui
cargo run              # 本机运行
cargo test             # 运行单元测试
cargo build --release  # release 构建
```

### 沙盒环境（无 MSVC）

本仓库在无 Visual Studio 的 Windows 沙盒里用 GNU 工具链验证过：

```bash
# 一次性准备：便携 Rust + GNU 目标 + mingw-w64 binutils
# 之后编译：
cargo +stable-x86_64-pc-windows-gnu build --target x86_64-pc-windows-gnu -j 2
```

`-j 2` 是必须的：默认并行度下 rustc 会在编译大依赖时内存访问违规崩溃。

### 核心逻辑测试

`model.rs` / `nl_time.rs` / `logic.rs` / `gantt.rs` 不依赖 GPUI，可在独立工程里测试：

```bash
bash run-tests.sh
```

## 代码结构

```
src/
├── main.rs        应用状态、交互逻辑、入口、窗口与标题栏
├── model.rs       数据模型与持久化（含 v1 → v2 → v3 迁移）
├── files.rs       附件存储（复制、列举、删除、格式化）
├── nl_time.rs     中文自然语言时间解析
├── logic.rs       导航筛选、分组、排序、时间格式化
├── gantt.rs       甘特图布局计算
├── cli.rs         启动参数解析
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

## 文档

| 文档 | 内容 |
|------|------|
| [docs/REQUIREMENTS.md](docs/REQUIREMENTS.md) | 与实现解耦的需求规格，可供其他项目参考还原 |
| [docs/IMPLEMENTATION-NOTES.md](docs/IMPLEMENTATION-NOTES.md) | 本项目的技术选型、踩坑记录、复用检查表 |
| [CONTRIBUTING.md](CONTRIBUTING.md) | 提交规范 |

## 提交规范

见 [CONTRIBUTING.md](CONTRIBUTING.md)。`commit-msg` 钩子强制 Conventional Commits 格式，`pre-commit` 钩子提交前自动跑单元测试。

克隆后需启用钩子：

```bash
git config core.hooksPath .githooks
```
