# What you can fix today

These settings give osu!lazer on Linux less input lag, sooner hit sounds and less stutter.
Your scores still count.

[Back to the wiki](../README.md)

**Run [the doctor](stutter.md#run-the-doctor) first,** which finds most of these problems.
Or jump to [input lag](#less-input-lag), [sound](#sooner-hit-sounds-without-crackling) or [stutter](#less-stutter).

**For stable/winello,** all of this should help too, except what says "only lazer".
The gains are measured only with lazer.

A reboot undoes the `sudo` commands, except the file for NetworkManager.

## Less input lag

| Fix | You gain | Source |
|---|---|---|
| [A compositor that draws late](#which-compositors-draw-late) | up to 15 ms at 60 Hz, 4 ms at 180 Hz | 15 ms estimate, 4 ms calculated |
| Or [tearing](#tearing), which does not wait at all | the most, but with a visible line in the picture | not measured |
| [The GPU that has the display](#use-the-gpu-that-has-the-display) | more than 1 ms | measured on one PC |
| Plug in the charger of a laptop | about 0.9 ms | measured on one laptop at 45 Hz |
| Plug the keyboard and the tablet or mouse into the computer, not into a USB 2.0 hub | up to 0.4 ms | estimate |
| [Frame limiter on "Unlimited"](#set-the-frame-limiter-to-unlimited) (only lazer) | less lag with more fps | gain not measured |

### Which compositors draw late

The compositor is the program that draws the desktop.
If it draws right after a refresh, the picture of the game waits almost a full refresh before you see it.
A compositor that draws just before the refresh removes most of that wait:

| Compositor | Draws late |
|---|---|
| GNOME (Mutter) | [yes, by itself](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/1762) |
| KDE Plasma (KWin) | [yes, by itself](https://zamundaaa.github.io/wayland/2024/06/25/fixing-kwin-perf-on-old-hardware.html), but earlier when its render times vary |
| Sway | only with [`max_render_time`](https://man.archlinux.org/man/sway-output.5) |
| Hyprland | no |
| niri | no, only the [patched niri](patched-niri.md) |

**On GNOME and KDE,** you gain less than 15 ms from another compositor, and lazer is not measured there.

**On Sway,** `swaymsg -t get_outputs` shows the name of your display, such as `HDMI-A-1`.
Add this line, with that name, to `~/.config/sway/config`, and run `swaymsg reload`.
Start with 1 (milliseconds), and raise it if frames drop:

```
output HDMI-A-1 max_render_time 1
```

**On any desktop,** you can start the [patched niri](patched-niri.md) next to it, without installing it.

For stable, the osu-winello wiki has [settings for each desktop](https://github.com/NelloKudo/osu-winello/wiki/Optimizing:-osu!-performance), such as tearing.

### Tearing

With tearing, a frame does not wait for the refresh at all: it replaces the old one while the display is still showing it.
At a very high frame rate, that should save the most input lag, but you can see a horizontal line where the two frames meet.

**First try better VSync, and then tearing.**
The [patched niri](patched-niri.md) gets a good part of the way there (calculated), with a clean picture.
With [frame pacing](low-frame-rate.md) in the patched lazer, it does not even need a high frame rate.

Tearing is the last resort, and makes the most sense in osu!standard, where the cursor follows your hand.
In mania, taiko and catch, better stay with VSync: you read the notes ahead, so smooth scrolling helps more than a few ms.

It only works in fullscreen, and depends on the desktop (from their docs and code, not tried with lazer yet):

- **KDE:** allowed by default, but only for games that ask for it.
  For others, force "Allow tearing" in a window rule.
- **Hyprland:** turn on `allow_tearing`, and [add an `immediate` rule](https://wiki.hypr.land/configuring/extra/tearing/) for the game.
- **Sway:** set [`allow_tearing`](https://man.archlinux.org/man/sway-output.5) for the display and for the window, and turn `max_render_time` off.
- **GNOME and niri:** not possible, also not in the patched niri.

### Use the GPU that has the display

This is for computers with two GPUs.
If the game runs on one and the display is connected to the other, each frame has to be copied between them.

1. Start the game without `prime-run`, `nvidia-offload` or `DRI_PRIME`.
2. **Only lazer, on Wayland:** if it still picks the NVIDIA card, and the display is on an AMD or Intel GPU, try this once (not tested).
   Put your own command for lazer at the end, and on NixOS, write `/run/opengl-driver/share` instead of `/usr/share`:

   ```console
   __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json ./osu.AppImage
   ```

3. If the GPU with the display is too slow for the game, plug the display into the other one.
   For lazer with frame pacing, [an integrated GPU is enough](low-frame-rate.md#an-integrated-gpu-is-enough).

With the copy, the compositor has to start each frame earlier: 2.6 to 3 ms before the refresh, not 1.15 to 1.3 ms (measured on the test desktop PC at 180 Hz).

### Set the frame limiter to Unlimited

In the official lazer, more frames mean that a newer picture is ready when the display needs one.
Open Settings > Graphics > Renderer > Frame limiter, and pick "Unlimited", not "VSync".
On a slow display, "8x refresh rate" is not enough either: at 45 Hz, it stops at 360 fps (measured).

This keeps the GPU busy.
If the computer gets too hot, [frame pacing](low-frame-rate.md) in the patched lazer gets low latency from few frames.

### What does not help

- **Vulkan** probably does not lower the input lag. [Why](low-frame-rate.md#why-opengl-and-not-vulkan)
- **A real-time or patched kernel** is not needed. All results here come from the stock kernel of NixOS.

## Sooner hit sounds, without crackling

| Fix | You gain | Source |
|---|---|---|
| [Exclusive ALSA](audio-latency.md) (only lazer) | up to 20 ms | estimate from the size of the buffers |
| Plug a USB sound card into the computer, if a hub or dock slows it down | about 1 ms | estimate |
| A skin whose hit sounds do not start with silence | the length of the silence | shown by the [live view](live-latency-breakdown.md), but only with the patched lazer |
| [Wi-Fi power saving off](#turn-off-wi-fi-power-saving) | less crackling | measured on one laptop |

For stable, osu-winello has [its own patches](https://github.com/NelloKudo/osu-winello#features) for low sound latency.

If it still crackles, [follow these steps](audio-latency.md#if-it-crackles).

### Turn off Wi-Fi power saving

This is for Realtek cards with the driver rtw88.
Each time the driver wakes the card, it blocks a CPU for about 3.3 ms, so the sound can cut out, and frames can come late.
On the test laptop, the sound cut out 24 times in 7 minutes with power saving, and once in 2 minutes without.

To try it, replace `NAME` with the name of your Wi-Fi device, which the doctor prints.
You may have to install the package `iw` first.
This turns it off until the next reboot, reconnect or `power_save on`:

```console
sudo iw dev NAME set power_save off
```

To keep it off with NetworkManager, write this file and reboot (to undo it, delete the file and reboot).
This is not tested on every distro:

```console
printf '[connection]\nwifi.powersave=2\n' | sudo tee /etc/NetworkManager/conf.d/zz-wifi-powersave-off.conf
```

On NixOS, set `networking.networkmanager.wifi.powersave = false;` instead.
The Wi-Fi then uses more battery.

## Less stutter

Almost all stutter comes from software, and can be fixed there.
These causes are known so far:

| Cause | Who has it | Found by |
|---|---|---|
| [The CPU clocks up too slowly](#keep-the-cpu-clocks-up) | systems without the "performance" governor | doctor |
| [The GPU clocks down between frames](#keep-the-gpu-awake) | AMD GPUs | doctor |
| [The computer is too hot](#keep-it-cool) | any computer | doctor |
| [Gamemode slows the game down](#let-gamemode-use-all-cores) | some systems with gamemode | doctor |
| [Frames are copied between two GPUs](#use-the-gpu-that-has-the-display) | computers with two GPUs | doctor |
| [The night light changes the screen](#pause-the-night-light) | gammastep and redshift | doctor |
| [Wi-Fi blocks a CPU](#turn-off-wi-fi-power-saving) | Realtek cards with rtw88 | doctor |
| [The GPU sleeps between frames](#keep-the-gpu-awake) | the AMD integrated GPU of the test laptop, maybe others | live view |
| [Linux uses a slow clock](#check-the-clock-of-linux) | some computers, on some boots | doctor |

### Keep the CPU clocks up

A game needs the CPU in short bursts, but Linux often raises its clock too slowly for them.
The governor "performance" keeps it high.
The first command shows the old one, to set it again later (or reboot):

```console
cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor
echo performance | sudo tee /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor
```

[Gamemode](https://github.com/FeralInteractive/gamemode) normally does the same only while you play, if you start the game with `gamemoderun`.
Check [its settings](#let-gamemode-use-all-cores) too.

### Keep the GPU awake

When few frames are drawn, as with [frame pacing](low-frame-rate.md), the GPU rests between them.
An AMD GPU then lowers its clocks, and each frame took about twice as long on the test desktop PC (measured at 180 Hz).
Before you play, set its power level to `high`:

```console
echo high | sudo tee /sys/class/drm/card*/device/power_dpm_force_performance_level
```

Afterwards, run the same command with `auto`, so that the driver picks the clocks again.

**If the GPU still sleeps:** some AMD GPUs may turn off between frames, also at `high`.
The one of the test laptop did, and each frame took about 1.2 ms longer at 45 Hz.

The [live view](live-latency-breakdown.md) tells you when the GPU sleeps, and prints this command with the right `DEVICE`.
The command costs battery until you reboot, and with Secure Boot, Linux may refuse it:

```console
printf '\0\0\0\0' | sudo tee /sys/kernel/debug/dri/DEVICE/amdgpu_gfxoff
```

### Keep it cool

A computer that is too hot lowers its clocks, and then it stutters.
Check the fans, and that nothing blocks the air.

If the clocks are high and the computer is cool, but most frames still take too long, the game is too heavy for it.

### Let gamemode use all cores

By default, gamemode can limit the game to a few CPU cores.
With some Intel graphics, it also lowers the CPU clocks while you play.
The doctor warns about both.
Add this to `~/.config/gamemode.ini`, and start the game again:

```ini
[general]
igpu_desiredgov=performance

[cpu]
pin_cores=no
```

### Pause the night light

This is about gammastep and redshift, not about the night light of GNOME or KDE.
They set the colors of the screen again every 5 seconds, which makes the game stutter on some systems.

- **Gammastep:** `pkill -USR1 gammastep` pauses it, and the same command turns it on again.
- **Redshift:** stop it with `pkill redshift`, and start it again after you play.
- **On Wayland,** you can switch to wlsunset, which sets the colors only when they change.

### Check the clock of Linux

A game reads the time many times per frame.
Sometimes, Linux uses a slow clock for that, and not the fast one of the CPU (TSC).
This happened on many boots of the test laptop.

```console
cat /sys/devices/system/clocksource/clocksource0/current_clocksource
```

On a normal PC, this should print `tsc`.
If it prints something else, such as `hpet`, look for the reason with `journalctl -k | grep -i clocksource`.
The fix depends on the computer, so search the web for that message together with your model.

### What needs a patch

Some causes have no setting, such as a compositor that draws early, or the memory cleanup of lazer.
[What each patch does](patches.md) has the fixes for them.
