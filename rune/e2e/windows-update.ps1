# The installed Windows update flow on a throwaway computer (a hosted runner): install an older
# test version, then update it from inside the app. Refused, offline and failing updates must
# leave the old version working; the good one must keep the data. Two test certificates are made
# here and trusted on this computer only, and the owner's minisign keys are made and thrown away
# here too; nothing is published and no real identity is used. The Windows signatures get their
# timestamps from a public service, which sees only a hash.
param(
    # Built with `--features e2e-update`.
    [Parameter(Mandatory = $true)][string]$Exe,
    # `cargo build -p work-time-update --example verify-setup`.
    [Parameter(Mandatory = $true)][string]$Verify,
    # `cargo build -p work-time-update --bin sign-update`.
    [Parameter(Mandatory = $true)][string]$Sign,
    [Parameter(Mandatory = $true)][string]$EvidenceDir
)

$ErrorActionPreference = "Stop"
if ($env:GITHUB_ACTIONS -ne "true") { throw "This installs software and trusts a test certificate. It only runs on a hosted runner." }
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing, System.Windows.Forms

$old = "0.1.0-e2e.1"
$new = "0.1.0-e2e.2"
$build = Join-Path $PSScriptRoot "../../packaging/windows-setup/build.ps1"
$work = Join-Path $env:RUNNER_TEMP ("work-time-update-" + [guid]::NewGuid().ToString("N"))
$site = Join-Path $work "site"
$data = Join-Path $work "data"
$installDir = Join-Path $env:LOCALAPPDATA "Programs\Work Time"
$app = Join-Path $installDir "work-time.exe"
$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\dev.naufaldi.worktime_is1"
New-Item -ItemType Directory -Force -Path $site, $data, $EvidenceDir | Out-Null
$EvidenceDir = (Resolve-Path $EvidenceDir).Path
$log = Join-Path $EvidenceDir "windows-update.txt"

function Say([string]$Line) { Write-Host $Line; Add-Content -LiteralPath $log -Value $Line }
function Assert-Equal($Actual, $Expected, [string]$What) {
    if ($Actual -cne $Expected) { throw "$What`: expected '$Expected', got '$Actual'" }
    Say "ok: $What = $Actual"
}
function Get-Sha([string]$Path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash }
function Wait-For([scriptblock]$Ready, [string]$What, [int]$Seconds = 60) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        $found = & $Ready
        if ($found) { return $found }
        Start-Sleep -Milliseconds 250
    }
    Save-Screen "timeout"
    Say ("on screen: " + ((Get-Names) -join " | "))
    throw "Timed out waiting for $What"
}

# Certificate identities in the form Azure Artifact Signing gives each project.
$profileOurs = "1.3.6.1.4.1.311.97.990309390.766961637.194916062.941502583"
$profileOther = "1.3.6.1.4.1.311.97.111111111.222222222.333333333.444444444"
function New-Publisher([string]$Subject, [bool]$Trusted, [string]$Identity = $profileOurs) {
    $cert = New-SelfSignedCertificate -Type Custom -KeyUsage DigitalSignature -TextExtension "2.5.29.37={text}1.3.6.1.5.5.7.3.3,$Identity" -Subject $Subject -CertStoreLocation Cert:\CurrentUser\My -HashAlgorithm SHA256
    if ($Trusted) {
        $file = Join-Path $work "$($cert.Thumbprint).cer"
        Export-Certificate -Cert $cert -FilePath $file | Out-Null
        Import-Certificate -FilePath $file -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
        $script:trusted += "Cert:\LocalMachine\Root\$($cert.Thumbprint)"
    }
    return $cert
}
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty FullName
function Set-Signature([string]$Path, $Cert, [string[]]$Stamp = @("/tr", "http://timestamp.digicert.com", "/td", "sha256")) {
    foreach ($try in 1..5) {
        & $signtool sign /q /sha1 $Cert.Thumbprint /s My /fd sha256 @Stamp $Path | Out-Host
        if ($LASTEXITCODE -eq 0) { return }
        Start-Sleep -Seconds (5 * $try)
    }
    throw "couldn't sign $Path"
}
function New-Setup([string]$Version, [string]$Program, [string]$To) {
    & $build -Version $Version -Exe $Program -OutputDir ([IO.Path]::GetRelativePath((Get-Location).Path, $To)) | Out-Null
    return Join-Path $To "WorkTime-$Version-windows-x64-setup.exe"
}

# The official minisign, pinned by its hash.
function Get-Minisign {
    $zip = Join-Path $work "minisign.zip"
    Invoke-WebRequest "https://github.com/jedisct1/minisign/releases/download/2.0.1/minisign-2.0.1-win64.zip" -OutFile $zip -UseBasicParsing
    if ((Get-Sha $zip) -ne "c96dba875b7b8ad9c0e5f1341182ee1854f03f8b0315dfd7faa39a9770297bf9") { throw "minisign isn't the pinned release" }
    Expand-Archive -LiteralPath $zip -DestinationPath (Join-Path $work "minisign")
    return Join-Path $work "minisign\minisign-win64\x86_64\minisign.exe"
}
function New-OwnerKey([string]$Name) {
    $key = Join-Path $work $Name
    & $minisign -G -E -W -p "$key.pub" -s "$key.key" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "couldn't make the $Name key" }
    return @{ Secret = "$key.key"; File = "$key.pub"; Public = (Get-Content "$key.pub")[-1].Trim() }
}
# An owner's signature on any file, without the tool's own checks.
function Set-OwnerSignature([string]$Path, $Key, [string]$As = $new, [string[]]$Also = @()) {
    $line = "naufaldi/work-time-apps v$As windows-x64-setup WorkTime-$As-windows-x64-setup.exe"
    & $minisign -S @Also -s $Key.Secret -m $Path -x "$Path.minisig" -t $line | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "couldn't sign $Path as the owner" }
}

function Get-App { Get-Process -Name "work-time", "work-time-update" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $app -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1 }
function Get-Elements {
    $process = Get-App
    if (-not $process) { return @() }
    $own = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty, $process.Id)
    foreach ($window in [Windows.Automation.AutomationElement]::RootElement.FindAll([Windows.Automation.TreeScope]::Children, $own)) {
        $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
    }
}
function Get-Names { try { @(Get-Elements | ForEach-Object { $_.Current.Name } | Where-Object { $_ } | Select-Object -Unique) } catch { @() } }
function Wait-Text([string]$Part, [int]$Seconds = 60) {
    $null = Wait-For { @(Get-Names | Where-Object { $_.Contains($Part) }).Count -gt 0 } "'$Part'" $Seconds
    Say "shown: $Part"
}
function Invoke-Button([string]$Name) {
    $button = Wait-For {
        try {
            Get-Elements | Where-Object { $_.Current.Name -eq $Name -and $_.Current.IsEnabled -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Button } | Select-Object -First 1
        } catch { $null }
    } "button '$Name'"
    # A button that opens a panel offers Expand instead of Invoke.
    $pattern = $null
    if ($button.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { $pattern.Invoke() }
    else { $button.GetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern).Expand() }
    Say "pressed: $Name"
}
function Save-Screen([string]$Name) {
    $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $picture = [Drawing.Bitmap]::new($size.Width, $size.Height)
    $graphics = [Drawing.Graphics]::FromImage($picture)
    $graphics.CopyFromScreen(0, 0, 0, 0, $picture.Size)
    $picture.Save((Join-Path $EvidenceDir "$Name.png"))
    $graphics.Dispose(); $picture.Dispose()
}
function Start-Server {
    $script:server = Start-Process python -ArgumentList "-m", "http.server", $port, "--bind", "127.0.0.1", "--directory", "`"$site`"" -PassThru -WindowStyle Hidden
    $null = Wait-For { try { (Invoke-WebRequest "http://127.0.0.1:$port/list" -UseBasicParsing).StatusCode -eq 200 } catch { $false } } "the release server"
}
function Publish-Setup([string]$From) {
    Copy-Item -LiteralPath $From -Destination $offered -Force
    Copy-Item -LiteralPath "$From.minisig" -Destination "$offered.minisig" -Force
}
$database = Join-Path $data "profiles\local\work-time.db"
$otherDatabase = Join-Path $data "profiles\synthetic-account\work-time.db"
function Get-Rows([string]$Path, [string]$Query) {
    python -c "import sqlite3,sys; print('|'.join(' '.join(map(str, r)) for r in sqlite3.connect(sys.argv[1]).execute(sys.argv[2])))" $Path $Query
}
function Get-Todos([string]$Path = $database) { Get-Rows $Path "select title from tasks order by title" }
function Get-History { Get-Rows $database "select id, outcome, started_at, ended_at from sessions order by started_at" }
function Assert-OldVersion([string]$When) {
    Assert-Equal (Get-Sha $app) $oldSha "$When, the installed program is still the old one"
    Assert-Equal (Get-ItemProperty $uninstallKey).DisplayVersion $old "$When, the installed version"
}

$trusted = @()
$server = $null
try {
    $ours = New-Publisher "CN=Work Time Update Test, O=Work Time Update Test, C=ID" $true
    $other = New-Publisher "CN=Another Publisher, O=Another Publisher, C=ID" $true
    $copycat = New-Publisher $ours.Subject $false
    $sibling = New-Publisher $ours.Subject $true $profileOther

    $oldExe = Join-Path $work "old.exe"
    $newExe = Join-Path $work "new.exe"
    Copy-Item -LiteralPath $Exe -Destination $oldExe
    Copy-Item -LiteralPath $Exe -Destination $newExe
    Set-Signature $newExe $ours
    $oldSha = Get-Sha $oldExe
    $newSha = Get-Sha $newExe
    $oldSetup = New-Setup $old $oldExe (Join-Path $work "old")
    $unsigned = New-Setup $new $newExe (Join-Path $work "new")
    Set-Signature $oldSetup $ours

    # Each file is offered under the new version's name; only the right one may run.
    $cases = Join-Path $work "cases"
    New-Item -ItemType Directory -Path $cases | Out-Null
    $copy = { param($Name, $From) $to = Join-Path $cases "$Name.exe"; Copy-Item -LiteralPath $From -Destination $to; $to }
    # The good one goes through packaging's own SignPath steps, with the test publisher signing in
    # SignPath's place: what they accept is the finished setup the owner gets.
    $packaging = Join-Path $PSScriptRoot "../../packaging/rune"
    $packaged = Join-Path $work "packaged"
    Copy-Item -Recurse -LiteralPath (Split-Path -Parent $unsigned) -Destination $packaged
    $final = Join-Path $packaged (Split-Path -Leaf $unsigned)
    $trust = Join-Path $work "windows-trust.json"
    @{ publishers = @(@{ subject = $ours.Subject; identity = $null }) } | ConvertTo-Json -Depth 3 | Set-Content -LiteralPath $trust -Encoding utf8NoBOM
    $returned = Join-Path $work "returned"
    & "$packaging/stage-signpath-artifact.ps1" -Source $final -StagingDir $returned -Artifact setup -Version $new -TrustPath $trust | Out-Host
    Set-Signature (Join-Path $returned (Split-Path -Leaf $final)) $ours
    & "$packaging/accept-signpath-artifact.ps1" -ReturnedDirectory $returned -Destination $final -Artifact setup -Version $new -TrustPath $trust -ReceiptPath (Join-Path $packaged "windows-setup-signing.json") -BuildInfoPath (Join-Path $packaged "build-info.json") | Out-Host
    $finalSha = (Get-Content -Raw -LiteralPath (Join-Path $packaged "build-info.json") | ConvertFrom-Json).setup_exe_sha256
    $good = & $copy "good" $final
    $wrong = & $copy "another-publisher" $unsigned
    Set-Signature $wrong $other
    $fake = & $copy "copycat-name" $unsigned
    Set-Signature $fake $copycat
    $neighbour = & $copy "another-project-same-publisher" $unsigned
    Set-Signature $neighbour $sibling
    $tampered = & $copy "tampered" $good
    $bytes = [IO.File]::ReadAllBytes($tampered)
    $bytes[[int]($bytes.Length / 2)] = $bytes[[int]($bytes.Length / 2)] -bxor 0xFF
    [IO.File]::WriteAllBytes($tampered, $bytes)
    $cut = & $copy "cut-short" $good
    $stream = [IO.File]::OpenWrite($cut); $stream.SetLength($stream.Length - 100000); $stream.Dispose()
    $relabelled = & $copy "older-version-relabelled" $oldSetup
    $unstamped = & $copy "no-timestamp" $unsigned
    Set-Signature $unstamped $ours @()
    $legacy = & $copy "old-kind-of-timestamp" $unsigned
    Set-Signature $legacy $ours @("/t", "http://timestamp.digicert.com")
    foreach ($file in $unstamped, $legacy, $neighbour) {
        Assert-Equal (Get-AuthenticodeSignature -LiteralPath $file).Status.ToString() "Valid" "Windows' own view of $(Split-Path -Leaf $file)"
    }
    $program = & $copy "signed-program-not-setup" $newExe

    # The owner signs the finished setup with the tool, offline in real life.
    $minisign = Get-Minisign
    $owner = New-OwnerKey "owner"
    $stranger = New-OwnerKey "stranger"
    $desk = New-Item -ItemType Directory -Path (Join-Path $work "desk")
    $finished = Join-Path $desk "WorkTime-$new-windows-x64-setup.exe"
    Copy-Item -LiteralPath $unsigned -Destination $finished
    $said = & $Sign $finished (Get-Sha $finished) $owner.Secret $owner.File $minisign 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -or -not $said.Contains("no Windows signature yet")) { throw "the owner's tool signed a setup without a Windows signature: $said" }
    Copy-Item -LiteralPath $final -Destination $finished -Force
    $said = & $Sign $finished $finalSha $stranger.Secret $owner.File $minisign 2>&1 | Out-String
    if ($LASTEXITCODE -eq 0 -or (Test-Path "$finished.minisig")) { throw "the owner's tool kept a signature by another key: $said" }
    & $Sign $finished $finalSha $owner.Secret $owner.File $minisign | Out-Host
    Assert-Equal $LASTEXITCODE 0 "the owner's tool on the setup packaging accepted"
    Assert-Equal (Get-Sha $finished).ToLowerInvariant() $finalSha "the setup after the owner signed it"
    Copy-Item -LiteralPath "$finished.minisig" -Destination "$good.minisig"
    Copy-Item -LiteralPath "$finished.minisig" -Destination $EvidenceDir

    # Files Windows accepts from a trusted publisher, without the owner's word for this release.
    $unapproved = & $copy "no-owner-signature" $good
    $foreign = & $copy "another-owner" $good
    Set-OwnerSignature $foreign $stranger
    $renamed = & $copy "owner-signed-as-older-version" $good
    Set-OwnerSignature $renamed $owner $old
    $dated = & $copy "owner-old-signature-format" $good
    Set-OwnerSignature $dated $owner $new @("-l")
    $resigned = & $copy "changed-after-the-owner" $unsigned
    Set-Signature $resigned $ours
    Copy-Item -LiteralPath "$good.minisig" -Destination "$resigned.minisig"
    # The owner's signature on files Windows, or their own details, must still refuse.
    foreach ($file in $unsigned, $wrong, $fake, $tampered, $cut, $relabelled, $unstamped, $legacy, $neighbour, $program) { Set-OwnerSignature $file $owner }

    # A shared publisher: its name is all the app knows, as with a signing foundation.
    Assert-Equal (& $Verify $good $new $owner.Public $ours.Subject) "accepted" "the owner-signed setup from a shared publisher"
    foreach ($file in $unapproved, $foreign, $renamed, $dated, $resigned, $unsigned, $wrong, $fake, $tampered, $cut, $relabelled, $unstamped, $legacy, $program) {
        Assert-Equal (& $Verify $file $new $owner.Public $ours.Subject) "Untrusted" "check of $(Split-Path -Leaf $file)"
    }
    Assert-Equal (& $Verify $good $new $stranger.Public $ours.Subject) "Untrusted" "the same setup when another owner is expected"
    # A publisher with an identity of its own: that must match too.
    Assert-Equal (& $Verify $good $new $owner.Public $ours.Subject $profileOurs) "accepted" "the owner-signed setup from the pinned project"
    Assert-Equal (& $Verify $neighbour $new $owner.Public $ours.Subject $profileOurs) "Untrusted" "another project's certificate under the same name"
    Assert-Equal (& $Verify $good $new $owner.Public $ours.Subject $profileOther) "Untrusted" "the same setup when another project is expected"

    $port = 18973
    $folder = New-Item -ItemType Directory -Path (Join-Path $site "v$new")
    $offered = Join-Path $folder "WorkTime-$new-windows-x64-setup.exe"
    $listing = @(@{ tag_name = "v$new"; draft = $false; prerelease = $true
            assets = @(@{ name = (Split-Path -Leaf $offered); size = (Get-Item $good).Length },
                @{ name = "$(Split-Path -Leaf $offered).minisig"; size = (Get-Item "$good.minisig").Length }) })
    ConvertTo-Json -InputObject $listing -Depth 5 | Set-Content -LiteralPath (Join-Path $site "list") -Encoding utf8NoBOM
    @{ list = "http://127.0.0.1:$port/list"; files = "http://127.0.0.1:$port"; subject = $ours.Subject; owner = $owner.Public } |
        ConvertTo-Json | Set-Content -LiteralPath (Join-Path $data "update-test.json") -Encoding utf8NoBOM
    Publish-Setup $tampered
    Start-Server

    if (Test-Path -LiteralPath $installDir) { throw "Work Time is already installed here" }
    $install = Start-Process -FilePath $oldSetup -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-" -PassThru -Wait
    Assert-Equal $install.ExitCode 0 "the older version's setup"
    Assert-OldVersion "after installing"

    # Someone's data: a to-do and a focus made in the app, a setting, and another account.
    $env:WORK_TIME_DATA_DIR = $data
    Set-Content -LiteralPath (Join-Path $data "ai-limits.json") -Value '{"claude":true}' -NoNewline

    # Only the helper updates: started like it, any other copy just ends.
    $portable = Join-Path $work "portable.exe"
    Copy-Item -LiteralPath $app -Destination $portable
    foreach ($copied in $app, $portable) {
        $ended = Start-Process -FilePath $copied -ArgumentList "--apply-update", $new -PassThru
        if (-not $ended.WaitForExit(20000)) { throw "$copied kept running" }
        Assert-Equal @(Get-Process -Name "work-time", "portable", "work-time-update" -ErrorAction SilentlyContinue).Count 0 "programs opened by $(Split-Path -Leaf $copied) --apply-update"
    }
    Assert-OldVersion "after starting other copies as the helper"

    Start-Process -FilePath $app
    Wait-Text "Update: Work Time $new is available"
    $field = Wait-For { try { Get-Elements | Where-Object { $_.Current.Name -eq "New to-do" -and $_.Current.ControlType -eq [Windows.Automation.ControlType]::Edit } | Select-Object -First 1 } catch { $null } } "the to-do field"
    $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue("Synthetic to-do")
    Invoke-Button "Add"
    $null = Wait-For { (Get-Todos) -eq "Synthetic to-do" } "the saved to-do"
    Invoke-Button "Start focus without a task"
    Start-Sleep -Seconds 3
    Invoke-Button "Finish now (partial)"
    Invoke-Button "← Today"
    $null = Wait-For { (Get-History) -match "partial" } "the focus in history"
    $history = Get-History
    New-Item -ItemType Directory -Force -Path (Split-Path $otherDatabase) | Out-Null
    $code = 'import sqlite3,sys; a,b=map(sqlite3.connect,sys.argv[1:]); a.backup(b); b.execute("update tasks set title=?", ("Other account to-do",)); b.commit()'
    python -c $code $database $otherDatabase
    Assert-Equal (Get-Todos $otherDatabase) "Other account to-do" "the other account's to-dos"

    Invoke-Button "Update: Work Time $new is available"
    Wait-Text "You have $old."
    Save-Screen "1-available"
    Invoke-Button "Download update"
    Wait-Text "couldn't be verified as Work Time's"
    Save-Screen "2-tampered-refused"
    Assert-OldVersion "after a tampered download"
    Assert-Equal @(Get-ChildItem (Join-Path $data "updates") -ErrorAction SilentlyContinue).Count 0 "files left from the refused download"

    Stop-Process -Id $server.Id -Force
    Invoke-Button "Try again"
    Wait-Text "The download couldn't start."
    Save-Screen "3-offline"

    # A setup Windows trusts from the right publisher, signed by someone other than the owner.
    Publish-Setup $foreign
    Start-Server
    Invoke-Button "Try again"
    Wait-Text "couldn't be verified as Work Time's"
    Save-Screen "4-another-owner-refused"
    Assert-OldVersion "after another owner's download"
    Assert-Equal @(Get-ChildItem (Join-Path $data "updates") -ErrorAction SilentlyContinue).Count 0 "files left from another owner's download"

    # A file the setup must replace is in use, so it fails after it has begun.
    Publish-Setup $good
    Invoke-Button "Try again"
    Wait-Text "Work Time closes, updates and opens again."
    Save-Screen "5-ready"
    $first = (Get-App).Id
    $busy = [IO.File]::Open((Join-Path $installDir "LICENSES\LICENSE"), "Open", "Read", "None")
    try {
        Invoke-Button "Restart to update"
        $null = Wait-For { $now = Get-App; $now -and $now.Id -ne $first } "Work Time to open again" 180
    }
    finally { $busy.Dispose() }
    Invoke-Button "Update: Work Time $new wasn't installed"
    Wait-Text "The setup didn't finish. You still have $old."
    Start-Sleep -Seconds 1
    Save-Screen "6-setup-failed"
    Assert-OldVersion "after a failed setup"
    Assert-Equal (Get-Todos) "Synthetic to-do" "the to-dos after a failed setup"
    Assert-Equal (Get-History) $history "the history after a failed setup"

    Invoke-Button "Try again"
    Invoke-Button "Download update"
    Wait-Text "Work Time closes, updates and opens again."
    $second = (Get-App).Id
    Invoke-Button "Restart to update"
    $null = Wait-For { $now = Get-App; $now -and $now.Id -ne $second } "the new version to open" 180
    Assert-Equal (Get-Sha $app) $newSha "the installed program"
    Assert-Equal (Get-ItemProperty $uninstallKey).DisplayVersion $new "the installed version"
    Wait-Text "Synthetic to-do"
    $chip = Wait-For { Get-Names | Where-Object { $_.StartsWith("Account: ") } | Select-Object -First 1 } "the Account chip"
    Invoke-Button $chip
    Wait-Text "Version $new"
    Start-Sleep -Seconds 1
    Save-Screen "7-updated"
    Assert-Equal (Get-Todos) "Synthetic to-do" "the to-dos after the update"
    Assert-Equal (Get-Content -Raw (Join-Path $data "ai-limits.json")) '{"claude":true}' "the settings after the update"
    Assert-Equal (Get-History) $history "the history after the update"
    Assert-Equal (Get-Todos $otherDatabase) "Other account to-do" "the other account's to-dos after the update"
    Assert-Equal @(Get-Names | Where-Object { $_.Contains("Other account") }).Count 0 "the other account's to-dos on this screen"
    Assert-Equal @(Get-Names | Where-Object { $_.StartsWith("Update: ") }).Count 0 "updates offered to the newest version"

    # What a person sees if a failed setup's old program couldn't be put back: its copy opens.
    Get-App | Stop-Process -Force -PassThru | Wait-Process
    $updates = New-Item -ItemType Directory -Force -Path (Join-Path $data "updates")
    $copied = Join-Path $updates "work-time-update.exe"
    Copy-Item -LiteralPath $app -Destination $copied -Force
    Assert-Equal (Test-Path (Join-Path $updates "outcome.json")) $false "a saved outcome, as after a full disk"
    Remove-Item -LiteralPath $app
    $app = $copied
    Start-Process -FilePath $copied
    Wait-Text "the installed Work Time can't open. This is a temporary copy"
    Wait-Text "Open release page"
    Assert-Equal (Get-Todos) "Synthetic to-do" "the to-dos behind the temporary copy"
    Start-Sleep -Seconds 1
    Save-Screen "8-repair"
    Say "windows_update=passed"
}
catch {
    Say "failed: $_"
    Save-Screen "failed"
    $setupLog = Join-Path $data "updates\setup.log"
    if (Test-Path -LiteralPath $setupLog) { Copy-Item -LiteralPath $setupLog -Destination $EvidenceDir }
    throw
}
finally {
    Get-Process -Name "work-time", "work-time-update" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    if ($server) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
    $uninstaller = Join-Path $installDir "unins000.exe"
    if (Test-Path -LiteralPath $uninstaller) { Start-Process -FilePath $uninstaller -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -Wait }
    foreach ($root in $trusted) { Remove-Item -LiteralPath $root -Force -ErrorAction SilentlyContinue }
}
