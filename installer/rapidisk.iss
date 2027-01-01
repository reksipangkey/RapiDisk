; RapiDisk Windows x64 Installer Script (Inno Setup 6)
#define MyAppName "RapiDisk"
#ifndef MyAppVersion
  #define MyAppVersion "1.0.0"
#endif
#define MyAppPublisher "Rexz"
#define MyAppURL "https://github.com/reksipangkey/RapiDisk"
#define MyAppExeName "rapidisk.exe"

[Setup]
AppId={{7D3A5B14-6C9F-4B2E-9F52-8A1C3E4D7021}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=dist
OutputBaseFilename=RapiDisk-v{#MyAppVersion}-setup-x64
SetupIconFile=..\assets\rapidisk.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName} {#MyAppVersion}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
CreateDesktopShortcut=Buat pintasan RapiDisk di Desktop
AddExplorerContextMenu=Tambahkan submenu RapiDisk (Salin Cepat) ke menu klik kanan Windows Explorer
AdditionalShortcuts=Pintasan & Integrasi:
LaunchAppAfterInstall=Jalankan {#MyAppName} setelah selesai

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopShortcut}"; GroupDescription: "{cm:AdditionalShortcuts}"
Name: "contextmenu"; Description: "{cm:AddExplorerContextMenu}"; GroupDescription: "{cm:AdditionalShortcuts}"

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Comment: "RapiDisk - Aplikasi Optimasi Penyimpanan"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon; Comment: "RapiDisk - Aplikasi Optimasi Penyimpanan"

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--install-shell"; Tasks: contextmenu; Flags: runhidden waituntilterminated
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchAppAfterInstall}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--uninstall-shell"; RunOnceId: "RemoveRapiDiskShellMenu"; Flags: runhidden waituntilterminated
