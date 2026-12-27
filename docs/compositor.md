# The patched compositor (niri)

The compositor is the program that draws the desktop, and many add input lag to osu!lazer ("lazer" below).
This one, a patched [niri](https://github.com/niri-wm/niri), adds almost none.
You can try it without installing it, while your desktop keeps running next to it.
It also works with the official lazer, so your scores can count.

You gain about 15 ms at 60 Hz (estimate), or 4 ms at 180 Hz (calculated), if your desktop draws right after each refresh.
GNOME and KDE do not, so you gain less there, and how much is not measured.

This page is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer on Linux.

## Start it

You need [Nix](launcher.md#1-install-nix) first.
The compositor starts from a TTY, a text screen outside your desktop.
You cannot copy and paste there, so keep this page open on a phone, or write the command down.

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
4. Pick a build of lazer in the menu, as in [the steps of the launcher](launcher.md#3-pick-a-build-of-lazer-and-play).
   The menu shows the build that you picked last, or the patched lazer if you never picked one.
5. Go to "Launch", and press Enter.
   Lazer starts when the download or the build is done.

> [!WARNING]
> The patched lazer has no scores and no pp.
> To get them, pick an official build in step 4.

## Go back to your desktop

1. Close lazer.
   The launcher and the compositor close with it, and you see the text screen again.
   If you are still in the menu, press Ctrl+Q instead.
2. Press Ctrl+Alt+F2.
   If your desktop does not show, try F1 and then F7.
   One of these keys can show a login screen, but you are still logged in: try the next key.

You can also switch while lazer runs, and come back with the key from the start.

## If it does not start

- **The download fails:** check your internet connection, and run the command again.
- **The screen stays black:** go back to your desktop with the keys above.
  The log is in `~/.local/state/osu-perf-launcher/niri.log`, and its last lines can show the reason.
  Each start empties it, so read it before you try again.
- **You see an error on the text screen:** it says what is wrong, and often how to fix it.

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

To change something, write [niri settings](https://github.com/niri-wm/niri/wiki/Configuration:-Introduction) into `~/.config/osu-perf/niri.kdl`.
For example, to set the refresh rate of a monitor:

1. In the compositor, press Super+Enter to open a terminal.
2. List your monitors and their modes:

   ```console
   niri msg outputs
   ```

   The name of each monitor is in parentheses, such as `DP-1`.
3. Write the name and the mode into the file, with the rate exactly as in the list:

   ```kdl
   output "DP-1" {
       mode "1920x1080@143.981"
   }
   ```

As soon as the file has an `output`, the refresh rates of all monitors are up to you.
To pick the monitor for lazer, put `focus-at-startup` into its `output`.

## Graphics driver

Programs from Nix need a graphics driver that fits them.
On most systems, you do not have to do anything:

| System | Driver | Tested |
|---|---|---|
| NixOS | the one of your system | yes |
| other Linux, AMD or Intel | Mesa from Nix, downloaded at the first start | only in a virtual machine |
| other Linux, only NVIDIA | needs Home Manager, see below | no |

[Mesa](https://www.mesa3d.org/) is the usual graphics driver of Linux, and the download is some hundred MB.

If your only graphics card is from NVIDIA, turn on the [GPU support of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md) first: `targets.genericLinux.gpu.enable = true`.

## What the patches change

- **It draws just before the refresh.**
  Without the patches, niri draws right after a refresh, so a finished picture waits almost a full refresh before you see it.
  This helps every build of lazer.
- **It tells lazer when each frame has to be ready.**
  So the patched lazer can start each frame [as late as possible](low-frame-rate.md).

The patches are [not in the normal niri](patches.md#will-these-patches-get-into-lazer-and-niri).

## Other compositors

Some others [draw late too](fixes.md#which-compositors-draw-late), such as GNOME and KDE.

As far as known, only the patched niri also tells lazer when each frame has to be ready.
In the others, the patched lazer learns it from frames that came too late.
Lazer is not measured there.
