# Citrone

**Console code, running natively on your PC.**

Citrone is a translation layer for Windows, tuned for AMD Radeon and Ryzen. The game's own x86-64 code runs directly on
your processor. Around it, Citrone provides the system services it expects, turns its graphics commands into Direct3D 12
and recompiles its shaders for your card. Nothing is interpreted, and there is no virtual console in between.

| 53 fps | 0 | 1 script | 0 programs to download |
|:---:|:---:|:---:|:---:|
| average over 21 minutes of play, 1440p, no generated frames | errors in the log of that match | you can read all of it, then it builds everything on your PC | only source code is here |

You need your own copy of the title: none of its files are in this repository.

[Install](#install) · [Performance](#performance) · [What we built](#what-we-built) · [First start](#first-start) ·
[Questions](#questions) · [Safety](#safety) · [Origins](#origins)

## Why Citrone

- **One window for everything.** The launcher finds the game's folder, checks the PC, gets what is missing with one click
  and says in plain words what each setting does.
- **Shaders before play, not during it.** Every one is made ahead at the first start, while a panel counts them and says
  how long is left. In the long match below, 3 frames out of 68,000 took more than 50 ms.
- **Your saves are safe.** A page of its own with a history, backups and undo.
- **Settings without leaving the game.** **F10** opens them over the picture, **F9** shows where each millisecond and each
  gigabyte goes.
- **Nothing hidden.** No `.exe`, no `.dll`, no zip. The installer is a text file, printed in full on this page.

## Performance

Three matches on the same PC, read from the engine's own logs. **Generated frames are not counted.**

| | Long match | Short match | Citrone 1.0.0, built from this page |
|---|---:|---:|---:|
| Time in play | 21 min 28 s | 1 min 21 s | 50 s |
| **Average** | **53 fps** | **65 fps** | **58 fps** |
| Median | 54 fps | 65 fps | 57 fps |
| 1% low | 28 fps | 48 fps | 37 fps |
| 0.1% low | 16 fps | 31 fps | 26 fps |
| Slowest five seconds | 32 fps | 64 fps | 49 fps |
| Longest frame | 1.5 s, once | 36 ms | 51 ms |
| Start to the title's menu | 15 s | 25 s | 22 s |
| Errors in the log | 0 | 0 | 0 |

**The PC.** Radeon RX 7900 XTX (24 GB), Ryzen 9 5900X, 32 GB of RAM, Windows 11, 2560x1440, HDR, FSR 4 at native
resolution, ray-traced shadows on low, 2026-12-30 and 31. Options of the launcher's Lab were on: a new install has them off.

**How to read it.** The matches took different roads, so they are not a comparison between versions. Expect several frames
a second of difference from one to the next, more in the dense parts of the city. The long match had one pause of 1.5 s
whose cause is not known yet.

**Where the memory goes**, from the F9 panel in the third match: 11.0 GB of video memory in use out of a budget of 23.2.
Texture objects 3.3 GB, streamed textures 2.3, ray tracing 1.3, the title's memory copies 1.3, everything else 2.8.

## What we built

Citrone stands on an open-source project and on the work of its community ([Origins](#origins)). This part is ours.

**The launcher**

- Home with a list of what is missing and a button for each thing, checked before it is put in place.
- Settings in plain words, each with its default and the hardware it is for.
- Presets made from a scan of the card, the processor and the RAM, with one for PCs with 16 GB or less.
- A Saves page that works like the game's own slots, with history, backups and undo.
- A report after each match: frame rate, slowest moments, and what to change on this PC.
- The Lab: each new idea is a switch of its own, off by default, and can be turned off alone.

**The first start**

- Shaders and pipelines made ahead, with a panel that shows the count, the pace and the time left.
- Closing early loses nothing: the game says "Saving before closing" and goes on from there the next time.

**Frame time.** Each of these is a switch in the Lab, measured by turning it on and off every two seconds inside the same match:

| Change | Saved per frame |
|---|---:|
| Heaps held once, shorter command lists, streaming buffers used again | 0.30 ms (0.70 ms when driving) |
| Shader tables written when they are bound | 0.18 ms (0.32 ms when driving) |
| Preparation work done together | 0.38 ms on foot |

**Picture and play**

- Far building lights that stay on at night.
- A horizon that no longer waves.
- Shorter shader forms, and saves written with no hitch, both as switches in the Lab.
- F10 with its own colours and a Quit button, a resource counter on **F3**, and Italian.

1,942 automated tests passed on the engine's last build (2026-12-30).

## Install

You need Windows 10 or 11 (64 bit), about 2 GB free for the source and the build, and some GB more for the build
tools if they are not there yet.

**With a double-click.** Open [Install-Citrone.cmd](Install-Citrone.cmd), press **Download raw file** (the arrow at the
top right of the file), then open the file you downloaded. Windows may warn that it comes from the internet and has no
known publisher: that is so for any script without a paid signature. Read it first, it is all [below](#the-whole-file).

**With one line**, in a PowerShell window. It downloads the same file and opens it:

```powershell
irm https://raw.githubusercontent.com/citrone-mqg/citrone/main/Install-Citrone.cmd -OutFile "$env:TEMP\Install-Citrone.cmd"; & "$env:TEMP\Install-Citrone.cmd"
```

Either way it first shows what it will do, and does nothing until you press **Y**. On a Ryzen 9 5900X the build took
three to five minutes; processors with fewer cores take longer. If it stops half-way, open it again: it goes on from there.

## What the installer does

`Install-Citrone.cmd` is a text file, not a program. In order:

| Step | What happens | Where it comes from | What checks it |
|---|---|---|---|
| 1 | It lists what is missing and what it will do, and asks | your PC | you |
| 2 | It installs the build tools that are missing: Git, Rust, Microsoft's C++ tools with the Windows SDK | their makers, through `winget`, Microsoft's package manager, which shows their terms | `winget` compares each download's SHA-256 |
| 3 | It downloads this source code into `%LOCALAPPDATA%\Programs\Citrone` | this repository, over https | Git's own hashes |
| 4 | It builds the engine and the launcher there | the libraries of `Cargo.lock`, from crates.io | cargo compares each library's SHA-256 with the one in `Cargo.lock` |
| 5 | It makes the desktop shortcut and opens the launcher | your PC | |

What it does **not** do:

- it downloads no program of ours, in any form, and runs no hidden or encoded command;
- it does not touch the antivirus, its exclusions, the firewall or PowerShell's settings;
- it does not ask for administrator rights for itself. Only the installers of the build tools may ask, and Windows
  shows whose they are;
- it adds no service and nothing that starts with Windows, and sends nothing about you or your PC.

### The whole file

This is all of it, line by line, the same text as the file in this repository:

<!-- installer -->
```bat
@echo off
rem  Install-Citrone.cmd -- installs Citrone by building it on this PC from its public source code.
rem
rem  This is a text file: open it with Notepad and read it, everything it does is below, in this order.
rem    1. says what it is about to do and asks: nothing happens before you press Y
rem    2. gets the build tools that are missing with winget, Microsoft's own package manager
rem    3. downloads the source code with Git, into %LOCALAPPDATA%\Programs\Citrone
rem    4. builds it here with cargo (--locked: each library must match the SHA-256 kept in Cargo.lock)
rem    5. makes a desktop shortcut and opens the launcher
rem  It downloads no program of ours, hides nothing, leaves the antivirus and Windows' settings alone, and
rem  starts nothing with Windows. Another folder: Install-Citrone.cmd "D:\Games\Citrone"
setlocal EnableExtensions DisableDelayedExpansion
title Citrone
set "SOURCE=https://github.com/citrone-mqg/citrone"
set "DEST=%LOCALAPPDATA%\Programs\Citrone"
if not "%~1"=="" set "DEST=%~f1"
set "EXE=%DEST%\target\release\hle-launcher.exe"
set "ENGINE=%DEST%\target\release\hle.exe"
set "PF86=%ProgramFiles(x86)%"
set "PATH=%PATH%;%ProgramFiles%\Git\cmd;%LOCALAPPDATA%\Programs\Git\cmd;%USERPROFILE%\.cargo\bin"

rem  --- Already installed: only opened. It updates itself from its Updates page.
if exist "%EXE%" if exist "%ENGINE%" goto open

rem  --- 1. What is missing, what will happen, and the question.
call :look
echo.
echo   Citrone will be built on this PC from its source code.
echo.
echo     Source code   %SOURCE%
echo     Folder        %DEST%
if defined NO_GIT  echo     To install    Git                     (winget: Git.Git)
if defined NO_RUST echo     To install    Rust                    (winget: Rustlang.Rustup)
if defined NO_CPP  echo     To install    Microsoft C++ tools     (winget: Microsoft.VisualStudio.2022.BuildTools)
if defined NO_CPP  echo                   Several GB. Windows asks for permission: it is Microsoft's installer.
echo.
echo   Nothing has been changed so far.
echo.
choice /C YN /N /M "  Go on? [Y/N] "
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

rem  --- 3. The source code. A folder left by an install that was cut short is taken up again.
:code
echo.
echo   Downloading the source code
if exist "%DEST%\.git" goto build
git clone --branch main --single-branch "%SOURCE%" "%DEST%"
if errorlevel 1 goto failed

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
echo   Installed in %DEST%
:open
echo   Opening Citrone
start "" /D "%DEST%" "%EXE%"
exit /b 0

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

:failed
echo.
echo   Not finished: the reason is in the lines above. Open this file again to go on from here, or delete
echo   %DEST%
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
  SHA-256  9310561117431fe87c8689dcdc6b6aeca59287df618486d4ea96bf04662e137d
```

```powershell
Get-FileHash "$env:TEMP\Install-Citrone.cmd"
```

VirusTotal's report on this very file, 2026-12-31: [0 detections out of 61 engines](https://www.virustotal.com/gui/file/9310561117431fe87c8689dcdc6b6aeca59287df618486d4ea96bf04662e137d).

**Check the source.** Everything that is built is in this repository. The commit your copy was built
from is in the launcher's **Updates** page and on the first lines of the log.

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

**What the launcher downloads later**, only when you press the button for it:

| What | From | Check |
|---|---|---|
| Direct3D 12 Agility SDK | nuget.org | size, SHA-512 and its maker's digital signature |
| Visual C++ runtime | aka.ms | digital signature; Windows asks before it installs |
| AMD's FSR files | AMD's FidelityFX SDK on GitHub (GPUOpen) | SHA-256 and AMD's digital signature |
| NVIDIA's DLSS, NVIDIA cards only | NVIDIA's DLSS SDK on GitHub | SHA-256 and NVIDIA's digital signature |

**What it changes on the PC.** Its folder, the desktop shortcut, and `%LOCALAPPDATA%\hle` (settings, caches, logs, saves
and their backups). How to report a security problem: [SECURITY.md](SECURITY.md).

## First start

Open **Citrone** from the desktop. Point it at the folder of your copy of the title if it does not find it by itself,
press **Get it** where Home says something is missing, then **Start**.

The first time, every shader is prepared while the title waits at its menu; a panel at the top counts them and says how
long is left. On an RX 7900 XTX with a Ryzen 9 5900X that is about 24 minutes, and it happens again after a new graphics
driver. Later starts load them from the disk.

**The guides**

- [Controls](docs/controls-and-input.md): keys, DualSense, other pads.
- [When something goes wrong](docs/troubleshooting-and-crashes.md): by what you see, with the exit codes.
- [Every setting of the engine](docs/environment-variables.md). Folders can be moved in `hle.toml` (`game_dir`,
  `cache_dir`, `data_dir`).

## Questions

**Is it an emulator?** No. The game's code runs on your processor as it is. Citrone answers the calls it makes to its
system and translates its graphics.

**Do I need an AMD card?** It is tuned and measured on one. NVIDIA cards are supported too, with DLSS and one click for the
driver's shader memory, but they are tested less. Any card needs DirectX ray tracing, mesh shaders and shader model 6.6.

**Why is there no program to download?** So that nobody has to trust one. You read the source, your PC builds it.

**Why is the first start so long?** Every shader is made once, before play instead of during it.
Later starts take well under a minute.

**Something does not work.** [The guide](docs/troubleshooting-and-crashes.md) goes by what you see on the screen. If it is not
there, **Make the log pack** in the launcher and open an [issue](https://github.com/citrone-mqg/citrone/issues).

## Updates and removal

**Updates.** The launcher says when there is something new and what it is. **Update now** downloads the new source code
and builds it, after you confirm; if a step fails, the version you had stays.

**Versions** are `1.0.0`, `1.0.1`, `1.0.2` and so on, the last number growing by one each time. The number is in
[VERSION](VERSION), what changed in [CHANGELOG.md](CHANGELOG.md).

**To remove it**, close it and delete `%LOCALAPPDATA%\Programs\Citrone` and the desktop shortcut. Your saves and settings
are in `%LOCALAPPDATA%\hle`: delete that too only if you do not want them. Git, Rust and the C++ tools are uninstalled
from Windows' installed apps, if nothing else uses them.

## Names

The files are still called `hle.exe` and `hle-launcher.exe`, and the settings start with `HLE_`: graphics drivers keep
their shader caches and profiles by the program's name, so renaming it would make every shader be prepared again. The
name Citrone has nothing to do with emulators of similar names.

## Origins

Citrone is a modified version of an existing GPL-3.0 open-source project, and it includes changes written by other people
of its community. Their authorship is not ours and we claim no credit for it: the translation layer itself, the FSR, DLSS
and frame generation integration, the PC controls, the frame-rate unlock and many fixes are theirs. [What we
built](#what-we-built) lists what was written here, and [CHANGELOG.md](CHANGELOG.md) marks the community's work entry by
entry. Code brought over from other projects keeps its licence notice in the file it is in.

License: [GPL-3.0-or-later](LICENSE). This project's own changes were made with [Claude
Code](https://claude.com/claude-code). Maintained by **citrone-mqg**.
