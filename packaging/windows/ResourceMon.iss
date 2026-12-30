; The installer for one user, which needs no administrator rights. Compile it from the root of the repository:
;   ISCC /DVersion=8.5.0 /DArch=x64 packaging\windows\ResourceMon.iss
; It takes the programs from target\release and THIRD-PARTY.html from the root.

#ifndef Version
  #error Give the version with /DVersion=
#endif
#ifndef Arch
  #error Give x64 or arm64 with /DArch=
#endif
#define Root "..\.."
#define Page "https://github.com/galenblakeman/ResourceMon"

[Setup]
AppId={{3B8B3844-60A2-48FA-AEAA-5072743B972D}
AppName=ResourceMon
AppVersion={#Version}
AppPublisher=Galen Blakeman
AppPublisherURL={#Page}
DefaultDirName={localappdata}\Programs\ResourceMon
PrivilegesRequired=lowest
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0
; Closes ResourceMon and an MCP server that a client started, so that their files can be replaced.
CloseApplications=yes
RestartApplications=no
ChangesEnvironment=yes
DisableProgramGroupPage=yes
LicenseFile={#Root}\LICENSE
SetupIconFile={#Root}\crates\resourcemon-desktop\assets\icon.ico
UninstallDisplayIcon={app}\resourcemon-desktop.exe
OutputDir={#Root}\target\packages
OutputBaseFilename=ResourceMon-{#Version}-Setup-{#Arch}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
#ifdef Sign
; Signs the installer and its uninstaller with the command that /Ssign= gives.
SignTool=sign
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
; Not part of Inno Setup's own languages. From its repository at version 6.7.3, Files/Languages/Unofficial, under InnoSetup-license.txt.
Name: "zhhans"; MessagesFile: "ChineseSimplified.isl"

[CustomMessages]
; The names of pages are those in crates/resourcemon-monitor/src/lang.
PathTask=Run the command line as "resourcemon" in any folder (adds to PATH)
McpTask=Let Claude Code, Codex, LM Studio and Jan read what ResourceMon knows, if they are installed (adds its MCP server to them)
McpFailed=ResourceMon is installed, but could not be added to every AI app. In ResourceMon, Preferences > AI agents shows what was added.
ServiceTask=Install the background service. It records history while ResourceMon is closed and shows each program's network and disk use. With the PawnIO driver, it also shows sensor data such as temperatures and fan speeds. Windows will ask for administrator permission. You can remove it later in Preferences.
Optional=Optional:
ServiceInstalling=Installing the background service...
ServiceFailed=ResourceMon is installed, but the background service is not. You can try again in ResourceMon, in Preferences > Background service.
ServiceKept=The background service of ResourceMon is still installed. To remove it, open ResourceMon and use Preferences > Background service first.
UninstallAnyway=Uninstall ResourceMon and keep the service?
de.PathTask=Befehlszeile in jedem Ordner als „resourcemon“ ausführen (ergänzt PATH)
de.McpTask=Claude Code, Codex, LM Studio und Jan lesen lassen, was ResourceMon weiß, falls sie installiert sind (fügt ihnen seinen MCP-Server hinzu)
de.McpFailed=ResourceMon ist installiert, konnte aber nicht zu jeder KI-App hinzugefügt werden. Was hinzugefügt wurde, sehen Sie in ResourceMon unter Einstellungen > KI-Agenten.
de.ServiceTask=Hintergrunddienst installieren. Er zeichnet den Verlauf auf, während ResourceMon geschlossen ist, und zeigt die Netzwerk- und Datenträgernutzung jedes Programms. Mit dem PawnIO-Treiber zeigt er auch Sensordaten wie Temperaturen und Lüfterdrehzahlen. Windows fragt nach der Erlaubnis eines Administrators. Sie können ihn später in den Einstellungen entfernen.
de.Optional=Optional:
de.ServiceInstalling=Der Hintergrunddienst wird installiert...
de.ServiceFailed=ResourceMon ist installiert, der Hintergrunddienst jedoch nicht. Sie können es in ResourceMon unter Einstellungen > Hintergrunddienst erneut versuchen.
de.ServiceKept=Der Hintergrunddienst von ResourceMon ist noch installiert. Um ihn zu entfernen, öffnen Sie zuerst ResourceMon und wählen Sie Einstellungen > Hintergrunddienst.
de.UninstallAnyway=ResourceMon deinstallieren und den Dienst behalten?
es.PathTask=Ejecutar la línea de comandos como «resourcemon» en cualquier carpeta (se añade a PATH)
es.McpTask=Permitir que Claude Code, Codex, LM Studio y Jan lean lo que sabe ResourceMon, si están instalados (les añade su servidor MCP)
es.McpFailed=ResourceMon está instalado, pero no se ha podido añadir a todas las aplicaciones de IA. En ResourceMon, en Ajustes > Agentes de IA, puede ver qué se ha añadido.
es.ServiceTask=Instalar el servicio en segundo plano. Registra el historial mientras ResourceMon está cerrado y muestra el uso de red y disco de cada programa. Con el controlador PawnIO, también muestra datos de sensores, como temperaturas y velocidades de los ventiladores. Windows pedirá permiso de administrador. Puede quitarlo más tarde en Ajustes.
es.Optional=Opcional:
es.ServiceInstalling=Instalando el servicio en segundo plano...
es.ServiceFailed=ResourceMon está instalado, pero el servicio en segundo plano no. Puede volver a intentarlo en ResourceMon, en Ajustes > Servicio en segundo plano.
es.ServiceKept=El servicio en segundo plano de ResourceMon sigue instalado. Para quitarlo, abra antes ResourceMon y vaya a Ajustes > Servicio en segundo plano.
es.UninstallAnyway=¿Desinstalar ResourceMon y conservar el servicio?
fr.PathTask=Exécuter la ligne de commande avec « resourcemon » dans n’importe quel dossier (ajout au PATH)
fr.McpTask=Permettre à Claude Code, Codex, LM Studio et Jan de lire ce que sait ResourceMon, s’ils sont installés (leur ajoute son serveur MCP)
fr.McpFailed=ResourceMon est installé, mais n’a pas pu être ajouté à toutes les applications d’IA. Dans ResourceMon, sous Paramètres > Agents IA, vous voyez ce qui a été ajouté.
fr.ServiceTask=Installer le service en arrière-plan. Il enregistre l’historique lorsque ResourceMon est fermé et affiche l’utilisation du réseau et des disques par chaque programme. Avec le pilote PawnIO, il affiche aussi les données des capteurs, comme les températures et la vitesse des ventilateurs. Windows demandera l’autorisation d’un administrateur. Vous pourrez le supprimer plus tard dans les Paramètres.
fr.Optional=Facultatif :
fr.ServiceInstalling=Installation du service en arrière-plan...
fr.ServiceFailed=ResourceMon est installé, mais pas le service en arrière-plan. Vous pouvez réessayer dans ResourceMon, sous Paramètres > Service en arrière-plan.
fr.ServiceKept=Le service en arrière-plan de ResourceMon est toujours installé. Pour le supprimer, ouvrez d’abord ResourceMon et allez dans Paramètres > Service en arrière-plan.
fr.UninstallAnyway=Désinstaller ResourceMon et conserver le service ?
ja.PathTask=任意のフォルダーで「resourcemon」としてコマンドラインを実行できるようにする (PATH に追加)
ja.McpTask=Claude Code、Codex、LM Studio、Jan がインストールされている場合、ResourceMon の情報を読み取れるようにする (MCP サーバーを追加)
ja.McpFailed=ResourceMon はインストールされましたが、一部の AI アプリに追加できませんでした。追加の状況は ResourceMon の「設定」>「AI エージェント」で確認できます。
ja.ServiceTask=バックグラウンド サービスをインストールする。ResourceMon を閉じている間も履歴を記録し、各プログラムのネットワークとディスクの使用状況を表示します。PawnIO ドライバーがある場合は、温度やファンの回転数などのセンサー データも表示します。Windows が管理者の許可を求めます。後で設定から削除できます。
ja.Optional=オプション:
ja.ServiceInstalling=バックグラウンド サービスをインストールしています...
ja.ServiceFailed=ResourceMon はインストールされましたが、バックグラウンド サービスはインストールされていません。ResourceMon の「設定」>「バックグラウンド サービス」でもう一度お試しください。
ja.ServiceKept=ResourceMon のバックグラウンド サービスがまだインストールされています。削除するには、先に ResourceMon を開き、「設定」>「バックグラウンド サービス」を使用してください。
ja.UninstallAnyway=サービスを残して ResourceMon をアンインストールしますか?
ko.PathTask=모든 폴더에서 "resourcemon"으로 명령줄 실행 (PATH에 추가)
ko.McpTask=Claude Code, Codex, LM Studio, Jan이 설치되어 있으면 ResourceMon이 아는 내용을 읽을 수 있게 하기 (MCP 서버 추가)
ko.McpFailed=ResourceMon은 설치되었지만 일부 AI 앱에 추가하지 못했습니다. 추가된 내용은 ResourceMon의 설정 > AI 에이전트에서 확인할 수 있습니다.
ko.ServiceTask=백그라운드 서비스를 설치합니다. ResourceMon이 닫혀 있는 동안에도 기록을 저장하고 각 프로그램의 네트워크 및 디스크 사용량을 표시합니다. PawnIO 드라이버가 있으면 온도와 팬 속도 같은 센서 데이터도 표시합니다. Windows가 관리자 권한을 요청합니다. 나중에 설정에서 제거할 수 있습니다.
ko.Optional=선택 사항:
ko.ServiceInstalling=백그라운드 서비스를 설치하는 중...
ko.ServiceFailed=ResourceMon은 설치되었지만 백그라운드 서비스는 설치되지 않았습니다. ResourceMon의 설정 > 백그라운드 서비스에서 다시 시도할 수 있습니다.
ko.ServiceKept=ResourceMon의 백그라운드 서비스가 아직 설치되어 있습니다. 제거하려면 먼저 ResourceMon을 열고 설정 > 백그라운드 서비스를 사용하세요.
ko.UninstallAnyway=서비스는 그대로 두고 ResourceMon을 제거할까요?
pl.PathTask=Uruchamianie wiersza polecenia jako „resourcemon” w dowolnym folderze (dodaje do PATH)
pl.McpTask=Pozwól Claude Code, Codex, LM Studio i Jan czytać to, co wie ResourceMon, jeśli są zainstalowane (dodaje do nich jego serwer MCP)
pl.McpFailed=Program ResourceMon jest zainstalowany, ale nie udało się dodać go do wszystkich aplikacji AI. W programie ResourceMon, w sekcji Ustawienia > Agenci AI, widać, co zostało dodane.
pl.ServiceTask=Zainstaluj usługę w tle. Zapisuje ona historię, gdy program ResourceMon jest zamknięty, i pokazuje użycie sieci i dysku przez każdy program. Ze sterownikiem PawnIO pokazuje też dane z czujników, takie jak temperatury i prędkości wentylatorów. System Windows poprosi o zgodę administratora. Usługę można później usunąć w Ustawieniach.
pl.Optional=Opcjonalnie:
pl.ServiceInstalling=Instalowanie usługi w tle...
pl.ServiceFailed=Program ResourceMon jest zainstalowany, ale usługa w tle nie. Możesz spróbować ponownie w programie ResourceMon: Ustawienia > Usługa w tle.
pl.ServiceKept=Usługa w tle programu ResourceMon jest nadal zainstalowana. Aby ją usunąć, najpierw otwórz program ResourceMon i przejdź do Ustawienia > Usługa w tle.
pl.UninstallAnyway=Odinstalować program ResourceMon i zachować usługę?
ptbr.PathTask=Executar a linha de comando como "resourcemon" em qualquer pasta (adiciona ao PATH)
ptbr.McpTask=Permitir que o Claude Code, o Codex, o LM Studio e o Jan leiam o que o ResourceMon sabe, se estiverem instalados (adiciona a eles o servidor MCP)
ptbr.McpFailed=O ResourceMon foi instalado, mas não pôde ser adicionado a todos os aplicativos de IA. No ResourceMon, em Preferências > Agentes de IA, você vê o que foi adicionado.
ptbr.ServiceTask=Instalar o serviço em segundo plano. Ele registra o histórico enquanto o ResourceMon está fechado e mostra o uso de rede e disco de cada programa. Com o driver PawnIO, também mostra dados de sensores, como temperaturas e velocidades das ventoinhas. O Windows pedirá a permissão de um administrador. Você pode removê-lo depois nas Preferências.
ptbr.Optional=Opcional:
ptbr.ServiceInstalling=Instalando o serviço em segundo plano...
ptbr.ServiceFailed=O ResourceMon foi instalado, mas o serviço em segundo plano não. Você pode tentar novamente no ResourceMon, em Preferências > Serviço em segundo plano.
ptbr.ServiceKept=O serviço em segundo plano do ResourceMon ainda está instalado. Para removê-lo, primeiro abra o ResourceMon e use Preferências > Serviço em segundo plano.
ptbr.UninstallAnyway=Desinstalar o ResourceMon e manter o serviço?
ru.PathTask=Запускать командную строку как «resourcemon» из любой папки (добавляет в PATH)
ru.McpTask=Разрешить Claude Code, Codex, LM Studio и Jan читать то, что знает ResourceMon, если они установлены (добавляет в них его MCP-сервер)
ru.McpFailed=ResourceMon установлен, но его не удалось добавить во все ИИ-приложения. Что добавлено, видно в ResourceMon: Настройки > ИИ-агенты.
ru.ServiceTask=Установить фоновую службу. Она записывает историю, пока ResourceMon закрыт, и показывает использование сети и дисков каждой программой. С драйвером PawnIO она также показывает данные датчиков, например температуру и скорость вентиляторов. Windows запросит разрешение администратора. Её можно удалить позже в настройках.
ru.Optional=Дополнительно:
ru.ServiceInstalling=Установка фоновой службы...
ru.ServiceFailed=ResourceMon установлен, а фоновая служба — нет. Можно попробовать ещё раз в ResourceMon: Настройки > Фоновая служба.
ru.ServiceKept=Фоновая служба ResourceMon всё ещё установлена. Чтобы удалить её, сначала откройте ResourceMon и перейдите в раздел Настройки > Фоновая служба.
ru.UninstallAnyway=Удалить ResourceMon и оставить службу?
zhhans.PathTask=在任意文件夹中以“resourcemon”运行命令行（添加到 PATH）
zhhans.McpTask=如果已安装 Claude Code、Codex、LM Studio 和 Jan，允许它们读取 ResourceMon 所掌握的信息（为其添加 MCP 服务器）
zhhans.McpFailed=ResourceMon 已安装，但未能添加到所有 AI 应用。可以在 ResourceMon 的“设置”>“AI 代理”中查看已添加的内容。
zhhans.ServiceTask=安装后台服务。它会在 ResourceMon 关闭时记录历史，并显示每个程序的网络和磁盘使用情况。如有 PawnIO 驱动程序，还会显示温度和风扇转速等传感器数据。Windows 会请求管理员许可。以后可以在“设置”中移除。
zhhans.Optional=可选：
zhhans.ServiceInstalling=正在安装后台服务...
zhhans.ServiceFailed=ResourceMon 已安装，但后台服务未安装。可以在 ResourceMon 的“设置”>“后台服务”中重试。
zhhans.ServiceKept=ResourceMon 的后台服务仍处于安装状态。要移除它，请先打开 ResourceMon，然后使用“设置”>“后台服务”。
zhhans.UninstallAnyway=卸载 ResourceMon 并保留该服务吗？

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked
Name: "path"; Description: "{cm:PathTask}"
Name: "mcp"; Description: "{cm:McpTask}"; Flags: unchecked
Name: "service"; Description: "{cm:ServiceTask}"; GroupDescription: "{cm:Optional}"; Flags: unchecked; Check: not HasService

[Files]
Source: "{#Root}\target\release\resourcemon-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\release\resourcemon.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\target\release\resourcemon-mcp.exe"; DestDir: "{app}"; Flags: ignoreversion
; Only lies here, until the task above or Preferences installs it as a service.
Source: "{#Root}\target\release\resourcemon-service.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Root}\THIRD-PARTY.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\ResourceMon"; Filename: "{app}\resourcemon-desktop.exe"
Name: "{userdesktop}\ResourceMon"; Filename: "{app}\resourcemon-desktop.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: path; Check: not OnPath
; The app writes this when it is told to start at sign-in.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "ResourceMon"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\resourcemon-desktop.exe"; Description: "{cm:LaunchProgram,ResourceMon}"; Flags: nowait postinstall skipifsilent
; After an update that the app started.
Filename: "{app}\resourcemon-desktop.exe"; Flags: nowait; Check: Reopen

[Code]
var
  TasksShown: Boolean;

function HasService: Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf64}\ResourceMon Background\resourcemon-service.exe'));
end;

{ Setup remembers the tasks of the last time. Someone who removed the service or the MCP server since then must choose it again. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID <> wpSelectTasks) or TasksShown then
    Exit;
  TasksShown := True;
  WizardSelectTasks('!service,!mcp');
end;

{ Not in a silent update, which must not ask for an administrator, nor add again what someone removed. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep <> ssPostInstall) or WizardSilent then
    Exit;
  if WizardIsTaskSelected('mcp') then
    if not Exec(ExpandConstant('{app}\resourcemon.exe'), 'mcp add', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
      MsgBox(CustomMessage('McpFailed'), mbInformation, MB_OK);
  if not WizardIsTaskSelected('service') then
    Exit;
  WizardForm.StatusLabel.Caption := CustomMessage('ServiceInstalling');
  if not Exec(ExpandConstant('{app}\resourcemon-service.exe'), 'ask-install', '', SW_HIDE, ewWaitUntilTerminated, Code) or (Code <> 0) then
    MsgBox(CustomMessage('ServiceFailed'), mbInformation, MB_OK);
end;

function Reopen: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:REOPEN|0}') = '1');
end;

{ The place of the folder in the user's PATH, or 0. Paths gets a semicolon at both ends. }
function Find(var Paths: string): Integer;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Paths) then
    Paths := '';
  Paths := ';' + Paths + ';';
  Result := Pos(';' + Lowercase(ExpandConstant('{app}')) + ';', Lowercase(Paths));
end;

function OnPath: Boolean;
var
  Paths: string;
begin
  Result := Find(Paths) > 0;
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  if HasService then
    Result := SuppressibleMsgBox(CustomMessage('ServiceKept') + #13#10#13#10 + CustomMessage('UninstallAnyway'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDYES) = IDYES;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Paths: string;
  Start, Code: Integer;
begin
  { While the program is still there. Otherwise the agents would go on looking for the server. }
  if CurUninstallStep = usUninstall then
    Exec(ExpandConstant('{app}\resourcemon.exe'), 'mcp remove', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if CurUninstallStep <> usPostUninstall then
    Exit;
  Start := Find(Paths);
  if Start = 0 then
    Exit;
  Delete(Paths, Start, Length(ExpandConstant('{app}')) + 1);
  RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Copy(Paths, 2, Length(Paths) - 2));
end;
