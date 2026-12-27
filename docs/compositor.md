# The patched compositor (niri)

The compositor is the program that draws the desktop, and many add input lag to osu!lazer ("lazer" below).
This one, a patched [niri](https://github.com/niri-wm/niri), adds almost none.
You can try it without installing it, while your desktop keeps running next to it.
It also works with the official lazer, so your scores can count.

You gain about 15 ms at 60 Hz (estimate), or 4 ms at 180 Hz (calculated), if your desktop draws right after each refresh.
GNOME and KDE do not, so you gain less there, and how much is not measured.

[Back to the wiki](../README.md)

## Start it

You need [Nix](launcher.md#1-install-nix) first.
The compositor starts from a TTY, a text screen outside your desktop.
You cannot paste there, so keep this page open on a phone.

1. Press Ctrl+Alt+F3.
   A black screen with text asks for your login.
   If not, try F4, F5 or F6 instead of F3, and remember the key that worked.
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

## Go back to your desktop

1. Close lazer, and the launcher and the compositor close with it.
   In the menu, press Ctrl+Q instead.
2. Press Ctrl+Alt+F2.
   If your desktop does not show, try F1 and F7.
   A login screen on one of them does not mean that you are logged out.

## If it does not start

- **The download fails:** run the command again.
- **The screen stays black:** go back to your desktop with the keys above.
  The end of `~/.local/state/osu-perf-launcher/niri.log` can show the reason.

## Shortcuts

Super is the Windows key.
The menu of the launcher shows these too:

| Shortcut | Action |
|---|---|
| Super+Enter | open a terminal |
| Alt+Tab | switch between lazer, the launcher and the terminal |
| Super+Shift+E | quit the compositor and everything in it, after you confirm |
| Super+Shift+/ | show all shortcuts |

In the terminal, you can run `osu-perf doctor --live` next to lazer, which [shows why frames are late](live-latency-breakdown.md).

## Settings

You do not have to set anything up:

- Each monitor runs at its preferred resolution, with the highest refresh rate for it.
- With several monitors, lazer opens on the fastest one, and the others stay on.
- Mouse acceleration, animations and gaps are off.
- The keyboard layout is the one of your system.

To change something, write [niri settings](https://github.com/niri-wm/niri/wiki/Configuration:-Introduction) into `~/.config/osu-perf/niri.kdl`:

```kdl
output "DP-1" {
    mode "1920x1080@143.981"
    focus-at-startup
}
```

`niri msg outputs`, in the terminal of the compositor, lists the names and the exact rates.
As soon as the file has an `output`, you set the refresh rates of all monitors.

## Graphics driver

| System | Driver | Tested |
|---|---|---|
| NixOS | the one of your system | yes |
| other Linux, AMD or Intel | [Mesa](https://www.mesa3d.org/) from Nix, some hundred MB at the first start | only in a virtual machine |
| other Linux, only NVIDIA | needs Home Manager, see below | no |

If your only graphics card is from NVIDIA, turn on the [GPU support of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md) first: `targets.genericLinux.gpu.enable = true`.

## What the patches change

- **It draws just before the refresh,** not right after it.
  Some [other compositors](fixes.md#which-compositors-draw-late) do this too.
- **It tells lazer when each frame has to be ready,** so the patched lazer can start it [as late as possible](low-frame-rate.md).
  In other compositors, the patched lazer learns this from late frames.

The patches are [not in the normal niri](patches.md#will-these-patches-get-into-lazer-and-niri).
