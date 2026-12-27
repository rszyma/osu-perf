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
It was tested with a patched lazer (no scores, no pp) on a 45 Hz monitor at 45 fps, and the latency stayed low (!): [about 5 ms](docs/latency.md#measured-525-ms-at-45-hz) from the game update to the screen.

To prove it, there is also a launcher to [try it yourself](docs/launcher.md), with the patched lazer and a patched compositor (the program that draws the desktop).

## What is in this wiki

[Four ways to play, compared](docs/comparison.md) shows which lazer and which compositor fit you, also if your PC is too slow for 1000 fps.

### Improve what you have now

These settings help the lazer that you already play, without patches to the game, so your scores still count.

- [What you can fix today](docs/fixes.md): settings against input lag and stutter
- [Audio latency](docs/audio-latency.md): hit sounds up to 20 ms sooner with exclusive ALSA (estimate)

### What could be better in lazer

These pages show where lazer loses time, and what changes when you patch it.

- [Where the latency comes from](docs/latency.md): each step from the key press to the screen and to the sound
- [Low latency at a low frame rate](docs/low-frame-rate.md): how 45 fps can be enough
- [What each patch does](docs/patches.md): the problem behind each patch, and the gain

### Find out what causes your issues

The [fixing tour](docs/fixing-tour.md) uses these tools in the right order, from quick to advanced.

1. [The doctor](docs/stutter.md) checks your system and the running game, and suggests fixes.
2. The [live view](docs/live-latency-breakdown.md) records while you play, and shows when frames came late or the sound cut out.
   It needs [Nix](docs/launcher.md#1-install-nix), and works only with lazer.

If the live view does not find the cause on your desktop, use it in the patched compositor, as the next section shows.

<a id="try-it-the-tty-mode"></a>
### The `#tty` mode, for deep debugging

The `#tty` mode runs lazer in the [patched compositor](docs/compositor.md), outside your desktop.
There, the live view can follow each frame until it is on the screen:

- **See the waterfall:** each step of a frame, and how long it took.
- **Find out what is to blame:** your system, the game itself, or a PC that is too slow for it.
  If the stutter is gone there, it probably came from your desktop.

![The waterfall of one late frame, with the time of each step](images/frame.png)

This late frame took 44 ms from the game update to the screen, and a typical one takes 6 ms.
Most of it is the game update (14 ms) and the CPU preparing the picture (17 ms), which typically take less than 1 ms each.

To try it, you need Nix, but nothing gets installed and your desktop keeps running:

1. Press Ctrl+Alt+F3 and log in.
2. Run this command:

   ```console
   nix run github:rszyma/osu-perf#tty
   ```

3. Pick the patched lazer in the menu, which shows all steps but has no scores and no pp.
   The official one keeps your scores, but shows fewer steps.
4. Press Enter on "Launch with live view".

To go back, close the launcher and press Ctrl+Alt+F2 (on some systems F1 or F7).

Thanks to [n0x86](https://github.com/xxrgo), whose [lazer fork](https://github.com/xxrgo/lazer-input-and-audio) gave me the ideas for two patches: drawing the cursor at its newest position, and judging a tap with the current song time.

This project is not affiliated with osu! or ppy.
