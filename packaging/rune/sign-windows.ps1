[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string[]]$Path,
    [string]$TrustPath = (Join-Path $PSScriptRoot "windows-trust.json"),
    [string]$SettingsPath = (Join-Path $PSScriptRoot "windows-signing.json")
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

$trust = Read-WindowsTrustContract -Path $TrustPath
if (-not $trust.configured) {
    throw "Windows signing trust contract has no reviewed publisher identity"
}

$settingsResolved = (Resolve-Path -LiteralPath $SettingsPath).Path
$settingsRaw = Get-Content -Raw -LiteralPath $settingsResolved
try {
    $settings = $settingsRaw | ConvertFrom-Json
}
catch {
    throw "Invalid JSON in Windows signing settings: $settingsResolved"
}
if ($null -eq $settings) {
    throw "Windows signing settings are empty: $settingsResolved"
}
$settingsNames = @($settings.PSObject.Properties.Name)
if ($settingsNames.Count -ne 2 -or -not ($settingsNames -contains "schema") -or -not ($settingsNames -contains "timestamp_url")) {
    throw "Windows signing settings require schema and timestamp_url only"
}
if ($settings.schema -is [bool] -or $settings.schema -ne 1) {
    throw "Unsupported Windows signing settings schema"
}
$timestampUrl = [string]$settings.timestamp_url
if ([string]::IsNullOrWhiteSpace($timestampUrl) -or $timestampUrl -notmatch '^https?://') {
    throw "Windows signing requires an RFC 3161 timestamp_url in windows-signing.json"
}

$signtoolCommand = Get-Command signtool.exe -ErrorAction SilentlyContinue
$signtool = if ($signtoolCommand) { $signtoolCommand.Source } else { $null }
if (-not $signtool) {
    $candidates = @()
    foreach ($root in @(${env:ProgramFiles(x86)}, $env:ProgramFiles)) {
        if ([string]::IsNullOrWhiteSpace($root)) {
            continue
        }
        $kits = Join-Path $root "Windows Kits\10\bin"
        if (-not (Test-Path -LiteralPath $kits -PathType Container)) {
            continue
        }
        foreach ($directory in (Get-ChildItem -LiteralPath $kits -Directory | Sort-Object Name -Descending)) {
            $candidate = Join-Path $directory.FullName "x64\signtool.exe"
            if (Test-Path -LiteralPath $candidate -PathType Leaf) {
                $candidates += $candidate
            }
        }
    }
    if ($candidates.Count -gt 0) {
        $signtool = $candidates[0]
    }
}
if (-not $signtool) {
    throw "signtool.exe was not found"
}

$subjects = @($trust.publishers | ForEach-Object { $_.subject })
$matches = @()
foreach ($certificate in (Get-ChildItem -LiteralPath "Cert:\CurrentUser\My")) {
    if (-not $certificate.HasPrivateKey) {
        continue
    }
    if ($certificate.NotBefore -gt (Get-Date) -or $certificate.NotAfter -lt (Get-Date)) {
        continue
    }
    $subject = [string]$certificate.Subject
    if ($subjects -cnotcontains $subject) {
        continue
    }
    $ekus = @(Get-CertificateEkUs -Certificate $certificate)
    if ($ekus -cnotcontains "1.3.6.1.5.5.7.3.3") {
        continue
    }
    $identityMatched = $false
    foreach ($publisher in $trust.publishers) {
        if ($publisher.subject -cne $subject) {
            continue
        }
        if ($null -eq $publisher.identity) {
            $identityMatched = $true
        }
        elseif ($ekus -ccontains [string]$publisher.identity) {
            $identityMatched = $true
        }
    }
    if ($identityMatched) {
        $matches += $certificate
    }
}
$unique = @($matches | Sort-Object Thumbprint -Unique)
if ($unique.Count -eq 0) {
    throw "No installed Windows code signing certificate matches the reviewed publisher identity"
}
if ($unique.Count -gt 1) {
    throw "Multiple installed Windows signing certificates match; keep one active certificate"
}
$signer = $unique[0]

foreach ($target in $Path) {
    $resolved = (Resolve-Path -LiteralPath $target).Path
    if (-not (Test-Path -LiteralPath $resolved -PathType Leaf) -or (Get-Item -LiteralPath $resolved).Length -eq 0) {
        throw "Missing or empty file to sign: $target"
    }
    Write-Output "signing=$resolved"
    $arguments = @("sign", "/sha1", $signer.Thumbprint, "/fd", "sha256", "/td", "sha256", "/tr", $timestampUrl, "`"$resolved`"")
    $process = Start-Process -FilePath $signtool -ArgumentList $arguments -NoNewWindow -PassThru
    if (-not $process.WaitForExit(180000)) {
        try { $process.Kill() } catch { }
        throw "signtool timed out after 180 seconds for $resolved"
    }
    if ($process.ExitCode -ne 0) {
        throw "signtool failed with exit code $($process.ExitCode) for $resolved"
    }
    if (-not (Test-Path -LiteralPath $resolved -PathType Leaf) -or (Get-Item -LiteralPath $resolved).Length -eq 0) {
        throw "Signed file is missing or empty: $resolved"
    }
    Write-Output "signed=$resolved"
}
