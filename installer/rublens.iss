; Rublens installer (Inno Setup 6.6 or later).
;
;   ISCC.exe /DAppVersion=0.3.0 installer\rublens.iss    -> dist\Rublens-Setup.exe
;
; - Installed for the current user, without administrator rights, in
;   %LOCALAPPDATA%\Programs\Rublens: the application can then update itself
;   without a UAC prompt over the game.
; - Updates use this same file, run silently by the application with
;   "/VERYSILENT /UPDATE=1" (see crates/ts-update): the application is closed,
;   replaced, then started again.
;
; Other settings, for tests: /DAppName="Rublens Test" installs a separate copy
; (own folder, shortcut and uninstall entry), next to the real one. Add
; /DLock="Local\Rublens-dev" when it runs with TS_PORTABLE=1.

#ifndef AppVersion
  #error Pass the version: /DAppVersion=x.y.z
#endif
#ifndef AppName
  #define AppName "Rublens"
#endif
#ifndef AppExe
  #define AppExe "..\target\release\rublens.exe"
#endif
#define Assets "..\apps\rublens\assets"
#define Repository "https://github.com/Fofonew/rublens"
; Name of the lock held by the running application (ts_platform::single_instance).
#ifndef Lock
  #define Lock "Local\Rublens"
#endif

[Setup]
; Never change it: it links an update to the installed copy.
AppId={#AppName}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Fofonew
AppPublisherURL={#Repository}
AppSupportURL={#Repository}/issues
AppUpdatesURL={#Repository}/releases
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Windows 10 2004, for keeping the card out of screen captures.
MinVersion=10.0.19041
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
DisableReadyPage=yes
UninstallDisplayIcon={app}\rublens.exe
UninstallDisplayName={#AppName}
OutputDir=..\dist
OutputBaseFilename=Rublens-Setup
SetupIconFile={#Assets}\rublens.ico
WizardStyle=modern dynamic
WizardImageFile={#Assets}\setup-large-*.png
WizardSmallImageFile={#Assets}\setup-small-*.png
; Without these, the dark theme shows Inno Setup's own pictures.
WizardImageFileDynamicDark={#Assets}\setup-large-*.png
WizardSmallImageFileDynamicDark={#Assets}\setup-small-*.png
Compression=lzma2/max
SolidCompression=yes
ShowLanguageDialog=auto
; Safety net for a window that did not close: Windows closes the programs that
; still hold the files.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[CustomMessages]
en.StillRunning=Rublens is still running. Quit it from the ₽ icon near the clock, then click Retry.
fr.StillRunning=Rublens est encore ouvert. Quittez-le depuis l'icône ₽ près de l'horloge, puis cliquez sur Réessayer.
en.RemoveSettings=Also delete your Rublens settings?
fr.RemoveSettings=Supprimer aussi vos réglages de Rublens ?

[Messages]
en.FinishedLabel=[name] is installed. Once started, it stays in the notification area, near the clock: right-click the ₽ icon for the menu.%n%nIn Tarkov, set the display to Borderless.
fr.FinishedLabel=[name] est installé. Une fois lancé, il reste dans la zone de notification, près de l'horloge : clic droit sur l'icône ₽ pour le menu.%n%nDans Tarkov, réglez l'affichage sur Sans bordure.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; DestName: "rublens.exe"; Flags: ignoreversion
Source: "..\apps\rublens\assets\fonts\*.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\rublens.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\rublens.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rublens.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\rublens.exe"; Parameters: "--updated"; Flags: nowait skipifnotsilent; Check: IsUpdate

[UninstallDelete]
; Prices, icons and log: they come back by themselves. The settings are asked for.
Type: filesandordirs; Name: "{localappdata}\{#AppName}"

[Code]
var
  Installed: Boolean;

{ Started by the application to update itself. }
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:UPDATE|0}') = '1';
end;

{ Asks the running application to exit, with the "--quit" option of Exe. }
function QuitRunning(Exe: String): Boolean;
var
  Code, I: Integer;
begin
  if CheckForMutexes('{#Lock}') then begin
    if not Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code) then
      Log('--quit could not run: ' + SysErrorMessage(Code));
    { An older version does not know "--quit", but it exits by itself when it
      starts the update. }
    for I := 1 to 20 do
      if CheckForMutexes('{#Lock}') then
        Sleep(250);
  end;
  Result := not CheckForMutexes('{#Lock}');
end;

{ True once the application is closed, False if the user gives up. }
function CloseRunning(Exe: String): Boolean;
begin
  Result := QuitRunning(Exe);
  while not Result do begin
    if SuppressibleMsgBox(CustomMessage('StillRunning'), mbError, MB_RETRYCANCEL, IDCANCEL) <> IDRETRY then
      Exit;
    Result := QuitRunning(Exe);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if CheckForMutexes('{#Lock}') then begin
    { The new version, because the running copy may be anywhere. }
    ExtractTemporaryFile('rublens.exe');
    if not CloseRunning(ExpandConstant('{tmp}\rublens.exe')) then
      Result := CustomMessage('StillRunning');
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
    Installed := True;
end;

{ Update that failed after the application was closed: the previous version is
  still there, it is started again. }
procedure RestartPrevious;
var
  Exe: String;
  Code: Integer;
begin
  Exe := AddBackslash(WizardDirValue) + 'rublens.exe';
  if FileExists(Exe) and not CheckForMutexes('{#Lock}') then
    Exec(Exe, '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

{ Versions up to 0.2.0 were a single file that replaced itself: their update
  puts this installer in the place of the old rublens.exe, kept next to it as
  rublens.exe.old. That copy is no longer needed. The installer itself cannot be
  renamed or deleted while it runs. }
procedure DeinitializeSetup;
var
  Source: String;
begin
  if IsUpdate and not Installed then
    RestartPrevious;
  Source := ExpandConstant('{srcexe}');
  if Installed and (CompareText(ExtractFileName(Source), 'rublens.exe') = 0) then
    DeleteFile(Source + '.old');
end;

function InitializeUninstall: Boolean;
begin
  Result := CloseRunning(ExpandConstant('{app}\rublens.exe'));
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Settings: String;
begin
  Settings := ExpandConstant('{userappdata}\{#AppName}');
  if (CurUninstallStep = usPostUninstall) and DirExists(Settings) then
    if SuppressibleMsgBox(CustomMessage('RemoveSettings'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DelTree(Settings, True, True, True);
end;
