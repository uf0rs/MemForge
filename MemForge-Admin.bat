@echo off
rem ============================================================
rem  MEMFORGE launcher (administrator - full memory access)
rem  Developer: @uf0rs  -  Channel: @HSIIHprime
rem ============================================================
cd /d "%~dp0"
if not exist "target\release\memforge.exe" (
    echo MemForge binary not found. Build it first:
    echo     cargo build --release
    pause
    exit /b 1
)
powershell -NoProfile -Command "Start-Process -FilePath '%~dp0target\release\memforge.exe' -Verb RunAs"
