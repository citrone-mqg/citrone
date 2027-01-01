@echo off
rem  Install-Citrone.cmd -- installs Citrone by building it on this PC from its public source code.
rem
rem  This is a text file: open it with Notepad and read it, everything it does is below, in this order.
rem    1. says what it is about to do and asks: nothing happens before you press Y
rem    2. downloads the source code with Git, into %LOCALAPPDATA%\Programs\Citrone
rem    3. gets what building takes and this PC has not, from its makers, into that same folder: Git, Rust and
rem       Microsoft's C++ tools are only unpacked there, not installed in Windows (scripts\tools.ps1 of the source code)
rem    4. builds it here with cargo (--locked: each library must match the SHA-256 kept in Cargo.lock)
rem    5. makes a desktop shortcut and opens the launcher (its Settings move it or uninstall it)
rem  It downloads no program of ours, hides nothing, leaves the antivirus and Windows' settings alone, and
rem  starts nothing with Windows. Another folder: press F when it asks, or Install-Citrone.cmd "D:\Games\Citrone"
setlocal EnableExtensions DisableDelayedExpansion
title Citrone
set "SOURCE=https://github.com/citrone-mqg/citrone"
set "GITFILE=https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/MinGit-2.56.1.2-64-bit.zip"
set "GITSUM=E9A9CAD9BE796C049D2BF709AADB728D85615011675B8E0C67548BDA66F30D28"
set "OWNGIT=target\tools\git-2.56.1.2"
set "DEST=%LOCALAPPDATA%\Programs\Citrone"
if not "%~1"=="" for %%p in ("%~1\.") do set "DEST=%%~fp"
set "PF86=%ProgramFiles(x86)%"
set "SYS=%SystemRoot%\System32"
rem  (Windows PowerShell finds its own modules again when this file was started from a newer PowerShell.)
set "PSModulePath="
set "PATH=%PATH%;%ProgramFiles%\Git\cmd;%LOCALAPPDATA%\Programs\Git\cmd"

rem  --- Already installed: only opened. It updates itself from its Update page.
:place
set "EXE=%DEST%\target\release\hle-launcher.exe"
set "ENGINE=%DEST%\target\release\hle.exe"
set "PART=%DEST%.part"
if exist "%EXE%" if exist "%ENGINE%" goto open
rem  A build that was cut short is taken up again. Half a download, or a folder with other things in it, is left alone.
if exist "%DEST%\.git" if not exist "%DEST%\.git\index" goto half
if exist "%DEST%\.git" if not exist "%DEST%\launcher\Cargo.toml" goto half
if not exist "%DEST%\.git" for /f "delims=" %%x in ('dir /b /a "%DEST%" 2^>nul') do goto half

rem  --- 1. What is missing, what will happen, and the question.
call :look
if defined LACKS if not "%DEST:;=%"=="%DEST%" goto semicolon
echo.
echo   Citrone will be built on this PC from its source code.
echo.
echo     Source code   %SOURCE%
for %%p in ("%DEST%") do echo     Folder        %%~p
echo     Room          about %ROOM% GB on that drive
if defined LACKS echo.
if defined LACKS echo   Some of what building takes is not on this PC. It is downloaded into that folder, not installed in Windows:
if defined NO_GIT  echo     Git                               50 MB   from Git for Windows (github.com)
if defined NO_RUST echo     Rust                             100 MB   from rust-lang.org (172 MB on Windows 10)
if defined NO_CPP  echo     C++ compiler and Windows SDK     306 MB   from Microsoft
if defined NO_WEB  echo.
if defined NO_WEB  echo   Microsoft's WebView2, which shows the launcher's page, is not in this Windows: its own installer adds it.
if defined NO_CPP  echo.
if defined NO_CPP  echo   Microsoft's compiler and SDK come under Microsoft's terms. Pressing Y says that you accept them:
if defined NO_CPP  echo     https://go.microsoft.com/fwlink/?LinkId=2179911
if defined NO_CPP  echo     https://aka.ms/WinSDKLicenseURL
if defined SMART   echo.
if defined SMART   echo   Smart App Control is on in this Windows: it stops programs that were just built, so this will not get to the end.
if defined SMART   echo   It is in Windows Security, "App & browser control". Citrone does not touch it.
echo.
echo   Nothing has been changed so far.
echo.
choice /C YNF /N /M "  Go on? [Y] yes  [N] no  [F] another folder "
if errorlevel 3 goto folder
if errorlevel 2 goto stopped
if not errorlevel 1 goto stopped
if not exist "%DEST%\.git" powershell -NoProfile -Command "try { $room = (New-Object IO.DriveInfo ([IO.Path]::GetPathRoot($env:DEST))).AvailableFreeSpace } catch { }; if ($null -ne $room -and $room -lt [int]$env:ROOM * 1GB) { exit 1 } else { exit 0 }" || goto noroom

rem  --- 2. The source code. Without Git on this PC, its portable copy first: checked by its SHA-256, unpacked beside the
rem  folder, then moved inside it. (That copy trusts the certificates Windows trusts, as a browser does.)
echo.
echo   Downloading the source code
set "GIT=git"
set "GITSSL="
if not defined NO_GIT if not defined OWN goto source
set "GIT=%DEST%\%OWNGIT%\cmd\git.exe"
set "GITSSL=-c http.sslBackend=schannel -c http.schannelCheckRevoke=false"
if not defined NO_GIT goto source
if exist "%PART%\git" rd /s /q "%PART%"
mkdir "%PART%\git" || goto failed
pushd "%PART%" || goto failed
"%SYS%\curl.exe" -#fL --retry 3 --ssl-no-revoke -o git.zip "%GITFILE%" || goto failed
powershell -NoProfile -Command "if ((Get-FileHash -Algorithm SHA256 -LiteralPath ($env:PART + '\git.zip')).Hash -ne $env:GITSUM) { exit 1 }" || goto notgit
cd git
"%SYS%\tar.exe" -xf ..\git.zip || goto failed
popd
set "GIT=%PART%\git\cmd\git.exe"
:source
if not exist "%DEST%\.git" goto clone
rem  (What was left half-way is brought up to date first: a newer version may be what lets it get to the end. Git is told
rem  to trust that folder, because some drives, such as exFAT ones, keep no owner for it.)
"%GIT%" -C "%DEST%" %GITSSL% -c "safe.directory=%DEST:\=/%" -c core.autocrlf=true pull --ff-only "%SOURCE%" main && goto keepgit
if not exist "%DEST%\scripts\tools.ps1" goto failed
echo   The newest version did not come (the reason is above): going on with the one that is here.
goto keepgit
:clone
"%GIT%" clone %GITSSL% -c core.autocrlf=true --branch main --single-branch "%SOURCE%" "%DEST%" || goto failed
rem  This note lets the launcher move or uninstall this folder. A copy somebody downloaded by hand has none.
> "%DEST%\.git\citrone-installer" echo Downloaded by Install-Citrone.cmd
:keepgit
if defined NO_GIT if not exist "%DEST%\target\tools" mkdir "%DEST%\target\tools"
if defined NO_GIT if exist "%DEST%\%OWNGIT%" rd /s /q "%DEST%\%OWNGIT%"
rem  (An antivirus may still be reading what was just unpacked: tried for a few seconds.)
if defined NO_GIT powershell -NoProfile -Command "foreach ($n in 1..9) { try { [IO.Directory]::Move($env:PART + '\git', $env:DEST + '\' + $env:OWNGIT); break } catch { Start-Sleep 1 } }"
if defined NO_GIT rd /s /q "%PART%"
if not exist "%DEST%\scripts\tools.ps1" goto half

rem  --- 3. The rest of what building takes: scripts\tools.ps1 has the address, the size and the SHA-256 of every file.
if defined LACKS echo.
if defined LACKS echo   Getting what building takes
powershell -NoProfile -ExecutionPolicy RemoteSigned -File "%DEST%\scripts\tools.ps1" -Fetch || goto failed

rem  --- 4. The build: cargo build --locked --release for the engine, then for the launcher.
echo.
echo   Building: this takes several minutes and uses the whole processor
powershell -NoProfile -ExecutionPolicy RemoteSigned -File "%DEST%\scripts\tools.ps1" -Make || goto failed
if not exist "%EXE%" goto failed
if not exist "%ENGINE%" goto failed

rem  --- 5. The desktop shortcut, made by the launcher just built, and the launcher.
start "" /wait /D "%DEST%" "%EXE%" -Shortcut desktop
if errorlevel 1 echo   The desktop shortcut could not be made: the launcher's Settings can try again.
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

rem  --- What this PC and that folder lack: NO_GIT, NO_RUST, NO_CPP (the 64-bit C++ tools, and a Windows SDK with dxc), NO_WEB
rem  (WebView2: Windows 11 has it, some Windows 10 do not). SMART: Smart App Control is on.
:look
set "NO_GIT="
set "NO_RUST="
set "NO_CPP=1"
set "NO_WEB="
set "OWN="
set "VS="
set "SDK="
set "SMART="
set "LACKS="
set "ROOM=2"
set "WEB=Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
where git >nul 2>&1 || set "NO_GIT=1"
set "RUST=%RUSTUP_HOME%"
if not defined RUST set "RUST=%USERPROFILE%\.rustup"
if not exist "%RUST%\toolchains\1.98.1-x86_64-pc-windows-msvc\bin\cargo.exe" set "NO_RUST=1"
for /f "usebackq delims=" %%i in (`"%PF86%\Microsoft Visual Studio\Installer\vswhere.exe" -products * -version 17 -property installationPath 2^>nul`) do for /d %%m in ("%%i\VC\Tools\MSVC\*") do if exist "%%m\bin\Hostx64\x64\link.exe" set "VS=1"
for /d %%d in ("%PF86%\Windows Kits\10\bin\10.0.*") do if "%%~nxd" GEQ "10.0.22621.0" if exist "%%d\x64\dxc.exe" if exist "%%d\x64\rc.exe" if exist "%PF86%\Windows Kits\10\Lib\%%~nxd\um\x64\kernel32.lib" if exist "%PF86%\Windows Kits\10\Include\%%~nxd\um\d3d12.h" set "SDK=1"
if defined VS if defined SDK set "NO_CPP="
reg query "HKLM\SOFTWARE\WOW6432Node\%WEB%" /v pv >nul 2>&1 || reg query "HKCU\Software\%WEB%" /v pv >nul 2>&1 || set "NO_WEB=1"
reg query "HKLM\SYSTEM\CurrentControlSet\Control\CI\Policy" /v VerifiedAndReputablePolicyState 2>nul | "%SYS%\find.exe" "0x1" >nul && set "SMART=1"
if exist "%DEST%\%OWNGIT%\cmd\git.exe" if exist "%DEST%\%OWNGIT%\ucrt64\bin\git.exe" set "OWN=1"
if defined OWN set "NO_GIT="
if exist "%DEST%\target\tools\rust-1.98.1" set "NO_RUST="
if exist "%DEST%\target\tools\cpp-14.44-26100" set "NO_CPP="
if defined NO_GIT  set "LACKS=1"
if defined NO_RUST set "LACKS=1"
if defined NO_CPP  set "LACKS=1"
if defined NO_CPP  set "ROOM=3"
exit /b 0

:half
echo.
echo   This folder holds a download that did not finish, or something else that is not Citrone:
for %%p in ("%DEST%") do echo   %%~p
echo   Look inside. If it is an unfinished download, delete it and open this file again. If not, choose another folder.
echo.
choice /C FN /N /M "  [F] another folder  [N] stop "
if errorlevel 2 goto stopped
if not errorlevel 1 goto stopped
goto folder

:semicolon
echo.
echo   This folder has a semicolon in its name, and what building takes cannot be used from there:
for %%p in ("%DEST%") do echo   %%~p
echo   Nothing has been changed.
echo.
choice /C FN /N /M "  [F] another folder  [N] stop "
if errorlevel 2 goto stopped
if not errorlevel 1 goto stopped
goto folder

:noroom
echo.
echo   Too little room on that drive: Citrone and what it is built with take about %ROOM% GB. Make some room, or open
echo   this file again and press F to install on another drive. Nothing has been changed.
goto stopped

:notgit
echo.
echo   The Git that came is not the file its maker published (its SHA-256 differs), so it is not used. Try again later.

:failed
rem  (The Git got for the download is of no use without it; another run gets it again.)
cd /d "%SYS%"
if defined NO_GIT if exist "%PART%\git" rd /s /q "%PART%"
echo.
echo   Not finished: the reason is in the lines above. Open this file again to go on from here, or delete
for %%p in ("%DEST%") do echo   %%~p
echo   to take away what was downloaded.
:stopped
echo.
pause
exit /b 1
