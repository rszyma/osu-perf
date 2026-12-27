# Low latency at a low frame rate

You do not need high fps for low latency.
A home and office laptop from 2021 ran osu!lazer at **45 fps on a 45 Hz display**, and a frame typically took only **5.25 ms** from the game update to the screen.

This needs the [patched lazer](patches.md), and works best in the [patched niri](patched-niri.md), a compositor (the program that draws the desktop).
Read this page first, then come back here and [try it yourself](patched-niri.md#start-it) with Nix, as an ephemeral one-off.

[Back to the wiki](../README.md)

## How it works

The display shows one frame per refresh, so only the age of that one frame counts.
Here is one refresh at 45 Hz, in three ways:

```text
G  lazer updates and draws      .  the finished frame waits
C  the compositor draws         |  the display refreshes
x  one more frame is finished

Example without pacing, the frame starts too early: 21 ms old
|   GGGGGGG............................................C.....|

1000 fps, only the last frame before C is shown: about 5 ms old
|x  x  x  x  x  x  x  x  x  x  x  x  x  x  x  x  x  x  x  x  |
|                                             GGGGGGG..C.....|

45 fps with frame pacing: 5.25 ms old
|                                             GGGGGGG..C.....|

|<------------------------ 22.2 ms ------------------------->|
```

At 1000 fps, a fresh frame is always ready, but more than 950 of them are never shown.
**Frame pacing** draws only the frame that you see, and starts it as late as is safe:

| | 1000 fps | 45 fps with pacing |
|---|---|---|
| Update and draw | about 2.5 ms | 2.55 ms |
| Wait for the compositor | up to 1 ms | 0.66 ms |
| Compositor and refresh | about 2 ms | 2.03 ms |
| **Age on the screen** | **4.5 to 5.5 ms** (calculated) | **5.25 ms** (measured) |

Both need a compositor that also draws late.
Otherwise, each frame [waits almost a full refresh longer](latency.md#from-your-input-to-the-screen).

## The VSync modes of lazer

Neither of them aims a frame at the next refresh (from the source code, not measured here):

- **"VSync"** starts each frame about one refresh too early.
  That costs 17 to 33 ms at 60 Hz (estimate).
- **"VSync (VRR low latency)"** draws slightly fewer frames than the display can show, such as 58 fps at 60 Hz.
  With VRR (FreeSync, G-Sync), the display waits for each frame, and the author reports [about 3 times less input lag](https://github.com/ppy/osu-framework/commit/e9a9dd821) than with VSync.
  Without VRR, the latency drifts, and 2 or more refreshes per second get no new frame (calculated).

Frame pacing gives each refresh its own frame, always at the same short time before it, so it does not need VRR.
Frame pacing and the VRR mode are not compared on a VRR display yet.

## Hits are not judged at 45 fps

Lazer judges hits in its game updates, which run apart from the drawing.
In the patched lazer, a key press also starts an update at once.
On the test laptop, half of the presses waited less than 0.12 ms for it, and 99 % less than 0.82 ms.

Keep lazer on "Multithreaded" (Settings > Graphics > Renderer > Threading mode).
In single-threaded mode, updates wait for the drawing.

## The limits

- **Late frames are easier to see.**
  If something holds lazer up for a millisecond or two, a paced frame can miss its refresh.
  Most causes [can be fixed](fixes.md#less-stutter).
- **It needs Wayland, OpenGL and the patched lazer,** which has no scores and no pp.

<a id="a-big-win-for-laptops-and-other-mobile-devices"></a>
## Less work for laptops

On the test laptop, the GPU needs 0.90 ms for a frame.
So it is busy about 4 % of the time at 45 fps, and about 90 % at 1000 fps (calculated).
That should also mean less heat and a longer battery life, but neither is measured yet.

## An integrated GPU is enough

The 5.25 ms come from an integrated GPU, the one inside the CPU.
With frame pacing, even an infinitely fast graphics card would typically save less than a millisecond per frame.

If your computer has both, run lazer on the integrated GPU, and connect the display to it.
[Copying frames between two GPUs](fixes.md#use-the-gpu-that-has-the-display) costs more than 1 ms.

## Why OpenGL and not Vulkan

Frame pacing works only with OpenGL so far, the default of lazer on Linux.
Vulkan is on the to-do list, and not measured in lazer yet.
It mostly helps games that need a lot of CPU time to draw, and lazer draws simple 2D pictures.

## Tested hardware

| | Laptop | Desktop PC |
|---|---|---|
| Model | HP 15s-eq1xxx, from 2021 | custom built |
| CPU | AMD Ryzen 5 4500U (6 cores) | AMD Ryzen 9 9950X |
| GPU | AMD Radeon Vega, integrated | AMD Radeon, integrated |
| Display | internal, 1080p at 45 Hz (a custom mode) | HDMI, 1080p at 180 Hz and 60 Hz |

Both run NixOS with its stock Linux 7.3 kernel and the patched compositor.
Intel GPUs, and displays on an NVIDIA card, are not tested yet.
Results from other hardware are welcome.

<a id="the-measurement"></a>
## How it was measured

On the laptop, 2026-12-26, plugged in, at high clocks, with the GPU [kept from sleeping](fixes.md#keep-the-gpu-awake).
[The keyboard, the tablet or mouse, and the pixels of the display](latency.md#what-these-numbers-leave-out) are not included.

| Session | Refreshes in maps | Late frames | Typical latency |
|---|---|---|---|
| the one above, 8 minutes | 20,630 | 9 (0.04 %) | 5.25 ms |
| an earlier one, 12 minutes | 33,102 | 39 (0.12 %) | 5.00 ms |
