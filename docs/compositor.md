# The patched compositor (niri)

Your desktop can hold back each frame of osu!lazer ("lazer" below) for almost a full refresh.
This one does not, which saves about 15 ms of input lag at 60 Hz (estimate), or 4 ms at 180 Hz (calculated).
On GNOME and KDE, the gain is smaller (not measured).
It works with the official lazer too, so your scores count.
Everything else has less input lag too: other games, and even moving the mouse around on the desktop.

It is a patched [niri](https://github.com/niri-wm/niri), a compositor (the program that draws the desktop).
It [draws just before each refresh](patches.md#niri), and tells the patched lazer when a frame has to be ready.

You can try it next to your desktop, without installing anything.
It is also stable enough to be your everyday desktop ([setup below](#use-it-as-your-desktop)).

[Back to the wiki](../README.md)

## Start it

You need [Nix with flakes](launcher.md#1-install-nix) first.
The compositor starts from a TTY, a text screen outside your desktop.
You cannot paste there, so keep this page open on a phone.

1. Press Ctrl+Alt+F3.
   A black screen with text asks for your login.
   If not, try F4, F5 or F6 instead of F3.
2. Type your user name and press Enter, and then the same with your password.
   The password stays invisible while you type.
3. Run this command:

   ```console
   nix run github:rszyma/osu-perf#tty
   ```

   The first start takes some minutes, because it compiles the compositor.
   Then the menu of the launcher fills the screen.
4. [Pick a build of lazer](launcher.md#3-pick-a-build-of-lazer-and-play), go to "Launch", and press Enter.

> [!WARNING]
> The patched lazer has no scores and no pp.
> To get them, pick an official build in step 4.

To go back to your desktop, close lazer and press Ctrl+Alt+F2 (on some systems F1 or F7).

## If something goes wrong

- **The download fails:** run the command again.
- **"experimental Nix feature ... is disabled":** [turn on flakes](launcher.md#1-install-nix).
- **The screen stays black:** press Ctrl+Alt+F2 to go back.
  The end of `~/.local/state/osu-perf-launcher/niri.log` can show the reason.
- **Ctrl+Alt+F2 shows a login screen, not your desktop:** try F1 or F7.

## Shortcuts in the compositor

Super is the Windows key.
The menu of the launcher shows these too:

| Shortcut | Action |
|---|---|
| Super+Enter | open a terminal |
| Alt+Tab | switch between lazer, the launcher and the terminal |
| Super+Shift+E | quit the compositor and everything in it, after you confirm |
| Super+Shift+/ | show all shortcuts |

"Launch with live view" in the menu [shows late frames](live-latency-breakdown.md) while you play.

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
    focus-at-startup // lazer opens on this monitor
}
```

If you have more monitors, add them too, or they may not run at their highest refresh rate.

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
