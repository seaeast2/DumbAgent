; Generated definitions and the exact verified ZIP file list.
#ifndef StageDir
  #error Run scripts\installer-windows.bat to build and verify the release first.
#endif
#include StageDir + "\payload.iss"

[Setup]
AppId=seaeast2.DumbAgent
AppName=DumbAgent
AppVersion={#AgentVersion}
DefaultDirName={localappdata}\Programs\DumbAgent
DefaultGroupName=DumbAgent
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\dumbagent-desktop.exe
SetupIconFile=..\apps\desktop\assets\dumbagent.ico
OutputDir=..\target\package\release
OutputBaseFilename={#PackageName}-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
#if FileExists(AddBackslash(CompilerPath) + "Languages\Korean.isl")
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
#endif

[Dirs]
Name: "{app}\models"; Flags: uninsneveruninstall
Name: "{localappdata}\DumbAgentWorkspace"; Flags: uninsneveruninstall

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Icons]
Name: "{group}\DumbAgent"; Filename: "{app}\dumbagent-desktop.exe"; WorkingDir: "{localappdata}\DumbAgentWorkspace"
Name: "{userdesktop}\DumbAgent"; Filename: "{app}\dumbagent-desktop.exe"; WorkingDir: "{localappdata}\DumbAgentWorkspace"; Tasks: desktopicon
