# The launcher

The launcher starts osu!lazer ("lazer" below) on Linux with less input lag and less stutter.
It works with the official lazer, and can also build one with experimental patches.
It is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer.
This page has all steps, from installing Nix to playing.

## Requirements

- Linux on a 64-bit Intel or AMD processor.
  On ARM, such as a Raspberry Pi, only the [doctor](stutter.md) works
- a Wayland desktop, if you want [frame pacing](low-frame-rate.md) (low latency at a low frame rate, only in the patched lazer)

You do not need a gaming PC or a fast display.

## 1. Install Nix

Nix downloads and runs programs without installing them into your system.
It works on any Linux distribution, next to its own package manager.
[Install it](https://nixos.org/download/), and turn on two features which osu-perf uses:

```console
mkdir -p ~/.config/nix
echo "extra-experimental-features = nix-command flakes" >> ~/.config/nix/nix.conf
```

## 2. Start the launcher

```console
nix run github:rszyma/osu-perf#launcher
```

This does not install anything.
After a download, the menu of the launcher opens in the terminal.

![The menu of the launcher, with the settings and Launch](../images/launcher.png)

## 3. Pick a build of lazer and play

Open "lazer" in the menu, pick one, and press Enter on "Launch":

| Build | Scores and pp |
|---|---|
| system lazer, the one which you have installed | yes |
| lazer-tracking, ppy's official build of the newest release, [packaged for Nix](https://github.com/rszyma/lazer-tracking) | yes |
| patched lazer, which takes 1 to 2 minutes to compile | no |

### Sound

Open "Sound" in the menu, and pick your sound card as "ALSA device".
Hit sounds then come up to 20 ms sooner, with the official lazer too.
[Audio latency](audio-latency.md) has the details, and what to do if it crackles.

### The other settings

You can leave them as they are.
Move to a setting, and the menu explains it below the list.
These are the ones for frames and input:

![The settings for frames and input, at their defaults](../images/settings.png)

## 4. Try the patched compositor

The patched compositor draws the desktop just before each refresh.
It gives the lowest latency, with the official lazer too, and you do not have to install it.
You start it from a TTY console, next to your desktop.
[All steps](compositor.md)

## If it stutters

Open "Doctor" in the menu.
It lists what is wrong and how to fix it.
[What you can fix today](fixes.md)

## Remove everything

This removes the launcher, its settings and recordings, and everything that it downloaded.
Your lazer data stays, and so does Nix:

```console
rm -rf ~/.local/state/osu-perf-launcher ~/.cache/osu-perf ~/.config/osu-perf
nix-collect-garbage
```

If you picked a sound card in the launcher, lazer still uses it.
Pick another output device in lazer: Settings > Audio.
