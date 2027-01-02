# Settings

The ones that change how the game runs and looks. They are all in the launcher, and many are in the game too (**F10**):
nothing has to be typed. Every other setting, most of them for tests, is in
[environment-variables.md](environment-variables.md).

**Home** has four presets made for your PC: start from one of those, and change what follows only where you want
something else. A setting with its lock closed is never changed by a preset.

## Graphics

| Setting | A new install has | What it does |
|---|---|---|
| **Resolution** | 3840x2160 | The size of the picture. Lower gives more frames and a softer picture. 3440x1440 and 5120x1440 show more to the sides. |
| **HDR** | off | For an HDR screen, with HDR on in Windows. |
| **Max frame rate** | 30 fps, as on the console | The most frames the game makes. Raise it to what your PC can hold. |
| **Frame generation** | off | Adds frames between the game's own: smoother, with a little more delay. Best from 50 fps up. |
| **AMD Anti-Lag 2** | off | AMD cards: less delay between the controls and the screen. Not active while frame generation runs. |
| **Upscaling** | Performance (50 %), where AMD's files are in place | The game is drawn smaller and enlarged. **Native AA** draws every pixel: the sharpest, and the heaviest. |
| **NVIDIA DLSS** | on with an RTX card that has NVIDIA's file | Does the enlarging in place of AMD FSR. |
| **World detail** | High from 14 GB of graphics memory | How much of the world is drawn in full. |
| **Texture detail** | full | One or two levels lower, for a card whose memory fills up. |
| **Crowd**, **Traffic** | 100 % | People and vehicles are work for the processor: lower them when the city is slow. |
| **Detail distance** | 1, the game's own | How far objects and grass keep their detail. Above 1 costs frames, under 1 gains some. |

Some rows show only with **Show advanced**, and some only with the card they are for.

## Faster ways to try

Written here, and still off on a new install because they were measured on one PC only. They are in the
launcher's **Lab**: turn on **Testers' mode** in **Settings** to see it. Each says there what to look at, and takes one
click to turn off.

| In the Lab | For | What it gave | Turn on |
|---|---|---|---|
| **Light rays chosen by our own calculation** | the card | 0.72 to 0.04 ms, at the test bench | by itself |
| **Shorter shaders on AMD cards** | AMD cards | 1.4 to 1.9 ms less, at the test bench | by itself. Every shader is made again once: about 15 minutes with 24 threads and 32 GB of RAM, 40 or more with 16 GB |
| **Native shaders on AMD cards** | AMD cards | about a fifth less code for the card to load | with the one above, and with **Shorter sums in the shaders** and **Shorter shaders for the shadow maps**, all at the same time: the shaders are made again only once |
| **All the buffers in view kept by one hold**, **Less bookkeeping for every command list**, **The game's drawing orders written in memory just used**, **Read the game's tables without waiting** | the processor | 0.30 ms a frame less, 0.70 when driving | all four |
| **The game's tables written in memory just used**, **What a drawing uses, taken straight from the game's table** | a processor with many threads | 0.18 ms a frame less, 0.32 when driving | both |
| **Texture uploads together with the game's own work** | the card | 0.38 ms a frame less on foot, nothing when driving | by itself |
| **No hitch when the game saves** | every PC | a save costs a frame about 2 ms, not 15 to 56 | by itself. If the game crashes in the very moment it saves, the save before is what is left |
| **Pad: read again when the game asks** | who plays with a pad | commands about 4 ms sooner | by itself |

Measured on one PC, a Radeon RX 7900 XTX with a Ryzen 9 5900X: on yours the numbers can be others. If something flickers,
goes missing or the game stops, turn off the last one you turned on, and see
[When something goes wrong](troubleshooting-and-crashes.md).
