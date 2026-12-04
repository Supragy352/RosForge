<#
.SYNOPSIS
  Build or launch RosForge natively on Windows with ROS 2 Jazzy executed inside WSL.

.DESCRIPTION
  Runs the Tauri 2 + React desktop app natively on Windows (WebView2, native Windows
  dialogs, zero WSLg overhead) while routing `ros2` / `colcon` commands into the
  configured WSL2 Ubuntu 24.04 + ROS 2 Jazzy distro via `WslBashRosEnv`.

.EXAMPLE
  .\scripts\run-windows.ps1 -Build     # Build frontend + native Windows rosforge.exe
  .\scripts\run-windows.ps1            # Build if needed and launch native Windows app
  .\scripts\run-windows.ps1 -Dev       # Run live Vite HMR + native Windows Tauri dev
#>
param(
    [string]$Distro = "RosForge-Ubuntu-24.04",
    [switch]$Build,
    [switch]$Release,
    [switch]$Dev
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$env:ROSFORGE_WSL_DISTRO = $Distro

Push-Location $RepoRoot
try {
    if ($Dev) {
        Write-Host "[RosForge Windows] Starting native Windows Tauri dev (WSL backend: $Distro)..."
        pnpm tauri dev
        return
    }

    Write-Host "[RosForge Windows] Building frontend (dist/)..."
    pnpm build

    $cargoArgs = @("build", "--manifest-path", "src-tauri/Cargo.toml", "--features", "tauri/custom-protocol")
    $profileDir = "debug"
    if ($Release) {
        $cargoArgs += "--release"
        $profileDir = "release"
    }

    Write-Host "[RosForge Windows] Building native Windows binary (cargo $($cargoArgs -join ' '))..."
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }

    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "src-tauri\target" }
    $exePath = Join-Path $targetDir "$profileDir\rosforge.exe"
    Write-Host "[RosForge Windows] Built: $exePath"

    if (-not $Build) {
        Write-Host "[RosForge Windows] Launching native Windows app (WSL backend: $Distro)..."
        & $exePath
    }
} finally {
    Pop-Location
}
