# 发布流程与规范（Release Process）

> 目的：把 vX.Y.Z 发布做成可重复、少踩坑的流程。本文记录**规范**与**已经踩过的坑**，
> 尤其是一次用 PowerShell 手撸 GitHub API 发布时把 release 正文搞成乱码、命名不合规的事故。
> 构建侧（fxc.exe / 着色器预编译）见 `WINDOWS-SDK-RELEASE-BUILD.md`，本文只管“发布”。

## 1. 版本号与命名规范（必须一致）

| 位置 | 形式 | 例 |
|---|---|---|
| `Cargo.toml` `[package].version` | `X.Y.Z`（**无 v 前缀**） | `0.3.0` |
| git tag | `vX.Y.Z`（**有 v 前缀**） | `v0.3.0` |
| GitHub Release 名称 | **`Todo不烦 vX.Y.Z`** | `Todo不烦 v0.3.0` |
| 下载包文件名 | `todo-bufan-vX.Y.Z-windows-x64.zip` | `todo-bufan-v0.3.0-windows-x64.zip` |

- 版本号的**唯一真源是 `Cargo.toml`**；`scripts/release.ps1`、`pack_release.py`、`upload_release.py`
  都从这里取版本，不要各处手填。
- **Release 名称不是裸 `vX.Y.Z`**，前缀是产品名 `Todo不烦 `。历史 release 侧边栏就是
  `Todo不烦 v0.2.0` / `Todo不烦 v0.1.0`，新包要与之对齐。
- tag 与 Release 名称里的版本号都带 `v`；只有 `Cargo.toml` 不带。别写反。

## 2. 发布正文规范

- 正文 = **`docs/RELEASE-NOTES.md` 全文**，把占位符替换后整段贴进去，**不要另写一段摘要**：
  - `{version}` → `X.Y.Z`
  - `{size_mb}` → zip 字节 / 1024 / 1024，保留 1 位小数（如 `14.7`）
  - `{sha256}` → **实际上传的那个 zip** 的 SHA-256
- `upload_release.py` 就是这么做的（读 `RELEASE-NOTES.md`、替换、PATCH）。手撸也要照这个来。
- 正文里不要自己加 `## vX.Y.Z —— …` 这种一级标题：标题由 Release 名称承担，正文从 `### 下载` 起。

## 3. 标准发布路径（首选，别绕开）

```
# 需要：真实 Python（非商店占位符） + fxc.exe（见 WINDOWS-SDK-RELEASE-BUILD.md）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1            # test→build→pack→verify
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1 -Upload     # 再走 upload_release.py 发布
git push origin main v0.3.0                                                        # 代码 + tag
```

`upload_release.py` 已内置：先按 tag 找/建 release（名称 `Todo不烦 vX.Y.Z`）→ 删旧资源 →
上传新 zip → 校验远端 `asset.size == 本地字节数` → 用模板 PATCH 正文。**优先用它。**

## 4. 编码坑（本次事故根因，务必避免）

**症状**：GitHub release 正文中文全变 `â€" ç"¦…` 之类乱码。

根因两条，都来自 Windows PowerShell 5.1：

1. **发请求时**：`Invoke-RestMethod -Body <字符串> -ContentType 'application/json'`（不带 charset）
   会把字符串按 **Latin-1/系统 ANSI** 编码成请求体，中文 UTF-8 被逐字节错解 → 存进 GitHub 就是乱码。
   - 对策：把 JSON 转成 **UTF-8 字节**再发，并声明 charset：
     ```powershell
     $json  = @{ name=$name; body=$body } | ConvertTo-Json -Compress
     $bytes = [System.Text.Encoding]::UTF8.GetBytes($json)
     Invoke-RestMethod ... -Method Patch -Body $bytes -ContentType 'application/json; charset=utf-8'
     ```
   - 或直接 `python scripts\upload_release.py <zip>`（Python `json.dumps().encode()` 天然 UTF-8）。
2. **脚本自身**：PS 5.1 读**无 BOM 的 `.ps1`** 时按 ANSI 解码，脚本里的**中文字面量**（如
   `"Todo不烦"`）会先变乱码，甚至破坏引号导致解析报错。
   - 对策（任一）：把 `.ps1` 存成 **UTF-8 with BOM**；或**源里不写非 ASCII**，用码点拼
     （`'Todo'+[char]0x4E0D+[char]0x70E6`）；或需要中文就从 UTF-8 文件读进来（`-Encoding UTF8`）。

> 校验有没有修好：PATCH 后 `GET` 回来，把 body 前 200 字用 UTF-8 写文件再读，肉眼确认
> “性能大版本”等词正常，而不是 `æ€§èƒ½…`。

## 5. 打包坑

- **`Compress-Archive` 偶发丢条目 / 截断**：本次一个 zip 从 15.4MB 变成 14100 字节，
  里面**没有 exe**，直接导致上传出一个 14KB 的坏资源。
  - 对策：用 `pack_release.py`，或 **.NET `System.IO.Compression.ZipArchive` 显式 `CreateEntry`
    逐个写入**（exe / README.md / START-HERE.txt）。
  - 上传**前**核对：zip 字节数、`ZipArchive` 成员列表、exe 条目大小 ≈ 40MB。
- 上传**后**核对：远端 `asset.size` 必须等于本地 zip 字节数（`upload_release.py` 已做这步，手撸别漏）。
- 资源 Content-Type 用 `application/zip`（或 `application/octet-stream`）。

## 6. 环境注意

- **python 可能是商店占位符**：`python --version` 若提示“Python was not found”，说明是
  `WindowsApps` 的 App Execution Alias，`release.ps1` 的 pack/verify/upload 会失败。
  → 装真实 Python，或按第 4/5 节用 PowerShell 复刻（注意编码与打包校验）。
- **缺 fxc.exe 时标准 release 直接 panic**：见 `WINDOWS-SDK-RELEASE-BUILD.md`。可用
  `GPUI_FXC_PATH` 指向一个现成的 `fxc.exe`（x64，约 182,616 字节）而无需装整套 SDK。
- 交付 zip 时给**完整绝对路径或文件卡片**，别只给省略路径。

## 7. 一页清单（发布 vX.Y.Z 时照着走）

1. `Cargo.toml` 改 `X.Y.Z`，同步 `Cargo.lock` 里本包的 version。
2. 更新 `docs/RELEASE-NOTES.md` 的“vX.Y.Z 相比 v(X.Y-1).Z”章节。
3. 提交 `chore(release): vX.Y.Z …`（标题 ≤72 字符），`git tag -a vX.Y.Z`。
4. 有 fxc：`scripts\release.ps1` 出 `dist\todo-bufan-vX.Y.Z-windows-x64.zip`；核对大小/成员。
5. 发布：`scripts\release.ps1 -Upload`（或按第 4 节用 UTF-8 字节手撸），名称 `Todo不烦 vX.Y.Z`，
   正文取模板、填 `{version}/{size_mb}/{sha256}`。
6. `git push origin main vX.Y.Z`。
7. 打开 release 页确认：名称正确、中文不乱码、资源大小对、SHA 对得上。
