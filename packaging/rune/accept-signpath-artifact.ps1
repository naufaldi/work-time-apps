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

function Get-FileSha256 {
    param([Parameter(Mandatory = $true)][string]$Path)
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}

function Commit-StagedFile {
    param(
        [Parameter(Mandatory = $true)][string]$StagedPath,
        [Parameter(Mandatory = $true)][string]$TargetPath
    )
    if (-not (Test-Path -LiteralPath $StagedPath -PathType Leaf)) {
        throw "SignPath acceptance staged file is missing: $StagedPath"
    }
    $existed = Test-Path -LiteralPath $TargetPath -PathType Leaf
    if ((Test-Path -LiteralPath $TargetPath) -and -not $existed) {
        throw "SignPath acceptance target is not a file: $TargetPath"
    }
    $backupPath = Join-Path (Split-Path -Parent $TargetPath) ("." + (Split-Path -Leaf $TargetPath) + ".backup-" + [guid]::NewGuid().ToString("N"))
    if ($existed) {
        Copy-Item -LiteralPath $TargetPath -Destination $backupPath -Force
    }
    try {
        if ($existed) {
            [System.IO.File]::Replace($StagedPath, $TargetPath, $null)
        }
        else {
            [System.IO.File]::Move($StagedPath, $TargetPath)
        }
    }
    catch {
        if (Test-Path -LiteralPath $backupPath -PathType Leaf) {
            Remove-Item -LiteralPath $backupPath -Force
        }
        throw
    }
    $script:committedFiles.Add([pscustomobject]@{
            Target  = $TargetPath
            Backup  = $backupPath
            Existed = $existed
        })
}

function Restore-CommittedFile {
    param([Parameter(Mandatory = $true)]$Entry)
    if ($Entry.Existed) {
        if (-not (Test-Path -LiteralPath $Entry.Backup -PathType Leaf)) {
            throw "SignPath acceptance backup is missing: $($Entry.Backup)"
        }
        if (Test-Path -LiteralPath $Entry.Target -PathType Leaf) {
            [System.IO.File]::Replace($Entry.Backup, $Entry.Target, $null)
        }
        elseif (Test-Path -LiteralPath $Entry.Target) {
            throw "SignPath acceptance rollback target is not a file: $($Entry.Target)"
        }
        else {
            [System.IO.File]::Move($Entry.Backup, $Entry.Target)
        }
    }
    else {
        if (Test-Path -LiteralPath $Entry.Target -PathType Leaf) {
            Remove-Item -LiteralPath $Entry.Target -Force
        }
        elseif (Test-Path -LiteralPath $Entry.Target) {
            throw "SignPath acceptance rollback target is not a file: $($Entry.Target)"
        }
    }
}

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

$destinationFull = [System.IO.Path]::GetFullPath($Destination)
if (Test-Path -LiteralPath $destinationFull) {
    if (-not (Test-Path -LiteralPath $destinationFull -PathType Leaf)) {
        throw "SignPath acceptance destination is not a file: $Destination"
    }
}
$receiptFull = [System.IO.Path]::GetFullPath($ReceiptPath)
if ([string]::IsNullOrWhiteSpace($receiptFull) -or $receiptFull -eq [System.IO.Path]::GetPathRoot($receiptFull)) {
    throw "Invalid SignPath receipt path: $ReceiptPath"
}
if (Test-Path -LiteralPath $receiptFull) {
    if (-not (Test-Path -LiteralPath $receiptFull -PathType Leaf)) {
        throw "SignPath receipt path is not a file: $ReceiptPath"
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
$returnedHash = Get-FileSha256 -Path $returnedPath

$destinationParent = Split-Path -Parent $destinationFull
if (-not (Test-Path -LiteralPath $destinationParent -PathType Container)) {
    New-Item -ItemType Directory -Force -Path $destinationParent | Out-Null
}
$receiptParent = Split-Path -Parent $receiptFull
if (Test-Path -LiteralPath $receiptParent -PathType Leaf) {
    throw "SignPath receipt parent is not a directory: $receiptParent"
}
if (-not (Test-Path -LiteralPath $receiptParent -PathType Container)) {
    New-Item -ItemType Directory -Force -Path $receiptParent | Out-Null
}

$tempDestination = Join-Path $destinationParent ("." + (Split-Path -Leaf $destinationFull) + ".accept-" + [guid]::NewGuid().ToString("N"))
$tempReceipt = Join-Path $receiptParent ("." + (Split-Path -Leaf $receiptFull) + ".accept-" + [guid]::NewGuid().ToString("N"))
$tempBuildInfo = $null
$script:committedFiles = [System.Collections.Generic.List[object]]::new()
$rollbackErrors = [System.Collections.Generic.List[string]]::new()
$failure = $null
$success = $false
$rollbackComplete = $true

try {
    Copy-Item -LiteralPath $returnedPath -Destination $tempDestination -Force
    if ((Get-FileSha256 -Path $tempDestination) -cne $returnedHash) {
        throw "SignPath returned artifact hash changed during staging"
    }

    $verifyScript = Join-Path $PSScriptRoot "verify-windows-signature.ps1"
    & $verifyScript -Path $tempDestination -Artifact $Artifact -Version $Version -TrustPath $TrustPath -ReceiptPath $tempReceipt | Out-Null
    if (-not (Test-Path -LiteralPath $tempReceipt -PathType Leaf)) {
        throw "SignPath verification receipt was not written"
    }
    $receipt = Get-Content -Raw -LiteralPath $tempReceipt | ConvertFrom-Json
    if ($null -eq $receipt -or [string]$receipt.sha256 -notmatch '^[0-9a-f]{64}$') {
        throw "SignPath verification receipt is missing a SHA-256"
    }
    $verifiedHash = [string]$receipt.sha256
    if ($verifiedHash -cne $returnedHash) {
        throw "SignPath returned artifact hash does not match its verification receipt"
    }
    if ((Get-FileSha256 -Path $tempDestination) -cne $verifiedHash) {
        throw "Staged SignPath artifact changed after verification"
    }

    if ($null -ne $buildInfoFull) {
        $buildInfoParent = Split-Path -Parent $buildInfoFull
        $tempBuildInfo = Join-Path $buildInfoParent ("." + (Split-Path -Leaf $buildInfoFull) + ".accept-" + [guid]::NewGuid().ToString("N"))
        $info = Get-Content -Raw -LiteralPath $buildInfoFull | ConvertFrom-Json
        $info.setup_exe_sha256 = $verifiedHash
        $info | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $tempBuildInfo -Encoding utf8
        $preparedInfo = Get-Content -Raw -LiteralPath $tempBuildInfo | ConvertFrom-Json
        if ([string]$preparedInfo.setup_exe_sha256 -cne $verifiedHash -or [string]$preparedInfo.version -cne $Version) {
            throw "Prepared setup build-info SHA-256 or version mismatch"
        }
    }

    Commit-StagedFile -StagedPath $tempDestination -TargetPath $destinationFull
    if ($null -ne $tempBuildInfo) {
        Commit-StagedFile -StagedPath $tempBuildInfo -TargetPath $buildInfoFull
    }
    Commit-StagedFile -StagedPath $tempReceipt -TargetPath $receiptFull

    $finalHash = Get-FileSha256 -Path $destinationFull
    if ($finalHash -cne $verifiedHash) {
        throw "Accepted SignPath artifact hash does not match after placement"
    }
    if ($null -ne $buildInfoFull) {
        $readBack = Get-Content -Raw -LiteralPath $buildInfoFull | ConvertFrom-Json
        if ([string]$readBack.setup_exe_sha256 -cne $finalHash -or [string]$readBack.version -cne $Version) {
            throw "Setup build-info SHA-256 or version was not updated to the accepted setup"
        }
    }
    $finalReceipt = Get-Content -Raw -LiteralPath $receiptFull | ConvertFrom-Json
    if ($null -eq $finalReceipt -or [string]$finalReceipt.sha256 -cne $finalHash) {
        throw "Final SignPath verification receipt does not match the accepted artifact"
    }
    if ((Get-FileSha256 -Path $destinationFull) -cne $finalHash) {
        throw "Accepted SignPath artifact changed during final readback"
    }
    Write-Output "accepted=$destinationFull"
    Write-Output "sha256=$finalHash"
    Write-Output "receipt=$receiptFull"
    $success = $true
}
catch {
    $failure = $_
    for ($index = $script:committedFiles.Count - 1; $index -ge 0; $index--) {
        $entry = $script:committedFiles[$index]
        try {
            Restore-CommittedFile -Entry $entry
        }
        catch {
            $rollbackComplete = $false
            $rollbackErrors.Add("$($entry.Target): $($_.Exception.Message)")
        }
    }
}
finally {
    foreach ($temp in @($tempDestination, $tempReceipt, $tempBuildInfo)) {
        if ($temp -and (Test-Path -LiteralPath $temp -PathType Leaf)) {
            Remove-Item -LiteralPath $temp -Force
        }
    }
    if ($success -or $rollbackComplete) {
        foreach ($entry in $script:committedFiles) {
            if (Test-Path -LiteralPath $entry.Backup -PathType Leaf) {
                Remove-Item -LiteralPath $entry.Backup -Force
            }
        }
    }
}

if ($null -ne $failure) {
    if (-not $rollbackComplete) {
        $retained = @(
            $script:committedFiles |
                Where-Object { $_.Backup -and (Test-Path -LiteralPath $_.Backup -PathType Leaf) } |
                ForEach-Object { $_.Backup }
        ) -join ", "
        throw "SignPath acceptance failed and rollback was incomplete: $($rollbackErrors -join '; '). Retained backups: $retained. Original error: $($failure.Exception.Message)"
    }
    throw $failure.Exception
}
