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
