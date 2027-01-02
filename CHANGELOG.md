# Changelog

What is new, in broad lines, newest first. The launcher's Updates shows the versions here that the copy it
updates has not got yet. Each version is a `## ` line (date and name) with `- ` lines under it.

Citrone includes work from its open-source community. Many of the changes below, most of all before 1.0.0, are theirs in
whole or in part, and we claim no credit for them. What was written here is in the README, "What we built". Before 1.0.0 only what matters most is listed.

## 2027-01-01 1.0.6 Apex, steadier

- **Apex's frame generation makes 3x at most**, and 2x is the one to start with. Played by a tester on a GeForce RTX 3060, more than that left the game fewer frames of its own: about 22 of the game's own frames a second at 2x, 18 at 5x, 16 at 6x. With 4x picked, the launcher says it runs as 3x and offers to set it.
- **The launcher says when the Apex on your PC is not the version Citrone was checked with**, in Graphics and on Home, with a button that gets the right one. A newer version of theirs is offered only once we have looked through it and tried it. Nothing is downloaded by itself.
- In the Lab, off by default: **Frame generation: even steps between pictures**. With the card full, the added pictures could come out at uneven times. On a Radeon RX 7900 XTX, with a stand-in of the game and Apex at 2x, they went from 11 to 31 ms apart to 18 to 22. It has not been tried in play yet, nor on NVIDIA and Intel cards: tell us how it goes.
- Without Apex, nothing changes. Settings, saves, shaders and pipelines already made stay as they are.

## 2027-01-01 1.0.5 Apex frames

- **Apex frame generation, a choice of yours, off by default** (launcher, Graphics, Frame rate, with Advanced on). It makes the added frames in place of AMD FSR, for cards without a good generator of their own: GeForce GTX 16 and RTX, Radeon RX 5000 and newer, integrated ones included, Intel Arc and Core Ultra. On other cards the row says why not.
- It is a beta by Apex Compute and not part of Citrone: nothing of it is in this repository or in its releases. A button gets it from Apex's own page on GitHub (67 MB) after asking you, checks every file and Apex's signature, and takes it away again when you want. Apex has not published its licence yet.
- It has not been tried in play yet. Where Apex's library refuses a card, DLSS or FSR makes the frames. With the choice off, nothing changes.
- **The desktop icon follows an update.** Windows could go on showing the old one: the launcher now tells it, the first time it opens after an update.
- The installer says it when the folder you picked has a semicolon in its name and it cannot build there, and when the desktop shortcut could not be made. The compiler it downloads no longer fills the window with warnings.
- A choices file kept in Citrone's own folder follows when Settings moves the folder.
- In F10, the panel's colour once called graphite is called dark violet, as it is.
- Settings, saves, shaders and pipelines already made stay as they are.

## 2027-01-01 1.0.4 Blood orange

- **A new look**: deep violet, coral and warm yellow, and a new logo, a blood orange that drinks itself through a straw. It is on the launcher, the icons, the game's window, the F9 panel, the F10 menu and the wait for the shaders, all from one list of colours.
- The logo is no longer in the launcher's side bar: the pages have that room. It stays on Home.
- **A change of the guides alone is no longer offered as an update.** Before, a copy installed minutes earlier could ask to be updated for a corrected line in the README.
- Settings, saves, shaders and pipelines already made stay as they are.

## 2026-12-31 1.0.3 Nothing to install first

- **Neither Git nor Visual Studio is needed any more**, to install Citrone and to update it. The tools for building that a PC does not have are downloaded from their makers into Citrone's own folder: about 460 MB (530 on Windows 10), every file checked, nothing installed in Windows, no administrator rights, no restart. Before, the installer put Git, Rust and several GB of C++ tools in Windows. A PC that has them keeps using them.
- **An update downloads the tools it is missing by itself**: one taken off the PC no longer stops it. The Update page says which are there and which will be downloaded.
- Citrone can be built on a PC whose user has an accent in the name, and in a folder with square brackets in its name. Before, the build stopped. The desktop shortcut is made for every user's name, in any alphabet. An installation that stopped half-way, for this or for anything else, goes on from there when you open the new `Install-Citrone.cmd`.
- A launcher opened from a PowerShell 7 window can check what it downloads. Before, every such check failed there.
- The installer says so when Smart App Control is on, because Windows then stops any program that was just built; the launcher says it too, when an update is stopped by it.
- The launcher says how long the first preparation of the shaders really takes: about 24 minutes on a fast PC, not 14.
- Settings, saves, shaders and pipelines already made stay as they are.

## 2026-12-31 1.0.2 What you change in the game stays

- **F10 and the launcher agree.** What you change in the game is kept, and the launcher shows it when you come back, with a way back. Before, the launcher's own choice returned at the next start. What can change at once does; the few options that need a restart say so, and are kept too.
- **Frame rate.** A limit picked in the game works at once, however the game was started. Before, after a start with no limit it did nothing until the next one. The steps are 30, 60, 120, 144, 240 and no limit, the same in F10 and in the launcher. A saved 40 becomes 60.
- **The first preparation of the shaders.** On Automatic it uses more of the processor while there is free memory, up to 24 threads, and gives them back when memory runs short. Before, a PC with plenty of both could be held to a few.
- The counter chosen in F10 is the one of the next starts too; F9 changes it for the game in hand alone. A sharpness of your own, one that is not among the steps, comes back when you leave a picture style, in a later match too.
- **The launcher, checked from top to bottom**: more than eighty things put right. The main ones are the next ten.
- On a PC with a short page file, "Start anyway" starts the game. Before, the same question came back at every click, and Play never started it.
- The launcher remembers what you did in its pages after it is closed: the settings you locked, a suggestion you hid, the news already read. Before, it forgot them each time.
- Mouse sensitivity, inverted Y, the camera in a car and driving with the keyboard: what you choose in the launcher is what the game uses.
- A preset pressed before the first match is applied whole, Reset to defaults on Graphics resets every row, and a change made just before closing the window is no longer lost.
- Saves are never restored or copied while the game is open, a backup that was cut short is not offered as a good one, and the undo of a slot change goes away once you have played on.
- A move of Citrone or of its caches that is cut short, by a disk unplugged or the PC switched off, is put in order at a later opening, and no half copy stays behind.
- An update looks for room first, ends by itself when the download stands still, and leaves a launcher that opens if the PC is switched off half-way. Going back to the version before, and skipping one, are there in every installed copy.
- A match that ended badly while the launcher was closed is read and explained the next time it opens.
- Citrone works from a folder with square brackets in its name, and says so when the disk with your saves is not connected.
- Dialogs hold the keyboard and the pad, and one Escape closes one thing.
- **Italian**: every option, explanation, warning and message of the launcher, and the windows it opens.
- **Install-Citrone.cmd** leaves alone a folder with other things in it, looks for room before it starts, and gets the WebView2 runtime where Windows does not have it.
- Settings, saves, shaders and pipelines already made stay as they are.

## 2026-12-31 1.0.1 A face of its own

- A new look everywhere, one palette, graphite and citron, and a logo: a lemon that drinks itself through a red straw. It is on the launcher, the game's window, the F9 panel, the F10 menu and the panel that prepares the shaders.
- Launcher, Home: one large button that says what a click will do, and one slice of citrus that fills while the game is made ready. The first time, four steps lead you there. The gravest problem stays open with its button; the others are one click away.
- Launcher, search: `Ctrl + F` finds any setting by a part of its name, in every page, and a second list shows only what you changed. The explanation of the row you are on stands at the side, with its default and the name the engine uses.
- Launcher, settings: each row says what the engine really gets, and why when something holds it back (a missing file, another choice, Windows). A meter shows the most video memory the last match took, with one button that lowers one step of one row. Your presets have names, and can be exported and imported.
- Launcher, after a crash: the cause in plain words when it is known, and the repairs beside it: mods off, shader cache emptied, or the settings of the last match that went well. Changes have a history by day, with an undo.
- Launcher, updates: you can skip a version, and go back to the one before if it ran better. The saves are copied first.
- Launcher, this PC: what matters first, what each fix changes from and to, and a way back for each. The caches with the size of each part, emptied one at a time or moved to another disk.
- Launcher, library: names for the save backups, saves brought in from a zip, a switch for each mod, and the game's photos, saved to Pictures.
- **F9** goes through three sizes with one key: the frame rate alone, one line, the full panel, then off. The full panel says what limits the frame rate, draws the last minute's frames, and warns when the video memory is nearly full. Generated frames are never added to the frame rate: "shown" is beside it.
- **F10** opens at the left edge and leaves the game in view: hold a key to look at the picture without the panel. It works with the mouse, finds an option by name, says why a row cannot be used and which key puts it right, and shows how the frame rate changed after each choice. A risky choice goes back by itself if you do not keep it.
- F10 also compares the picture before and after your changes, has three picture styles, sets the speed, the curve and the dead zone of a pad's sticks, and searches by halves for the option that spoils something.
- The panel that prepares the shaders has three steps (shaders, pipelines, saving to disk), each with its count, and says so when it stands still. You choose how much it tells: "Loading details" in F10.
- Launcher, Settings, Folders: where the game and Citrone are, in one place. Use another copy of the game, search for it again, check its files; move Citrone to another disk, copied first and then opened from there.
- Launcher, uninstall: a Citrone installed with `Install-Citrone.cmd` can now be uninstalled, from Settings or from Windows' installed apps. Saves and settings stay, the game's files are never touched. It asks you to close the game first, and refuses while the game itself is inside its folder. The installer asks which folder to use: press **F**. (A 1.0.0 put in a folder of your choice is still removed by hand.)
- The averages after a match leave out menus and the map: they run at about twice the speed of the game and raised every average.
- Nothing is translated again: shaders and pipelines already made stay as they are. Settings and saves too.

## 2026-12-31 1.0.0 Citrone

- The project has a name: Citrone. The game's window, the launcher, the F10 menu, Task Manager and the programs' Properties say it. The files keep their names (`hle.exe`, `hle-launcher.exe`, the `HLE_` settings), so shader caches, graphics driver profiles, saves and settings stay as they are.
- Versions are 1.0.0, 1.0.1, 1.0.2 and so on, one number for the engine and the launcher (`VERSION`). The game's window shows it beside the frame rate.
- Install: `Install-Citrone.cmd`, a text file that builds Citrone on your PC from its source code, says what it is about to do and asks first. No program or zip is published.

## 2026-12-30 Far lights that stay on, a first start that keeps what it made, lighter drawing work to try in the Lab

- The lights of far buildings stay on at night. Some went on and off: a draw that takes its counts from memory could
  start before the program that writes them was through. It now waits for it.
- A first start closed early keeps the pipelines it made: the game says "Saving before closing" and ends by itself when
  they are on the disk, after two minutes at most.
- The object detail distance you choose is kept. The game used to put its own back.
- Lab, off, for the processor: four savings in how the drawing is prepared, 0.30 ms a frame less and 0.70 while driving;
  the game's tables kept in memory just used, 0.18 and 0.32; texture uploads sent with the game's own work, 0.38 on foot.
  Measured in play on a Ryzen 9 5900X with an RX 7900 XTX, on and off in turns of two seconds.
- Lab, off, AMD cards: shorter forms of the game's shaders, and the light probes' rays chosen by our own calculation.
  Tried on an RX 7900 XTX only.
- Lab, off: saves written beside the game, with no hitch; the pad read again when the game asks.

## 2026-12-21 The graphics card's loss at the first world load: the reads that caused it

- Thirteen of the ray-traced lighting's programs asked for the object a ray hit before testing that it had hit one. Over a
  set of objects still empty, as at the first world load, the card could be lost there. The test now comes first, and the
  picture is the same.
- No set of ray-traced objects is ever empty any more, so a program that does not test is safe too.

## 2026-12-21 The horizon no longer waves

- The game's heat haze is left out: it bent far trees, houses and the whole horizon. It is the game's own effect, not a
  defect, and the Lab has it back.

## 2026-12-17 Launcher: presets for this PC, a Settings tab, the game's save slots

- Four presets worked out from the PC's parts, each setting with a lock. After a game of two minutes or more the launcher
  proposes what to change; one click applies it, Undo puts it back.
- Saves as the game's Load menu has them: move, swap, load one from the history, undo. Every change backs up the whole
  folder first.

## 2026-12-17 NVIDIA DLSS in one click, model K on RTX 20/30, the game's own driver shader cache

- NVIDIA's DLSS in one click on RTX cards, from NVIDIA's own repository, with its size, SHA-256 and signature checked.
- NVIDIA cards: fixes for objects that turned black or gray or flashed, and for sunlit ground given shadow in squares.

## 2026-12-14 Less work for the processor: the card's memory, echoes

- AMD cards with resizable BAR: what the processor prepares for the card is written straight into the card's memory. On an
  RX 7900 XTX preparing those copies took about 5 ms of the threads' time a frame, now under 1; how much of it reaches
  the frame rate is not proven.
- The long end of echoes: the same sound with up to five times less work in our benchmark.

## 2026-12-14 Ray tracing and streaming: less work for the processor in the city

- The ray tracing of moving characters and objects is brought up to date with less work, on the one thread the rest of the
  frame waits for: triangles are decoded once and kept. The picture is the same; the gain in game was not measured.

## 2026-12-14 Crowd and traffic

- **Crowd** and **Traffic**, from 0% to 100% of the game's own number, in the F10 menu and in the launcher.

## 2026-12-13 Anti-Lag 2 that works, and a switch for the city frame rate

- AMD cards: Anti-Lag 2 now does its work. It was on in the driver, but the call that shortens the delay was never made.
- The long hitches (about a second) when many textures arrive at once in the city: up to a dozen threads made the same
  memory in the same moment and threw most of it away. Now one makes it, in smaller pieces and ahead of time.

## 2026-12-13 Shaders that wait less on the memory, on NVIDIA cards

- NVIDIA cards: most of a shader's numbers are read in one step instead of three. On other players' RTX 40 and 50 cards
  this took 0.7 to 1.7 ms off a frame; we have not measured it ourselves.

## 2026-12-12 The frame rate of the game itself

- The report after a game leaves out menus, map and loads. Before, they lifted the average: one of our runs said 70 fps
  for a game that ran at 33.

## 2026-12-12 Fewer first-time stutters, better shadows, shader fixes

- The sun's shadow pass is built again in a structured form: shadows look better.
- About ten correctness fixes in the shader translator, and the ray-traced skinning of people fixed on AMD cards.

## 2026-12-11 Less processor work while driving

- A buffer's copy on the card is cut from memory already held, instead of asked of Windows each time: about 0.03 ms instead
  of 1.4, one to three times a frame while driving through the city. The median frame time did not change.

## 2026-12-11 Streaming memory floor for small cards

- Cards under 10 GB: never less than 2048 MB for streamed textures, or three quarters of the card where that is less. With
  less, a 4 GB card stayed at the loading screen for good. It now loads there, but at 2 to 3 fps it is not playable.

## 2026-12-10 Afternoon, sky squares gone, geometry kept whole, ray tracing checks on

- The 8x8 squares in the sky and the fog while the camera turns are gone.
- Cards with 14 GB or more keep streamed geometry whole in their memory.

## 2026-12-10 Morning, GPU write retries, disk space for the DirectStorage cache, safer saves

- A save left cut short by a crash or a power loss no longer hides the last good one.

## 2026-12-09 Night, streaming aside, ray tracing kept whole

- An object that lost its ray-traced reflections or shadows gets them back at the next frame.

## 2026-12-09 Night, F10 shadows, clouds without squares

- Clouds and sky no longer show in squares: thick 3D textures are laid out as AMD's address library does.

## 2026-12-09 Evening, in game: clean foliage edges, audio, pad pointer

- Foliage against the sky no longer shows thin stepped outlines.

## 2026-12-09 In game: compact F10, live button icons, native ultrawide

- Native ultrawide, 3440x1440 and 5120x1440: more of the picture to the sides instead of black bars.
- Button icons follow what you used last, with each pad's own symbols.

## 2026-12-08 Launcher and updates

- The launcher: it finds the game by itself, says what every choice changes, and looks for updates, which it installs only
  after you confirm.
