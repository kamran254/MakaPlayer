; نصب‌کنندهٔ Maka Player برای کاربر جاری؛ دسترسی مدیر لازم ندارد.
;
; ساخت (همهٔ مسیرها نسبت به ریشهٔ پروژه‌اند):
;   makensis -DVERSION=0.1.0 -DFILES=dist installer/maka-player.nsi
; پوشهٔ FILES باید MakaPlayer.exe، libmpv-2.dll و پوشهٔ licenses را داشته باشد.

Unicode true
!ifndef VERSION | FILES
  !error "VERSION and FILES are required"
!endif
!ifdef SETUP_X64
  Target amd64-unicode
!endif

!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include WinVer.nsh
!include x64.nsh

!define EXE "MakaPlayer.exe"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\MakaPlayer"
!define CLASSES "Software\Classes"
!define PROGID "MakaPlayer.Video"

Name "Maka Player"
; با UPDATE، موتور پخش در بسته نیست و همان که نصب شده می‌ماند. مقدار آن اندازهٔ فایل
; موتوری است که این نسخه با آن ساخته و آزمایش شده.
!ifdef UPDATE
  OutFile "..\MakaPlayer-${VERSION}-update.exe"
!else
  OutFile "..\MakaPlayer-${VERSION}-setup.exe"
!endif
InstallDir "$LOCALAPPDATA\Programs\MakaPlayer"
InstallDirRegKey HKCU "Software\MakaPlayer" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
BrandingText "Maka Player ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "Maka Player"
VIAddVersionKey "FileDescription" "Maka Player Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT; bundled libmpv and FFmpeg are GPL"

!define MUI_ICON "..\crates\maka-ui\icon.ico"
!define MUI_UNICON "..\crates\maka-ui\icon.ico"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "اجرای Maka Player"
!define MUI_FINISHPAGE_TEXT "برای باز کردن همیشگی ویدئوها با این برنامه، روی یک ویدئو راست‌کلیک کنید و از «Open with» برنامهٔ Maka Player را انتخاب کنید."

!ifndef UPDATE
  !insertmacro MUI_PAGE_DIRECTORY
!endif
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Farsi"

; همان فهرست VIDEO_EXTENSIONS در maka-library؛ آزمونی در آن‌جا یکی بودنشان را بررسی می‌کند.
!macro ForEachExtension ACTION
  !insertmacro ${ACTION} mp4
  !insertmacro ${ACTION} m4v
  !insertmacro ${ACTION} mov
  !insertmacro ${ACTION} webm
  !insertmacro ${ACTION} ogv
  !insertmacro ${ACTION} mkv
  !insertmacro ${ACTION} avi
  !insertmacro ${ACTION} wmv
  !insertmacro ${ACTION} flv
  !insertmacro ${ACTION} mpg
  !insertmacro ${ACTION} mpeg
  !insertmacro ${ACTION} mpe
  !insertmacro ${ACTION} m2v
  !insertmacro ${ACTION} ts
  !insertmacro ${ACTION} m2ts
  !insertmacro ${ACTION} mts
  !insertmacro ${ACTION} 3gp
  !insertmacro ${ACTION} 3g2
  !insertmacro ${ACTION} vob
  !insertmacro ${ACTION} asf
  !insertmacro ${ACTION} divx
  !insertmacro ${ACTION} f4v
  !insertmacro ${ACTION} ogm
  !insertmacro ${ACTION} rm
  !insertmacro ${ACTION} rmvb
!macroend

; فقط به فهرست «Open with» افزوده می‌شود؛ برنامهٔ پیش‌فرض کاربر عوض نمی‌شود.
!macro RegisterExtension EXT
  WriteRegStr HKCU "${CLASSES}\.${EXT}\OpenWithProgids" "${PROGID}" ""
  WriteRegStr HKCU "${CLASSES}\Applications\${EXE}\SupportedTypes" ".${EXT}" ""
  WriteRegStr HKCU "Software\MakaPlayer\Capabilities\FileAssociations" ".${EXT}" "${PROGID}"
!macroend

!macro UnregisterExtension EXT
  DeleteRegValue HKCU "${CLASSES}\.${EXT}\OpenWithProgids" "${PROGID}"
!macroend

; فایل اجرایی در حال اجرا برای نوشتن باز نمی‌شود. برنامه‌ای که تازه بسته شده چند لحظه
; فرصت دارد؛ بعد از کاربر خواسته می‌شود آن را ببندد.
!macro WaitUntilClosed
  ${If} ${FileExists} "$INSTDIR\${EXE}"
    StrCpy $1 0
    ${Do}
      ClearErrors
      FileOpen $0 "$INSTDIR\${EXE}" a
      ${IfNot} ${Errors}
        FileClose $0
        ${ExitDo}
      ${EndIf}
      ${If} $1 < 15
        IntOp $1 $1 + 1
        Sleep 200
        ${Continue}
      ${EndIf}
      ${If} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Maka Player باز است. آن را ببندید و دوباره تلاش کنید." /SD IDCANCEL IDCANCEL`
        SetErrorLevel 2
        Quit
      ${EndIf}
    ${Loop}
  ${EndIf}
!macroend

!macro RefreshShell
  ; SHCNE_ASSOCCHANGED
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "Maka Player به ویندوز ۱۰ یا ۱۱ شصت‌وچهاربیتی نیاز دارد." /SD IDOK
    SetErrorLevel 3
    Quit
  ${EndIf}
!ifdef UPDATE
  StrCpy $1 0
  ClearErrors
  FileOpen $0 "$INSTDIR\libmpv-2.dll" r
  ${IfNot} ${Errors}
    FileSeek $0 0 END $1
    FileClose $0
  ${EndIf}
  ${If} $1 != ${UPDATE}
    MessageBox MB_OK|MB_ICONSTOP "نسخهٔ نصب‌شده‌ای که با این به‌روزرسانی جور باشد پیدا نشد. بستهٔ کامل Maka Player را نصب کنید." /SD IDOK
    SetErrorLevel 4
    Quit
  ${EndIf}
!endif
FunctionEnd

Section "Maka Player"
  !insertmacro WaitUntilClosed
  SetOutPath "$INSTDIR"
  File "${FILES}/MakaPlayer.exe"
!ifndef UPDATE
  File "${FILES}/libmpv-2.dll"
!endif
  SetOutPath "$INSTDIR\licenses"
  File "${FILES}/licenses/*"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Maka Player.lnk" "$INSTDIR\${EXE}"

  WriteRegStr HKCU "Software\MakaPlayer" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${CLASSES}\${PROGID}" "" "ویدئو"
  WriteRegStr HKCU "${CLASSES}\${PROGID}\DefaultIcon" "" "$INSTDIR\${EXE},0"
  WriteRegStr HKCU "${CLASSES}\${PROGID}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "${CLASSES}\Applications\${EXE}" "FriendlyAppName" "Maka Player"
  WriteRegStr HKCU "${CLASSES}\Applications\${EXE}\shell\open\command" "" '"$INSTDIR\${EXE}" "%1"'
  WriteRegStr HKCU "Software\MakaPlayer\Capabilities" "ApplicationName" "Maka Player"
  WriteRegStr HKCU "Software\MakaPlayer\Capabilities" "ApplicationDescription" "پخش‌کنندهٔ ویدئو"
  WriteRegStr HKCU "Software\RegisteredApplications" "Maka Player" "Software\MakaPlayer\Capabilities"
  !insertmacro ForEachExtension RegisterExtension

  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "Maka Player"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\${EXE}"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL_KEY}" "EstimatedSize" $0
  !insertmacro RefreshShell
SectionEnd

; تنظیمات کاربر در %APPDATA% دست‌نخورده می‌ماند. فقط فایل‌های خود برنامه پاک می‌شوند.
Section "Uninstall"
  !insertmacro WaitUntilClosed
  Delete "$INSTDIR\${EXE}"
  Delete "$INSTDIR\libmpv-2.dll"
  Delete "$INSTDIR\licenses\MIT.txt"
  Delete "$INSTDIR\licenses\GPL-2.0.txt"
  Delete "$INSTDIR\licenses\GPL-3.0.txt"
  Delete "$INSTDIR\licenses\NOTICE.txt"
  Delete "$INSTDIR\licenses\ArtCNN-MIT.txt"
  Delete "$INSTDIR\licenses\CuNNy-LGPL-3.0.txt"
  Delete "$INSTDIR\licenses\Phosphor-Icons-MIT.txt"
  Delete "$INSTDIR\licenses\Silero-VAD-MIT.txt"
  Delete "$INSTDIR\licenses\Vazirmatn-OFL.txt"
  Delete "$INSTDIR\licenses\Lalezar-OFL.txt"
  Delete "$INSTDIR\licenses\MarkaziText-OFL.txt"
  Delete "$INSTDIR\licenses\NotoNaskhArabic-OFL.txt"
  Delete "$INSTDIR\licenses\NotoNastaliqUrdu-OFL.txt"
  Delete "$INSTDIR\licenses\whisper.cpp-MIT.txt"
  Delete "$INSTDIR\licenses\YuNet-MIT.txt"
  Delete "$INSTDIR\licenses\Rust-libraries.txt"
  RMDir "$INSTDIR\licenses"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Maka Player.lnk"
  ; مدل‌های گفتار تنظیم نیستند، بزرگ‌اند و دوباره دانلود می‌شوند.
  Delete "$APPDATA\MakaPlayer\models\ggml-*.bin"
  Delete "$APPDATA\MakaPlayer\models\ggml-*.part"
  Delete "$APPDATA\MakaPlayer\models\model.*.gz"
  Delete "$APPDATA\MakaPlayer\models\vocab.*.gz"
  Delete "$APPDATA\MakaPlayer\models\scene-*.bin"
  Delete "$APPDATA\MakaPlayer\models\faces.onnx"
  Delete "$APPDATA\MakaPlayer\models\*.part"
  RMDir "$APPDATA\MakaPlayer\models"
  ; شناخت فیلم‌ها که دوباره ساخته می‌شود، و گزارش خطا
  Delete "$APPDATA\MakaPlayer\faces\*.bin"
  Delete "$APPDATA\MakaPlayer\faces\*.jpg"
  Delete "$APPDATA\MakaPlayer\faces\*.film"
  RMDir "$APPDATA\MakaPlayer\faces"
  Delete "$APPDATA\MakaPlayer\studies\*.bin"
  Delete "$APPDATA\MakaPlayer\studies\*.part"
  RMDir "$APPDATA\MakaPlayer\studies"
  Delete "$APPDATA\MakaPlayer\log.txt"
  Delete "$APPDATA\MakaPlayer\log-previous.txt"
  ; نسخه‌ای از قلم‌های همراه برنامه، برای زیرنویس
  Delete "$APPDATA\MakaPlayer\fonts\Vazirmatn-Medium.ttf"
  Delete "$APPDATA\MakaPlayer\fonts\Lalezar.ttf"
  Delete "$APPDATA\MakaPlayer\fonts\MarkaziText-SemiBold.ttf"
  Delete "$APPDATA\MakaPlayer\fonts\NotoNaskhArabic-SemiBold.ttf"
  Delete "$APPDATA\MakaPlayer\fonts\NotoNastaliqUrdu-SemiBold.ttf"
  RMDir "$APPDATA\MakaPlayer\fonts"

  !insertmacro ForEachExtension UnregisterExtension
  DeleteRegKey HKCU "${CLASSES}\${PROGID}"
  DeleteRegKey HKCU "${CLASSES}\Applications\${EXE}"
  DeleteRegValue HKCU "Software\RegisteredApplications" "Maka Player"
  DeleteRegKey HKCU "Software\MakaPlayer"
  DeleteRegKey HKCU "${UNINSTALL_KEY}"
  !insertmacro RefreshShell
SectionEnd
