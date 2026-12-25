#requires -Version 5.1
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
try {
    $work = Join-Path $root '.build\setup'
    $wix = Join-Path $work 'wix'
    $zip = Join-Path $work 'wix314-binaries.zip'
    $framework = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    if (!(Test-Path -LiteralPath $zip)) {
        Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' -OutFile $zip
    }
    if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne '6AC824E1642D6F7277D0ED7EA09411A508F6116BA6FAE0AA5F2C7DAA2FF43D31') {
        throw 'WiX checksum mismatch'
    }
    Expand-Archive -LiteralPath $zip -DestinationPath $wix -Force
    $version = (Get-Content -LiteralPath 'YiSuFrp\Cargo.toml' -Raw | Select-String -Pattern '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value
    if (!$version) { throw 'Missing client version' }
    $bytes = (Get-Item -LiteralPath 'dist\YiSuFrp\YiSuFrp.exe','dist\YiSuFrp\YiSuFrp-TUI.exe','dist\YiSuFrp\frpc.exe','dist\YiSuFrp\frp-LICENSE' | Measure-Object -Property Length -Sum).Sum
    $size = [Math]::Ceiling($bytes / 1MB)
    $productId = [Guid]::NewGuid().ToString("B").ToUpperInvariant()
    $metadata = @"
using System.Reflection;
[assembly: AssemblyTitle("YiSuFrp Setup")]
[assembly: AssemblyProduct("YiSuFrp")]
[assembly: AssemblyVersion("$version.0")]
internal static class Payload {
    public const string Size = "$size MB";
    public const string ProductId = "$productId";
}
"@
    Set-Content -LiteralPath "$work\Version.cs" -Value $metadata -Encoding UTF8
    & "$wix\candle.exe" -nologo -arch x64 "-dVersion=$version" "-dProductId=$productId" -out "$work\Client.wixobj" 'installer\Client.wxs'
    if ($LASTEXITCODE) { throw 'WiX compilation failed' }
    # Per-user only (ICE91), same-version replacement for reinstall (ICE61).
    & "$wix\light.exe" -nologo -sice:ICE91 -sice:ICE61 -out "$work\Client.msi" "$work\Client.wixobj"
    if ($LASTEXITCODE) { throw 'WiX linking failed' }

    & "$framework\csc.exe" /nologo /target:winexe /platform:x64 /optimize+ /codepage:65001 /win32icon:YiSuFrp\assets\yisu.ico @(
        '/out:dist\YiSuFrp-Setup-win-x64.exe'
        "/resource:$work\Client.msi,Client.msi"
        '/resource:installer\Wizard.xaml,Wizard.xaml'
        '/resource:YiSuFrp\assets\icon.png,icon.png'
        "/reference:$framework\WPF\PresentationFramework.dll"
        "/reference:$framework\WPF\PresentationCore.dll"
        "/reference:$framework\WPF\WindowsBase.dll"
        '/reference:System.Xaml.dll'
        '/reference:System.Windows.Forms.dll'
        "$work\Version.cs"
        'installer\Wizard.cs'
    )
    if ($LASTEXITCODE) { throw 'Setup compilation failed' }
} finally {
    Pop-Location
}
