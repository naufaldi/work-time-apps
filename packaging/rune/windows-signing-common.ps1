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
        [byte[]]$Blob
    )

    try {
        Add-Type -AssemblyName System.Security.Cryptography.Pkcs -ErrorAction Stop
    }
    catch {
        Add-Type -AssemblyName System.Security -ErrorAction Stop
    }
    $der = Get-DerContent -Blob $Blob
    $cms = [System.Security.Cryptography.Pkcs.SignedCms]::new()
    $cms.Decode($der)
    $rfc3161Count = 0
    $legacyCount = 0
    $tokenValid = $false
    foreach ($signer in $cms.SignerInfos) {
        foreach ($attribute in $signer.UnsignedAttributes) {
            if ($attribute.Oid.Value -eq "1.3.6.1.4.1.311.3.3.1") {
                $rfc3161Count++
                try {
                    if ($attribute.Values.Count -gt 0) {
                        $tokenDer = Get-DerContent -Blob $attribute.Values[0].RawData
                        $tokenCms = [System.Security.Cryptography.Pkcs.SignedCms]::new()
                        $tokenCms.Decode($tokenDer)
                        $tokenCms.CheckSignature($true)
                        $tokenValid = $true
                    }
                }
                catch {
                    $tokenValid = $false
                }
            }
            elseif ($attribute.Oid.Value -eq "1.2.840.113549.1.9.6") {
                $legacyCount++
            }
        }
    }
    return [pscustomobject]@{
        signer_count = $cms.SignerInfos.Count
        rfc3161_count = $rfc3161Count
        legacy_count = $legacyCount
        token_valid = $tokenValid
    }
}
