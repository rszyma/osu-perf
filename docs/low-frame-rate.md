# Low latency at a low frame rate

With **just-in-time VSync (JIT VSync)**, osu!lazer needs only one frame per refresh for low latency.
It is for PCs that are too slow for [tearing](tearing.md), and for taiko, catch and mania, where the lines of tearing should disturb more.

A home and office laptop from 2021 with a 45 Hz display ran lazer at 45 fps.
From the game update until the display started to show it, a frame took [5.2 ms on average](measurements.md#each-step-of-a-frame-with-jit-vsync).

It needs the [patched lazer](patches.md), which has no scores and no pp, and works best in the [patched niri](patched-niri.md).
To try it, start both with the [launcher](launcher.md), where it is on by default.

[Back to osu-perf-tools](../README.md)

<a id="why-more-fps-is-not-enough"></a>
## How it works

**The game waits, not the frame.**
Normally, a game draws a frame, and then the frame waits for the display and gets old.
With JIT VSync, lazer waits first, and draws just before the display needs the frame:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/one-refresh-dark.svg">
  <img src="../images/one-refresh-light.svg" alt="One refresh at 45 Hz. Drawn too early, a frame is 21 ms old on the screen. At 1000 fps it is about 5 ms old, and the other frames are never shown. With JIT VSync it is 5.2 ms old, with a single frame">
</picture>

It is a kind of frame pacing.
At 1000 fps without tearing, a fresh frame is always ready too, but more than 950 of them are never shown.

It hardly matters if the compositor draws late: the frame was [2.8 or 3.0 ms old](measurements.md#more-fps-in-an-early-or-late-compositor) at 60 Hz.
Lazer sends its only frame so late that the compositor has nothing to draw before it.

## The VSync modes of lazer

Neither of them aims a frame at the next refresh (from the source code):

- **"VSync"** starts each frame about one refresh too early.
- **"VSync (VRR low latency)"** draws slightly fewer frames than the display can show, such as 58 fps at 60 Hz.
  With VRR (FreeSync, G-Sync), the author measured [2.5 to 2.7 times less latency](https://github.com/ppy/osu-framework/pull/6813) than with "VSync".
  Without VRR, the latency drifts, and 2 or more refreshes per second get no new frame (calculated).

JIT VSync does not need VRR.

## 60 fps on a fast VRR display: keep the highest refresh rate

If lazer only reaches about 60 fps, do not set a 180 Hz display to 60 Hz.
Leave it at 180 Hz and turn on VRR, so that the display still draws each picture at the 180 Hz speed:

```text
60 Hz mode              |=============== 16.1 ms ===============|
180 Hz mode at 60 fps   |==== 5.5 ms ====|........ waits .......|
```

The middle of the screen then gets its picture about 5 ms earlier, without tearing (calculated). <!-- 2026-12-28, 1080 lines of 1100 at 407.08 MHz x 2056 (EDID), and of 1120 at 173 MHz x 2576 (CVT mode by niri) -->
The frame rate has to be inside the VRR range, such as 48 to 180 Hz.

<a id="hits-are-not-judged-at-45-fps"></a>
<a id="why-opengl-and-not-vulkan"></a>
## The limits

- **Late frames are easier to see.**
  If something holds lazer up for a millisecond or two, a frame can miss its refresh.
  Most causes [can be fixed](doctor.md).
- **The GPU can fall asleep between the frames.**
  See how to [keep it awake](fixes.md#keep-the-gpu-awake) and [keep its clocks up](fixes.md#keep-the-gpu-clocks-up).
- **It needs Wayland and OpenGL,** the default of lazer on Linux.
- **It is most exact in the patched niri,** which tells lazer when a frame has to be ready.
  Elsewhere, lazer finds the limit by missing it, and is not measured yet.
- **Keep lazer on "Multithreaded"** (Settings > Graphics > Renderer > Threading mode).
  Otherwise, hits wait for the drawing.

<a id="a-big-win-for-laptops-and-other-mobile-devices"></a>
<a id="less-work-for-laptops"></a>
## An integrated GPU is enough

The integrated GPU of the laptop needs 0.90 ms for a frame, so it is busy about 4 % of the time at 45 fps, and about 90 % at 1000 fps (calculated).

If your computer has two GPUs, use the one that has the display.
[Copying frames between them](fixes.md#use-the-gpu-that-has-the-display) costs more than 1 ms.

<a id="how-this-was-found"></a>
## Where the idea comes from

On the Blur Busters forum, it is called ["Just-In-Time VSYNC"](https://forums.blurbusters.com/viewtopic.php?t=279), as in ezQuake, a client for Quake.
The emulator RetroArch calls it [Frame Delay](https://docs.libretro.com/guides/latency/).

<a id="tested-hardware"></a>
<a id="the-measurement"></a>
<a id="how-it-was-measured"></a>
The test sessions and the hardware are in the [measurements](measurements.md).
