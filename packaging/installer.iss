; Inno Setup script for q-edit, x64 and ARM64. Built by build.ps1, which passes AppVersion, Arch
; ("x64" or "arm64") and Stage (the folder that becomes {app}). With Test defined it makes an installer
; that leaves no trace besides its own folder: another AppId, no shortcuts, no file type, nothing started.
#if !Defined(AppVersion) || !Defined(Arch) || !Defined(Stage)
  #error Build this with build.ps1
#endif
#define AppExe "q-edit.exe"
#if Arch == "arm64"
  #define Suffix "-arm64"
  #define Allowed "arm64"
#else
  #define Suffix ""
  #define Allowed "x64compatible"
#endif

[Setup]
#ifdef Test
AppId={{5E0C1B7A-9D2F-4C55-8A31-7E5700000003}
AppName=q-edit installer test
OutputBaseFilename=q-edit-Setup-{#AppVersion}{#Suffix}-test
ChangesAssociations=no
CreateUninstallRegKey=no
#else
; the AppId of every version since 1.0, so an upgrade replaces what is installed
AppId={{B6C3E0A2-6F3E-4E54-9C7B-3F0D7A1C2E11}
AppName=q-edit
OutputBaseFilename=q-edit-Setup-{#AppVersion}{#Suffix}
ChangesAssociations=yes
#endif
AppVersion={#AppVersion}
AppVerName=q-edit {#AppVersion}
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\q-edit
DefaultGroupName=q-edit
DisableProgramGroupPage=yes
; for the current user without an admin prompt (the wizard can switch to all users)
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#Allowed}
ArchitecturesInstallIn64BitMode={#Allowed}
MinVersion=10.0
OutputDir=Output
SetupIconFile=..\assets\q-edit.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

; What earlier versions left behind (1.x "Clip Editor", 2.x in Python, x64 and ARM64) and the old copies
; of the bundled programs. Only folders q-edit made itself; settings, templates and speech models live in
; %APPDATA%\q-edit, which neither the installer nor the uninstaller touches.
[InstallDelete]
Type: filesandordirs; Name: "{app}\_internal"
Type: filesandordirs; Name: "{app}\python"
Type: filesandordirs; Name: "{app}\__pycache__"
Type: filesandordirs; Name: "{app}\ffmpeg"
Type: filesandordirs; Name: "{app}\whisper"
Type: files; Name: "{app}\clip_editor.py"
Type: files; Name: "{app}\clip_editor.ico"
Type: files; Name: "{app}\installed"
Type: files; Name: "{app}\fonts\Montserrat-SemiBold.ttf"
Type: files; Name: "{app}\fonts\Montserrat-OFL.txt"
Type: dirifempty; Name: "{app}\fonts"
Type: files; Name: "{app}\Clip Editor.exe"
#ifndef Test
Type: files; Name: "{autoprograms}\Clip Editor.lnk"
Type: files; Name: "{autodesktop}\Clip Editor.lnk"

; double-clicking a project opens it (HKA: this user, or everyone in an install for all users)
[Registry]
Root: HKA; Subkey: "Software\Classes\.qedit"; ValueType: string; ValueData: "q-edit.project"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\q-edit.project"; ValueType: string; ValueData: "q-edit project"; Flags: uninsdeletekey
; -2: the second icon in q-edit.exe (crates/app/build.rs)
Root: HKA; Subkey: "Software\Classes\q-edit.project\DefaultIcon"; ValueType: string; ValueData: "{app}\{#AppExe},-2"
Root: HKA; Subkey: "Software\Classes\q-edit.project\shell\open\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""

[Icons]
; the program sets the same AppUserModelID, so its window groups with a pinned shortcut
Name: "{autoprograms}\q-edit"; Filename: "{app}\{#AppExe}"; AppUserModelID: "q-edit"
Name: "{autodesktop}\q-edit"; Filename: "{app}\{#AppExe}"; AppUserModelID: "q-edit"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,q-edit}"; Flags: nowait postinstall skipifsilent
#endif
