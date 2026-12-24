@echo off
setlocal enabledelayedexpansion
title HybridCut release build
cd /d "%~dp0"

set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
set "ARM_RESULT=not made"

echo ============================================
echo   1 of 2: HybridCut for 64-bit PCs (x64)
echo ============================================
cargo build --release
if errorlevel 1 (
    echo The x64 build failed.
    pause
    exit /b 1
)

echo.
echo Packaging into "dist"...
if not exist "dist\resources" mkdir "dist\resources"
copy /y "target\release\hybridcut.exe" "dist\hybridcut.exe" >nul
if errorlevel 1 (
    echo Copying hybridcut.exe failed. Close HybridCut if it is running from "dist".
    pause
    exit /b 1
)
copy /y "LICENSE" "dist\LICENSE.txt" >nul
xcopy /e /i /y "resources" "dist\resources" >nul

echo Making HybridCut-windows-x64.zip...
powershell -NoProfile -Command "$ErrorActionPreference='Stop'; Compress-Archive -Path 'dist\*' -DestinationPath 'HybridCut-windows-x64.zip' -Force"
if errorlevel 1 (
    echo Making the x64 zip failed.
    pause
    exit /b 1
)

echo.
echo ============================================
echo   2 of 2: HybridCut for ARM PCs (arm64)
echo ============================================

rem An older ARM zip must never be mistaken for this version.
if exist "HybridCut-windows-arm64.zip" del /q "HybridCut-windows-arm64.zip"

if not exist "resources-arm64\ffmpeg.exe" (
    echo Skipped: the ARM version of FFmpeg is missing from "resources-arm64".
    goto done
)

set "PATH=%PATH%;%ProgramFiles(x86)%\Microsoft Visual Studio\Installer"
set "VSARM="
for /f "usebackq delims=" %%i in (`vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.ARM64 -property installationPath`) do set "VSARM=%%i"
if not defined VSARM (
    echo Skipped: Visual Studio's ARM64 build tools are not installed.
    echo Open Visual Studio Installer, Modify, Individual components, and add:
    echo   MSVC v143 - VS 2022 C++ ARM64/ARM64EC build tools
    goto done
)

rem One of the libraries needs clang when building for ARM.
if exist "%ProgramFiles%\LLVM\bin\clang.exe" set "PATH=%PATH%;%ProgramFiles%\LLVM\bin"
where clang >nul 2>&1
if errorlevel 1 (
    echo Skipped: clang is missing. Install LLVM from https://llvm.org
    goto done
)

rustup target add aarch64-pc-windows-msvc
if errorlevel 1 (
    set "ARM_RESULT=FAILED"
    goto done
)
cargo build --release --target aarch64-pc-windows-msvc
if errorlevel 1 (
    echo The ARM build failed.
    set "ARM_RESULT=FAILED"
    goto done
)

echo.
echo Packaging into "dist-arm64"...
if not exist "dist-arm64\resources" mkdir "dist-arm64\resources"
copy /y "target\aarch64-pc-windows-msvc\release\hybridcut.exe" "dist-arm64\hybridcut.exe" >nul
copy /y "LICENSE" "dist-arm64\LICENSE.txt" >nul
copy /y "resources\FFMPEG-LICENSE.txt" "dist-arm64\resources\FFMPEG-LICENSE.txt" >nul
xcopy /e /i /y "resources-arm64" "dist-arm64\resources" >nul

echo Making HybridCut-windows-arm64.zip...
powershell -NoProfile -Command "$ErrorActionPreference='Stop'; Compress-Archive -Path 'dist-arm64\*' -DestinationPath 'HybridCut-windows-arm64.zip' -Force"
if errorlevel 1 (
    echo Making the ARM zip failed.
    set "ARM_RESULT=FAILED"
    goto done
)
set "ARM_RESULT=HybridCut-windows-arm64.zip"

:done
echo.
echo ============================================
echo   Finished
echo ============================================
echo   x64:   HybridCut-windows-x64.zip
echo   arm64: %ARM_RESULT%
echo   Folder: %~dp0
echo ============================================
echo.
set /p OPEN_EXPLORER="Open the folder? (Y/N): "
if /i "!OPEN_EXPLORER!"=="Y" explorer.exe "%~dp0."
