@echo off
title HybridCut (100% Rust + CSS)
cd /d "%~dp0"

set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"

taskkill /F /IM hybridcut.exe >nul 2>&1
if %ERRORLEVEL% equ 0 (
    timeout /t 1 /nobreak >nul
)

echo Building HybridCut...
cargo build
if %ERRORLEVEL% equ 0 (
    echo Launching HybridCut...
    start "" /D "%~dp0" "target\debug\hybridcut.exe"
) else (
    echo Build failed!
    pause
)
