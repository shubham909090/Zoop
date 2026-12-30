Unicode true
!ifdef ZOOP_DISTRIBUTION
  !ifndef ZOOP_WEBVIEW2
    !error "Provide a verified offline WebView2 installer"
  !endif
  !ifndef ZOOP_UNINSTALL_FINALIZER
    !error "A trusted uninstaller finalizer is required"
  !endif
  !uninstfinalize '"${ZOOP_UNINSTALL_FINALIZER}" "%1"' = 0
  !define PRODUCT "Zoop"
  !define UNINSTALL_KEY "ZoopDesktop"
  OutFile "../release/unsigned/Zoop-Setup-x64.exe"
!else
  !define PRODUCT "Zoop"
  !define UNINSTALL_KEY "Zoop"
  OutFile "../release/zoop-lab/Zoop-Setup-x64.exe"
!endif
Name "${PRODUCT}"

InstallDir "$LOCALAPPDATA\Programs\${PRODUCT}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Icon "../build/icon.ico"
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
Section
  SetShellVarContext current
  SetRegView 64
  Call RequireWebView2
  IfFileExists "$INSTDIR\zoop.exe" 0 fresh
  ; An older Zoop is closed and replaced. Settings and linked computers are kept elsewhere.
  ; Get-Process does not see the paths of 64-bit programs from this 32-bit one.
  nsExec::Exec `powershell -NoProfile -Command "Get-CimInstance Win32_Process | Where-Object { $$_.ExecutablePath -like \"$INSTDIR\*\" -or $$_.ExecutablePath -like \"$APPDATA\Zoop Lab\Updates\*\" } | ForEach-Object { Stop-Process -Id $$_.ProcessId -Force }"`
  Pop $0
  StrCpy $1 0
  free:
    ClearErrors
    Delete "$INSTDIR\zoop.exe"
    Delete "$INSTDIR\cli\zoop.exe"
    Delete "$INSTDIR\WebView2Loader.dll"
    Delete "$INSTDIR\agent-desktop-win32-x64.exe"
    Delete "$INSTDIR\PairkitePoint.exe"
    IfErrors 0 copy
    IntOp $1 $1 + 1
    IntCmp $1 20 inuse
    Sleep 500
    Goto free
  fresh:
  IfFileExists "$INSTDIR\*.*" exists
  copy:
  SetOutPath "$INSTDIR"
!ifdef ZOOP_DISTRIBUTION
  !define SRC "../release/signed/win32-x64"
  File "${SRC}/zoop.exe"
  File "${SRC}/WebView2Loader.dll"
  File "${SRC}/agent-desktop-win32-x64.exe"
  File "${SRC}/PairkitePoint.exe"
  File "${SRC}/LICENSE"
  File "${SRC}/THIRD_PARTY_NOTICES.md"
  File "${SRC}/RUST-NOTICES.txt"
  File "${SRC}/SKILL.md"
  SetOutPath "$INSTDIR\cli"
  File "${SRC}/cli/zoop.exe"
!else
  File "target\x86_64-pc-windows-gnullvm\release\zoop.exe"
  File "target\x86_64-pc-windows-gnullvm\release\WebView2Loader.dll"
  File "bin\agent-desktop-win32-x64.exe"
  File "bin\PairkitePoint.exe"
  File "..\skills\pairkite\SKILL.md"
  File "bin\RUST-NOTICES.txt"
  File "..\LICENSE"
  File "..\THIRD_PARTY_NOTICES.md"
  SetOutPath "$INSTDIR\cli"
  File /oname=zoop.exe "target\x86_64-pc-windows-gnullvm\release\zoop-cli.exe"
!endif
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${PRODUCT}.lnk" "$INSTDIR\zoop.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${UNINSTALL_KEY}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  IfSilent done
  ExecShell "open" "$INSTDIR\zoop.exe"
  Goto done
  inuse:
  MessageBox MB_OK "${PRODUCT} is still in use. Close it, then run this again." /SD IDOK
  SetErrorLevel 1
  Abort
  exists:
  MessageBox MB_OK "There are other files in $INSTDIR. Move them away, then run this again." /SD IDOK
  SetErrorLevel 1
  Abort
  done:
SectionEnd
Function DetectWebView2
  SetRegView 32
  ReadRegStr $0 HKLM "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  SetRegView 64
  StrCmp $0 "0.0.0.0" user
  StrCmp $0 "" user done
  user:
    ReadRegStr $0 HKCU "SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
    StrCmp $0 "0.0.0.0" 0 done
    StrCpy $0 ""
  done:
FunctionEnd
Function RequireWebView2
  Call DetectWebView2
  StrCmp $0 "" 0 ready
!ifdef ZOOP_WEBVIEW2
  InitPluginsDir
  File "/oname=$PLUGINSDIR\WebView2.exe" "${ZOOP_WEBVIEW2}"
  ExecWait '"$PLUGINSDIR\WebView2.exe" /silent /install' $1
  Delete "$PLUGINSDIR\WebView2.exe"
  Call DetectWebView2
  StrCmp $0 "" 0 ready
!endif
  MessageBox MB_OK "Microsoft Edge WebView2 Runtime is required. Install the verified x64 offline runtime and retry." /SD IDOK
  SetErrorLevel 2
  Abort
  ready:
FunctionEnd
Section "Uninstall"
  SetShellVarContext current
  SetRegView 64
  Delete "$INSTDIR\cli\zoop.exe"
  RMDir "$INSTDIR\cli"
  Delete "$INSTDIR\zoop.exe"
  Delete "$INSTDIR\WebView2Loader.dll"
  Delete "$INSTDIR\agent-desktop-win32-x64.exe"
  Delete "$INSTDIR\PairkitePoint.exe"
  Delete "$INSTDIR\SKILL.md"
  Delete "$INSTDIR\RUST-NOTICES.txt"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$SMPROGRAMS\${PRODUCT}.lnk"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${UNINSTALL_KEY}"
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Zoop"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
