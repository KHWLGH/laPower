; SPDX-FileCopyrightText: 2026 KHWLGH
; SPDX-License-Identifier: GPL-3.0-only
Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetCompressor /SOLID lzma
AllowSkipFiles off
!include MUI2.nsh
!include x64.nsh
!include FileFunc.nsh

!define PRODUCTKEY "Software\KHWLGH\laPower"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\laPower"
!define MUI_ICON "app\icons\icon.ico"
!define MUI_UNICON "app\icons\icon.ico"
Name "laPower"
OutFile "${OUTPUT}"
InstallDir "$LOCALAPPDATA\laPower"
InstallDirRegKey HKCU "${PRODUCTKEY}" ""
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "laPower"
VIAddVersionKey "CompanyName" "KHWLGH"
VIAddVersionKey "FileDescription" "laPower Setup"
VIAddVersionKey "LegalCopyright" "Copyright (C) 2026 KHWLGH"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\lapower.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "TradChinese"
!insertmacro MUI_LANGUAGE "Japanese"

Function .onInit
  ${IfNot} ${RunningX64}
    Abort
  ${EndIf}
FunctionEnd

Section
  SetRegView 64
  SetOutPath "$INSTDIR"
  File /oname=lapower.exe "${EXECUTABLE}"
  File "LICENSE"
  File "LICENSE.LGPL-3.0"
  File "COPYRIGHT"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\laPower.lnk" "$INSTDIR\lapower.exe"
  WriteRegStr HKCU "${PRODUCTKEY}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "laPower"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "KHWLGH"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\lapower.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" $0
SectionEnd

Section "Uninstall"
  SetRegView 64
  Delete "$INSTDIR\lapower.exe"
  IfErrors 0 +2
  Abort
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\LICENSE.LGPL-3.0"
  Delete "$INSTDIR\COPYRIGHT"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  ReadRegStr $0 HKCU "${PRODUCTKEY}" ""
  ${If} $0 == $INSTDIR
    Delete "$SMPROGRAMS\laPower.lnk"
    DeleteRegKey HKCU "${UNINSTKEY}"
    DeleteRegKey HKCU "${PRODUCTKEY}"
  ${EndIf}
SectionEnd
