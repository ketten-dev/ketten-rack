param(
    [switch]$Debug
)

$ErrorActionPreference = "Stop"
$ProjectDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$Vst3Root = Split-Path -Parent $ProjectDir
$TargetBundled = "C:\Users\Rien\.cache\ketten-rack-target\bundled\KettenRack.vst3"
$DestVst3 = Join-Path $Vst3Root "KettenRack.vst3"

Push-Location $ProjectDir
try {
    Write-Host "[KettenRack] Building VST3 bundle..." -ForegroundColor Yellow
    if ($Debug) {
        cargo xtask bundle ketten_rack
    } else {
        cargo xtask bundle ketten_rack --release
    }
    if ($LASTEXITCODE -ne 0) {
        throw "cargo xtask bundle failed with exit code $LASTEXITCODE"
    }

    if (-not (Test-Path $TargetBundled)) {
        throw "Bundled VST3 not found at $TargetBundled"
    }

    if (Test-Path $DestVst3) {
        try {
            Remove-Item -Path $DestVst3 -Recurse -Force -ErrorAction Stop
        } catch {
            Write-Host "[KettenRack] FOUT: Kan $DestVst3 niet overschrijven (mogelijk in gebruik door REAPER)." -ForegroundColor Red
            Write-Host "Sluit REAPER (of verwijder KettenRack van alle tracks) en voer build.ps1 opnieuw uit." -ForegroundColor Red
            exit 1
        }
    }

    Copy-Item -Path $TargetBundled -Destination $DestVst3 -Recurse -Force
    Write-Host "[KettenRack] Deployed to $DestVst3" -ForegroundColor Green
} finally {
    Pop-Location
}
