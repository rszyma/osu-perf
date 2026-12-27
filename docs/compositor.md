# The patched compositor (niri)

This is a patched [niri](https://github.com/niri-wm/niri), a compositor (the program that draws the desktop).
It lowers the input lag of everything: osu!lazer, other games, and even moving the mouse around on the desktop.
It saves up to about 15 ms at 60 Hz (estimate), or 4 ms at 180 Hz (calculated).
It also has a synergy with the patched lazer: together, they give you low input lag without high fps.

[Back to the wiki](../README.md)

## How it works

**It draws late.**
A compositor can hold back each finished frame for almost a full refresh.
The patched niri [draws just before each refresh](patches.md#niri) instead.
GNOME and KDE also draw late, so the gain is smaller there (not measured).

**The synergy: it tells the patched lazer when the next frame has to be ready.**
So lazer draws only one frame per refresh, just in time, and you get [low input lag without high fps](low-frame-rate.md).
On other desktops, the patched lazer has to learn the time from late frames.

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

## Graphics driver outside NixOS

Programs from Nix often have GPU problems on other distros, because they cannot use the graphics driver of your system.

- **AMD or Intel GPU:** nothing to do, the `#tty` mode downloads a driver that works with Nix (tested only in a virtual machine).
- **Only an NVIDIA card:** it needs the [NVIDIA setup of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md).
  This project has not tested the `#tty` mode with it yet.

## Use it as your desktop

This is the normal niri with a few changes, so you can use it as your everyday desktop, with all your programs and your own config.
The whole desktop then has less input lag: the mouse cursor, your programs and every game.

**On NixOS,** add the input to your `flake.nix`:

```nix
inputs.niri-low-latency.url = "github:rszyma/niri?ref=max-render-time+adaptive";
```

Then use it in your configuration, where `inputs` has to be in `specialArgs`:

```nix
programs.niri.enable = true;
programs.niri.package = inputs.niri-low-latency.packages.x86_64-linux.niri;
```

**On other distros,** build [the branch](https://github.com/rszyma/niri/tree/max-render-time%2Badaptive) in the same way as [the normal niri](https://github.com/niri-wm/niri/wiki/Getting-Started#building).

In both cases, turn on late drawing in `~/.config/niri/config.kdl`:

```kdl
debug {
    // Draw as late as the measured render times allow (default: 0, which is off).
    // Or a fixed time before the refresh in milliseconds, such as 3.
    max-render-time "adaptive"

    // "adaptive" starts this many milliseconds earlier, to be safe (default: 0.8).
    // Raise it if frames come late, lower it for less input lag.
    // max-render-time-headroom 0.8

    // The same while VRR is active (default: 0.2).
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
  At 180 Hz, that took a frame from 4.6 ms down to 3.9 ms, from the game update to the screen (patched lazer, measured on the test desktop PC).

```kdl
output "DP-1" {
    variable-refresh-rate
}
```
