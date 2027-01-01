# What building Citrone takes, with nothing installed in Windows: Git, Rust, and Microsoft's C++ compiler
# with the Windows SDK.
#   scripts\tools.ps1          says what it takes and what of it is here; changes nothing
#   scripts\tools.ps1 -Fetch   gets what this PC has not, into target\tools of this folder
#   scripts\tools.ps1 -Make    builds the engine and the launcher with it (cargo build --locked --release)
#   -OwnOnly   the copies in target\tools, also where this PC has the same programs installed
# What this PC has already is used as it is. The rest comes from its makers' own addresses, listed below with
# the size and the SHA-256 of every file: one that differs is thrown away. The files are unpacked in
# target\tools and nowhere else: no installer runs (WebView2's is the one exception, Get-WebView2), no
# administrator rights, nothing in PATH, in the registry or in the user's folder. Deleting target\tools takes
# them away; the next update gets them again. Microsoft's pieces come under Microsoft's terms ($toolsTerms),
# which Install-Citrone.cmd and the launcher name before they get them.
# Install-Citrone.cmd runs this file; scripts\launcher.ps1 reads it (. tools.ps1) and calls Get-ToolsHere,
# Get-ToolsLacking, Get-BuildTools, Use-BuildTools and Clear-OldTools. An update calls the new version's from
# the old version's launcher.ps1: these keep their names, their parameters and what they give back.
param([switch]$Fetch, [switch]$Make, [switch]$OwnOnly)

$toolsRepo = Split-Path $PSScriptRoot -Parent
$toolsHome = Join-Path $toolsRepo 'target\tools'
$toolsOwn = $OwnOnly.IsPresent -or $env:HLE_OWN_TOOLS -eq '1'
$toolsTerms = @('https://go.microsoft.com/fwlink/?LinkId=2179911', 'https://aka.ms/WinSDKLicenseURL')

# The pieces: each one's folder in target\tools (named by its version: another version is another folder),
# the room it takes there, and the files without which it is not whole.
$toolsVc = 'VC\Tools\MSVC\14.44.35207'
$toolsKit = '10.0.26100.0'
$toolsPieces = [ordered]@{
    git  = @{ Name = 'Git'; Whose = 'Git for Windows (github.com)'; Folder = 'git-2.56.1.2'; RoomMB = 125
        Need = @('cmd\git.exe', 'ucrt64\bin\git.exe') }
    rust = @{ Name = 'Rust 1.98.1'; Whose = 'rust-lang.org'; Folder = 'rust-1.98.1'; RoomMB = 460
        Need = @('bin\cargo.exe', 'bin\rustc.exe', 'lib\rustlib\x86_64-pc-windows-msvc\lib') }
    cpp  = @{ Name = 'C++ compiler and Windows SDK'; Whose = 'Microsoft'; Folder = 'cpp-14.44-26100'; RoomMB = 445
        Need = @("$toolsVc\bin\Hostx64\x64\link.exe", "$toolsVc\bin\Hostx64\x64\cl.exe", "$toolsVc\bin\Hostx64\x64\ml64.exe", "$toolsVc\include\vcruntime.h",
            "$toolsVc\lib\x64\msvcrt.lib", "$toolsVc\lib\x64\libcmt.lib", "Kits\10\Lib\$toolsKit\um\x64\kernel32.lib", "Kits\10\Lib\$toolsKit\ucrt\x64\ucrt.lib",
            "Kits\10\Include\$toolsKit\um\windows.h", "Kits\10\bin\$toolsKit\x64\rc.exe", "Kits\10\bin\$toolsKit\x64\dxc.exe", "Kits\10\bin\$toolsKit\x64\dxcompiler.dll") }
}

# Their files. Into: the folder inside the piece they are unpacked in. Strip: how many folders of the
# package's own are left out of the names. Take and Leave: what is unpacked (all of it without Take).
# Rust comes in two packings of the same files: Windows 11's tar.exe reads the smaller one, Windows 10's does not.
# The compiler's vctip.exe, which reports to its maker how the compiler is used, is left out.
$rustFrom = 'https://static.rust-lang.org/dist/2026-09-03'
$rustFor = '1.98.1-x86_64-pc-windows-msvc'
$vcFrom = 'https://download.visualstudio.microsoft.com/download/pr'
$vcName = 'Microsoft.VC.14.44.17.14'
$sdkFrom = 'https://api.nuget.org/v3-flatcontainer'
$sdkName = 'microsoft.windows.sdk.cpp'
$sdkVersion = '10.0.26100.9457'
$toolsFiles = @(
    @{ Of = 'git'; Name = 'MinGit-2.56.1.2-64-bit.zip'; Url = 'https://github.com/git-for-windows/git/releases/download/v2.56.1.windows.2/MinGit-2.56.1.2-64-bit.zip'
        Bytes = 52686313; Sha = 'E9A9CAD9BE796C049D2BF709AADB728D85615011675B8E0C67548BDA66F30D28' }
    @{ Of = 'rust'; Packing = 'xz'; Name = "rustc-$rustFor.tar.xz"; Url = "$rustFrom/rustc-$rustFor.tar.xz"
        Bytes = 71317968; Sha = 'CB5370843A9D15CE6E6CF6461B4C997722220D268D0D813C2B2B86F3ED59AC24'
        Strip = 2; Take = @("rustc-$rustFor/rustc/bin", "rustc-$rustFor/rustc/lib"); Leave = @('*.pdb') }
    @{ Of = 'rust'; Packing = 'gz'; Name = "rustc-$rustFor.tar.gz"; Url = "$rustFrom/rustc-$rustFor.tar.gz"
        Bytes = 129303021; Sha = '526753D3501852ECE15A7D06F8AB399B1B86CA81EB7BE153802DFD9342F92986'
        Strip = 2; Take = @("rustc-$rustFor/rustc/bin", "rustc-$rustFor/rustc/lib"); Leave = @('*.pdb') }
    @{ Of = 'rust'; Packing = 'xz'; Name = "cargo-$rustFor.tar.xz"; Url = "$rustFrom/cargo-$rustFor.tar.xz"
        Bytes = 10258624; Sha = 'D6E8C738A0503B16B04DB3838A38769620D553E436F632D2EBF667F793B2D44D'
        Strip = 2; Take = @("cargo-$rustFor/cargo/bin"); Leave = @('*.pdb') }
    @{ Of = 'rust'; Packing = 'gz'; Name = "cargo-$rustFor.tar.gz"; Url = "$rustFrom/cargo-$rustFor.tar.gz"
        Bytes = 14550118; Sha = 'FB5117689EA7D96578CFF842F62397737571D11276EE78F58546ACE3FBD07A13'
        Strip = 2; Take = @("cargo-$rustFor/cargo/bin"); Leave = @('*.pdb') }
    @{ Of = 'rust'; Packing = 'xz'; Name = "rust-std-$rustFor.tar.xz"; Url = "$rustFrom/rust-std-$rustFor.tar.xz"
        Bytes = 23032992; Sha = '42727764A01A54DB7423E43DB08A9C818405679AF6A9A677068E8CD4B8361242'
        Strip = 2; Take = @("rust-std-$rustFor/rust-std-x86_64-pc-windows-msvc/lib") }
    @{ Of = 'rust'; Packing = 'gz'; Name = "rust-std-$rustFor.tar.gz"; Url = "$rustFrom/rust-std-$rustFor.tar.gz"
        Bytes = 36346811; Sha = '76A8E6B6E59D54A50D7B431DE4EA965FB572A6E53E89A3F7E5EE9231BDB9E0C7'
        Strip = 2; Take = @("rust-std-$rustFor/rust-std-x86_64-pc-windows-msvc/lib") }
    @{ Of = 'cpp'; Name = "$vcName.Tools.HostX64.TargetX64.base.vsix"; Url = "$vcFrom/68398668-2749-47a9-a7be-0f777acfa4bf/fb0eb9097fcac86ae264917fa543aecb6ab88c6656f29d912de56bfde802c541/$vcName.Tools.HostX64.TargetX64.base.vsix"
        Bytes = 26606933; Sha = 'FB0EB9097FCAC86AE264917FA543AECB6AB88C6656F29D912DE56BFDE802C541'
        Strip = 1; Take = @('Contents/VC/Tools'); Leave = @('*/vctip.exe*') }
    @{ Of = 'cpp'; Name = "$vcName.Tools.HostX64.TargetX64.Res.base.enu.vsix"; Url = "$vcFrom/68398668-2749-47a9-a7be-0f777acfa4bf/aa79883c5534acad5f506f66a6e4f40c0a1f89b6867c3733d82583c34d7f0b30/$vcName.Tools.HostX64.TargetX64.Res.base.enu.vsix"
        Bytes = 231727; Sha = 'AA79883C5534ACAD5F506F66A6E4F40C0A1F89B6867C3733D82583C34D7F0B30'
        Strip = 1; Take = @('Contents/VC/Tools') }
    @{ Of = 'cpp'; Name = "$vcName.CRT.Headers.base.vsix"; Url = "$vcFrom/c610cd8c-801b-44b8-a80a-82cc382aeb43/852382a9aa73502b7849c1bcadfb603ba7175c4e8b60e6aba03c7de711d4ece5/$vcName.CRT.Headers.base.vsix"
        Bytes = 2116223; Sha = '852382A9AA73502B7849C1BCADFB603BA7175C4E8B60E6ABA03C7DE711D4ECE5'
        Strip = 1; Take = @('Contents/VC/Tools') }
    @{ Of = 'cpp'; Name = "$vcName.CRT.x64.Desktop.base.vsix"; Url = "$vcFrom/67cf767c-5e71-47c2-a54a-cd5631e28942/f01f701a7bcd9587a340898c851424f6a52bb913a70c185ff0d5bf0288c5831a/$vcName.CRT.x64.Desktop.base.vsix"
        Bytes = 50776097; Sha = 'F01F701A7BCD9587A340898C851424F6A52BB913A70C185FF0D5BF0288C5831A'
        Strip = 1; Take = @('Contents/VC/Tools'); Leave = @('*.pdb', '*/enclave/*', '*d.lib', '*d0.lib', '*d1.lib', '*/msvcm*') }
    @{ Of = 'cpp'; Name = "$vcName.CRT.x64.Store.base.vsix"; Url = "$vcFrom/67cf767c-5e71-47c2-a54a-cd5631e28942/9135b03c0df53c7a0aa9bef7230a1c2ff4263a0ee7baa7e419d034f484f6bb56/$vcName.CRT.x64.Store.base.vsix"
        Bytes = 27596908; Sha = '9135B03C0DF53C7A0AA9BEF7230A1C2FF4263A0EE7BAA7E419D034F484F6BB56'
        Strip = 1; Take = @('Contents/VC/Tools'); Leave = @('*/store/*', '*/uwp/*', '*d.lib') }
    @{ Of = 'cpp'; Name = "$sdkName.$sdkVersion.nupkg"; Url = "$sdkFrom/$sdkName/$sdkVersion/$sdkName.$sdkVersion.nupkg"
        Bytes = 160635998; Sha = '1C8B332ABBA402808880DDBA4D70E663F834DED44CF4771A2C191E9485E7CDCD'
        Into = 'Kits\10'; Strip = 1
        Take = @("c/Include/$toolsKit/ucrt", "c/Include/$toolsKit/um", "c/Include/$toolsKit/shared", "c/bin/$toolsKit/x64/rc.exe", "c/bin/$toolsKit/x64/rcdll.dll",
            "c/bin/$toolsKit/x64/dxc.exe", "c/bin/$toolsKit/x64/dxcompiler.dll", "c/bin/$toolsKit/x64/dxil.dll") }
    @{ Of = 'cpp'; Name = "$sdkName.x64.$sdkVersion.nupkg"; Url = "$sdkFrom/$sdkName.x64/$sdkVersion/$sdkName.x64.$sdkVersion.nupkg"
        Bytes = 52996057; Sha = '52BD17C63D3B6D268F385C358F34D0EB595B9C1DEB3273855ABD2EC5C095D132'
        Into = "Kits\10\Lib\$toolsKit"; Strip = 1; Take = @('c/ucrt/x64', 'c/um/x64'); Leave = @('*/libucrtd.lib', '*/ntstc_*') }
)

# This PC's own Git, its usual folders looked in too ('' if none).
function Find-PcGit {
    foreach ($c in @(Get-Command git -CommandType Application -All -ErrorAction SilentlyContinue)) {
        # (One in target\tools is not this PC's: during an update it can be the version before's.)
        if (-not $c.Source.StartsWith("$toolsHome\", [StringComparison]::OrdinalIgnoreCase)) { return $c.Source }
    }
    foreach ($p in @("$env:ProgramFiles\Git\cmd\git.exe", "${env:ProgramFiles(x86)}\Git\cmd\git.exe", "$env:LOCALAPPDATA\Programs\Git\cmd\git.exe")) {
        if (Test-Path -LiteralPath $p -PathType Leaf) { $env:Path = "$(Split-Path $p -Parent);$env:Path"; return $p }
    }
    ''
}

# This PC's own Rust: the folder rustup keeps this very version in ('' when it has not got it: rustup would
# put it in the user's folder, and here it goes into target\tools).
function Find-PcRust {
    $in = $(if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { "$env:USERPROFILE\.rustup" })
    $at = Join-Path $in "toolchains\$rustFor"
    foreach ($need in $toolsPieces.rust.Need) { if (-not (Test-Path -LiteralPath (Join-Path $at $need))) { return '' } }
    $at
}

# This PC's own C++ tools: a Visual Studio 2022 or newer (or its Build Tools) that vswhere, the Visual Studio
# Installer's own tool, lists and that has the 64-bit linker, and a Windows SDK from 10.0.22621 with dxc.exe:
# the ones before make no shader model 6.6. '' without one of the two. (Install-Citrone.cmd looks the same way.)
function Find-PcCpp {
    $x86 = ${env:ProgramFiles(x86)}
    if (-not $x86) { return '' }
    $vc = ''
    $vswhere = @(Resolve-Path -Path (Join-Path $x86 '* Visual Studio\Installer\vswhere.exe') -ErrorAction SilentlyContinue | Select-Object -First 1)
    if ($vswhere.Count) {
        foreach ($i in @(& $vswhere[0].Path -products * -version 17 -property installationPath 2>$null)) {
            if (@(Resolve-Path -Path (Join-Path $i 'VC\Tools\MSVC\*\bin\Hostx64\x64\link.exe') -ErrorAction SilentlyContinue).Count) { $vc = $i; break }
        }
    }
    if (-not $vc) { return '' }
    $kits = Join-Path $x86 'Windows Kits\10'
    foreach ($d in @(Get-ChildItem -LiteralPath (Join-Path $kits 'bin') -Directory -Filter '10.0.*' -ErrorAction SilentlyContinue)) {
        if (($d.Name -as [version]) -lt [version]'10.0.22621.0') { continue }
        $not = @('bin\{0}\x64\dxc.exe', 'bin\{0}\x64\rc.exe', 'Lib\{0}\um\x64\kernel32.lib', 'Include\{0}\um\d3d12.h' | Where-Object { -not (Test-Path -LiteralPath (Join-Path $kits ($_ -f $d.Name))) })
        if (-not $not.Count) { return $vc }
    }
    ''
}

# Whether a piece is in target\tools, whole.
function Test-ToolsPiece([string]$Piece) {
    $dir = Join-Path $toolsHome $toolsPieces[$Piece].Folder
    foreach ($need in $toolsPieces[$Piece].Need) { if (-not (Test-Path -LiteralPath (Join-Path $dir $need))) { return $false } }
    $true
}

# The packing of Rust this Windows' tar.exe can read.
function Get-RustPacking {
    $tar = Join-Path $env:SystemRoot 'System32\tar.exe'
    if ("$(& $tar --version 2>$null)" -match 'lzma') { 'xz' } else { 'gz' }
}

# The files of the pieces named.
function Get-ToolsFiles([string[]]$Pieces) {
    $packing = Get-RustPacking
    @($toolsFiles | Where-Object { $Pieces -contains $_.Of -and (-not $_.Packing -or $_.Packing -eq $packing) })
}

# What building takes, piece by piece: from = own (in target\tools: it wins, so that one folder is always
# built with the same tools), pc (this PC has it) or '' (not here); at = where; mb = its download.
function Get-ToolsHere {
    $all = [ordered]@{}
    foreach ($k in $toolsPieces.Keys) {
        $from = ''; $at = ''
        if (Test-ToolsPiece $k) { $from = 'own'; $at = Join-Path $toolsHome $toolsPieces[$k].Folder }
        elseif (-not $toolsOwn) {
            $at = $(switch ($k) {
                    'git' { Find-PcGit }
                    'rust' { Find-PcRust }
                    'cpp' { Find-PcCpp }
                })
            if ($at) { $from = 'pc' } else { $at = '' }
        }
        $mb = [int][math]::Round((Get-ToolsFiles $k | ForEach-Object { $_.Bytes } | Measure-Object -Sum).Sum / 1MB)
        $all[$k] = [pscustomobject]@{ piece = $k; name = $toolsPieces[$k].Name; whose = $toolsPieces[$k].Whose; from = $from; at = $at; mb = $mb }
    }
    $all
}

# The pieces that are not here.
function Get-ToolsLacking { @((Get-ToolsHere).Values | Where-Object { -not $_.from }) }

# A program started in $In, what it says of its errors kept in .said. It has this one's console: closing the
# window ends it too. Its arguments are plain names inside $In: the path of this folder, which can have any
# character in it, is never one of them.
# (curl and cargo do not ask whether a certificate was called back: an antivirus that looks into https has
# its own, with nowhere to ask. What they get is checked by its SHA-256.)
function Start-ToolsProgram([string]$Exe, [string]$Line, [string]$In) {
    $i = New-Object Diagnostics.ProcessStartInfo (Join-Path $env:SystemRoot "System32\$Exe"), $Line
    $i.WorkingDirectory = $In
    $i.UseShellExecute = $false
    $i.RedirectStandardError = $true
    $p = [Diagnostics.Process]::Start($i)
    @{ run = $p; said = $p.StandardError.ReadToEndAsync() }
}

# Whether a program has the file open: curl goes on to the end of its file when the run that started it is ended.
function Test-ToolsBusy([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return $false }
    try { [IO.File]::Open($Path, 'Open', 'ReadWrite', 'None').Dispose(); $false } catch [IO.IOException] { $true }
}

# Gets the pieces named into target\tools: their files downloaded some at a time (one cut short is taken up
# again where it stopped, by a later run too), each checked (its size, its SHA-256), and unpacked as soon as
# it is here; a piece is put in its place only when it is whole. $Say gets the lines to show (a file that is
# tried again), $Step the MB downloaded so far and the MB in all. Gives back why ('' when all is there) and
# kind, one word of the launcher's own for the reason (updates.rs).
function Get-BuildTools([string[]]$Pieces, [scriptblock]$Say, [scriptblock]$Step) {
    $ErrorActionPreference = 'Stop'
    $no = { param([string]$Why, [string]$Kind) [pscustomobject]@{ why = $Why; kind = $Kind } }
    if (-not $Pieces) { return (& $no '' '') }
    $files = @(Get-ToolsFiles $Pieces | Sort-Object { -$_.Bytes })
    $total = ($files | ForEach-Object { $_.Bytes } | Measure-Object -Sum).Sum
    $down = Join-Path $toolsHome 'downloads'
    $jobs = @($files | ForEach-Object { @{ file = $_; at = 'get'; had = 0L; idle = 0; tries = 0; after = [DateTime]::MinValue; run = $null; said = $null } })
    $got = $begun = -1L
    try {
        [IO.Directory]::CreateDirectory($down) | Out-Null
        $room = $total + 1MB * ($Pieces | ForEach-Object { $toolsPieces[$_].RoomMB } | Measure-Object -Sum).Sum
        $free = $(try { (New-Object IO.DriveInfo ([IO.Path]::GetPathRoot($toolsHome))).AvailableFreeSpace } catch { $null })
        if ($null -ne $free -and $free -lt $room) { return (& $no "too little room on drive $([IO.Path]::GetPathRoot($toolsHome)): $([math]::Round($free / 1MB)) MB free, and the build tools take $([math]::Round($room / 1MB)) MB while they are put in place." 'disk') }
        # What an earlier run left half unpacked.
        foreach ($k in $Pieces) {
            $part = Join-Path $toolsHome "$($toolsPieces[$k].Folder).part"
            if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Recurse -Force }
        }
        while (@($jobs | Where-Object { $_.at -ne 'done' }).Count) {
            foreach ($j in $jobs) {
                $f = $j.file
                $here = Join-Path $down $f.Name
                if ($j.run) {
                    if (-not $j.run.HasExited) { continue }
                    $code = $j.run.ExitCode
                    $said = "$($j.said.Result)".Trim() -replace '\s*\r?\n\s*', ' '
                    $j.run.Dispose()
                    $j.run = $null
                    if ($j.at -eq 'getting') {
                        $j.at = 'check'
                        if ($code) {
                            # 23: curl could not write the file; 33 and 416: the server does not go on from the middle.
                            if ($code -eq 33 -or $said -match '\b416\b') { Remove-Item -LiteralPath "$here.part" -Force -ErrorAction SilentlyContinue }
                            # A line that is cut now and then gets there all the same: what counts is the tries in a row that
                            # bring nothing, about a minute of them once something has come, some seconds before.
                            if ((Test-Path -LiteralPath "$here.part") -and (Get-Item -LiteralPath "$here.part").Length -gt $j.had) { $j.idle = 0 }
                            $j.idle++
                            $j.tries++
                            if ($code -eq 23 -or $j.idle -gt $(if ($got -gt $begun) { 6 } else { 2 }) -or $j.tries -ge 50) {
                                return (& $no "$($f.Name) could not be downloaded from $(([Uri]$f.Url).Host) ($said)." $(if ($code -eq 23) { 'disk' } else { 'network' }))
                            }
                            & $Say "$($f.Name): the download stopped ($said). Trying again."
                            $j.after = [DateTime]::UtcNow.AddSeconds([math]::Min(20, [math]::Pow(2, $j.idle)))
                            $j.at = 'get'
                        }
                    } else {
                        if ($code) { return (& $no "$($f.Name) could not be unpacked ($said)." $(if ($said -match 'No space') { 'disk' } else { '' })) }
                        $j.at = 'done'
                    }
                }
                if ($j.at -eq 'get') {
                    if ([DateTime]::UtcNow -lt $j.after -or (Test-ToolsBusy "$here.part")) { continue }
                    $have = $(if (Test-Path -LiteralPath $here) { $f.Bytes } elseif (Test-Path -LiteralPath "$here.part") { (Get-Item -LiteralPath "$here.part").Length } else { 0 })
                    if ($have -ge $f.Bytes) { $j.at = 'check' }
                    elseif (@($jobs | Where-Object { $_.at -eq 'getting' }).Count -lt 6) {
                        $p = Start-ToolsProgram 'curl.exe' "-fsSL --proto =https --ssl-no-revoke --connect-timeout 30 --speed-limit 1000 --speed-time 60 -C - -A Citrone -o $($f.Name).part `"$($f.Url)`"" $down
                        $j.run = $p.run; $j.said = $p.said; $j.had = $have; $j.at = 'getting'
                    }
                }
                if ($j.at -eq 'check') {
                    if (Test-Path -LiteralPath "$here.part") { Move-Item -LiteralPath "$here.part" -Destination $here -Force }
                    if ((Get-Item -LiteralPath $here).Length -ne $f.Bytes -or (Get-FileHash -Algorithm SHA256 -LiteralPath $here).Hash -ne $f.Sha) {
                        Remove-Item -LiteralPath $here -Force
                        if ($j.bad) { return (& $no "$($f.Name) is not the file its maker published (its size or its SHA-256 differs): thrown away." 'checksum') }
                        $j.bad = $true
                        & $Say "$($f.Name) came damaged: downloading it again."
                        $j.at = 'get'
                    } else {
                        $into = Join-Path $toolsHome "$($toolsPieces[$f.Of].Folder).part"
                        $up = '..\'
                        if ($f.Into) { $into = Join-Path $into $f.Into; $up = '..\' * (1 + $f.Into.Split('\').Count) }
                        [IO.Directory]::CreateDirectory($into) | Out-Null
                        $line = "-xf ${up}downloads\$($f.Name)"
                        if ($f.Strip) { $line += " --strip-components $($f.Strip)" }
                        foreach ($x in $f.Leave) { $line += " --exclude `"$x`"" }
                        foreach ($x in $f.Take) { $line += " `"$x`"" }
                        $p = Start-ToolsProgram 'tar.exe' $line $into
                        $j.run = $p.run; $j.said = $p.said; $j.at = 'unpacking'
                    }
                }
            }
            $got = 0L
            foreach ($j in $jobs) {
                if ($j.at -notin @('get', 'getting')) { $got += $j.file.Bytes; continue }
                $p = Join-Path $down "$($j.file.Name).part"
                if (Test-Path -LiteralPath $p) { $got += [math]::Min($j.file.Bytes, (Get-Item -LiteralPath $p).Length) }
            }
            if ($begun -lt 0) { $begun = $got }
            if ($Step) { & $Step ([int]($got / 1MB)) ([int]($total / 1MB)) }
            Start-Sleep -Milliseconds 100
        }
        foreach ($k in $Pieces) {
            $at = Join-Path $toolsHome $toolsPieces[$k].Folder
            foreach ($need in $toolsPieces[$k].Need) {
                # An antivirus takes a file it does not like away as soon as it is written.
                if (-not (Test-Path -LiteralPath (Join-Path "$at.part" $need))) { return (& $no "$need of $($toolsPieces[$k].Name) was taken away as soon as it was written (an antivirus?)." 'virus') }
            }
            if (Test-Path -LiteralPath $at) { Remove-Item -LiteralPath $at -Recurse -Force }
            # (Tried again for some seconds: an antivirus may still hold a file just written.)
            for ($try = 1; ; $try++) {
                try { [IO.Directory]::Move("$at.part", $at); break }
                catch { if ($try -ge 20) { return (& $no "$($toolsPieces[$k].Name) could not be put in its place ($($_.Exception.Message -replace '\s+$', ''))." 'inuse') }; Start-Sleep -Milliseconds 500 }
            }
        }
        foreach ($f in $files) { Remove-Item -LiteralPath (Join-Path $down $f.Name) -Force -ErrorAction SilentlyContinue }
        if (-not @(Get-ChildItem -LiteralPath $down -Force).Count) { Remove-Item -LiteralPath $down -Force -ErrorAction SilentlyContinue }
        & $no '' ''
    } catch {
        & $no ($_.Exception.Message -replace '\s+$', '') $(if ('{0:X8}' -f $_.Exception.HResult -in @('80070070', '80070027')) { 'disk' } else { '' })
    } finally {
        foreach ($j in $jobs) { if ($j.run) { try { $j.run.Kill() } catch { } } }
    }
}

# This process's environment for a build: Rust's folder, this PC's or ours, and the other pieces from target\tools
# put first (cargo finds this PC's own C++ by itself). cargo keeps the libraries it downloads in target\tools as
# well when it is ours.
function Use-BuildTools($Here = (Get-ToolsHere)) {
    $first = { param([string]$Dir) $env:PATH = "$Dir;" + $env:PATH.Replace("$Dir;", '') }
    # One library writes the path of a file in a C source, in UTF-8: without this the compiler does not find it in a
    # folder with an accent in its name (and a user's folder has the user's name).
    if ("$env:CL" -notmatch '/utf-8') { $env:CL = "$env:CL /utf-8".Trim() }
    # The build asks Git which commit it is made from. On a drive that keeps no owners, such as an exFAT one, Git
    # wants to hear that the folder is to be trusted.
    $env:GIT_CONFIG_COUNT = '1'
    $env:GIT_CONFIG_KEY_0 = 'safe.directory'; $env:GIT_CONFIG_VALUE_0 = $toolsRepo.Replace('\', '/')
    if ($here.git.from -eq 'own') {
        & $first "$($here.git.at)\cmd"
        # This copy of Git trusts the certificates Windows trusts, as a browser does.
        $env:GIT_CONFIG_COUNT = '3'
        $env:GIT_CONFIG_KEY_1 = 'http.sslBackend'; $env:GIT_CONFIG_VALUE_1 = 'schannel'
        $env:GIT_CONFIG_KEY_2 = 'http.schannelCheckRevoke'; $env:GIT_CONFIG_VALUE_2 = 'false'
    }
    if ($here.cpp.from -eq 'own') {
        $vc = Join-Path $here.cpp.at $toolsVc
        $kit = Join-Path $here.cpp.at 'Kits\10'
        & $first "$kit\bin\$toolsKit\x64"
        & $first "$vc\bin\Hostx64\x64"
        $env:VCINSTALLDIR = "$($here.cpp.at)\VC\"
        $env:VCToolsInstallDir = "$vc\"
        $env:WindowsSdkDir = "$kit\"
        $env:VSCMD_ARG_TGT_ARCH = 'x64'
        $env:INCLUDE = "$vc\include;$kit\Include\$toolsKit\ucrt;$kit\Include\$toolsKit\um;$kit\Include\$toolsKit\shared"
        $env:LIB = "$vc\lib\x64;$kit\Lib\$toolsKit\ucrt\x64;$kit\Lib\$toolsKit\um\x64"
        $env:DXC = "$kit\bin\$toolsKit\x64\dxc.exe"
        # The maker's libraries come without their debug files: one warning each, of no use to who installs.
        if ("$env:LINK" -notmatch '/ignore:4099') { $env:LINK = "$env:LINK /ignore:4099".Trim() }
    }
    if ($here.rust.from) { & $first "$($here.rust.at)\bin" }
    if ($here.rust.from -eq 'own') {
        $env:CARGO_HOME = Join-Path $toolsHome 'cargo'
        $env:CARGO_HTTP_CHECK_REVOKE = 'false'
    }
}

# Takes the pieces of other versions out of target\tools (after an update that brought new ones), and what is
# left of a download that did not get to the end. (A version that brings another Git leaves the folder of the one
# before it: whoever goes back needs it to look for new versions.)
function Clear-OldTools {
    $down = Join-Path $toolsHome 'downloads'
    if (Test-Path -LiteralPath $down) { Remove-Item -LiteralPath $down -Recurse -Force -ErrorAction SilentlyContinue }
    foreach ($k in $toolsPieces.Keys) {
        if (-not (Test-ToolsPiece $k)) { continue }
        foreach ($d in @(Get-ChildItem -LiteralPath $toolsHome -Directory -Force | Where-Object { $_.Name -like "$k-*" -and $_.Name -ne $toolsPieces[$k].Folder })) {
            Remove-Item -LiteralPath $d.FullName -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

# WebView2, which shows the launcher's page: Windows 11 has it, some Windows 10 do not.
function Test-WebView2 {
    $id = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    foreach ($key in @("HKLM:\SOFTWARE\WOW6432Node\$id", "HKCU:\Software\$id")) {
        $v = (Get-ItemProperty -LiteralPath $key -Name pv -ErrorAction SilentlyContinue).pv
        if ($v -and $v -ne '0.0.0.0') { return $true }
    }
    $false
}

# Gets it with Microsoft's own installer (2 MB, it downloads the rest itself), run only when its signature is
# valid and Microsoft's; it installs for this user, without administrator rights.
function Get-WebView2 {
    $ErrorActionPreference = 'Stop'
    $exe = Join-Path $toolsHome 'downloads\MicrosoftEdgeWebview2Setup.exe'
    try {
        [IO.Directory]::CreateDirectory((Split-Path $exe -Parent)) | Out-Null
        $p = Start-ToolsProgram 'curl.exe' "-fsSL --proto =https --ssl-no-revoke --connect-timeout 30 --speed-limit 1000 --speed-time 60 -A Citrone -o $(Split-Path $exe -Leaf) https://go.microsoft.com/fwlink/p/?LinkId=2124703" (Split-Path $exe -Parent)
        $p.run.WaitForExit()
        if ($p.run.ExitCode) { throw "not downloaded ($("$($p.said.Result)".Trim()))" }
        $sig = Get-AuthenticodeSignature -LiteralPath $exe
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation(,|$)') { throw "its installer does not carry Microsoft's signature (Windows says $($sig.Status))" }
        $i = New-Object Diagnostics.ProcessStartInfo $exe, '/silent /install'
        $i.UseShellExecute = $false
        $run = [Diagnostics.Process]::Start($i)
        $run.WaitForExit()
        if (-not (Test-WebView2)) { throw "its installer ended with code $($run.ExitCode)" }
        ''
    } catch { $_.Exception.Message -replace '\s+$', '' }
    finally { Remove-Item -LiteralPath $exe -Force -ErrorAction SilentlyContinue }
}

# Read by launcher.ps1: only the functions.
if ($MyInvocation.InvocationName -eq '.') { return }

if ($Fetch) {
    $lacking = @(Get-ToolsLacking)
    if ($lacking.Count) {
        foreach ($x in $lacking) { Write-Host ('  {0,-28} {1,4} MB   from {2}' -f $x.name, $x.mb, $x.whose) }
        if (@($lacking | Where-Object { $_.piece -eq 'cpp' }).Count) { Write-Host "  Microsoft's terms: $($toolsTerms -join ' and ')" }
        $shown = @{ mb = -1 }
        $step = {
            param([int]$Done, [int]$All)
            if ($Done -eq $shown.mb) { return }
            $shown.mb = $Done
            Write-Host -NoNewline ("`r  " + $(if ($Done -lt $All) { "$Done of $All MB" } else { "$All of $All MB, unpacking" }).PadRight(40))
        }
        $end = Get-BuildTools @($lacking | ForEach-Object { $_.piece }) { param($Text) Write-Host ("`r  $Text".PadRight(44)) } $step
        Write-Host ''
        if ($end.why) { Write-Host "  Not all here: $($end.why)" -ForegroundColor Yellow; exit 1 }
    }
    if (-not (Test-WebView2)) {
        Write-Host "  Microsoft's WebView2, with its own installer"
        $why = Get-WebView2
        if ($why) { Write-Host "  WebView2 is not there yet: $why. The launcher needs it: https://developer.microsoft.com/microsoft-edge/webview2/" -ForegroundColor Yellow }
    }
}
if ($Make) {
    $lacking = @(Get-ToolsLacking)
    if ($lacking.Count) { Write-Host "  Not here: $(@($lacking | ForEach-Object { $_.name }) -join ', '). scripts\tools.ps1 -Fetch gets it." -ForegroundColor Yellow; exit 1 }
    Use-BuildTools
    foreach ($dir in @($toolsRepo, (Join-Path $toolsRepo 'launcher'))) {
        Push-Location -LiteralPath $dir
        try {
            & cargo build --locked --release
            if ($LASTEXITCODE) { exit 1 }
        } finally { Pop-Location }
    }
}
if (-not $Fetch -and -not $Make) {
    foreach ($x in (Get-ToolsHere).Values) {
        Write-Host ('  {0,-28} {1}' -f $x.name, $(if ($x.from) { $x.at } else { "not here: -Fetch gets it ($($x.mb) MB, from $($x.whose))" }))
    }
}
exit 0
