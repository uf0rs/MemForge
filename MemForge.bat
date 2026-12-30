@echo off
rem ============================================================
rem  MEMFORGE launcher (regular user)
rem  Developer: @uf0rs  -  Channel: @HSIIHprime
rem ============================================================
title MemForge
cd /d "%~dp0"
if exist "target\release\memforge.exe" (
    "target\release\memforge.exe" %*
) else (
    echo MemForge binary not found. Build it first:
    echo     cargo build --release
    pause
)
