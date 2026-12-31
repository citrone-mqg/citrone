@echo off
rem  Install-Citrone.cmd -- installs Citrone by building it on this PC from its public source code.
rem
rem  This is a text file: open it with Notepad and read it, everything it does is below, in this order.
rem    1. says what it is about to do and asks: nothing happens before you press Y
rem    2. gets the build tools that are missing with winget, Microsoft's own package manager
rem    3. downloads the source code with Git, into %LOCALAPPDATA%\Programs\Citrone
rem    4. builds it here with cargo (--locked: each library must match the SHA-256 kept in Cargo.lock)
rem    5. makes a desktop shortcut and opens the launcher (its Settings move it or uninstall it)
rem  It downloads no program of ours, hides nothing, leaves the antivirus and Windows' settings alone, and
rem  starts nothing with Windows. Another folder: press F when it asks, or Install-Citrone.cmd "D:\Games\Citrone"
setlocal EnableExtensions DisableDelayedExpansion
title Citrone
set "SOURCE=https://github.com/citrone-mqg/citrone"
set "DEST=%LOCALAPPDATA%\Programs\Citrone"
if not "%~1"=="" set "DEST=%~f1"
set "PF86=%ProgramFiles(x86)%"
set "PATH=%PATH%;%ProgramFiles%\Git\cmd;%LOCALAPPDATA%\Programs\Git\cmd;%USERPROFILE%\.cargo\bin"

rem  --- Already installed: only opened. It updates itself from its Update page.
:place
set "EXE=%DEST%\target\release\hle-launcher.exe"
set "ENGINE=%DEST%\target\release\hle.exe"
if exist "%EXE%" if exist "%ENGINE%" goto open

rem  --- 1. What is missing, what will happen, and the question.
call :look
echo.
echo   Citrone will be built on this PC from its source code.
echo.
echo     Source code   %SOURCE%
for %%p in ("%DEST%") do echo     Folder        %%~p
if defined NO_GIT  echo     To install    Git                     (winget: Git.Git)
if defined NO_RUST echo     To install    Rust                    (winget: Rustlang.Rustup)
if defined NO_CPP  echo     To install    Microsoft C++ tools     (winget: Microsoft.VisualStudio.2022.BuildTools)
if defined NO_CPP  echo                   Several GB. Windows asks for permission: it is Microsoft's installer.
echo.
echo   Nothing has been changed so far.
echo.
choice /C YNF /N /M "  Go on? [Y] yes  [N] no  [F] another folder "
if errorlevel 3 goto folder
if errorlevel 2 goto stopped
if not errorlevel 1 goto stopped

rem  --- 2. The tools that are missing, from their makers. winget checks each download's SHA-256.
if not defined NO_GIT if not defined NO_RUST if not defined NO_CPP goto code
where winget >nul 2>&1 || goto nowinget
if defined NO_GIT  winget install --exact --id Git.Git --source winget
if defined NO_RUST winget install --exact --id Rustlang.Rustup --source winget
if defined NO_CPP  winget install --exact --id Microsoft.VisualStudio.2022.BuildTools --source winget --override "--passive --wait --norestart --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100"
call :look
if defined NO_GIT  goto notools
if defined NO_RUST goto notools
if defined NO_CPP  goto notools

rem  --- 3. The source code. A build that was cut short is taken up again; half a download is not.
:code
echo.
echo   Downloading the source code
if exist "%DEST%\.git" if not exist "%DEST%\launcher\Cargo.toml" goto half
if exist "%DEST%\.git" goto build
git clone --branch main --single-branch "%SOURCE%" "%DEST%"
if errorlevel 1 goto failed
rem  This note lets the launcher move or uninstall this folder. A copy somebody downloaded by hand has none.
> "%DEST%\.git\citrone-installer" echo Downloaded by Install-Citrone.cmd

rem  --- 4. The build: the engine, then the launcher. The Rust version is the one in rust-toolchain.toml.
:build
echo.
echo   Building: this takes several minutes and uses the whole processor
pushd "%DEST%" || goto failed
rustup toolchain install --no-self-update || rustup show
cargo build --locked --release
if errorlevel 1 goto failed
cd launcher
cargo build --locked --release
if errorlevel 1 goto failed
popd
if not exist "%EXE%" goto failed
if not exist "%ENGINE%" goto failed

rem  --- 5. The desktop shortcut and the launcher.
powershell -NoProfile -Command "$s = (New-Object -ComObject WScript.Shell).CreateShortcut([Environment]::GetFolderPath('Desktop') + '\Citrone.lnk'); $s.TargetPath = $env:EXE; $s.WorkingDirectory = $env:DEST; $s.Save()"
echo.
for %%p in ("%DEST%") do echo   Installed in %%~p
:open
echo   Opening Citrone
start "" /D "%DEST%" "%EXE%"
exit /b 0

rem  --- Another folder: Citrone gets a folder of its own inside the one written, unless that is named Citrone already.
:folder
echo.
set "PICK="
set /p "PICK=  Folder to install in: "
if not defined PICK goto place
set "PICK=%PICK:"=%"
if not defined PICK goto place
for %%p in ("%PICK%\.") do if /i "%%~nxp"=="Citrone" (set "DEST=%%~fp") else set "DEST=%%~fp\Citrone"
for %%p in ("%DEST%") do set "DEST=%%~fp"
goto place

rem  --- What this PC lacks: NO_GIT, NO_RUST, NO_CPP (the 64-bit C++ tools, and a Windows SDK with dxc).
:look
set "NO_GIT="
set "NO_RUST="
set "NO_CPP=1"
where git >nul 2>&1 || set "NO_GIT=1"
where rustup >nul 2>&1 || set "NO_RUST=1"
for /f "usebackq delims=" %%i in (`"%PF86%\Microsoft Visual Studio\Installer\vswhere.exe" -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2^>nul`) do set "NO_CPP="
dir /b /s "%PF86%\Windows Kits\10\bin\dxc.exe" >nul 2>&1 || set "NO_CPP=1"
exit /b 0

:nowinget
echo.
echo   winget is not on this PC. Get "App Installer" from the Microsoft Store, or install these by hand:
if defined NO_GIT  echo     Git                  https://git-scm.com/download/win
if defined NO_RUST echo     Rust                 https://rustup.rs
if defined NO_CPP  echo     Microsoft C++ tools  https://visualstudio.microsoft.com/visual-cpp-build-tools/
goto stopped

:notools
echo.
echo   A tool is still missing. If the C++ tools were there already without C++, open "Visual Studio Installer",
echo   press Modify and tick "Desktop development with C++". Then open this file again.
goto stopped

:half
echo.
echo   This folder holds a download that did not finish, or something else that is not Citrone:
for %%p in ("%DEST%") do echo   %%~p
echo   Look inside. If it is an unfinished download, delete it and open this file again. If not, choose another folder.
goto stopped

:failed
echo.
echo   Not finished: the reason is in the lines above. Open this file again to go on from here, or delete
for %%p in ("%DEST%") do echo   %%~p
echo   to take away what was downloaded.
:stopped
echo.
pause
exit /b 1
