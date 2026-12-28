# Fixes with a measured gain

Each fix here was tried on a real computer, and measured before and after.

| Fix | What was measured | Before | After | Computer |
|---|---|---|---|---|
| [A compositor that draws late](#a-compositor-that-draws-late) | a finished frame waits for the screen | 18.3 ms | 1.65 ms | desktop PC at 60 Hz |
| [Keep the GPU awake](#keep-the-gpu-awake) | from the game update to the screen | 7.3 ms | 5.2 ms | laptop |
| [Keep the GPU clocks up](#keep-the-gpu-clocks-up) | the GPU draws a frame | 3.2 ms | 1.6 to 1.8 ms | desktop PC, AMD GPU |
| [Keep the GPU clocks up](#keep-the-gpu-clocks-up) | late frames with JIT VSync | 2,096 of 27,874 | 34 of 36,254 | desktop PC, NVIDIA card |
| [Use the GPU that has the display](#use-the-gpu-that-has-the-display) | how early the compositor has to start | 2.6 to 3 ms | 1.15 to 1.3 ms | desktop PC |
| [Plug in the charger](#plug-in-the-charger) | from the game update to the screen | 7.58 ms | 6.65 ms | laptop |
| [Turn off Wi-Fi power saving](#turn-off-wi-fi-power-saving) | crackles | 24 in 7 minutes | 1 in 2 minutes | laptop |

The laptop has a 45 Hz display, and the desktop PC a 180 Hz one ([both in detail](low-frame-rate.md#tested-hardware)).
On your computer, the numbers will differ.
The [doctor](stutter.md) tells you if the AMD clocks, the wrong GPU, the battery or Wi-Fi power saving apply to it, and also finds causes that are not measured yet.
It does not check the clocks of NVIDIA cards.
The [live view](live-latency-breakdown.md) tells you if the GPU turns itself off.

[Back to the wiki](../README.md)

## A compositor that draws late

The compositor, the program that draws the desktop, can let a finished frame wait for a full refresh.
The [patched niri](patched-niri.md) draws just before the refresh instead.

This was measured with lazer at about 700 fps, without just-in-time VSync, and only this setting of niri was changed. <!-- 2026-12-27, desktop PC, 60 Hz with VRR, patched lazer with pacing off at 662 and 705 fps, max-render-time 0 and on, menus included, niri ec401b7d, osu-framework d69bce4a77, osu a7930c422a -->
At 180 Hz, a refresh is shorter, so the gain is smaller: about 4 ms (calculated).
On GNOME and KDE, it is also smaller (not measured), because they already draw late.

## Keep the GPU awake

The AMD GPU of the laptop turned itself off after each frame, and needed about 1.2 ms longer for the next one.
The [live view](live-latency-breakdown.md) tells you when your GPU does that, and prints this command with the right `DEVICE`:

```console
printf '\0\0\0\0' | sudo tee /sys/kernel/debug/dri/DEVICE/amdgpu_gfxoff
```

It costs battery until you reboot.
With Secure Boot, Linux may refuse it.

## Keep the GPU clocks up

With [JIT VSync](low-frame-rate.md), the GPU rests between the frames.
The AMD GPU of the desktop PC then lowered its clocks, and took about twice as long for each frame.
Without JIT VSync, the GPU is busy enough to keep them up.

**AMD:** this sets the GPU to high clocks.
Afterwards, run it again with `auto`, or reboot:

```console
echo high | sudo tee /sys/class/drm/card*/device/power_dpm_force_performance_level
```

**NVIDIA:** with the display on the RTX 5050 of the desktop PC, JIT VSync at 180 Hz had 2,096 late frames in 27,874 refreshes, and 34 in 36,254 with fixed clocks. <!-- 2026-12-28, HDMI, no VRR, driver 620.85.02, patched niri 075e77b8, osu a7930c422a, 12:35 and 12:44 (3:42 minutes). The first count includes frames that were only reported late: 822 were 0.4 ms or more late with the next one on time, 66 skipped a whole refresh. -->
Some of the 2,096 were probably only reported late by the driver, and not late on the screen.
The GPU took 1.22 ms for a frame before (slowest 1 %: 5.07), and 0.21 ms after (0.93).
The likely cause is that the card lowers its clocks between the frames, but the clocks were not recorded.

This keeps the clocks between 2000 and 3000 MHz, which fits the RTX 5050:

```console
sudo nvidia-smi -lgc 2000,3000
```

For another card, [list the clocks that it supports](https://developer.nvidia.com/blog/advanced-api-performance-setstablepowerstate), and take a range in the upper part (only the range above was tried):

```console
nvidia-smi --query-supported-clocks=graphics --format=csv
```

It uses more power, until you reboot or run `sudo nvidia-smi -rgc`.
With [tearing](patched-niri.md#tearing) at 1000 fps, the card did not need it.

## Use the GPU that has the display

The desktop PC has two GPUs.
Lazer picked the NVIDIA card on its own, but the display was connected to the other GPU, so each frame had to be copied.

Start lazer without `prime-run`, `nvidia-offload` or `DRI_PRIME`, and run the doctor while it is open: it warns if the wrong GPU is in use.
With JIT VSync, [an integrated GPU is enough](low-frame-rate.md#an-integrated-gpu-is-enough).

**On a laptop with two GPUs,** the built-in screen is mostly connected to the integrated GPU.
If that one is too slow for lazer, look in the BIOS for a switch that connects the screen to the graphics card.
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
