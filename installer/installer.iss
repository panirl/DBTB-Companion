; DBTB Companion installer (Inno Setup 6, https://jrsoftware.org/isinfo.htm).
; Compiled by BUILD_RELEASE.bat with /DAppVersion=<version>; the default below
; keeps plain ISCC runs working.

#define MyAppName "DBTB Companion"
#ifndef AppVersion
#define AppVersion "2.4.0"
#endif

[Setup]
AppId={{7A4F3D1E-9B6C-4E8A-8D2F-1C0B9A7E5F43}
AppName={#MyAppName}
AppVersion={#AppVersion}
AppPublisher=PanIRL
; Per-user install into a writable folder: no admin rights needed, and the
; auto-updater can replace the files without elevation.
DefaultDirName={localappdata}\Programs\DBTB Companion
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\DBTB Companion.exe
OutputDir=dist
OutputBaseFilename=DBTB_Companion_v{#AppVersion}_Setup
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "..\dist\app\DBTB Companion.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\app\dbtb_overlay.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\app\README.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\dist\app\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\DBTB Companion.exe"; Tasks: desktopicon
Name: "{group}\{#MyAppName}"; Filename: "{app}\DBTB Companion.exe"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"

[Run]
Filename: "{app}\DBTB Companion.exe"; Description: "Launch {#MyAppName}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Downloads cached by the auto-updater.
Type: filesandordirs; Name: "{app}\releases"
