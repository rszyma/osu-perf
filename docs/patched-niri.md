# The patched niri (compositor)

This is a patched [niri](https://github.com/niri-wm/niri), a compositor (the program that draws the desktop).
It lowers the input lag of everything: osu!lazer, other games, and even moving the cursor around on the desktop.
With lazer without just-in-time VSync, it saved [16.6 ms at 60 Hz](fixes.md#a-compositor-that-draws-late) (measured), and it is about 4 ms at 180 Hz (calculated).
It also has a synergy with the patched lazer: together, they give you low input lag without high fps.

[Back to the wiki](../README.md)

## How it works

**It draws late.**
A compositor can hold back each finished frame for almost a full refresh.
The patched niri [draws just before each refresh](patches.md#niri) instead.
GNOME and KDE also draw late, so the gain is smaller there (not measured).

This helps every game that does not time its own frames, also the official lazer, without any change to the game.

**The synergy: it tells the patched lazer when a frame has to be ready.**
The patched lazer draws only one frame per refresh, just in time, so you get [low input lag without high fps](low-frame-rate.md).
On other desktops, it can only find the limit by missing it.
At 60 Hz without VRR, 465 frames missed their refresh in 5 minutes without this help, and 21 with it. <!-- 2026-12-19, desktop PC, older versions of both patches, 289 s and 310 s, not known if the same maps. Median lead 1.33 ms without, 1.53 ms with it. -->
With VRR, a small miss should hardly be visible, because the display waits for the frame (not tested without this help).

**One day, every desktop could tell every game.**
A KDE developer has [proposed a Wayland standard](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/454) for it.
Here you can already play with it.

## Start it

These steps start it as an ephemeral **one-off**, next to your desktop.
For a permanent setup, see the steps in [Use it as your desktop](#use-it-as-your-desktop) below.

1. [Install Nix](launcher.md#1-install-nix), if you do not have it yet.
2. Open this page on your phone, because you cannot paste in the next steps.
3. Press Ctrl+Alt+F3.
   This opens a TTY, a black text screen outside your desktop, which asks for your login.
   If not, try F4, F5 or F6 instead of F3.
4. Type your user name and press Enter, and then the same with your password.
   The password stays invisible while you type.
5. Run this command:

   ```console
   nix run github:rszyma/osu-perf#tty
   ```

   The first start takes some minutes, because it compiles the compositor.
   Then the menu of the launcher fills the screen.
6. [Pick a build of lazer](launcher.md#3-pick-a-build-of-lazer-and-play), go to "Launch", and press Enter.

> [!WARNING]
> The patched lazer has no scores and no pp.
> To get them, pick an official build in step 6.

To go back to your desktop, close lazer and press Ctrl+Alt+F2 (on some systems F1 or F7).

## If something goes wrong

- **The download fails:** run the command again.
- **"experimental Nix feature ... is disabled":** [turn on flakes](launcher.md#1-install-nix).
- **The screen stays black:** press Ctrl+Alt+F2 to go back.
  The end of `~/.local/state/osu-perf-launcher/niri.log` can show the reason.
- **Ctrl+Alt+F2 shows a login screen, not your desktop:** try F1 or F7.

## Shortcuts in the compositor

| Shortcut | Action |
|---|---|
| Alt+Tab | switch windows |
| Super (Windows key)+Shift+E | quit the compositor (asks first) |
| Super+Shift+/ | show all shortcuts |

## Settings of the compositor

The `#tty` mode starts with these settings:

- Each monitor runs at its preferred resolution, with the highest refresh rate for it.
- With several monitors, lazer opens on the fastest one, and the others stay on.
- VRR (FreeSync, G-Sync) is on while a game is fullscreen, if the display supports it.
- Mouse acceleration, animations and gaps are off.
- The keyboard layout is the one of your system.

To change something, write [niri settings](https://github.com/niri-wm/niri/wiki/Configuration:-Introduction) into `~/.config/osu-perf/niri.kdl`.
For example, to set the monitor for lazer and its refresh rate, press Super+Enter, run `niri msg outputs`, and copy the name and the mode from there:

```kdl
output "DP-1" {
    mode "1920x1080@143.981"
    variable-refresh-rate on-demand=true // VRR, only in fullscreen
    focus-at-startup // lazer opens on this monitor
}
```

## Tearing

With tearing, a game shows each new frame at once, and you see lines where two frames meet.
On average, it was [1.3 ms faster than JIT VSync at 180 Hz, and 6.7 ms at 60 Hz](latency.md#tearing-vsync-off) (partly calculated).

It is off by default, and everything else on the desktop stays clean and is still drawn late.

- **In the `#tty` mode:** in the launcher, open "Graphics" and turn "Tearing" on.
- **In your own niri:** add this to `~/.config/niri/config.kdl`:

  ```kdl
  window-rule {
      match app-id="^osu!$"
      allow-tearing true
  }
  ```

With the patched lazer, just-in-time VSync can stay on: it pauses while lazer tears, so lazer draws as many frames as it can.
With just-in-time VSync off, or with the official lazer, set the frame limiter to "Unlimited" or "2x refresh rate" or more.
Lazer tears only in fullscreen, and only while nothing is above it, such as a notification.
It needs Linux 6.11 or later, and is tested on an AMD GPU and on an NVIDIA RTX 5050. <!-- NVIDIA: 2026-12-28, driver 620.85.02, 180 Hz over HDMI, desktop niri 075e77b8, 390,340 of 392,902 frames torn. -->
To see if it tears, open the doctor in the [live view](live-latency-breakdown.md) with `d` after a map: the line "Tearing" tells.

## Graphics driver outside NixOS

Programs from Nix often have GPU problems on other distros, because they cannot use the graphics driver of your system.

- **AMD or Intel GPU:** nothing to do, the `#tty` mode downloads a driver that works with Nix (tested only in a virtual machine).
- **Only an NVIDIA card:** it needs the [NVIDIA setup of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md).
  This project has not tested the `#tty` mode with it yet.

## Use it as your desktop

This is the normal niri with a few changes, so you can use it as your everyday desktop, with all your programs and your own config.
The whole desktop then has less input lag: the cursor, your programs and every game.

**On NixOS,** add the input to your `flake.nix`:

```nix
inputs.niri-low-latency.url = "github:rszyma/niri?ref=low-latency";
```

Then use it in your configuration, where `inputs` has to be in `specialArgs`:

```nix
programs.niri.enable = true;
programs.niri.package = inputs.niri-low-latency.packages.x86_64-linux.niri;
```

**On other distros,** build [the branch](https://github.com/rszyma/niri/tree/low-latency) in the same way as [the normal niri](https://github.com/niri-wm/niri/wiki/Getting-Started#building).

In both cases, turn on late drawing in `~/.config/niri/config.kdl`:

```kdl
debug {
    // Draw as late as the measured render times allow (default: 0, which is off).
    // Or a fixed time before the refresh in milliseconds, such as 3.
    max-render-time "adaptive"

    // "adaptive" starts this many milliseconds earlier, to be safe (default: 0.8).
    // Raise it if frames come late, lower it for less input lag.
    // max-render-time-headroom 0.8

    // The same while VRR can wait for a late frame (default: 0.2).
    // It is lower because the display waits for a late frame.
    // max-render-time-headroom-vrr 0.2
}
```

**VRR (FreeSync, G-Sync) is highly recommended,** if your display supports it:

- **It removes small stutters.**
  Drawing this late plays with fire: if "adaptive" guesses wrong, or you set the headroom too low, a frame misses its refresh.
  With VRR, the display waits a moment for it, and does not show the old one again.
- **It lowers the input lag even more.**
  Because a late frame costs so little, the patched niri draws even later.
  KDE, GNOME and Sway do not use VRR for that (from their source code, December 2026).
  In an earlier test at 180 Hz, that took a frame from 4.6 ms down to 3.9 ms, from the game update to the screen (patched lazer, measured on the AMD GPU of the test desktop PC).

```kdl
output "DP-1" {
    variable-refresh-rate
}
```

**If `niri msg outputs` says "Variable refresh rate: not supported"** on an NVIDIA card, it can be the HDMI port.
Many monitors offer only AMD's FreeSync there.
AMD GPUs use it, but NVIDIA cards need the VRR of HDMI 2.1.
This was seen with a Gigabyte G24F 2.

- **Over DisplayPort,** niri offers VRR with the same card and monitor, but it is not confirmed yet that it works.
  Look at the refresh rate counter in the menu of your monitor: with VRR, it changes while you play.
- **If the highest refresh rate is missing over DisplayPort,** look for an overclock setting in the menu of the monitor.
  The G24F 2 stops at 165 Hz without it, and reaches 180 Hz with it.
- **Do not use `mode custom=true` on an NVIDIA card.**
  The driver rejected it, and the screen stayed black.
