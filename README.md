<h1 align="center"><img src="docs/images/header.svg" width="100%" alt="Citrone. Freshly squeezed from source."></h1>

<p align="center">
<a href="https://github.com/citrone-mqg/citrone/releases/latest"><img src="docs/images/badge-version.svg" alt="Latest version"></a>
<a href="LICENSE"><img src="docs/images/badge-license.svg" alt="License: GPL-3.0-or-later"></a>
<a href="https://www.virustotal.com/gui/file/504d1d3b8c9e8adc6b8318591f16930bfcc4198b9851b49387d59ed307b48013"><img src="docs/images/badge-antivirus.svg" alt="Antivirus: 0 detections out of 62"></a>
<a href="#what-the-installer-does"><img src="docs/images/badge-source.svg" alt="Downloads: source only"></a>
</p>

**Console code, running natively on your PC.**

Citrone is making a console game native on Windows, piece by piece. It is tuned on AMD Radeon and Ryzen, and tested on
NVIDIA too. The game's own x86-64 code already runs directly on your processor, and most of the system functions it calls
are Windows' own. Its graphics commands become Direct3D 12 and its shaders are recompiled for your card. What it still
does the console's way is being replaced, one step at a time, with the way a PC does it. Nothing is interpreted, and there
is no virtual console in between.

## Install

<p align="center">
<a href="https://github.com/citrone-mqg/citrone/releases/latest/download/Install-Citrone.cmd"><img src="docs/images/button-install.svg" width="420" alt="Download Install-Citrone.cmd"></a>
</p>

1. **Click the button.** [Install-Citrone.cmd](https://github.com/citrone-mqg/citrone/releases/latest/download/Install-Citrone.cmd)
   downloads at once: a small text file, [printed in full below](#the-whole-file).
2. **Open the file you downloaded** and press **Y**. It gets what is missing, builds Citrone on your PC and opens the launcher.

You need Windows 10 or 11 (64 bit), about 3 GB free and your own copy of the title: none of its files are here.
**Nothing has to be installed first**, neither Git nor Visual Studio.

The browser or Windows may warn that the file comes from the internet and has no known publisher: that is so for any script without a
paid signature. You can [check it](#safety) before you open it.

<details>
<summary><b>Or with one line in PowerShell</b></summary>

It downloads the same file and opens it:

```powershell
irm https://raw.githubusercontent.com/citrone-mqg/citrone/main/Install-Citrone.cmd -OutFile "$env:TEMP\Install-Citrone.cmd"; & "$env:TEMP\Install-Citrone.cmd"
```

</details>

<details>
<summary><b>What to expect</b></summary>

- It first shows what it will do, and does nothing until you press **Y**; **F** picks another folder.
- The tools for building that your PC does not have are downloaded into Citrone's own folder, about 460 MB (530 on
  Windows 10), and are not installed in Windows.
- On a Ryzen 9 5900X the build took three to five minutes; processors with fewer cores take longer.
- If the build stops half-way, open the file again: it goes on from there.

</details>

| 44 fps | 0.72 → 0.04 ms | 417 of 587 | 0 programs to download |
|:---:|:---:|:---:|:---:|
| average over 43 minutes of play in busy scenes, menus and map left out, 1440p, no generated frames | the card's time to pick the light probes' rays, rewritten by hand, same output, at the test bench | system functions the game asks for that are Windows' own | only source code is here: one script you can read builds it on your PC |

[What we built](#what-we-built) · [How native it is](#how-native-it-is-today) · [Performance](#performance) · [First start](#first-start) ·
[Questions](#questions) · [Safety](#safety) · [Origins](#origins)

## Why Citrone

- **Work done for a PC's hardware.** The heaviest console programs are written again for your card, drawing is prepared
  with fewer locks and copies, and saving no longer has to hold a frame up. Part is on for everybody, part is there
  [to try](docs/settings.md#faster-ways-to-try).
- **The same picture.** Over the 1,546 programs compared in their shorter form, no result moved farther from the console's.
  What was wrong on screen is fixed at its cause: the far lights that blinked at night now stay on.
- **Shaders before play, not during it.** Every one is made ahead at the first start, while a panel counts them and says
  how long is left. In the two matches below, 18 frames out of 184,000 took more than 50 ms.
- **Easy to live with.** One window finds the game, checks the PC and gets what is missing with one click. **F10** changes
  settings without leaving the game, **F9** says what limits it, and your saves have a history, backups and undo.
- **Nothing hidden.** No `.exe`, no `.dll`, no zip. The installer is a text file, printed in full on this page.

## What we built

Citrone stands on an open-source project and includes work from its community ([Origins](#origins)). Everything in this
part was written here.

**On the graphics card: console programs written again for the PC**

| What | Before | Now |
|---|---:|---:|
| The program that picks the rays of the light probes, rewritten by hand | 97,752 instructions, 0.72 ms | **8,014 instructions, 0.04 ms** |
| The heaviest shaders of a frame, in shorter forms | | **1.4 to 1.9 ms less** of the card's time |
| Shader code the card loads at each change of pipeline, in the city | 40.7 KB | **31.7 KB** |

The picture is the measure. The rewritten program gave the same output in 30 scenes, and the shorter forms in all of the
303 pixel and 178 compute programs compared on the card. The third row writes what the console does in one instruction as
the card's own single instruction: over 1,546 pixel and compute programs, compared on the processor, no result is farther
from the console's than it was before. Times are from a test bench with made-up data, not from play; in busy scenes the
processor sets the pace, and less of them reaches the frame rate. For AMD cards, tried on an RX 7900 XTX only.

**On the processor: shorter frames, fewer hitches**

| What | Before | Now |
|---|---:|---:|
| Many textures arriving at once: one thread makes the memory for all, not each its own | about 200 ms with twelve threads | **about 10 ms** |
| The game saves: written beside the frame, not inside it | the frame 15 to 56 ms longer | **about 2 ms longer** |
| The pad, read when the game asks for it | 4.7 ms old | **0.04 ms old** |
| Drawing prepared with fewer locks, copies and allocations | | **0.30 ms a frame less**, 0.70 when driving |
| The tables of every draw kept in memory just used | | **0.18 ms a frame less**, 0.32 when driving |
| Texture uploads sent with the game's own work | | **0.38 ms a frame less** on foot |

The first is from a test bench. The last three were measured inside one match, turning each on and off every two seconds.

**In the picture**

- Far building lights stay on at night. Some blinked: a draw could start before the card had counted what to draw.
- The horizon no longer waves. It was the game's own heat haze, bending far trees and houses; one switch brings it back.
- The detail distance you choose is kept. The game used to put its own back.

**Against crashes and lost work**

- No set of ray-traced objects is ever empty: an empty one could make the graphics driver lose the card at the first world
  load. Each now also holds an object too small for any ray to hit.
- A first start closed early loses nothing: the game says "Saving before closing" and goes on from there the next time.

**What is on.** The texture memory, the picture and the crash fixes are on for everybody. The rest are switches in the
launcher's Lab, off until you turn them on.

<details>
<summary><b>The launcher, the F10 menu and the F9 counter</b></summary>

- One large button on Home that says what a click will do, with what is missing beside it and a button for each thing.
- A search over every setting. Each row says what the engine really gets and why, its default and the hardware it is for.
- Presets made from a scan of the card, the processor and the RAM, with one for PCs with 16 GB or less.
- After a crash, the cause in plain words when it is known, and the repairs beside it.
- After each match, a report: frame rate, slowest moments, and what to change on this PC.
- A Saves page that works like the game's own slots, with history, backups and undo.
- Updates you can skip, and a way back to the version before.
- Folders in one place: use another copy of the game, check its files, move Citrone to another disk, uninstall it.
- **F10**: mouse, keyboard or pad, search by name, three picture styles, stick curves and dead zones, and the picture
  before and after your changes.
- **F9**: three sizes, with the card's memory and the last minute's frames. Generated frames are never added in.
- A panel that counts the shaders being made, with the pace and the time left.
- Italian everywhere.

</details>

## How native it is today

This is the whole project, the community's part included.

| Part of the game | How it runs on your PC |
|---|---|
| Its own code, x86-64 | directly on your processor, nothing interpreted |
| The 587 system functions it asks for | 417 are Windows' own, 98 are code in this repository, 72 are in the game's own files; none is missing |
| Its shaders | recompiled for your card, before play |
| Its graphics commands | turned into Direct3D 12 |

The last two are where the console's way is still followed most, and where the work goes on.

## Performance

Two long matches on the same PC, read from the engine's own logs. **Generated frames are not counted, and neither are menus,
the map and loading**: they run faster than the game and would raise every average.

| | Latest match, busy scenes | Long match |
|---|---:|---:|
| Time in play | 43 min 42 s | 21 min 38 s |
| **Average** | **44 fps** | **52 fps** |
| Median | 45 fps | 54 fps |
| 1% low | 27 fps | 27 fps |
| 0.1% low | 22 fps | 15 fps |
| Slowest five seconds | 30 fps | 32 fps |
| Longest frame | 80 ms | 1.5 s, once |
| Start to the title's menu | 12 min, making every shader | 15 s |
| Errors in the log | 1 | 0 |

**The PC.** Radeon RX 7900 XTX (24 GB), Ryzen 9 5900X, 32 GB of RAM, Windows 11, 2560x1440, HDR, FSR 4 at native
resolution, ray-traced shadows on low, 2026-12-30 to 2027-01-01. Options of the launcher's Lab were on: a new
install has them off.

![Frames per second over the latest match: 44 on average over 43 minutes of play, menus and map left out](docs/images/fps-long-match.png)

**How to read it.** The two took different roads, so they are not a comparison between versions. Expect several
frames a second of difference from one to the next, more in the dense parts of the city. The latest match was in busier
scenes, 7,866 draws a frame against 5,101 in the long one (medians), and ran a test build: 1.0.6 plus changes that are
not out yet. It made every shader at its start, hence the 12 minutes. Its one error: a copy from the game's memory took
in 312 bytes that the card had taken over in the same frame. Whether it showed in the picture is not known. The long
match had one pause of 1.5 s whose cause is not known yet.

**Where the memory goes**, from the F9 panel in a short match of Citrone 1.0.0: 11.0 GB of video memory in use out of a budget
of 23.2. Texture objects 3.3 GB, streamed textures 2.3, ray tracing 1.3, the title's memory copies 1.3, everything else
2.8.

## What the installer does

`Install-Citrone.cmd` is a text file, not a program. In order:

| Step | What happens | Where it comes from | What checks it |
|---|---|---|---|
| 1 | It lists what is missing and what it will do, and asks. A folder with other things in it, or a drive with too little room, stops it there | your PC | you |
| 2 | It downloads this source code into `%LOCALAPPDATA%\Programs\Citrone`, or the folder you picked. If your PC has no Git, it gets Git's portable copy first | this repository; Git for Windows, on GitHub too | Git's own hashes; the SHA-256 in the script |
| 3 | It gets the rest of what is missing: Rust, Microsoft's C++ compiler and the Windows SDK. They are unpacked in `target\tools` of that folder | rust-lang.org; Microsoft, and its packages on nuget.org | the size and the SHA-256 of every file, all written in [scripts/tools.ps1](scripts/tools.ps1) |
| 4 | It builds the engine and the launcher there | the libraries of `Cargo.lock`, from crates.io | cargo compares each library's SHA-256 with the one in `Cargo.lock` |
| 5 | It makes the desktop shortcut and opens the launcher | your PC | |

What it does **not** do:

- it downloads no program of ours, in any form, and runs no hidden or encoded command;
- it does not touch the antivirus, its exclusions, the firewall or PowerShell's settings;
- it installs no build tool in Windows and never asks for administrator rights. One thing goes into Windows, for your user
  alone and only where it is missing (some Windows 10): Microsoft's WebView2, which shows the launcher's page, with
  Microsoft's own installer, run only if its signature is valid;
- it adds no service and nothing that starts with Windows, and sends nothing about you or your PC.

Microsoft's compiler and SDK come under Microsoft's terms ([compiler](https://go.microsoft.com/fwlink/?LinkId=2179911),
[SDK](https://aka.ms/WinSDKLicenseURL)): the script shows both links before you press **Y**. If your PC already has Git,
this very version of Rust or the C++ tools (Visual Studio 2022 or newer, with a Windows 11 SDK), it uses those and
downloads only the rest.

### The whole file

This is all of it, line by line, the same text as the file in this repository:

<!-- installer -->
```bat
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
```
<!-- /installer -->

## Safety

**Check the file you downloaded.** Its SHA-256 has to be this one:

```text
  SHA-256  504d1d3b8c9e8adc6b8318591f16930bfcc4198b9851b49387d59ed307b48013
```

```powershell
Get-FileHash "$HOME\Downloads\Install-Citrone.cmd"
```

(The line for PowerShell puts the file in `$env:TEMP`, not in `$HOME\Downloads`.)

VirusTotal's report on this very file, 2027-01-01: [0 detections out of 62 engines](https://www.virustotal.com/gui/file/504d1d3b8c9e8adc6b8318591f16930bfcc4198b9851b49387d59ed307b48013).

**Check the source.** Everything that is built is in this repository. The commit your copy was built
from is in the launcher's **Update** page and on the first lines of the log. On version 1.0.6, 2,157 automated tests of
the engine, 149 of the launcher and 50 of its page passed (2027-01-01).

**Do it by hand**, if you would rather not run a script. With Git, Rust and the C++ tools installed, these are the same
steps:

```powershell
git clone https://github.com/citrone-mqg/citrone
cd citrone
cargo build --locked --release
cd launcher
cargo build --locked --release
cd ..
.\launcher.cmd
```

Without them, download the source code as a zip (**Code**, **Download ZIP**), unpack it and, in a PowerShell window in that folder:

```powershell
powershell -ExecutionPolicy Bypass -File scripts\tools.ps1 -Fetch
powershell -ExecutionPolicy Bypass -File scripts\tools.ps1 -Make
.\launcher.cmd
```

The first line gets the build tools into that folder, the second builds. A copy made from the zip does not update itself.

**What the launcher downloads later**, only when you press the button for it:

| What | From | Check |
|---|---|---|
| Direct3D 12 Agility SDK | nuget.org | size, SHA-512 and its maker's digital signature |
| Visual C++ runtime | aka.ms | digital signature; Windows asks before it installs |
| AMD's FSR files | AMD's FidelityFX SDK on GitHub (GPUOpen) | SHA-256 and AMD's digital signature |
| NVIDIA's DLSS, NVIDIA cards only | NVIDIA's DLSS SDK on GitHub | SHA-256 and NVIDIA's digital signature |
| Apex's frame generation (beta, optional, not part of Citrone) | Apex Compute's own page on GitHub | SHA-256 and Apex's digital signature |

**What it changes on the PC.** Its folder, the desktop shortcut, its line in Windows' installed apps (so that Windows can
uninstall it), and `%LOCALAPPDATA%\hle` (settings, caches, logs, saves and their backups). If your PC has Rust already, the
libraries Citrone is built with are kept where Rust keeps those of every program (`%USERPROFILE%\.cargo`). How to report a security problem: [SECURITY.md](SECURITY.md).

## First start

Open **Citrone** from the desktop. Point it at the folder of your copy of the title if it does not find it by itself,
press the button beside what Home says is missing, then **Play**.

The first time, every shader is prepared while the title waits at its menu; a panel at the top counts them and says how
long is left. On an RX 7900 XTX with a Ryzen 9 5900X that is about 24 minutes, and it happens again after a new graphics
driver. Later starts load them from the disk.

<p align="center"><img src="docs/images/loading.gif" width="640" alt="The preparation panel: shaders, pipelines and saving to disk, with a citrus slice that fills up"></p>

**The guides**

- [Settings](docs/settings.md): the ones that change how the game runs and looks, and the faster ways to try.
- [Controls](docs/controls-and-input.md): keys, DualSense, other pads.
- [When something goes wrong](docs/troubleshooting-and-crashes.md): by what you see, with the exit codes.
- [Every setting of the engine](docs/environment-variables.md), most of them for tests. Folders can be moved in `hle.toml` (`game_dir`,
  `cache_dir`, `data_dir`).

## Questions

**Is it an emulator?** No. The game's code runs on your processor as it is. Citrone answers the calls it makes to its
system and translates its graphics.

**Do I need an AMD card?** It is tuned and measured on one. NVIDIA cards are supported too, with DLSS and one click for the
driver's shader memory, but they are tested less. Any card needs DirectX ray tracing, mesh shaders and shader model 6.6.

**Why is there no program to download?** So that nobody has to trust one. You read the source, your PC builds it.

**Do I have to install Git, Rust or Visual Studio?** No. What is missing is downloaded into Citrone's own folder, from its
makers, and goes away with it.

**Why is the first start so long?** Every shader is made once, before play instead of during it.
Later starts take well under a minute.

**Something does not work.** [The guide](docs/troubleshooting-and-crashes.md) goes by what you see on the screen. If it is not
there, press **Problem** in the launcher, make the log pack and open an [issue](https://github.com/citrone-mqg/citrone/issues).

## Updates and removal

**Updates.** The launcher says when there is something new and what it is. **Update now** downloads the new source code
and builds it, after you confirm; if a step fails, the version you had stays. A build tool that is missing is got the same way.

**Versions** are `1.0.1`, `1.0.2`, `1.0.3` and so on, the last number growing by one each time. The number is in
[VERSION](VERSION), what changed in [CHANGELOG.md](CHANGELOG.md).

**To move it**, open **Settings**, **Folders** in the launcher and press **Move**. It is copied first, then opened from
there; the old folder goes only after that.

**To remove it**, press **Uninstall** in **Settings**, or in Windows' installed apps. If the launcher does not open any
more, delete its folder (`%LOCALAPPDATA%\Programs\Citrone`, or the one you chose) and its shortcuts by hand: only its line in
Windows' installed apps is left then. Your saves and settings stay in `%LOCALAPPDATA%\hle`: delete
that too only if you do not want them. The game's own files are never touched. The build tools the installer got are in
Citrone's folder and go away with it.

## Names

The files are still called `hle.exe` and `hle-launcher.exe`, and the settings start with `HLE_`: graphics drivers keep
their shader caches and profiles by the program's name, so renaming it would make every shader be prepared again. The
name Citrone has nothing to do with emulators of similar names.

## Origins

Citrone is a modified version of an existing open-source project under the GPL-3.0, and it includes work by other people
of its community. That work is theirs and we claim no credit for it. [What we built](#what-we-built) lists only what was
written here. Code brought over from other projects keeps its licence notice in the file it is in.

License: [GPL-3.0-or-later](LICENSE). This project's own changes were made with [Claude
Code](https://claude.com/claude-code). Maintained by **citrone-mqg**.
