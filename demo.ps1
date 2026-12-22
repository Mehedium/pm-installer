# Builds the app and opens it with dummy data. Nothing real is installed or changed.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
cargo build --features dev
if ($LASTEXITCODE) { exit 1 }

$exe = "$PSScriptRoot\target\demo\PM Installer demo.exe"
Get-Process 'PM Installer demo' -ErrorAction SilentlyContinue | ForEach-Object {
    $null = $_.CloseMainWindow()
    if (-not $_.WaitForExit(3000)) { $_.Kill(); $_.WaitForExit() }
}
# Pretend installers from an earlier demo that are still going.
Get-Process | Where-Object { $_.Path -like "$PSScriptRoot\target\demo\*" } | Stop-Process -Force
$null = New-Item -ItemType Directory -Force (Split-Path $exe)
Copy-Item target\debug\PMInstaller.exe $exe -Force
Start-Process $exe -ArgumentList '--demo'
