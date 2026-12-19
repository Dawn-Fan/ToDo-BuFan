@echo off
rem Start the release pipeline detached and return immediately.
rem
rem Use this instead of running release.ps1 inline: a full release build takes
rem ~13 minutes here, and any caller with a shorter timeout dies mid-run while
rem the child keeps going with a dead stdout pipe.
rem
rem   release.cmd                 test + build + pack + verify
rem   release.cmd -SkipBuild      pack + verify only
rem   release.cmd -Upload         also replace the GitHub Release asset
rem   release.cmd -Launch -DataPath C:\path\stress.json
rem
rem Progress and results: ..\dist\release-pipeline.log  (look for PIPELINE=PASSED)
setlocal
set PS1=%~dp0release.ps1
start "" /b powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%PS1%" %*
echo started. tail ..\dist\release-pipeline.log for progress
endlocal
