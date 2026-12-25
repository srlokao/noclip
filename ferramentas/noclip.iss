; noclip.iss: instalador do Noclip (Inno Setup 7.1.1 ou mais novo)
; Instala por usuário, sem administrador. Windows 10 2004 (build 19041) ou mais novo, 64 bits.
; Os dados em %LocalAppData%\Noclip ficam fora da pasta do programa e não são apagados na desinstalação.
;
; Compilar:
;   ISCC.exe /DSourceExe="C:\...\Noclip.exe" /DAppIconFile="C:\...\noclip.ico" /DAppVersion="1.0.0" noclip.iss
;
; O Noclip.exe precisa:
;   - criar o mutex "Noclip_SingleInstance_Mutex" ao abrir e mantê-lo até sair;
;   - ao se atualizar sozinho (trocando o próprio arquivo), gravar a nova versão em DisplayVersion, em
;     HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{8D4F6E2A-9B31-4C7A-A512-6F3E0D19B4C7}_is1.
; O AppId nunca pode mudar entre versões.

#ifndef AppName
  #define AppName "Noclip"
#endif
#ifndef AppVersion
  #define AppVersion "0.2.1"
#endif
#ifndef AppPublisher
  #define AppPublisher "Noclip"
#endif
#ifndef AppExeName
  #define AppExeName "Noclip.exe"
#endif
#ifndef SourceExe
  #define SourceExe "Noclip.exe"
#endif
#ifndef AppIconFile
  #define AppIconFile "noclip.ico"
#endif
#ifndef OutputDirPath
  #define OutputDirPath "saida"
#endif
#ifndef OutputBaseName
  #define OutputBaseName "Noclip-Setup"
#endif
#ifndef AppMutexName
  #define AppMutexName "Noclip_SingleInstance_Mutex"
#endif

[Setup]
AppId={{8D4F6E2A-9B31-4C7A-A512-6F3E0D19B4C7}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={localappdata}\Programs\{#AppName}
UsePreviousAppDir=yes
UsePreviousTasks=yes
PrivilegesRequired=lowest

; O instalador é de 32 bits porque fica 0,7 MB menor. O programa instalado é de 64 bits.
; 19041 é o mínimo para a cápsula ficar fora das capturas (WDA_EXCLUDEFROMCAPTURE).
SetupArchitecture=x86
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041

; Uma tela só, com as duas opções de [Tasks]. Com /VERYSILENT, nenhuma.
DisableStartupPrompt=yes
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes

AppMutex={#AppMutexName}
CloseApplications=yes
; Quem reabre é a seção [Run], para não abrir duas vezes.
RestartApplications=no

Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern dynamic

SetupIconFile={#AppIconFile}
UninstallDisplayIcon={app}\{#AppExeName}
UninstallDisplayName={#AppName}
VersionInfoVersion={#AppVersion}.0
VersionInfoCompany={#AppPublisher}
VersionInfoDescription=Instalador do {#AppName}
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}

OutputDir={#OutputDirPath}
OutputBaseFilename={#OutputBaseName}

; Quando houver certificado, registrar a ferramenta com --signtool no ISCC e ligar:
;SignTool=signtool
;SignedUninstaller=yes

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Iniciar o {#AppName} automaticamente com o Windows"; GroupDescription: "Inicialização:"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "{#AppExeName}"; Flags: ignoreversion
Source: "..\docs\manual.html"; DestDir: "{app}"; DestName: "Manual do Noclip.html"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autoprograms}\Manual do {#AppName}"; Filename: "{app}\Manual do Noclip.html"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "{#AppName}"; ValueData: """{app}\{#AppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart
; O menu do Noclip também liga isso, sem passar pelo instalador: a desinstalação apaga nos dois casos.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "{#AppName}"; Flags: uninsdeletevalue dontcreatekey

[UninstallDelete]
; Cópias deixadas pela atualização automática.
Type: files; Name: "{app}\Noclip.anterior.exe"
Type: files; Name: "{app}\Noclip.novo.exe"

[Run]
Filename: "{app}\{#AppExeName}"; Flags: nowait runasoriginaluser skipifdoesntexist

[Code]
const
  WAIT_CLOSE_MS = 30000;
  WAIT_STEP_MS = 250;

// Roda antes da verificação de AppMutex. Se o Noclip ainda estiver fechando, espera até 30 s.
function InitializeSetup(): Boolean;
var
  Waited: Integer;
begin
  Waited := 0;
  while CheckForMutexes('{#AppMutexName}') and (Waited < WAIT_CLOSE_MS) do
  begin
    Sleep(WAIT_STEP_MS);
    Waited := Waited + WAIT_STEP_MS;
  end;
  // Em silêncio, desiste sem travar numa mensagem que ninguém vê. Com janela, o AppMutex pede para fechar.
  Result := not (WizardSilent() and CheckForMutexes('{#AppMutexName}'));
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
end;
