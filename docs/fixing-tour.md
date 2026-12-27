# Latency/stutter fixing tour

**Goal: no stutter at all in osu!lazer ("lazer") on Linux, and low latency.**
Almost all stutter is fixable in software, even on old potato laptops.
Go step by step, and stop when the game feels good. [Back to the wiki](../README.md)

## Level 1: quick

This section works on any distro and for stable/winello.

1. **[Run the doctor](stutter.md#run-the-doctor) while the game is open.**
   It shows which settings of your system can slow the game down.
   Fix what you can of the `warn` entries, then play a map.
2. **Go through [what you can fix today](fixes.md).**
   It has what the doctor cannot see, such as the frame limiter of lazer, and desktops that add input lag.

If lazer still stutters or feels late, go on with level 2.
For stable/winello, the tour ends here.

## Level 2: medium

The steps from here on use [Nix](launcher.md#1-install-nix).
You still play the official lazer, so your scores count.

3. **Get your [hit sounds sooner](audio-latency.md)** with exclusive ALSA.
   If only the picture stutters, skip this step.
   If the sound crackles afterwards, use a bigger buffer.
4. **Play with the [live view](live-latency-breakdown.md)** on your normal desktop.
   It shows if the sound cuts out, if the clocks are low, and if the CPU or the GPU gets too hot.
   Fix that first.
   It cannot show late frames here, that starts with step 5.
5. **Play in the [patched compositor](compositor.md)** (`#tty`), again with the live view.
   This has the lowest input lag that you can get with scores.
   - If the stutter is gone, it probably came from your desktop, so you can keep playing here.
   - If not, the live view shows which frames came late, and level 3 helps to find out why.

## Level 3: advanced

This is deep debugging.
The patched lazer has no scores and no pp, so use it to find the cause, then go back to the official one.

6. **Play the [patched lazer](patches.md#lazer) in the patched compositor,** with the live view.
   It now names the cause of each late frame, and usually the reason next to it:
   - **Your system:** "Waited for CPU", "Niri too slow", or a CPU or GPU that is "too slow" because of a low clock or a setting.
     The fix is probably in [less stutter](fixes.md#less-stutter).
   - **Too heavy for your PC:** "CPU too slow" or "GPU too slow" for most frames, although the clocks are high.
     A lower refresh rate gives each frame more time, and with the patched lazer, [the latency stays low](low-frame-rate.md).
   - **The game:** "Memory cleanup", or "CPU too slow" with "just a heavy frame" now and then.
     No known setting helps.
   - **It depends:** for "Just too late", "Freeze" and "Blocked", the reason next to it is the only hint.
     For "Unknown" and "Display late", go on with step 7.
7. **[Trace](stutter.md#trace-what-is-left) what is left,** which needs root:
   - **"Unknown" or "Display late":** `--watch` shows which frames missed their refresh on the way to the display.
   - **The sound cuts out:** `--watch-sound` tells what held it up, if you use exclusive ALSA from step 3.

The tour ends here.
If a trace names a program, close it while you play.
If it points to a driver or the compositor, no setting may help, so keep the setup that felt best.
