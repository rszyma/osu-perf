# Latency/stutter fixing tour

**Goal: no stutter at all in osu!lazer ("lazer") on Linux, and low latency.**
Almost all stutter is fixable in software, even on old potato laptops.
Go step by step, and stop when the game feels good. [Back to the wiki](../README.md)

## Level 1: quick

This section works on any distro and for stable/winello.

1. **[Run the doctor](stutter.md#run-the-doctor)** while the game is open, and fix what it warns about.
2. **Go through [what you can fix today](fixes.md).**
   It also has what the doctor cannot see, such as the frame limiter of lazer.

For stable/winello, the tour ends here.

## Level 2: medium

You need [Nix with flakes](launcher.md#1-install-nix) from here on.
Your scores still count.

3. **Get your [hit sounds sooner](audio-latency.md)** with exclusive ALSA.
   Skip this if only the picture stutters.
4. **Play with the [live view](live-latency-breakdown.md)** on your desktop.
   It shows if the sound cuts out, and if the CPU or the GPU is too hot or clocks down.
5. **Play in the [patched compositor](compositor.md)** (`#tty`), again with the live view.
   Now it also shows late frames.
   If the stutter is gone, it probably came from your desktop, so you can keep playing here.

## Level 3: advanced

The patched lazer has no scores and no pp, so use it only to find the cause.

6. **Play the patched lazer in the patched compositor.**
   The live view then names [the cause of each late frame](live-latency-breakdown.md#the-causes):
   - **Your system:** another program used the CPU, or the clocks are low.
   - **Your PC is too slow:** most frames take too long, although the clocks are high.
   - **The game:** memory cleanup, or a heavy frame now and then.
7. **[Trace](stutter.md#live-view-and-traces) the rest:** `--watch` for the picture, `--watch-sound` for the sound.
