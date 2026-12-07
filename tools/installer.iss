; Inno Setup 脚本 — Pic OCR Viewer
; 由 tools/package.py 调用 ISCC.exe 编译，payload 由打包脚本准备在 target/package/inno/payload/
; 关键：模型必须安装到 {app}\models 子目录，程序才能优先使用安装目录的模型而非 AppData。

#define MyAppName "Pic OCR Viewer"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "Pic OCR Viewer"
#define MyAppExeName "pic-ocr-viewer.exe"
#define MyAppId "{{8F3A1C2E-5B7D-4A90-9E11-6D2F4B8C0A77}"

[Setup]
AppId={#MyAppId}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
AllowNoIcons=yes
OutputDir=.
OutputBaseFilename=pic-ocr-viewer-{#MyAppVersion}-windows-x64-setup
SetupIconFile=payload\app.ico
UninstallDisplayIcon={app}\app.ico
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; 只写 HKCU 文件关联，不需要管理员提权
PrivilegesRequired=lowest
ChangesEnvironment=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "associate"; Description: "Register as default image viewer (PNG/JPG/etc.)"; GroupDescription: "Options:"; Flags: unchecked

[Files]
Source: "payload\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\onnxruntime.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "payload\app.ico"; DestDir: "{app}"; Flags: ignoreversion
; 重要：模型放到 {app}\models，与 exe 同级，程序优先从这里读取
Source: "payload\models\*"; DestDir: "{app}\models"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\app.ico"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\app.ico"; Tasks: desktopicon

[Registry]
; 注册图片打开方式（HKCU，免提权）。Windows 仍需用户在系统设置中最终确认默认程序。
Root: HKA; Subkey: "Software\Classes\PicOcrViewer.Image"; ValueType: string; ValueName: ""; ValueData: "Pic OCR Viewer"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\PicOcrViewer.Image\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\app.ico,0"
Root: HKA; Subkey: "Software\Classes\PicOcrViewer.Image\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.png\OpenWithProgids"; ValueType: string; ValueName: "PicOcrViewer.Image"; ValueData: ""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.jpg\OpenWithProgids"; ValueType: string; ValueName: "PicOcrViewer.Image"; ValueData: ""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.jpeg\OpenWithProgids"; ValueType: string; ValueName: "PicOcrViewer.Image"; ValueData: ""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.bmp\OpenWithProgids"; ValueType: string; ValueName: "PicOcrViewer.Image"; ValueData: ""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.gif\OpenWithProgids"; ValueType: string; ValueName: "PicOcrViewer.Image"; ValueData: ""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.webp\OpenWithProgids"; ValueType: string; ValueName: "PicOcrViewer.Image"; ValueData: ""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.tiff\OpenWithProgids"; ValueType: string; ValueName: "PicOcrViewer.Image"; ValueData: ""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\PicOcrViewer.Image"; ValueType: string; ValueName: "InstallPath"; ValueData: "{app}"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
