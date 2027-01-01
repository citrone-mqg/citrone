# Security

## Reporting a problem

If you find a security problem in this repository's code, report it privately through the repository's **Security** tab
(Report a vulnerability). If that is not available to you, open an issue that says only that you have a security report,
without the details, and you will be given a private way to send them.

## What is published here

Source code only. This repository and its releases hold no `.exe`, no `.dll` and no archive with programs in it: if
someone gives you a ready-made Citrone program, it does not come from here.

`Install-Citrone.cmd` is a text file that builds Citrone on your PC. [README.md](README.md#the-whole-file) shows all of
it, says what each step does and gives its SHA-256. The build tools your PC does not have come from their makers' own
sites: [scripts/tools.ps1](scripts/tools.ps1) has the address, the size and the SHA-256 of every file, and one that differs
is thrown away. They stay in Citrone's folder and are not installed in Windows.

## Antivirus

- The programs are built on your own PC, so they carry no signature and no antivirus has seen them before. Some engines
  judge new files by their traits and may flag them (labels ending in `!ml`, or "malicious confidence"): that is a guess,
  not a known threat. Do not turn your antivirus off for it: open an issue with the name of the file and of the detection.
- **Smart App Control** (some Windows 11 PCs have it on) stops every program that was just built and has no paid signature, so Citrone
  cannot be built while it is on. The installer says so before it starts, and does not touch it.
- Windows may warn about `Install-Citrone.cmd` when it was downloaded with a browser, because it has no known publisher.
  Read it before you open it, and compare its SHA-256. VirusTotal's report on it, 2027-01-01:
  [0 detections out of 62 engines](https://www.virustotal.com/gui/file/504d1d3b8c9e8adc6b8318591f16930bfcc4198b9851b49387d59ed307b48013).
