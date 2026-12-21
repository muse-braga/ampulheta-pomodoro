; Instalador oficial da Ampulheta Pomodoro (Inno Setup 6).
; Atalho no menu Iniciar, desinstalador limpo, iniciar com o Windows
; desligado por padrão (ligável nas configurações do app).

#define AppName "Ampulheta Pomodoro"
#define AppVersion "1.0.1"
#define AppPublisher "Matheus Braga Almeida"
#define AppExeName "ampulheta-pomodoro.exe"
#define AppURL "https://github.com/matheusbragaalmeida/ampulheta-pomodoro"

[Setup]
AppId={{8F3A2C41-6B7E-4D2A-9C51-4A4D50554C48}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppURL}
AppSupportURL={#AppURL}
DefaultDirName={autopf}\Ampulheta Pomodoro
DefaultGroupName=Ampulheta Pomodoro
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=AmpulhetaPomodoro-Setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}

[Languages]
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Criar atalho na área de trabalho"; GroupDescription: "Atalhos:"; Flags: unchecked
Name: "startup"; Description: "Iniciar com o Windows"; GroupDescription: "Inicialização:"; Flags: unchecked

[Files]
Source: "..\target\release\{#AppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Ampulheta Pomodoro"; Filename: "{app}\{#AppExeName}"
Name: "{group}\Desinstalar Ampulheta Pomodoro"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Ampulheta Pomodoro"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Registry]
; Iniciar com o Windows: desligado por padrão, só grava se a tarefa for
; marcada. O app também liga/desliga isto nas configurações.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "AmpulhetaPomodoro"; ValueData: """{app}\{#AppExeName}"""; Flags: uninsdeletevalue; Tasks: startup

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Abrir a Ampulheta Pomodoro"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Desinstalador limpo: remove a entrada de inicialização se existir.
Type: files; Name: "{app}\{#AppExeName}"
