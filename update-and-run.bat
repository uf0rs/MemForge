@echo off
rem ============================================================
rem  MEMFORGE update-and-run
rem  Stops the running instance, rebuilds and starts it again.
rem ============================================================
cd /d "%~dp0"
title MemForge updater

echo [1/3] stopping running instance...
taskkill /F /IM memforge.exe >nul 2>&1
timeout /t 1 /nobreak >nul

echo [2/3] building release...
set "CARGO=%USERPROFILE%\.cargo\bin\cargo.exe"
if exist "%CARGO%" (
    "%CARGO%" build --release
) else (
    cargo build --release
)
if errorlevel 1 (
    echo.
    echo BUILD FAILED - see the errors above.
    pause
    exit /b 1
)

echo [3/3] starting MemForge...
start "" "%~dp0target\release\memforge.exe"
exit /b 0
