# Low latency at a low frame rate

You do not need high fps for low latency.
A laptop from 2021, made for home and office, ran osu!lazer ("lazer" below) at 45 fps on a 45 Hz display.
From the game update to the screen, a frame typically took **5.25 ms**, a quarter of one refresh.

<a id="the-measurement"></a>

| Measured in maps | |
|---|---|
| Display | 45 Hz, one refresh takes 22.2 ms |
| Frame rate | 45 fps |
| From the game update to the screen | 5.25 ms, and 6.18 ms in the slowest 1 % |
| Late frames | 0.04 to 0.12 % of the refreshes, in two sessions |

This needs the [patched lazer](patches.md).
For the lowest latency, it also needs a patched compositor (the program that draws the desktop).
You can [try both](compositor.md) without installing them.
[The conditions](#how-it-was-measured) are at the end.

This page is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer on Linux.

## Why it works

The display shows one frame per refresh, so only the age of that one frame counts.
All the others are never seen.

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

- **Without pacing,** lazer does not know when the display needs a frame.
  So a frame can be finished far too early, and gets old while it waits.
- **At 1000 fps,** a new frame is finished every millisecond, so there is always a fresh one.
  The price is more than 950 frames per second that a 45 Hz display never shows.
- **Frame pacing** draws only the frame that you see, and starts it as late as is safe.

The second and the third frame are about equally old:

| | 1000 fps | 45 fps with pacing |
|---|---|---|
| Update and draw | about 2.5 ms | 2.55 ms |
| Wait for the compositor | up to 1 ms | 0.66 ms |
| Compositor and refresh | about 2 ms | 2.03 ms |
| **Age on the screen** | **4.5 to 5.5 ms** (calculated) | **5.25 ms** (measured) |

The column for 1000 fps uses the times of the test laptop, and was not measured itself.

All of this needs a compositor that also draws just before the refresh.
If it draws right after the refresh, [each frame waits almost a full refresh longer](latency.md#from-the-key-press-to-the-screen), at any frame rate.
The patched compositor also tells lazer its deadline.
With other compositors, lazer has to learn it from frames that came late.

## What the VSync modes of lazer do instead

Lazer has two VSync modes, and neither of them aims a frame at the next refresh.
This is from the source code of lazer, and the latency of both is not measured here.

**"VSync"** starts each frame as soon as the one before is done.
That is about one refresh too early, so it costs one to two refreshes of latency: 17 to 33 ms at 60 Hz (estimate).

**"VSync (VRR low latency)"** draws slightly fewer frames than the display can show, for example 58 fps at 60 Hz.
So the frames never queue up.
How well that works depends on the display:

- **With VRR** (variable refresh rate, such as FreeSync or G-Sync), the display waits for each frame.
  This is what the mode is made for, and its author reports [about 3 times less input lag than with VSync](https://github.com/ppy/osu-framework/commit/e9a9dd821).
- **With a fixed refresh rate,** the frames and the refreshes drift apart.
  Some frames are shown soon, and others wait for most of a refresh.
  About 2 refreshes per second get no new frame at all, which you see as small stutters (calculated, for up to 133 Hz).

Frame pacing gives each refresh its own frame, always at the same short time before it.
So it also works on a display without VRR, and that is what a better VSync in lazer could do.
On a VRR display, the two are not compared yet.

## Hits are not judged at 45 fps

Lazer judges hits in its game updates, which run on their own thread.
Frame pacing slows down only the drawing.

In the patched lazer, a key press also starts an update at once.
In the session above, half of the presses waited less than 0.12 ms for it, and 99 % less than 0.82 ms.

- **Keep lazer on "Multithreaded"** (Settings > Graphics > Renderer > Threading mode).
  In single-threaded mode, updates wait for the drawing, so at 45 fps a hit can be judged up to 22 ms off (calculated).
- **You can ignore the frame limiter.**
  Frame pacing replaces it, and locks the setting in lazer meanwhile.
  "Frames per refresh" in the [launcher](launcher.md) limits the drawing instead.
  More than 1 only helps against late frames, and does not lower the latency.

## The limits

**A late frame is easier to see.**
A paced frame has little time to spare.
If something holds lazer up for a millisecond or two, the frame can miss its refresh, and you see the one before again.
At 1000 fps, a slightly older frame would be ready instead.

After late frames, lazer starts to draw earlier, which hides small delays.
It cannot hide a CPU that stays at a low clock, or a driver that drops frames.
Most of these problems [can be fixed](fixes.md#less-stutter), and the [doctor](stutter.md) looks for them.

**It is only for Linux with Wayland, OpenGL and the patched lazer,** which has no scores and no pp.
The [patched compositor](compositor.md) alone also helps the official lazer, but there you still need high fps.

<a id="a-big-win-for-laptops-and-other-mobile-devices"></a>
## Less work for laptops

The fewer frames, the less the GPU has to do.
On the test laptop, it needs 0.90 ms for a typical frame:

| Frame rate | The GPU is busy (calculated) |
|---|---|
| 45 fps with frame pacing | about 4 % of the time |
| 1000 fps | about 90 % of the time |

That should also mean less heat and a longer battery life, but neither is measured yet.
Laptops and handhelds would gain the most, because they clock down when they get too hot, and that causes stutter.

## An integrated GPU is enough

An integrated GPU is the one inside the CPU, and the 5.25 ms come from one.
Drawing the frame is only 0.90 ms of that.
So with frame pacing, even an infinitely fast graphics card would save less than a millisecond on a typical frame.

A dedicated card only makes sense for very many frames per second, and frame pacing removes the need for them.
If your computer has both, run lazer on the integrated GPU, and connect the display to it.
Lazer and the display on different GPUs [cost more than 1 ms](fixes.md#use-the-gpu-that-has-the-display), because each frame has to be copied.

## Why OpenGL and not Vulkan

Frame pacing works only with the OpenGL renderer so far, which is the default of lazer on Linux.
If you switched to Vulkan, switch back: Settings > Graphics > Renderer > Automatic.

Vulkan is not faster by itself.
It helps games that need a lot of CPU time to draw a frame, and only if they are written for it.
Lazer draws simple 2D pictures, so there is little left to win.
Vulkan against OpenGL is not measured in lazer yet.

Frame pacing for Vulkan is on the to-do list, as most of the code does not depend on OpenGL.

## Tested hardware

Frame pacing was tested on two computers, both with the patched compositor:

| | Laptop | Desktop PC |
|---|---|---|
| Model | HP 15s-eq1xxx, from 2021 | custom built |
| CPU | AMD Ryzen 5 4500U (6 cores) | AMD Ryzen 9 9950X |
| GPU | AMD Radeon Vega, integrated | AMD Radeon, integrated |
| Display | internal, 1920x1080 at 45 Hz (a custom mode) | HDMI, 1920x1080 at 180 Hz and 60 Hz |

Both run NixOS with its stock Linux 7.3 kernel, so you do not need a patched or real-time kernel.
Intel GPUs, and displays connected to an NVIDIA card, are not tested yet.
Results from other hardware are welcome.

## How it was measured

The numbers at the top are from the laptop on 2026-12-26, plugged in.
The CPU and the GPU ran at high clocks, and the GPU was kept from sleeping between frames.
If the GPU does sleep, [each frame takes about 1.2 ms longer](fixes.md#keep-the-gpu-awake).

The time ends when the display starts its refresh.
The slowest 1 % leave out the first 2 seconds after each start of a map or break, which are slower.
The time does not include [the keyboard, the mouse and the pixels of the display](latency.md#what-these-numbers-leave-out).

The number of late frames changes from session to session:

| Session on 2026-12-26 | Refreshes in maps | Late frames | Typical latency |
|---|---|---|---|
| the one at the top, 8 minutes | 20,630 | 9 (0.04 %) | 5.25 ms |
| an earlier one, 12 minutes | 33,102 | 39 (0.12 %) | 5.00 ms |
