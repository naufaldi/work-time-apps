[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Exe,
    [string]$WorkDir = ""
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

$exePath = (Resolve-Path -LiteralPath $Exe).Path
if ([string]::IsNullOrWhiteSpace($WorkDir)) {
    $WorkDir = Join-Path $env:RUNNER_TEMP ("work-time-signing-selftest-" + [guid]::NewGuid().ToString("N"))
}
$workDir = [System.IO.Path]::GetFullPath($WorkDir)
New-Item -ItemType Directory -Force -Path $workDir | Out-Null

$signScript = Join-Path $PSScriptRoot "sign-windows.ps1"
$verifyScript = Join-Path $PSScriptRoot "verify-windows-signature.ps1"
$subject = "CN=Work Time Isolated Test Signer " + [guid]::NewGuid().ToString("N")
$certificate = New-SelfSignedCertificate `
    -Type CodeSigningCert `
    -Subject $subject `
    -CertStoreLocation "Cert:\CurrentUser\My" `
    -KeyAlgorithm RSA `
    -KeyLength 3072 `
    -HashAlgorithm SHA256 `
    -NotBefore (Get-Date).AddMinutes(-5) `
    -NotAfter (Get-Date).AddDays(1)
$thumbprint = $certificate.Thumbprint

function Remove-TestCertificate {
    param(
        [Parameter(Mandatory = $true)]
        [string]$StoreName,
        [Parameter(Mandatory = $true)]
        [string]$Thumbprint
    )
    $store = [System.Security.Cryptography.X509Certificates.X509Store]::new($StoreName, "CurrentUser")
    $store.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
    try {
        $found = $store.Certificates.Find([System.Security.Cryptography.X509Certificates.X509FindType]::FindByThumbprint, $Thumbprint, $false)
        foreach ($item in $found) {
            $store.Remove($item)
        }
    }
    finally {
        $store.Close()
    }
}

$signed = $false
try {
    $cerPath = Join-Path $workDir "test-signer.cer"
    Export-Certificate -Cert $certificate -FilePath $cerPath | Out-Null
    Import-Certificate -FilePath $cerPath -CertStoreLocation "Cert:\CurrentUser\Root" | Out-Null

    $tempTrust = Join-Path $workDir "windows-trust.json"
    @{ publishers = @(@{ subject = $certificate.Subject; identity = $null }) } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath $tempTrust -Encoding utf8
    $tempSettings = Join-Path $workDir "windows-signing.json"
    @{ schema = 1; timestamp_url = "http://timestamp.digicert.com" } |
        ConvertTo-Json |
        Set-Content -LiteralPath $tempSettings -Encoding utf8

    $copy = Join-Path $workDir "work-time-signed.exe"
    Copy-Item -LiteralPath $exePath -Destination $copy
    & $signScript -Path $copy -TrustPath $tempTrust -SettingsPath $tempSettings
    if (-not $?) {
        throw "Isolated Windows signing failed"
    }
    $signed = $true

    $receiptPath = Join-Path $workDir "portable-receipt.json"
    & $verifyScript -Path $copy -Artifact portable -TrustPath $tempTrust -ReceiptPath $receiptPath
    $receipt = Get-Content -Raw -LiteralPath $receiptPath | ConvertFrom-Json
    if (
        $receipt.schema -ne 1 -or
        $receipt.signed -ne $true -or
        $receipt.status -ne "Valid" -or
        $receipt.publisher_subject -cne $certificate.Subject -or
        $receipt.timestamp.rfc3161 -ne $true
    ) {
        throw "Valid isolated signature receipt mismatch"
    }

    $tampered = Join-Path $workDir "work-time-tampered.exe"
    Copy-Item -LiteralPath $copy -Destination $tampered
    $stream = [System.IO.File]::Open($tampered, [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite)
    try {
        $offset = [Math]::Min([int64]1024, $stream.Length - 1)
        $stream.Position = $offset
        $original = $stream.ReadByte()
        $stream.Position = $offset
        $stream.WriteByte([byte](($original + 1) % 256))
    }
    finally {
        $stream.Dispose()
    }
    $rejected = $false
    try {
        & $verifyScript -Path $tampered -Artifact portable -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "HashMismatch") {
            $rejected = $true
        }
        else {
            throw
        }
    }
    if (-not $rejected) {
        throw "Tampered artifact was not rejected with HashMismatch"
    }

    $unsigned = Join-Path $workDir "work-time-unsigned.exe"
    Copy-Item -LiteralPath $exePath -Destination $unsigned
    $rejected = $false
    try {
        & $verifyScript -Path $unsigned -Artifact portable -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "NotSigned|not signed|unsigned") {
            $rejected = $true
        }
        else {
            throw
        }
    }
    if (-not $rejected) {
        throw "unsigned artifact was not rejected"
    }

    $wrongTrust = Join-Path $workDir "wrong-publisher.json"
    @{ publishers = @(@{ subject = "CN=Not A Reviewed Publisher"; identity = $null }) } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath $wrongTrust -Encoding utf8
    $rejected = $false
    try {
        & $verifyScript -Path $copy -Artifact portable -TrustPath $wrongTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "publisher") {
            $rejected = $true
        }
        else {
            throw
        }
    }
    if (-not $rejected) {
        throw "wrong publisher was not rejected"
    }

    $untimestamped = Join-Path $workDir "work-time-untimestamped.exe"
    Copy-Item -LiteralPath $exePath -Destination $untimestamped
    Set-AuthenticodeSignature -LiteralPath $untimestamped -Certificate $certificate | Out-Null
    $rejected = $false
    try {
        & $verifyScript -Path $untimestamped -Artifact portable -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "RFC3161|timestamp") {
            $rejected = $true
        }
        else {
            throw
        }
    }
    if (-not $rejected) {
        throw "RFC3161 timestamp was not required"
    }

    $rejected = $false
    try {
        & $verifyScript -Path $copy -Artifact setup -Version "0.1.0-alpha.5" -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "VersionInfo") {
            $rejected = $true
        }
        else {
            throw
        }
    }
    if (-not $rejected) {
        throw "Wrong setup version metadata was not rejected"
    }

    Write-Output "windows_signing_selftest=ok valid=ok tampered_rejected=HashMismatch unsigned_rejected=ok wrong_publisher_rejected=ok missing_rfc3161_rejected=ok version_metadata_rejected=ok"
}
finally {
    if ($signed) {
        Write-Output "isolated_certificate_used=true"
    }
    Remove-TestCertificate -StoreName "Root" -Thumbprint $thumbprint
    Remove-TestCertificate -StoreName "My" -Thumbprint $thumbprint
    if (Test-Path -LiteralPath $workDir) {
        Remove-Item -LiteralPath $workDir -Recurse -Force
    }
}
