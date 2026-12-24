[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$ReturnedDirectory,
    [Parameter(Mandatory = $true)]
    [string]$Destination,
    [Parameter(Mandatory = $true)]
    [ValidateSet("installed", "portable", "setup")]
    [string]$Artifact,
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [Parameter(Mandatory = $true)]
    [string]$ReceiptPath,
    [string]$FileName = "",
    [string]$TrustPath = (Join-Path $PSScriptRoot "windows-trust.json"),
    [string]$BuildInfoPath = ""
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

$trust = Read-WindowsTrustContract -Path $TrustPath
if (-not $trust.configured) {
    throw "Windows signing trust contract has no reviewed publisher identity"
}
if ($Version -notmatch '^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$') {
    throw "SignPath acceptance requires a valid release version"
}
$expectedName = if ($Artifact -ceq "setup") {
    "WorkTime-$Version-windows-x64-setup.exe"
}
else {
    "work-time.exe"
}
if ([string]::IsNullOrWhiteSpace($FileName)) {
    $FileName = $expectedName
}
if ($FileName -cne [System.IO.Path]::GetFileName($FileName) -or $FileName -cne $expectedName) {
    throw "SignPath returned file name mismatch: '$FileName' expected '$expectedName'"
}

$buildInfoFull = $null
if (-not [string]::IsNullOrWhiteSpace($BuildInfoPath)) {
    if ($Artifact -ne "setup") {
        throw "BuildInfoPath is only valid for setup artifacts"
    }
    $buildInfoFull = (Resolve-Path -LiteralPath $BuildInfoPath -ErrorAction Stop).Path
    try {
        $preInfo = Get-Content -Raw -LiteralPath $buildInfoFull | ConvertFrom-Json
    }
    catch {
        throw "Invalid setup build-info JSON: $buildInfoFull"
    }
    if ($null -eq $preInfo -or [string]$preInfo.version -cne $Version) {
        throw "Setup build-info version does not match the accepted release version"
    }
    if ([string]::IsNullOrWhiteSpace([string]$preInfo.source_exe_sha256)) {
        throw "Setup build-info is missing the wrapped executable SHA-256"
    }
}

$returnedRoot = (Resolve-Path -LiteralPath $ReturnedDirectory -ErrorAction Stop).Path
if (-not (Test-Path -LiteralPath $returnedRoot -PathType Container)) {
    throw "SignPath returned directory is missing: $ReturnedDirectory"
}
$returnedPath = Join-Path $returnedRoot $FileName
if (-not (Test-Path -LiteralPath $returnedPath -PathType Leaf)) {
    throw "SignPath returned artifact is missing: $FileName"
}
$returnedItem = Get-Item -LiteralPath $returnedPath
if ($returnedItem.Length -eq 0) {
    throw "SignPath returned artifact is empty: $FileName"
}
if (($returnedItem.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
    throw "SignPath returned artifact must not be a reparse point: $FileName"
}

$verifyScript = Join-Path $PSScriptRoot "verify-windows-signature.ps1"
& $verifyScript -Path $returnedPath -Artifact $Artifact -Version $Version -TrustPath $TrustPath -ReceiptPath $ReceiptPath | Out-Null
$receipt = Get-Content -Raw -LiteralPath $ReceiptPath | ConvertFrom-Json
if ($null -eq $receipt -or [string]$receipt.sha256 -notmatch '^[0-9a-f]{64}$') {
    throw "SignPath verification receipt is missing a SHA-256"
}
$returnedHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $returnedPath).Hash.ToLowerInvariant()
if ([string]$receipt.sha256 -cne $returnedHash) {
    throw "SignPath returned artifact hash does not match its verification receipt"
}

$destinationFull = [System.IO.Path]::GetFullPath($Destination)
$destinationParent = Split-Path -Parent $destinationFull
if (-not (Test-Path -LiteralPath $destinationParent -PathType Container)) {
    New-Item -ItemType Directory -Force -Path $destinationParent | Out-Null
}
$destinationExisted = Test-Path -LiteralPath $destinationFull -PathType Leaf
$tempDestination = Join-Path $destinationParent ("." + (Split-Path -Leaf $destinationFull) + ".accept-" + [guid]::NewGuid().ToString("N"))
$backupDestination = Join-Path $destinationParent ("." + (Split-Path -Leaf $destinationFull) + ".backup-" + [guid]::NewGuid().ToString("N"))
$backupCreated = $false
try {
    if ($destinationExisted) {
        Copy-Item -LiteralPath $destinationFull -Destination $backupDestination -Force
        $backupCreated = $true
    }
    Copy-Item -LiteralPath $returnedPath -Destination $tempDestination -Force
    $copiedHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $tempDestination).Hash.ToLowerInvariant()
    if ($copiedHash -cne [string]$receipt.sha256) {
        throw "Accepted SignPath artifact hash changed during copy"
    }
    Move-Item -LiteralPath $tempDestination -Destination $destinationFull -Force
    $finalHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $destinationFull).Hash.ToLowerInvariant()
    if ($finalHash -cne [string]$receipt.sha256) {
        throw "Accepted SignPath artifact hash does not match after placement"
    }
    if ($null -ne $buildInfoFull) {
        $info = Get-Content -Raw -LiteralPath $buildInfoFull | ConvertFrom-Json
        $info.setup_exe_sha256 = $finalHash
        $info | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $buildInfoFull -Encoding utf8
        $readBack = Get-Content -Raw -LiteralPath $buildInfoFull | ConvertFrom-Json
        if ([string]$readBack.setup_exe_sha256 -cne $finalHash) {
            throw "Setup build-info SHA-256 was not updated to the accepted setup"
        }
    }
    Write-Output "accepted=$destinationFull"
    Write-Output "sha256=$finalHash"
    Write-Output "receipt=$ReceiptPath"
}
catch {
    if ($backupCreated -and (Test-Path -LiteralPath $backupDestination)) {
        Move-Item -LiteralPath $backupDestination -Destination $destinationFull -Force
    }
    elseif (-not $destinationExisted -and (Test-Path -LiteralPath $destinationFull)) {
        Remove-Item -LiteralPath $destinationFull -Force
    }
    throw
}
finally {
    if (Test-Path -LiteralPath $tempDestination) {
        Remove-Item -LiteralPath $tempDestination -Force
    }
    if (Test-Path -LiteralPath $backupDestination) {
        Remove-Item -LiteralPath $backupDestination -Force
    }
}
