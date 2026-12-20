param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$OutputFile
)

$ErrorActionPreference = "Stop"
$exe = (Resolve-Path -LiteralPath $Exe).Path

Add-Type @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

public static class WorkTimeNoHandleLauncher {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct STARTUPINFO {
        public int cb;
        public IntPtr lpReserved;
        public IntPtr lpDesktop;
        public IntPtr lpTitle;
        public int dwX;
        public int dwY;
        public int dwXSize;
        public int dwYSize;
        public int dwXCountChars;
        public int dwYCountChars;
        public int dwFillAttribute;
        public uint dwFlags;
        public ushort wShowWindow;
        public ushort cbReserved2;
        public IntPtr lpReserved2;
        public IntPtr hStdInput;
        public IntPtr hStdOutput;
        public IntPtr hStdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct PROCESS_INFORMATION {
        public IntPtr hProcess;
        public IntPtr hThread;
        public uint dwProcessId;
        public uint dwThreadId;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool CreateProcessW(
        string lpApplicationName,
        StringBuilder lpCommandLine,
        IntPtr lpProcessAttributes,
        IntPtr lpThreadAttributes,
        bool bInheritHandles,
        uint dwCreationFlags,
        IntPtr lpEnvironment,
        string lpCurrentDirectory,
        ref STARTUPINFO lpStartupInfo,
        out PROCESS_INFORMATION lpProcessInformation);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern uint WaitForSingleObject(IntPtr hHandle, uint dwMilliseconds);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetExitCodeProcess(IntPtr hProcess, out uint lpExitCode);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool CloseHandle(IntPtr hObject);

    public static PROCESS_INFORMATION Start(string exe, string arguments, string cwd) {
        STARTUPINFO startup = new STARTUPINFO();
        startup.cb = Marshal.SizeOf(typeof(STARTUPINFO));
        PROCESS_INFORMATION info;
        StringBuilder command = new StringBuilder("\"" + exe + "\"");
        if (arguments.Length > 0) {
            command.Append(" ").Append(arguments);
        }
        if (!CreateProcessW(exe, command, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, cwd, ref startup, out info)) {
            throw new Win32Exception(Marshal.GetLastWin32Error(), "CreateProcessW failed");
        }
        return info;
    }
}
'@

function Start-WithoutHandles {
    param([string]$Arguments = "")
    $info = [WorkTimeNoHandleLauncher]::Start($exe, $Arguments, (Get-Location).Path)
    [WorkTimeNoHandleLauncher]::CloseHandle($info.hThread) | Out-Null
    return $info
}

$licenses = Start-WithoutHandles -Arguments "--licenses"
try {
    $wait = [WorkTimeNoHandleLauncher]::WaitForSingleObject($licenses.hProcess, 30000)
    if ($wait -ne 0) { throw "work-time --licenses did not exit within 30s without inherited handles" }
    $code = [uint32]0
    if (-not [WorkTimeNoHandleLauncher]::GetExitCodeProcess($licenses.hProcess, [ref]$code)) {
        throw "work-time --licenses exit code unavailable"
    }
    if ($code -ne 0) { throw "work-time --licenses exited $code without inherited handles" }
} finally {
    [WorkTimeNoHandleLauncher]::CloseHandle($licenses.hProcess) | Out-Null
}
Write-Output "licenses_no_handles_exit=0"

$data = Join-Path $env:RUNNER_TEMP ("work-time-launch-" + [guid]::NewGuid().ToString())
$env:WORK_TIME_DATA_DIR = $data
$env:RUNE_GPU_LOG = "1"
$app = Start-WithoutHandles
$appPid = [int]$app.dwProcessId
try {
    $deadline = (Get-Date).AddSeconds(60)
    $title = $null
    $db = $false
    while ((Get-Date) -lt $deadline) {
        if ([WorkTimeNoHandleLauncher]::WaitForSingleObject($app.hProcess, 0) -eq 0) {
            $code = [uint32]0
            [void][WorkTimeNoHandleLauncher]::GetExitCodeProcess($app.hProcess, [ref]$code)
            throw "work-time exited early without inherited handles (exit $code)"
        }
        $process = [System.Diagnostics.Process]::GetProcessById($appPid)
        $process.Refresh()
        if ($process.MainWindowTitle -eq "Work Time") { $title = $process.MainWindowTitle }
        $db = Test-Path (Join-Path $data "profiles/local/work-time.db")
        if ($title -and $db) { break }
        Start-Sleep -Milliseconds 250
    }
    if ($title -ne "Work Time") { throw "Work Time window not found without inherited handles" }
    if (-not $db) { throw "profile database was not created without inherited handles" }
    Start-Sleep -Seconds 2
    if ([WorkTimeNoHandleLauncher]::WaitForSingleObject($app.hProcess, 0) -eq 0) {
        $code = [uint32]0
        [void][WorkTimeNoHandleLauncher]::GetExitCodeProcess($app.hProcess, [ref]$code)
        throw "work-time exited after opening its window (exit $code)"
    }
    $line = "alive=True profile_db=True window=Work Time no_inherited_handles=True gpu_log=1 data_dir=$data"
    Set-Content -Path $OutputFile -Value $line
    Write-Output $line
} finally {
    try {
        $process = [System.Diagnostics.Process]::GetProcessById($appPid)
        if (-not $process.HasExited) { $process.Kill(); $process.WaitForExit(5000) | Out-Null }
    } catch {}
    [WorkTimeNoHandleLauncher]::CloseHandle($app.hProcess) | Out-Null
}
