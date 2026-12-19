param([string]$Exe, [string]$Zip)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class NativeIcon {
    [DllImport("user32.dll")]
    public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr slot, IntPtr dpi);
    [DllImport("shell32.dll", CharSet=CharSet.Unicode, ExactSpelling=true)]
    public static extern uint ExtractIconExW(string path, int index, out IntPtr large, out IntPtr small, uint count);
    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
}
'@

$root = Join-Path $env:RUNNER_TEMP "work-time-icon"
New-Item -ItemType Directory -Force $root | Out-Null
$standalone = Join-Path $root "Work Time.exe"
Copy-Item $Exe $standalone
Expand-Archive -LiteralPath $Zip -DestinationPath $root -Force
$portable = Join-Path $root "work-time-windows-x86_64/work-time.exe"
if ((Get-FileHash $standalone).Hash -ne (Get-FileHash $portable).Hash) {
    throw "Portable and standalone executables differ"
}

foreach ($path in $standalone, $portable) {
    $env:WORK_TIME_DATA_DIR = Join-Path $root ([guid]::NewGuid().ToString())
    $app = Start-Process -FilePath $path -WorkingDirectory $root -PassThru
    try {
        for ($i = 0; $i -lt 100 -and !$app.HasExited; $i++) {
            $app.Refresh()
            if ($app.MainWindowTitle -eq "Work Time") { break }
            Start-Sleep -Milliseconds 200
        }
        if ($app.MainWindowTitle -ne "Work Time") { throw "Work Time window not found" }
        $window = $app.MainWindowHandle
        Start-Sleep -Seconds 2
        $image = [Drawing.Bitmap]::new(180, 38)
        $graphics = [Drawing.Graphics]::FromImage($image)
        $dc = $graphics.GetHdc()
        [NativeIcon]::PrintWindow($window, $dc, 2)
        $graphics.ReleaseHdc($dc)
        $graphics.Dispose()
        $image.Save("$PWD/rune-bundle-out/title.png", [Drawing.Imaging.ImageFormat]::Png)
        $image.Dispose()

        $large = $small = [IntPtr]::Zero
        $count = [NativeIcon]::ExtractIconExW($path, 0, [ref]$large, [ref]$small, 1)
        $caption = [NativeIcon]::SendMessageW($window, 0x7F, 0, 0)
        $taskbar = [NativeIcon]::SendMessageW($window, 0x7F, 1, 0)
        Write-Output "${path}: extracted=$count caption=$caption taskbar=$taskbar"
        if (!$count -or $caption -eq [IntPtr]::Zero -or $taskbar -eq [IntPtr]::Zero) {
            throw "Missing Work Time icon"
        }
        foreach ($handle in $large, $small, $caption, $taskbar) {
            $bitmap = [Drawing.Icon]::FromHandle($handle).ToBitmap()
            $middle = $bitmap.Width / 2
            $yellow = $bitmap.GetPixel($bitmap.Width * 10 / 32, $middle)
            $tomato = $bitmap.GetPixel($bitmap.Width * 12 / 32, $middle)
            $bitmap.Dispose()
            if ($yellow.R -lt 220 -or $yellow.G -lt 170 -or $yellow.B -gt 120 -or
                $tomato.R -lt 200 -or $tomato.G -gt 140 -or $tomato.B -gt 110) {
                throw "Expected Work Time's yellow ring and tomato center: $yellow $tomato"
            }
        }
    } finally {
        if (!$app.HasExited) { $app.Kill(); $app.WaitForExit() }
    }
}
