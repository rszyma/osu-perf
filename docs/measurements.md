# Measurements

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| 🟡 depends on the [feature](latency.md#recommended-settings) | ✅ most numbers are from it |

The latency numbers of osu!lazer behind these pages, with how they were measured.
To decide what to use, start with the page about [latency](latency.md).

- **"Time until visible"** starts when something happens in the game, and ends when the display draws that spot of the screen, on average in the middle.
- **"Age of a frame"** starts at the game update, and ends when the display starts to show the frame.
  The wait for the compositor and for the refresh is in it.
  It leaves out the wait for the next frame, as your input comes at any time, and the way down the screen, which add about 16 ms at 60 Hz, and 5 to 6 ms at 180 Hz (calculated).
- **"JIT VSync"** is [just-in-time VSync](latency.md#jit-vsync).
- **"Late" and "early"** say if the compositor draws just before a refresh, or right after one.

**On this page**

- [Tested hardware](#tested-hardware)
- [Tearing and VSync at 180 Hz](#tearing-and-vsync-at-180-hz)
- [Tearing and VSync at 60 Hz](#tearing-and-vsync-at-60-hz)
- [Tearing and JIT VSync at 180 Hz](#tearing-and-jit-vsync-at-180-hz)
- [Late frames with Adaptive VSync](#late-frames-with-adaptive-vsync)
- [Tearing on a slow laptop](#tearing-on-a-slow-laptop)
- [By the refresh rate](#by-the-refresh-rate)
- [By your fps](#by-your-fps)
- [Each step of a frame with JIT VSync](#each-step-of-a-frame-with-jit-vsync)
- [How even the latency is with JIT VSync](#how-even-the-latency-is-with-jit-vsync)
- [More fps in an early or late compositor](#more-fps-in-an-early-or-late-compositor)
- [From the key press to the sound](#from-the-key-press-to-the-sound)
- [From the click to the hit sound, with a microphone](#from-the-click-to-the-hit-sound-with-a-microphone)
- [From the key press to the judgement](#from-the-key-press-to-the-judgement)
- [Not measured](#not-measured)

## Tested hardware

| | Laptop | Desktop PC |
|---|---|---|
| Model | HP 15s-eq1xxx, from 2021 | custom built |
| CPU | AMD Ryzen 5 4500U (6 cores) | AMD Ryzen 9 9950X |
| GPU | iGPU: AMD Radeon Vega | iGPU: AMD Radeon (all numbers, unless they name the other one), dGPU: NVIDIA RTX 5050 |
| Display | internal, 1080p at 45 Hz (a custom mode) and 60 Hz | HDMI, 1080p at 180 Hz and 60 Hz |

Both run NixOS with its stock Linux 7.3 kernel, the [patched niri](patched-niri.md) and the [patched lazer](patches.md#lazer).
On the RTX 5050 (driver 620.85.02), JIT VSync and tearing both ran at 180 Hz with direct scanout (the display reads the frames of lazer directly). <!-- 2026-12-28, desktop niri of the PC, niri 075e77b8 -->
Its times are from when the driver tells that a frame is shown.
With tearing, that is when the frame is sent.
With JIT VSync, it is not known if the driver tells it one refresh too early, so JIT VSync on this card is only calculated here. <!-- The driver says 6.6 and 6.7 ms until visible at 180 Hz (2026-12-28 14:08 and 13:07), the calculation 6.9. With the hidden refresh, it would be about 12. Open until a phone video. -->
Low refresh rates are not tested on NVIDIA, and Intel GPUs not at all.
Results from other hardware are welcome.

## Tearing and VSync at 180 Hz

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/ways-at-180hz-dark.svg">
  <img src="../images/ways-at-180hz-light.svg" alt="Average time until visible at 180 Hz. RTX 5050 at 1000 fps: tearing 3.8 ms, JIT VSync and no VSync about 7 ms, with an early compositor about 11 ms. iGPU: tearing 7.0 ms, JIT VSync 8.3 ms, no VSync about 11 or 15 ms. VSync of lazer 11 to 17 ms (estimate)">
</picture>

| Desktop PC | dGPU (RTX 5050), 1000 fps | iGPU, about 700 fps |
|---|---|---|
| Tearing | **3.8 ms** (partly calculated) | **7.0 ms** (partly calculated) |
| JIT VSync, late compositor | **about 7 ms** (calculated) | **8.3 ms** (partly calculated) |
| No VSync, late compositor | **about 7 ms** (calculated) | **about 11 ms** (calculated) |
| No VSync, early compositor | **about 11 ms** (calculated) | **about 15 ms** (calculated) |
| "VSync" of lazer | **11 to 17 ms** (estimate) | **11 to 17 ms** (estimate) |

"Partly calculated" is from measured frames, see below. <!-- The others, 2026-12-28: way = 2.78 + 2.73 ms (half a refresh, and half of the way down the screen). iGPU, late: 3.4 + 1.65 (both measured at 60 or 180 Hz) + way = 10.6. Early: + about 4 ms, as niri starts 1.15 to 1.3 ms before the refresh and not right after the one before. VSync: one to two refreshes + way. RTX 5050, 2026-12-30: 0.41 until the frame is ready (measured with tearing), then the same steps, with 0.2 less as the newest frame is newer at 1000 fps: 7.4 and 11.4. JIT VSync: 1.31 + 0.12 for the GPU + way = 6.9. -->
The others use the steps that were measured at 60 Hz.

The 8.3 ms of JIT VSync is with VRR. Without it, the [patched niri](patched-niri.md) draws a little earlier: about 9 ms (calculated).

JIT VSync draws 180 frames per second there, and not 1000.
So on a fast GPU, it brings no less latency than "Unlimited" in a compositor that draws late, but the same with far fewer frames.

### Where a frame waits

- **In the compositor,** the program that draws the desktop.
  By default, Hyprland, niri and Sway draw right after a refresh, so a finished frame waits too long for the screen.
  The [patched niri](patched-niri.md) draws just before the refresh, which saves about 4 ms at 180 Hz (calculated, measured at 60 Hz).
  [GNOME](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/1762) and [KDE](https://zamundaaa.github.io/wayland/2024/06/25/fixing-kwin-perf-on-old-hardware.html) also draw late by themselves.
- **In the game.**
  With "VSync", lazer starts each frame about one refresh too early.
  JIT VSync in the patched lazer starts it just before the refresh.
- **For the refresh.**
  A display with VSync shows only one frame per refresh, and draws it from top to bottom.
  So the bottom edge comes nearly one refresh after the top edge.
  Only [tearing](latency.md#tearing) or a faster monitor makes this shorter.

## Tearing and VSync at 60 Hz

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/ways-at-60hz-dark.svg">
  <img src="../images/ways-at-60hz-light.svg" alt="Average time until visible at 60 Hz. RTX 5050 at 1000 fps: tearing 9.4 ms, JIT VSync and no VSync about 18 ms, with an early compositor about 35 ms. iGPU: tearing 12.5 ms, JIT VSync 19.2 ms, no VSync about 21 or 38 ms. VSync of lazer 33 to 49 ms (estimate)">
</picture>

The RTX 5050 did not run at 60 Hz, so all its bars are calculated from its frames at 180 Hz.
These are the numbers of the iGPU:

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
| **Tearing, 1000 fps** | Min | 0.4 ms | 0.5 ms | the display draws that spot just when the frame is ready |
| | Average | **3.8 ms** | **9.4 ms** | the display gets to that spot half a refresh later |
| | Max | 7.3 ms | 18.1 ms | the display has just drawn that spot, and has to come around again |
| **Tearing, about 700 fps** | Min | 2.7 ms | 2.8 ms | |
| | Average | **7.0 ms** | **12.5 ms** | |
| | Max | 10.8 ms | 21.7 ms | |

Tearing at 1000 fps ran on the RTX 5050, and the others on the iGPU.

The average at 180 Hz is made of:

| | JIT VSync | Tearing, about 700 fps | Tearing, 1000 fps |
|---|---|---|---|
| Wait for the next game update that is shown | 2.8 ms | 0.7 ms | 0.5 ms |
| Until the frame is sent to the display (measured) | 2.8 ms | 3.5 ms | 0.5 ms |
| Until the display draws that spot | 2.7 ms | 2.8 ms | 2.8 ms |
| **Together** | **8.3 ms** | **7.0 ms** | **3.8 ms** |

The frames are measured, with JIT VSync at both refresh rates, and with tearing at 180 Hz. <!-- 1000 fps: 2026-12-28 15:15 to 15:32, RTX 5050, no VRR, 768,218 torn frames in maps, osu-framework 23a8ae91e0. Three other sessions of the same card have 3.79, 3.80 and 3.83 ms. About 700 fps: 2026-12-28, desktop PC, 180 Hz with VRR, pacing off, Unlimited, 170,577 torn frames in maps, niri 075e77b8 (branch tearing), osu-framework 3d37e86df6, osu a7930c422a. Pacing: the two sessions of 2026-12-27 above. -->
The rest is calculated for at least 100,000 random moments and spots on the screen.
The display takes 5.5 ms to draw a picture from top to bottom at 180 Hz, and 16.1 ms at 60 Hz. <!-- 1080 lines of 1100 at 407.08 MHz x 2056 (from the EDID), and of 1120 at 173 MHz x 2576 (CVT mode by niri) -->
The max leaves out the slowest 0.1 %.

On the iGPU, tearing kept the GPU always busy: it needs 1.4 ms for a frame, but each one waited for the one before it, and was done after 2.7 ms.
The RTX 5050 was done after 0.11 ms, as lazer stops at 1000 fps and no frame had to wait.

**Without the patches,** lazer was just as fast there: 3.8 ms at 1000 fps with tearing. <!-- 2026-12-29 19:14 to 19:19, RTX 5050, 180 Hz, "unofficial lazer [+log]": osu 2706035bd9, osu-framework 5b0dff5e2e, 177,342 torn frames in maps --> It ran the official code, with only the log added that measures the frames.

With VSync, the lowest fifth of the screen came 4.4 ms after the highest fifth at 180 Hz.
With tearing, there is no such difference. <!-- 2026-12-28, desktop PC, RTX 5050, 180 Hz, JIT VSync and tearing sessions, random moments. By fifth from the top, only the differences are settled: 0, 1.08, 2.18, 3.28, 4.38 ms with VSync, 0 with tearing. -->

## Late frames with Adaptive VSync

With JIT VSync, a frame that comes too late waits for the next refresh.
With [Adaptive VSync](latency.md#adaptive-vsync) in the patched niri, it tears instead:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/late-frame-dark.svg">
  <img src="../images/late-frame-light.svg" alt="How long after its refresh a late frame came: 22.2 ms without Adaptive VSync, and with it 0.0 ms typically and 5.1 ms at worst">
</picture>

| Laptop, JIT VSync, frames in maps | Without | With Adaptive VSync |
|---|---|---|
| Frames | 15,258 | 34,316 |
| Late frames that tore | none | 198, typically 0.0 ms after their refresh, at worst 5.1 ms |
| Late frames that waited for the next refresh | 10 (22.2 ms each) | 2 |

About 2,500 of the frames without Adaptive VSync are from a session at 360 fps without JIT VSync. <!-- 11:17: "primary" is null for all of its frames. The live view counts none of them as late. -->

At least 90 % of the late frames came right at the refresh, where you should not see a line. <!-- 2026-12-30, laptop. Without: 45 Hz, 09:36, 11:17 and 15:00. With: 45 Hz at 16:25 (55 tore) and 60 Hz at 17:21 (143 tore). From the times that niri tells. Not the same maps, and other versions of niri. In the session of 17:21, 10 frames shortly after a torn one started too early and were up to 20 ms old: fixed in osu-framework a93fc1a43. -->
The average time until visible stays the same.
These were not the same maps, and not the same refresh rates: without it all at 45 Hz, and with it 7,904 frames at 45 Hz and the others at 60 Hz.

## Tearing on a slow laptop

At 45 Hz, lazer with tearing reached 1000 fps on the laptop, and something in the game was visible after **14.2 ms** on average.
With JIT VSync at 45 fps, it was 27.0 ms. <!-- 2026-12-30, laptop, plugged in, 16:41 (tearing, first 80 s of the recording, 29,244 frames in maps) and 16:25 (JIT VSync with Adaptive VSync, 7,904 frames), scanout of 21.5 ms -->
After about 90 seconds, the CPU slowed down from about 3.1 to 0.8 GHz, and lazer fell to about 520 fps.
The whole session had 16.3 ms.

## By the refresh rate

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/refresh-rate-dark.svg">
  <img src="../images/refresh-rate-light.svg" alt="From 60 to 500 Hz. RTX 5050 at 1000 fps: tearing is always ahead, 8.4 ms at 60 Hz and 1.4 ms at 500 Hz. iGPU at 718 fps: tearing is 6.7 ms ahead at 60 Hz and 1.3 ms at 180 Hz, and both are equal at about 360 Hz">
</picture>

The dots come from measured frames, and the rest is calculated.

## By your fps

The average time until visible with JIT VSync / tearing, in ms:

| Your fps without a limit | 180 Hz | 240 Hz | 360 Hz |
|---|---|---|---|
| 300 | **10.4** / 11.8 | **9.0** / 11.1 | too slow / 10.4 |
| 400 | **9.5** / 9.7 | **8.1** / 9.0 | too slow / 8.3 |
| 500 | 9.0 / **8.5** | **7.6** / 7.8 | **6.2** / 7.1 |
| 718 (measured at 180 Hz) | 8.3 / **7.0** | 6.9 / **6.3** | 5.6 / 5.6 |
| 1000, just reached | 7.9 / **6.0** | 6.5 / **5.3** | 5.1 / **4.6** |
| 1000, with a fast GPU (tearing measured at 180 Hz) | 6.9 / **3.8** | 5.6 / **3.1** | 4.2 / **2.4** |

All rows but the last are calculated from the iGPU of the desktop PC, for a PC at its limit.
There, each frame waits for the one before it.
The laptop just reached 1000 fps, and fits: 3.1 ms from an input until the frame was sent to the display, and 3.2 ms calculated.
Lazer stops at 1000 fps, so on a faster GPU like the RTX 5050, no frame waits for another.

## Each step of a frame with JIT VSync

This part is only the age of a frame: it leaves out the wait for the next frame and the way down the screen.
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
Laptop: 2026-12-26, 8 minutes, plugged in, without VRR, with the GPU kept awake.
An earlier session on the laptop, 12 minutes long, had 5.0 ms and 39 late frames of 33,102.
At 60 Hz, the frames of the laptop were 4.6 ms old (slowest 1 %: 7.6), with newer patches and Adaptive VSync: 0.82 ms for the GPU, 3 late frames of 15,061, and 244 that tore instead. <!-- 2026-12-30 19:26, plugged in, no VRR, max-render-time "adaptive", niri ef3ce7c2, osu-framework 225e86b66. Four other sessions of that day at 60 Hz have 4.7 to 5.1 ms, and 0.86 to 0.90 ms for the GPU. -->
The slowest 1 % are counted for each step alone, and the max leaves out the slowest 0.1 %.
The first 2 seconds of a map do not count.

## How even the latency is with JIT VSync

JIT VSync starts each frame just early enough, and has to guess how long the frame will take.
Until 2027-01-01, each slow frame made the next ones start earlier for about a second, so the latency went up and down all the time.
Now only two slow frames in a row do that.

| Desktop PC, 180 Hz, in maps | Before | Now |
|---|---|---|
| Change of the latency within a second, typical | 0.31 to 0.36 ms | **0.13 ms** |
| From the game update to the screen, typical | 2.75 to 2.85 ms | 2.76 ms |
| Frames that came 0.1 to 5 ms late, per minute | 15 to 24 | 13 |

"Before" is from 5 maps, and "now" from another one, so the late frames also depend on the map. <!-- 2027-01-01, desktop PC, HDMI, VRR on, patched niri. Before: 10:14 recording, osu 76ce44a4ee, osu-framework 225e86b66. One play with a pause is left out for the late frames (358 per minute). Now: 219 s from 11:14, osu 1ff6983b0e, osu-framework 209340aaca, without the first 90 s, as other programs used the CPU then. The change is the range within a second of the time from the start of drawing to the screen, after a median of 9 frames. -->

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
| **From the key press to the sound card** | **0.84 ms** (about 1.3) | **2.71 ms** (about 3.7) |
| Linux and the compositor pass the key press to lazer | 0.03 ms (0.47) | 0.32 ms (0.73) |
| it waits for the next game update | under 0.05 ms (0.17) | 0.12 ms (0.82) |
| lazer judges the hit | 0.12 ms (0.28) | 0.38 ms (0.88) |
| the audio thread starts the sound | 0.03 ms (0.03) | 0.08 ms (0.17) |
| **the sound waits in the buffer** (calculated) | **0.27 ms** (0.36) | **1.81 ms** (2.18) |
| the sound is on its way over USB (measured on its own) | 0.37 ms | no USB |

3,148 key presses on the desktop PC at 180 Hz, and 2,088 on the laptop at 45 Hz.

**With a cable** from the headphone output of the USB DAC (Topping DX1) to the line input of the mainboard, the way of a click was measured to its end:

| Buffer | Waits for the next write | In the buffer | On its way over USB | DAC, cable and input | All |
|---|---|---|---|---|---|
| 8 x 2 | 0.10 ms | 0.12 ms | 0.37 ms | 3.00 ms | **3.58 ms** |
| 64 x 3 | 0.79 ms | 2.83 ms | 4.38 ms | 3.00 ms | **11.02 ms** |

Over USB, about as much sound is on its way as the buffer holds, so a smaller buffer helps twice.
The 3.00 ms are not from the DAC alone.
From the output of the mainboard to the same input, the same part took 0.93 ms, so about 2 to 3 ms are from the DAC. <!-- 2026-12-31, nixos, sound-latency 801543c3a3, 44,100 Hz, S32_LE, 30 clicks each, no xrun, input ALC897. Medians. Ranges of all: 3.47 to 3.72 and 10.23 to 11.64 ms. "On its way" is the estimate of the driver. -->

**A higher sample rate** makes the same DAC faster, as its delay is mostly a fixed number of samples:

| Sample rate | Buffer | DAC, cable and input | All |
|---|---|---|---|
| 44,100 Hz | 8 x 2 | 3.00 ms | **3.58 ms** |
| 96,000 Hz | 16 x 2 | 1.42 ms | **1.96 ms** |
| 192,000 Hz | 32 x 2 | 0.82 ms | **1.39 ms** |
| 384,000 Hz | 64 x 2 | 0.54 ms | **1.08 ms** |

The smallest buffer that worked at 384,000 Hz was 56 x 2, with **0.99 ms** in total.

The input ran faster too, so a part of the gain can be from there.
Clicks of a test program, not lazer. <!-- 2026-12-31, nixos, sound-latency e751cf222c, S32_LE, 30 clicks each, no xrun. Ranges of all: 1.84 to 2.05, 1.25 to 1.46, 0.96 to 1.20 ms. Also 192,000 Hz 28 x 2: 1.27, and 384,000 Hz 56 x 2: 0.99. Not possible: 96,000 Hz 12 x 2 and 384,000 Hz 48 x 2, both periods of 0.125 ms. -->

**A cheap adapter:** the USB-C to 3.5 mm adapter of Apple took 7.08 ms on the same cable, with its smallest buffer without an xrun (50 x 2 at 48,000 Hz).
It runs at 12 Mbit/s, so 2.00 ms of that are on the way over USB. The DAC, cable and input took 3.64 ms. <!-- 2026-12-31, nixos, sound-latency ed9f3d6d8b with -b, UAC3, S24_3LE, 10 clicks, 6.09 to 7.67 ms -->

## From the click to the hit sound, with a microphone

A microphone recorded the click of a mouse and the hit sound from the headphones, in lazer on the same USB DAC (Topping DX1):

| Output of lazer | Buffer | Sample rate | Click to hit sound |
|---|---|---|---|
| ALSA, as lazer sets it | 441 x 2 (20 ms) | 44,100 Hz | about 33 ms |
| PipeWire, with a small buffer | 32 x 8 (5.8 ms) | 44,100 Hz | about 24 ms |
| ALSA | 64 x 2 (2.9 ms) | 44,100 Hz | about 9 ms |
| ALSA | 256 x 2 (2.7 ms) | 192,000 Hz | about 7 ms |

These are read by hand from the recording, a few clicks each, and have the mouse in them.
PipeWire as it comes was not measured.
The higher sample rate saved about 2 ms here too, as with the cable above. <!-- 2026-03-24, by rszyma with a 2 kHz wired mouse, lazer built from master with ppy/osu-framework#6724. https://github.com/ppy/osu-framework/issues/6647#issuecomment-4114578725 and #issuecomment-4121944500. With PipeWire tuned further by a script from the same thread: about 7.5 ms at 192,000 Hz, 12 at 48,000. -->

[The recordings](https://github.com/ppy/osu-framework/issues/6647#issuecomment-4114578725)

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

- The keyboard, the tablet or mouse, the display itself, the DAC and its own buffer, and the headphones.
- Stable, and lazer on GNOME, KDE, Sway and Hyprland.
- JIT VSync against the "VSync (VRR low latency)" mode of lazer on a VRR display.
