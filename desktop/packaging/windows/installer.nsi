Unicode true
RequestExecutionLevel user
!include "LogicLib.nsh"
!include "x64.nsh"
!include "MUI2.nsh"

Name "Radicle Desktop (Windows preview)"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\Programs\Radicle Desktop Preview"
SetCompressor lzma
!define WEBVIEW_KEY "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!define GUI "radicle-desktop.exe"
!define ARP "Software\Microsoft\Windows\CurrentVersion\Uninstall\RadicleDesktopPreview"
!define SCHEME "Software\Classes\rad"

!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "This build requires 64-bit Windows."
    Abort
  ${EndIf}
FunctionEnd

Function HasWebView2
  ; The 32-bit view resolves HKLM to WOW6432Node on a 64-bit OS.
  SetRegView 32
  ReadRegStr $0 HKLM "${WEBVIEW_KEY}" "pv"
  ${If} $0 == ""
  ${OrIf} $0 == "0.0.0.0"
    SetRegView 64
    ReadRegStr $0 HKCU "${WEBVIEW_KEY}" "pv"
    SetRegView 32
  ${EndIf}
  ${If} $0 == "0.0.0.0"
    StrCpy $0 ""
  ${EndIf}
FunctionEnd

Section "Radicle"
  ; This is the verified upstream 1.10.3 x64 MSI's ProductCode.
  System::Call 'msi::MsiQueryProductStateW(w "{4B65E716-0DA9-44B2-B42D-584FE484C76A}") i.r1'
  ${If} $1 == 5
    IfFileExists "$LOCALAPPDATA\Radicle\bin\rad.exe" 0 install_core
    IfFileExists "$LOCALAPPDATA\Radicle\bin\radicle-node.exe" 0 install_core
    IfFileExists "$LOCALAPPDATA\Radicle\bin\git-remote-rad.exe" core_ready install_core
  ${EndIf}

  install_core:
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File /oname=toolchain.msi "${MSI}"
  ClearErrors
  ExecWait '"$SYSDIR\msiexec.exe" /i "$PLUGINSDIR\toolchain.msi" /qn /norestart' $0
  ${If} ${Errors}
    SetErrorLevel 1
    Abort "Could not start Windows Installer."
  ${EndIf}
  ${If} $0 == 3010
    SetRebootFlag true
  ${ElseIf} $0 == 1625
    MessageBox MB_ICONSTOP "Windows Installer requires an administrator on this device. Run this preview installer as administrator." /SD IDOK
    SetErrorLevel $0
    Abort
  ${ElseIf} $0 != 0
    SetErrorLevel $0
    Abort "Radicle toolchain installation failed (Windows Installer error $0)."
  ${EndIf}

  core_ready:
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  Call HasWebView2
  ${If} $0 == ""
    DetailPrint "Installing the offline Microsoft WebView2 Runtime..."
    SetCompress off
    File /oname=WebView2Setup.exe "${WEBVIEW}"
    ClearErrors
    ExecWait '"$PLUGINSDIR\WebView2Setup.exe" /silent /install' $1
    Call HasWebView2
    ${If} $0 == ""
      MessageBox MB_ICONSTOP "WebView2 setup did not register a runtime (exit $1)." /SD IDOK
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${EndIf}

  SearchPath $0 "git.exe"
  ${If} $0 == ""
    IfFileExists "$PROGRAMFILES64\Git\cmd\git.exe" git_ready
    IfFileExists "$LOCALAPPDATA\Programs\Git\cmd\git.exe" git_ready
    DetailPrint "Installing Git for Windows..."
    SetCompress off
    File /oname=GitSetup.exe "${GITSETUP}"
    ClearErrors
    ExecWait '"$PLUGINSDIR\GitSetup.exe" /CURRENTUSER /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /NOCLOSEAPPLICATIONS /o:PathOption=Cmd' $1
    ${If} ${Errors}
    ${OrIf} $1 != 0
      MessageBox MB_ICONSTOP "Git for Windows installation failed (exit $1)." /SD IDOK
      SetErrorLevel 1
      Abort
    ${EndIf}
  ${EndIf}
  git_ready:
  SetCompress auto
  SetOutPath "$INSTDIR"
  File /oname=${GUI} "${DESKTOP}"
  File "${RUNTIME}\WebView2Loader.dll"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Radicle Desktop Preview.lnk" "$INSTDIR\${GUI}"
  WriteRegStr HKCU "${ARP}" "DisplayName" "Radicle Desktop (Windows preview)"
  WriteRegStr HKCU "${ARP}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${ARP}" "DisplayIcon" "$INSTDIR\${GUI}"
  WriteRegStr HKCU "${ARP}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  ReadRegStr $0 HKCR "rad\shell\open\command" ""
  ${If} $0 == ""
    WriteRegStr HKCU "${SCHEME}" "" "URL:Radicle"
    WriteRegStr HKCU "${SCHEME}" "URL Protocol" ""
    WriteRegStr HKCU "${SCHEME}\shell\open\command" "" '"$INSTDIR\${GUI}" "%1"'
  ${EndIf}
SectionEnd

Section "Uninstall"
  ReadRegStr $0 HKCU "${SCHEME}\shell\open\command" ""
  ${If} $0 == '"$INSTDIR\${GUI}" "%1"'
    DeleteRegKey HKCU "${SCHEME}"
  ${EndIf}
  DeleteRegKey HKCU "${ARP}"
  Delete "$SMPROGRAMS\Radicle Desktop Preview.lnk"
  Delete "$INSTDIR\${GUI}"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
