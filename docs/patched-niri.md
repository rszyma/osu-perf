# The patched niri (compositor)

This is a patched [niri](https://github.com/niri-wm/niri), a compositor (the program that draws the desktop).
It lowers the latency of osu!lazer and of every other game, and your scores count with the official lazer.

- **It can [tear](tearing.md),** which gives the lowest latency, and is best for osu!standard.
- **Without tearing, it draws late:** just before each refresh, not right after one.
  At 180 Hz, this shows a finished frame about 4 ms sooner (calculated, [measured at 60 Hz](fixes.md#a-compositor-that-draws-late)).
  GNOME and KDE also draw late, so the gain is smaller there (not measured).
- **It tells the patched lazer when a frame has to be ready,** for [just-in-time VSync](low-frame-rate.md).
  At 60 Hz without VRR, 21 frames missed their refresh in 5 minutes with this help, and 465 without. <!-- 2026-12-19, desktop PC, older versions of both patches, 289 s and 310 s, not known if the same maps. Median lead 1.33 ms without, 1.53 ms with it. -->

You can try it once next to your desktop, or [use it as your desktop](#use-it-as-your-desktop).

[Back to osu-perf-tools](../README.md)

<a id="how-it-works"></a>
<a id="start-it"></a>
## Try it once

1. [Install Nix](launcher.md#install-nix), if you do not have it yet.
2. Open this page on your phone, because you cannot paste in the next steps.
3. Press Ctrl+Alt+F3.
   This opens a TTY, a black text screen outside your desktop, which asks for your login.
   If not, try F4, F5 or F6 instead of F3.
4. Type your user name and press Enter, and then the same with your password.
   The password stays invisible while you type.
5. Run this command:

   ```console
   nix run github:rszyma/osu-perf-tools#tty
   ```

   The first start takes some minutes, because it compiles the compositor.
   Then the menu of the launcher fills the screen.
6. [Pick a lazer](launcher.md#lazer), go to "Launch", and press Enter.
   For your scores, pick an official one.

To go back to your desktop, close lazer and press Ctrl+Alt+F2 (on some systems F1 or F7).

### If something goes wrong

- **The download fails:** run the command again.
- **"experimental Nix feature ... is disabled":** [turn on flakes](launcher.md#install-nix).
- **The screen stays black:** press Ctrl+Alt+F2 to go back.
  The end of `~/.local/state/osu-perf-launcher/niri.log` can show the reason.
- **Ctrl+Alt+F2 shows a login screen, not your desktop:** try F1 or F7.

<a id="graphics-driver-outside-nixos"></a>
**Outside NixOS,** AMD and Intel GPUs need no setup (tested only in a virtual machine).
With only an NVIDIA card, you need the [NVIDIA setup of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md), which this project has not tested yet.

## Use it as your desktop

This is the normal niri with a few changes, so it works with all your programs and your own config.

To build only this niri, without the launcher, run `nix build github:rszyma/osu-perf-tools#niri`.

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

<a id="tearing"></a>
Then turn on [tearing](tearing.md#turn-it-on) for lazer, and late drawing for everything else, in `~/.config/niri/config.kdl`:

```kdl
debug {
    // Draw as late as the measured render times allow (default: 0, which is off).
    // Or a fixed time before the refresh in milliseconds, such as 3.
    max-render-time "adaptive"

    // "adaptive" starts this many milliseconds earlier, to be safe (default: 0.8).
    // Raise it if frames come late, lower it for less input lag.
    // max-render-time-headroom 0.8

    // The same while VRR can wait for a late frame (default: 0.2).
    // max-render-time-headroom-vrr 0.2
}
```

### VRR (FreeSync, G-Sync)

Turn it on for taiko, catch and mania, and for everything else without tearing, if your display supports it:

```kdl
output "DP-1" {
    variable-refresh-rate
}
```

If a frame is a little late, the display waits for it, and does not show the old one again.
So the patched niri also dares to draw later: in an earlier test at 180 Hz, a frame took 3.9 ms from the game update to the screen, and 4.6 ms without VRR (patched lazer, AMD GPU).

**On an NVIDIA card,** use DisplayPort if `niri msg outputs` says "Variable refresh rate: not supported".
Many monitors offer only AMD's FreeSync over HDMI, such as the Gigabyte G24F 2 of the test desktop PC.

- That monitor reached 180 Hz over DisplayPort only with the overclock setting in its menu.
- Do not use `mode custom=true`: the driver rejected it, and the screen stayed black.

## Look-up: the `#tty` mode

| Shortcut | Action |
|---|---|
| Alt+Tab | switch windows |
| Super (Windows key)+Enter | open a terminal |
| Super+Shift+E | quit the compositor (asks first) |
| Super+Shift+/ | show all shortcuts |

It starts with these settings:

<a id="shortcuts-in-the-compositor"></a>
<a id="settings-of-the-compositor"></a>
- Each monitor runs at its preferred resolution, with the highest refresh rate for it.
- Lazer opens on the fastest monitor.
- VRR is on while a game is fullscreen, if the display supports it.
- Mouse acceleration, animations and gaps are off.
- The keyboard layout is the one of your system.

To change something, write [niri settings](https://github.com/niri-wm/niri/wiki/Configuration:-Introduction) into `~/.config/osu-perf/niri.kdl`.
For example, this sets the monitor for lazer and its refresh rate, with the name and the mode from `niri msg outputs`:

```kdl
output "DP-1" {
    mode "1920x1080@143.981"
    variable-refresh-rate on-demand=true // VRR, only in fullscreen
    focus-at-startup // lazer opens on this monitor
}
```
