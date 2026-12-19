; Instalador de camelCase Editor para Windows (Inno Setup 6: https://jrsoftware.org/isinfo.php)
;
; Antes hay que compilar el programa:   cargo build --release
; Después, desde la raíz del proyecto:  iscc installer\camelCaseEditor.iss
; El instalador queda en dist\camelCaseEditor-<versión>-setup.exe
;
; La versión se toma del .exe (que la saca de Cargo.toml). También se puede pasar a mano:
;   iscc /DAppVersion=1.2.3 installer\camelCaseEditor.iss

#define AppName "camelCase Editor"
#define AppExe "camelCaseEditor.exe"
#define ExePath AddBackslash(SourcePath) + "..\target\release\" + AppExe

#ifndef AppVersion
  #define AppVersion GetStringFileInfo(ExePath, "ProductVersion")
#endif

[Setup]
; Identifica al programa para actualizarlo y desinstalarlo: NO cambiarlo nunca
AppId={{03D2C19D-DEF0-41A6-A040-7D2F3BD5CA95}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Ignacio Fonseca
VersionInfoVersion={#AppVersion}

; Sin permisos de administrador se instala solo para el usuario
; (%LOCALAPPDATA%\Programs); en la primera pantalla se puede elegir instalar para todos
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes

; Windows de 64 bits (las PCs con ARM también lo corren, emulado)
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

LicenseFile=..\LICENSE
SetupIconFile=..\assets\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}

OutputDir=..\dist
OutputBaseFilename=camelCaseEditor-{#AppVersion}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

; avisa a Windows que cambió el PATH (para las terminales que se abran después)
ChangesEnvironment=yes

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
es.AddToPath=Agregar al PATH (para abrirlo escribiendo camelCaseEditor en cualquier terminal)
en.AddToPath=Add to PATH (to run it by typing camelCaseEditor in any terminal)
es.OpenNow=Abrir {#AppName}
en.OpenNow=Open {#AppName}

[Tasks]
Name: "addtopath"; Description: "{cm:AddToPath}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
; es un programa de consola: Windows lo abre en la terminal predeterminada
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{%USERPROFILE}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[Registry]
; PATH del usuario (instalación sin administrador) o de todo el sistema (para todos)
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; \
  Tasks: addtopath; Check: (not IsAdminInstallMode) and NeedsAddPath(ExpandConstant('{app}'))
Root: HKLM; Subkey: "SYSTEM\CurrentControlSet\Control\Session Manager\Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; \
  Tasks: addtopath; Check: IsAdminInstallMode and NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:OpenNow}"; WorkingDir: "{%USERPROFILE}"; Flags: nowait postinstall skipifsilent unchecked

[Code]
const
  SystemEnvKey = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';

{ Dónde está el PATH que corresponde según cómo se instaló }
procedure PathKey(var RootKey: Integer; var SubKey: string);
begin
  if IsAdminInstallMode then begin
    RootKey := HKEY_LOCAL_MACHINE;
    SubKey := SystemEnvKey;
  end else begin
    RootKey := HKEY_CURRENT_USER;
    SubKey := 'Environment';
  end;
end;

{ true si la carpeta todavía no está en el PATH (para no agregarla dos veces al reinstalar) }
function NeedsAddPath(Dir: string): Boolean;
var
  RootKey: Integer;
  SubKey, Path: string;
begin
  PathKey(RootKey, SubKey);
  if not RegQueryStringValue(RootKey, SubKey, 'Path', Path) then begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') = 0;
end;

{ Al desinstalar se saca la carpeta del PATH }
procedure RemoveFromPath(Dir: string);
var
  RootKey: Integer;
  SubKey, Path: string;
begin
  PathKey(RootKey, SubKey);
  if not RegQueryStringValue(RootKey, SubKey, 'Path', Path) then
    exit;
  Path := ';' + Path + ';';
  if StringChangeEx(Path, ';' + Dir + ';', ';', True) = 0 then
    exit;
  { sacar los ';' que agregamos en las puntas }
  while (Length(Path) > 0) and (Path[1] = ';') do
    Delete(Path, 1, 1);
  while (Length(Path) > 0) and (Path[Length(Path)] = ';') do
    Delete(Path, Length(Path), 1);
  RegWriteExpandStringValue(RootKey, SubKey, 'Path', Path);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RemoveFromPath(ExpandConstant('{app}'));
end;
