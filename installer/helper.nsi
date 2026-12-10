; SolidCraft Print Helper installer: the helper in Program Files, started at every logon,
; with the Print Sketch plugin beside it, which the helper puts into SolidCraft.
Unicode true
!define NAME "SolidCraft Print Helper"
!define PRODUCT "Print Sketch for SolidCraft"
!define VERSION "0.3.1"
!define EXE "scprint-helper.exe"
!define UNINST "Software\Microsoft\Windows\CurrentVersion\Uninstall\SolidCraftPrintHelper"
!define RUN "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${PRODUCT}"
OutFile "..\dist\Print-Sketch-for-SolidCraft-${VERSION}-setup.exe"
InstallDir "$PROGRAMFILES64\${NAME}"
RequestExecutionLevel admin
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!define MUI_FINISHPAGE_TEXT "The helper is running (its icon is in the tray) and starts at every logon. It has put Print Sketch into SolidCraft, with its folder set up.$\r$\n$\r$\nIn SolidCraft: Sketch tab > Print sketch. If SolidCraft is open, restart it to see the button."
!define MUI_WELCOMEPAGE_TEXT "Prints SolidCraft sketches at actual size, for full-size paper templates.$\r$\n$\r$\nThis installs the SolidCraft Print Helper, which starts at logon and sits in the tray, and puts the Print Sketch plugin into SolidCraft (Sketch tab > Print sketch).$\r$\n$\r$\nSolidCraft 0.60 or newer must be installed."
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_SHOWREADME "$INSTDIR\TESTER-NOTES.txt"
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Show the notes"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "Install"
  ; An older helper may be running: stop it so its file can be replaced.
  nsExec::Exec 'taskkill /f /im ${EXE}'
  Sleep 500
  SetOutPath "$INSTDIR"
  File "..\helper\target\release\${EXE}"
  File "..\README.md"
  File "TESTER-NOTES.txt"
  ; Only this version's plugins (an older zip left here would be set up again).
  Delete "$INSTDIR\plugins\*.zip"
  SetOutPath "$INSTDIR\plugins"
  File "..\dist\print-sketch-0.1.1.zip"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ; Start at logon (for the user installing it). Each start, the helper makes its print folder and
  ; puts the plugins in SolidCraft with that folder granted, when they aren't there already.
  WriteRegStr HKCU "${RUN}" "${NAME}" '"$INSTDIR\${EXE}"'
  WriteRegStr HKLM "${UNINST}" "DisplayName" "${PRODUCT}"
  WriteRegStr HKLM "${UNINST}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST}" "Publisher" "Print Sketch"
  WriteRegStr HKLM "${UNINST}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKLM "${UNINST}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKLM "${UNINST}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST}" "NoRepair" 1
  ; Start it now, as the user (through Explorer, not this elevated installer): it sets up the plugins.
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${EXE}"'
SectionEnd

Section "Uninstall"
  nsExec::Exec 'taskkill /f /im ${EXE}'
  Sleep 500
  ; Take the plugins out of SolidCraft too.
  ExecWait '"$INSTDIR\${EXE}" --remove-plugins'
  DeleteRegValue HKCU "${RUN}" "${NAME}"
  DeleteRegKey HKLM "${UNINST}"
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\TESTER-NOTES.txt"
  Delete "$INSTDIR\plugins\*.zip"
  RMDir "$INSTDIR\plugins"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
