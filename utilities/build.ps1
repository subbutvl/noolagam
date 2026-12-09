# Builds the bundled utility exe the app ships as a Tauri sidecar.
# Needs: py -m venv utilities\.venv; utilities\.venv\Scripts\pip install -r utilities\requirements.txt pyinstaller
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$py = Join-Path $PSScriptRoot ".venv\Scripts\python.exe"
if (-not (Test-Path $py)) {
    py -m venv (Join-Path $PSScriptRoot ".venv")
    & $py -m pip install -q -r (Join-Path $PSScriptRoot "requirements.txt") pyinstaller
}
$work = Join-Path $PSScriptRoot "build"
& $py -m PyInstaller --noconfirm --distpath (Join-Path $work "dist") --workpath (Join-Path $work "tmp") `
    (Join-Path $PSScriptRoot "noolagam-utils.spec")
$triple = (rustc -vV | Select-String "^host: (.+)$").Matches[0].Groups[1].Value
$dest = Join-Path $root "src-tauri\binaries"
New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item (Join-Path $work "dist\noolagam-utils.exe") (Join-Path $dest "noolagam-utils-$triple.exe") -Force
Write-Host "Built src-tauri\binaries\noolagam-utils-$triple.exe"
