!macro NSIS_HOOK_PREINSTALL
  StrCpy $INSTDIR "$LOCALAPPDATA\Bento\bento-drop"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  CreateDirectory "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortCut "$DESKTOP\Bento Drop.lnk" "$INSTDIR\bento-drop.exe"
  CreateDirectory "$SMPROGRAMS\Bento"
  CreateShortCut "$SMPROGRAMS\Bento\Bento Drop.lnk" "$INSTDIR\bento-drop.exe"
  RMDir /r "$LOCALAPPDATA\Programs\Bento Drop"
!macroend