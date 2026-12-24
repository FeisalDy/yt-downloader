; builds the installer from the files that build.ps1 collects
; ISCC /DVersion=1.2.3 /DFiles=folder /DOutput=folder [/DQuick] installer.iss

[Setup]
AppId={{8E3B0F5C-6B0E-4C0B-9C57-2D6B8E1F7A41}
AppName=YT Downloader
AppVersion={#Version}
AppPublisher=FeisalDy
AppPublisherURL=https://github.com/FeisalDy/yt-downloader
DefaultDirName={autopf}\YT Downloader
; for this user only, so that Windows does not ask for an administrator
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
RestartApplications=no
SetupIconFile=yt-downloader.ico
UninstallDisplayIcon={app}\yt-downloader.ico
OutputDir={#Output}
OutputBaseFilename=yt-downloader-setup
WizardStyle=modern
#ifdef Quick
Compression=none
#else
Compression=lzma2
SolidCompression=yes
#endif

[InstallDelete]
; a newer ffmpeg has libraries with other names
Type: files; Name: "{app}\*.dll"

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs
Source: "yt-downloader.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
; the id is the same as in src/windows/mod.rs, and Windows needs it to show notifications
Name: "{autoprograms}\YT Downloader"; Filename: "{app}\yt-downloader.exe"; IconFilename: "{app}\yt-downloader.ico"; AppUserModelID: "FeisalDy.YTDownloader"

[Run]
Filename: "{app}\yt-downloader.exe"; Description: "Start YT Downloader"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; made by the app when it is set to start with the computer
Type: files; Name: "{userstartup}\YT Downloader.lnk"

[Code]
const
  CloseMessage = $0010;

{ Asks the running app to quit, which also stops yt-dlp, and waits until it has. }
procedure CloseApp;
var
  Tries: Integer;
begin
  if FindWindowByClassName('yt-downloader-tray') = 0 then
    exit;
  PostMessage(FindWindowByClassName('yt-downloader-tray'), CloseMessage, 0, 0);
  for Tries := 1 to 100 do
  begin
    Sleep(100);
    if FindWindowByClassName('yt-downloader-tray') = 0 then
      break;
  end;
  { Windows keeps the files of a program locked for a moment after it ends }
  Sleep(1000);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseApp;
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    CloseApp;
end;
