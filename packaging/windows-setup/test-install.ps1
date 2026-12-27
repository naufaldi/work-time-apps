[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$SetupExe,
    [Parameter(Mandatory = $true)]
    [string]$PortableExe,
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [Parameter(Mandatory = $true)]
    [string]$EvidenceDir,
    [switch]$RequireGuiSubsystem
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "pe-subsystem.ps1")
Add-Type -AssemblyName System.Drawing

Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class SetupWin32 {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc proc, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr LoadLibraryExW(string path, IntPtr file, uint flags);
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr FindResourceW(IntPtr module, IntPtr name, IntPtr type);
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr LoadResource(IntPtr module, IntPtr res);
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr LockResource(IntPtr data);
    [DllImport("kernel32.dll", SetLastError = true)] static extern uint SizeofResource(IntPtr module, IntPtr res);
    [DllImport("kernel32.dll")] static extern bool FreeLibrary(IntPtr module);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    public static IntPtr FindWindowByClassAndTitle(string className, string title) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            if (!IsWindowVisible(h)) return true;
            StringBuilder titleBuf = new StringBuilder(512);
            GetWindowTextW(h, titleBuf, titleBuf.Capacity);
            StringBuilder classBuf = new StringBuilder(256);
            GetClassNameW(h, classBuf, classBuf.Capacity);
            if (classBuf.ToString() == className && titleBuf.ToString().IndexOf(title, StringComparison.OrdinalIgnoreCase) >= 0) {
                found = h;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static string ReadManifest(string path) {
        IntPtr module = LoadLibraryExW(path, IntPtr.Zero, 0x00000002);
        if (module == IntPtr.Zero) return "";
        try {
            IntPtr res = FindResourceW(module, (IntPtr)1, (IntPtr)24);
            if (res == IntPtr.Zero) return "";
            uint size = SizeofResource(module, res);
            IntPtr data = LoadResource(module, res);
            if (data == IntPtr.Zero || size == 0) return "";
            IntPtr ptr = LockResource(data);
            if (ptr == IntPtr.Zero) return "";
            byte[] bytes = new byte[(int)size];
            Marshal.Copy(ptr, bytes, 0, (int)size);
            return Encoding.UTF8.GetString(bytes).TrimStart('\uFEFF');
        }
        finally {
            FreeLibrary(module);
        }
    }
}
'@

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) {
        throw "Assertion failed: $Message"
    }
    Write-Output "ok: $Message"
}

function Assert-Equal {
    param([object]$Actual, [object]$Expected, [string]$Message)
    if ($Actual -ne $Expected) {
        throw "Assertion failed: $Message (expected '$Expected', got '$Actual')"
    }
    Write-Output "ok: $Message"
}

function Get-UninstallEntries {
    $paths = @(
        "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        "HKCU:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall",
        "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"
    )
    $entries = @()
    foreach ($path in $paths) {
        if (-not (Test-Path $path)) { continue }
        foreach ($key in @(Get-ChildItem $path -ErrorAction SilentlyContinue)) {
            $properties = Get-ItemProperty -LiteralPath $key.PSPath -ErrorAction SilentlyContinue
            if ($key.PSChildName -like "dev.naufaldi.worktime*" -or $properties.DisplayName -eq "Work Time") {
                $hive = if ($key.Name.StartsWith("HKEY_LOCAL_MACHINE")) { "HKLM" } else { "HKCU" }
                $entries += [pscustomobject]@{
                    Hive             = $hive
                    KeyName          = $key.PSChildName
                    DisplayName      = $properties.DisplayName
                    DisplayVersion   = $properties.DisplayVersion
                    UninstallString  = $properties.UninstallString
                    InstallLocation  = $properties.InstallLocation
                    DisplayIcon      = $properties.DisplayIcon
                }
            }
        }
    }
    return @($entries)
}

function Get-Shortcut {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Shortcut missing: $Path"
    }
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($Path)
    return [pscustomobject]@{
        Name             = [System.IO.Path]::GetFileNameWithoutExtension($Path)
        TargetPath       = $shortcut.TargetPath
        Arguments        = $shortcut.Arguments
        WorkingDirectory = $shortcut.WorkingDirectory
        IconLocation     = $shortcut.IconLocation
        Description      = $shortcut.Description
    }
}

function Wait-Until {
    param(
        [scriptblock]$Condition,
        [int]$TimeoutSeconds = 30,
        [string]$Description = "condition"
    )
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        if (& $Condition) { return $true }
        Start-Sleep -Milliseconds 250
    }
    throw "Timed out waiting for $Description"
}

function Wait-WorkTimeWindow {
    param(
        [string]$ExpectedPath,
        [int]$TimeoutSeconds = 30
    )
    $normalized = [System.IO.Path]::GetFullPath($ExpectedPath)
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        foreach ($candidate in @(Get-Process -Name "work-time" -ErrorAction SilentlyContinue)) {
            $candidatePath = $null
            try {
                $candidate.Refresh()
                $candidatePath = $candidate.Path
            }
            catch {
                continue
            }
            if ($candidatePath -and ([System.IO.Path]::GetFullPath($candidatePath) -ieq $normalized) -and $candidate.MainWindowTitle -eq "Work Time") {
                return $candidate
            }
        }
        Start-Sleep -Milliseconds 250
    }
    throw "Work Time window not found for $ExpectedPath"
}

function Stop-WorkTimeProcess {
    param($Process)
    if ($null -eq $Process) { return }
    try {
        $Process.Refresh()
        if (-not $Process.HasExited) {
            $Process.Kill()
            $Process.WaitForExit(10000) | Out-Null
        }
    }
    catch {
        try { Stop-Process -Id $Process.Id -Force -ErrorAction SilentlyContinue } catch {}
    }
}

function Invoke-WaitProcess {
    param(
        [string]$FilePath,
        [string]$Arguments,
        [int]$TimeoutSeconds = 120
    )
    $process = Start-Process -FilePath $FilePath -ArgumentList $Arguments -PassThru
    if (-not $process.WaitForExit($TimeoutSeconds * 1000)) {
        try { $process.Kill() } catch {}
        throw "Timed out running $FilePath"
    }
    return $process.ExitCode
}

function Save-FolderScreenshot {
    param(
        [string]$Folder,
        [string]$OutputPath
    )
    $leaf = Split-Path -Leaf $Folder
    $shellApp = New-Object -ComObject Shell.Application
    Start-Process -FilePath "explorer.exe" -ArgumentList "`"$Folder`"" | Out-Null
    $hwnd = [IntPtr]::Zero
    $deadline = (Get-Date).AddSeconds(30)
    $fallbackAt = (Get-Date).AddSeconds(12)
    while ((Get-Date) -lt $deadline) {
        foreach ($window in @($shellApp.Windows())) {
            try {
                $location = ([System.Uri]$window.LocationURL).LocalPath
                if ($location -and ($location.TrimEnd('\') -ieq $Folder.TrimEnd('\'))) {
                    $hwnd = [IntPtr]$window.HWND
                    break
                }
            }
            catch {}
        }
        if ($hwnd -eq [IntPtr]::Zero -and (Get-Date) -gt $fallbackAt) {
            $hwnd = [SetupWin32]::FindWindowByClassAndTitle("CabinetWClass", $leaf)
        }
        if ($hwnd -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 300
    }
    if ($hwnd -eq [IntPtr]::Zero) {
        throw "Explorer window not found for $Folder"
    }
    try {
        [SetupWin32]::ShowWindow($hwnd, 9) | Out-Null
        [SetupWin32]::SetForegroundWindow($hwnd) | Out-Null
        Start-Sleep -Milliseconds 3500
        Save-WindowScreenshot $hwnd $OutputPath
    }
    finally {
        [SetupWin32]::PostMessageW($hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
        Start-Sleep -Milliseconds 750
    }
}

function Save-WindowScreenshot($hwnd, $OutputPath) {
    $rect = New-Object "SetupWin32+RECT"
    [SetupWin32]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
    $width = [Math]::Max(1, $rect.Right - $rect.Left)
    $height = [Math]::Max(1, $rect.Bottom - $rect.Top)
    $saved = $false
    foreach ($flag in @(2, 0)) {
        $bitmap = New-Object System.Drawing.Bitmap($width, $height)
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        $dc = $graphics.GetHdc()
        try {
            $ok = [SetupWin32]::PrintWindow($hwnd, $dc, [uint32]$flag)
        }
        finally {
            $graphics.ReleaseHdc($dc)
            $graphics.Dispose()
        }
        if ($ok) {
            $colors = @{}
            for ($x = 0; $x -lt $width; $x += 40) {
                for ($y = 0; $y -lt $height; $y += 40) {
                    $colors[$bitmap.GetPixel($x, $y).ToArgb()] = $true
                }
            }
            if ($colors.Count -gt 1) {
                $bitmap.Save($OutputPath, [System.Drawing.Imaging.ImageFormat]::Png)
                $saved = $true
                $bitmap.Dispose()
                break
            }
        }
        $bitmap.Dispose()
        Start-Sleep -Milliseconds 500
    }
    if (-not $saved) {
        throw "Could not capture window for $OutputPath"
    }
}

$setupPath = (Resolve-Path -LiteralPath $SetupExe).Path
$portablePath = (Resolve-Path -LiteralPath $PortableExe).Path
$evidencePath = [System.IO.Path]::GetFullPath((Join-Path (Get-Location) $EvidenceDir))
New-Item -ItemType Directory -Force -Path $evidencePath | Out-Null

$programsDir = [Environment]::GetFolderPath([Environment+SpecialFolder]::Programs)
$groupName = "Work Time"
$groupDir = Join-Path $programsDir $groupName
$installDir = Join-Path $env:LOCALAPPDATA "Programs\Work Time"
$installedExe = Join-Path $installDir "work-time.exe"
$shortcutPath = Join-Path $groupDir "Work Time.lnk"
$uninstallShortcutPath = Join-Path $groupDir "Uninstall Work Time.lnk"
$uninstallerPath = Join-Path $installDir "unins000.exe"
$appDataDir = Join-Path $env:APPDATA "dev.naufaldi.worktime"
$sentinelId = [guid]::NewGuid().ToString("N")
$sentinelPath = Join-Path $appDataDir "uninstall-preserve-$sentinelId.txt"
$sentinelContent = "preserve Work Time app data across setup removal"
$appDataDirExisted = Test-Path -LiteralPath $appDataDir
$portableData = Join-Path $env:RUNNER_TEMP "work-time-portable-$sentinelId"
$installedData = Join-Path $env:RUNNER_TEMP "work-time-installed-$sentinelId"
$setupLog = Join-Path $evidencePath "setup-install.log"
$uninstallLog = Join-Path $evidencePath "setup-uninstall.log"
$runningProcesses = @()
$uninstallCompleted = $false
$installedByTest = $false
$stagingGroupCreated = $false
$originalDataDir = $env:WORK_TIME_DATA_DIR

try {
    Assert-True (-not (Test-Path -LiteralPath $installDir)) "default install directory starts absent: $installDir"
    Assert-True (-not (Test-Path -LiteralPath $groupDir)) "default Start menu group starts absent: $groupDir"
    $beforeEntries = @(Get-UninstallEntries)
    Assert-True ($beforeEntries.Count -eq 0) "no Work Time uninstall entry exists before setup"

    $portableHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $portablePath).Hash.ToLowerInvariant()
    $setupHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $setupPath).Hash.ToLowerInvariant()
    $portableSubsystem = Get-PeSubsystem -Path $portablePath
    if ($RequireGuiSubsystem) {
        Assert-Equal $portableSubsystem 2 "release executable is console-free Windows GUI (PE subsystem 2)"
    }

    $manifest = [SetupWin32]::ReadManifest($setupPath)
    Assert-True (-not [string]::IsNullOrWhiteSpace($manifest)) "setup executable embeds an application manifest"
    Assert-True ($manifest -match 'level\s*=\s*"asInvoker"') "setup manifest requests asInvoker (no elevation)"
    Assert-True ($manifest -notmatch 'requireAdministrator|highestAvailable') "setup manifest does not request administrator elevation"

    if (-not $appDataDirExisted) {
        New-Item -ItemType Directory -Force -Path $appDataDir | Out-Null
    }
    Set-Content -LiteralPath $sentinelPath -Value $sentinelContent -Encoding utf8

    New-Item -ItemType Directory -Force -Path $groupDir | Out-Null
    $stagingGroupCreated = $true
    Save-FolderScreenshot -Folder $groupDir -OutputPath (Join-Path $evidencePath "before-start-menu.png")
    if (@(Get-ChildItem -LiteralPath $groupDir -Force -ErrorAction SilentlyContinue).Count -ne 0) {
        throw "Before-capture staging folder was not empty: $groupDir"
    }
    Remove-Item -LiteralPath $groupDir -Force
    $stagingGroupCreated = $false
    Assert-True (-not (Test-Path -LiteralPath $groupDir)) "before-capture staging folder removed"

    $env:WORK_TIME_DATA_DIR = $portableData
    $portableProcess = Start-Process -FilePath $portablePath -PassThru
    $runningProcesses += $portableProcess
    $portableRunning = Wait-WorkTimeWindow -ExpectedPath $portablePath
    if ($portableRunning.Id -ne $portableProcess.Id) {
        $runningProcesses += $portableRunning
    }
    $portableProfile = Join-Path $portableData "profiles\local\work-time.db"
    Wait-Until -Condition { Test-Path -LiteralPath $portableProfile } -TimeoutSeconds 20 -Description "portable profile database" | Out-Null
    Stop-WorkTimeProcess $portableProcess
    Stop-WorkTimeProcess $portableRunning
    Assert-True (-not (Test-Path -LiteralPath $installDir)) "launching portable exe does not create an installed copy"
    Assert-True (-not (Test-Path -LiteralPath $groupDir)) "launching portable exe does not create a Start menu entry"
    Assert-True ((@(Get-UninstallEntries)).Count -eq 0) "launching portable exe does not create an uninstall entry"

    $installArgs = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /DIR=`"$installDir`" /GROUP=`"$groupName`" /LOG=`"$setupLog`""
    $installExit = Invoke-WaitProcess -FilePath $setupPath -Arguments $installArgs
    Assert-Equal $installExit 0 "setup exits successfully"
    $installedByTest = $true
    Assert-True (Test-Path -LiteralPath $setupLog -PathType Leaf) "setup install log written"
    Assert-True (Test-Path -LiteralPath $installedExe -PathType Leaf) "installed Work Time executable exists at default per-user path"
    $installedHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $installedExe).Hash.ToLowerInvariant()
    Assert-Equal $installedHash $portableHash "installed executable is byte-identical to the portable executable"
    Assert-True ((Get-Item -LiteralPath $installedExe).Length -gt 0) "installed executable is non-empty"

    $requiredNotices = @(
        "LICENSE",
        "FONT-LICENSES.txt",
        "RUNE-LICENSE.txt",
        "RUNE-THIRD-PARTY-NOTICES.md",
        "THIRD-PARTY-NOTICES.md",
        "THIRD-PARTY-LICENSES\README.md"
    )
    foreach ($relative in $requiredNotices) {
        $notice = Join-Path $installDir "LICENSES\$relative"
        Assert-True ((Test-Path -LiteralPath $notice -PathType Leaf) -and ((Get-Item -LiteralPath $notice).Length -gt 0)) "installed notice present: $relative"
    }
    $noticeCount = @(Get-ChildItem -LiteralPath (Join-Path $installDir "LICENSES") -Recurse -File).Count

    Assert-True (Test-Path -LiteralPath $shortcutPath -PathType Leaf) "Start menu shortcut exists: $shortcutPath"
    $shortcut = Get-Shortcut -Path $shortcutPath
    Assert-Equal $shortcut.Name "Work Time" "shortcut is named Work Time"
    Assert-Equal $shortcut.TargetPath $installedExe "shortcut targets the stable installed executable"
    Assert-Equal $shortcut.WorkingDirectory $installDir "shortcut working directory is the install directory"
    Assert-True ($shortcut.IconLocation -like "$installedExe,*") "shortcut icon comes from the installed executable"
    Assert-True (Test-Path -LiteralPath $uninstallShortcutPath -PathType Leaf) "Start menu uninstall shortcut exists"
    $uninstallShortcut = Get-Shortcut -Path $uninstallShortcutPath
    Assert-Equal $uninstallShortcut.TargetPath $uninstallerPath "uninstall shortcut targets the installed uninstaller"

    $afterEntries = @(Get-UninstallEntries)
    $hkcuEntries = @($afterEntries | Where-Object Hive -eq "HKCU")
    $hklmEntries = @($afterEntries | Where-Object Hive -eq "HKLM")
    Assert-Equal $hkcuEntries.Count 1 "one per-user uninstall entry exists after setup"
    Assert-Equal $hklmEntries.Count 0 "setup creates no machine-wide uninstall entry"
    $entry = $hkcuEntries[0]
    Assert-Equal $entry.DisplayName "Work Time" "uninstall entry display name is Work Time"
    Assert-Equal $entry.DisplayVersion $Version "uninstall entry displays the release version"
    Assert-True ($entry.UninstallString -like "*$uninstallerPath*") "uninstall entry points at the installed uninstaller"
    Assert-True ($entry.InstallLocation -and ($entry.InstallLocation.TrimEnd('\') -ieq $installDir)) "uninstall entry install location is the install directory"
    Assert-True (Test-Path -LiteralPath $uninstallerPath -PathType Leaf) "installed uninstaller exists"

    Save-FolderScreenshot -Folder $groupDir -OutputPath (Join-Path $evidencePath "after-start-menu.png")

    $env:WORK_TIME_DATA_DIR = $installedData
    Start-Process -FilePath $shortcutPath | Out-Null
    $installedProcess = Wait-WorkTimeWindow -ExpectedPath $installedExe
    $runningProcesses += $installedProcess
    $installedProfile = Join-Path $installedData "profiles\local\work-time.db"
    Wait-Until -Condition { Test-Path -LiteralPath $installedProfile } -TimeoutSeconds 20 -Description "installed profile database" | Out-Null
    Stop-WorkTimeProcess $installedProcess

    $uninstallArgs = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /LOG=`"$uninstallLog`""
    $uninstallExit = Invoke-WaitProcess -FilePath $uninstallerPath -Arguments $uninstallArgs
    Assert-Equal $uninstallExit 0 "uninstaller exits successfully"
    Wait-Until -Condition {
        (-not (Test-Path -LiteralPath $installDir)) -and
        (-not (Test-Path -LiteralPath $shortcutPath)) -and
        ((@(Get-UninstallEntries | Where-Object Hive -eq "HKCU")).Count -eq 0)
    } -TimeoutSeconds 45 -Description "Work Time removal" | Out-Null
    $uninstallCompleted = $true
    Assert-True (-not (Test-Path -LiteralPath $installDir)) "uninstall removes the install directory"
    Assert-True (-not (Test-Path -LiteralPath $shortcutPath)) "uninstall removes the Start menu shortcut"
    Assert-True (-not (Test-Path -LiteralPath $uninstallShortcutPath)) "uninstall removes the Start menu uninstall shortcut"
    Assert-True (-not (Test-Path -LiteralPath $groupDir)) "uninstall removes the Start menu group folder"
    Assert-True ((@(Get-UninstallEntries)).Count -eq 0) "uninstall removes the per-user uninstall entry"
    Assert-True (Test-Path -LiteralPath $sentinelPath -PathType Leaf) "uninstall preserves the app data sentinel"
    Assert-Equal ((Get-Content -LiteralPath $sentinelPath -Raw).Trim()) $sentinelContent "app data sentinel content is unchanged"
    Assert-True (Test-Path -LiteralPath $installedProfile -PathType Leaf) "uninstall preserves external Work Time data"

    if ($env:GITHUB_ACTIONS -eq "true") {
        & "$PSScriptRoot/test-running.ps1"
    }

    if ($env:GITHUB_ACTIONS -eq "true" -and (Test-Path "setup-baseline/packaging/windows-setup/build.ps1")) {
        & "$PSScriptRoot/test-finish.ps1"
    }

    $evidence = [ordered]@{
        checked_at             = (Get-Date).ToUniversalTime().ToString("o")
        runner_os              = [System.Environment]::OSVersion.VersionString
        version                = $Version
        setup_exe              = $setupPath
        setup_exe_sha256       = $setupHash
        portable_exe           = $portablePath
        portable_exe_sha256    = $portableHash
        install_dir            = $installDir
        start_menu_shortcut    = $shortcutPath
        before_state           = [ordered]@{
            install_dir_absent = $true
            group_dir_absent   = $true
            uninstall_entries  = 0
            before_screenshot  = "before-start-menu.png (empty Work Time group folder staged only for capture, then removed before setup)"
        }
        setup_manifest         = [ordered]@{
            as_invoker        = $true
            admin_elevation   = $false
        }
        portable_launch        = [ordered]@{
            window_title      = "Work Time"
            process_path      = $portablePath
            profile_created   = $true
            no_silent_install = $true
        }
        install                = [ordered]@{
            exit_code              = $installExit
            executable_sha256_match = $true
            license_notice_files   = $noticeCount
            shortcut_name          = $shortcut.Name
            shortcut_target        = $shortcut.TargetPath
            shortcut_working_dir   = $shortcut.WorkingDirectory
            shortcut_icon          = $shortcut.IconLocation
            uninstall_shortcut     = $uninstallShortcutPath
            uninstall_entry_hive   = "HKCU"
            uninstall_display_name = $entry.DisplayName
            uninstall_version      = $entry.DisplayVersion
            uninstall_string       = $entry.UninstallString
            hklm_uninstall_entries = 0
            after_screenshot       = "after-start-menu.png"
        }
        shortcut_launch        = [ordered]@{
            window_title    = "Work Time"
            process_path    = $installedExe
            profile_created = $true
        }
        uninstall              = [ordered]@{
            exit_code             = $uninstallExit
            install_dir_removed   = $true
            shortcuts_removed     = $true
            group_dir_removed     = $true
            uninstall_entry_removed = $true
            app_data_sentinel     = $true
            external_data_preserved = $true
        }
        pe_subsystem           = $portableSubsystem
        console_free           = ($portableSubsystem -eq 2)
        interactive_start_search = "not verified on hosted runner; shortcut exists in per-user Start Menu Programs and launches the installed app"
    }
    $evidenceFile = Join-Path $evidencePath "evidence.json"
    $evidence | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $evidenceFile -Encoding utf8
    Write-Output "evidence=$evidenceFile"
}
finally {
    foreach ($process in $runningProcesses) {
        Stop-WorkTimeProcess $process
    }
    if ($installedByTest -and -not $uninstallCompleted) {
        if (Test-Path -LiteralPath $uninstallerPath -PathType Leaf) {
            try {
                Invoke-WaitProcess -FilePath $uninstallerPath -Arguments "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART" -TimeoutSeconds 60 | Out-Null
                Start-Sleep -Seconds 2
            }
            catch {}
        }
    }
    if ($stagingGroupCreated -and (Test-Path -LiteralPath $groupDir)) {
        if (-not (Test-Path -LiteralPath $shortcutPath) -and -not (Test-Path -LiteralPath $uninstallShortcutPath) -and (@(Get-ChildItem -LiteralPath $groupDir -Force -ErrorAction SilentlyContinue).Count -eq 0)) {
            try { Remove-Item -LiteralPath $groupDir -Force -ErrorAction SilentlyContinue } catch {}
        }
    }
    if (Test-Path -LiteralPath $sentinelPath) {
        Remove-Item -LiteralPath $sentinelPath -Force -ErrorAction SilentlyContinue
    }
    if (-not $appDataDirExisted -and (Test-Path -LiteralPath $appDataDir)) {
        if (@(Get-ChildItem -LiteralPath $appDataDir -Force -ErrorAction SilentlyContinue).Count -eq 0) {
            Remove-Item -LiteralPath $appDataDir -Force -ErrorAction SilentlyContinue
        }
    }
    if ($null -eq $originalDataDir) {
        Remove-Item Env:WORK_TIME_DATA_DIR -ErrorAction SilentlyContinue
    }
    else {
        $env:WORK_TIME_DATA_DIR = $originalDataDir
    }
}
