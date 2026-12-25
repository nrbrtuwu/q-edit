; Inno Setup script for q-edit. Built by build.ps1, which passes AppVersion and FFmpegDir.
#define AppName "q-edit"
#define AppExe "q-edit.exe"
#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif

[Setup]
AppId={{B6C3E0A2-6F3E-4E54-9C7B-3F0D7A1C2E11}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
; installs for the current user without an admin prompt (can switch to all users in the wizard)
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=Output
OutputBaseFilename=q-edit-Setup-{#AppVersion}
SetupIconFile=..\clip_editor.ico
ChangesAssociations=yes
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "dist\{#AppName}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion
Source: "{#FFmpegDir}\bin\*"; DestDir: "{app}\ffmpeg"; Flags: ignoreversion
Source: "{#FFmpegDir}\LICENSE.txt"; DestDir: "{app}\ffmpeg"; DestName: "FFmpeg-LICENSE.txt"
; whisper.cpp (auto captions); the speech model is downloaded by the app on first use
Source: "{#WhisperDir}\whisper-cli.exe"; DestDir: "{app}\whisper"; Flags: ignoreversion
Source: "{#WhisperDir}\whisper.dll"; DestDir: "{app}\whisper"; Flags: ignoreversion
Source: "{#WhisperDir}\ggml*.dll"; DestDir: "{app}\whisper"; Flags: ignoreversion
Source: "whisper-LICENSE.txt"; DestDir: "{app}\whisper"

; before 1.1.1 the app was called "Clip Editor"; same AppId, so an upgrade lands here
[InstallDelete]
Type: files; Name: "{app}\Clip Editor.exe"
Type: files; Name: "{autoprograms}\Clip Editor.lnk"
Type: files; Name: "{autodesktop}\Clip Editor.lnk"
; what an ARM64 install left behind
Type: filesandordirs; Name: "{app}\python"
Type: filesandordirs; Name: "{app}\__pycache__"
Type: filesandordirs; Name: "{app}\whisper"
Type: files; Name: "{app}\clip_editor.py"
Type: files; Name: "{app}\installed"

; double-clicking a project opens it (HKA: this user, or everyone in an install for all users)
[Registry]
Root: HKA; Subkey: "Software\Classes\.qedit"; ValueType: string; ValueData: "q-edit.project"; Flags: uninsdeletevalue uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Classes\q-edit.project"; ValueType: string; ValueData: "q-edit project"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\q-edit.project\DefaultIcon"; ValueType: string; ValueData: "{app}\{#AppExe},0"
Root: HKA; Subkey: "Software\Classes\q-edit.project\shell\open\command"; ValueType: string; ValueData: """{app}\{#AppExe}"" ""%1"""

[Icons]
; the app sets the same AppUserModelID, so its window groups with a pinned shortcut
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "q-edit"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "q-edit"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
