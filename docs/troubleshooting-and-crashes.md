# When something goes wrong

Start here: most problems are one of the first seven. Names in **bold** are the launcher's own. The tabs **System** and
**Diagnostics** show with **Advanced** on, at the foot of the launcher's list; **Lab** shows with testers' mode on, in
**Settings**.

| What you see | Go to |
|---|---|
| `Install-Citrone.cmd` ends with **Not finished**, or an update fails | [The installation](#the-installation) |
| The launcher will not start the game, or Home shows a warning | [Before the start](#before-the-start) |
| Nothing answers at the first menu, or the picture is grey | [The first start](#the-first-start) |
| The game closes with "device removed" or `0x887A0005` / `0x887A0006` | [The graphics driver stopped the game](#the-graphics-driver-stopped-the-game) |
| The game closes with a large negative number | [Exit codes](#exit-codes) |
| `0x80000003` and an address | [Crash addresses](#crash-addresses) |
| It runs, but slowly or with hitches | [Slow or uneven](#slow-or-uneven) |
| A controller or a key does nothing | [Controllers, mouse and keyboard](#controllers-mouse-and-keyboard) |
| None of these | [Report a problem](#report-a-problem) |

## Where things are

| What | Where |
|---|---|
| Logs, one for each start (with **Log file** on, in **Diagnostics**) | `%LOCALAPPDATA%\hle\logs\run-<date>-<time>.log` |
| Settings of the title, and `crashes.log` | `%LOCALAPPDATA%\hle\data\7952987A\` |
| Shaders and pipelines already made | `%LOCALAPPDATA%\hle\cache\` |
| Citrone itself | `%LOCALAPPDATA%\Programs\Citrone\` |

An engine setting written here as `HLE_SOMETHING=1` goes in **Diagnostics**, **Extra settings**. Several are separated by
`;`. All of them: [environment-variables.md](environment-variables.md).

## The installation

The reason is in the lines above **Not finished**, or in the update's **Details**. Opening `Install-Citrone.cmd` again
goes on from where it stopped: what was downloaded is kept.

| What it says | What to do |
|---|---|
| `could not be downloaded` | The connection dropped, or something blocks it: a VPN, a proxy, a firewall. Try again later, or from another network. The addresses are in [tools.ps1](../scripts/tools.ps1) |
| `is not the file its maker published` | It came damaged twice, or something on the way changes it: try from another network |
| `was taken away as soon as it was written` | An antivirus removed one of the tools: its history says which one and why |
| `too little room` | The first installation takes about 3 GB, an update about 1 GB. Make some room, or press **F** in the installer and pick another drive |
| An error of `cargo`, `link` or `dxc` while it builds with your own Rust or Visual Studio | Let it use its own copies. In a PowerShell window in Citrone's folder: `powershell -ExecutionPolicy Bypass -File scripts\tools.ps1 -Fetch -Make -OwnOnly` (456 MB, Microsoft's part under [Microsoft's terms](../README.md#install)). Updates use them from then on |

## Before the start

- **Home says what is missing.** The gravest thing is open with its button, the others are one click away: the game's
  folder, AMD's FSR files, the Agility SDK, the Visual C++ runtime, the page file, and on an NVIDIA card the shader memory.
- **The game is not found, or it closes in the first second.** The folder must hold the title's program and all of its
  `.rpf` archives together, with their own names (`appdata0.rpf`, not `appdata0 (1).rpf`).
- **Page file.** The title reserves far more memory than the RAM. With 16 or 32 GB of RAM and a small page file it can
  close, or freeze for seconds. **System**, **Memory** proposes a size and sets it.
- **Two graphics cards** (laptops, and processors with their own graphics). The launcher's **System** page gives the game the
  fast one with **Fix**. By hand, in Windows: Settings, System, Display, Graphics, add `%LOCALAPPDATA%\Programs\Citrone\target\release\hle.exe` and choose **High performance**.
- **The card.** It needs DirectX ray tracing, mesh shaders and shader model 6.6. Without ray tracing the engine stops with
  exit code 78; the launcher's **Card without ray tracing** tries anyway, and that is not tested in play.

## The first start

- **Wait for the panel at the top.** Every shader and pipeline is made while the title waits at its menu, and the pad and
  the keys are held until it ends. About 24 minutes on an RX 7900 XTX with a Ryzen 9 5900X, longer with fewer cores.
  Later starts load them from the disk.
- **Closing early loses nothing.** The game says "Saving before closing" and ends by itself when what was made is on the
  disk.
- **A plain grey picture after the panel** is the title's idle screen. Press **Enter**, or **Start** on the pad.
- **It makes everything again.** That is expected after a new graphics driver, and after some updates (the changelog says
  which). If it happens at every start, something is deleting `%LOCALAPPDATA%\hle\cache`: a clean-up program, or a
  drive with no room left.

## The graphics driver stopped the game

`0x887A0005` (`-2005270523`) and `0x887A0006` (`-2005270522`) mean that Windows reset the graphics card. In this order:

1. **NVIDIA cards: the shader memory.** The driver keeps 512 MB for a program's compiled shaders and this title needs
   more. The **NVIDIA shader memory** row on Home or in **System** sets it with one click; Windows asks for an administrator.
2. **Update the graphics driver**, then start once and let the panel at the top finish.
3. **Put the Lab back to its defaults** (**Lab**, **Back to the defaults**), if you changed something there.
4. **Ask less of the card.** **Graphics**, **World detail** on the lower step, and **Texture detail** one step down. On
   cards with 8 to 12 GB this is the first thing to try.
5. **Empty the caches** (**System**, **Shaders and caches**). The next start makes everything again.
6. **Say what the driver was doing.** Put `HLE_D3D12_DRED=1` in **Extra settings**, start again, and send the log.

## Exit codes

| Code | Hex | Meaning | What to do |
|---|---|---|---|
| `-2005270523` | `0x887A0005` | the graphics card was reset (device removed) | [above](#the-graphics-driver-stopped-the-game) |
| `-2005270522` | `0x887A0006` | the graphics card stopped answering (device hung) | [above](#the-graphics-driver-stopped-the-game) |
| `-1073741819` | `0xC0000005` | a program read memory it may not | the last lines of `crashes.log` name the module. If it is the graphics driver's, update the driver and empty the caches |
| `-1073740791` | `0xC0000409` | the engine stopped by itself. With "no host copy of the texture" in the log, memory ran out | the page file, then the right graphics card, then a lower **World detail** |
| `78` | `0x4E` | the card has no DirectX ray tracing | [Before the start](#before-the-start) |
| `-2147483645` | `0x80000003` | the title stopped itself at one of its own checks | [Crash addresses](#crash-addresses) |

## Crash addresses

When the code is `0x80000003`, open `%LOCALAPPDATA%\hle\data\7952987A\crashes.log`. Its last lines name an address:

```text
hle: unhandled exception 0x80000003 at hle-image-b99f876b74d4a77f.dll+0x3e42541
```

| Address after `+` | When | Why, and what to do |
|---|---|---|
| `0x3e42541` | a few seconds after the title screen | `data\ttdb\graphics\ttdb_graphics.ttpf` (34,411,776 bytes) is missing from the game's folder. Put it back from a complete copy |
| `0x2237178`, `0x2237320` | in the first second | `appdata0.rpf` is missing, damaged or renamed, or the program is not in the same folder |
| `0x1ce6e13`, `0x29defb1` | in the first minutes | an `.rpf` archive is cut short or full of zeros, though its size looks right. Copy it again |
| `0x247af2d` | at the start, after a change of resolution | a size the title cannot take. In **Graphics**, **Resolution** choose one of the list |
| `0x2219650` | at the start, on the lower **World detail** | native upscaling at 1920x1080 is not possible there. Choose another step in **Upscaling** |
| `0x2473e88` | seconds after the first picture, at a very large render size | the picture asks for more than the title has room for. Choose a lower step in **Upscaling**, or put the **Lab** back to its defaults |
| `0x4dcbc9d` | about 15 seconds after the start | the title found no device to play its sound on. In Windows' sound settings, set **Spatial sound** once on the device you listen with, then start again |
| `0x2279daa` | after minutes of play, on cards with 6 or 8 GB | the memory for streamed textures is too small. **System**, **Performance**, **Streaming memory** back to automatic, and **Texture detail** lower |
| `0x2215c35`, `0x23cf683` | after a freeze of 30 seconds | the title's own watchdog. Start again: what was already made is kept |

## Slow or uneven

- **Look at F9 first.** Press it until the full panel is there: it says what limits the frame rate, how busy the card is and
  where its memory goes. With
  the card at 95 % or more, lower the picture (**Upscaling**, **World detail**). Well under that, the processor is the
  limit: lower **Crowd** and **Traffic**.
- **Let the launcher propose.** After a game of two minutes or more, Home says what it would change for this PC. Undo puts
  it back.
- **Hitches in the first minutes of a new area** are pipelines made for the first time. They do not come back.
- **Shadows with stepped edges indoors.** Keep **Ray-traced local shadows** on low.
- **Other programs count.** Screen sharing, video in a browser and overlays cost several milliseconds a frame.

## Controllers, mouse and keyboard

- **Close Steam and DS4Windows.** Both take the controller for themselves, and no pad needs them here.
- **Input starts when the panel at the top is done.**
- **Mouse and keyboard.** Click inside the picture once. **F10** lets the pointer go.
- **The camera is stuck in first person.** Press **F7**.

More, with the full list of keys: [controls-and-input.md](controls-and-input.md).

## Report a problem

1. In the launcher: **Problem**, at the foot of the side bar, then **Make the log pack**. It takes the last start's log, its frame times and its report,
   takes the names of your folders out, and makes one file. Look inside before you send it.
2. Open an [issue](https://github.com/citrone-mqg/citrone/issues), attach that file, and say what you were doing, whether
   it happens every time, and what you changed in the **Lab**.

The log's first lines say the version, Windows, the processor, the memory and the card, so you do not have to write them.

A line with "29 of the title's 29 compute programs without a DXIL part did not translate" is normal and harmless. Another
`does not translate` line with a `hash=` is worth reporting.
