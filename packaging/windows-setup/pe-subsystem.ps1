function Get-PeSubsystem {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $resolved = (Resolve-Path -LiteralPath $Path).Path
    $stream = [System.IO.File]::OpenRead($resolved)
    try {
        $reader = [System.IO.BinaryReader]::new($stream)
        if ($reader.ReadUInt16() -ne 0x5A4D) {
            throw "Not a PE executable: $resolved"
        }
        $stream.Position = 0x3C
        $peOffset = $reader.ReadInt32()
        $stream.Position = $peOffset
        if ($reader.ReadUInt32() -ne 0x00004550) {
            throw "Invalid PE signature: $resolved"
        }
        $stream.Position = $peOffset + 24
        if ($reader.ReadUInt16() -ne 0x20B) {
            throw "Expected a PE32+ executable: $resolved"
        }
        $stream.Position = $peOffset + 24 + 68
        return [int]$reader.ReadUInt16()
    }
    finally {
        $stream.Dispose()
    }
}
