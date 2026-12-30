!macro NSIS_HOOK_PREINSTALL
  ; Gracefully close only the arcus.exe running from $INSTDIR (force-kill after 3s fallback)
  ; so in-place upgrades never hit locked binaries or terminate unrelated processes.
  ; Never delete $LOCALAPPDATA\Arcus (user library, SQLite database, and cached artwork must be preserved).
  System::Call 'Kernel32::SetEnvironmentVariable(t "ARCUS_INSTDIR", t "$INSTDIR")'
  nsExec::Exec `powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -Command "$$target = [IO.Path]::GetFullPath((Join-Path $$env:ARCUS_INSTDIR 'arcus.exe')); Get-Process arcus -ErrorAction SilentlyContinue | Where-Object { $$_.Path -and ([IO.Path]::GetFullPath($$_.Path) -ieq $$target) } | ForEach-Object { $$null = $$_.CloseMainWindow(); if (-not $$_.WaitForExit(3000)) { Stop-Process -Id $$_.Id -Force -ErrorAction SilentlyContinue } }"`
  Pop $0
  System::Call 'Kernel32::SetEnvironmentVariable(t "ARCUS_INSTDIR", p 0)'
!macroend
