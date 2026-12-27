# Four ways to play, compared

You can play the official or the patched osu!lazer ("lazer" below), on your desktop or in the [patched compositor](compositor.md) (the program that draws the desktop).
Pick the one that fits you:

- **Low input lag with scores:** the official lazer in the patched compositor.
- **Low input lag at a low frame rate:** the patched lazer in the patched compositor.
- **A computer that is too slow for 1000 fps:** the patched lazer, on your desktop or in the patched compositor.
- **No change to your setup:** the official lazer on your desktop.

**On GNOME and KDE,** the patched compositor gains you less, because they already draw late by themselves.
How much is left to gain is not measured.

> [!WARNING]
> The patched lazer submits no scores and gives no pp.

You can try all of them without installing: the [launcher](launcher.md) runs on your desktop, and [another command](compositor.md) starts it in the patched compositor.
This page is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer on Linux.

## Side by side

These numbers are for a 60 Hz display.
The desktop here is one that draws right after each refresh, such as Hyprland or niri without the patches.

| | Input lag (estimate) | Frame rate it needs | GPU load (calculated) | Scores and pp |
|---|---|---|---|---|
| Official lazer, on such a desktop | about 20 ms | 1000 fps | about 90 % | ✔ |
| Official lazer, patched compositor | 5 to 6 ms | 1000 fps | about 90 % | ✔ |
| Patched lazer, on such a desktop | about 20 ms | 60 fps | about 5 % | ✖ |
| Patched lazer, patched compositor | 5 to 6 ms | 60 fps | about 5 % | ✖ |

The compositor makes the largest difference in input lag.
The patched lazer gets about the same input lag with far fewer frames, because it draws [each one just in time](low-frame-rate.md).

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

The input lag is the time from the key press to the screen, without the keyboard and the display itself.
It is the sum of [the single steps](latency.md#from-the-key-press-to-the-screen), rounded.
These estimates are not exact enough to show a difference between the official and the patched lazer.
