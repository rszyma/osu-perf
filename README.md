# osu-perf

This is a wiki about latency and stutter in osu!lazer, mainly on Linux.
Its goal is to find out what causes them, especially compared to osu!stable, and what you can do about it.
Many of the causes are not in the game: they are Linux settings, drivers, or the program that draws the desktop.

**If you're here to fix stutter or latency with lazer on Linux,** take the [latency/stutter fixing tour](docs/fixing-tour.md).
It starts with the [doctor](docs/stutter.md#run-the-doctor), a script that checks your Linux system for issues and works on any distro.

> [!NOTE]
> This wiki is about lazer. Stable/winello players should refer to the [osu-winello wiki](https://github.com/NelloKudo/osu-winello/wiki).
> Regardless, the doctor can help detect issues for [stable/winello](docs/stutter.md#stable-and-osu-winello) too.

## Low latency without high fps

*You don't need high fps for low latency*, and here are the numbers.
On a 45 Hz monitor, with the patched lazer at only 45 fps, a frame took [5.2 ms](docs/latency.md#measured-525-ms-at-45-hz) from the game update to the screen, on average.
On a faster PC, it was **2.8 ms**, no matter if at 60 Hz with 60 fps or at 180 Hz with 180 fps. <!-- 2026-12-27, desktop PC, 2.83 ms at 60 Hz (1 of 44,071 frames late) and 2.81 ms at 180 Hz (2 of 135,689), VRR on, frame pacing, patched niri. All steps are in docs/latency.md. -->

VSync costs latency, but far less than people think, if it is done right: at 180 Hz, [tearing](docs/latency.md#tearing-vsync-off) was only 1.3 ms faster on average (partly calculated).
Lazer already has a "VSync (VRR low latency)" mode, but contrary to its name, it is not yet the best possible VSync.
There is a better one, [just-in-time VSync](docs/low-frame-rate.md): it draws each frame just before the display needs it.
That needs a patched lazer, but the [patched niri](docs/patched-niri.md) helps all other games too: without this trick, a finished frame of lazer waited **1.65 ms** for the screen at 60 Hz, not [18.3 ms](docs/fixes.md#a-compositor-that-draws-late). <!-- 2026-12-27, desktop PC, 60 Hz with VRR, patched lazer with pacing off at 662 and 705 fps, max-render-time 0 and on, menus included. -->

If you say that stable feels better than lazer, you're not crazy.
[Play the patched lazer in the patched compositor](docs/patched-niri.md), and feel how good lazer could be.

## What is in this wiki

### Improve what you have now

Settings for the lazer that you already play, so your scores still count.

- [Fixes with a measured gain](docs/fixes.md): before and after, on real computers
- [NVIDIA cards](docs/fixes.md#turn-off-the-statistics-of-the-nvidia-driver): remove a pause of 1.6 ms which comes again and again
- [Audio latency](docs/audio-latency.md): hit sounds up to 20 ms sooner (estimate)

### Find out what causes your issues

The [fixing tour](docs/fixing-tour.md) uses these in the right order, from quick to advanced.

- [The doctor](docs/stutter.md): checks your system and the running game
- [Live view](docs/live-latency-breakdown.md): shows late frames and what made them late
- [The patched niri](docs/patched-niri.md), or `#tty` mode: a compositor with less input lag, to try once or to use every day

With the patched lazer in the `#tty` mode, the live view follows each frame to the screen.
So you see the waterfall below, and find out what is to blame: your system, the game, or a PC that is too slow for it.

![The waterfall of one late frame, with the time of each step](images/frame.png)

This frame took 44 ms, not the typical 6 ms, mostly because of the CPU.

### What could be better in lazer

The biggest latency and stutter issues found in lazer so far, and patches for them.

- [Where the latency comes from](docs/latency.md): from your input to the screen and to the sound
- [Low latency at a low frame rate](docs/low-frame-rate.md): how 45 fps can be enough
- [What each patch does](docs/patches.md): the problem behind each patch, and the gain
- [Four ways to play, compared](docs/comparison.md): official or patched, for fast and slow PCs

Thanks to [n0x86](https://github.com/xxrgo), whose [lazer fork](https://github.com/xxrgo/lazer-input-and-audio) gave me the ideas for two patches: drawing the cursor at its newest position, and judging a tap with the current song time.

This project is not affiliated with osu! or ppy.
