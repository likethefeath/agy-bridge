@echo off
title AGY Bridge
cd /d %~dp0
where node >nul 2>nul
if errorlevel 1 (
  echo Node.js belum terinstall. Install dulu dari https://nodejs.org lalu dobel klik file ini lagi.
  pause
  exit /b 1
)
echo AGY Bridge berjalan. Browser akan otomatis terbuka setelah server siap di http://127.0.0.1:50999/
echo Jangan tutup jendela ini selama bridge dipakai. Tutup jendela ini untuk berhenti.
set BRIDGE_OPEN_BROWSER=1
node src\server.js
pause
