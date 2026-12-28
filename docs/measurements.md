# Measurements

The latency numbers of osu!lazer behind these pages, with how they were measured.
To decide what to use, [start here](tearing.md).

[Back to osu-perf-tools](../README.md)

- **"Time until visible"** starts when something happens in the game, and ends when the display draws that spot of the screen, on average in the middle.
- **"Age of a frame"** starts at the game update, and ends when the display starts to show the frame.
  It leaves out the wait for the next refresh and the way down the screen, which add about 16 ms at 60 Hz, and 5 to 6 ms at 180 Hz (calculated).
- **"JIT VSync"** is [just-in-time VSync](low-frame-rate.md).
- **"Late" and "early"** say if the compositor draws just before a refresh, or right after one.

## Tested hardware

| | Laptop | Desktop PC |
|---|---|---|
| Model | HP 15s-eq1xxx, from 2021 | custom built |
| CPU | AMD Ryzen 5 4500U (6 cores) | AMD Ryzen 9 9950X |
| GPU | AMD Radeon Vega, integrated | AMD Radeon, integrated (all numbers, unless they name the other one), and NVIDIA RTX 5050 |
| Display | internal, 1080p at 45 Hz (a custom mode) | HDMI, 1080p at 180 Hz and 60 Hz |

Both run NixOS with its stock Linux 7.3 kernel, the [patched niri](patched-niri.md) and the [patched lazer](patches.md).
On the RTX 5050 (driver 620.85.02), JIT VSync and tearing both ran at 180 Hz with direct scanout (the display reads the frames of lazer directly). <!-- 2026-12-28, desktop niri of the PC, niri 075e77b8. The latency numbers of NVIDIA are not settled: "shown" can be too early there. -->
Its latency is not on this page yet, as the driver may report frames as shown too early.
Low refresh rates are not tested on NVIDIA, and Intel GPUs not at all.
Results from other hardware are welcome.

## Tearing and VSync at 180 Hz

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/ways-at-180hz-dark.svg">
  <img src="../images/ways-at-180hz-light.svg" alt="Average time until visible at 180 Hz: VSync of lazer 11 to 17 ms (estimate), unlimited fps in the normal niri about 15 ms, in the patched niri about 11 ms, JIT VSync 8.3 ms, tearing 7.0 ms">
</picture>

| | Time until visible |
|---|---|
| Tearing, about 700 fps | **7.0 ms** (partly calculated) |
| JIT VSync, late compositor | **8.3 ms** (partly calculated) |
| No VSync, about 700 fps, late compositor | **about 11 ms** (calculated) |
| No VSync, about 700 fps, early compositor | **about 15 ms** (calculated) |
| "VSync" of lazer | **11 to 17 ms** (estimate) |

The first two are from measured frames, see [below](#tearing-and-jit-vsync-at-180-hz). <!-- The others, 2026-12-28: way = 2.78 + 2.73 ms (half a refresh, and half of the way down the screen). Late: 3.4 + 1.65 (both measured at 60 or 180 Hz) + way = 10.6. Early: + about 4 ms, as niri starts 1.15 to 1.3 ms before the refresh and not right after the one before. VSync: one to two refreshes + way. -->
The others use the steps that were measured at 60 Hz.

### Where a frame waits

- **In the compositor,** the program that draws the desktop.
  By default, Hyprland, niri and Sway draw right after a refresh, so a finished frame waits too long for the screen.
  The [patched niri](patched-niri.md) draws just before the refresh, which saves about 4 ms at 180 Hz (calculated, [measured at 60 Hz](fixes.md#a-compositor-that-draws-late)).
  [GNOME](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/1762) and [KDE](https://zamundaaa.github.io/wayland/2024/06/25/fixing-kwin-perf-on-old-hardware.html) also draw late by themselves.
- **In the game.**
  With "VSync", lazer starts each frame about one refresh too early.
  JIT VSync in the patched lazer starts it just before the refresh.
- **For the refresh.**
  A display with VSync shows only one frame per refresh, and draws it from top to bottom.
  So the bottom edge comes nearly one refresh after the top edge.
  Only [tearing](tearing.md) or a faster monitor makes this shorter.

## Tearing and VSync at 60 Hz

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/ways-at-60hz-dark.svg">
  <img src="../images/ways-at-60hz-light.svg" alt="Average time until visible at 60 Hz: tearing 12.5 ms, JIT VSync 19.2 to 19.4 ms, no VSync 21 or 38 ms, VSync of lazer 33 to 49 ms (estimate)">
</picture>

| | Time until visible (calculated) | Age of the frame |
|---|---|---|
| Tearing, about 700 fps | **12.5 ms** | 3.5 ms (measured at 180 Hz) |
| JIT VSync, late compositor | **19.2 ms** | 2.8 ms (measured) |
| JIT VSync, early compositor | **19.4 ms** | 3.0 ms (measured) |
| No VSync, about 700 fps, late compositor | **about 21 ms** | about 5 ms (partly measured) |
| No VSync, about 700 fps, early compositor | **about 38 ms** | about 22 ms (partly measured) |
| "VSync" of lazer | **33 to 49 ms** | 17 to 33 ms (estimate) |

The sessions ran on the desktop PC on 2026-12-27 with VRR, in the same patched niri, with late drawing on and off. <!-- niri ec401b7d, osu-framework d69bce4a77, osu a7930c422a -->
"Partly measured": from the finished frame to the screen, it took 18.3 ms with early and 1.65 ms with late drawing.
The other 3.4 ms come from the session with tearing at about the same frame rate. <!-- 0.14 + 0.50 + 0.11 + 2.67 ms, 2026-12-28, 718 fps, 180 Hz -->
The estimate for "VSync" is from the source code of lazer, which starts each frame about one refresh too early.

## Tearing and JIT VSync at 180 Hz

| | | 180 Hz | 60 Hz | When it happens |
|---|---|---|---|---|
| **JIT VSync** | Min | 2.4 ms | 2.6 ms | just in time for the next game update, at the top of the screen |
| | Average | **8.3 ms** | **19.2 ms** | halfway between two updates, in the middle |
| | Max | 13.8 ms | 34.9 ms | just after an update, at the bottom |
| **Tearing** | Min | 2.7 ms | 2.8 ms | the display draws that spot just when the frame is ready |
| | Average | **7.0 ms** | **12.5 ms** | the display gets to that spot half a refresh later |
| | Max | 10.8 ms | 21.7 ms | the display has just drawn that spot, and has to come around again |

The average at 180 Hz is made of:

| | JIT VSync | Tearing |
|---|---|---|
| Wait for the next game update that is shown | 2.8 ms | 0.7 ms |
| Until the frame is sent to the display (measured) | 2.8 ms | 3.5 ms |
| Until the display draws that spot | 2.7 ms | 2.8 ms |
| **Together** | **8.3 ms** | **7.0 ms** |

The frames are measured, with JIT VSync at both refresh rates, and with tearing at 180 Hz. <!-- 2026-12-28, desktop PC, 180 Hz with VRR, pacing off, Unlimited, 170,577 torn frames in maps, niri 075e77b8 (branch tearing), osu-framework 3d37e86df6, osu a7930c422a. Pacing: the two sessions of 2026-12-27 above. -->
The rest is calculated for 300,000 random moments and spots on the screen.
The display takes 5.5 ms to draw a picture from top to bottom at 180 Hz, and 16.1 ms at 60 Hz. <!-- 1080 lines of 1100 at 407.08 MHz x 2056 (from the EDID), and of 1120 at 173 MHz x 2576 (CVT mode by niri) -->
The max leaves out the slowest 0.1 %.

With tearing, the GPU was always busy: it needs 1.4 ms for a frame, but each one waited for the one before it, and was done after 2.7 ms.

With VSync, the lowest fifth of the screen came 4.4 ms after the highest fifth at 180 Hz.
With tearing, there is no such difference. <!-- 2026-12-28, desktop PC, RTX 5050, 180 Hz, JIT VSync and tearing sessions, random moments. By fifth from the top, only the differences are settled: 0, 1.08, 2.18, 3.28, 4.38 ms with VSync, 0 with tearing. -->

## By the refresh rate

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/refresh-rate-dark.svg">
  <img src="../images/refresh-rate-light.svg" alt="From 60 to 500 Hz: tearing is 6.7 ms ahead at 60 Hz and 1.3 ms at 180 Hz, both are equal at about 360 Hz, and JIT VSync is 0.4 ms ahead at 500 Hz">
</picture>

This is for a PC that reaches 718 fps.
The points at 180 Hz, and JIT VSync at 60 Hz, come from measured frames, and the rest is calculated.

## By your fps

The average time until visible with JIT VSync / tearing, in ms:

| Your fps without a limit | 180 Hz | 240 Hz | 360 Hz |
|---|---|---|---|
| 300 | **10.4** / 11.8 | **9.0** / 11.1 | too slow / 10.4 |
| 400 | **9.5** / 9.7 | **8.1** / 9.0 | too slow / 8.3 |
| 500 | 9.0 / **8.5** | **7.6** / 7.8 | **6.2** / 7.1 |
| 718 (measured at 180 Hz) | 8.3 / **7.0** | 6.9 / **6.3** | 5.6 / 5.6 |
| 1000 | 7.9 / **6.0** | 6.5 / **5.3** | 5.1 / **4.6** |

All of this is calculated from the integrated GPU of the desktop PC.
Lazer stops at 1000 fps, so on a much faster GPU, no frame waits for another, and tearing is faster than in the table.

## Each step of a frame with JIT VSync

This part leaves out the wait for the refresh and the way down the screen.
On the desktop PC, it is the same at 180 Hz and at 60 Hz:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/steps-of-a-frame-dark.svg">
  <img src="../images/steps-of-a-frame-light.svg" alt="From the game update to the screen: 2.8 ms on the desktop PC at 180 and 60 Hz, more than half of it the GPU, and 5.2 ms on the laptop at 45 Hz">
</picture>

Averages, with the slowest 1 % in brackets:

| Step | Desktop PC, 180 Hz with VRR | Desktop PC, 60 Hz with VRR | Laptop, 45 Hz |
|---|---|---|---|
| **Age of the frame** | **2.81 ms** (3.61) | **2.83 ms** (3.65) | **5.21 ms** (6.19) |
| Min and max | 2.2 and 5.5 ms | 2.2 and 4.0 ms | 4.0 and 6.8 ms |
| the game updates | 0.13 ms (0.24) | 0.13 ms (0.24) | 0.47 ms (0.81) |
| the update waits to be drawn | 0.09 ms (0.57) | 0.12 ms (0.73) | 0.28 ms (0.94) |
| the CPU prepares the frame | 0.14 ms (0.29) | 0.17 ms (0.39) | 0.88 ms (1.39) |
| the GPU draws it | 1.50 ms (1.79) | 1.46 ms (1.81) | 0.90 ms (1.12) |
| the frame waits for the compositor | 0.13 ms (0.70) | 0.11 ms (0.46) | 0.65 ms (1.51) |
| the compositor draws the desktop | 0.03 ms (0.06) | 0.05 ms (0.09) | 0.29 ms (0.53) |
| the picture waits for the refresh | 0.80 ms (1.09) | 0.80 ms (0.93) | 1.74 ms (2.02) |
| Late frames | 2 of 135,689 | 1 of 44,071 | 9 of 20,630 |

Desktop PC: 2026-12-27, about 12 minutes of maps in each session.
Laptop: 2026-12-26, 8 minutes, plugged in, without VRR, with the GPU [kept awake](fixes.md#keep-the-gpu-awake).
An earlier session on the laptop, 12 minutes long, had 5.0 ms and 39 late frames of 33,102.
The slowest 1 % are counted for each step alone, and the max leaves out the slowest 0.1 %.
The first 2 seconds of a map do not count.

## More fps in an early or late compositor

The age of a frame at 60 Hz, calculated except for the last row:

| Lazer | Late compositor | Early compositor |
|---|---|---|
| 60 fps | 11 ms | 11 or 27 ms |
| 120 fps | 7 ms | 23 ms |
| 240 fps | 5 ms | 21 ms |
| 500 fps | 3.8 ms | 20 ms |
| 1000 fps | 3.3 ms | 19 ms |
| **60 fps with JIT VSync** | **2.8 ms** | **3.0 ms** |

This assumes a GPU that is not at its limit. <!-- Calculated 2026-12-27 for niri without VRR: 1.83 ms to draw, the late compositor starts 0.93 ms before the refresh. The last row is measured with VRR in the patched niri, with late drawing on and off. -->

## From the key press to the sound

A hit sound does not wait for a picture, only for the buffer, which is 20 ms by default.
Medians with [exclusive ALSA](audio-latency.md), with the slowest 1 % in brackets:

| Step | Desktop PC, buffer of 0.4 ms | Laptop, buffer of 2.2 ms |
|---|---|---|
| **From the key press to the sound card** | **0.47 ms** (about 0.9) | **2.71 ms** (about 3.7) |
| Linux and the compositor pass the key press to lazer | 0.03 ms (0.47) | 0.32 ms (0.73) |
| it waits for the next game update | under 0.05 ms (0.17) | 0.12 ms (0.82) |
| lazer judges the hit | 0.12 ms (0.28) | 0.38 ms (0.88) |
| the audio thread starts the sound | 0.03 ms (0.03) | 0.08 ms (0.17) |
| **the sound waits in the buffer** (calculated) | **0.27 ms** (0.36) | **1.81 ms** (2.18) |

3,148 key presses on the desktop PC at 180 Hz, and 2,088 on the laptop at 45 Hz.

## From the key press to the judgement

Lazer judges hits in its game updates, which run apart from the drawing, so a low frame rate does not make them less exact.
For comparison: with an unstable rate of 100, your own hits vary by 10 ms.

The patched lazer judges a key press with the song time of the update that handles it, so a press counts as late by this time:

| | Desktop PC | Laptop |
|---|---|---|
| Typical | 0.04 ms | 0.40 ms |
| Slowest 1 % | 0.48 ms | 1.28 ms |
| Worst | 0.84 ms | 35.8 ms (one press, for an unknown reason) |
| More than 1 ms | none | 4.6 % |

3,276 key presses on the desktop PC, and 2,178 on the laptop.

## Not measured

- The keyboard, the tablet or mouse, the display itself, and the headphones.
- Stable, and lazer on GNOME, KDE, Sway and Hyprland.
- JIT VSync against the "VSync (VRR low latency)" mode of lazer on a VRR display.
