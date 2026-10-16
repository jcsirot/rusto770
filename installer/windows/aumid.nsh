; Gives an existing shortcut an AppUserModelID, which is what lets the program
; it starts show toast notifications under its own name.
;
; Why a shortcut: a desktop program that is not packaged has no identity of its
; own for Windows' notification system. Windows finds one by looking for a
; Start menu shortcut whose System.AppUserModel.ID property matches the ID the
; program names when it raises a toast. Without that, a toast either does not
; show or, as `notify-rust` does by default, borrows PowerShell's ID and says
; "Windows PowerShell". The program side is `notify-rust`'s
; `Notification::app_id`, given the same string.
;
; Only the ID. Microsoft's toast guidance also sets a ToastActivatorCLSID,
; which names a COM server for Windows to start when the toast is clicked. The
; toasts rusto770 raises do nothing when clicked, so there is no server and no
; CLSID to name.
;
; Written against NSIS's own Win\COM.nsh and Win\Propkey.nsh, and shaped like
; the example at the top of COM.nsh: create a ShellLink object, load the
; shortcut into it through IPersistFile, set the property through
; IPropertyStore, commit, save. Every step checks the HRESULT of the one
; before, and a failure is reported in the install log and nothing else: an
; installation whose shortcut has no ID is still a working installation, it
; just has no toasts.

!include LogicLib.nsh
!include Win\COM.nsh
!include Win\Propkey.nsh

!define /ifndef STGM_READWRITE 2

; ${LNK}: the shortcut, which must already exist. ${AUMID}: the ID to give it.
; Uses $0-$6 and gives them back as they were.
!macro SetShortcutAppUserModelID LNK AUMID
  System::Store S
  StrCpy $2 -1 ; the last HRESULT; anything but 0 until something succeeds

  ; $0: the ShellLink object.
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ; $1: its IPersistFile, to read the shortcut in and write it back.
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${LNK}",${STGM_READWRITE}).r2'
      ${If} $2 = 0
        ; $3: its IPropertyStore, which holds the AppUserModel properties.
        ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r3)'
        ${If} $3 P<> 0
          ; A VT_LPWSTR PROPVARIANT points at a string the COM allocator
          ; owns, which is what SHStrDupW makes ($4); it is freed with
          ; CoTaskMemFree once the store has taken its own copy.
          System::Call 'shlwapi::SHStrDupW(w "${AUMID}", *p .r4)i.r2'
          ${If} $2 = 0
            System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r5'
            System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_LPWSTR},,p r4)p.r6'
            ${IPropertyStore::SetValue} $3 '($5,$6).r2'
            ${If} $2 = 0
              ${IPropertyStore::Commit} $3 '().r2'
            ${EndIf}
            System::Free $5
            System::Free $6
            System::Call 'ole32::CoTaskMemFree(p r4)'
          ${EndIf}
          ${IUnknown::Release} $3 ""
          ${If} $2 = 0
            ${IPersistFile::Save} $1 '("${LNK}",1).r2'
          ${EndIf}
        ${EndIf}
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}

  ${If} $2 = 0
    DetailPrint "AppUserModelID ${AUMID} set on ${LNK}"
  ${Else}
    DetailPrint "Could not set AppUserModelID on ${LNK} (HRESULT $2): no toast notifications"
  ${EndIf}
  System::Store L
!macroend
