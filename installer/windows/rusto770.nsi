; The Windows installer for rusto770: the emulator and to7-tools, copied into
; Program Files, with a Start menu entry and an entry in Apps & Features that
; removes them again.
;
; Built by the Dockerfile's windows-amd64 stage, not by hand:
;
;   makensis -DVERSION=0.1.0 -DBINDIR=... -DICON=... -DOUTFILE=... \
;            installer/windows/rusto770.nsi
;
; VERSION is x.y.z. Windows' version resource takes four numbers and this
; appends the zero. BINDIR holds the two .exe files the cross-build produced,
; and ICON is crates/to7-desktop/assets/rusto770.ico, the icon the .exe itself
; carries.
;
; Not signed. SmartScreen warns about an unknown publisher until the installer
; is signed with a certificate, which this project does not have.
;
; Save states live in the user's own data folder, outside the install
; directory (see crates/to7-desktop/src/states.rs), and uninstalling leaves
; them alone: a saved game should not go because the program did.

Unicode true
SetCompressor /SOLID lzma
RequestExecutionLevel admin

!ifndef VERSION
  !error "pass -DVERSION=x.y.z"
!endif
!ifndef BINDIR
  !error "pass -DBINDIR=<directory holding rusto770.exe and to7-tools.exe>"
!endif
!ifndef ICON
  !error "pass -DICON=<path to rusto770.ico>"
!endif
!ifndef OUTFILE
  !error "pass -DOUTFILE=<path of the setup.exe to write>"
!endif

!define APPNAME "rusto770"
; The organisation of the macOS bundle's identifier, org.chelonix.rusto770.
!define PUBLISHER "Chelonix"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APPNAME}"
; The identity Windows files the program's toast notifications under, set on
; the Start menu shortcut by aumid.nsh. The macOS bundle's identifier, so the
; program names one ID on both, and `to7-desktop` must pass the same string to
; `notify-rust`.
!define AUMID "org.chelonix.rusto770"

Name "${APPNAME} ${VERSION}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${APPNAME}"
InstallDirRegKey HKLM "${UNINST_KEY}" "InstallLocation"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APPNAME}"
VIAddVersionKey "FileDescription" "${APPNAME} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
; The same line as the executable's own resource (crates/to7-desktop/build.rs),
; so the installer and the program it installs say the same thing.
VIAddVersionKey "LegalCopyright" "© 2026 Jean-Christophe Sirot — Apache-2.0"

!include "MUI2.nsh"
!include "aumid.nsh"

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\rusto770.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start rusto770"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ; A 32-bit installer on a 64-bit system sees the 32-bit registry and the
  ; x86 Program Files unless told otherwise. The shortcuts go to every user,
  ; because the program does and the installer runs as administrator.
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Function un.onInit
  SetRegView 64
  SetShellVarContext all
FunctionEnd

Section "${APPNAME}" SecMain
  SetOutPath "$INSTDIR"
  File "${BINDIR}\rusto770.exe"
  File "${BINDIR}\to7-tools.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateDirectory "$SMPROGRAMS\${APPNAME}"
  CreateShortcut "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk" "$INSTDIR\rusto770.exe"
  !insertmacro SetShortcutAppUserModelID "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk" "${AUMID}"
  CreateShortcut "$SMPROGRAMS\${APPNAME}\Uninstall ${APPNAME}.lnk" "$INSTDIR\uninstall.exe"

  WriteRegStr HKLM "${UNINST_KEY}" "DisplayName" "${APPNAME}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINST_KEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKLM "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\rusto770.exe"
  WriteRegStr HKLM "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINST_KEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\rusto770.exe"
  Delete "$INSTDIR\to7-tools.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\${APPNAME}\${APPNAME}.lnk"
  Delete "$SMPROGRAMS\${APPNAME}\Uninstall ${APPNAME}.lnk"
  RMDir "$SMPROGRAMS\${APPNAME}"

  DeleteRegKey HKLM "${UNINST_KEY}"
SectionEnd
