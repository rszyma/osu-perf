# Low latency at a low frame rate

Usually, low latency in osu!lazer ("lazer" below) needs very many frames per second, most of which nobody sees.
[osu-perf](../README.md), a wiki about latency and stutter in lazer on Linux, has patches that do it with one frame per refresh of the display.
This is called frame pacing.
It needs the [patched lazer](patches.md), and works best with the [patched compositor](compositor.md) (the program that draws the desktop):

- Lazer draws one frame for each refresh of the display, as late as is safe.
- The compositor also waits, and shows the frame just before the refresh.
- Optionally, the compositor tells lazer its deadline, so lazer does not have to guess when to draw.

So the game can be smooth and have low latency at a low frame rate and on a display with a low refresh rate.
[Try it](compositor.md)

## The measurement

Frame pacing does not need a gaming PC or a fast display.
The numbers below come from a real 12-minute session on a laptop from 2021 for home and office use, not for games:
an HP 15s-eq1xxx with a Ryzen 5 4500U and its integrated graphics.
The display ran at only 45 Hz and lazer at only 45 frames per second,
with the patched lazer and the patched compositor ([niri](compositor.md)), on AC power (2026-12-24):

| | |
|---|---|
| Display | 45 Hz, one refresh is 22.2 ms |
| Frame rate | 45 frames per second |
| Typical time from the game update (lazer reads your input and moves everything) to the screen | 5.3 ms. Lower is better |
| [Stutters](stutter.md) (a frame came late, so the screen showed the old one again) | 26 in 12 minutes, or 0.08 % of the refreshes. Lower is better, 0 is perfect |

So the typical delay is about a quarter of one refresh.

This time does not include the keyboard, the mouse, and the response time of the display.

## Hits are not judged at 45 fps

Lazer judges hits in its game updates, which run on their own thread, apart from the drawing.
Frame pacing slows down only the drawing.
In the patched lazer, a key press also starts an update at once.
We measured the wait for that update on the same laptop at 45 fps (2026-12-23, 4900 presses).
Half of the presses waited less than 0.45 ms, and 99 % less than 3 ms.
Most of that is probably an update that was already running: on this slow CPU, one takes 0.6 to 0.9 ms.

- **Keep lazer on "Multithreaded"** (Settings > Graphics > Renderer > Threading mode).
  In single-threaded mode, updates wait for the drawing, so at 45 fps a hit can be judged up to 22 ms off.
- **The frame limiter of lazer does not matter.**
  Frame pacing replaces it, also if it is set to VSync, and the setting in lazer is locked meanwhile.
  Lazer then updates up to 1000 times per second, and "Frames per refresh" in the launcher limits the drawing.

## A big win for laptops and other mobile devices

Fewer frames are less work for the GPU.
That should also mean less heat and a longer battery life, but we did not measure this yet.
It matters most on laptops and mobile devices in general, such as handhelds and phones: they run on a battery, and when they get too hot, they clock down, which causes stutter.
We tested only a laptop so far, and our patches need Linux.

In the 45 Hz session on the test laptop, the GPU needed 0.84 ms per frame.
With that:

| Frames per second | The GPU is busy |
|---|---|
| 45, with frame pacing | about 4 % of the time |
| 1000, for low latency without frame pacing | about 84 % of the time |

This is a calculation from the time per frame.

## An integrated GPU is enough

Lazer can run with low latency on an integrated GPU, the one inside the CPU.
All results here come from integrated GPUs, except for one [comparison with an NVIDIA card](fixes.md#use-the-gpu-that-has-the-display).

In the 45 Hz session on the test laptop, the GPU typically needed 0.84 ms to draw a frame, and at most 1.08 ms for 99 % of the frames.
So with frame pacing, even an infinitely fast graphics card would save less than a millisecond on a typical frame.
A dedicated graphics card makes sense for lazer only if you want very many frames per second, and frame pacing removes the need for them.

If your computer has both, we recommend to run lazer on the integrated GPU, with the display connected to it.
If the display is on the other GPU, each frame has to be copied, which [adds more than 1 ms](fixes.md#use-the-gpu-that-has-the-display).

## Frame pacing stutters more on a badly configured system

If something holds lazer up for a millisecond or two, a paced frame can miss its refresh, and you see the previous one again.
At 1000 fps, a slightly older frame would be ready instead, so the same delay is harder to see.

After late frames, lazer starts to draw earlier.
This hides small delays, but not a CPU that stays at a low clock or a driver that drops frames.
Most of these problems [can be fixed](fixes.md#less-stutter), and the [doctor](stutter.md) looks for them.

## Why OpenGL, and not Vulkan?

So far, frame pacing works only with the OpenGL renderer of lazer.
On Linux, this is the default.
If you switched to Vulkan, switch back in lazer: Settings > Graphics > Renderer > Automatic.

Vulkan is not faster by itself.
It gives a game more control over the graphics driver, which helps games that need a lot of CPU time to draw a frame, and only if they are written for it.
Lazer draws simple 2D pictures: in our 45 Hz session, the GPU needed 0.84 ms per frame, so there is little left to win.
The input lag depends much more on when a frame starts than on how fast it is drawn, and that is what frame pacing changes.

Frame pacing for Vulkan is on our to-do list, as most of the code does not depend on OpenGL.
We did not measure lazer with Vulkan against OpenGL yet.

## Tested hardware

So far, the frame pacing was tested on two computers.
Both run NixOS with its stock Linux 7.3 kernel, so no patched or real-time kernel is necessary, and the [patched niri](compositor.md):

| | Laptop | Desktop |
|---|---|---|
| Model | HP Laptop 15s-eq1xxx, from 2021 | custom built |
| CPU | AMD Ryzen 5 4500U (6 cores) | AMD Ryzen 9 9950X |
| GPU | AMD Radeon Vega, integrated in the CPU | AMD Radeon, integrated in the CPU |
| Display | the internal one, 1920x1080 at 45 Hz (a custom mode) | an external one on HDMI, 1920x1080 at 180 Hz and 60 Hz |

Intel GPUs, and displays connected to an NVIDIA card, are not tested yet.
Results from other hardware are welcome.
