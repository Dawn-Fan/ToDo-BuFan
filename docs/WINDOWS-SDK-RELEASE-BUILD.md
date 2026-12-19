# 装 Windows SDK 补齐标准 release 构建 —— 人工操作指引

写于 2026-12-19。这份文档是**给人照着点鼠标**的，不是给助手执行的：
第 6 节说明为什么 UAC 那一下必须你自己按。

> **状态：本机已完成（2026-12-19 16:22 核对）。**
> `Microsoft.WindowsSDK.10.0.26100` 已装好，`fxc.exe` 落在
> `C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe`，
> 标准 release 已构建并验证（见第 11 节）。
> 下面第 2 节记录的是**装之前**的机器现状，保留着是为了给换机器 / 重装时对照，
> 不要当成当前事实读。

## 1. 到底缺什么

`gpui-pre-windows` 的 build script 里，着色器编译被包在

```rust
#[cfg(target_os = "windows")]
#[cfg(not(debug_assertions))]
compile_shaders();
```

也就是说**只有 release 构建**才需要 `fxc.exe`（把 `src/shaders.hlsl` 和
`src/color_text_raster.hlsl` 预编译成 9 个模块的字节数组）。debug 构建走运行时
`D3DCompile`，所以现在这台机器 debug 一切正常、release 直接

```
panic: Failed to find fxc.exe
```

`fxc.exe` 只随 **Windows SDK** 分发，装到
`<SDK 安装目录>\bin\<版本>\x64\fxc.exe`。

build script 找它的顺序（照 `build.rs` 抄下来的，三条命中任意一条即可）：

1. 环境变量 `GPUI_FXC_PATH` 指向的、**确实存在**的路径
2. `where.exe fxc.exe` —— 也就是在 `PATH` 里
3. 读注册表 `HKLM\SOFTWARE\WOW6432Node\Microsoft\Microsoft SDKs\Windows\v10.0`
   的 `InstallationFolder`，取 `bin\` 下**版本号最大**的目录里的 `x64\fxc.exe`

> 关键结论：**我们只要这一个 exe，不需要 Visual Studio、不需要链接器、不需要 SDK 的头文件和库。**
> 本项目用的是 mingw-w64（GNU 目标工具链），链接完全不碰 MSVC。

## 2. 本机现状（已核对，2026-12-19）

| 项 | 值 | 影响 |
|---|---|---|
| 系统 | Windows 10 Pro 显示版本 26H2，Build **26300**，x64 | 选 SDK 时按 26100/28000 这一代 |
| winget | **v1.30.320 可用** | 推荐走 winget |
| `HKLM\...\Microsoft SDKs\Windows\v10.0` | **不存在** | 从没装过 SDK，不是路径没找到 |
| `C:\Program Files (x86)\Windows Kits\10\bin` | **不存在** | 同上 |
| `where.exe fxc.exe` | 找不到 | 同上 |
| Visual Studio Installer | **不存在** | 别照网上「在 VS Installer 里勾组件」的说法操作，你这台机器没那套东西 |
| C 盘剩余 | 187.7 GB | 空间不是问题 |
| 当前 shell 是否管理员 | **否** | 一定会弹 UAC |

winget 目录里能装到的版本（`winget search --id Microsoft.WindowsSDK`）：
`10.0.28000` / `10.0.26100` / `10.0.22621` / `10.0.22000` / `10.0.20348` /
`10.0.19041` / `10.0.18362` / `10.0.17763` / `10.0.17134`。

**建议装 `10.0.26100`**：和 Build 26300 同代、非预览版，且肯定带 `fxc.exe`。

## 3. 路线 A：winget（推荐，一条命令）

用**普通** PowerShell 或终端即可（不需要先以管理员身份打开——
安装器会自己弹 UAC）。

```powershell
winget install --id Microsoft.WindowsSDK.10.0.26100 -e --accept-package-agreements --accept-source-agreements
```

会发生什么：

1. 下载一个几 MB 的引导程序 → 再从微软 CDN 拉真正的包（**约 1–1.5 GB，5–20 分钟**，看网速）
2. 中途弹 **1 次 UAC**，标题类似「你要允许此应用对你的设备进行更改吗」，
   程序名 `Windows SDK ... 安装程序`，发布者 `Microsoft Corporation` → 点「是」
3. 安装器图形界面会自己走完，**全程不要改组件选择**（默认就含桌面 C++ 工具，
   也就是 `fxc.exe` 所在的那一组）

装完先别急着重启，直接跳到第 5 节验证。

## 4. 路线 B：官方独立安装器（想要最新版 / winget 卡住时）

1. 打开微软官方下载页：<https://developer.microsoft.com/en-us/windows/downloads/windows-sdk/>
   （页面顶部选最新的那个 SDK，下载 `winsdksetup.exe`）
2. 运行 `winsdksetup.exe` → 弹 UAC → 点「是」
3. 选「**Install to a specific directory**」，保持默认 `C:\Program Files (x86)\Windows Kits\10`
4. 组件树里**至少要勾中**含「Desktop C++」字样的那一项
   （不同版本措辞略有差异，常见是 `Windows SDK for Desktop C++ Apps` /
   `Desktop C++ Tools and Windows`）。
   `fxc.exe` 就在这一组里；只勾「Universal CRT」或「Managed (.NET)」**拿不到它**。
5. 下载 + 安装，中途可能再弹 1–2 次 UAC（装 Windows 驱动组件、装 .NET 相关前置时）

> 各版本的组件标签确实不完全一致，所以**别靠我这段描述判断装没装对**，
> 用第 5 节的命令验一下才算数。

## 5. 验证 fxc.exe 真的到位了

在普通 PowerShell 里跑：

```powershell
# ① 注册表推导路径（build.rs 用的就是这条）
$k = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Microsoft SDKs\Windows\v10.0'
if (Test-Path $k) {
    $root = (Get-ItemProperty $k).InstallationFolder
    $fxc = Get-ChildItem (Join-Path $root 'bin') -Recurse -Filter fxc.exe -ErrorAction SilentlyContinue |
           Where-Object { $_.FullName -match '\\x64\\' } |
           Sort-Object FullName -Descending | Select-Object -First 1
    Write-Output ("fxc: " + $fxc.FullName)
    & $fxc.FullName 2>&1 | Select-Object -First 2
} else { Write-Output 'SDK 注册表键仍不存在 —— 说明没装成功' }

# ② 直接扫盘（注册表键没写成功时的兜底确认）
Get-ChildItem 'C:\Program Files (x86)\Windows Kits\10\bin' -Recurse -Filter fxc.exe -ErrorAction SilentlyContinue |
    Select-Object FullName, Length
```

判据：能列出 `...\bin\<某个版本>\x64\fxc.exe`，且第二条命令打印出 fxc 的版本横幅
（形如 `Microsoft (R) Direct3D Shader Compiler`）。

本项目要的是 `vs_4_1` / `ps_4_1` 目标，任何上面列出的 SDK 版本都支持，不用纠结。

## 6. UAC 授权指引（这一节是给你按的，不是给我按的）

### 6.1 我不会代你点，原因写死在这里

UAC 是「让人类确认这次改动」的最后一道闸。我能读屏幕、能发合成点击，
所以技术上确实点得动——但那等于**让自动化绕过它自己该被拦的那一下**。
一旦我判断错了（弹窗背后其实是别的东西、或者装的是错的东西），
系统级改动不可逆，事后追责不到任何人。所以这道工序我固定交回给你。

### 6.2 按「是」之前，花 5 秒核对三件事

真弹窗长这样，且**只有真的才会这样**：

- 整个屏幕变暗，你**截不到图**（安全桌面，普通进程的截屏 API 拿不到内容）。
  如果我或任何程序「截到了 UAC 弹窗」，那一定是伪造的窗口，**点「否」**。
- 任务栏、其它窗口都点不动，只有这个框能操作。
- 窗口里明确写着：
  1. **程序名**：`consent.exe`（点「详细信息」能看到完整路径，
     必须是 `C:\Windows\System32\consent.exe`）
  2. **发布者**：`Microsoft Corporation`
  3. **请求的操作**：和当前动作对得上（装 SDK 时是 Windows Installer / 安装程序；
     不该出现「未知」或莫名其妙的脚本宿主）

三条里有任何一条不对，就点「否」，然后我们重新看是哪一步走歪了。

### 6.3 弹错了 / 手滑点了「否」怎么恢复

- winget 会直接报 `0x800704c7`（操作被用户取消）或安装失败，**不会留下半个 SDK**。
  重跑第 3 节那条命令即可，它会续传下载。
- 独立安装器会提示安装被中断，重跑 `winsdksetup.exe` 同样安全。
- 想确认有没有装残：跑第 5 节的两条命令。注册表键不存在 + 扫不到 `fxc.exe`
  就是干净的，可以放心重来。

### 6.4 这台机器踩过的一个坑（重要）

之前尝试装 SDK 时，有一个**残留的 `consent.exe` 卡在安全桌面上**，
结果所有合成输入（鼠标、键盘）都送不进任何窗口，屏幕看起来「点了没反应」。
如果你之后遇到这个现象：

1. 先按一次 **Esc**（把当前 UAC 关掉）；
2. 还不行就 `Ctrl+Shift+Esc` 打开任务管理器（这一步是真实键盘，一定能用），
   结束所有 `consent.exe`；
3. 再不行就注销重登。

**不要用重启来掩盖它**——那只是把没点掉的授权延后了。

## 7. 装完之后，回到仓库怎么构建

```bash
cd dida-gpui

# 便携工具链（仓库自带，别用系统 Rust）
TC="$(cd .. && pwd)/.toolchain"
export RUSTUP_HOME="$TC/rustup" CARGO_HOME="$TC/cargo"
export PATH="$TC/mingw-tools/mingw64/bin:$CARGO_HOME/bin:$PATH"

# 正在跑的程序会占住 exe，不杀掉链接阶段会报「拒绝访问 (os error 5)」
taskkill //F //IM dida-gpui.exe

# 标准 release：这次**不要**设 CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS
CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS= \
CARGO_PROFILE_RELEASE_STRIP=true \
CARGO_PROFILE_RELEASE_LTO=false \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=4 \
cargo +stable-x86_64-pc-windows-gnu build --release --target x86_64-pc-windows-gnu -j 2
```

三个不能省的细节：

- `-j 2`：默认并行度下 rustc 会在编译大依赖时内存访问违规崩溃。
- 先杀 `dida-gpui.exe`：链接步骤写不进被占用的 exe。
- **`CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS` 必须显式清空**，
  否则它可能从上一个 shell / 脚本里继承成 `true`，你以为在做标准 release，
  其实还是那个绕过 SDK 的变通版。

如果 SDK 装了但注册表键没写成功（少数情况），用第 1 节的第 1 条通道直接指过去：

```bash
GPUI_FXC_PATH='C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe' \
cargo +stable-x86_64-pc-windows-gnu build --release --target x86_64-pc-windows-gnu -j 2
```

## 8. 怎么确认这次「真的」走了 fxc 预编译

```powershell
$repo = 'C:\Users\40423\.qwenworkcn\workspace\339e2b68-1539-466f-94ae-0652ea43db57\dida-gpui'
Get-ChildItem "$repo\target\x86_64-pc-windows-gnu\release\build" -Recurse -Filter shaders_bytes.rs |
    Select-Object FullName, Length, LastWriteTime
```

- 有 `shaders_bytes.rs` 且体积在几十 KB 量级 → fxc 跑过了，着色器是**预编译**进二进制的。
- 找不到这个文件 → 要么编译失败，要么 `debug_assertions` 还是开着的（回到第 7 节第三条）。

再补一个体感判据：标准 release 的冷启动**没有**那 100–300ms 的着色器编译停顿。

## 9. 失败排查表

| 现象 | 真实原因 | 怎么办 |
|---|---|---|
| `panic: Failed to find fxc.exe` | SDK 没装成功，或只装了 UWP/Managed 组件 | 跑第 5 节；确实装不到注册表路径就用 `GPUI_FXC_PATH` |
| `Shader compilation failed for ...` | 找到了 fxc 但目标档位不对 / 路径含奇怪字符 | 看它报的 stderr；确认用的是 `x64\` 下的 fxc，不是 `x86\` |
| 链接阶段 `拒绝访问 (os error 5)` | 旧的 `dida-gpui.exe` 还在跑 | `taskkill //F //IM dida-gpui.exe` 再编 |
| 编译中途 rustc 崩溃（内存访问违规） | 并行度太高 | 确认带了 `-j 2` |
| winget 卡在下载 | 微软 CDN 慢 | 换路线 B，或换网络后重跑（会续传） |
| 屏幕变暗但谁都点不动 | 残留 `consent.exe` 占住安全桌面 | 见 6.4 |

## 10. 装完之后要做的事

1. 标准 release 重新出包，替换 `outputs/dida-gpui.exe`；
2. 用真实数据跑一次冒烟（照例先备份数据文件）；
3. 把 README 里那一节从「没有 SDK 怎么办」改成「本机已装，变通方案留给别的机器」；
4. 补一条 `chore(build)` 提交。

## 11. 本机的实际结果（2026-12-19）

装完后按第 7 节走的实际产出，留在这里当基线，下次构建对不上就说明环境变了：

| 项 | 结果 |
|---|---|
| SDK | `Microsoft.WindowsSDK.10.0.26100` / 10.0.26100.7705 |
| fxc.exe | `…\bin\10.0.26100.0\x64\fxc.exe`（182,616 B），另有 arm64 / x86 两份 |
| 注册表 | `HKLM\SOFTWARE\WOW6432Node\…\Windows\v10.0` → `C:\Program Files (x86)\Windows Kits\10\` |
| 需要设 `GPUI_FXC_PATH` 吗 | **不需要**，注册表通道自动命中（`bin\` 下版本号最大的目录就是 10.0.26100.0） |
| 构建耗时 | 8 分 13 秒（`debug_assertions` 从 true 翻到 false，依赖全部重编） |
| 产物 | 41,668,608 B ≈ **39.7 MB**（变通版 47.4MB，debug 版 146MB） |
| 预编译证据 | `out/shaders_bytes.rs` 368,876 B，18 个常量（9 模块 × vs/ps）齐全 |

冒烟结果：用真实数据启动，16 个任务全部在；负责人范围收窄、取消、详情面板的
交接状态与日志都正常，没有崩溃。

一个值得记的细节：`bin\` 目录下同时存在 `arm64` / `x64` / `x86` 三个**架构目录**
和若干**版本号目录**混在一起。build.rs 的排序把非数字名（`x64` 等）解析成空数组、
排到最小，所以恰好没踩坑；但这属于「碰巧对」，如果哪天某个 SDK 装出一个
数字更大的怪目录，推导就会指到不存在的路径——真遇到就直接用 `GPUI_FXC_PATH` 指死，
别去改依赖。
