[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Source,
    [Parameter(Mandatory = $true)]
    [string]$StagingDir,
    [Parameter(Mandatory = $true)]
    [ValidateSet("installed", "setup")]
    [string]$Artifact,
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$FileName = "",
    [string]$TrustPath = (Join-Path $PSScriptRoot "windows-trust.json")
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

$trust = Read-WindowsTrustContract -Path $TrustPath
if (-not $trust.configured) {
    throw "Windows signing trust contract has no reviewed publisher identity"
}
$sourcePath = (Resolve-Path -LiteralPath $Source -ErrorAction Stop).Path
$sourceItem = Get-Item -LiteralPath $sourcePath
if (-not (Test-Path -LiteralPath $sourcePath -PathType Leaf) -or $sourceItem.Length -eq 0) {
    throw "Missing or empty SignPath input: $Source"
}
if (($sourceItem.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
    throw "SignPath input must not be a reparse point: $Source"
}
[void](Assert-WindowsVersionInfo -Path $sourcePath -Artifact $Artifact -Version $Version)
$signature = Get-AuthenticodeSignature -LiteralPath $sourcePath
if ($signature.Status -ne "NotSigned") {
    throw "SignPath input must be unsigned; current Authenticode status is $($signature.Status)"
}
$expectedName = if ($Artifact -ceq "setup") {
    "WorkTime-$Version-windows-x64-setup.exe"
}
else {
    "work-time.exe"
}
if ([string]::IsNullOrWhiteSpace($FileName)) {
    $FileName = Split-Path -Leaf $sourcePath
}
if ($FileName -cne [System.IO.Path]::GetFileName($FileName) -or $FileName -cne $expectedName) {
    throw "SignPath input file name mismatch: '$FileName' expected '$expectedName'"
}
$stageFull = [System.IO.Path]::GetFullPath($StagingDir)
if ([string]::IsNullOrWhiteSpace($stageFull) -or $stageFull -eq [System.IO.Path]::GetPathRoot($stageFull) -or $stageFull -eq (Get-Location).Path) {
    throw "Refusing unsafe SignPath staging directory: $StagingDir"
}
if (Test-Path -LiteralPath $stageFull) {
    throw "Refusing existing SignPath staging directory: $StagingDir"
}
New-Item -ItemType Directory -Path $stageFull | Out-Null
$stagedPath = Join-Path $stageFull $FileName
Copy-Item -LiteralPath $sourcePath -Destination $stagedPath -Force
$sourceHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $sourcePath).Hash.ToLowerInvariant()
$stagedHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $stagedPath).Hash.ToLowerInvariant()
if ($stagedHash -ne $sourceHash) {
    throw "Staged SignPath input hash does not match its source"
}
Write-Output "staged=$stagedPath"
Write-Output "sha256=$stagedHash"
