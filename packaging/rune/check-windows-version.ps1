[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Path,
    [Parameter(Mandatory = $true)]
    [ValidateSet("installed", "portable", "setup")]
    [string]$Artifact,
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

$info = Assert-WindowsVersionInfo -Path $Path -Artifact $Artifact -Version $Version
Write-Output "product_name=$($info.product_name)"
Write-Output "product_version=$($info.product_version)"
Write-Output "original_filename=$($info.original_filename)"
