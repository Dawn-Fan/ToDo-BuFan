# 迁移指南（MIGRATION）

把 Todo不烦 搬到另一台 Windows 机器或 Hyper-V 虚拟机时看这份。
**「迁移」是个含糊的词**——三种目的对应三种做法，代价差 40 倍，动手前先想清楚你要哪种。
打包与校验的踩坑记录在 IMPLEMENTATION-NOTES §4.40 / §4.41。

---

## 1. 先分清你要迁移什么

| 目的 | 要带什么 | 耗时 | 风险 |
|---|---|---|---|
| **A. 把应用装到新机器日常使用** | dist 包 + 数据目录 | 5 分钟 | 基本无（GPU 见风险①） |
| **B. 让新机器上的助手接手/分析项目** | 代码（clone 或 zip，含 docs/） | 1 分钟 | 无 |
| **C. 在新机器继续开发构建** | 代码 + 便携工具链 + fxc + 数据 | 30 分钟 + 传输约 0.93 GB | GPU 渲染 + 系统裁剪（见风险①②） |

## 2. 「记忆」会不会丢——分四层，答案不同

**① 应用的数据记忆：不会丢。**
`%APPDATA%\todo-bufan\` 下的 `todos.json`（任务/人员档案/设置）、`backups/`、`files/`
（附件）整个目录拷过去就在。这是用户的数据，与哪台机器无关。

**② 项目的「结论记忆」：不会丢——它已经外置在仓库文档里。**
这正是 `docs/HANDOFF.md` 存在的目的：踩过的坑、构建方法、判断标准全部沉淀进仓库。
新机器上的任何助手读完 `docs/HANDOFF.md` 就能接手，**不依赖任何一段对话历史**。

**③ 原会话的「过程记忆」：不会跟过去。**
新助手是全新实例。但第②层已把值得留的都沉淀了，丢的是过程、保住的是结论。

**④ 助手产品层的记忆文件**（跨机器是否同步）：**没有把握，不打包票，建议实测**。
即使不同步，第②层的仓库文档也足以让新助手接手开发。

## 3. 三个真实风险（先实测，没有一个可以打包票）

### 风险① GPU 渲染——最大的不确定点

GPUI 走 GPU 加速渲染（wgpu）。**Hyper-V 虚拟机默认没有 GPU 直通**，
wgpu 可能落到软件渲染（能出窗口但慢），也可能直接黑屏；
裁剪过的系统（如 Tiny11）驱动栈更不完整，风险更高。

**顺序纪律：先跑掉最便宜的验证再搬别的东西。**
把 dist 包里的 `todo-bufan.exe` 单独拷进 VM 双击运行，看窗口能否出现、渲染是否卡顿。
这一步 5 分钟——如果黑屏，后面搬 1GB 工具链全是白费功夫。
黑屏的解法是 Hyper-V GPU 分区（GPU-P），那是另一套配置工作，别在 VM 里装显卡驱动（没有真 GPU）。

### 风险② fxc.exe（只在要构建时才需要）

不必装 Windows SDK：`build.rs` 查找 fxc 的顺序里**第一个就是 `GPUI_FXC_PATH` 环境变量**。
把 fxc.exe（178 KB）拷过去，设 `GPUI_FXC_PATH` 指向它即可。

### 风险③ 网络

如果原机器的 git 推拉靠本机代理（如 `127.0.0.1:7897`），新机器没有这个代理。
要么直连（路径不同，未必同样被墙），要么在新机器配同样的 scoped 代理：
`git config --global http.https://github.com.proxy http://127.0.0.1:<port>`。
只做目的 A/B 不需要网络。

## 4. 分目的清单

### 目的 A：应用装到新机器用

```
拷贝 → 新机器任意目录：
  todo-bufan.exe            （dist 包解压）
  START-HERE.txt / README.md
拷贝 → 新机器的 %APPDATA%\todo-bufan\：
  todos.json  backups\  files\     （整个目录）
```

### 目的 B：新机器上的助手接手项目

```
二选一：
  a. clone 仓库（私有仓库需只读 PAT）
  b. 把代码 zip 直接拷过去
它接手后第一件事：读 docs/HANDOFF.md
```

### 目的 C：新机器继续开发构建

```
建议目录布局（与原机器一致，构建命令才不用改）：
  <工作区根>\dida-gpui\          解压代码 zip
  <工作区根>\.toolchain\         两个工具链分卷都解压到这一处，拼出完整目录
  fxc.exe                        放任意位置

设置环境变量（用户级）：
  GPUI_FXC_PATH = <fxc.exe 的完整路径>

构建命令（仓库根目录）：
  .toolchain\cargo\bin\cargo.exe +stable-x86_64-pc-windows-gnu ^
    build --release --target x86_64-pc-windows-gnu -j 2

发版：scripts\release.ps1（自动找工具链与 fxc）
三条构建铁律（-j 2 / DEBUG=0 / 显式 GNU 目标）见 docs/HANDOFF.md §2。
```

## 5. 迁移包怎么再生成

工具链（约 3.3 GB 源，压完约 0.93 GB，两个分卷都在 GitHub Release 单文件 2 GB 限内）：

```powershell
# 干跑：只统计每个分卷的文件数与字节数，不写盘（用来核对范围）
python scripts\toolchain_pack.py --dry-run

# 正式打包 + 自带三重校验（CRC / 条目数 / 未压缩总字节）
python scripts\toolchain_pack.py --root <工作区根> --out <输出目录>
```

- 脚本只用标准库；已通过 `--dry-run` 核对（rustup 卷 418 个文件，cargo+mingw 卷 27024 个）。
- 会自动钳位早于 1980 年的文件时间戳（cargo 缓存里有），**只改压缩包内的时间，不动源文件**。
- 已校验通过的分卷会被沿用，不会重复压缩。

其余包：

```
代码 zip    ：git archive --format=zip -o todo-bufan-code.zip HEAD
数据目录    ：直接拷 %APPDATA%\todo-bufan（或打成 zip）
fxc.exe     ：单文件，从 fxc 查找路径取（见 docs/WINDOWS-SDK-RELEASE-BUILD.md）
```

### 传过去（四选一）

| 方式 | 适用 | 说明 |
|---|---|---|
| **GitHub Release 资产** | 全部 | 私有仓库下载需 PAT；**单文件上限 2 GB**；先传小包搭环境，最后传工具链分卷 |
| **PowerShell Direct** | 全部（大文件首选） | 宿主机管理员 PowerShell：`Copy-VMFile -Name "<VM名>" -SourcePath <主机文件> -DestinationPath <VM内路径> -FileSource Host -CreateFullPath`，不走网络、不受剪贴板限制 |
| **增强会话的驱动器重定向** | 小文件 | 仅「增强会话」模式的 VM 连接才有剪贴板与驱动器重定向 |
| **网络共享** | 全部 | 主机建共享文件夹，VM 用 `\\主机名\共享名` 访问 |
