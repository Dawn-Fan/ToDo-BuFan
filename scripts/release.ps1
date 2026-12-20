<#
  One-shot release pipeline: preflight -> test -> build -> pack -> verify.

  Written because the same four stages were run as six separate commands this
  session, and each command that touches cargo needs its own host-execution
  approval. One script = one approval.

  ASCII-only on purpose. PowerShell 5.1 reads a BOM-less .ps1 as ANSI, so
  Chinese comments turn into mojibake, and the automation channel redacts
  non-UTF8 stdout as binary -- a passing build would come back unreadable.
  Chinese text lives in docs/START-HERE.txt and docs/RELEASE-NOTES.md instead.

  Usage (from the repo root):
    powershell -NoProfile -ExecutionPolicy Bypass -File scripts\release.ps1
    ... -SkipBuild              # repack/verify only
    ... -Upload                 # also replace the GitHub Release asset
    ... -Launch                 # start the packed exe for a UI check
    ... -DataPath C:\...\stress.json   # fixture for -Launch
#>

[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$Upload,
    [switch]$Launch,
    [string]$DataPath = '',
    [string]$OutDir = '',
    [string]$PythonPath = '',
    [int]$Jobs = 2
)

$ErrorActionPreference = 'Stop'
$Repo = Split-Path -Parent $PSScriptRoot
$Root = Split-Path -Parent $Repo
$Tc = Join-Path $Root '.toolchain'
$Log = Join-Path $Repo 'dist\release-pipeline.log'
$Started = Get-Date

New-Item -ItemType Directory -Force -Path (Join-Path $Repo 'dist') | Out-Null
[System.IO.File]::WriteAllText($Log, "=== release pipeline start $Started ===`r`n", (New-Object System.Text.UTF8Encoding($false)))

function Log($msg) {
    [System.IO.File]::AppendAllText($Log, "$msg`r`n", (New-Object System.Text.UTF8Encoding($false)))
}
function Say($msg) {
    Write-Output $msg
    # Every progress line also goes to the log. When this script is started
    # detached, or the caller's stdout pipe dies (a tool call timing out does
    # exactly that), a Write-Output-only trace leaves nothing behind and the run
    # is unanswerable. The log is the source of truth, not the console.
    [System.IO.File]::AppendAllText($Log, "$msg`r`n", (New-Object System.Text.UTF8Encoding($false)))
}

function Fail($step, $reason) {
    Say "STEP=$step RESULT=FAIL"
    Say "REASON=$reason"
    Say "LOG=$Log"
    exit 1
}

# ---------------------------------------------------------------- preflight
Say 'STEP=preflight BEGIN'

if (-not (Test-Path (Join-Path $Tc 'cargo\bin\cargo.exe'))) {
    Fail 'preflight' "portable toolchain not found at $Tc"
}
if (-not (Test-Path (Join-Path $Tc 'rustup\toolchains\stable-x86_64-pc-windows-gnu'))) {
    Fail 'preflight' 'stable-x86_64-pc-windows-gnu toolchain not installed'
}

# fxc.exe is what separates the standard release from the shader-workaround
# build. gpui's build script looks it up via GPUI_FXC_PATH, then PATH, then the
# SDK registry key. We scan the SDK bin directories directly: probing PATH with
# where.exe is both unnecessary and fatal under ErrorActionPreference=Stop when
# the tool is simply absent.
$fxc = $null
if ($env:GPUI_FXC_PATH -and (Test-Path $env:GPUI_FXC_PATH)) { $fxc = $env:GPUI_FXC_PATH }
if (-not $fxc) {
    $bin = 'C:\Program Files (x86)\Windows Kits\10\bin'
    if (Test-Path $bin) {
        $cand = Get-ChildItem $bin -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending |
            Where-Object { Test-Path (Join-Path $_.FullName 'x64\fxc.exe') } |
            Select-Object -First 1
        if ($cand) { $fxc = Join-Path $cand.FullName 'x64\fxc.exe' }
    }
}
if (-not $fxc) {
    Fail 'preflight' 'fxc.exe not found - would silently ship the shader-workaround build (see docs/WINDOWS-SDK-RELEASE-BUILD.md)'
}
Say "FXC=$fxc"

# The fallback build was produced by turning release debug_assertions on.
# If it is still exported in this shell we would ship 47 MB of debug checks
# without any error, so clear it explicitly rather than inherit it.
if (Test-Path Env:\CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS) {
    Log "cleared inherited CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=$env:CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS"
    Remove-Item Env:\CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS
}

$env:RUSTUP_HOME = Join-Path $Tc 'rustup'
$env:CARGO_HOME = Join-Path $Tc 'cargo'
# Append, never replace: overwriting PATH drops /usr/bin and the next pipe to
# tail/grep fails with "command not found", which looks like a build error.
$env:PATH = (Join-Path $Tc 'mingw-tools\mingw64\bin') + ';' + (Join-Path $env:CARGO_HOME 'bin') + ';' + $env:PATH
$env:CARGO_PROFILE_DEV_DEBUG = '0'
# 发布瘦身参数（fat LTO / codegen-units=1 / panic=abort / strip）统一写在 Cargo.toml 的
# [profile.release] 里，这里**不再用 env 覆盖**——之前设的 LTO=thin、CODEGEN_UNITS=4 会盖掉
# Cargo.toml 的 fat/1，把 exe 从 ~17MB 又涨回 ~38MB。要保持唯一真源，别在这里改这两个。
$env:PATH = ($fxc | Split-Path -Parent) + ';' + $env:PATH

# Pin the output directory. An inherited CARGO_TARGET_DIR silently sends the
# whole build elsewhere: it happened here, a leftover export from an earlier
# command redirected the release build into .verify\testkit-target, the repo's
# target\...\release\todo-bufan.exe stayed stale, and the freshness gate below
# was the only thing that noticed. Never trust an ambient value for this.
$env:CARGO_TARGET_DIR = Join-Path $Repo 'target'
Say "TARGET_DIR=$env:CARGO_TARGET_DIR"

# A running todo-bufan.exe locks its own file; the GNU link step then dies with
# "Access denied (os error 5)" after a long compile. But the user may be running
# the app right now -- possibly the copy extracted from the published zip, which
# is not our build artifact and none of this script's business. Only stop
# instances whose executable lives under this repo's target directory.
$mine = @()
foreach ($p in @(Get-Process -Name 'todo-bufan', 'rel-stress' -ErrorAction SilentlyContinue)) {
    try {
        $path = $p.Path
        if ($path -and $path.StartsWith($Repo, [System.StringComparison]::OrdinalIgnoreCase)) { $mine += $p }
    } catch {
        # Access denied on Path means we cannot prove it is ours, so do not touch it.
    }
}
$others = @(Get-Process -Name 'todo-bufan', 'rel-stress' -ErrorAction SilentlyContinue) |
    Where-Object { $mine.Id -notcontains $_.Id }
if ($others.Count -gt 0) {
    Log "NOTE: leaving $($others.Count) running instance(s) alone (not built from this repo): $($others.Id -join ',')"
}
if ($mine.Count -gt 0) {
    Log "stopping $($mine.Count) repo-built instance(s): $($mine.Id -join ',')"
    $mine | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Seconds 2
}

Say 'STEP=preflight RESULT=OK'

function Invoke-Cargo($name, [string[]]$cargoArgs) {
    Say "STEP=$name BEGIN"
    Set-Location $Repo
    # cargo writes progress and warnings to stderr. Merging that into the
    # pipeline under ErrorActionPreference=Stop turns an ordinary "warning:"
    # line into a terminating error, so relax it here and judge by exit code.
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $out = & "$env:CARGO_HOME\bin\cargo.exe" @cargoArgs 2>&1 | Out-String
    $code = $LASTEXITCODE
    $ErrorActionPreference = $prev
    Log "--- $name ---`r$out"
    if ($code -ne 0) {
        $tail = ($out -split "`r?`n" | Where-Object { $_ -match '^(error|warning: build failed)' } | Select-Object -First 5) -join ' || '
        if (-not $tail) { $tail = ($out -split "`r?`n" | Where-Object { $_ } | Select-Object -Last 3) -join ' || ' }
        Fail $name "exit=$code :: $tail"
    }
    $line = ($out -split "`r?`n" | Where-Object { $_ -match 'test result:' } | Select-Object -First 1)
    if ($line) { Say "TESTRESULT=$($line.Trim())" }
    $warn = ([regex]::Matches($out, '(?m)^warning:')).Count
    Say "RUST_WARNINGS=$warn"
    Say "STEP=$name RESULT=OK"
}

# Returns via script-scope variables rather than an array: PowerShell unrolls a
# returned @($code, $text) into the output stream, so $r[1] silently becomes the
# second *element* instead of the whole captured text once the text has newlines.
$script:NativeCode = 0
$script:NativeOut = ''
function Run-Native($exe, [string[]]$nativeArgs) {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $script:NativeOut = & $exe @nativeArgs 2>&1 | Out-String
    $script:NativeCode = $LASTEXITCODE
    $ErrorActionPreference = $prev
}

# --------------------------------------------------------------------- test
Invoke-Cargo 'test' @('+stable-x86_64-pc-windows-gnu', 'test', '--target', 'x86_64-pc-windows-gnu', "-j$Jobs")

# -------------------------------------------------------------------- build
$Exe = Join-Path $Repo 'target\x86_64-pc-windows-gnu\release\todo-bufan.exe'
if ($SkipBuild) {
    if (-not (Test-Path $Exe)) { Fail 'build' "-SkipBuild given but no exe at $Exe" }
    Say 'STEP=build RESULT=SKIP'
} else {
    Invoke-Cargo 'build' @('+stable-x86_64-pc-windows-gnu', 'build', '--release', '--target', 'x86_64-pc-windows-gnu', "-j$Jobs")
    if (-not (Test-Path $Exe)) { Fail 'build' "cargo said OK but no exe at $Exe" }
    $item = Get-Item $Exe
    # Deliberately NOT "exe must be newer than this run started": an incremental
    # build legitimately leaves the artifact untouched when nothing changed, so
    # that test fails on a healthy repo. "newer than the newest source" is the
    # question that matters, and verify_release.py owns it -- two copies of one
    # predicate would drift (IMPLEMENTATION-NOTES 4.20).
    Say "EXE_BYTES=$($item.Length)"
    Say "EXE_MTIME=$($item.LastWriteTime)"
}

# --------------------------------------------------------------------- pack
# Find a Python. PATH lookup alone is not enough here: the interpreter this
# machine actually has lives in a managed directory that the interactive shell
# exports but a detached PowerShell does not inherit.
$python = ''
if ($PythonPath -and (Test-Path $PythonPath)) {
    $python = $PythonPath
} else {
    $candidates = @()
    foreach ($c in 'python3', 'python', 'py') {
        $g = Get-Command $c -ErrorAction SilentlyContinue
        if ($g -and $g.Source) { $candidates += $g.Source }
    }
    foreach ($hint in @(
            (Join-Path $Root '..\..\bin\python\python.exe'),
            (Join-Path $Root '..\..\bin\python\python3.exe'),
            (Join-Path $env:LOCALAPPDATA 'Programs\Python\Python313\python.exe'),
            (Join-Path $env:LOCALAPPDATA 'Programs\Python\Python312\python.exe'),
            (Join-Path $env:LOCALAPPDATA 'Microsoft\WindowsApps\python.exe')
        )) {
        $resolved = $null
        try { $resolved = (Resolve-Path $hint -ErrorAction SilentlyContinue).Path } catch { }
        if ($resolved -and (Test-Path $resolved)) { $candidates += $resolved }
    }
    if ($candidates.Count -gt 0) { $python = $candidates[0] }
}
if (-not $python) { Fail 'pack' 'no python interpreter found (pass -PythonPath C:\...\python.exe)' }
Say "PYTHON=$python"

function Emit($raw) {
    # Print only the machine-readable lines to stdout; the raw capture is already
    # in the log. Printing the whole blob through Say would log it a second time.
    ($raw -split "`r?`n" | Where-Object { $_ -match '^(STEP=|FAIL|zip_|exe_|sha256|version=|members=|remote_|local_|release_url|asset_url|uploaded_|delete_old)' }) -join "`n" | ForEach-Object { Write-Output $_ }
}

if (-not $OutDir) { $OutDir = Join-Path $Repo 'dist' }
Say 'STEP=pack BEGIN'
Run-Native $python @((Join-Path $PSScriptRoot 'pack_release.py'), $OutDir)
Log "--- pack ---`r$script:NativeOut"
if ($script:NativeCode -ne 0) { Fail 'pack' (($script:NativeOut -split "`r?`n" | Where-Object { $_ } | Select-Object -Last 3) -join ' || ') }
Emit $script:NativeOut
$Zip = ($script:NativeOut -split "`r?`n" | Where-Object { $_ -like 'zip_path=*' } | Select-Object -First 1) -replace '^zip_path=', ''
$PackSha = ($script:NativeOut -split "`r?`n" | Where-Object { $_ -like 'sha256=*' } | Select-Object -First 1) -replace '^sha256=', ''
if (-not $Zip -or -not $PackSha) { Fail 'pack' 'pack did not report zip_path/sha256' }
Say 'STEP=pack RESULT=OK'
Say "ZIP=$Zip"
Say "PACK_SHA256=$PackSha"

# ------------------------------------------------------------------- verify
Say 'STEP=verify BEGIN'
Run-Native $python @((Join-Path $PSScriptRoot 'verify_release.py'), $Zip, '--expect-sha256', $PackSha)
Log "--- verify ---`r$script:NativeOut"
Emit $script:NativeOut
if ($script:NativeCode -ne 0) { Fail 'verify' "see LOG=$Log" }
Say 'STEP=verify RESULT=OK'

# ------------------------------------------------------------------- upload
if ($Upload) {
    Say 'STEP=upload BEGIN'
    Run-Native $python @((Join-Path $PSScriptRoot 'upload_release.py'), $Zip)
    Log "--- upload ---`r$script:NativeOut"
    Emit $script:NativeOut
    if ($script:NativeCode -ne 0) { Fail 'upload' "see LOG=$Log" }
    Say 'STEP=upload RESULT=OK'

    # Read GitHub's recorded digest back only AFTER the upload. Comparing before
    # is guaranteed to fail whenever the asset actually needs replacing, which
    # teaches everyone to ignore the check.
    Say 'STEP=postcheck BEGIN'
    Run-Native $python @((Join-Path $PSScriptRoot 'verify_release.py'), $Zip, '--expect-sha256', $PackSha, '--github')
    Log "--- postcheck ---`r$script:NativeOut"
    Emit $script:NativeOut
    if ($script:NativeCode -ne 0) { Fail 'postcheck' 'GitHub asset does not match the local build' }
    Say 'STEP=postcheck RESULT=OK'
}

# ------------------------------------------------------------------- launch
if ($Launch) {
    if (-not $DataPath) { Fail 'launch' '-Launch needs -DataPath (a fixture, so a UI check never touches real data)' }
    if (-not (Test-Path $DataPath)) { Fail 'launch' "fixture not found: $DataPath" }
    $copy = Join-Path $OutDir 'rel-stress.exe'
    Copy-Item $Exe $copy -Force
    Start-Process -FilePath $copy -ArgumentList "--data=$DataPath", '--view=tasks'
    Start-Sleep -Seconds 5
    $p = Get-Process -Name 'rel-stress' -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $p) { Fail 'launch' 'process exited immediately - check the fixture parses' }
    Say 'STEP=launch RESULT=OK'
    Say "PID=$($p.Id)"
}

Say 'PIPELINE=PASSED'
Say "LOG=$Log"
Say "ELAPSED_MIN=$([math]::Round(((Get-Date) - $Started).TotalMinutes, 1))"
exit 0
