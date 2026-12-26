if ($env:GITHUB_ACTIONS -ne "true" -or -not $setupPath) {
    throw "Run only from test-install.ps1 in the disposable Windows setup job"
}

Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class FinishUI {
    delegate bool Visit(IntPtr control, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Visit callback, IntPtr param);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr control);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr control);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr control, int msg, IntPtr param, IntPtr source);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr SendMessage(IntPtr control, int msg, int param, StringBuilder text);
    public static IntPtr Find(IntPtr wizard, string label) {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(wizard, (control, unused) => {
            if (!IsWindowVisible(control)) return true;
            var text = new StringBuilder(256);
            SendMessage(control, 0x000D, text.Capacity, text);
            var caption = text.ToString().Replace("&", "").Trim();
            if (label == "" && caption.Length > 0 && caption.Length < 55)
                Console.WriteLine($"'{caption}' enabled={IsWindowEnabled(control)} checked={Checked(control)}");
            if (label == "Next" && caption.StartsWith("Next")) caption = "Next";
            if (caption != label || !IsWindowEnabled(control)) return true;
            found = control;
            return false;
        }, IntPtr.Zero);
        return found;
    }
    public static bool Checked(IntPtr control) => SendMessage(control, 0x00F0, 0, null) == (IntPtr)1;
    public static void Click(IntPtr control) {
        if (!PostMessageW(control, 0x0100, (IntPtr)32, (IntPtr)0x390001) ||
            !PostMessageW(control, 0x0101, (IntPtr)32, new IntPtr(0xc0390001L)))
            throw new InvalidOperationException("Cannot press Space on wizard control");
    }
}
'@

function Confirm-Launch([bool]$Expected) {
    if ($Expected) { $app = Wait-WorkTimeWindow $installedExe }
    Start-Sleep -Milliseconds 1000
    $apps = @(Get-Process -Name work-time -ErrorAction SilentlyContinue | Where-Object Path -eq $installedExe)
    Assert-Equal $apps.Count ([int]$Expected) "expected installed Work Time window count"
    if ($Expected) { Stop-WorkTimeProcess $app }
}

function Invoke-Wizard($Path, $Open, $Startup, $Capture) {
    $previous = Test-Path -LiteralPath $link
    $log = Join-Path $env:RUNNER_TEMP "wizard.log"
    $setup = Start-Process $Path -ArgumentList "/SP- /NORESTART /LOG=`"$log`"" -PassThru
    $deadline = (Get-Date).AddSeconds(60)
    $finish = $wizard = [IntPtr]::Zero
    $step = 0
    do {
        Start-Sleep -Milliseconds 300
        if ($setup.HasExited -or (Get-Date) -gt $deadline) {
            Get-Content $log -Tail 10
            Get-Process | Where-Object MainWindowTitle -like '*Work Time*' | Select-Object ProcessName, MainWindowTitle | Out-Host
            throw "Wizard did not reach Finish: $Path"
        }
        $wizard = [SetupWin32]::FindWindowByClassAndTitle("TWizardForm", "Work Time")
        if ($wizard -eq [IntPtr]::Zero) {
            $window = Get-Process | Where-Object MainWindowTitle -like 'Setup - Work Time*' | Select-Object -First 1
            if ($window) { $wizard = $window.MainWindowHandle }
        }
        if ($wizard -eq [IntPtr]::Zero) { continue }
        [SetupWin32]::SetForegroundWindow($wizard) | Out-Null
        if (++$step -le 4) { [FinishUI]::Find($wizard, "") | Out-Null }
        foreach ($label in @("Next", "Install", "I accept the agreement")) {
            $button = [FinishUI]::Find($wizard, $label)
            if ($button -ne [IntPtr]::Zero) {
                Write-Host "Wizard: $label"
                [FinishUI]::Click($button)
                break
            }
        }
        $finish = [FinishUI]::Find($wizard, "Finish")
    } until ($finish -ne [IntPtr]::Zero -and $null -ne $finish)

    Start-Sleep -Milliseconds 500
    if ($Capture) { Save-WindowScreenshot $wizard (Join-Path $evidencePath "$Capture-finish.png") }
    $now = [FinishUI]::Find($wizard, "Open Work Time now")
    $later = [FinishUI]::Find($wizard, "Start Work Time when I sign in to Windows")
    if ($Capture -ne "before" -or $now -ne [IntPtr]::Zero) {
        Assert-True ($now -ne [IntPtr]::Zero -and $later -ne [IntPtr]::Zero) "both Finish controls available"
        Assert-True ([FinishUI]::Checked($now)) "open now selected by default"
        Assert-Equal ([FinishUI]::Checked($later)) $previous "startup reflects existing shortcut"
        if (!$Open) { [FinishUI]::Click($now) }
        if ($Startup -ne $previous) { [FinishUI]::Click($later) }
        Start-Sleep -Milliseconds 250
        Assert-Equal ([FinishUI]::Checked($now)) $Open "independent launch selection"
        Assert-Equal ([FinishUI]::Checked($later)) $Startup "independent startup selection"
    }
    [FinishUI]::Click($finish)
    Assert-True ($setup.WaitForExit(30000) -and $setup.ExitCode -eq 0) "Finish succeeds"
    Confirm-Launch $Open
    Assert-Equal (Test-Path -LiteralPath $link) $Startup "startup shortcut selection"
}

function Remove-Installation {
    Assert-Equal (Invoke-WaitProcess $uninstallerPath "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART") 0 "remove setup"
    Wait-Until { !(Test-Path $installDir) } -Description "installation removal" | Out-Null
    Assert-Equal ((Get-Content $sentinelPath -Raw).Trim()) $sentinelContent "preserve user data"
}

$link = Join-Path ([Environment]::GetFolderPath("Startup")) "Work Time.lnk"
Assert-True (!(Test-Path $link)) "runner starts without a Work Time startup shortcut"
& ./setup-baseline/packaging/windows-setup/build.ps1 -Version $Version -Exe $portablePath -OutputDir "baseline-out"
$baseline = Get-Content baseline-out/build-info.json -Raw | ConvertFrom-Json
Invoke-Wizard $baseline.setup_exe $false $false "before"
Remove-Installation
Invoke-Wizard $setupPath $true $false "after"
Invoke-Wizard $setupPath $false $true
$shortcut = Get-Shortcut $link
Assert-Equal $shortcut.TargetPath $installedExe "startup uses installed app"
Assert-Equal $shortcut.Arguments "" "startup passes no timer command"
Start-Process $link
Confirm-Launch $true
Assert-Equal (Invoke-WaitProcess $setupPath $installArgs) 0 "silent update succeeds"
Confirm-Launch $false
Assert-Equal (Get-Shortcut $link).TargetPath $installedExe "silent update keeps startup"
Invoke-Wizard $setupPath $true $true
Remove-Item -LiteralPath $link
Assert-Equal (Invoke-WaitProcess $setupPath $installArgs) 0 "silent update with startup disabled"
Confirm-Launch $false
Assert-True (!(Test-Path $link)) "silent update does not restore disabled startup"
Invoke-Wizard $setupPath $false $false
Invoke-Wizard $setupPath $false $true
Remove-Installation
Assert-True (!(Test-Path $link)) "uninstall removes Work Time startup"
Invoke-Wizard $setupPath $false $true
$foreign = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
$foreign.TargetPath = $portablePath
$foreign.Save()
Remove-Installation
Assert-Equal (Get-Shortcut $link).TargetPath $portablePath "uninstall preserves unrelated target"
Remove-Item -LiteralPath $link
