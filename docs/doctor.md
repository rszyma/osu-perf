# The doctor: find the cause of stutter, delay and crackling

The doctor is a script that checks your Linux system for what makes osu!lazer stutter, react late or crackle.
It suggests fixes, and changes nothing by itself.
It works on any desktop, also for [stable/winello](#stable-and-osu-winello), and finds lazer from the AppImage, Flatpak, the AUR and Nix.

Most stutter in lazer on Linux comes from software, such as a driver or a power setting, and not from a slow PC.

[Back to osu-perf-tools](../README.md)

## Run the doctor

Start lazer or stable first, and leave it open, so that the doctor can check it too.

**On any Linux system,** download the script and run it.
It needs only Python 3.8 or later, which most distros already have:

```console
curl -fLO https://raw.githubusercontent.com/rszyma/osu-perf-tools/main/doctor/doctor.py
python3 doctor.py
```

**With [Nix and flakes](launcher.md#install-nix),** one command does both:

```console
nix run github:rszyma/osu-perf-tools#doctor
```

This version also has the [live view and the traces](#live-view-and-traces).

## Read the result

The doctor prints an entry for each check that applies to your system.
If there is something you can do, a line with an arrow says what:

```text
System
  ok    Clock source: tsc: reading the time needs no system call
  warn  CPU clocks: acpi-cpufreq with the schedutil governor: the CPU clocks down while idle and up under load
        → while the game runs: echo performance | sudo tee /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor
```

| Mark | What to do |
|---|---|
| `warn` | fix it first, if there is a fix |
| `info` | try it if fixing the warnings was not enough |
| `ok` | nothing |
| `tip` | check it yourself, the doctor cannot see it |

Fix the warnings, run the doctor again, and play a map.
For some of them, [the gain is measured](fixes.md).

## If it still stutters

Stop at the step where it is gone.
These steps are only for lazer.

1. **Find out if it is your desktop.**
   Play in the [patched niri](patched-niri.md#try-it-once), a desktop that you can start next to yours without installing it (needs [Nix](launcher.md#install-nix)).
   Your scores still count with the official lazer.
   If the stutter is gone there, it probably came from your desktop.
2. **Find the late frames.**
   Play with the [live view](live-view.md), the patched lazer and the patched niri.
   It names [the cause of each late frame](live-view.md#the-causes): your system, the game, or a PC that is too slow.
   The patched lazer has no scores and no pp, so use it only to find the cause.
3. **[Trace](#live-view-and-traces) the rest:** `--watch` for the picture, `--watch-sound` for the sound.

If the sound crackles, see [what to try](audio-latency.md#if-it-crackles).

## Stable and osu-winello

Start stable, then run the same command.
The doctor checks the system and how the game runs, and skips what is only about lazer.
If lazer is open too, close it, as the doctor would check that one.

It finds the real stable in the Wine and the container of osu-winello, but was not tested while somebody plays. <!-- 2026-12-29, in a VM without a graphics card: osu-winello's Wine 11.22-1, prefix and yawl 0.8.2. -->
Wine from Lutris, Bottles or Steam should work too, as the game has the same name there (not tested).

## What the doctor checks

| Where | Checks | Examples |
|---|---|---|
| System | 19 | CPU and GPU clocks, heat, kernel, Wi-Fi, night light, USB hubs |
| Running game | 8 | CPU cores, GPU, NVIDIA statistics, audio buffer, gamemode |
| Measured while you play | 5 | sound that cuts out, silence before hit sounds |

The last row is only in the live view, which shows all checks when you press `d`:

![The doctor page of the live view, with the checks of the system, of lazer and of the last session](../images/doctor.png)

## Live view and traces

These show what happens while you play.
They need the version from Nix, and the argument comes after `--`:

```console
nix run github:rszyma/osu-perf-tools#doctor -- --live
```

| Argument | What it shows | Root |
|---|---|---|
| `--live` | the [live view](live-view.md): latency, late frames and their causes | no, only if niri runs as another user |
| `--watch-sound` | why the sound cut out, only with [exclusive ALSA](audio-latency.md) | yes |
| `--watch` | which frames reached the display late, marked with `MISS` | yes |

The first start takes longer: `--live` compiles for some minutes, and the traces download up to 1.7 GiB.
The traces run until you press Ctrl+C.
