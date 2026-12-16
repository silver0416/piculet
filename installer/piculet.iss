; Piculet 的安裝版（Piculet-Setup.exe）。只裝給目前使用者，不需要系統管理員權限。
;
; 編譯（scripts/release.ps1 會自動執行）：
;   ISCC.exe /DAppVersion=0.1.0 /DSourceExe=dist\Piculet.exe /DLicensesHtml=dist\THIRD-PARTY-LICENSES.html /Odist installer\piculet.iss
; 相對路徑可以相對於這個資料夾或 repo 根目錄。需要 Inno Setup 6.2 以上；6.2.2 到 7.x 都要能編。
; 這個檔案含中日文，必須存成 UTF-8 with BOM（6.2.2 不認得沒有 BOM 的 UTF-8）。
;
; 下面這些定義都可以用 /D 覆寫，預設就是正式值。測試時改用別的名字，才不會動到已經裝好的 Piculet：
;   AppName       顯示名稱、開始功能表捷徑的檔名、預設安裝資料夾的名稱
;   AppId         解除安裝登錄機碼（{AppId}_is1）。程式用同一個值找安裝版，正式值不能改
;   ServiceClass  要關閉的執行中 Piculet 的視窗類別
;   RunValue      解除安裝時檢查的開機啟動值（HKCU\Software\Microsoft\Windows\CurrentVersion\Run）
;   DataDirName   解除安裝時可選擇刪除的 %APPDATA%\<名稱> 與 %LOCALAPPDATA%\<名稱>
;   OutputName    輸出檔名（不含 .exe）
;   Theme         外觀：dynamic（跟隨系統的深淺色，預設）、light、dark。只在 Inno Setup 6.6 以上有作用，
;                 讓人不改系統設定也能分別看淺色與深色

#if Ver < EncodeVer(6, 2, 0)
  #error Inno Setup 6.2 or later is required: https://jrsoftware.org/isdl.php
#endif

#ifndef AppVersion
  #error Pass the version with /DAppVersion=x.y.z
#endif
#ifndef SourceExe
  #error Pass the executable with /DSourceExe=path\to\Piculet.exe
#endif
#ifndef LicensesHtml
  #error Pass the license notices with /DLicensesHtml=path\to\THIRD-PARTY-LICENSES.html
#endif

#ifndef AppName
  #define AppName "Piculet"
#endif
#ifndef AppId
  #define AppId "{A622F197-E8EC-40DA-93C9-58F7E7A573F6}"
#endif
#ifndef ServiceClass
  #define ServiceClass "Piculet.SystemService"
#endif
#ifndef RunValue
  #define RunValue "Piculet"
#endif
#ifndef DataDirName
  #define DataDirName "Piculet"
#endif
#ifndef OutputName
  #define OutputName "Piculet-Setup"
#endif
#ifndef Theme
  #define Theme "dynamic"
#endif
#if Theme != "dynamic" && Theme != "light" && Theme != "dark"
  #error Theme must be dynamic, light or dark
#endif
#if Theme != "dynamic" && Ver < EncodeVer(6, 6, 0)
  #pragma warning "Theme=" + Theme + " needs Inno Setup 6.6 or later; this compiler always builds the light look"
#endif

; 精靈的圖片：imagesuild.py 產生，100%–250% DPI 各一張（改了 assetsrand 的標誌就重跑它）。
#define Images(str Name) \
  "images\" + Name + "-100.bmp,images\" + Name + "-125.bmp,images\" + Name + "-150.bmp,images\" + Name + "-175.bmp," + \
  "images\" + Name + "-200.bmp,images\" + Name + "-225.bmp,images\" + Name + "-250.bmp"

; 解除安裝時會把 %APPDATA%\<DataDirName> 整個刪掉，所以只接受單純的資料夾名稱。
#if DataDirName == "" || DataDirName == "." || DataDirName == ".." || Pos("\", DataDirName) > 0 || Pos("/", DataDirName) > 0 || Pos(":", DataDirName) > 0
  #error DataDirName must be a plain folder name
#endif
; 這些值會放進 [Code] 的字串與 {cm:...} 的參數裡。
#if Pos("'", AppName + ServiceClass + RunValue + DataDirName) > 0 || Pos(",", AppName) > 0 || Pos("{", AppName) > 0 || Pos("}", AppName) > 0
  #error AppName, ServiceClass, RunValue and DataDirName must not contain quotes, and AppName must not contain commas or braces
#endif

; 相對路徑先找這個資料夾，再找 repo 根目錄。
#define RepoRoot AddBackslash(SourcePath) + "..\"
#define Resolve(str Path) FileExists(Path) ? Path : FileExists(RepoRoot + Path) ? RepoRoot + Path : ""
#define SourceExeFile Resolve(SourceExe)
#define LicensesFile Resolve(LicensesHtml)
#if SourceExeFile == ""
  #pragma error "SourceExe was not found: " + SourceExe
#endif
#if LicensesFile == ""
  #pragma error "LicensesHtml was not found: " + LicensesHtml
#endif

; 檔案版本資訊只能是數字：0.2.0-beta.1 取 0.2.0。
#define NumericVersion AppVersion
#if Pos("-", NumericVersion) > 0
  #define NumericVersion Copy(NumericVersion, 1, Pos("-", NumericVersion) - 1)
#endif
#if Pos("+", NumericVersion) > 0
  #define NumericVersion Copy(NumericVersion, 1, Pos("+", NumericVersion) - 1)
#endif

; 繁體中文與簡體中文從 Inno Setup 7.0.2 起才是內建語言。編譯器有內建就用內建的（訊息齊全、跟著編譯器更新）；
; 沒有（Inno Setup 6，包括 GitHub runner 的 6.7.1）才用 installer\languages 裡 6.2.2 時期的非官方版本
; （來源見那裡的 README.md）。兩邊都沒有就不加入該語言，並發出警告。
#if FileExists(AddBackslash(CompilerPath) + "Languages\ChineseTraditional.isl")
  #define TraditionalIsl "compiler:Languages\ChineseTraditional.isl"
#elif FileExists(AddBackslash(SourcePath) + "languages\ChineseTraditional.isl")
  #define TraditionalIsl "languages\ChineseTraditional.isl"
#else
  #pragma warning "ChineseTraditional.isl was not found: Traditional Chinese is left out of this installer"
#endif
#if FileExists(AddBackslash(CompilerPath) + "Languages\ChineseSimplified.isl")
  #define SimplifiedIsl "compiler:Languages\ChineseSimplified.isl"
#elif FileExists(AddBackslash(SourcePath) + "languages\ChineseSimplified.isl")
  #define SimplifiedIsl "languages\ChineseSimplified.isl"
#else
  #pragma warning "ChineseSimplified.isl was not found: Simplified Chinese is left out of this installer"
#endif

[Setup]
AppId={#StringChange(AppId, "{", "{{")}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=silver0416
AppPublisherURL=https://github.com/silver0416/piculet
AppSupportURL=https://github.com/silver0416/piculet
AppUpdatesURL=https://github.com/silver0416/piculet/releases
AppCopyright=Copyright 2026 silver0416
VersionInfoVersion={#NumericVersion}
VersionInfoProductVersion={#NumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoCompany=silver0416
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} Setup
VersionInfoCopyright=Copyright 2026 silver0416
VersionInfoOriginalFileName={#OutputName}.exe

; 只裝給目前使用者，不提權。
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#AppName}
UsePreviousAppDir=yes
MinVersion=10.0.19041
#if Ver >= EncodeVer(6, 3, 0)
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#else
; 6.2.2 沒有 x64compatible：先允許 ARM64，再由 InitializeSetup 擋掉不能執行 x64 程式的 Windows 10 on ARM。
ArchitecturesAllowed=x64 arm64
ArchitecturesInstallIn64BitMode=x64 arm64
#endif

; 精靈只有「選擇附加工作（桌面捷徑）→ 準備安裝 → 安裝 → 完成」。
; 外觀：Inno Setup 6.6 以上跟隨系統的深淺色，用 Windows 11 風格（windows11 是內建深色樣式的淺色版）；
; 舊版是淺色的 modern。
#if Ver >= EncodeVer(6, 6, 0)
WizardStyle=modern {#Theme} windows11
#else
WizardStyle=modern
#endif
DisableWelcomePage=yes
DisableDirPage=yes
DisableProgramGroupPage=yes
ShowLanguageDialog=no
LanguageDetectionMethod=uilanguage

; 執行中的 Piculet 由 [Code] 自己關（只關從安裝資料夾執行的那一個），不用 Restart Manager。
CloseApplications=no
RestartApplications=no

SetupIconFile=..\resources\app.ico
; 完成頁左側的大圖：深色底的標誌與字標，深淺色共用。比例和區域一樣是 164:314，照 Inno 預設縮放也不會變形。
WizardImageFile={#Images("large")}
; 右上角的標誌小圖：淺色是白底，深色是深色樣式標題區的底色（#2b2b2b）並描外框。
; 小圖的尺寸照 6.2.2 說明文件的建議，不是正方形，所以由 InitializeWizard 讓它只置中、不縮放（見 [Code]），
; 空出來的地方用 WizardSmallImageBackColor 補上，和圖的底色相同。
; 強制深色（Theme=dark）不看 DynamicDark 的設定，所以直接換成深色的圖與顏色。
#if Theme == "dark" && Ver >= EncodeVer(6, 6, 0)
WizardSmallImageFile={#Images("small-dark")}
#else
WizardSmallImageFile={#Images("small")}
#endif
#if Ver >= EncodeVer(6, 6, 0)
  #if Theme == "dark"
WizardSmallImageBackColor=#2b2b2b
  #else
WizardSmallImageBackColor=#ffffff
  #endif
WizardImageBackColor=#12161c
  #if Theme == "dynamic"
WizardSmallImageFileDynamicDark={#Images("small-dark")}
WizardSmallImageBackColorDynamicDark=#2b2b2b
WizardImageFileDynamicDark={#Images("large")}
WizardImageBackColorDynamicDark=#12161c
  #endif
#endif
; windows11 的淺色預設是米白，設回純白（6.7 起才有這個指令）。深色用樣式本身的底色。
#if Ver >= EncodeVer(6, 7, 0)
  #if Theme != "dark"
WizardBackColor=#ffffff
  #endif
  #if Theme == "dynamic"
WizardBackColorDynamicDark=none
  #endif
#endif
UninstallDisplayIcon={app}\Piculet.exe
UninstallDisplayName={#AppName}
OutputDir=..\target\installer
OutputBaseFilename={#OutputName}
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
#ifdef TraditionalIsl
Name: "zhtw"; MessagesFile: "{#TraditionalIsl}"
#endif
#ifdef SimplifiedIsl
Name: "zhcn"; MessagesFile: "{#SimplifiedIsl}"
#endif
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"

[CustomMessages]
; %1 是 AppName。沒有翻譯的語言用這裡的英文。
CloseFailedSetup=%1 is running and Setup could not close it. Exit %1 from the system tray, then try again.
CloseFailedUninstall=%1 is running and cannot be uninstalled. Exit %1 from the system tray, then try again.
DeleteUserData=Also delete %1's settings, translation memory, and downloaded OCR models?%n%nChoose No to keep them for a future installation.
#ifdef TraditionalIsl
zhtw.CloseFailedSetup=%1 正在執行，安裝程式無法將其關閉。請從系統匣結束 %1 後再試一次。
zhtw.CloseFailedUninstall=%1 正在執行，無法解除安裝。請從系統匣結束 %1 後再試一次。
zhtw.DeleteUserData=是否一併刪除 %1 的設定、翻譯記憶與已下載的 OCR 模型？%n%n選擇「否」會保留這些資料，日後重新安裝時可繼續使用。
; 內建的繁體中文語言檔把這兩句寫成「圖示」，這裡和 README 一樣稱為「捷徑」。
zhtw.CreateDesktopIcon=建立桌面捷徑(&D)
zhtw.AdditionalIcons=其他捷徑：
#endif
#ifdef SimplifiedIsl
zhcn.CloseFailedSetup=%1 正在运行，安装程序无法将其关闭。请从系统托盘退出 %1 后再试一次。
zhcn.CloseFailedUninstall=%1 正在运行，无法卸载。请从系统托盘退出 %1 后再试一次。
zhcn.DeleteUserData=是否同时删除 %1 的设置、翻译记忆和已下载的 OCR 模型？%n%n选择“否”将保留这些数据，日后重新安装时可继续使用。
#endif
ja.CloseFailedSetup=%1 が実行中ですが、セットアップから終了させることができませんでした。通知領域から %1 を終了してから、もう一度お試しください。
ja.CloseFailedUninstall=%1 が実行中のため、アンインストールできません。通知領域から %1 を終了してから、もう一度お試しください。
ja.DeleteUserData=%1 の設定、翻訳メモリ、ダウンロード済みの OCR モデルも削除しますか？%n%n「いいえ」を選ぶと、これらのデータは保持され、再インストール後も引き続き使用できます。

[Files]
Source: "{#SourceExeFile}"; DestDir: "{app}"; DestName: "Piculet.exe"; Flags: ignoreversion
Source: "{#LicensesFile}"; DestDir: "{app}"; DestName: "THIRD-PARTY-LICENSES.html"; Flags: ignoreversion

[Tasks]
; 預設不勾；升級時沿用上次的選擇（靜默升級也是）。第一次靜默安裝要帶 /TASKS="desktopicon" 才會建立。
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Icons]
; 開始功能表捷徑直接放在「程式集」底下，不建資料夾；桌面捷徑要勾選附加工作才建立。
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\Piculet.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\Piculet.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\Piculet.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: postinstall nowait skipifsilent
; 靜默安裝時只把這次關掉的 Piculet 開回來，而且只在系統匣待命。
Filename: "{app}\Piculet.exe"; Parameters: "--background"; Flags: nowait; Check: ShouldRestartInBackground

[UninstallDelete]
; 程式內更新留在執行檔旁邊的檔案（crates/st-update/src/files.rs）：下載中的新版、換下來的舊版、測試能否寫入的暫存檔。
; 只刪這些名稱，不清整個資料夾：安裝資料夾可能被 /DIR= 指到放著別的檔案的地方。
Type: files; Name: "{app}\.Piculet-*.download"
Type: files; Name: "{app}\.Piculet-*.old"
Type: files; Name: "{app}\.Piculet-*.probe"
Type: dirifempty; Name: "{app}"

[Code]
const
  WM_CLOSE = $0010;
  SYNCHRONIZE = $00100000;
  PROCESS_QUERY_LIMITED_INFORMATION = $1000;
  WAIT_OBJECT_0 = 0;
  CloseTimeoutMs = 15000;
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

type
  TCloseResult = (crNotRunning, crClosed, crStillRunning);

var
  { 這次安裝關掉了執行中的已安裝版本。 }
  ClosedRunningCopy: Boolean;

function GetWindowThreadProcessId(Wnd: HWND; var ProcessId: Cardinal): Cardinal;
  external 'GetWindowThreadProcessId@user32.dll stdcall';
function OpenProcess(DesiredAccess: Cardinal; InheritHandle: Integer; ProcessId: Cardinal): THandle;
  external 'OpenProcess@kernel32.dll stdcall';
function QueryFullProcessImageName(Process: THandle; Flags: Cardinal; ExeName: String; var Size: Cardinal): Integer;
  external 'QueryFullProcessImageNameW@kernel32.dll stdcall';
function WaitForSingleObject(Handle: THandle; Milliseconds: Cardinal): Cardinal;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): Integer;
  external 'CloseHandle@kernel32.dll stdcall';

{ 自訂訊息，%1 換成 AppName。 }
function AppMessage(const Name: String): String;
begin
  Result := ExpandConstant('{cm:' + Name + ',{#AppName}}');
end;

function InstalledExe: String;
begin
  Result := ExpandConstant('{app}\Piculet.exe');
end;

{ 程序的執行檔完整路徑；取不到就是空字串。 }
function ProcessImagePath(Process: THandle): String;
var
  Size: Cardinal;
begin
  Size := 32768;
  SetLength(Result, Size);
  if QueryFullProcessImageName(Process, 0, Result, Size) <> 0 then
    SetLength(Result, Size)
  else
    Result := '';
end;

{ 找到從安裝資料夾執行的 Piculet 就請它結束（WM_CLOSE），最多等 CloseTimeoutMs。
  別處的 Piculet（使用者的免安裝版）、取不到路徑的都當作不是我們的，不碰。絕不強制結束。 }
function CloseInstalledCopy: TCloseResult;
var
  Wnd: HWND;
  ProcessId: Cardinal;
  Process: THandle;
  Path: String;
begin
  Result := crNotRunning;
  Wnd := FindWindowByClassName('{#ServiceClass}');
  if Wnd = 0 then
    Exit;
  ProcessId := 0;
  GetWindowThreadProcessId(Wnd, ProcessId);
  if ProcessId = 0 then
    Exit;
  Process := OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION or SYNCHRONIZE, 0, ProcessId);
  if Process = 0 then
  begin
    Log(Format('Cannot open process %d; leaving it alone', [ProcessId]));
    Exit;
  end;
  Path := ProcessImagePath(Process);
  if (Path = '') or (CompareText(Path, InstalledExe) <> 0) then
    Log(Format('Piculet is running from "%s", not from this installation; leaving it alone', [Path]))
  else if not PostMessage(Wnd, WM_CLOSE, 0, 0) then
  begin
    Log('Could not ask the running Piculet to exit');
    Result := crStillRunning;
  end
  else if WaitForSingleObject(Process, CloseTimeoutMs) = WAIT_OBJECT_0 then
  begin
    Log('Closed the running Piculet');
    Result := crClosed;
  end
  else
  begin
    Log('The running Piculet did not exit in time');
    Result := crStillRunning;
  end;
  CloseHandle(Process);
end;

{ 右上角的小圖只置中、不縮放：圖的尺寸照 6.2.2 說明文件的建議，不是正方形，區域卻是正方形（6.4 起），
  縮放就會變形。圖比區域小時空出的地方用 WizardSmallImageBackColor 補上，比區域大時只裁到留白。
  完成頁的大圖和區域同比例，照預設縮放。精靈和解除安裝視窗都有小圖。 }
procedure KeepSmallImageSize(Image: TBitmapImage);
begin
  Image.Center := True;
  Image.Stretch := False;
end;

procedure InitializeWizard;
begin
  KeepSmallImageSize(WizardForm.WizardSmallBitmapImage);
end;

procedure InitializeUninstallProgressForm;
begin
  KeepSmallImageSize(UninstallProgressForm.WizardSmallBitmapImage);
end;

#if Ver < EncodeVer(6, 3, 0)
{ 6.2.2 用「x64 arm64」允許 ARM64：Windows 10 on ARM 不能執行 x64 程式，在這裡擋掉（Windows 11 是組建 22000 起）。 }
function InitializeSetup: Boolean;
var
  Version: TWindowsVersion;
begin
  Result := True;
  if IsArm64 then
  begin
    GetWindowsVersionEx(Version);
    if Version.Build < 22000 then
    begin
      SuppressibleMsgBox(FmtMessage(SetupMessage(msgOnlyOnTheseArchitectures), ['x64']), mbCriticalError, MB_OK, IDOK);
      Result := False;
    end;
  end;
end;
#endif

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Closing: TCloseResult;
begin
  Result := '';
  ClosedRunningCopy := False;
  repeat
    Closing := CloseInstalledCopy;
    if Closing = crClosed then
      ClosedRunningCopy := True;
    if Closing = crStillRunning then
      { 靜默安裝不顯示視窗，直接停止；結束碼 7。 }
      if WizardSilent or (MsgBox(AppMessage('CloseFailedSetup'), mbError, MB_RETRYCANCEL) <> IDRETRY) then
      begin
        Result := AppMessage('CloseFailedSetup');
        Exit;
      end;
  until Closing <> crStillRunning;
end;

function ShouldRestartInBackground: Boolean;
begin
  Result := WizardSilent and ClosedRunningCopy;
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while CloseInstalledCopy = crStillRunning do
    if UninstallSilent or (MsgBox(AppMessage('CloseFailedUninstall'), mbError, MB_RETRYCANCEL) <> IDRETRY) then
    begin
      Log('Uninstall stopped: Piculet is still running');
      Result := False;
      Exit;
    end;
end;

{ 開機啟動的命令（"<路徑>" --background）是不是指向這次安裝的 Piculet.exe。 }
function PointsToInstalledExe(Command: String): Boolean;
var
  Exe: String;
begin
  Command := Trim(Command);
  Exe := InstalledExe;
  if Copy(Command, 1, 1) = '"' then
    Result := CompareText(Copy(Command, 1, Length(Exe) + 2), '"' + Exe + '"') = 0
  else
    Result := (CompareText(Command, Exe) = 0) or (CompareText(Copy(Command, 1, Length(Exe) + 1), Exe + ' ') = 0);
end;

{ 開機啟動指向這次安裝的才刪；指向別處（免安裝版）就留著。 }
procedure RemoveOwnAutostart;
var
  Command: String;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, RunKey, '{#RunValue}', Command) then
    Exit;
  if PointsToInstalledExe(Command) then
  begin
    if RegDeleteValue(HKEY_CURRENT_USER, RunKey, '{#RunValue}') then
      Log('Removed the startup entry')
    else
      Log('Could not remove the startup entry');
  end
  else
    Log(Format('The startup entry points to "%s", not to this installation; keeping it', [Command]));
end;

{ Path 是 Folder 本身或在它裡面。 }
function IsInside(Path, Folder: String): Boolean;
begin
  Path := AddBackslash(Path);
  Folder := AddBackslash(Folder);
  Result := CompareText(Copy(Path, 1, Length(Folder)), Folder) = 0;
end;

{ 設定與翻譯記憶（%APPDATA%\Piculet）和 OCR 模型（%LOCALAPPDATA%\Piculet）：問過、按「是」才刪。 }
procedure AskToDeleteUserData;
var
  Roaming, Local, App: String;
begin
  Roaming := ExpandConstant('{userappdata}');
  Local := ExpandConstant('{localappdata}');
  App := ExpandConstant('{app}');
  if (Roaming = '') or (Local = '') or (App = '') then
    Exit;
  Roaming := AddBackslash(Roaming) + '{#DataDirName}';
  Local := AddBackslash(Local) + '{#DataDirName}';
  if not DirExists(Roaming) and not DirExists(Local) then
    Exit;
  if IsInside(App, Roaming) or IsInside(App, Local) then
  begin
    Log('The installation folder is inside a data folder; keeping the data');
    Exit;
  end;
  if MsgBox(AppMessage('DeleteUserData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) <> IDYES then
    Exit;
  if DirExists(Roaming) and not DelTree(Roaming, True, True, True) then
    Log('Could not delete ' + Roaming);
  if DirExists(Local) and not DelTree(Local, True, True, True) then
    Log('Could not delete ' + Local);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    RemoveOwnAutostart;
    { 靜默解除安裝一律保留使用者資料。 }
    if not UninstallSilent then
      AskToDeleteUserData;
  end;
end;
