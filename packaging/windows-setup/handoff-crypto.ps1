function ConvertTo-HexLower {
    param([byte[]]$Bytes)
    return ([System.BitConverter]::ToString($Bytes)).Replace("-", "").ToLowerInvariant()
}

function Get-Sha256Hex {
    param([byte[]]$Bytes)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        return ConvertTo-HexLower $sha.ComputeHash($Bytes)
    }
    finally {
        $sha.Dispose()
    }
}

function New-HandoffKeyPair {
    $rsa = [System.Security.Cryptography.RSA]::Create(3072)
    try {
        return [pscustomobject]@{
            PublicKeyPem  = $rsa.ExportSubjectPublicKeyInfoPem()
            PrivateKeyPem = $rsa.ExportPkcs8PrivateKeyPem()
        }
    }
    finally {
        $rsa.Dispose()
    }
}

function Protect-HandoffFile {
    param(
        [Parameter(Mandatory = $true)]
        [string]$InputPath,
        [Parameter(Mandatory = $true)]
        [string]$OutputDir,
        [Parameter(Mandatory = $true)]
        [string]$PublicKeyPem,
        [Parameter(Mandatory = $true)]
        [string]$Version
    )

    $resolvedInput = (Resolve-Path -LiteralPath $InputPath).Path
    $plain = [System.IO.File]::ReadAllBytes($resolvedInput)
    $leaf = [System.IO.Path]::GetFileName($resolvedInput)
    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

    $aes = [System.Security.Cryptography.Aes]::Create()
    try {
        $aes.KeySize = 256
        $aes.Mode = [System.Security.Cryptography.CipherMode]::CBC
        $aes.Padding = [System.Security.Cryptography.PaddingMode]::PKCS7
        $aes.GenerateKey()
        $aes.GenerateIV()
        $key = [byte[]]$aes.Key.Clone()
        $iv = [byte[]]$aes.IV.Clone()
        $encryptor = $aes.CreateEncryptor($key, $iv)
        try {
            $cipher = $encryptor.TransformFinalBlock($plain, 0, $plain.Length)
        }
        finally {
            $encryptor.Dispose()
        }
    }
    finally {
        $aes.Dispose()
    }

    $macKey = New-Object byte[] 32
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    try {
        $rng.GetBytes($macKey)
    }
    finally {
        $rng.Dispose()
    }
    $hmacInput = New-Object byte[] ($iv.Length + $cipher.Length)
    [System.Array]::Copy($iv, 0, $hmacInput, 0, $iv.Length)
    [System.Array]::Copy($cipher, 0, $hmacInput, $iv.Length, $cipher.Length)
    $hmac = [System.Security.Cryptography.HMACSHA256]::new($macKey)
    try {
        $mac = $hmac.ComputeHash($hmacInput)
    }
    finally {
        $hmac.Dispose()
    }

    $wrappedKeys = New-Object byte[] 64
    [System.Array]::Copy($key, 0, $wrappedKeys, 0, 32)
    [System.Array]::Copy($macKey, 0, $wrappedKeys, 32, 32)
    $rsa = [System.Security.Cryptography.RSA]::Create()
    try {
        $rsa.ImportFromPem($PublicKeyPem)
        $wrapped = $rsa.Encrypt($wrappedKeys, [System.Security.Cryptography.RSAEncryptionPadding]::OaepSHA256)
    }
    finally {
        $rsa.Dispose()
    }

    $cipherName = "$leaf.enc"
    $cipherPath = Join-Path $OutputDir $cipherName
    $envelopePath = Join-Path $OutputDir "$leaf.handoff.json"
    [System.IO.File]::WriteAllBytes($cipherPath, $cipher)
    $cipherSha = Get-Sha256Hex $cipher
    $plainSha = Get-Sha256Hex $plain
    $envelope = [ordered]@{
        format             = "work-time-setup-handoff-v1"
        algorithm          = "RSA-OAEP-SHA256+AES-256-CBC-PKCS7+HMAC-SHA256"
        version            = $Version
        filename           = $leaf
        ciphertext_file    = $cipherName
        wrapped_keys       = [System.Convert]::ToBase64String($wrapped)
        iv                 = [System.Convert]::ToBase64String($iv)
        mac                = ConvertTo-HexLower $mac
        ciphertext_sha256  = $cipherSha
        plaintext_sha256   = $plainSha
        created_at_utc     = (Get-Date).ToUniversalTime().ToString("o")
    }
    $envelope | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $envelopePath -Encoding utf8
    return [pscustomobject]@{
        EnvelopePath       = $envelopePath
        CiphertextPath     = $cipherPath
        CiphertextSha256   = $cipherSha
        PlaintextSha256    = $plainSha
    }
}

function Unprotect-HandoffFile {
    param(
        [Parameter(Mandatory = $true)]
        [string]$EnvelopePath,
        [Parameter(Mandatory = $true)]
        [string]$OutputPath,
        [Parameter(Mandatory = $true)]
        [string]$PrivateKeyPem
    )

    $resolvedEnvelope = (Resolve-Path -LiteralPath $EnvelopePath).Path
    $envelope = Get-Content -LiteralPath $resolvedEnvelope -Raw | ConvertFrom-Json
    if ($envelope.format -ne "work-time-setup-handoff-v1") {
        throw "Unsupported handoff envelope format"
    }
    $cipherPath = Join-Path (Split-Path -Parent $resolvedEnvelope) $envelope.ciphertext_file
    $cipher = [System.IO.File]::ReadAllBytes($cipherPath)
    if ((Get-Sha256Hex $cipher) -ne $envelope.ciphertext_sha256) {
        throw "Ciphertext digest mismatch"
    }
    $iv = [System.Convert]::FromBase64String($envelope.iv)
    $rsa = [System.Security.Cryptography.RSA]::Create()
    try {
        $rsa.ImportFromPem($PrivateKeyPem)
        $wrappedKeys = $rsa.Decrypt([System.Convert]::FromBase64String($envelope.wrapped_keys), [System.Security.Cryptography.RSAEncryptionPadding]::OaepSHA256)
    }
    finally {
        $rsa.Dispose()
    }
    if ($wrappedKeys.Length -ne 64) {
        throw "Unexpected wrapped key length"
    }
    $key = [byte[]]$wrappedKeys[0..31]
    $macKey = [byte[]]$wrappedKeys[32..63]
    $hmacInput = New-Object byte[] ($iv.Length + $cipher.Length)
    [System.Array]::Copy($iv, 0, $hmacInput, 0, $iv.Length)
    [System.Array]::Copy($cipher, 0, $hmacInput, $iv.Length, $cipher.Length)
    $hmac = [System.Security.Cryptography.HMACSHA256]::new($macKey)
    try {
        $expectedMac = $hmac.ComputeHash($hmacInput)
    }
    finally {
        $hmac.Dispose()
    }
    $actualMac = [System.Convert]::FromHexString($envelope.mac)
    if ($expectedMac.Length -ne $actualMac.Length) {
        throw "Ciphertext authentication failed"
    }
    $macDiff = 0
    for ($i = 0; $i -lt $expectedMac.Length; $i++) {
        $macDiff = $macDiff -bor ($expectedMac[$i] -bxor $actualMac[$i])
    }
    if ($macDiff -ne 0) {
        throw "Ciphertext authentication failed"
    }
    $aes = [System.Security.Cryptography.Aes]::Create()
    try {
        $aes.KeySize = 256
        $aes.Mode = [System.Security.Cryptography.CipherMode]::CBC
        $aes.Padding = [System.Security.Cryptography.PaddingMode]::PKCS7
        $decryptor = $aes.CreateDecryptor($key, $iv)
        try {
            $plain = $decryptor.TransformFinalBlock($cipher, 0, $cipher.Length)
        }
        finally {
            $decryptor.Dispose()
        }
    }
    finally {
        $aes.Dispose()
    }
    $plainSha = Get-Sha256Hex $plain
    if ($plainSha -ne $envelope.plaintext_sha256) {
        throw "Plaintext digest mismatch"
    }
    $outDir = Split-Path -Parent $OutputPath
    if ($outDir) { New-Item -ItemType Directory -Force -Path $outDir | Out-Null }
    [System.IO.File]::WriteAllBytes($OutputPath, $plain)
    return $plainSha
}
