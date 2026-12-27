#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef VersionInfoVersion
  #define VersionInfoVersion "0.0.0.0"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\windows-setup-out"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "WorkTime-" + AppVersion + "-windows-x64-setup"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\rune\target\release\work-time.exe"
#endif

[Setup]
AppId=dev.naufaldi.worktime
AppName=Work Time
AppVersion={#AppVersion}
AppVerName=Work Time {#AppVersion}
VersionInfoVersion={#VersionInfoVersion}
VersionInfoProductName=Work Time
VersionInfoProductTextVersion={#AppVersion}
VersionInfoOriginalFileName={#OutputBaseFilename}.exe
AppPublisher=Work Time
AppPublisherURL=https://github.com/naufaldi/work-time-apps
AppSupportURL=https://github.com/naufaldi/work-time-apps/issues
DefaultDirName={localappdata}\Programs\Work Time
DefaultGroupName=Work Time
DisableDirPage=no
DisableProgramGroupPage=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile=..\..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile=..\rune\icons\icon.ico
UninstallDisplayIcon={app}\work-time.exe
UninstallDisplayName=Work Time
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=no
RestartApplications=no
ChangesAssociations=no
ChangesEnvironment=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "work-time.exe"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}\LICENSES"; DestName: "LICENSE"; Flags: ignoreversion
Source: "..\..\rune\ui\assets\fonts\OFL.txt"; DestDir: "{app}\LICENSES"; DestName: "FONT-LICENSES.txt"; Flags: ignoreversion
Source: "..\..\packaging\rune\Rune-LICENSE.txt"; DestDir: "{app}\LICENSES"; DestName: "RUNE-LICENSE.txt"; Flags: ignoreversion
Source: "..\..\packaging\rune\Rune-THIRD_PARTY_NOTICES.md"; DestDir: "{app}\LICENSES"; DestName: "RUNE-THIRD-PARTY-NOTICES.md"; Flags: ignoreversion
Source: "..\..\packaging\rune\notices\windows-x64\THIRD-PARTY-NOTICES.md"; DestDir: "{app}\LICENSES"; DestName: "THIRD-PARTY-NOTICES.md"; Flags: ignoreversion
Source: "..\..\packaging\rune\notices\windows-x64\THIRD-PARTY-LICENSES\*"; DestDir: "{app}\LICENSES\THIRD-PARTY-LICENSES"; Flags: recursesubdirs createallsubdirs ignoreversion

[Icons]
Name: "{group}\Work Time"; Filename: "{app}\work-time.exe"; WorkingDir: "{app}"; IconFilename: "{app}\work-time.exe"; Comment: "Work Time"
Name: "{group}\Uninstall Work Time"; Filename: "{uninstallexe}"

[Code]
const
  GENERIC_WRITE = $40000000;
  FILE_SHARE_ALL = 7;
  OPEN_EXISTING = 3;
  INVALID_HANDLE_VALUE = $FFFFFFFF;
  ERROR_SHARING_VIOLATION = 32;

var
  OpenNow, StartAtSignIn: TNewCheckBox;

function CreateFile(Name: String; Access, Share, Security, Disposition, Flags, Template: DWORD): DWORD;
  external 'CreateFileW@kernel32.dll stdcall';
function CloseHandle(Handle: DWORD): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';

{ Windows refuses to open a running program for writing, whichever version it is. The retries
  let a program that is just ending, or a brief status line command, finish. }
function AppInUse: Boolean;
var
  Handle: DWORD;
  Attempt: Integer;
begin
  Result := False;
  for Attempt := 1 to 5 do begin
    Handle := CreateFile(ExpandConstant('{app}\work-time.exe'), GENERIC_WRITE, FILE_SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
    Result := (Handle = INVALID_HANDLE_VALUE) and (DLLGetLastError = ERROR_SHARING_VIOLATION);
    if Handle <> INVALID_HANDLE_VALUE then CloseHandle(Handle);
    if not Result then Exit;
    Sleep(200);
  end;
end;

function AppClosed: Boolean;
begin
  Result := not AppInUse;
  while not Result do begin
    Log('Work Time is still open; nothing was replaced.');
    if WizardSilent then Exit;
    if SuppressibleTaskDialogMsgBox('Work Time is still open',
      'Setup can''t replace Work Time while it''s running. Closing its window only hides it.' + #13#10#13#10 +
      '1. Find the Work Time icon near the clock. It may be behind the ^ arrow.' + #13#10 +
      '2. Right-click the icon and choose Quit.' + #13#10#13#10 +
      'Quitting during a focus ends it early, so you may want to finish it first. Nothing has changed yet.',
      mbInformation, MB_RETRYCANCEL, ['&Try again', '&Go back'], 0, IDCANCEL) <> IDRETRY then Exit;
    Result := not AppInUse;
  end;
end;

function StartupPath: String;
begin
  Result := ExpandConstant('{userstartup}\Work Time.lnk');
end;

function OwnsShortcut: Boolean;
var
  Shell, Link: Variant;
begin
  Result := False;
  if not FileExists(StartupPath) then Exit;
  try
    Shell := CreateOleObject('WScript.Shell');
    Link := Shell.CreateShortcut(StartupPath);
    Result := (CompareText(Link.TargetPath, ExpandConstant('{app}\work-time.exe')) = 0)
      and (Link.Arguments = '') and (Link.Description = 'Work Time at Windows sign-in');
  except
    Log('Cannot identify the startup shortcut; leaving it untouched.');
  end;
end;

function FinishChoice(const Text: String; Y: Integer): TNewCheckBox;
begin
  Result := TNewCheckBox.Create(WizardForm);
  Result.Parent := WizardForm.FinishedPage;
  Result.SetBounds(WizardForm.FinishedLabel.Left, Y, WizardForm.FinishedLabel.Width, ScaleY(22));
  Result.Caption := Text;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID <> wpFinished) or WizardSilent then Exit;
  if WizardForm.YesRadio.Visible then Exit;
  OpenNow := FinishChoice('Open Work Time now', WizardForm.RunList.Top);
  OpenNow.Checked := True;
  StartAtSignIn := FinishChoice('Start Work Time when I sign in to Windows',
    OpenNow.Top + OpenNow.Height + ScaleY(4));
  StartAtSignIn.Checked := OwnsShortcut;
  StartAtSignIn.Enabled := StartAtSignIn.Checked or not FileExists(StartupPath);
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  ExitCode: Integer;
begin
  Result := True;
  if CurPageID = wpReady then Result := AppClosed;
  if (CurPageID <> wpFinished) or WizardSilent then Exit;
  if OpenNow = nil then Exit;
  if StartAtSignIn.Enabled and (StartAtSignIn.Checked <> OwnsShortcut) then begin
    try
      if StartAtSignIn.Checked then begin
        if FileExists(StartupPath) then RaiseException('A shortcut already exists.');
        CreateShellLink(StartupPath, 'Work Time at Windows sign-in',
          ExpandConstant('{app}\work-time.exe'), '', ExpandConstant('{app}'), '', 0, SW_SHOWNORMAL);
      end else if not DeleteFile(StartupPath) then
        RaiseException('Could not remove the shortcut.');
    except
      MsgBox('Could not change Windows startup. ' + GetExceptionMessage, mbError, MB_OK);
      StartAtSignIn.Checked := OwnsShortcut;
      Result := False;
      Exit;
    end;
  end;
  if OpenNow.Checked then
    if not Exec(ExpandConstant('{app}\work-time.exe'), '', ExpandConstant('{app}'),
      SW_SHOWNORMAL, ewNoWait, ExitCode) then
      MsgBox('Could not open Work Time. ' + SysErrorMessage(ExitCode), mbError, MB_OK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    if OwnsShortcut and not DeleteFile(StartupPath) then
      Log('Could not remove the Work Time startup shortcut.');
end;
