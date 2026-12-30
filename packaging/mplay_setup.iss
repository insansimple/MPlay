; Skrip installer Inno Setup 6 untuk MPlay v1.0.0 (Windows x64)
; Jalankan lewat: ISCC.exe packaging\mplay_setup.iss (setelah staging dist\win64\MPlay-v1.0.0)

#define MyAppName "MPlay"
#ifndef MyAppVersion
  #define MyAppVersion "1.5.0"
#endif
#define MyAppPublisher "MPlay Contributors"
#define MyAppURL "https://github.com/insansimple/MPlay"
#define MyAppExeName "media_player.exe"
#define MyStageDir "..\dist\win64\MPlay-v" + MyAppVersion

[Setup]
AppId={{8D6B4F71-5D1B-4C4B-9C4D-7F3E21A00100}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
LicenseFile=..\LICENSE
SetupIconFile=..\ui\assets\mplay.ico
OutputDir=..\dist\win64
OutputBaseFilename=MPlay-v{#MyAppVersion}-win64-setup
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\mplay.ico
PrivilegesRequired=lowest
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "contextmenu"; Description: "Tambahkan menu klik-kanan Explorer (Putar / Tambahkan ke Antrean MPlay)"; GroupDescription: "Integrasi Windows Explorer:"; Flags: unchecked
Name: "chromenativehost"; Description: "Daftarkan integrasi Ekstensi Chrome MPlay Web Grabber (Native Messaging)"; GroupDescription: "Integrasi Browser:"

[Files]
Source: "{#MyStageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs; Excludes: "*.bin,*.gguf,*.part,*.db*"
Source: "..\extensions\mplay-chrome-extension\*"; DestDir: "{app}\chrome-extension"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\mplay.ico"; AppUserModelID: "MPlay.Desktop"
Name: "{group}\Uninstall {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\mplay.ico"; AppUserModelID: "MPlay.Desktop"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Google\Chrome\NativeMessagingHosts\com.mplay.downloader"; Flags: uninsdeletekey; Tasks: chromenativehost
Root: HKCU; Subkey: "Software\Microsoft\Edge\NativeMessagingHosts\com.mplay.downloader"; Flags: uninsdeletekey; Tasks: chromenativehost
Root: HKCU; Subkey: "Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\com.mplay.downloader"; Flags: uninsdeletekey; Tasks: chromenativehost
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\MPlay.Desktop"; ValueType: string; ValueName: "DisplayName"; ValueData: "{#MyAppName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\MPlay.Desktop"; ValueType: string; ValueName: "IconUri"; ValueData: "{app}\mplay.ico"
Root: HKCU; Subkey: "Software\Classes\*\shell\MPlay.Play"; ValueType: string; ValueData: "Putar dengan MPlay"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\MPlay.Play"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\mplay.ico"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\MPlay.Play\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\MPlay.Enqueue"; ValueType: string; ValueData: "Tambahkan ke Antrean MPlay"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\MPlay.Enqueue"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\mplay.ico"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\*\shell\MPlay.Enqueue\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" --enqueue ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\MPlay.Play"; ValueType: string; ValueData: "Putar Folder dengan MPlay"; Flags: uninsdeletekey; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\MPlay.Play"; ValueType: string; ValueName: "Icon"; ValueData: "{app}\mplay.ico"; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Directory\shell\MPlay.Play\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" --enqueue ""%1"""; Tasks: contextmenu
Root: HKCU; Subkey: "Software\Classes\Applications\{#MyAppExeName}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#MyAppName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Applications\{#MyAppExeName}\DefaultIcon"; ValueType: string; ValueData: "{app}\mplay.ico"
Root: HKCU; Subkey: "Software\Classes\Applications\{#MyAppExeName}\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\MPlay.Media"; ValueType: string; ValueData: "Berkas Media MPlay"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\MPlay.Media"; ValueType: string; ValueName: "FriendlyTypeName"; ValueData: "Berkas Media MPlay"
Root: HKCU; Subkey: "Software\Classes\MPlay.Media\DefaultIcon"; ValueType: string; ValueData: "{app}\mplay.ico"
Root: HKCU; Subkey: "Software\Classes\MPlay.Media\shell\open\command"; ValueType: string; ValueData: """{app}\{#MyAppExeName}"" ""%1"""
Root: HKCU; Subkey: "Software\MPlay\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#MyAppName}"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\MPlay\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "All-in-one desktop media suite"
Root: HKCU; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#MyAppName}"; ValueData: "Software\MPlay\Capabilities"; Flags: uninsdeletevalue

; Asosiasi Open With untuk video, audio, gambar, playlist, PDF, dan Markdown/teks
#sub RegisterExt
Root: HKCU; Subkey: "Software\Classes\Applications\{#MyAppExeName}\SupportedTypes"; ValueType: string; ValueName: "{#Ext}"; ValueData: ""
Root: HKCU; Subkey: "Software\Classes\{#Ext}\OpenWithProgids"; ValueType: string; ValueName: "MPlay.Media"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\MPlay\Capabilities\FileAssociations"; ValueType: string; ValueName: "{#Ext}"; ValueData: "MPlay.Media"
#endsub

#define Ext ".mp4"
#expr RegisterExt
#define Ext ".mkv"
#expr RegisterExt
#define Ext ".webm"
#expr RegisterExt
#define Ext ".avi"
#expr RegisterExt
#define Ext ".mov"
#expr RegisterExt
#define Ext ".flv"
#expr RegisterExt
#define Ext ".wmv"
#expr RegisterExt
#define Ext ".ts"
#expr RegisterExt
#define Ext ".m2ts"
#expr RegisterExt
#define Ext ".ogv"
#expr RegisterExt
#define Ext ".mp3"
#expr RegisterExt
#define Ext ".flac"
#expr RegisterExt
#define Ext ".wav"
#expr RegisterExt
#define Ext ".aac"
#expr RegisterExt
#define Ext ".m4a"
#expr RegisterExt
#define Ext ".ogg"
#expr RegisterExt
#define Ext ".opus"
#expr RegisterExt
#define Ext ".alac"
#expr RegisterExt
#define Ext ".wma"
#expr RegisterExt
#define Ext ".ape"
#expr RegisterExt
#define Ext ".aiff"
#expr RegisterExt
#define Ext ".mka"
#expr RegisterExt
#define Ext ".jpg"
#expr RegisterExt
#define Ext ".jpeg"
#expr RegisterExt
#define Ext ".png"
#expr RegisterExt
#define Ext ".webp"
#expr RegisterExt
#define Ext ".gif"
#expr RegisterExt
#define Ext ".bmp"
#expr RegisterExt
#define Ext ".tiff"
#expr RegisterExt
#define Ext ".tif"
#expr RegisterExt
#define Ext ".ico"
#expr RegisterExt
#define Ext ".avif"
#expr RegisterExt
#define Ext ".heic"
#expr RegisterExt
#define Ext ".heif"
#expr RegisterExt
#define Ext ".jxl"
#expr RegisterExt
#define Ext ".svg"
#expr RegisterExt
#define Ext ".cr2"
#expr RegisterExt
#define Ext ".nef"
#expr RegisterExt
#define Ext ".arw"
#expr RegisterExt
#define Ext ".dng"
#expr RegisterExt
#define Ext ".psd"
#expr RegisterExt
#define Ext ".exr"
#expr RegisterExt
#define Ext ".hdr"
#expr RegisterExt
#define Ext ".m3u"
#expr RegisterExt
#define Ext ".m3u8"
#expr RegisterExt
#define Ext ".pdf"
#expr RegisterExt
#define Ext ".md"
#expr RegisterExt
#define Ext ".markdown"
#expr RegisterExt
#define Ext ".txt"
#expr RegisterExt

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--register-chrome-host"; Flags: runhidden waituntilterminated; Tasks: chromenativehost
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
