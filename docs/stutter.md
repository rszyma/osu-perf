# Stutter, delay and sound problems

This page helps you find out why osu!lazer ("lazer" below) stutters on Linux, reacts late or has sound problems.
It is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer.
Most checks work with the official lazer, on any desktop, and many of them also with stable/winello.

The doctor is the first stop of the [latency/stutter fixing tour](fixing-tour.md), which goes on from here if it does not help.

## Run the doctor

The doctor checks your system and the running game, and changes nothing.
Start the game first, so that the doctor can check it too.

**On any Linux system, without installing anything.**
It is one script that needs only Python 3.8 or later, which most distributions already have:

```console
curl -fLO https://raw.githubusercontent.com/rszyma/osu-perf/main/doctor/doctor.py
python3 doctor.py
```

**With [Nix](launcher.md#1-install-nix),** you also get the live view and the traces, which the script alone does not have:

```console
nix run github:rszyma/osu-perf#doctor
```

Put arguments after `--`, for example `#doctor -- --live`.
In a terminal with the launcher, the same command is `osu-perf doctor --live`.

| Argument | What it does | Needs Nix |
|---|---|---|
| none | checks the settings of the system and the running game | no |
| `--live` | shows the latency, the late frames, and their causes while you play. The first start compiles it, which takes a bigger download | yes |
| `--watch-sound` | traces the sound card to find why the sound cut out (needs root) | yes |
| `--watch` | traces when the compositor hands frames to the display, and which ones were late (needs root) | yes |

![The doctor, with its checks of the system and of lazer](../images/doctor.png)

The doctor suggests a fix for most problems that it finds.
[What you can fix today](fixes.md) has the most common ones, and how much each one helps.

## Stable and osu-winello

Start stable, then [run the doctor](#run-the-doctor) in the same way as for lazer.

- **It checks** the system, and the CPU cores, the GPU, the sound and gamemode of the running game.
- **It leaves out** what is only about lazer. The live view does not work with stable.
- **If lazer runs too,** it checks lazer. Close it, or add `--pid` and the number of the process of stable.

This is not tested with a real osu-winello yet, only with a stand-in for the game.

## What the doctor checks

| Where | Checks | Examples |
|---|---|---|
| System | 18 | CPU and GPU clocks, power, heat, timers, kernel preemption, gamemode, Wi-Fi power saving, night light, USB hubs |
| Running game | 6 | thread priorities, CPU cores, the GPU, audio buffer, environment variables, gamemode |
| Measured while you play | 4 | direct scanout (the display reads the frames of lazer without an extra copy), timing of the patched compositor, sound that cuts out, silence at the start of hit sounds |

The last row needs the live view.
