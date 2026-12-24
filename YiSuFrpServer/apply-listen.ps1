#requires -Version 5.1
# Run on the Docker host. Only an authenticated request can set a pending value.
[CmdletBinding()]
param([switch]$Watch)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot
if ($env:FRP_LISTEN) { throw 'Unset the shell FRP_LISTEN override before applying server settings.' }
$file = Join-Path $PSScriptRoot '.env'
$utf8 = New-Object System.Text.UTF8Encoding($false)

function Get-YiSuRequestedBind {
    $value = docker compose exec -T yisufrp /app/yisufrp-server --pending-bind
    if ($LASTEXITCODE) { throw 'Cannot read the pending listener setting.' }
    if (!$value) { return }
    if ($value -isnot [string] -or $value -notin @('127.0.0.1','0.0.0.0')) { throw 'Invalid address.' }
    return $value
}

function Set-YiSuPublishedBind {
    $requested = Get-YiSuRequestedBind
    if (!$requested) { return }
    $original = [IO.File]::ReadAllText($file)
    $key = '(?m)^[ \t]*FRP_LISTEN[ \t]*=[^\r\n]*'
    if ([regex]::Matches($original,$key).Count -gt 1) { throw 'Duplicate FRP_LISTEN keys.' }
    $line = "FRP_LISTEN=$requested"
    if ($original -match $key) { $next = [regex]::Replace($original,$key,$line) }
    else { $next = $original.TrimEnd() + [Environment]::NewLine + $line + [Environment]::NewLine }
    if ((Get-YiSuRequestedBind) -ne $requested) { return }
    if ([IO.File]::ReadAllText($file) -cne $original) { throw 'Configuration changed, please retry.' }
    try {
        [IO.File]::WriteAllText($file,$next,$utf8)
        docker compose config --quiet
        if ($LASTEXITCODE) { throw 'Invalid Compose configuration.' }
        docker compose up -d --no-deps --no-build yisufrp
        if ($LASTEXITCODE) { throw 'Container recreation failed.' }
        $id = docker compose ps -q yisufrp
        if (!$id) { throw 'Service did not start.' }
        $bindings = docker inspect --format '{{json .NetworkSettings.Ports}}' $id | ConvertFrom-Json
        $admin = @($bindings.'7400/tcp')
        $business = @($bindings.PSObject.Properties | Where-Object { $_.Name -ne '7400/tcp' -and $_.Value } | ForEach-Object { $_.Value })
        if ($admin.Count -ne 1 -or $admin[0].HostIp -ne '127.0.0.1' -or $business.Count -ne 1 -or $business[0].HostIp -ne $requested) {
            throw 'Unexpected published ports.'
        }
        Write-Output "YiSuFrp TCP binding applied: $requested"
    } catch {
        if ([IO.File]::ReadAllText($file) -ceq $next) {
            [IO.File]::WriteAllText($file,$original,$utf8)
            docker compose up -d --no-deps --no-build yisufrp
        }
        throw
    }
}

do {
    Set-YiSuPublishedBind
    if ($Watch) { Start-Sleep -Seconds 8 }
} while ($Watch)
