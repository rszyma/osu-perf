# Latency/stutter fixing tour

**Goal: no stutter at all in osu!lazer ("lazer") on Linux, and low latency.**
Almost all stutter is fixable in software, even on old potato laptops.

Stop at any level once the game feels good. [Back to the wiki](../README.md)

## Level 1: quick

This section works on any distro and for stable/winello.

1. **[Run the doctor](stutter.md#run-the-doctor)** while the game runs, and fix what it warns about.
2. **Go through [what you can fix today](fixes.md).**
   It also has what the doctor cannot see, such as the frame limiter of lazer, and which desktops add input lag.

## Level 2: medium

From here on, you need [Nix](launcher.md#1-install-nix), and it is only for lazer.
Your scores still count.

3. **Get your [hit sounds sooner](audio-latency.md)** with exclusive ALSA.
   If the sound crackles, use a bigger buffer.
4. **Play with the [live view](live-latency-breakdown.md)** on your normal desktop.
   It shows if the sound cuts out, if the clocks are low, and if the CPU or the GPU gets too hot.
5. **Play the official lazer in the [patched compositor](compositor.md)** (`#tty`), with the live view.
   This has the lowest input lag that you can get with scores.
   If a stutter is gone there, it probably came from your desktop.
   If not, the live view shows which frames came late.

## Level 3: advanced

This is deep debugging, and the patched lazer has no scores.

6. **Play the [patched lazer](patches.md#lazer) in the patched compositor.**
   Now you get the waterfall, with each step of a late frame:
   - Something else used the CPU, or a driver was slow: it is your system.
   - The CPU or the GPU needs too long for most frames, although their clocks are high: the game is too heavy for your PC.
   - .NET paused the game, or only a few frames were heavy: it is the game.
7. **Trace what is left** with the [traces of the doctor](stutter.md#run-the-doctor), which need root:
   `--watch-sound` if the sound still cuts out, and `--watch` if the live view says "unknown" or that the display was late.
