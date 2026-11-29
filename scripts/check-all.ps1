# ==============================================================================
# check-all.ps1 — Orion GPUI workspace QA gate
# ==============================================================================
# Runs, with a single shared target directory (preserving $env:CARGO_TARGET_DIR
# when set, otherwise `<workspace>\target`):
#   cargo test   --workspace                         (or -p <crate>)
#   cargo clippy --workspace --all-targets -- -D warnings  (tests included)
#   cargo fmt    --all --check                       (or -p <crate>)
#
# Usage:
#   .\scripts\check-all.ps1
#   .\scripts\check-all.ps1 -TargetCrate orion-hud-tools
#   .\scripts\check-all.ps1 -Quick      (cargo check --all-targets only)
#   .\scripts\check-all.ps1 -FailFast   (stop at the first failing step)
#
# The caller's CARGO_TARGET_DIR is preserved when non-empty and restored on
# exit. The output of a failing step is printed so the cause is visible.
# ==============================================================================

[CmdletBinding()]
param(
    [string]$TargetCrate = "",
    [switch]$Quick,
    [switch]$FailFast
)

$ErrorActionPreference = "Continue"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$workspaceRoot = Split-Path -Parent $scriptDir
$savedTargetDir = $env:CARGO_TARGET_DIR
$targetDir = if ([string]::IsNullOrWhiteSpace($savedTargetDir)) {
    Join-Path $workspaceRoot "target"
} else {
    $savedTargetDir
}

if ($TargetCrate) {
    $manifest = Join-Path (Join-Path (Join-Path $workspaceRoot "crates") $TargetCrate) "Cargo.toml"
    if (-not (Test-Path $manifest)) {
        Write-Error "Crate '$TargetCrate' not found under $workspaceRoot\crates"
        exit 1
    }
    $scope = @("-p", $TargetCrate)
    $fmtScope = @("-p", $TargetCrate)
    $scopeLabel = $TargetCrate
} else {
    $scope = @("--workspace")
    $fmtScope = @("--all")
    $scopeLabel = "workspace"
}

$steps = [System.Collections.Generic.List[PSCustomObject]]::new()
if ($Quick) {
    $steps.Add([PSCustomObject]@{ Name = "cargo check"; Args = @("check") + $scope + @("--all-targets") })
} else {
    $steps.Add([PSCustomObject]@{ Name = "cargo test"; Args = @("test") + $scope })
    $steps.Add([PSCustomObject]@{ Name = "cargo clippy"; Args = @("clippy") + $scope + @("--all-targets", "--", "-D", "warnings") })
    $steps.Add([PSCustomObject]@{ Name = "cargo fmt"; Args = @("fmt") + $fmtScope + @("--check") })
}

$results = [System.Collections.Generic.List[PSCustomObject]]::new()
$failed = 0

Write-Host "========================================================================" -ForegroundColor Cyan
Write-Host "  ORION GPUI QA GATE ($scopeLabel)" -ForegroundColor Cyan
Write-Host "  Workspace Root: $workspaceRoot" -ForegroundColor DarkGray
Write-Host "  Target Dir:     $targetDir" -ForegroundColor DarkGray
Write-Host "========================================================================" -ForegroundColor Cyan

Push-Location $workspaceRoot
try {
    $env:CARGO_TARGET_DIR = $targetDir
    foreach ($step in $steps) {
        Write-Host "`n>>> cargo $($step.Args -join ' ')" -ForegroundColor Yellow
        $output = & cargo @($step.Args) 2>&1
        $ok = ($LASTEXITCODE -eq 0)
        if ($ok) {
            Write-Host "  [PASS]" -ForegroundColor Green
        } else {
            Write-Host "  [FAIL]" -ForegroundColor Red
            Write-Host ($output | Out-String)
            $failed++
        }
        $results.Add([PSCustomObject]@{ Step = $step.Name; Status = $(if ($ok) { "PASS" } else { "FAIL" }) })
        if ($FailFast -and -not $ok) {
            Write-Host "`nFail-fast triggered on $($step.Name)" -ForegroundColor Red
            break
        }
    }
} finally {
    Pop-Location
    if ($null -eq $savedTargetDir) {
        Remove-Item Env:\CARGO_TARGET_DIR -ErrorAction SilentlyContinue
    } else {
        $env:CARGO_TARGET_DIR = $savedTargetDir
    }
}

Write-Host "`n========================================================================" -ForegroundColor Cyan
Write-Host "  QA GATE SUMMARY ($scopeLabel)" -ForegroundColor Cyan
Write-Host "========================================================================" -ForegroundColor Cyan
$results | Format-Table -AutoSize -Property Step, Status
Write-Host "Failed steps: $failed" -ForegroundColor $(if ($failed -gt 0) { "Red" } else { "Green" })

if ($failed -gt 0) { exit 1 } else { exit 0 }
