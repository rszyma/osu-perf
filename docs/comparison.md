# Four ways to play, compared

You can play the official or the patched osu!lazer, on your desktop or in the [patched compositor](patched-niri.md) (the program that draws the desktop).
Pick the one that fits you:

- **Low input lag with scores:** the official lazer in the patched compositor.
- **Low input lag at a low frame rate:** the patched lazer in the patched compositor.
- **A computer that is too slow for 1000 fps:** the patched lazer, on your desktop or in the patched compositor.
- **No change to your setup:** the official lazer on your desktop.

**On GNOME and KDE,** the gain of the patched compositor is smaller (not measured), because they already draw late.

> [!WARNING]
> The patched lazer submits no scores and gives no pp.

You can try all of them without installing: start the [launcher](launcher.md) on your desktop, or in the patched compositor.

[Back to the wiki](../README.md)

## Side by side

These numbers are for a 60 Hz display.
The desktop here is one that draws right after each refresh, such as Hyprland or niri without the patches.

| | Time until visible (calculated) | Age of the frame when shown | Frame rate it needs | GPU load (calculated) | Scores and pp |
|---|---|---|---|---|---|
| Official lazer, on such a desktop | about 35 ms | about 19 ms | 1000 fps | about 90 % | ✔ |
| Official lazer, patched compositor | about 20 ms | about 3.3 ms | 1000 fps | about 90 % | ✔ |
| Patched lazer, on such a desktop | not measured | not measured | 60 fps | about 5 % | ✖ |
| Patched lazer, patched compositor | about 19 ms | 2.8 ms (measured) | 60 fps | about 5 % | ✖ |

For the official lazer, the compositor makes the largest difference in input lag.
The patched lazer needs far fewer frames, because it draws [each one just in time](low-frame-rate.md).
In the patched niri with late drawing turned off, it still took only [3.0 ms](latency.md#from-your-input-to-the-screen).
But that niri also tells lazer when a frame has to be ready, and other desktops do not.

[Sooner hit sounds](audio-latency.md) are possible with all four.

## What the numbers depend on

- **Your frame rate.**
  If the official lazer does not reach 1000 fps, it has more input lag than in the table.
- **Your GPU.**
  The integrated one of [the test laptop](low-frame-rate.md#tested-hardware) needs 0.90 ms per frame.
  So 1000 frames would keep it busy for 900 ms of each second.
- **Wayland and OpenGL.**
  The patched lazer needs both to reach this input lag at 60 fps.
  OpenGL is the default of lazer on Linux.

The numbers are averages [from the game to the screen](latency.md#from-your-input-to-the-screen), without the keyboard and the display itself.
At 60 Hz, 16.4 ms of what you see is the wait for the next refresh and the way down to the middle of the screen.
The numbers of the official lazer are calculated for 1000 fps.
At about 700 fps, with the GPU at its limit, it was [about 22 and 5 ms](latency.md#from-your-input-to-the-screen).
