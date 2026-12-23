; Instalador de GraphAxis (Inno Setup 6)
; ISCC.exe /DAppVersion=0.2.0 installer\GraphAxis.iss

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#define AppName "GraphAxis"
#define AppPublisher "Miguel Serra Cortés"
#define AppURL "https://github.com/miguelserrac/GraphAxis"

[Setup]
AppId={{7C1B5B0E-6E0D-4C0B-9B7A-3F1D5A2E9C47}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}/issues
AppUpdatesURL={#AppURL}/releases
AppCopyright=Copyright (c) 2026 Miguel Serra Cortés
VersionInfoCompany={#AppPublisher}
VersionInfoCopyright=Copyright (c) 2026 Miguel Serra Cortés
VersionInfoDescription=GraphAxis Setup
VersionInfoProductName={#AppName}
VersionInfoProductTextVersion={#AppVersion}
DefaultDirName={autopf}\GraphAxis
DefaultGroupName=GraphAxis
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\GraphAxis.exe
UninstallDisplayName={#AppName}
OutputDir=..\dist
OutputBaseFilename=GraphAxis-Setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog commandline
ChangesAssociations=yes
CloseApplications=yes

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
spanish.ProjectFile=Proyecto de GraphAxis
english.ProjectFile=GraphAxis project

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\dist\GraphAxis.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\graphaxis-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\GraphAxis"; Filename: "{app}\GraphAxis.exe"
Name: "{autodesktop}\GraphAxis"; Filename: "{app}\GraphAxis.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Classes\.graphaxis"; ValueType: string; ValueData: "GraphAxis.Project"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.graphaxis\OpenWithProgids"; ValueType: string; ValueName: "GraphAxis.Project"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\GraphAxis.Project"; ValueType: string; ValueData: "{cm:ProjectFile}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\GraphAxis.Project\DefaultIcon"; ValueType: string; ValueData: "{app}\GraphAxis.exe,0"
Root: HKA; Subkey: "Software\Classes\GraphAxis.Project\shell\open\command"; ValueType: string; ValueData: """{app}\GraphAxis.exe"" ""%1"""

[Run]
Filename: "{app}\GraphAxis.exe"; Description: "{cm:LaunchProgram,GraphAxis}"; Flags: nowait postinstall skipifsilent
