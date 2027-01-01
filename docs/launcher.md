<!-- AI not allowed edit and suggest edits to this file unless asked explicitly -->

# The launcher for osu-perf-tools

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| ✅ | ✅ |

todo: inline TOC here

This page describes only features that help with gameplay of official ozu lazer.
Other tools like Doctor or Live View are described separately (todo link(s) here).

## Feature: Zero latency sound

The launcher, among other features, provides options for exlusive ALSA audio, which can go enable almost-zero latency. For example, on my desktop with a stock (general-purpose) NixOS kernel (7.3.8) and a relatively new PC from 2025 with a USB DAC (Topping DX1) I'm able to go [down to 0.36 ms](audio-latency.md#what-to-expect) audio buffer (8 frames * 2 periods = 16 buffer @ 44100) - with 6 short crackles in 33 minutes of maps, and more of them in the menu. To get same low-latency you need a **very-well** set up system; for this reason we also provide a tool for detection of system issues - available in the launcher as the "Doctor" tool.

##### How it works (and some context)

Since 2026.429.0 lazer release exists `OSU_TEMP_TESTING_BASS_CONFIG_DEV_PERIOD` variable (shipped in PR [ppy/osu-framework#6724](https://github.com/ppy/osu-framework/pull/6724)). It's generally a big improvement over the previously hardcoded default 20 ms buffer, but it doesn't allow as precise control. For example, it always set 2 periods, while some sound cards only work well with 3 or more periods. E.g. my laptop's build-in sound card runs 16x4 well but not 32x2 (In theory both being the same latency). Also it can't go below 1 ms buffers (even with negative values like -16, it will to 1 ms), while this launcher can. This is possible thanks to [alsaforce](https://github.com/rszyma/alsaforce) tool, which this launcher uses.

##### A few words about PipeWire

Pipewire is not supported in this launcher, for a few reasons.\
First, it's because exlusive ALSA is easier to setup than pipewire.
Pipewire has more to tweak, and can work in surprising ways, and isn't as easy to figure out what went wrong when it crackles (multiple config locations, more involved config settings, etc.). 
Pipewire sits between the sound card and the game.
This by itself can work in a way that doesn't add latency, but it does add to the list of places to look at when things go awry.

### Other optimizations

<!-- todo: this is only for unpatched. maybe split this page into 2  -->

Other optimizations are less impactful, and mostly are about removing stutter sources.\
There's a couple of hotfixes you can try if you feel microstutters.\
Many microstutters however are unavoidable in the official version of lazer, because they're  caused by Garbage Collector (C# thing) that runs periodically in the background.
This can only be fixed by the osu devs, and it is in fact fixable.
Don't go nag peppy yet thought (although it is deserved).\
If you don't mind playing without PP and scores submission you could try setting "patched osu" as the "lazer exe" in the launcher. 
It also has other optimizations, that one day will hopefully land in upstream.
This can be useful even to try even if you want PP, because it can help pinpoint the source of non-osu issues - specifically talking about "Launch with live view" feature - which works best with patched lazer + patched niri (see [./patched-niri.md](./patched-niri.md) for setup).

## Feature: Live View

(todo: move this page somewhere else, since it doesn't help in official release build)

Live View is ran thought "Launch with live view" in the launcher.

todo description here

<!-- AI text allowed below -->

# Setup

## Install Nix

Nix downloads and runs programs without mixing them into your system, on any distro.
Your PC needs a 64-bit Intel or AMD processor.

1. Copy a command from [the Nix download page](https://nixos.org/download/) and run it.
   The first one there is only for systems with SELinux disabled.
   Fedora has it on, so take the second one (not tested yet).
2. Turn on flakes, which the launcher needs.
   Do this also if you already had Nix:

   ```console
   mkdir -p ~/.config/nix
   echo "extra-experimental-features = nix-command flakes" >> ~/.config/nix/nix.conf
   ```

3. Log out and back in, or your terminal won't find `nix`.

## Start it

```console
nix run github:rszyma/osu-perf-tools#launcher
```

It opens a menu: "Launch" starts lazer, "Launch with live view" also records the frames, and "Doctor" checks your system.
Below are the settings in groups: "Version" (which lazer to run), "Graphics", "Sound", "Frames and input" and "Extras".

It uses the lazer you already have.
If it can't find one, it downloads the official release.
"[+log]" is the official code plus a log of its frames, so that the live view shows why it stutters, and "[+log, +perf]" is the patched lazer.
Both take 1 to 2 minutes to build, and have no score submission.

For the low latency sound, open "Sound" and pick your sound card as "ALSA device".
It starts with a buffer of 4.35 ms, and you can go lower from there.
While you play, everything else on that card is silent, also Discord and your browser.

## When it doesn't work

If a download fails, run the command again.
If a build fails, the reason is in `~/.local/state/osu-perf-launcher/build.log`.

If lazer starts without your maps, you probably play the Flatpak version.
The other two don't see its maps.

If you only have an NVIDIA card and don't use NixOS, stay on the lazer you already have.
The other two need the [NVIDIA setup of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md) first, and nobody has tested that yet.
With other cards they should just start, but outside NixOS that is not tested on a real graphics card either.

## Remove everything

```console
rm -rf ~/.local/state/osu-perf-launcher ~/.cache/osu-perf ~/.config/osu-perf
nix-collect-garbage
```

The first command deletes your launcher settings, and the second everything in Nix that nothing uses anymore.
Your maps, scores and lazer settings stay.
Nix stays too, until you [uninstall it](https://nix.dev/manual/nix/latest/installation/uninstall).

Lazer still remembers the sound card you picked.
Change it back in lazer under Settings > Audio.
