[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [Parameter(Mandatory = $true)]
    [string]$Exe,
    [string]$OutputDir = "windows-setup-out",
    [switch]$RequireGuiSubsystem,
    [switch]$Sign
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "pe-subsystem.ps1")

if ($Version -notmatch '^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$') {
    throw "Invalid release version: '$Version'"
}

$exePath = (Resolve-Path -LiteralPath $Exe).Path
if (-not (Test-Path -LiteralPath $exePath -PathType Leaf) -or (Get-Item -LiteralPath $exePath).Length -eq 0) {
    throw "Missing or empty Work Time executable: $Exe"
}

$subsystem = Get-PeSubsystem -Path $exePath
if ($RequireGuiSubsystem -and $subsystem -ne 2) {
    $names = @{ 2 = "Windows GUI"; 3 = "Windows console" }
    $label = if ($names.ContainsKey($subsystem)) { $names[$subsystem] } else { "subsystem $subsystem" }
    throw "Production setup requires the console-free Windows GUI executable (PE subsystem 2), found $label ($subsystem): $exePath"
}

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$inputs = @(
    "LICENSE",
    "rune\ui\assets\fonts\OFL.txt",
    "packaging\rune\Rune-LICENSE.txt",
    "packaging\rune\Rune-THIRD_PARTY_NOTICES.md",
    "packaging\rune\notices\windows-x64\THIRD-PARTY-NOTICES.md",
    "packaging\rune\notices\windows-x64\THIRD-PARTY-LICENSES\README.md",
    "packaging\rune\icons\icon.ico"
)
foreach ($relative in $inputs) {
    $inputPath = Join-Path $repoRoot $relative
    if (-not (Test-Path -LiteralPath $inputPath -PathType Leaf) -or (Get-Item -LiteralPath $inputPath).Length -eq 0) {
        throw "Missing or empty installer input: $relative"
    }
}

$candidates = @()
if (${env:ProgramFiles(x86)}) {
    $candidates += (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe")
}
if ($env:ProgramFiles) {
    $candidates += (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe")
}
$command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
if ($command) {
    $candidates += $command.Source
}
$iscc = $candidates | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
if (-not $iscc) {
    throw "Inno Setup 6 ISCC.exe was not found"
}

$output = [System.IO.Path]::GetFullPath((Join-Path (Get-Location) $OutputDir))
New-Item -ItemType Directory -Force -Path $output | Out-Null
$baseName = "WorkTime-$Version-windows-x64-setup"
$match = [regex]::Match($Version, '^(\d+)\.(\d+)\.(\d+)')
$versionInfo = "$($match.Groups[1].Value).$($match.Groups[2].Value).$($match.Groups[3].Value).0"
$iss = Join-Path $PSScriptRoot "work-time-setup.iss"
$isccArgs = @(
    "/DAppVersion=$Version",
    "/DVersionInfoVersion=$versionInfo",
    "/DOutputDir=$($output.Replace('\', '/'))",
    "/DOutputBaseFilename=$baseName",
    "/DSourceExe=$($exePath.Replace('\', '/'))",
    $iss
)
& $iscc @isccArgs
if ($LASTEXITCODE -ne 0) {
    throw "ISCC failed with exit code $LASTEXITCODE"
}

$setupPath = Join-Path $output "$baseName.exe"
if (-not (Test-Path -LiteralPath $setupPath -PathType Leaf) -or (Get-Item -LiteralPath $setupPath).Length -eq 0) {
    throw "Setup executable was not produced: $setupPath"
}
$setupSubsystem = Get-PeSubsystem -Path $setupPath
if ($setupSubsystem -ne 2) {
    throw "Expected a Windows GUI setup executable (PE subsystem 2), found subsystem $setupSubsystem"
}

if ($Sign) {
    $signScript = Join-Path $repoRoot "packaging\rune\sign-windows.ps1"
    if (-not (Test-Path -LiteralPath $signScript -PathType Leaf)) {
        throw "Missing Windows signing script: $signScript"
    }
    & $signScript -Path $setupPath
    if (-not (Test-Path -LiteralPath $setupPath -PathType Leaf) -or (Get-Item -LiteralPath $setupPath).Length -eq 0) {
        throw "Signed Windows setup executable is missing or empty: $setupPath"
    }
}

$info = [ordered]@{
    version              = $Version
    setup_exe            = (Resolve-Path -LiteralPath $setupPath).Path
    setup_exe_sha256     = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupPath).Hash.ToLowerInvariant()
    source_exe           = $exePath
    source_exe_sha256    = (Get-FileHash -Algorithm SHA256 -LiteralPath $exePath).Hash.ToLowerInvariant()
    work_time_subsystem  = $subsystem
    setup_subsystem      = $setupSubsystem
    built_at             = (Get-Date).ToUniversalTime().ToString("o")
}
$infoPath = Join-Path $output "build-info.json"
$info | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $infoPath -Encoding utf8
Write-Output "setup=$($info.setup_exe)"
Write-Output "sha256=$($info.setup_exe_sha256)"
Write-Output "work_time_subsystem=$subsystem"
