$ErrorActionPreference = "Stop"
$ProjectDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$WebDir = Join-Path $ProjectDir "web"
$WebAssets = Join-Path $WebDir "assets"
$WebIrs = Join-Path $WebAssets "irs"
$WebSf2 = Join-Path $WebAssets "soundfonts"

Push-Location $ProjectDir
try {
    Write-Host "[KettenRack Web] Compiling ketten_wasm (wasm32-unknown-unknown)..." -ForegroundColor Yellow
    cargo build -p ketten_wasm --target wasm32-unknown-unknown --release
    if ($LASTEXITCODE -ne 0) {
        throw "WASM build failed with exit code $LASTEXITCODE"
    }

    $WasmSrc = "C:\Users\Rien\.cache\ketten-rack-target\wasm32-unknown-unknown\release\ketten_wasm.wasm"
    if (-not (Test-Path $WasmSrc)) {
        $WasmSrc = Join-Path $ProjectDir "target\wasm32-unknown-unknown\release\ketten_wasm.wasm"
    }
    if (-not (Test-Path $WasmSrc)) {
        throw "Compiled ketten_wasm.wasm not found!"
    }

    New-Item -ItemType Directory -Force -Path $WebDir | Out-Null
    New-Item -ItemType Directory -Force -Path $WebIrs | Out-Null
    New-Item -ItemType Directory -Force -Path $WebSf2 | Out-Null

    Copy-Item -Path $WasmSrc -Destination (Join-Path $WebDir "ketten_wasm.wasm") -Force
    $wasmInfo = Get-Item (Join-Path $WebDir "ketten_wasm.wasm")
    Write-Host "[KettenRack Web] Staged ketten_wasm.wasm ($($wasmInfo.Length) bytes)" -ForegroundColor Green

    # Copy bundled IRs
    $IrList = @()
    $SrcIrDir = Join-Path $ProjectDir "assets\irs"
    if (Test-Path $SrcIrDir) {
        Get-ChildItem $SrcIrDir -Filter "*.wav" | Sort-Object Name | ForEach-Object {
            Copy-Item -Path $_.FullName -Destination (Join-Path $WebIrs $_.Name) -Force
            $IrList += @{
                name = [System.IO.Path]::GetFileNameWithoutExtension($_.Name)
                file = "assets/irs/$($_.Name)"
            }
        }
    }

    # Copy bundled SoundFonts
    $Sf2List = @()
    $SrcSf2Dir = Join-Path $ProjectDir "assets\soundfonts"
    if (Test-Path $SrcSf2Dir) {
        Get-ChildItem $SrcSf2Dir -Filter "*.sf2" | Sort-Object Name | ForEach-Object {
            Copy-Item -Path $_.FullName -Destination (Join-Path $WebSf2 $_.Name) -Force
            $Sf2List += @{
                name = [System.IO.Path]::GetFileNameWithoutExtension($_.Name)
                file = "assets/soundfonts/$($_.Name)"
            }
        }
    }

    $manifest = @{
        irs = $IrList
        soundfonts = $Sf2List
    } | ConvertTo-Json -Depth 4
    Set-Content -Path (Join-Path $WebAssets "manifest.json") -Value $manifest -Encoding UTF8

    Write-Host "[KettenRack Web] Staged $($IrList.Count) IRs + $($Sf2List.Count) SoundFonts + manifest.json" -ForegroundColor Green
} finally {
    Pop-Location
}
