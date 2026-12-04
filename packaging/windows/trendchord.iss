[Setup]
AppId=app.trendchord.desktop
AppName=TrendChord
AppVersion={#AppVersion}
AppPublisher=tiny-vc
AppPublisherURL=https://github.com/tiny-vc/TrendChord
DefaultDirName={localappdata}\Programs\TrendChord
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir=..\..\target\windows-installer
OutputBaseFilename=TrendChord-{#AppVersion}-Windows-x64-Setup
SetupIconFile=..\..\assets\trendchord.ico
UninstallDisplayIcon={app}\TrendChord.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "..\..\target\x86_64-pc-windows-msvc\release\price-action-desktop.exe"; DestDir: "{app}"; DestName: "TrendChord.exe"; Flags: ignoreversion
Source: "..\..\assets\trendchord.ico"; DestDir: "{app}"; DestName: "TrendChord.ico"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\TrendChord"; Filename: "{app}\TrendChord.exe"; IconFilename: "{app}\TrendChord.ico"

[Run]
Filename: "{app}\TrendChord.exe"; Description: "Launch TrendChord"; Flags: nowait postinstall skipifsilent
