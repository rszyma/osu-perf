# Low latency at a low frame rate

You do not need high fps for low latency.
A home and office laptop from 2021 ran osu!lazer at **45 fps on a 45 Hz display**, and a frame took only **5.2 ms** on average from the game update to the screen.

This needs the [patched lazer](patches.md), and works best in the [patched niri](patched-niri.md), a compositor (the program that draws the desktop).

[Back to the wiki](../README.md)

## How it works

**The game waits, not the frame.**
Normally, a game draws a frame, and then the frame waits for the display and gets old.
With **just-in-time VSync (JIT VSync)**, lazer waits first, and draws just before the display needs the frame:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/one-refresh-dark.svg">
  <img src="../images/one-refresh-light.svg" alt="One refresh at 45 Hz. Drawn too early, a frame is 21 ms old on the screen. At 1000 fps it is about 5 ms old, and the other frames are never shown. With JIT VSync it is 5.2 ms old, with a single frame">
</picture>

<details>
<summary>The steps as a table</summary>

| | 1000 fps | 45 fps with JIT VSync |
|---|---|---|
| Update and draw | about 2.5 ms | 2.53 ms |
| Wait for the compositor | up to 1 ms | 0.65 ms |
| Compositor and refresh | about 2 ms | 2.03 ms |
| **Age on the screen** | **4.5 to 5.5 ms** (calculated) | **5.2 ms** (measured) |

</details>

It is a kind of frame pacing, with a clean picture like normal VSync, but without the old frames.
At 1000 fps, a fresh frame is always ready too, if the compositor draws late, but more than 950 of them are never shown.

**JIT VSync hardly needs a compositor that draws late:** at 60 Hz, a frame took 2.8 ms with one, and 3.0 ms with an early one (both in the patched niri).
Until lazer sends its only frame, the compositor has nothing to draw, so it draws that one at once.
Only the first seconds of a map were slower.
This only works with "Frames per refresh" at 1 in the launcher, the default (from the source code, not measured).

## Why more fps is not enough

A compositor that draws right after a refresh adds almost a whole refresh, and more fps does not help against that:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/more-fps-dark.svg">
  <img src="../images/more-fps-light.svg" alt="Average age of a frame at 60 Hz. Early compositor: 23 ms at 120 fps, 19 ms at 1000 fps. Late compositor: 11 ms at 60 fps, 3.3 ms at 1000 fps. JIT VSync: 2.8 ms at 60 fps">
</picture>

<details>
<summary>The numbers as a table</summary>

| Lazer | Compositor draws late | Compositor draws right after a refresh |
|---|---|---|
| 60 fps | 11 ms | 11 or 27 ms |
| 120 fps | 7 ms | 23 ms |
| 240 fps | 5 ms | 21 ms |
| 500 fps | 3.8 ms | 20 ms |
| 1000 fps | 3.3 ms | 19 ms |
| **60 fps with JIT VSync** | **2.8 ms** | **3.0 ms** |
<!-- Calculated 2026-12-27 for niri without VRR: 1.83 ms to draw, the late compositor starts 0.93 ms before the refresh. The last row is measured with VRR in the patched niri, with late drawing on and off. -->

This assumes a GPU that is fast enough for the frame rate.
At its limit, frames also wait for each other: at about 700 fps, the desktop PC came out at [about 5 and 22 ms](latency.md#from-your-input-to-the-screen).
60 fps in an early compositor is 11 ms if lazer is slightly slower than the display, and 27 ms if it is slightly faster, because then a frame is always waiting.

</details>

## The VSync modes of lazer

Neither of them aims a frame at the next refresh (from the source code, not measured here):

- **"VSync"** starts each frame about one refresh too early.
  So a frame is 17 to 33 ms old at 60 Hz when the display starts to show it (estimate).
- **"VSync (VRR low latency)"** draws slightly fewer frames than the display can show, such as 58 fps at 60 Hz.
  With VRR (FreeSync, G-Sync), the display waits for each frame, and the author measured [2.5 to 2.7 times less latency](https://github.com/ppy/osu-framework/pull/6813) than with VSync, at 120 and 360 Hz.
  Without VRR, the latency drifts, and 2 or more refreshes per second get no new frame (calculated).

JIT VSync does not need VRR.
It is not compared with the VRR mode on a VRR display yet.

## 60 fps on a fast VRR display: keep the highest refresh rate

If a game only reaches about 60 fps, do not set a 180 Hz display to 60 Hz.
Leave it at 180 Hz and turn on VRR.
The display then draws each picture at the 180 Hz speed, and waits for the next frame:

```text
60 Hz mode              |=============== 16.1 ms ===============|
180 Hz mode at 60 fps   |==== 5.5 ms ====|........ waits .......|
```

So the bottom of the screen gets its picture about 11 ms earlier, and the middle about 5 ms, without tearing.
This is calculated from the display modes of the [desktop PC](#tested-hardware), not tested. <!-- 2026-12-28, 1080 lines of 1100 at 407.08 MHz x 2056 (EDID), and of 1120 at 173 MHz x 2576 (CVT mode by niri) -->
Some displays store a slow picture first, and there the whole screen should gain about 11 ms.
The frame rate has to be inside the VRR range, such as 48 to 180 Hz.

## Hits are not judged at 45 fps

Lazer judges hits in its game updates, which run apart from the drawing.
In the patched lazer, a key press also starts an update at once.
On the test laptop, half of the presses waited less than 0.12 ms for it, and 99 % less than 0.85 ms.

Keep lazer on "Multithreaded" (Settings > Graphics > Renderer > Threading mode).
In single-threaded mode, updates wait for the drawing.

<a id="why-opengl-and-not-vulkan"></a>
## The limits

- **Late frames are easier to see.**
  If something holds lazer up for a millisecond or two, a frame can miss its refresh.
  Most causes [can be fixed](stutter.md).
- **It needs Wayland and the patched lazer,** which has no scores and no pp.
- **It needs OpenGL,** the default of lazer on Linux.
  Vulkan is on the to-do list.
  The author of lazer's VRR mode measured [the same latency](https://github.com/ppy/osu-framework/pull/6813) with both.
- **It works best with a compositor that tells lazer when a frame has to be ready.**
  Only the patched niri does that so far.
  Elsewhere, lazer [finds the limit by missing it](patched-niri.md#how-it-works), and is not measured yet.

<a id="a-big-win-for-laptops-and-other-mobile-devices"></a>
<a id="less-work-for-laptops"></a>
## An integrated GPU is enough

The 5.2 ms come from an integrated GPU, the one inside the CPU.
It needs 0.90 ms for a frame, so it is busy about 4 % of the time at 45 fps, and about 90 % at 1000 fps (calculated).
With JIT VSync, even an infinitely fast graphics card would typically save less than a millisecond per frame there, and about 1.5 ms on the desktop PC, whose integrated GPU [needs that long](latency.md).

If your computer has both, run lazer on the integrated GPU, and connect the display to it.
[Copying frames between two GPUs](fixes.md#use-the-gpu-that-has-the-display) costs more than 1 ms.

## How this was found

Neither the idea nor the name is new.
On the Blur Busters forum, it is called ["Just-In-Time VSYNC"](https://forums.blurbusters.com/viewtopic.php?t=279), as in ezQuake, a client for Quake.
The emulator RetroArch calls it [Frame Delay](https://docs.libretro.com/guides/latency/), and a KDE developer proposed that compositors [tell their deadline](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/454).

Here, the first patch made niri draw late, and the second one made lazer draw just in time.
For weeks, the patch for niri was thought to be what makes it fast.
Then came a test that was only meant to show how bad it is without late drawing.
This wiki had estimated 20 ms for that, and the result was 3 ms.

So for the patched lazer, the waiting in the game is what counts.
Late drawing is for all the games that do not wait, such as the official lazer: there, it saved [16.6 ms at 60 Hz](fixes.md#a-compositor-that-draws-late).

## Tested hardware

| | Laptop | Desktop PC |
|---|---|---|
| Model | HP 15s-eq1xxx, from 2021 | custom built |
| CPU | AMD Ryzen 5 4500U (6 cores) | AMD Ryzen 9 9950X |
| GPU | AMD Radeon Vega, integrated | AMD Radeon, integrated (all numbers, unless they name the other one), and NVIDIA RTX 5050 |
| Display | internal, 1080p at 45 Hz (a custom mode) | HDMI, 1080p at 180 Hz and 60 Hz |

Both run NixOS with its stock Linux 7.3 kernel and the patched compositor.
With the display on the RTX 5050 (driver 620.85.02), JIT VSync and [tearing](patched-niri.md#tearing) ran at 180 Hz, both with direct scanout (the display reads the frames of lazer directly). <!-- 2026-12-28, desktop niri of the PC, niri 075e77b8. The latency numbers of NVIDIA are not settled: "shown" can be too early there. -->
JIT VSync needed [fixed GPU clocks](fixes.md#keep-the-gpu-clocks-up) there.
Low frame rates and refresh rates are not tested on NVIDIA yet, and Intel GPUs not at all.
Results from other hardware are welcome.

<a id="the-measurement"></a>
<a id="how-it-was-measured"></a>
<details>
<summary>The sessions on the laptop</summary>

2026-12-26, plugged in, at high clocks, with the GPU [kept awake](fixes.md#keep-the-gpu-awake).
Some things are [not included](latency.md#what-these-numbers-leave-out), such as the keyboard and the pixels of the display.

| Session | Refreshes in maps | Late frames | Average latency |
|---|---|---|---|
| the one above, 8 minutes | 20,630 | 9 (0.04 %) | 5.2 ms |
| an earlier one, 12 minutes | 33,102 | 39 (0.12 %) | 5.0 ms |

</details>
