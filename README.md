# osu-perf

This is a wiki about latency and stutter in osu!lazer ("lazer" below), mainly on Linux.
Its goal is to find out what causes them, especially compared to osu!stable ("stable"), and what you can do about it.
Many of the causes are not in the game: they are Linux settings, drivers, or the program that draws the desktop.

**If you're here to fix stutter or latency with lazer on Linux,** take the [latency/stutter fixing tour](docs/fixing-tour.md).
It starts with the [doctor](docs/stutter.md#run-the-doctor), a script that checks your Linux system for issues and works on any distro.

> [!NOTE]
> This wiki is about lazer. Stable/winello players should refer to the [osu-winello wiki](https://github.com/NelloKudo/osu-winello/wiki).
> Regardless, the doctor can help detect issues for [stable/winello](docs/stutter.md#stable-and-osu-winello) too.

## Low latency without high fps

One breakthrough discovered here is that *you don't need high fps for low latency*.
Lazer already has a "VSync (VRR low latency)" mode, but contrary to its name, it is not yet the best possible VSync.
There is a [better way](docs/low-frame-rate.md).
It was tested on a 45 Hz monitor, with lazer at 45 fps, and the latency stayed low (!): [about 5 ms](docs/latency.md#measured-525-ms-at-45-hz) from the game update to the screen.

To prove it, there is also a patched lazer, a patched compositor (the program that draws the desktop) and a launcher to [try them yourself](docs/launcher.md).

## What is in this wiki

### Improve what you have now

Settings that help with the lazer you already play, without any patches.

- [What you can fix today](docs/fixes.md) – input lag and stutter
- [Audio latency](docs/audio-latency.md) – hit sounds up to 20 ms sooner

### Find out what causes your issues

Debugging tools for when the settings are not enough, or you don't know where to look.
The [latency/stutter fixing tour](docs/fixing-tour.md) goes through them in three levels: quick, medium and advanced.

- [The doctor](docs/stutter.md#run-the-doctor) – checks your system and the running game
- [Live latency breakdown](docs/live-latency-breakdown.md) – for deep debugging, if the doctor doesn't help. It shows each late frame and what made it late

### What could be better in lazer

Research on the biggest issues in lazer today, with patches that show how much there is to gain.

- [Where the latency comes from](docs/latency.md) – each step from the key press to the screen and to the sound
- [Low latency at a low frame rate](docs/low-frame-rate.md) – why lazer should not need 1000 fps
- [What each patch does](docs/patches.md) – the issues found so far, the biggest first

### Try it: the `#tty` mode

It runs lazer in a [patched compositor](docs/compositor.md), next to your desktop, without installing it:

```console
nix run github:rszyma/osu-perf#tty
```

It is for deep debugging, if the [doctor](docs/stutter.md) doesn't help:

- **See the waterfall:** every step of a frame, from the game update to the screen, and how long each one took.
- **Find out who is to blame:** your system, or a game that is too heavy for your PC.
  On a normal desktop, the tools cannot always tell.

![The waterfall of one late frame, with the time of each step](images/frame.png)

For the full picture, pick the patched lazer in the menu. It has no scores and no pp.
The [launcher](docs/launcher.md) also runs on your normal desktop, and [this table](docs/comparison.md) compares all the ways to play.

Thanks to [n0x86](https://github.com/xxrgo), whose [lazer fork](https://github.com/xxrgo/lazer-input-and-audio) gave me the ideas for two patches: drawing the cursor at its newest position, and judging a tap with the current song time.

This project is not affiliated with osu! or ppy.
