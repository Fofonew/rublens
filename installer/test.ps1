# Installs, updates and uninstalls Rublens silently, and checks each step.
#
# Used by the CI on a throwaway machine. On a developer's machine, build a
# separate copy first (/DAppName="Rublens Test" /DLock="Local\Rublens-dev"), then
# run with TS_PORTABLE=1 and -Name "Rublens Test": the real copy is left alone.
param(
    [string]$Setup = "dist\Rublens-Setup.exe",
    [string]$Name = "Rublens"
)
$ErrorActionPreference = 'Stop'
$app = "$env:LOCALAPPDATA\Programs\$Name"
$exe = "$app\rublens.exe"
$shortcut = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\$Name.lnk"
$entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\${Name}_is1"
$log = Join-Path ([IO.Path]::GetTempPath()) "rublens-setup-test.log"

function Assert-That($condition, $what) {
    if (-not $condition) {
        if (Test-Path $log) { Get-Content $log | Select-Object -Last 40 | Write-Host }
        throw "FAILED: $what"
    }
    Write-Host "ok: $what"
}
function Invoke-Setup($file, $arguments) {
    $p = Start-Process $file -ArgumentList ($arguments + "/LOG=`"$log`"") -PassThru
    if (-not $p.WaitForExit(90000)) { throw "$file does not end" }
    $p.ExitCode
}
function Get-Running { @(Get-Process rublens -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) }
function Wait-Until($condition) {
    for ($i = 0; $i -lt 60 -and -not (& $condition); $i++) { Start-Sleep -Milliseconds 250 }
    & $condition
}

if ((Test-Path $app) -or (Test-Path $entry)) { throw "$Name is already installed here: nothing was touched" }
$silent = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-')

Assert-That ((Invoke-Setup $Setup $silent) -eq 0) "silent installation"
Assert-That (Test-Path $exe) "executable installed"
Assert-That (Test-Path $shortcut) "Start menu shortcut"
Assert-That ((Get-ItemProperty $entry).DisplayName -eq $Name) "listed in the installed apps"
Assert-That ((Get-Running).Count -eq 0) "not started by a silent installation"

# Without Windows text recognition (some server images), the application cannot
# run: only the update of a running copy is skipped.
$check = Start-Process $exe -ArgumentList '--check' -PassThru -WindowStyle Hidden
$usable = $check.WaitForExit(60000) -and $check.ExitCode -eq 0
if ($usable) {
    $first = Start-Process $exe -PassThru
    Start-Sleep -Seconds 3
    Assert-That (-not $first.HasExited) "application running"
    Assert-That ((Invoke-Setup $Setup ($silent + '/UPDATE=1')) -eq 0) "update while it runs"
    Assert-That $first.HasExited "old process closed"
    Assert-That (Wait-Until { (Get-Running).Count -eq 1 }) "started again after the update"
} else {
    Write-Host "::warning::the application cannot run here: update of a running copy not tested"
}

Assert-That ((Invoke-Setup "$app\unins000.exe" $silent) -eq 0) "silent uninstallation"
# The uninstaller finishes from a temporary copy of itself.
Assert-That (Wait-Until { -not (Test-Path $exe) -and -not (Test-Path $entry) }) "executable and entry removed"
Assert-That (-not (Test-Path $shortcut)) "shortcut removed"
Assert-That ((Get-Running).Count -eq 0) "application closed"
# Data of a development copy (TS_PORTABLE=1). The folder did not exist before.
if (Test-Path $app) { Remove-Item $app -Recurse }
Remove-Item $log -ErrorAction SilentlyContinue
