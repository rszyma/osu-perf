# What you can fix today

These settings give osu!lazer ("lazer" below) on Linux less input lag, sooner hit sounds and less stutter, without any patch to the game.
This page is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer.

**Run [the doctor](stutter.md#run-the-doctor) first.**
It is one script, changes nothing, and finds most of the problems below by itself.

In the tables, ✔ below "Stable" means that the setting is outside of the game, so it should also apply to stable/winello.
We measured only with lazer.

## Less input lag

The largest gain comes first:

| Fix | What you get | Source | Stable |
|---|---|---|---|
| Use a [compositor that draws late](#which-compositors-draw-late) | up to 15 ms less at 60 Hz, 4 ms at 180 Hz | 4 ms measured, 15 ms estimate | ✔ |
| Do not use the VSync of the official lazer, and let it make as many frames as it can: Settings > Graphics > Renderer > Frame limiter: Unlimited | the picture is newer. At 45 Hz, the limiter "8x refresh rate" stops at 360 fps | measured | |
| Run the game on [the GPU that has the display](#use-the-gpu-that-has-the-display) | more than 1 ms, if it runs on the other one now | measured on one PC | ✔ |
| Plug the laptop in | about 0.9 ms | measured on one laptop at 45 Hz | ✔ |
| Plug the keyboard, the mouse and the USB sound card directly into the computer, not into a hub or dock | up to about 1 ms, if the hub makes the device slower | estimate | ✔ |

### Which compositors draw late

The compositor is the program that draws the desktop.
If it draws right after a refresh, the picture of the game waits almost a full refresh before you see it.
Many compositors draw just before the refresh already:

| Compositor | Draws late |
|---|---|
| GNOME (Mutter) | [yes, by itself](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/1762) |
| KDE Plasma (KWin) | [yes, by itself](https://planet.kde.org/xavers-blog-2024-06-24-fixing-kwins-performance-on-old-hardware), and earlier when its render times vary |
| Sway | only if you set [`max_render_time`](https://man.archlinux.org/man/sway-output.5) |
| Hyprland | no |
| niri | no, but the [patched niri](compositor.md) does. You can start it next to your desktop, without installing it |

The 15 ms are the gain over a compositor that does not draw late, so on GNOME and KDE you gain less.
We did not measure lazer there.

### Use the GPU that has the display

If lazer runs on one GPU and the display is connected to the other, each frame has to be copied between them.
The compositor then has to start each frame earlier, which adds as much latency.
Measured on the test desktop PC at 180 Hz, with the display on the integrated GPU:

| Lazer runs on | Work of the compositor per frame | It starts before the refresh by |
|---|---|---|
| the NVIDIA card (each frame is copied and composited) | about 1.65 ms | 2.6 to 3 ms |
| the integrated GPU (shown directly) | 0.03 to 0.2 ms | 1.15 to 1.3 ms |

An integrated GPU, the one inside the CPU, is [enough for lazer with frame pacing](low-frame-rate.md#an-integrated-gpu-is-enough).

### What does not help

- **Vulkan** does not make lazer faster by itself.
  [Why](low-frame-rate.md#why-opengl-and-not-vulkan)
- **A real-time or patched kernel** is not needed.
  All results here come from the stock kernel of NixOS.

## Sooner hit sounds, without crackling

| Fix | What you get | Source | Stable |
|---|---|---|---|
| [Exclusive ALSA](audio-latency.md): lazer plays straight to the sound card, without the sound server of the desktop | hit sounds up to 20 ms sooner | estimate from the size of the buffers | osu-winello has [its own patches](https://github.com/NelloKudo/osu-winello#features) for this |
| Turn off Wi-Fi power saving while you play, if you have a Realtek card with the driver rtw88 | on the test laptop, the sound cut out 24 times in 7 minutes before, and once in 2 minutes after | measured on one laptop | ✔ |
| Use a skin whose hit sounds do not start with silence | as much as the silence is long. The [live view](live-latency-breakdown.md) shows it | | ✔ |

If the sound crackles, `osu-perf doctor --watch-sound` can [find the reason](stutter.md#run-the-doctor).

## Less stutter

In our experience, almost all stutter comes from software, and can be fixed there.
The cause is a bug, or a default that does not fit games.
Often, a setting that fixes it already exists, but is off by default.

These are the ones that we found during this project:

| Where | What went wrong | Fix | Stable |
|---|---|---|---|
| Linux, CPU clocks | the CPU clocks up slowly for short bursts of work | a setting: the CPU governor | ✔ |
| GPU driver | the GPU clocks down between frames, so each frame takes longer | a setting: the power level | ✔ |
| GPU driver (some AMD integrated GPUs) | at 45 Hz, the GPU of the test laptop went to sleep between frames, and each frame took about 1.2 ms longer. The power level `high` does not prevent it | a debug switch of the driver (`amdgpu_gfxoff`), which needs root. The live view tells when the GPU sleeps | ✔ |
| Wi-Fi driver (rtw88) | with power saving on, it blocked a CPU for about 3.3 ms each time it woke the card. Frames can come late, and the sound can cut out | a setting: turn off Wi-Fi power saving while you play | ✔ |
| Linux, clock (TSC) | on 12 of 16 boots of the test laptop, the kernel measured the fast clock of the CPU wrongly and used a slow one. Each look at the time then took about a microsecond | kernel parameters, which depend on the computer | ✔ |
| Night light (gammastep, redshift) | reported by a player: it can stop direct scanout (the display reads the frames of the game without an extra copy), so the compositor draws each frame again | turn it off while you play | ✔ |
| gamemode | it can limit the game to a few CPU cores | a setting: `pin_cores=no` | ✔ |
| Two graphics cards | each frame was copied between them | run the game on [the GPU that has the display](#use-the-gpu-that-has-the-display) | ✔ |
| Compositor | it started too early, which adds latency, or too late, which drops frames | a patch and a setting in the [patched compositor](compositor.md) | ✔ |
| Graphics driver (Mesa) | it freed spare buffers too soon, and each new one could cost a frame | [a patch](patches.md#mesa): "Patched Mesa" in the launcher | |
| Lazer | garbage collections paused all threads for about 1 ms, about 3 times per second (measured in an automated test) | a setting of .NET and a patch, both in the [patched lazer](patches.md#lazer) | |
| Linux scheduler | on a busy CPU, lazer waits for other programs | a shorter time slice, which the patched lazer asks for | |

The doctor tells the exact command or option for most of them.

A computer that is too hot, or too slow for the game, also stutters.
Fewer frames are less work: on the test laptop, the GPU is busy about 4 % of the time at 45 fps, and about 84 % at 1000 fps.
This is [calculated from the time per frame](low-frame-rate.md#a-big-win-for-laptops-and-other-mobile-devices), and we did not measure the heat yet.
Without [frame pacing](low-frame-rate.md), fewer frames also mean more input lag.
