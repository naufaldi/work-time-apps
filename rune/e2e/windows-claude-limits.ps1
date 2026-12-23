# Runs the Claude Code setting Work Time offers (limits::copy::claude_setting) the two ways
# Claude Code runs a status line command on Windows, Git Bash and PowerShell, with the packaged
# console-free exe in a folder whose name needs quoting. Synthetic input, isolated data folder.
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$OutputFile
)

$ErrorActionPreference = "Stop"
$root = Join-Path $env:RUNNER_TEMP ("work-time-claude-" + [guid]::NewGuid().ToString())
$app = New-Item -ItemType Directory -Force -Path (Join-Path $root "Ann O'Neil/Work Time")
Copy-Item -LiteralPath $Exe -Destination (Join-Path $app "work-time.exe")
$program = (Join-Path $app "work-time.exe").Replace("\", "/").Replace("'", "''")
$setting = "powershell -NoProfile -Command `"& '$program' --claude-statusline`""
$resets = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() + 3600

$shells = [ordered]@{
    "git-bash"   = @("C:\Program Files\Git\bin\bash.exe", "-c")
    "powershell" = @("powershell.exe", "-NoProfile", "-Command")
}
$lines = foreach ($shell in $shells.Keys) {
    $data = New-Item -ItemType Directory -Force -Path (Join-Path $root "data-$shell")
    Set-Content -LiteralPath (Join-Path $data "ai-limits.json") -Value '{"claude":true}' -NoNewline
    $start = [System.Diagnostics.ProcessStartInfo]::new($shells[$shell][0])
    $shells[$shell] | Select-Object -Skip 1 | ForEach-Object { $start.ArgumentList.Add($_) }
    $start.ArgumentList.Add($setting)
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.Environment["WORK_TIME_DATA_DIR"] = $data.FullName
    $process = [System.Diagnostics.Process]::Start($start)
    $process.StandardInput.Write("{`"session_id`":`"synthetic`",`"rate_limits`":{`"five_hour`":{`"used_percentage`":23.5,`"resets_at`":$resets}}}")
    $process.StandardInput.Close()
    $printed = $process.StandardOutput.ReadToEndAsync()
    $failed = $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(60000)) { $process.Kill($true); throw "$shell never finished the status line command" }
    $file = Join-Path $data "claude-limits.json"
    $deadline = (Get-Date).AddSeconds(15)
    while (-not (Test-Path -LiteralPath $file) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
    if (-not (Test-Path -LiteralPath $file)) { throw "$shell kept no limits (exit $($process.ExitCode)): $($failed.Result)" }
    $kept = Get-Content -Raw -LiteralPath $file
    if ($kept -notmatch "23\.5" -or $kept -match "synthetic") { throw "$shell kept the wrong data: $kept" }
    "claude_statusline shell=$shell kept=True printed='$($printed.Result.Trim())'"
}
Set-Content -Path $OutputFile -Value $lines
Write-Output $lines
