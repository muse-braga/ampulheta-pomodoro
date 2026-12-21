# Release local no Windows: testes, build, portátil e instalador em dist\.
# Uso: .\scripts\release.ps1
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

cargo test --all-targets
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo build --release --bin ampulheta-pomodoro
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\ampulheta-pomodoro.exe dist\ampulheta-pomodoro.exe -Force

$iscc = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (Test-Path $iscc) {
    & $iscc installer\ampulheta-pomodoro.iss
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Write-Warning "Inno Setup não encontrado; instalador não gerado. Instale com: choco install innosetup"
}

Get-ChildItem dist | Format-Table Name, Length
