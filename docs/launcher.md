# The launcher

The launcher starts osu!lazer ("lazer" below) with sooner hit sounds and less input lag on Linux.
It works with the official lazer, or builds one with experimental patches, and you do not have to install it.
It is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer.

You need Linux on a 64-bit Intel or AMD processor, but no gaming PC and no fast display.
[Some systems need more](#systems-that-need-more), for example if your only graphics card is from NVIDIA.

## 1. Install Nix

Nix downloads and runs programs without mixing them into your system.
It works next to the package manager of your distribution.

1. Install Nix with a command from [its download page](https://nixos.org/download/).
   The page recommends the first one (`--daemon`) for systems with SELinux disabled.
   Fedora has SELinux on, and osu-perf is not tested there yet.
   The second one (`--no-daemon`) does not have that condition.
2. Turn on two features that the launcher needs:

   ```console
   mkdir -p ~/.config/nix
   echo "extra-experimental-features = nix-command flakes" >> ~/.config/nix/nix.conf
   ```

   This prints nothing.
3. Open a new terminal, and check that Nix works:

   ```console
   nix --version
   ```

   You see the version of Nix.
   If the terminal does not find `nix`, log out of your desktop and in again.

## 2. Start the launcher

Run this command:

```console
nix run github:rszyma/osu-perf#launcher
```

After a download, the menu opens in the terminal:

![The menu of the launcher, with the settings and Launch](../images/launcher.png)

The pictures on this page are older: where they say "osu!", your menu says "lazer".

Move with the arrow keys, open a row with Enter, and close it with Esc.
Ctrl+Q quits.

If the download fails, check your internet connection and run the command again.
Nix keeps the parts that are complete.

## 3. Pick a build of lazer and play

1. Go down to "lazer" and press Enter, then go one row down and press Enter again.
   You see three builds:

   | Build | What it is |
   |---|---|
   | system lazer | your installed lazer, if the command `osu!` starts it |
   | lazer-tracking | the newest official release, [packaged for Nix](https://github.com/rszyma/lazer-tracking) |
   | patched lazer | lazer with [experimental patches](patches.md#lazer), compiled in 1 to 2 minutes |

2. Go to the one that you want, and press Enter.
   If the system lazer is "not found in $PATH", take lazer-tracking.
   That is probably the case if you have lazer as a Flatpak or an AppImage.
3. Press Esc twice, which brings you to "Launch", and press Enter.
   Lazer starts when the download or the build is done.

> [!WARNING]
> The patched lazer submits no scores, gives no pp and has no multiplayer.
> To keep them, pick an official build.

The launcher remembers what you picked.
Next time, run the same command and press Enter.

A Flatpak probably keeps its maps and settings in a place of its own, so another build can start without them.

### Sound

Open "Sound" in the menu, and pick your sound card as "ALSA device".
Hit sounds then come about 16 ms sooner, with the official lazer too.
With a smaller buffer, it is up to 20 ms (both are estimates).
Other programs are silent on that card while you play.

[Audio latency](audio-latency.md) shows how to find the right buffer, and what to do if it crackles.

### The other settings

You can leave them as they are.
If you are curious, move to a setting, and the menu explains it below the list.
"Frames and input" works only with the patched lazer, and looks like this:

![The settings for frames and input, at their defaults](../images/settings.png)

## 4. Try the patched compositor

The compositor is the program that draws the desktop, and it often adds more input lag than lazer itself.
You can try a patched one without installing it, also with the official lazer.
It runs next to your desktop, so it has [its own steps](compositor.md).

[This comparison](comparison.md) helps you choose between the official and the patched lazer, with and without this compositor.

## If it stutters

Open "Doctor" in the menu.
It lists what is wrong with your system, and suggests fixes.
The [fixing tour](fixing-tour.md) goes on from there.

## Systems that need more

- **X11 desktop:** the launcher works, but [frame pacing](low-frame-rate.md) (low latency at a low frame rate) needs Wayland.
- **Only an NVIDIA card, and not NixOS:** the system lazer works as usual.
  The other two builds need [an extra driver setup](compositor.md#graphics-driver).
- **ARM, such as a Raspberry Pi:** only the [doctor](stutter.md) works.

Outside NixOS, lazer-tracking and the patched lazer are not tested on a real graphics card yet.

## Remove everything

This removes the launcher, its settings and recordings, and what it downloaded.
The second command also deletes everything else from Nix that is not in use.

```console
rm -rf ~/.local/state/osu-perf-launcher ~/.cache/osu-perf ~/.config/osu-perf
nix-collect-garbage
```

Your lazer data stays.
Nix stays too, and its manual shows [how to uninstall it](https://nix.dev/manual/nix/latest/installation/uninstall).

If you picked a sound card in the launcher, lazer still uses it.
Pick another output device in lazer: Settings > Audio.
