$ErrorActionPreference = "Stop"

function Read-WindowsTrustContract {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $resolved = (Resolve-Path -LiteralPath $Path).Path
    $raw = Get-Content -Raw -LiteralPath $resolved
    try {
        $data = $raw | ConvertFrom-Json
    }
    catch {
        throw "Invalid JSON in Windows trust contract: $resolved"
    }
    if ($null -eq $data) {
        throw "Windows trust contract is empty: $resolved"
    }
    $names = @($data.PSObject.Properties.Name)
    if ($names.Count -ne 1 -or $names[0] -ne "publishers") {
        throw "Windows trust contract must contain only a publishers list"
    }
    $publisherValue = $data.publishers
    if ($publisherValue -is [string]) {
        throw "Windows trust publishers must be a list"
    }
    $publisherItems = if ($null -eq $publisherValue) { @() } else { @($publisherValue) }
    $publishers = @()
    $seen = @()
    foreach ($entry in $publisherItems) {
        if ($null -eq $entry) {
            throw "Each Windows publisher must have subject and identity"
        }
        $entryNames = @($entry.PSObject.Properties.Name)
        if ($entryNames.Count -ne 2 -or -not ($entryNames -contains "subject") -or -not ($entryNames -contains "identity")) {
            throw "Each Windows publisher must have subject and identity"
        }
        $subject = [string]$entry.subject
        if ([string]::IsNullOrWhiteSpace($subject) -or $subject -cne $subject.Trim()) {
            throw "Windows publisher subject must be a non-empty exact string"
        }
        $identity = $entry.identity
        if ($null -ne $identity) {
            $identity = [string]$identity
            if ([string]::IsNullOrWhiteSpace($identity) -or $identity -notmatch '^\d+(?:\.\d+)+$') {
                throw "Windows publisher identity must be a profile EKU OID or null"
            }
        }
        $key = "$subject|$identity"
        if ($seen -ccontains $key) {
            throw "Duplicate Windows publisher entry"
        }
        $seen += $key
        $publishers += [pscustomobject]@{ subject = $subject; identity = $identity }
    }
    return [pscustomobject]@{
        publishers = @($publishers)
        configured = ($publishers.Count -gt 0)
    }
}

function Get-CertificateEkUs {
    param(
        [Parameter(Mandatory = $true)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$Certificate
    )

    $extension = $Certificate.Extensions | Where-Object { $_.Oid.Value -eq "2.5.29.37" } | Select-Object -First 1
    if ($null -eq $extension) {
        return @()
    }
    $enhanced = [System.Security.Cryptography.X509Certificates.X509EnhancedKeyUsageExtension]::new($extension, $false)
    return @($enhanced.EnhancedKeyUsages | ForEach-Object { $_.Value })
}

function Get-PeCertificateBlob {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $resolved = (Resolve-Path -LiteralPath $Path).Path
    $bytes = [System.IO.File]::ReadAllBytes($resolved)
    if ($bytes.Length -lt 0x40 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        throw "Not a PE executable: $resolved"
    }
    $peOffset = [System.BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOffset -lt 0x40 -or $peOffset + 24 -gt $bytes.Length) {
        throw "Truncated PE header: $resolved"
    }
    if ([System.BitConverter]::ToUInt32($bytes, $peOffset) -ne 0x00004550) {
        throw "Invalid PE signature: $resolved"
    }
    $magic = [System.BitConverter]::ToUInt16($bytes, $peOffset + 24)
    if ($magic -eq 0x20B) {
        $dataDirectory = $peOffset + 24 + 112
    }
    elseif ($magic -eq 0x10B) {
        $dataDirectory = $peOffset + 24 + 96
    }
    else {
        throw "Unsupported PE optional header: $resolved"
    }
    $securityEntry = $dataDirectory + 4 * 8
    if ($securityEntry + 8 -gt $bytes.Length) {
        throw "Truncated PE data directories: $resolved"
    }
    $certOffset = [int64][System.BitConverter]::ToUInt32($bytes, $securityEntry)
    $certSize = [int64][System.BitConverter]::ToUInt32($bytes, $securityEntry + 4)
    if ($certOffset -le 0 -or $certSize -lt 8 -or ($certOffset + $certSize) -gt $bytes.Length) {
        throw "PE has no Authenticode certificate table: $resolved"
    }
    $length = [int64][System.BitConverter]::ToUInt32($bytes, [int]$certOffset)
    $type = [System.BitConverter]::ToUInt16($bytes, [int]$certOffset + 6)
    if ($length -lt 8 -or $length -gt $certSize -or $type -ne 2 -or ($certOffset + $length) -gt $bytes.Length) {
        throw "Invalid PE certificate table: $resolved"
    }
    $blobLength = [int]($length - 8)
    $blob = New-Object byte[] $blobLength
    [System.Array]::Copy($bytes, [int]($certOffset + 8), $blob, 0, $blobLength)
    return ,$blob
}

function Get-DerContent {
    param(
        [Parameter(Mandatory = $true)]
        [byte[]]$Blob
    )

    if ($Blob.Length -lt 2 -or $Blob[0] -ne 0x30) {
        return ,$Blob
    }
    $length = [int]$Blob[1]
    $header = 2
    if (($length -band 0x80) -ne 0) {
        $count = $length -band 0x7F
        if ($count -eq 0 -or $count -gt 4 -or (2 + $count) -gt $Blob.Length) {
            return ,$Blob
        }
        $length = 0
        for ($index = 0; $index -lt $count; $index++) {
            $length = ($length -shl 8) -bor [int]$Blob[2 + $index]
        }
        $header = 2 + $count
    }
    $end = $header + $length
    if ($end -gt $Blob.Length) {
        return ,$Blob
    }
    $trimmed = New-Object byte[] $end
    [System.Array]::Copy($Blob, 0, $trimmed, 0, $end)
    return ,$trimmed
}

function Get-PeSignatureTimestamp {
    param(
        [Parameter(Mandatory = $true)]
        [byte[]]$Blob,
        [Parameter(Mandatory = $true)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$ExpectedSigner,
        [Parameter(Mandatory = $true)]
        [System.Security.Cryptography.X509Certificates.X509Certificate2]$ExpectedTimeStamper
    )

    try {
        Add-Type -AssemblyName System.Security.Cryptography.Pkcs -ErrorAction Stop
    }
    catch {
        Add-Type -AssemblyName System.Security -ErrorAction Stop
    }
    if (-not ("System.Security.Cryptography.Pkcs.Rfc3161TimestampToken" -as [type])) {
        throw "Rfc3161TimestampToken API is unavailable"
    }
    $der = Get-DerContent -Blob $Blob
    $cms = [System.Security.Cryptography.Pkcs.SignedCms]::new()
    $cms.Decode($der)
    $signerCount = $cms.SignerInfos.Count
    $signerMatches = $false
    if ($signerCount -eq 1) {
        $signerCertificate = $cms.SignerInfos[0].Certificate
        if ($null -ne $signerCertificate -and $signerCertificate.Thumbprint -ceq $ExpectedSigner.Thumbprint) {
            $signerMatches = $true
        }
    }
    $rfc3161Count = 0
    $singleValue = $true
    $legacyCount = 0
    $tokenBound = $false
    $timestampMatchesWindows = $false
    $tokenTrusted = $false
    $detail = ""
    foreach ($signer in $cms.SignerInfos) {
        foreach ($attribute in $signer.UnsignedAttributes) {
            if ($attribute.Oid.Value -eq "1.2.840.113549.1.9.6") {
                $legacyCount++
            }
            elseif ($attribute.Oid.Value -eq "1.3.6.1.4.1.311.3.3.1") {
                $rfc3161Count++
                if ($attribute.Values.Count -ne 1) {
                    $singleValue = $false
                    $detail = "RFC3161 attribute has $($attribute.Values.Count) values"
                    continue
                }
                if ($signerCount -ne 1) {
                    continue
                }
                try {
                    $tokenBytes = [byte[]]$attribute.Values[0].RawData
                    $memory = [System.ReadOnlyMemory[byte]]::new($tokenBytes)
                    $token = [System.Security.Cryptography.Pkcs.Rfc3161TimestampToken]$null
                    $consumed = 0
                    if (-not [System.Security.Cryptography.Pkcs.Rfc3161TimestampToken]::TryDecode($memory, [ref]$token, [ref]$consumed)) {
                        throw "Rfc3161 timestamp token did not decode"
                    }
                    $tokenCms = $token.AsSignedCms()
                    $extraCandidates = [System.Security.Cryptography.X509Certificates.X509Certificate2Collection]::new()
                    foreach ($candidate in $tokenCms.Certificates) {
                        [void]$extraCandidates.Add($candidate)
                    }
                    $tsaSigner = [System.Security.Cryptography.X509Certificates.X509Certificate2]$null
                    if (-not $token.VerifySignatureForSignerInfo($signer, [ref]$tsaSigner, $extraCandidates)) {
                        throw "Rfc3161 timestamp token does not verify for the signer"
                    }
                    if ($null -eq $tsaSigner) {
                        throw "Rfc3161 timestamp token has no signer certificate"
                    }
                    $tokenBound = $true
                    if ($tsaSigner.Thumbprint -ceq $ExpectedTimeStamper.Thumbprint) {
                        $timestampMatchesWindows = $true
                    }
                    else {
                        $detail = "timestamp signer differs from the Windows verified timestamp certificate"
                    }
                    $chain = [System.Security.Cryptography.X509Certificates.X509Chain]::new()
                    $chain.ChainPolicy.RevocationMode = [System.Security.Cryptography.X509Certificates.X509RevocationMode]::Online
                    $chain.ChainPolicy.RevocationFlag = [System.Security.Cryptography.X509Certificates.X509RevocationFlag]::ExcludeRoot
                    $chain.ChainPolicy.VerificationFlags = [System.Security.Cryptography.X509Certificates.X509VerificationFlags]::NoFlag
                    $chain.ChainPolicy.UrlRetrievalTimeout = [TimeSpan]::FromSeconds(30)
                    foreach ($candidate in $extraCandidates) {
                        [void]$chain.ChainPolicy.ExtraStore.Add($candidate)
                    }
                    if ($chain.Build($tsaSigner)) {
                        $tokenTrusted = $true
                    }
                    else {
                        $detail = "timestamp signer chain did not validate: " + (($chain.ChainStatus | ForEach-Object { $_.Status }) -join ",")
                    }
                }
                catch {
                    $detail = $_.Exception.Message
                }
            }
        }
    }
    return [pscustomobject]@{
        signer_count = $signerCount
        signer_matches = $signerMatches
        rfc3161_count = $rfc3161Count
        single_value = $singleValue
        legacy_count = $legacyCount
        token_bound = $tokenBound
        timestamp_matches_windows = $timestampMatchesWindows
        token_trusted = $tokenTrusted
        detail = $detail
    }
}

function Get-WindowsVersionInfo {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $resolved = (Resolve-Path -LiteralPath $Path -ErrorAction Stop).Path
    $item = Get-Item -LiteralPath $resolved
    if (-not (Test-Path -LiteralPath $resolved -PathType Leaf) -or $item.Length -eq 0) {
        throw "Missing or empty Windows file: $Path"
    }
    $fileInfo = $item.VersionInfo
    return [ordered]@{
        product_name      = ([string]$fileInfo.ProductName).TrimEnd()
        product_version   = ([string]$fileInfo.ProductVersion).TrimEnd()
        original_filename = ([string]$fileInfo.OriginalFilename).TrimEnd()
    }
}

function Assert-WindowsVersionInfo {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,
        [Parameter(Mandatory = $true)]
        [ValidateSet("installed", "portable", "setup")]
        [string]$Artifact,
        [Parameter(Mandatory = $true)]
        [string]$Version
    )

    if ($Version -notmatch '^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z]+(?:\.[0-9A-Za-z]+)*)?$') {
        throw "Windows metadata verification requires a valid release version"
    }
    $info = Get-WindowsVersionInfo -Path $Path
    $expectedOriginal = if ($Artifact -ceq "setup") {
        "WorkTime-$Version-windows-x64-setup.exe"
    }
    else {
        "work-time.exe"
    }
    if ($info.product_name -cne "Work Time") {
        throw "VersionInfo ProductName mismatch: '$($info.product_name)'"
    }
    if ($info.product_version -cne $Version) {
        throw "VersionInfo ProductVersion mismatch: '$($info.product_version)' expected '$Version'"
    }
    if ($info.original_filename -cne $expectedOriginal) {
        throw "VersionInfo OriginalFilename mismatch: '$($info.original_filename)' expected '$expectedOriginal'"
    }
    return $info
}
