# The launcher

The launcher starts osu!lazer with sooner hit sounds and less input lag on Linux.
It works with the official lazer, or builds one with experimental patches, and you do not have to install it.

[Back to osu-perf-tools](../README.md)

You need Linux on a 64-bit Intel or AMD processor, but no gaming PC and no fast display.
[NVIDIA and X11 have limits](#systems-that-need-more).

## 1. Install Nix

Nix runs programs without mixing them into your system, on any distro.

1. Install Nix with a command from [its download page](https://nixos.org/download/).
   The first one is only for systems with SELinux disabled.
   Fedora has it on, so take the second one there (not tested yet).
2. Turn on flakes, also if you already had Nix:

   ```console
   mkdir -p ~/.config/nix
   echo "extra-experimental-features = nix-command flakes" >> ~/.config/nix/nix.conf
   ```

3. Log out and in again, so that your terminal finds `nix`.

## 2. Start the launcher

```console
nix run github:rszyma/osu-perf-tools#launcher
```

After a download, the menu opens in the terminal.
Move with the arrow keys, open a row with Enter, and close it with Esc.
If the download fails, run the command again.

## 3. Pick a build of lazer and play

1. Go down to "lazer" and press Enter, then go one row down and press Enter again:

   | Build | What it is |
   |---|---|
   | system lazer | your installed lazer, if the command `osu!` starts it |
   | lazer-tracking | the newest official release, [packaged for Nix](https://github.com/rszyma/lazer-tracking) |
   | patched lazer | lazer with [experimental patches](patches.md#lazer), compiled in 1 to 2 minutes |

2. Go to the one that you want, and press Enter.
   If the system lazer is "not found in $PATH", take lazer-tracking.
   If yours is a Flatpak, its maps are probably missing there.
3. Press Esc twice, which brings you to "Launch", and press Enter.
   Lazer starts when the download or the build is done.

> [!WARNING]
> The patched lazer submits no scores, gives no pp and has no multiplayer.
> To keep them, pick an official build.

The launcher remembers what you picked, so next time, run the same command and press Enter.

### Sound

Open "Sound" in the menu, and pick your sound card as "ALSA device".
Hit sounds then come about 16 ms sooner (estimate), with the official lazer too.
[Audio latency](audio-latency.md) has the details.

### The other settings

You can leave them as they are.
"Frames and input" works only with the patched lazer, and "Tearing" in "Graphics" only in the [patched niri](patched-niri.md#try-it-once).
For your own desktop, [turn tearing on](tearing.md#turn-it-on) there.

### NVIDIA cards

"NVIDIA stutter fix" in "Graphics" is on by default, and works with each build of lazer.
[What it does, and how to use it for other games](fixes.md#turn-off-the-statistics-of-the-nvidia-driver)

## 4. Try the patched compositor

The [patched niri](patched-niri.md) is a compositor (the program that draws the desktop) with less latency.
You can start it next to your desktop, without installing it.

## Systems that need more

- **X11 desktop:** the launcher works, but [just-in-time VSync](low-frame-rate.md) (low latency at a low frame rate) needs Wayland.
- **Only an NVIDIA card, and not NixOS:** the system lazer works as usual.
  The other two builds need the [NVIDIA setup of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md).
  This project has not tested them with it yet.
- **ARM, such as a Raspberry Pi:** only the [doctor](doctor.md) works.

Outside NixOS, lazer-tracking and the patched lazer are not tested on a real graphics card yet.

## Remove everything

The second command deletes everything from Nix that is not in use:

```console
rm -rf ~/.local/state/osu-perf-launcher ~/.cache/osu-perf ~/.config/osu-perf
nix-collect-garbage
```

Your lazer data stays, and Nix too ([how to uninstall it](https://nix.dev/manual/nix/latest/installation/uninstall)).
If you picked a sound card in the launcher, lazer still uses it.
Pick another output device in lazer: Settings > Audio.
