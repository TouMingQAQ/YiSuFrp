#requires -Version 5.1
param([switch]$ClientOnly)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
$ProgressPreference = 'SilentlyContinue'
$work = Join-Path $PSScriptRoot '.build'
$client = Join-Path $PSScriptRoot 'dist\YiSuFrp'
$server = Join-Path $PSScriptRoot 'dist\YiSuFrpServer'
New-Item -Type Directory -Force -Path $work, $client | Out-Null

$zip = Join-Path $work 'frp_0.72.1_windows_amd64.zip'
$sha = 'a84999c49c57a6a984b294b569b4432529a526d3772e213da21eb8a2802f4e25'
if (!(Test-Path -LiteralPath $zip)) {
    Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/fatedier/frp/releases/download/v0.72.1/frp_0.72.1_windows_amd64.zip' -OutFile $zip
}
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $sha) { throw 'FRP checksum mismatch' }
Expand-Archive -LiteralPath $zip -DestinationPath $work -Force
$bin = Join-Path $work 'frp_0.72.1_windows_amd64'
Copy-Item -LiteralPath "$bin\frpc.exe" -Destination $client
Copy-Item -LiteralPath "$bin\LICENSE" -Destination "$client\frp-LICENSE"
Push-Location YiSuFrp
try {
    cargo build --release --locked --target-dir target
    if ($LASTEXITCODE) { throw 'Client build failed' }
    Copy-Item -LiteralPath 'target\release\yisufrp.exe' -Destination "$client\YiSuFrp.exe"
    Copy-Item -LiteralPath 'target\release\yisufrp-tui.exe' -Destination "$client\YiSuFrp-TUI.exe"
} finally { Pop-Location }

# Explicit files only: never include runtime state, admin passwords or device profiles.
Compress-Archive -LiteralPath "$client\YiSuFrp.exe","$client\YiSuFrp-TUI.exe","$client\frpc.exe","$client\frp-LICENSE" -DestinationPath 'dist\YiSuFrp-win-x64.zip' -Force
Compress-Archive -LiteralPath "$client\YiSuFrp-TUI.exe","$client\frpc.exe","$client\frp-LICENSE" -DestinationPath 'dist\YiSuFrp-TUI-win-x64.zip' -Force
& "$PSScriptRoot\installer\build.ps1"
if ($ClientOnly) { return }

New-Item -Type Directory -Force -Path $server | Out-Null
Copy-Item -LiteralPath "$bin\frpc.exe","$bin\frps.exe" -Destination $server
Copy-Item -LiteralPath "$bin\LICENSE" -Destination "$server\frp-LICENSE"
# Generate a Go-compatible Windows resource object from the client icon.
go run github.com/akavel/rsrc@v0.10.2 -arch amd64 -ico YiSuFrp/assets/yisu.ico -o YiSuFrpServer/icon_windows_amd64.syso
if ($LASTEXITCODE) { throw 'Server icon compilation failed' }
Push-Location YiSuFrpServer
try {
    go build -trimpath -buildvcs=false -o "$server\YiSuFrpServer.exe" .
    if ($LASTEXITCODE) { throw 'Server build failed' }
} finally { Pop-Location }
Compress-Archive -LiteralPath "$server\YiSuFrpServer.exe","$server\frpc.exe","$server\frps.exe","$server\frp-LICENSE" -DestinationPath 'dist\YiSuFrpServer-win-x64.zip' -Force
