!macro NSIS_HOOK_PREINSTALL
  Delete "$INSTDIR\database-contatti-mcp.*.old"
  ${If} ${FileExists} "$INSTDIR\database-contatti-mcp.exe"
    System::Call 'kernel32::GetTickCount()i.R0'
    Rename "$INSTDIR\database-contatti-mcp.exe" "$INSTDIR\database-contatti-mcp.$R0.old"
    Delete "$INSTDIR\database-contatti-mcp.*.old"
  ${EndIf}
  ClearErrors
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  Delete "$INSTDIR\database-contatti-mcp.*.old"
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ReadRegStr $R0 SHCTX "Software\Microsoft\Windows\CurrentVersion\Uninstall\database-contatti" "UninstallString"
  ${If} $R0 != ""
    StrCpy $R0 $R0 -1 1
    ${GetParent} $R0 $R0
    ${If} $R0 != ""
    ${AndIf} $R0 != $INSTDIR
    ${AndIf} ${FileExists} "$R0\uninstall.exe"
      StrCpy $R1 0
      StrCpy $R2 0
      ${If} ${FileExists} "$DESKTOP\database-contatti.lnk"
        StrCpy $R1 1
      ${EndIf}
      ${If} ${FileExists} "$SMPROGRAMS\database-contatti.lnk"
        StrCpy $R2 1
      ${EndIf}
      ExecWait '"$R0\uninstall.exe" /S _?=$R0'
      Delete "$R0\uninstall.exe"
      RMDir "$R0"
      ${If} $R1 = 1
      ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
        CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
        !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
      ${EndIf}
      ${If} $R2 = 1
      ${AndIfNot} ${FileExists} "$SMPROGRAMS\${PRODUCTNAME}.lnk"
        CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
        !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
      ${EndIf}
    ${EndIf}
  ${EndIf}
!macroend
