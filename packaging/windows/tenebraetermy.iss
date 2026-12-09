; Inno Setup script for the Windows installer. Built by scripts/package-windows.ps1, which passes
; the version and the folder with the deployed application:
;     ISCC /DAppVersion=0.1.0 /DDistDir=..\..\target\dist\tenebraetermy /O<output> tenebraetermy.iss
; Installs for the current user or for everyone (the installer asks), adds a Start menu entry
; and registers the app id that cpp/app.h claims, so notifications show the app's name and icon.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef DistDir
  #define DistDir "..\..\target\dist\tenebraetermy"
#endif
#define AppId "Tenebraetermy.Tenebraetermy"

[Setup]
AppId={{6F0B3E52-8C1A-4D7B-9E44-2B7A1C5D9E31}
AppName=Tenebraetermy
AppVersion={#AppVersion}
AppPublisher=Tenebraetermy
AppPublisherURL=https://github.com/tenebraemiles/tenebraetermy
DefaultDirName={autopf}\Tenebraetermy
DefaultGroupName=Tenebraetermy
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\..\LICENSE
SetupIconFile=..\..\assets\tenebraetermy.ico
UninstallDisplayIcon={app}\tenebraetermy.exe
OutputBaseFilename=tenebraetermy-{#AppVersion}-windows-x64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#DistDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Tenebraetermy"; Filename: "{app}\tenebraetermy.exe"; AppUserModelID: "{#AppId}"
Name: "{autodesktop}\Tenebraetermy"; Filename: "{app}\tenebraetermy.exe"; AppUserModelID: "{#AppId}"; Tasks: desktopicon

[Registry]
; Notifications (toasts) look up the app's name and icon under its app id.
Root: HKA; Subkey: "Software\Classes\AppUserModelId\{#AppId}"; ValueType: string; ValueName: "DisplayName"; ValueData: "Tenebraetermy"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\AppUserModelId\{#AppId}"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\tenebraetermy.ico"

[Run]
Filename: "{app}\tenebraetermy.exe"; Description: "{cm:LaunchProgram,Tenebraetermy}"; Flags: nowait postinstall skipifsilent
