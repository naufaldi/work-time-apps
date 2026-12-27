# Setup while Work Time is open, in the tray and quit from the tray.
if ($env:GITHUB_ACTIONS -ne "true" -or -not $setupPath) {
    throw "Run only from test-install.ps1 in the disposable Windows setup job"
}

. (Join-Path $PSScriptRoot "wizard-ui.ps1")
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class RunningUI {
    delegate bool Visit(IntPtr window, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumWindows(Visit callback, IntPtr param);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr window, StringBuilder text, int max);
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr window, int message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetMenuStringW(IntPtr menu, int item, StringBuilder text, int max, int flags);
    public static string LastMenuItem(IntPtr window) {
        var menu = SendMessageW(window, 0x01E1, IntPtr.Zero, IntPtr.Zero);
        var text = new StringBuilder(256);
        GetMenuStringW(menu, GetMenuItemCount(menu) - 1, text, text.Capacity, 0x0400);
        return text.ToString();
    }
    public static IntPtr Find(int[] processes, string name, bool visible) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((window, unused) => {
            GetWindowThreadProcessId(window, out int process);
            var text = new StringBuilder(256);
            GetClassNameW(window, text, text.Capacity);
            if (Array.IndexOf(processes, process) < 0 || text.ToString() != name || (visible && !IsWindowVisible(window))) return true;
            found = window;
            return false;
        }, IntPtr.Zero);
        return found;
    }
}
'@

$none = [IntPtr]::Zero
$data = Join-Path $env:RUNNER_TEMP "work-time-running-$sentinelId"
$database = Join-Path $data "profiles\local\work-time.db"
$startupLink = Join-Path ([Environment]::GetFolderPath("Startup")) "Work Time.lnk"
$wizardLog = Join-Path $evidencePath "running-wizard.log"

function Get-Installed { @(Get-Process -Name work-time -ErrorAction SilentlyContinue | Where-Object Path -eq $installedExe) }
function Get-SetupIds { @(Get-Process | Where-Object ProcessName -like "WorkTime-*-setup*" | ForEach-Object Id) }
function Get-Dialog { [RunningUI]::Find([int[]](Get-SetupIds), "#32770", $true) }
function Get-Wizard { [RunningUI]::Find([int[]](Get-SetupIds), "TWizardForm", $true) }
function Get-Elements($Window) {
    [Windows.Automation.AutomationElement]::FromHandle($Window).FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
}
function Get-Text($Window) { (@(Get-Elements $Window | ForEach-Object { $_.Current.Name }) | Where-Object { $_ }) -join "`n" }
function Wait-Element($Window, [string]$Name, $Type = [Windows.Automation.ControlType]::Button) {
    $deadline = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $deadline) {
        try {
            $found = Get-Elements $Window | Where-Object { $_.Current.Name -eq $Name -and $_.Current.IsEnabled -and $_.Current.ControlType -eq $Type } | Select-Object -First 1
            if ($found) { return $found }
        }
        catch {}
        Start-Sleep -Milliseconds 250
    }
    Write-Host (Get-Text $Window)
    throw "Not on screen: $Name"
}
function Invoke-Button($Window, [string]$Name) {
    (Wait-Element $Window $Name).GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    Write-Host "Pressed: $Name"
}
function Invoke-Dialog([string]$Name) {
    $button = [FinishUI]::Find((Get-Dialog), $Name)
    if ($button -eq $none) { throw "Not in the dialog: $Name" }
    [SetupWin32]::PostMessageW($button, 0x00F5, $none, $none) | Out-Null
    Write-Host "Pressed: $Name"
}
function Get-Rows([string]$Query) {
    $rows = python -c "import sqlite3,sys; print('|'.join(' '.join(map(str, r)) for r in sqlite3.connect(sys.argv[1]).execute(sys.argv[2])))" $database $Query
    if ($LASTEXITCODE -ne 0) { throw "Cannot read $database" }
    return $rows
}
function Get-Focus { Get-Rows "select id, outcome, started_at, ended_at from sessions order by started_at" }
function Get-Todos { Get-Rows "select title from tasks order by title" }
function Get-Files {
    (Get-ChildItem -LiteralPath $installDir -Recurse -File | Sort-Object FullName | ForEach-Object {
        "$($_.FullName) $($_.CreationTimeUtc.Ticks) $((Get-FileHash -LiteralPath $_.FullName).Hash)"
    }) -join "`n"
}
function Assert-Untouched([string]$When) {
    Assert-True ((Get-Files) -ceq $files) "$When, no installed file changed"
    $running = Get-Installed
    Assert-Equal $running.Count 1 "$When, running copies"
    Assert-Equal $running[0].Id $app.Id "$When, the same process is running"
}

function Save-Setup([string]$Name) {
    $dialog = Get-Dialog
    [SetupWin32]::SetForegroundWindow($dialog) | Out-Null
    Start-Sleep -Milliseconds 700
    $a = New-Object "SetupWin32+RECT"
    $b = New-Object "SetupWin32+RECT"
    [SetupWin32]::GetWindowRect((Get-Wizard), [ref]$a) | Out-Null
    [SetupWin32]::GetWindowRect($dialog, [ref]$b) | Out-Null
    # Without the invisible window border, which would show the desktop behind.
    $left = [Math]::Max(0, [Math]::Min($a.Left, $b.Left) + 8); $top = [Math]::Max(0, [Math]::Min($a.Top, $b.Top) + 1)
    $picture = [Drawing.Bitmap]::new([Math]::Max($a.Right, $b.Right) - 8 - $left, [Math]::Max($a.Bottom, $b.Bottom) - 8 - $top)
    $graphics = [Drawing.Graphics]::FromImage($picture)
    $graphics.CopyFromScreen($left, $top, 0, 0, $picture.Size)
    $picture.Save((Join-Path $evidencePath "$Name.png"))
    $graphics.Dispose(); $picture.Dispose()
}

# Presses through the wizard and stops at the first dialog or at Finish.
function Start-Wizard {
    $script:setup = Start-Process $setupPath -ArgumentList "/SP- /NORESTART /LOG=`"$wizardLog`"" -PassThru
    Step-Wizard
}
function Step-Wizard {
    $deadline = (Get-Date).AddSeconds(90)
    while ((Get-Date) -lt $deadline -and -not $setup.HasExited) {
        Start-Sleep -Milliseconds 300
        if ((Get-Dialog) -ne $none) { return "dialog" }
        $wizard = Get-Wizard
        if ($wizard -eq $none) { continue }
        if ([FinishUI]::Find($wizard, "Finish") -ne $none) { return "finish" }
        [SetupWin32]::SetForegroundWindow($wizard) | Out-Null
        foreach ($label in "Next", "Install", "I accept the agreement") {
            $button = [FinishUI]::Find($wizard, $label)
            if ($button -eq $none) { continue }
            [FinishUI]::Click($button)
            # A second press while setup checks would open the dialog again after Go back.
            if ($label -eq "Install") {
                Wait-Until { $setup.HasExited -or (Get-Dialog) -ne $none -or [FinishUI]::Find((Get-Wizard), "Install") -eq $none } -Description "setup's answer to Install" | Out-Null
            }
            break
        }
    }
    Get-Content $wizardLog -Tail 15 | Out-Host
    throw "Wizard reached neither a dialog nor Finish"
}
function Assert-Blocked([string]$Capture, [string]$When) {
    Start-Sleep -Milliseconds 500
    Save-Setup $Capture
    $text = Get-Text (Get-Dialog)
    Write-Host $text
    Assert-True ($text.Contains("Work Time is still open") -and $text.Contains("choose Quit")) "$When, setup says how to quit Work Time"
    Assert-True (-not (Select-String -LiteralPath $wizardLog -Pattern "DeleteFile|Starting the installation process" -Quiet)) "$When, setup has not started replacing files"
    Assert-Untouched $When
}

# The tray icon's own right-click message, then its last menu item.
function Invoke-TrayQuit {
    $tray = [RunningUI]::Find([int[]]@($app.Id), "RuneTray", $false)
    Assert-True ($tray -ne $none) "Work Time has a tray icon"
    [SetupWin32]::PostMessageW($tray, 0x8001, [IntPtr]1, [IntPtr]0x0205) | Out-Null
    Wait-Until { [RunningUI]::Find([int[]]@($app.Id), "#32768", $true) -ne $none } -Description "tray menu" | Out-Null
    $menu = [RunningUI]::Find([int[]]@($app.Id), "#32768", $true)
    Save-WindowScreenshot $menu (Join-Path $evidencePath "running-tray-menu.png")
    Assert-Equal ([RunningUI]::LastMenuItem($menu)) "Quit" "last tray menu item"
    foreach ($key in 0x26, 0x0D) { [SetupWin32]::PostMessageW($tray, 0x0100, [IntPtr]$key, $none) | Out-Null }
    Assert-True ($app.WaitForExit(20000)) "Quit in the tray menu ends Work Time"
}

Assert-True (-not (Test-Path -LiteralPath $startupLink)) "no Work Time startup shortcut exists before the running checks"
try {
    Assert-Equal (Invoke-WaitProcess $setupPath $installArgs) 0 "install before the running checks"
    # Trailing bytes make the installed program an older version that still runs.
    [IO.File]::AppendAllText($installedExe, "older version")
    $olderHash = (Get-FileHash -LiteralPath $installedExe).Hash
    $link = (New-Object -ComObject WScript.Shell).CreateShortcut($startupLink)
    $link.TargetPath = $installedExe
    $link.WorkingDirectory = $installDir
    $link.Description = "Work Time at Windows sign-in"
    $link.Save()
    $linkHash = (Get-FileHash -LiteralPath $startupLink).Hash
    $files = Get-Files

    $env:WORK_TIME_DATA_DIR = $data
    Start-Process -FilePath $installedExe
    $app = Wait-WorkTimeWindow $installedExe
    $window = $app.MainWindowHandle
    (Wait-Element $window "New to-do" ([Windows.Automation.ControlType]::Edit)).GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue("Synthetic to-do")
    Invoke-Button $window "Add"
    Wait-Until { (Get-Todos) -eq "Synthetic to-do" } -Description "the saved to-do" | Out-Null
    Invoke-Button $window "Start focus without a task"
    Wait-Until { Get-Focus } -Description "the running focus" | Out-Null
    Start-Sleep -Seconds 1
    $focus = Get-Focus

    Assert-Equal (Start-Wizard) "dialog" "setup stops while a focus is running"
    Assert-Blocked "running-focus" "with a focus running"
    Invoke-Dialog "Go back"
    Wait-Until { (Get-Dialog) -eq $none -and [FinishUI]::Find((Get-Wizard), "Install") -ne $none } -Description "Ready to Install" | Out-Null
    [FinishUI]::Click([FinishUI]::Find((Get-Wizard), "Cancel"))
    Wait-Until { (Get-Dialog) -ne $none } -Description "Exit Setup" | Out-Null
    Invoke-Dialog "Yes"
    Assert-True ($setup.WaitForExit(30000)) "setup closes after Cancel"
    Assert-Equal $setup.ExitCode 2 "canceled setup exit code"
    Assert-Untouched "after Cancel"
    Assert-Equal (Get-Focus) $focus "the focus after Cancel"

    Invoke-Button $window "Finish now (partial)"
    Wait-Until { (Get-Focus) -match "partial" } -Description "the finished focus" | Out-Null
    $focus = Get-Focus
    [SetupWin32]::PostMessageW($window, 0x0010, $none, $none) | Out-Null
    Wait-Until { -not [SetupWin32]::IsWindowVisible($window) } -Description "the hidden window" | Out-Null
    Assert-Untouched "in the tray"

    foreach ($quiet in "/VERYSILENT /SUPPRESSMSGBOXES", "/VERYSILENT", "/SILENT") {
        $code = Invoke-WaitProcess $setupPath "$quiet /NORESTART /SP- /LOG=`"$wizardLog`"" 60
        Assert-True ($code -ne 0) "$quiet reports failure while Work Time is open (exit $code)"
        Assert-True (Select-String -LiteralPath $wizardLog -SimpleMatch "Work Time is still open; nothing was replaced." -Quiet) "$quiet logs why"
        Assert-Untouched "after $quiet"
    }

    Assert-Equal (Start-Wizard) "dialog" "setup stops while Work Time is in the tray"
    Assert-Blocked "running-tray" "in the tray"
    Invoke-Dialog "Try again"
    Start-Sleep -Seconds 3
    Assert-Equal @(Select-String -LiteralPath $wizardLog -SimpleMatch "Work Time is still open; nothing was replaced.").Count 2 "checks made by setup"
    Assert-Blocked "running-retry" "after trying again too early"
    Invoke-TrayQuit
    Invoke-Dialog "Try again"
    Wait-Until { (Get-Dialog) -eq $none } -Description "the closed dialog" | Out-Null
    Assert-Equal (Step-Wizard) "finish" "setup continues once Work Time has quit"
    Assert-True (-not (Select-String -LiteralPath $wizardLog -Pattern "DeleteFile" -Quiet)) "no file was in use"
    [FinishUI]::Click([FinishUI]::Find((Get-Wizard), "Finish"))
    Assert-True ($setup.WaitForExit(30000)) "setup closes after Finish"
    Assert-Equal $setup.ExitCode 0 "setup exit code"
    Assert-Equal (Get-FileHash -LiteralPath $installedExe).Hash $portableHash "the older program was replaced"
    Assert-True ($olderHash -ne $portableHash) "the program before was a different one"
    $app = Wait-WorkTimeWindow $installedExe
    Start-Sleep -Seconds 1
    Assert-Equal (Get-Installed).Count 1 "copies opened by setup"
    Assert-Equal (Get-Focus) $focus "recorded time after the upgrade"
    Assert-Equal (Get-Todos) "Synthetic to-do" "to-dos after the upgrade"
    Assert-Equal (Get-FileHash -LiteralPath $startupLink).Hash $linkHash "the startup choice after the upgrade"
}
catch {
    if ((Get-Dialog) -ne $none) {
        Save-Setup "running-failed"
        Write-Host (Get-Text (Get-Dialog))
    }
    throw
}
finally {
    Get-SetupIds | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
    Get-Installed | ForEach-Object { Stop-WorkTimeProcess $_ }
    $env:WORK_TIME_DATA_DIR = $originalDataDir
    Remove-Item -LiteralPath $startupLink -Force -ErrorAction SilentlyContinue
}
Assert-Equal (Invoke-WaitProcess $uninstallerPath "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART") 0 "remove setup after the running checks"
Wait-Until { -not (Test-Path $installDir) } -Description "installation removal" | Out-Null
