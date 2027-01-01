# Fixes with a measured gain

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| ✅ | ✅ |

Each fix here was tried on a real computer with osu!lazer, and measured before and after.

| Fix | What was measured | Before | After | Computer |
|---|---|---|---|---|
| [Tearing](latency.md#tearing) | time until visible, compared with JIT VSync (partly calculated) | 27.0 ms | 14.2 ms, until the CPU slows down | laptop |
| [Tearing](latency.md#tearing) | the same, at about 700 fps | 8.3 ms | 7.0 ms | desktop PC at 180 Hz, AMD GPU |
| [Adaptive VSync](latency.md#adaptive-vsync) | how much later a late frame comes with JIT VSync | 22.2 ms | typically 0.0 ms, at worst 5.1 ms | laptop |
| [A compositor that draws late](#a-compositor-that-draws-late) | a finished frame waits for the screen | 18.3 ms | 1.65 ms | desktop PC at 60 Hz |
| [Keep the GPU awake](#keep-the-gpu-awake) | from the game update to the screen | 7.3 ms | 5.2 ms | laptop |
| [Keep the GPU clocks up](#keep-the-gpu-clocks-up) | the GPU draws a frame | 3.2 ms | 1.6 to 1.8 ms | desktop PC, AMD GPU |
| [Keep the GPU clocks up](#keep-the-gpu-clocks-up) | late frames with JIT VSync | 2,096 of 27,874 | 34 of 36,254 | desktop PC, NVIDIA card |
| [Turn off the statistics of the NVIDIA driver](#turn-off-the-statistics-of-the-nvidia-driver) | the longest pause of the driver | 1.6 to 1.8 ms, every 341st frame | no regular pauses | desktop PC, NVIDIA card |
| [Use the GPU that has the display](#use-the-gpu-that-has-the-display) | how early the compositor has to start | 2.6 to 3 ms | 1.15 to 1.3 ms | desktop PC |
| [Plug in the charger](#plug-in-the-charger) | from the game update to the screen | 7.58 ms | 6.65 ms | laptop |
| [Turn off Wi-Fi power saving](#turn-off-wi-fi-power-saving) | crackles | 24 in 7 minutes | 1 in 2 minutes | laptop |

"From the game update to the screen" is only a part of the latency, and from different versions of the patches. So look at the gain, and do not compare the rows.
The laptop ran at 45 Hz, and the desktop PC at 180 Hz where nothing else is said ([both in detail](measurements.md#tested-hardware)).
On your computer, the numbers will differ.
The [doctor](doctor.md) tells you which of them apply to it, except the clocks of NVIDIA cards.
The [live view](live-view.md#the-gpu-sleeps) tells you if the GPU turns itself off.

## A compositor that draws late

This helps when you play without [tearing](latency.md#tearing).
The compositor, the program that draws the desktop, can let a finished frame wait for a full refresh.
The [patched niri](patched-niri.md) draws just before the refresh instead.

This was measured with lazer at about 700 fps, and only this setting of niri was changed. <!-- 2026-12-27, desktop PC, 60 Hz with VRR, patched lazer with pacing off at 662 and 705 fps, max-render-time 0 and on, menus included, niri ec401b7d, osu-framework d69bce4a77, osu a7930c422a -->
The measurement ran at 60 Hz.
At 180 Hz, the gain is about 4 ms (calculated).
On GNOME and KDE, it is smaller (not measured), because they already draw late.

## Keep the GPU awake

The AMD GPU of the laptop turned itself off after each frame, and needed about 1.2 ms longer for the next one.
The [live view](live-view.md#the-gpu-sleeps) tells you when your GPU does that, and prints this command with the right `DEVICE`:

```console
printf '\0\0\0\0' | sudo tee /sys/kernel/debug/dri/DEVICE/amdgpu_gfxoff
```

It costs battery until you reboot.
With Secure Boot, Linux may refuse it.

## Keep the GPU clocks up

With [JIT VSync](latency.md#jit-vsync), the GPU rests between the frames.
The AMD GPU of the desktop PC then lowered its clocks, and took about twice as long for each frame.
With tearing, the GPU is busy enough to keep them up.

**AMD:** this sets the GPU to high clocks.
Afterwards, run it again with `auto`, or reboot:

```console
echo high | sudo tee /sys/class/drm/card*/device/power_dpm_force_performance_level
```

**NVIDIA:** on the RTX 5050, JIT VSync at 180 Hz had many late frames, and few with fixed clocks. <!-- 2026-12-28, HDMI, no VRR, driver 620.85.02, patched niri 075e77b8, osu a7930c422a, 12:35 and 12:44 (3:42 minutes). The first count includes frames that were only reported late: 822 were 0.4 ms or more late with the next one on time, 66 skipped a whole refresh. The clocks were not recorded. GPU per frame: 1.22 ms (slowest 1 %: 5.07) before, 0.21 (0.93) after. -->
Some of the late ones were probably only reported late by the driver.

This keeps the clocks between 2000 and 3000 MHz, which fits the RTX 5050:

```console
sudo nvidia-smi -lgc 2000,3000
```

For another card, [list the clocks that it supports](https://developer.nvidia.com/blog/advanced-api-performance-setstablepowerstate), and take a range in the upper part (only the range above was tried):

```console
nvidia-smi --query-supported-clocks=graphics --format=csv
```

It uses more power, until you reboot or run `sudo nvidia-smi -rgc`.
With [tearing](latency.md#tearing) at 1000 fps, the card did not need it.

## Turn off the statistics of the NVIDIA driver

NVIDIA's driver for Linux can stop lazer for about 1.6 ms, every 0.3 seconds at 1000 fps. <!-- 2026-12-28, RTX 5050, driver 620.85.02. In the game: bpftrace on eglSwapBuffers, 32 swaps of 1.63 to 1.93 ms in 20 s, 340 or 341 swaps apart. Test program without a window: 0 of 18,000 rounds over 0.8 ms without the statistics, before 17 of 18,000. -->

**With the launcher:** nothing to do, "NVIDIA stutter fix" is on by default, for each build of lazer.

**Without it:** add `__GL_4718a5=0` before the command of lazer.
Other games that use OpenGL can have the same pause, so you can also try it in the launch options of Steam:

```console
__GL_4718a5=0 %command%
```

**Why it helps:** the driver keeps a list of how long the GPU worked on each batch of work, and goes through all 1024 entries at once when it is full.
The patched lazer sends 3 batches per frame, so that hit every 341st frame.
With the setting, 24 of 818,138 frames took over 0.8 ms in the driver, and about 2,400 are expected without it. <!-- 2026-12-28 15:15 to 15:32, tearing, RTX 5050, driver 620.85.02, from the GPU to niri. The 2,400 are calculated: one per 341 frames. The 24 have no regular distance, and most came while the PC was busy with builds. -->

This was tested with one card (RTX 5050) and one driver (620.85.02).
NVIDIA does not document the setting, so a new driver can change it.

## Use the GPU that has the display

The desktop PC has an iGPU and a dGPU.
Lazer picked the NVIDIA card on its own, but the display was connected to the other GPU, so each frame had to be copied.

Start lazer without `prime-run`, `nvidia-offload` or `DRI_PRIME`, and run the doctor while it is open: it warns if the wrong GPU is in use.
With [JIT VSync](latency.md#jit-vsync), an iGPU is enough.

**On a laptop with two GPUs,** the built-in screen is mostly connected to the iGPU.
If that one is too slow for lazer, look in the BIOS for a switch that connects the screen to the dGPU.
It is called MUX, GPU mode or discrete graphics, and not every laptop has one.
A player with an Acer Predator PT14-51 (Intel and NVIDIA) reported that it removed the extra lag (not measured).

## Plug in the charger

On battery, the CPU of the laptop ran at 1.9 to 2.4 GHz, and with the charger at 2.7 to 4 GHz, both with the "performance" governor.
The GPU was equally fast.
The session with the charger was short, 33 seconds of a map.

## Turn off Wi-Fi power saving

The Realtek card of the laptop (driver rtw88) blocks a CPU for about 3.3 ms each time it wakes up.
With a sound buffer of 1.45 ms, that is long enough to cut the sound.

Replace `NAME` with the name of your Wi-Fi device, which the doctor prints.
This lasts until you reboot or reconnect, and the Wi-Fi uses more battery:

```console
sudo iw dev NAME set power_save off
```

On NixOS, `networking.networkmanager.wifi.powersave = false;` keeps it off.
