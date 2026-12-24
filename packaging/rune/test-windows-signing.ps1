[CmdletBinding()]
param(
    [string]$WorkDir = ""
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-signing-common.ps1")

if ([string]::IsNullOrWhiteSpace($WorkDir)) {
    $WorkDir = Join-Path $env:RUNNER_TEMP ("work-time-signing-selftest-" + [guid]::NewGuid().ToString("N"))
}
$workDir = [System.IO.Path]::GetFullPath($WorkDir)
New-Item -ItemType Directory -Force -Path $workDir | Out-Null

$signScript = Join-Path $PSScriptRoot "sign-windows.ps1"
$verifyScript = Join-Path $PSScriptRoot "verify-windows-signature.ps1"
$stageScript = Join-Path $PSScriptRoot "stage-signpath-artifact.ps1"
$acceptScript = Join-Path $PSScriptRoot "accept-signpath-artifact.ps1"
$checkScript = Join-Path $PSScriptRoot "check-windows-version.ps1"
$fixtureVersion = "0.1.0-alpha.5"
$setupName = "WorkTime-$fixtureVersion-windows-x64-setup.exe"

function Find-Iscc {
    $candidates = @()
    $pf86 = [Environment]::GetEnvironmentVariable("ProgramFiles(x86)")
    if (-not [string]::IsNullOrWhiteSpace($pf86)) {
        $candidates += Join-Path $pf86 "Inno Setup 6\ISCC.exe"
    }
    if (-not [string]::IsNullOrWhiteSpace($env:ProgramFiles)) {
        $candidates += Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe"
    }
    $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($command) {
        $candidates += $command.Source
    }
    $iscc = $candidates | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
    if (-not $iscc) {
        throw "ISCC.exe was not found for isolated signing fixtures"
    }
    return $iscc
}

function New-Fixture {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Iscc,
        [Parameter(Mandatory = $true)]
        [string]$Version,
        [Parameter(Mandatory = $true)]
        [string]$OutputDir,
        [Parameter(Mandatory = $true)]
        [string]$BaseName,
        [Parameter(Mandatory = $true)]
        [string]$SourceExe
    )
    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
    & $Iscc "/DAppVersion=$Version" "/DOutputDir=$($OutputDir.Replace('\', '/'))" "/DOutputBaseFilename=$BaseName" "/DSourceExe=$($SourceExe.Replace('\', '/'))" (Join-Path $PSScriptRoot "test-windows-signing.iss") | Out-Null
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC fixture build failed with exit code $LASTEXITCODE for $BaseName"
    }
    $produced = Join-Path $OutputDir "$BaseName.exe"
    if (-not (Test-Path -LiteralPath $produced -PathType Leaf)) {
        throw "Isolated fixture was not produced: $produced"
    }
    return $produced
}

function Assert-VerificationRejected {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,
        [Parameter(Mandatory = $true)]
        [string]$Artifact,
        [Parameter(Mandatory = $true)]
        [string]$Version,
        [Parameter(Mandatory = $true)]
        [string]$TrustPath,
        [Parameter(Mandatory = $true)]
        [string]$Pattern,
        [Parameter(Mandatory = $true)]
        [string]$Label
    )
    $rejected = $false
    try {
        & $verifyScript -Path $Path -Artifact $Artifact -Version $Version -TrustPath $TrustPath | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match $Pattern) {
            $rejected = $true
        }
        else {
            throw "Unexpected rejection for ${Label}: $($_.Exception.Message)"
        }
    }
    if (-not $rejected) {
        throw "$Label was not rejected"
    }
}

function Assert-AcceptRejected {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ReturnedDirectory,
        [Parameter(Mandatory = $true)]
        [string]$Destination,
        [Parameter(Mandatory = $true)]
        [string]$Artifact,
        [Parameter(Mandatory = $true)]
        [string]$Version,
        [Parameter(Mandatory = $true)]
        [string]$ReceiptPath,
        [Parameter(Mandatory = $true)]
        [string]$TrustPath,
        [Parameter(Mandatory = $true)]
        [string]$Pattern,
        [Parameter(Mandatory = $true)]
        [string]$Label,
        [string]$FileName = "",
        [string]$BuildInfoPath = ""
    )
    $destinationBefore = if (Test-Path -LiteralPath $Destination -PathType Leaf) { (Get-FileHash -Algorithm SHA256 -LiteralPath $Destination).Hash } else { "" }
    $buildInfoBefore = if ($BuildInfoPath -and (Test-Path -LiteralPath $BuildInfoPath -PathType Leaf)) { (Get-FileHash -Algorithm SHA256 -LiteralPath $BuildInfoPath).Hash } else { "" }
    $arguments = @{
        ReturnedDirectory = $ReturnedDirectory
        Destination       = $Destination
        Artifact          = $Artifact
        Version           = $Version
        ReceiptPath       = $ReceiptPath
        TrustPath         = $TrustPath
    }
    if (-not [string]::IsNullOrWhiteSpace($FileName)) {
        $arguments.FileName = $FileName
    }
    if (-not [string]::IsNullOrWhiteSpace($BuildInfoPath)) {
        $arguments.BuildInfoPath = $BuildInfoPath
    }
    $rejected = $false
    try {
        & $acceptScript @arguments | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match $Pattern) {
            $rejected = $true
        }
        else {
            throw "Unexpected accept rejection for ${Label}: $($_.Exception.Message)"
        }
    }
    if (-not $rejected) {
        throw "$Label was not rejected"
    }
    $destinationAfter = if (Test-Path -LiteralPath $Destination -PathType Leaf) { (Get-FileHash -Algorithm SHA256 -LiteralPath $Destination).Hash } else { "" }
    if ($destinationAfter -cne $destinationBefore) {
        throw "$Label changed the destination on failure"
    }
    if ($BuildInfoPath) {
        $buildInfoAfter = if (Test-Path -LiteralPath $BuildInfoPath -PathType Leaf) { (Get-FileHash -Algorithm SHA256 -LiteralPath $BuildInfoPath).Hash } else { "" }
        if ($buildInfoAfter -cne $buildInfoBefore) {
            throw "$Label changed build-info on failure"
        }
    }
}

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
    Write-Output "selftest_stage=fixtures_begin"
    $iscc = Find-Iscc
    $payload = Join-Path $workDir "selftest-payload.bin"
    "Work Time isolated signing self-test payload" | Set-Content -LiteralPath $payload -Encoding ascii
    $appFixture = New-Fixture -Iscc $iscc -Version $fixtureVersion -OutputDir (Join-Path $workDir "fixtures-app") -BaseName "work-time" -SourceExe $payload
    $setupFixture = New-Fixture -Iscc $iscc -Version $fixtureVersion -OutputDir (Join-Path $workDir "fixtures-setup") -BaseName "WorkTime-$fixtureVersion-windows-x64-setup" -SourceExe $payload
    & $checkScript -Path $appFixture -Artifact installed -Version $fixtureVersion | Out-Null
    & $checkScript -Path $appFixture -Artifact portable -Version $fixtureVersion | Out-Null
    & $checkScript -Path $setupFixture -Artifact setup -Version $fixtureVersion | Out-Null
    Write-Output "selftest_stage=fixtures_built"

    $cerPath = Join-Path $workDir "test-signer.cer"
    Export-Certificate -Cert $certificate -FilePath $cerPath | Out-Null
    Write-Output "selftest_stage=certificate_created"
    Add-TestCertificateToRoot -CertificatePath $cerPath
    Write-Output "selftest_stage=certificate_trusted"

    $tempTrust = Join-Path $workDir "windows-trust.json"
    @{ publishers = @(@{ subject = $certificate.Subject; identity = $null }) } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath $tempTrust -Encoding utf8
    $emptyTrust = Join-Path $workDir "empty-trust.json"
    @{ publishers = @() } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath $emptyTrust -Encoding utf8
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
    Copy-Item -LiteralPath $appFixture -Destination $missingCopy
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
    Copy-Item -LiteralPath $appFixture -Destination $copy
    Write-Output "selftest_stage=sign_begin"
    & $signScript -Path $copy -TrustPath $tempTrust -SettingsPath $tempSettings
    if (-not $?) {
        throw "Isolated Windows signing failed"
    }
    $signed = $true
    Write-Output "selftest_stage=sign_done"

    Write-Output "selftest_stage=verify_valid_begin"
    $receiptPath = Join-Path $workDir "portable-receipt.json"
    & $verifyScript -Path $copy -Artifact portable -Version $fixtureVersion -TrustPath $tempTrust -ReceiptPath $receiptPath
    $receipt = Get-Content -Raw -LiteralPath $receiptPath | ConvertFrom-Json
    if (
        $receipt.schema -ne 1 -or
        $receipt.signed -ne $true -or
        $receipt.status -ne "Valid" -or
        $receipt.publisher_subject -cne $certificate.Subject -or
        $receipt.timestamp.rfc3161 -ne $true -or
        $receipt.version_info.product_name -cne "Work Time" -or
        $receipt.version_info.product_version -cne $fixtureVersion -or
        $receipt.version_info.original_filename -cne "work-time.exe"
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
    Assert-VerificationRejected -Path $tampered -Artifact portable -Version $fixtureVersion -TrustPath $tempTrust -Pattern "HashMismatch" -Label "Tampered artifact"
    Write-Output "selftest_stage=tamper_done"

    Write-Output "selftest_stage=unsigned_begin"
    $unsigned = Join-Path $workDir "work-time-unsigned.exe"
    Copy-Item -LiteralPath $appFixture -Destination $unsigned
    Assert-VerificationRejected -Path $unsigned -Artifact portable -Version $fixtureVersion -TrustPath $tempTrust -Pattern "NotSigned|not signed|unsigned" -Label "unsigned artifact"
    Write-Output "selftest_stage=unsigned_done"

    Write-Output "selftest_stage=wrong_publisher_begin"
    $wrongTrust = Join-Path $workDir "wrong-publisher.json"
    @{ publishers = @(@{ subject = "CN=Not A Reviewed Publisher"; identity = $null }) } |
        ConvertTo-Json -Depth 4 |
        Set-Content -LiteralPath $wrongTrust -Encoding utf8
    Assert-VerificationRejected -Path $copy -Artifact portable -Version $fixtureVersion -TrustPath $wrongTrust -Pattern "publisher" -Label "wrong publisher"
    Write-Output "selftest_stage=wrong_publisher_done"

    Write-Output "selftest_stage=missing_timestamp_begin"
    $untimestamped = Join-Path $workDir "work-time-untimestamped.exe"
    Copy-Item -LiteralPath $appFixture -Destination $untimestamped
    Set-AuthenticodeSignature -LiteralPath $untimestamped -Certificate $certificate | Out-Null
    Assert-VerificationRejected -Path $untimestamped -Artifact portable -Version $fixtureVersion -TrustPath $tempTrust -Pattern "RFC3161|timestamp" -Label "RFC3161 timestamp"
    Write-Output "selftest_stage=missing_timestamp_done"

    Write-Output "selftest_stage=legacy_timestamp_begin"
    $legacyFile = Join-Path $workDir "work-time-stage2.exe"
    Copy-Item -LiteralPath $appFixture -Destination $legacyFile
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
    Assert-VerificationRejected -Path $legacyFile -Artifact portable -Version $fixtureVersion -TrustPath $tempTrust -Pattern "legacy countersignature" -Label "Legacy countersignature"
    Write-Output "selftest_stage=legacy_timestamp_done"

    Write-Output "selftest_stage=metadata_begin"
    Assert-VerificationRejected -Path $copy -Artifact setup -Version $fixtureVersion -TrustPath $tempTrust -Pattern "VersionInfo" -Label "Wrong setup version metadata"
    Write-Output "selftest_stage=metadata_done"

    Write-Output "selftest_stage=setup_fixture_begin"
    $signedSetup = Join-Path $workDir "signed-setup.exe"
    Copy-Item -LiteralPath $setupFixture -Destination $signedSetup
    & $signScript -Path $signedSetup -TrustPath $tempTrust -SettingsPath $tempSettings
    $setupReceipt = Join-Path $workDir "setup-receipt.json"
    & $verifyScript -Path $signedSetup -Artifact setup -Version $fixtureVersion -TrustPath $tempTrust -ReceiptPath $setupReceipt
    $setupData = Get-Content -Raw -LiteralPath $setupReceipt | ConvertFrom-Json
    if (
        $setupData.version_info.product_name -cne "Work Time" -or
        $setupData.version_info.product_version -cne $fixtureVersion -or
        $setupData.version_info.original_filename -cne $setupName
    ) {
        throw "Padded setup VersionInfo was not trimmed in the receipt"
    }
    Write-Output "selftest_stage=setup_fixture_verified"

    Write-Output "selftest_stage=signpath_stage_begin"
    $stageApp = Join-Path $workDir "signpath-app-unsigned"
    & $stageScript -Source $appFixture -StagingDir $stageApp -Artifact installed -Version $fixtureVersion -TrustPath $tempTrust | Out-Null
    $stagedFile = Join-Path $stageApp "work-time.exe"
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $stagedFile).Hash -ne (Get-FileHash -Algorithm SHA256 -LiteralPath $appFixture).Hash) {
        throw "Staged SignPath app did not preserve exact input bytes"
    }
    $stageRejected = $false
    try {
        & $stageScript -Source $copy -StagingDir (Join-Path $workDir "signpath-signed-reject") -Artifact installed -Version $fixtureVersion -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "must be unsigned") { $stageRejected = $true } else { throw }
    }
    if (-not $stageRejected) { throw "Signed source was not rejected by SignPath staging" }
    $existingStage = Join-Path $workDir "signpath-existing-stage"
    New-Item -ItemType Directory -Force -Path $existingStage | Out-Null
    $existingSentinel = Join-Path $existingStage "sentinel.txt"
    "keep-existing-stage" | Set-Content -LiteralPath $existingSentinel -Encoding ascii
    $stageRejected = $false
    try {
        & $stageScript -Source $appFixture -StagingDir $existingStage -Artifact installed -Version $fixtureVersion -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "existing SignPath staging") { $stageRejected = $true } else { throw }
    }
    if (-not $stageRejected) { throw "Existing staging directory was not rejected by SignPath staging" }
    if ((Get-Content -Raw -LiteralPath $existingSentinel).Trim() -cne "keep-existing-stage") {
        throw "Existing staging directory contents changed after rejection"
    }
    $stageRejected = $false
    try {
        & $stageScript -Source $setupFixture -StagingDir (Join-Path $workDir "signpath-metadata-reject") -Artifact installed -Version $fixtureVersion -TrustPath $tempTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "VersionInfo|file name") { $stageRejected = $true } else { throw }
    }
    if (-not $stageRejected) { throw "Wrong metadata or name was not rejected by SignPath staging" }
    $stageRejected = $false
    try {
        & $stageScript -Source $appFixture -StagingDir (Join-Path $workDir "signpath-trust-reject") -Artifact installed -Version $fixtureVersion -TrustPath $emptyTrust | Out-Null
    }
    catch {
        if ([string]$_.Exception.Message -match "reviewed publisher") { $stageRejected = $true } else { throw }
    }
    if (-not $stageRejected) { throw "Unconfigured trust was not rejected by SignPath staging" }
    Write-Output "selftest_stage=signpath_stage_done"

    Write-Output "selftest_stage=signpath_accept_begin"
    $returnedApp = Join-Path $workDir "signpath-app-returned"
    New-Item -ItemType Directory -Force -Path $returnedApp | Out-Null
    Copy-Item -LiteralPath $copy -Destination (Join-Path $returnedApp "work-time.exe")
    $acceptedApp = Join-Path $workDir "accepted/work-time.exe"
    $acceptedReceipt = Join-Path $workDir "accepted/app-receipt.json"
    & $acceptScript -ReturnedDirectory $returnedApp -Destination $acceptedApp -Artifact installed -Version $fixtureVersion -ReceiptPath $acceptedReceipt -TrustPath $tempTrust | Out-Null
    $acceptedHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $acceptedApp).Hash.ToLowerInvariant()
    $acceptedReceiptData = Get-Content -Raw -LiteralPath $acceptedReceipt | ConvertFrom-Json
    if ($acceptedHash -cne $acceptedReceiptData.sha256 -or $acceptedHash -cne (Get-FileHash -Algorithm SHA256 -LiteralPath $copy).Hash.ToLowerInvariant()) {
        throw "Accepted SignPath app bytes or receipt hash mismatch"
    }
    & $verifyScript -Path $acceptedApp -Artifact installed -Version $fixtureVersion -TrustPath $tempTrust | Out-Null
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $acceptedApp).Hash.ToLowerInvariant() -cne $acceptedHash) {
        throw "Accepted SignPath app bytes changed after verification"
    }

    $buildInfo = Join-Path $workDir "accepted-build-info.json"
    @{
        version             = $fixtureVersion
        setup_exe           = $setupFixture
        setup_exe_sha256    = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupFixture).Hash.ToLowerInvariant()
        source_exe          = $acceptedApp
        source_exe_sha256   = $acceptedHash
        work_time_subsystem = 2
        setup_subsystem     = 2
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $buildInfo -Encoding utf8
    $returnedSetup = Join-Path $workDir "signpath-setup-returned"
    New-Item -ItemType Directory -Force -Path $returnedSetup | Out-Null
    Copy-Item -LiteralPath $signedSetup -Destination (Join-Path $returnedSetup $setupName)
    $acceptedSetup = Join-Path $workDir "accepted/$setupName"
    $acceptedSetupReceipt = Join-Path $workDir "accepted/setup-receipt.json"
    & $acceptScript -ReturnedDirectory $returnedSetup -Destination $acceptedSetup -Artifact setup -Version $fixtureVersion -ReceiptPath $acceptedSetupReceipt -TrustPath $tempTrust -BuildInfoPath $buildInfo | Out-Null
    $acceptedSetupHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $acceptedSetup).Hash.ToLowerInvariant()
    $acceptedSetupData = Get-Content -Raw -LiteralPath $acceptedSetupReceipt | ConvertFrom-Json
    $updatedInfo = Get-Content -Raw -LiteralPath $buildInfo | ConvertFrom-Json
    if (
        $acceptedSetupHash -cne $acceptedSetupData.sha256 -or
        $acceptedSetupHash -cne (Get-FileHash -Algorithm SHA256 -LiteralPath $signedSetup).Hash.ToLowerInvariant() -or
        [string]$updatedInfo.setup_exe_sha256 -cne $acceptedSetupHash -or
        [string]$updatedInfo.version -cne $fixtureVersion
    ) {
        throw "Accepted SignPath setup hash, receipt or build-info mismatch"
    }
    & $verifyScript -Path $acceptedSetup -Artifact setup -Version $fixtureVersion -TrustPath $tempTrust | Out-Null
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $acceptedSetup).Hash.ToLowerInvariant() -cne $acceptedSetupHash) {
        throw "Accepted SignPath setup bytes changed after verification"
    }
    Write-Output "selftest_stage=signpath_accept_done"

    Write-Output "selftest_stage=signpath_reject_begin"
    $guardedApp = Join-Path $workDir "guarded/work-time.exe"
    New-Item -ItemType Directory -Force -Path (Join-Path $workDir "guarded") | Out-Null
    "guard-sentinel" | Set-Content -LiteralPath $guardedApp -Encoding ascii
    $guardedReceipt = Join-Path $workDir "guarded/receipt.json"
    $emptyReturned = Join-Path $workDir "returned-empty"
    New-Item -ItemType Directory -Force -Path $emptyReturned | Out-Null
    Assert-AcceptRejected -ReturnedDirectory $emptyReturned -Destination $guardedApp -Artifact installed -Version $fixtureVersion -ReceiptPath $guardedReceipt -TrustPath $tempTrust -Pattern "missing" -Label "Missing returned SignPath app"
    $unsignedReturned = Join-Path $workDir "returned-unsigned"
    New-Item -ItemType Directory -Force -Path $unsignedReturned | Out-Null
    Copy-Item -LiteralPath $appFixture -Destination (Join-Path $unsignedReturned "work-time.exe")
    Assert-AcceptRejected -ReturnedDirectory $unsignedReturned -Destination $guardedApp -Artifact installed -Version $fixtureVersion -ReceiptPath $guardedReceipt -TrustPath $tempTrust -Pattern "NotSigned|not signed|unsigned" -Label "Unsigned returned SignPath app"
    $tamperedReturned = Join-Path $workDir "returned-tampered"
    New-Item -ItemType Directory -Force -Path $tamperedReturned | Out-Null
    Copy-Item -LiteralPath $tampered -Destination (Join-Path $tamperedReturned "work-time.exe")
    Assert-AcceptRejected -ReturnedDirectory $tamperedReturned -Destination $guardedApp -Artifact installed -Version $fixtureVersion -ReceiptPath $guardedReceipt -TrustPath $tempTrust -Pattern "HashMismatch" -Label "Tampered returned SignPath app"
    Assert-AcceptRejected -ReturnedDirectory $returnedApp -Destination $guardedApp -Artifact installed -Version $fixtureVersion -ReceiptPath $guardedReceipt -TrustPath $wrongTrust -Pattern "publisher" -Label "Wrong publisher returned SignPath app"
    $wrongMetaReturned = Join-Path $workDir "returned-wrong-meta"
    New-Item -ItemType Directory -Force -Path $wrongMetaReturned | Out-Null
    Copy-Item -LiteralPath $signedSetup -Destination (Join-Path $wrongMetaReturned "work-time.exe")
    Assert-AcceptRejected -ReturnedDirectory $wrongMetaReturned -Destination $guardedApp -Artifact installed -Version $fixtureVersion -ReceiptPath $guardedReceipt -TrustPath $tempTrust -Pattern "VersionInfo" -Label "Wrong metadata returned SignPath app"
    Assert-AcceptRejected -ReturnedDirectory $returnedApp -Destination $guardedApp -Artifact installed -Version $fixtureVersion -ReceiptPath $guardedReceipt -TrustPath $tempTrust -FileName "../work-time.exe" -Pattern "file name" -Label "Path traversal SignPath file name"
    $wrongBuildInfo = Join-Path $workDir "wrong-build-info.json"
    @{ version = "0.1.0-alpha.4"; setup_exe = $setupFixture; setup_exe_sha256 = "0" * 64; source_exe_sha256 = "1" * 64 } | ConvertTo-Json | Set-Content -LiteralPath $wrongBuildInfo -Encoding utf8
    $guardedSetup = Join-Path $workDir "guarded/$setupName"
    "guard-setup-sentinel" | Set-Content -LiteralPath $guardedSetup -Encoding ascii
    Assert-AcceptRejected -ReturnedDirectory $returnedSetup -Destination $guardedSetup -Artifact setup -Version $fixtureVersion -ReceiptPath $guardedReceipt -TrustPath $tempTrust -BuildInfoPath $wrongBuildInfo -Pattern "build-info version" -Label "Wrong build-info version SignPath setup"

    $rollbackDir = Join-Path $workDir "rollback-after-placement"
    New-Item -ItemType Directory -Force -Path $rollbackDir | Out-Null
    $rollbackSetup = Join-Path $rollbackDir $setupName
    "prior-setup-bytes" | Set-Content -LiteralPath $rollbackSetup -Encoding ascii
    $rollbackInfo = Join-Path $rollbackDir "build-info.json"
    @{
        version           = $fixtureVersion
        setup_exe         = $rollbackSetup
        setup_exe_sha256  = ("a" * 64)
        source_exe_sha256 = ("b" * 64)
    } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $rollbackInfo -Encoding utf8
    $rollbackReceipt = Join-Path $rollbackDir "setup-receipt.json"
    "prior-receipt-bytes" | Set-Content -LiteralPath $rollbackReceipt -Encoding ascii
    $rollbackReceiptHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $rollbackReceipt).Hash
    $lockStream = [System.IO.File]::Open($rollbackInfo, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::Read)
    try {
        Assert-AcceptRejected -ReturnedDirectory $returnedSetup -Destination $rollbackSetup -Artifact setup -Version $fixtureVersion -ReceiptPath $rollbackReceipt -TrustPath $tempTrust -BuildInfoPath $rollbackInfo -Pattern "being used|process cannot|sharing|denied" -Label "Locked build-info after placement"
    }
    finally {
        $lockStream.Dispose()
    }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $rollbackReceipt).Hash -cne $rollbackReceiptHash) {
        throw "Rollback failure changed the prior receipt"
    }
    if (@(Get-ChildItem -LiteralPath $rollbackDir -Force | Where-Object { $_.Name -match '\.(accept|backup)-' }).Count -ne 0) {
        throw "SignPath acceptance left temporary or backup files after rollback"
    }
    Write-Output "selftest_stage=signpath_reject_done"

    Write-Output "windows_signing_selftest=ok valid=ok tampered_rejected=HashMismatch unsigned_rejected=ok wrong_publisher_rejected=ok missing_rfc3161_rejected=ok legacy_timestamp_rejected=ok version_metadata_rejected=ok missing_credentials_rejected=ok setup_fixture_verified=ok signpath_selftest=ok"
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
