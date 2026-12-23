[CmdletBinding()]
param(
    [string]$Exe = "",
    [string]$WorkDir = ""
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

if ([string]::IsNullOrWhiteSpace($WorkDir)) {
    $WorkDir = Join-Path $env:RUNNER_TEMP ("work-time-signing-selftest-" + [guid]::NewGuid().ToString("N"))
}
$workDir = [System.IO.Path]::GetFullPath($WorkDir)
New-Item -ItemType Directory -Force -Path $workDir | Out-Null

if ([string]::IsNullOrWhiteSpace($Exe)) {
    Write-Output "selftest_stage=build_test_pe"
    $compiler = @(
        (Join-Path $env:WINDIR "Microsoft.NET\Framework64\v4.0.30319\csc.exe"),
        (Join-Path $env:WINDIR "Microsoft.NET\Framework\v4.0.30319\csc.exe")
    ) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    if (-not $compiler) {
        throw "csc.exe was not found to build the isolated test executable"
    }
    $source = Join-Path $workDir "selftest.cs"
    "class WorkTimeSigningSelfTest { static void Main() { } }" | Set-Content -LiteralPath $source -Encoding ascii
    $exePath = Join-Path $workDir "selftest-unsigned.exe"
    & $compiler /nologo /target:exe "/out:$exePath" $source
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
        throw "Failed to build the isolated test executable"
    }
}
else {
    $exePath = (Resolve-Path -LiteralPath $Exe).Path
}

$signScript = Join-Path $PSScriptRoot "sign-windows.ps1"
$verifyScript = Join-Path $PSScriptRoot "verify-windows-signature.ps1"
$subject = "CN=Work Time Isolated Test Signer " + [guid]::NewGuid().ToString("N")
Write-Output "selftest_stage=certificate_create"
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
    $certutil = Join-Path $env:WINDIR "System32\certutil.exe"
    if (-not (Test-Path -LiteralPath $certutil -PathType Leaf)) {
        return
    }
    $storeArguments = if ($StoreName -ceq "Root") { @("-delstore", "Root", $Thumbprint) } else { @("-user", "-delstore", $StoreName, $Thumbprint) }
    try {
        $process = Start-Process -FilePath $certutil -ArgumentList $storeArguments -NoNewWindow -PassThru
        if (-not $process.WaitForExit(15000)) {
            try { $process.Kill() } catch { }
        }
    }
    catch {
        Write-Output "selftest_cleanup_certificate=$StoreName"
    }
}

function Add-TestCertificateToRoot {
    param(
        [Parameter(Mandatory = $true)]
        [string]$CertificatePath
    )
    $certutil = Join-Path $env:WINDIR "System32\certutil.exe"
    if (-not (Test-Path -LiteralPath $certutil -PathType Leaf)) {
        throw "certutil.exe was not found"
    }
    $process = Start-Process -FilePath $certutil -ArgumentList @("-addstore", "-f", "Root", "`"$CertificatePath`"") -NoNewWindow -PassThru
    if (-not $process.WaitForExit(20000)) {
        try { $process.Kill() } catch { }
        throw "Adding the isolated test certificate to LocalMachine Root timed out"
    }
    if ($process.ExitCode -ne 0) {
        throw "Adding the isolated test certificate to LocalMachine Root failed with exit code $($process.ExitCode)"
    }
}

$signed = $false
try {
    Write-Output "selftest_stage=certificate_created"
    $cerPath = Join-Path $workDir "test-signer.cer"
    Export-Certificate -Cert $certificate -FilePath $cerPath | Out-Null
    Write-Output "selftest_stage=certificate_exported"
    Add-TestCertificateToRoot -CertificatePath $cerPath
    Write-Output "selftest_stage=certificate_trusted"

    $tempTrust = Join-Path $workDir "windows-trust.json"
    @{ publishers = @(@{ subject = $certificate.Subject; identity = $null }) } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath $tempTrust -Encoding utf8
    $tempSettings = Join-Path $workDir "windows-signing.json"
    @{ schema = 1; timestamp_url = "http://timestamp.digicert.com" } |
        ConvertTo-Json |
        Set-Content -LiteralPath $tempSettings -Encoding utf8

    Write-Output "selftest_stage=missing_certificate_begin"
    $missingTrust = Join-Path $workDir "missing-signer.json"
    @{ publishers = @(@{ subject = "CN=Work Time Missing Signer " + [guid]::NewGuid().ToString("N"); identity = $null }) } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath $missingTrust -Encoding utf8
    $missingCopy = Join-Path $workDir "work-time-missing-cert.exe"
    Copy-Item -LiteralPath $exePath -Destination $missingCopy
    $missingHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $missingCopy).Hash
    $rejected = $false
    try {
        & $signScript -Path $missingCopy -TrustPath $missingTrust -SettingsPath $tempSettings | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "No installed Windows code signing certificate") {
            $rejected = $true
        }
        else {
            throw
        }
    }
    if (-not $rejected) {
        throw "Missing signing credentials were not rejected"
    }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $missingCopy).Hash -ne $missingHash) {
        throw "Missing signing credentials changed the artifact"
    }
    Write-Output "selftest_stage=missing_certificate_done"

    $copy = Join-Path $workDir "work-time-signed.exe"
    Copy-Item -LiteralPath $exePath -Destination $copy
    Write-Output "selftest_stage=sign_begin"
    & $signScript -Path $copy -TrustPath $tempTrust -SettingsPath $tempSettings
    if (-not $?) {
        throw "Isolated Windows signing failed"
    }
    $signed = $true
    Write-Output "selftest_stage=sign_done"

    Write-Output "selftest_stage=verify_valid_begin"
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

    Write-Output "selftest_stage=verify_valid_done"
    Write-Output "selftest_stage=tamper_begin"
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

    Write-Output "selftest_stage=tamper_done"
    Write-Output "selftest_stage=unsigned_begin"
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

    Write-Output "selftest_stage=unsigned_done"
    Write-Output "selftest_stage=wrong_publisher_begin"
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

    Write-Output "selftest_stage=wrong_publisher_done"
    Write-Output "selftest_stage=missing_timestamp_begin"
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

    Write-Output "selftest_stage=missing_timestamp_done"

    Write-Output "selftest_stage=legacy_timestamp_begin"
    $legacyFile = Join-Path $workDir "work-time-stage2.exe"
    Copy-Item -LiteralPath $exePath -Destination $legacyFile
    Set-AuthenticodeSignature -LiteralPath $legacyFile -Certificate $certificate -TimestampServer "http://timestamp.digicert.com" | Out-Null
    $legacySignature = Get-AuthenticodeSignature -LiteralPath $legacyFile
    if ($legacySignature.Status -ne "Valid" -or $null -eq $legacySignature.TimeStamperCertificate) {
        throw "Legacy timestamp fixture was not a Valid timestamped signature"
    }
    try {
        Add-Type -AssemblyName System.Security.Cryptography.Pkcs -ErrorAction Stop
    }
    catch {
        Add-Type -AssemblyName System.Security -ErrorAction Stop
    }
    $legacyCms = [System.Security.Cryptography.Pkcs.SignedCms]::new()
    $legacyCms.Decode((Get-DerContent -Blob (Get-PeCertificateBlob -Path $legacyFile)))
    $legacyCounter = 0
    $legacyRfc = 0
    foreach ($legacySigner in $legacyCms.SignerInfos) {
        foreach ($legacyAttribute in $legacySigner.UnsignedAttributes) {
            if ($legacyAttribute.Oid.Value -eq "1.2.840.113549.1.9.6") { $legacyCounter++ }
            if ($legacyAttribute.Oid.Value -eq "1.3.6.1.4.1.311.3.3.1") { $legacyRfc++ }
        }
    }
    if ($legacyCounter -ne 1 -or $legacyRfc -ne 0) {
        throw "Legacy timestamp fixture did not have exactly one legacy countersignature and no RFC3161"
    }
    $rejected = $false
    try {
        & $verifyScript -Path $legacyFile -Artifact portable -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "legacy countersignature") {
            $rejected = $true
        }
        else {
            throw
        }
    }
    if (-not $rejected) {
        throw "Legacy countersignature was not rejected for its legacy timestamp"
    }
    Write-Output "selftest_stage=legacy_timestamp_done"

    Write-Output "selftest_stage=metadata_begin"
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

    Write-Output "selftest_stage=setup_fixture_begin"
    $isccCandidates = @()
    $pf86 = [string]${env:ProgramFiles(x86)}
    if (-not [string]::IsNullOrWhiteSpace($pf86)) {
        $isccCandidates += Join-Path $pf86 "Inno Setup 6\ISCC.exe"
    }
    if (-not [string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
        $isccCandidates += Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe"
    }
    $isccCommand = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($isccCommand) {
        $isccCandidates += $isccCommand.Source
    }
    $iscc = $isccCandidates | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
    if (-not $iscc) {
        throw "ISCC.exe was not found for the isolated signed setup fixture"
    }
    $fixtureVersion = "0.1.0-alpha.5"
    $fixtureBase = "WorkTime-$fixtureVersion-windows-x64-setup"
    $fixtureOut = Join-Path $workDir "setup-out"
    New-Item -ItemType Directory -Force -Path $fixtureOut | Out-Null
    & $iscc "/DAppVersion=$fixtureVersion" "/DOutputDir=$($fixtureOut.Replace('\', '/'))" "/DOutputBaseFilename=$fixtureBase" "/DSourceExe=$($exePath.Replace('\', '/'))" (Join-Path $PSScriptRoot "test-windows-signing.iss")
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC fixture build failed with exit code $LASTEXITCODE"
    }
    $setupFixture = Join-Path $fixtureOut "$fixtureBase.exe"
    if (-not (Test-Path -LiteralPath $setupFixture -PathType Leaf)) {
        throw "Isolated setup fixture was not produced"
    }
    Write-Output "selftest_stage=setup_fixture_built"
    & $signScript -Path $setupFixture -TrustPath $tempTrust -SettingsPath $tempSettings
    Write-Output "selftest_stage=setup_fixture_signed"
    $setupReceipt = Join-Path $workDir "setup-receipt.json"
    & $verifyScript -Path $setupFixture -Artifact setup -Version $fixtureVersion -TrustPath $tempTrust -ReceiptPath $setupReceipt
    $setupData = Get-Content -Raw -LiteralPath $setupReceipt | ConvertFrom-Json
    if (
        $setupData.version_info.product_name -cne "Work Time" -or
        $setupData.version_info.product_version -cne $fixtureVersion -or
        $setupData.version_info.original_filename -cne "$fixtureBase.exe"
    ) {
        throw "Padded setup VersionInfo was not trimmed in the receipt"
    }
    Write-Output "selftest_stage=setup_fixture_verified"

    Write-Output "windows_signing_selftest=ok valid=ok tampered_rejected=HashMismatch unsigned_rejected=ok wrong_publisher_rejected=ok missing_rfc3161_rejected=ok legacy_timestamp_rejected=ok version_metadata_rejected=ok missing_credentials_rejected=ok setup_fixture_verified=ok"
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
