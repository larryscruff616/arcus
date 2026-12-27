!macro NSIS_HOOK_PREINSTALL
  ; Terminate any running tray instance of arcus.exe so in-place upgrades never hit locked binaries.
  ; Never delete $LOCALAPPDATA\Arcus (user library, SQLite database, and cached artwork must be preserved).
  nsExec::Exec 'taskkill /IM arcus.exe /F'
!macroend
