# The doctor: find the cause of stutter, delay and crackling

The doctor is a script that checks your Linux system for what can make osu!lazer ("lazer" below) stutter, react late or crackle.
It suggests a fix for most problems that it finds, and changes nothing by itself.

It works on any desktop, with the official lazer and with [stable/winello](#stable-and-osu-winello).
It is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer.

## Run the doctor

Start lazer or stable first, and leave it open.
Some settings only change while a game runs, and the doctor also checks which CPU cores, GPU and sound output the game uses.

**On any Linux system,** download the script and run it.
It needs only Python 3.8 or later, which most distros already have:

```console
curl -fLO https://raw.githubusercontent.com/rszyma/osu-perf/main/doctor/doctor.py
python3 doctor.py
```

**With [Nix](launcher.md#1-install-nix),** one command does both:

```console
nix run github:rszyma/osu-perf#doctor
```

This version also has the [live view and the traces](#trace-what-is-left).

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

1. Fix the warnings.
   [What you can fix today](fixes.md) explains the most common ones.
   A command that writes to `/sys` lasts until the next reboot at most.
2. Run the doctor again while the game is open, to see which warnings are gone.
3. Play a map.
   If it still stutters, go on with step 2 of the [fixing tour](fixing-tour.md).

## Stable and osu-winello

Start stable, then run the same command:

```console
python3 doctor.py
```

It checks the system, and the CPU cores, the GPU, the sound output and gamemode of the game.
It skips what is only about lazer, and the live view does not work with stable.

If lazer is open too, the doctor checks lazer, so close it first.
Or add `--pid` with the process ID of stable, which `pgrep -x 'osu!.exe'` shows.

This is not tested with a real osu-winello yet, only with a stand-in for the game.

## What the doctor checks

| Where | Checks | Examples |
|---|---|---|
| System | 18 | CPU and GPU clocks, heat, kernel, Wi-Fi, night light, USB hubs |
| Running game | 6 | CPU cores, GPU, audio buffer, gamemode |
| Measured while you play | 4 | sound that cuts out, silence before hit sounds |

The last row is only in the live view, which shows all checks when you press `d`:

![The doctor page of the live view, with the checks of the system, of lazer and of the last session](../images/doctor.png)

Two of these four need the [patched compositor](compositor.md): its timing, and direct scanout (the display reads the frames of lazer without an extra copy).
The check for silence needs the patched lazer.

## Trace what is left

If the settings are fine and lazer still stutters, these arguments show what happens while you play.
They need the version from Nix, and `--live` also needs a 64-bit Intel or AMD processor:

| Argument | What it shows | Root |
|---|---|---|
| `--live` | the [live view](live-latency-breakdown.md): latency, late frames and their causes | no |
| `--watch-sound` | why the sound cut out | yes |
| `--watch` | which frames reached the display late | yes |

Put the argument after `--`:

```console
nix run github:rszyma/osu-perf#doctor -- --live
```

Where the launcher is installed, `osu-perf doctor --live` does the same.

- **The first start takes longer.**
  `--live` downloads a compiler and builds the live view, which takes some minutes.
  The two traces download up to 1.7 GiB.
- **The traces run until you press Ctrl+C.**
  They ask for your password with sudo, and print a summary every 10 seconds.
- **`--watch-sound` needs [exclusive ALSA](audio-latency.md).**
  It prints a line for each cut, for example that the audio thread waited for a CPU, and which program ran there.
- **`--watch` is about the compositor,** the program that draws the desktop.
  It marks each frame that missed its refresh with `MISS`.
