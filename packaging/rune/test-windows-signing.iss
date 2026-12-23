#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "WorkTime-" + AppVersion + "-windows-x64-setup"
#endif
#ifndef SourceExe
  #define SourceExe "selftest-unsigned.exe"
#endif

[Setup]
AppId=dev.naufaldi.worktime.signing-selftest
AppName=Work Time
AppVersion={#AppVersion}
AppVerName=Work Time {#AppVersion}
VersionInfoProductName=Work Time
VersionInfoProductTextVersion={#AppVersion}
VersionInfoOriginalFileName={#OutputBaseFilename}.exe
DefaultDirName={localappdata}\Programs\Work Time Signing Self Test
DisableDirPage=yes
PrivilegesRequired=lowest
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
Compression=none

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"
