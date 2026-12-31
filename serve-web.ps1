$ErrorActionPreference = "Stop"
$ProjectDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$Server = Join-Path $ProjectDir "web\server.mjs"
Write-Host "[KettenRack Web] Start lokale server op http://localhost:8080 (Ctrl+C om te stoppen)" -ForegroundColor Yellow
node $Server
