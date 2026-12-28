# Where the latency comes from

Most of the latency in osu!lazer is waiting:

- **To the screen, for the compositor,** the program that draws the desktop.
  By default, Hyprland, niri and Sway draw right after a refresh, so a finished frame waits about 18 ms at 60 Hz (measured in niri).
  Sway can draw later with its setting `max_render_time`.
  [GNOME](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/1762) and [KDE](https://zamundaaa.github.io/wayland/2024/06/25/fixing-kwin-perf-on-old-hardware.html) are faster by themselves.
  **Recommended: the [patched niri](patched-niri.md),** with only 1.65 ms and a clean picture.
- **To the ears, for the sound buffer.**
  The default of lazer is 20 ms, and [0.4 to 4 ms is possible](audio-latency.md), depending on the sound card.

If you only want less of it, see the [fixes with a measured gain](fixes.md).

[Back to the wiki](../README.md)

## From your input to the screen

The cursor and the key presses take the same way, because lazer draws both into the same frame.
This is at 60 Hz, on average:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/ways-at-60hz-dark.svg">
  <img src="../images/ways-at-60hz-light.svg" alt="Average time until visible at 60 Hz: tearing 12.5 ms, JIT VSync 19.2 to 19.4 ms, no VSync 21 or 38 ms, VSync of lazer 33 to 49 ms (estimate)">
</picture>

<details>
<summary>The numbers as a table, with the age of each frame</summary>

| | Time until visible (calculated) | Age of the frame when the display starts to show it |
|---|---|---|
| [Tearing](#tearing-vsync-off), about 700 fps | **12.5 ms** | 3.5 ms (measured at 180 Hz) |
| [Just-in-time VSync](low-frame-rate.md), the compositor draws late | **19.2 ms** | 2.8 ms (measured) |
| Just-in-time VSync, the compositor draws early | **19.4 ms** | 3.0 ms (measured) |
| No VSync, about 700 fps, the compositor draws late | **about 21 ms** | about 5 ms (partly measured) |
| No VSync, about 700 fps, the compositor draws early | **about 38 ms** | about 22 ms (partly measured) |
| "VSync" of lazer | **33 to 49 ms** | 17 to 33 ms ([estimate](low-frame-rate.md#the-vsync-modes-of-lazer), not measured) |

The sessions at 60 Hz ran on the desktop PC on 2026-12-27 with VRR, in the same patched niri, with late drawing on and off. <!-- niri ec401b7d, osu-framework d69bce4a77, osu a7930c422a -->
"Partly measured": from the finished frame to the screen, it took 18.3 ms with early and 1.65 ms with late drawing.
The other 3.4 ms, from the game update to the finished frame, come from [a session with tearing](#tearing-vsync-off) at about the same frame rate. <!-- 0.14 + 0.50 + 0.11 + 2.67 ms, 2026-12-28, 718 fps, 180 Hz -->

</details>

- **"Time until visible"** starts when something happens in the game, and ends when the display draws that spot of the screen, on average in the middle.
- **"Early"** means that the compositor draws right after a refresh, and "late" just before the next one.
- **Just-in-time VSync (JIT VSync)** finishes its only frame just before the refresh, so [an early compositor hardly matters](low-frame-rate.md#how-it-works).

<a id="measured-525-ms-at-45-hz"></a>
### Measured: 2.8 ms at 180 Hz and 60 Hz, 5.2 ms at 45 Hz

This is the age of a frame when the display starts to show it, with the patched lazer in the patched niri, on the [desktop PC and the laptop](low-frame-rate.md#tested-hardware):

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/steps-of-a-frame-dark.svg">
  <img src="../images/steps-of-a-frame-light.svg" alt="From the game update to the screen: 2.8 ms on the desktop PC at 180 and 60 Hz, more than half of it the GPU, and 5.2 ms on the laptop at 45 Hz">
</picture>

<details>
<summary>All steps as a table, with the slowest 1 % and the late frames</summary>

| Step | Desktop PC, 180 Hz with VRR | Desktop PC, 60 Hz with VRR | Laptop, 45 Hz |
|---|---|---|---|
| **From the game update to the screen** | **2.81 ms** (3.61) | **2.83 ms** (3.65) | **5.21 ms** (6.19) |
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
Laptop: 2026-12-26, plugged in, without VRR.
The slowest 1 % are counted for each step alone, and the max leaves out the slowest 0.1 %.
The first 2 seconds of a map do not count, also not for the late frames.

</details>

The refresh rate makes no difference to how old a frame is, but [a faster display shows a new one more often](#what-these-numbers-leave-out).

## Tearing (VSync off)

With tearing, a new frame replaces the old one while the display is still drawing it.
It does not wait for the refresh, but you can see a line where the two frames meet.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/min-average-max-dark.svg">
  <img src="../images/min-average-max-light.svg" alt="Min, average and max time until visible. 180 Hz: JIT VSync 2.4, 8.3, 13.8 ms, tearing 2.7, 7.0, 10.8 ms. 60 Hz: JIT VSync 2.6, 19.2, 34.9 ms, tearing 2.8, 12.5, 21.7 ms">
</picture>

<details>
<summary>The numbers as a table, and when each of them happens</summary>

| | | 180 Hz | 60 Hz | When it happens |
|---|---|---|---|---|
| **JIT VSync** | Min | 2.4 ms | 2.6 ms | just in time for the next game update, at the top of the screen |
| | Average | **8.3 ms** | **19.2 ms** | halfway between two updates, in the middle |
| | Max | 13.8 ms | 34.9 ms | just after an update, at the bottom |
| **Tearing** | Min | 2.7 ms | 2.8 ms | the display draws that spot just when the frame is ready |
| | Average | **7.0 ms** | **12.5 ms** | the display gets to that spot half a refresh later |
| | Max | 10.8 ms | 21.7 ms | the display has just drawn that spot, and has to come around again |

This is what the average is made of at 180 Hz:

| | JIT VSync | Tearing |
|---|---|---|
| Wait for the next game update that is shown | 2.8 ms | 0.7 ms |
| Until the frame is sent to the display (measured) | 2.8 ms | 3.5 ms |
| Until the display draws that spot | 2.7 ms | 2.8 ms |
| **Together** | **8.3 ms** | **7.0 ms** |

The frames are measured, with JIT VSync at both refresh rates, and with tearing at 180 Hz. <!-- 2026-12-28, desktop PC, 180 Hz with VRR, pacing off, Unlimited, 170,577 torn frames in maps, niri 075e77b8 (branch tearing), osu-framework 3d37e86df6, osu a7930c422a. Pacing: the two sessions of 2026-12-27 above. -->
From them, the rest is calculated for 300,000 random moments and spots on the screen.
The display takes 5.5 ms to draw a picture from top to bottom at 180 Hz, and 16.1 ms at 60 Hz. <!-- 1080 lines of 1100 at 407.08 MHz x 2056 (from the EDID), and of 1120 at 173 MHz x 2576 (CVT mode by niri) -->
The max leaves out the slowest 0.1 %, which are single stutters.

</details>

Tearing mostly saves the wait for the next game update, because lazer makes 718 frames per second and not 180.
But then the GPU is always busy, and each frame waits for the one before it: it needs 1.4 ms to draw one, and the frame is done only after 2.7 ms.
With JIT VSync, no frame waits like that.

**With VSync, the top of the screen is faster than the bottom.**
The display draws each frame from top to bottom, so at 180 Hz, the lowest fifth of the screen comes 4.4 ms after the highest fifth, and at any refresh rate, the bottom edge comes nearly one refresh after the top edge.
With tearing, the average is the same everywhere, because a new frame can start at any height.
So tearing gains the least at the top, and the most at the bottom (calculated from recorded frame times). <!-- 2026-12-28, desktop PC, RTX 5050, 180 Hz, JIT VSync and tearing sessions, random moments. By fifth from the top, only the differences are settled: 0, 1.08, 2.18, 3.28, 4.38 ms with VSync, 0 with tearing. -->

### On faster monitors

The faster the monitor, the less tearing brings:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/refresh-rate-dark.svg">
  <img src="../images/refresh-rate-light.svg" alt="From 60 to 500 Hz: tearing is 6.7 ms ahead at 60 Hz and 1.3 ms at 180 Hz, both are equal at about 360 Hz, and JIT VSync is 0.4 ms ahead at 500 Hz">
</picture>

<details>
<summary>The numbers as a table</summary>

| | JIT VSync | Tearing at 718 fps |
|---|---|---|
| 180 Hz | 8.3 ms | **7.0 ms** |
| 240 Hz | 6.9 ms | **6.3 ms** |
| 360 Hz | 5.6 ms | 5.6 ms |
| 500 Hz | **4.8 ms** | 5.2 ms |

</details>

It also depends on your GPU.
Set the frame limiter of lazer to "Unlimited", and look at the fps in a map:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/your-fps-dark.svg">
  <img src="../images/your-fps-light.svg" alt="By the fps without a limit: tearing is ahead from about 425 fps at 180 Hz, 535 fps at 240 Hz and 720 fps at 360 Hz, and JIT VSync below that">
</picture>

<details>
<summary>The numbers as a table</summary>

JIT VSync / tearing, in ms:

| Your fps without a limit | 180 Hz | 240 Hz | 360 Hz |
|---|---|---|---|
| 300 | **10.4** / 11.8 | **9.0** / 11.1 | too slow / 10.4 |
| 400 | **9.5** / 9.7 | **8.1** / 9.0 | too slow / 8.3 |
| 500 | 9.0 / **8.5** | **7.6** / 7.8 | **6.2** / 7.1 |
| 718 (measured at 180 Hz) | 8.3 / **7.0** | 6.9 / **6.3** | 5.6 / 5.6 |
| 1000 | 7.9 / **6.0** | 6.5 / **5.3** | 5.1 / **4.6** |

</details>

Lazer stops at 1000 fps, so with a much faster GPU, no frame waits for another, and tearing is even faster there.
All of this is calculated from one GPU, the integrated one of the desktop PC.
It is not checked against another GPU yet.

### Which one to use

**First try JIT VSync, and then [tearing](patched-niri.md#tearing):** it gets close to tearing at 180 Hz, with a clean picture and far fewer frames.
Tearing makes the most sense at a low refresh rate, if you can live with the lines.

## From the key press to the sound

A hit sound does not wait for a picture, only for the buffer.
These are medians with [exclusive ALSA](audio-latency.md), with the slowest 1 % in brackets:

| Step | Desktop PC, buffer of 0.4 ms | Laptop, buffer of 2.2 ms |
|---|---|---|
| **From the key press to the sound card** | **0.47 ms** (about 0.9) | **2.71 ms** (about 3.7) |
| Linux and the compositor pass the key press to lazer | 0.03 ms (0.47) | 0.32 ms (0.73) |
| it waits for the next game update | under 0.05 ms (0.17) | 0.12 ms (0.82) |
| lazer judges the hit | 0.12 ms (0.28) | 0.38 ms (0.88) |
| the audio thread starts the sound | 0.03 ms (0.03) | 0.08 ms (0.17) |
| **the sound waits in the buffer** (calculated) | **0.27 ms** (0.36) | **1.81 ms** (2.18) |

3,148 key presses on the desktop PC at 180 Hz, and 2,088 on the laptop at 45 Hz.

## How exactly a hit is judged

The patched lazer judges a key press with the song time of the update that handles it.
So a press counts as late by the time that it needs to get there:

| From the key press to that update | Desktop PC | Laptop |
|---|---|---|
| Typical | 0.04 ms | 0.40 ms |
| Slowest 1 % | 0.48 ms | 1.28 ms |
| Worst | 0.84 ms | 35.8 ms (one press, for an unknown reason) |
| More than 1 ms | none | 4.6 % |

This is from 3,276 key presses on the desktop PC, and 2,178 on the laptop.
For comparison: with an unstable rate of 100, your own hits vary by 10 ms.

## What these numbers leave out

- **The keyboard, the tablet or mouse, the display itself, and the headphones** are not measured.
  Some monitors store a slow picture before they show it, so 60 Hz can be slower there.
- **The age of a frame** leaves out the wait for the next refresh, and the way down the screen.
  To the middle of the screen, both together add about 16 ms at 60 Hz, and 5 to 6 ms at 180 Hz (calculated).
  The "time until visible" includes them.
- **Stable** is not measured yet.
