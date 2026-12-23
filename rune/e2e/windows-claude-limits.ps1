# Runs the Claude Code setting Work Time offers (work_time_quota::capture::setting) the two ways
# Claude Code runs a status line command on Windows, Git Bash and PowerShell, with the packaged
# console-free exe in folders whose names need quoting. Synthetic input, isolated data folders.
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$OutputFile
)

$ErrorActionPreference = "Stop"
$manifest = Join-Path $PSScriptRoot "../Cargo.toml"
$resets = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() + 3600
$shells = [ordered]@{
    "git-bash"   = @("C:\Program Files\Git\bin\bash.exe", "-c")
    "powershell" = @("powershell.exe", "-NoProfile", "-Command")
}
$lines = foreach ($folder in "Ann O'Neil", 'Budget$USD $(exit 7)') {
    $root = Join-Path $env:RUNNER_TEMP ("work-time-claude-" + [guid]::NewGuid().ToString())
    $app = Join-Path $root $folder
    New-Item -ItemType Directory -Force -Path $app | Out-Null
    $program = Join-Path $app "work-time.exe"
    Copy-Item -LiteralPath $Exe -Destination $program
    $setting = cargo run --locked --quiet --manifest-path $manifest -p work-time-quota --example claude-setting -- $program
    if ($LASTEXITCODE -ne 0) { throw "no setting for $folder" }
    $command = ($setting | ConvertFrom-Json).statusLine.command
    foreach ($shell in $shells.Keys) {
        $data = Join-Path $root "data-$shell"
        New-Item -ItemType Directory -Force -Path $data | Out-Null
        Set-Content -LiteralPath (Join-Path $data "ai-limits.json") -Value '{"claude":true}' -NoNewline
        $start = [System.Diagnostics.ProcessStartInfo]::new($shells[$shell][0])
        $shells[$shell] | Select-Object -Skip 1 | ForEach-Object { $start.ArgumentList.Add($_) }
        $start.ArgumentList.Add($command)
        $start.UseShellExecute = $false
        $start.RedirectStandardInput = $true
        $start.RedirectStandardOutput = $true
        $start.RedirectStandardError = $true
        $start.Environment["WORK_TIME_DATA_DIR"] = $data
        $process = [System.Diagnostics.Process]::Start($start)
        $printed = $process.StandardOutput.ReadToEndAsync()
        $failed = $process.StandardError.ReadToEndAsync()
        $process.StandardInput.Write("{`"session_id`":`"synthetic`",`"rate_limits`":{`"five_hour`":{`"used_percentage`":23.5,`"resets_at`":$resets}}}")
        $process.StandardInput.Close()
        if (-not $process.WaitForExit(60000)) { $process.Kill($true); throw "$shell never finished the status line command" }
        $case = "$shell in '$folder'"
        if ($process.ExitCode -ne 0) { throw "$case exited $($process.ExitCode): $($failed.Result)" }
        if ($printed.Result.Trim() -ne "5-hour 24% used") { throw "$case printed '$($printed.Result)': $($failed.Result)" }
        $file = Join-Path $data "claude-limits.json"
        if (-not (Test-Path -LiteralPath $file)) { throw "$case kept no limits: $($failed.Result)" }
        $kept = Get-Content -Raw -LiteralPath $file
        if ($kept -notmatch "23\.5" -or $kept -match "synthetic") { throw "$case kept the wrong data: $kept" }
        "claude_statusline shell=$shell folder='$folder' exit=0 kept=True printed='$($printed.Result.Trim())'"
    }
}
Set-Content -Path $OutputFile -Value $lines
Write-Output $lines
