# Four ways to play, compared

You can play the official or the patched osu!lazer ("lazer" below), on your desktop or in the [patched compositor](compositor.md) (the program that draws the desktop).
[One launcher](launcher.md) starts all four.
This page is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer on Linux.

| | Official lazer | Official lazer + patched compositor | Patched lazer | Patched lazer + patched compositor |
|---|---|---|---|---|
| Scores and pp | ✔ | ✔ | ✖ | ✖ |
| **Input lag at 60 Hz**\*, if your desktop draws right after a refresh (Hyprland, niri) | about 21 ms | about 6 ms | about 20 ms | **about 5 ms** |
| **Input lag at 60 Hz**\* on GNOME and KDE, which [draw late](fixes.md#which-compositors-draw-late) | less than 21 ms, not measured | about 6 ms | less than 20 ms, not measured | **about 5 ms** |
| Frame rate it needs for that | 1000 fps | 1000 fps | **only 60 fps** | **only 60 fps** |
| GPU busy at that frame rate, on a laptop (calculated) | 84 % | 84 % | **5 %** | **5 %** |
| Hit sounds, with exclusive ALSA | up to 20 ms sooner | up to 20 ms sooner | up to 20 ms sooner | up to 20 ms sooner |
| **Pick it if** | you want to keep your setup, and only find problems | you want the lowest input lag with scores | your laptop is too slow for 1000 fps | you want the lowest input lag of all |

\* From the key press to the screen, without the keyboard and the display itself.
These are estimates, put together from [the steps](latency.md#from-the-key-press-to-the-screen).
If your computer cannot reach 1000 fps, the official lazer has more input lag than shown here.

In the official lazer, more fps means less input lag.
It draws frames without knowing when the display needs one, so only a very high frame rate makes sure that a fresh one is ready.
At 1000 fps on a 60 Hz display, you never see 940 of the 1000 frames.
The patched lazer draws only the 60 that you see, each one just before the display needs it.
So they are about as fresh as at 1000 fps.
[How it works](low-frame-rate.md)
