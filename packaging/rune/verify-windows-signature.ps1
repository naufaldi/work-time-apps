[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Path,
    [Parameter(Mandatory = $true)]
    [ValidateSet("setup", "portable", "installed")]
    [string]$Artifact,
    [string]$TrustPath = (Join-Path $PSScriptRoot "windows-trust.json"),
    [string]$Version = "",
    [string]$ReceiptPath = ""
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

$trust = Read-WindowsTrustContract -Path $TrustPath
if (-not $trust.configured) {
    throw "Windows signing trust contract has no reviewed publisher identity"
}
$resolved = (Resolve-Path -LiteralPath $Path).Path
if (-not (Test-Path -LiteralPath $resolved -PathType Leaf) -or (Get-Item -LiteralPath $resolved).Length -eq 0) {
    throw "Missing or empty Windows artifact: $Path"
}
if ($Artifact -eq "setup") {
    if ($Version -notmatch '^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$') {
        throw "Setup signature verification requires a valid release version"
    }
}

$signature = Get-AuthenticodeSignature -LiteralPath $resolved
if ($signature.Status -ne "Valid") {
    throw "Windows Authenticode verification failed for $resolved`: status=$($signature.Status) $($signature.StatusMessage)"
}
if ($null -eq $signature.SignerCertificate) {
    throw "Windows Authenticode verification found no signer certificate: $resolved"
}
$certificate = $signature.SignerCertificate
$subject = [string]$certificate.Subject
$matching = @($trust.publishers | Where-Object { $_.subject -ceq $subject })
if ($matching.Count -eq 0) {
    throw "Windows signature has an unexpected publisher subject: $subject"
}
$ekus = @(Get-CertificateEkUs -Certificate $certificate)
if ($ekus -cnotcontains "1.3.6.1.5.5.7.3.3") {
    throw "Windows signing certificate is missing the code signing EKU 1.3.6.1.5.5.7.3.3"
}
$identityMatched = $false
foreach ($publisher in $matching) {
    if ($null -eq $publisher.identity) {
        $identityMatched = $true
    }
    elseif ($ekus -ccontains [string]$publisher.identity) {
        $identityMatched = $true
    }
}
if (-not $identityMatched) {
    throw "Windows signing certificate is missing the publisher profile EKU"
}
if ($null -eq $signature.TimeStamperCertificate) {
    throw "Windows signature is missing an RFC3161 timestamp"
}
$certificateBlob = Get-PeCertificateBlob -Path $resolved
$rfc3161 = $false
try {
    $rfc3161 = Test-Rfc3161Timestamp -Blob $certificateBlob
}
catch {
    $rfc3161 = $false
}
if (-not $rfc3161) {
    throw "Windows signature is missing an RFC3161 timestamp token"
}

$versionInfo = $null
if ($Artifact -eq "setup") {
    $fileInfo = (Get-Item -LiteralPath $resolved).VersionInfo
    $versionInfo = [ordered]@{
        product_name      = [string]$fileInfo.ProductName
        product_version   = [string]$fileInfo.ProductVersion
        original_filename = [string]$fileInfo.OriginalFilename
    }
    if ($versionInfo.product_name -cne "Work Time") {
        throw "Setup VersionInfo ProductName mismatch: '$($versionInfo.product_name)'"
    }
    if ($versionInfo.product_version -cne $Version) {
        throw "Setup VersionInfo ProductVersion mismatch: '$($versionInfo.product_version)' expected '$Version'"
    }
    $expectedOriginal = "WorkTime-$Version-windows-x64-setup.exe"
    if ($versionInfo.original_filename -cne $expectedOriginal) {
        throw "Setup VersionInfo OriginalFilename mismatch: '$($versionInfo.original_filename)' expected '$expectedOriginal'"
    }
}

$receipt = [ordered]@{
    schema            = 1
    artifact          = $Artifact
    sha256            = (Get-FileHash -Algorithm SHA256 -LiteralPath $resolved).Hash.ToLowerInvariant()
    status            = [string]$signature.Status
    signed            = $true
    publisher_subject = $subject
    ekus              = @($ekus)
    timestamp         = [ordered]@{
        present    = $true
        rfc3161    = $true
        subject    = [string]$signature.TimeStamperCertificate.Subject
        not_before = $signature.TimeStamperCertificate.NotBefore.ToUniversalTime().ToString("o")
        not_after  = $signature.TimeStamperCertificate.NotAfter.ToUniversalTime().ToString("o")
    }
    version_info      = $versionInfo
    verified_at       = (Get-Date).ToUniversalTime().ToString("o")
}
$json = $receipt | ConvertTo-Json -Depth 6
if ([string]::IsNullOrWhiteSpace($ReceiptPath)) {
    Write-Output $json
}
else {
    $receiptFull = [System.IO.Path]::GetFullPath($ReceiptPath)
    $parent = Split-Path -Parent $receiptFull
    if ($parent -and -not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }
    Set-Content -LiteralPath $receiptFull -Value $json -Encoding utf8
    Write-Output "receipt=$receiptFull"
}
