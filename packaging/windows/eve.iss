; Eve Windows 설치 프로그램 (Inno Setup 6). CI가 `iscc /DAppVersion=0.1.0 packaging\windows\eve.iss`로 만든다.
; - 사용자 폴더에 설치한다 (관리자 권한 없이, 자동 업데이트도 묻지 않고 된다)
; - 조용히 설치(/SILENT)한 경우 끝나고 Eve를 다시 켠다 (자동 업데이트). /NOLAUNCH=1이면 켜지 않는다 (CI 시험 설치)

#ifndef CefDir
  #error CefDir가 필요합니다 (iscc /DCefDir=<CEF 폴더>)
#endif
#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{1ADD9AEE-47F7-4A6F-A074-004F486A25B6}
AppName=Eve
AppVersion={#AppVersion}
AppVerName=Eve {#AppVersion}
AppPublisher=Eve
AppPublisherURL=https://github.com/mugummy/eve
AppSupportURL=https://github.com/mugummy/eve/issues
AppUpdatesURL=https://github.com/mugummy/eve/releases
DefaultDirName={localappdata}\Programs\Eve
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=Eve-{#AppVersion}-windows-x64-setup
SetupIconFile=..\..\assets\icon\eve.ico
UninstallDisplayIcon={app}\eve.exe
UninstallDisplayName=Eve
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
LicenseFile=..\..\LICENSE

[Languages]
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\..\target\release\eve.exe"; DestDir: "{app}"; Flags: ignoreversion
; 크롬 엔진(CEF) 파일: CI가 /DCefDir=<CEF 폴더>로 넘긴다 (헤더·빌드 파일은 빼고)
Source: "{#CefDir}\*"; DestDir: "{app}"; Excludes: "include\*,cmake\*,libcef_dll\*,CMakeLists.txt,archive.json,*.lib"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\docs\THIRD_PARTY.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Eve"; Filename: "{app}\eve.exe"
Name: "{autodesktop}\Eve"; Filename: "{app}\eve.exe"; Tasks: desktopicon

[Run]
; 보통 설치: 마지막 화면의 "Eve 실행" 선택지
Filename: "{app}\eve.exe"; Description: "{cm:LaunchProgram,Eve}"; Flags: nowait postinstall skipifsilent
; 자동 업데이트(조용히 설치): 끝나면 바로 다시 켠다
Filename: "{app}\eve.exe"; Flags: nowait; Check: RelaunchAfterSilent

[Code]
// 조용히 설치한 뒤 Eve를 다시 켤지: 자동 업데이트는 켜고, /NOLAUNCH=1(CI 시험 설치)은 켜지 않는다.
// CI는 설치가 끝나기를 기다리는데, 설치 프로그램이 켠 Eve까지 기다려 멈췄다
function RelaunchAfterSilent(): Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:NOLAUNCH|0}') <> '1');
end;
