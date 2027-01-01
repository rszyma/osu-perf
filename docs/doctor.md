# The doctor: find the cause of stutter, delay and crackling

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| ✅ | ✅ |

The doctor is a script that checks your Linux system for what makes osu!lazer stutter, react late or crackle.
It suggests fixes, and changes nothing by itself.
It works on any desktop, also for stable/winello, and finds lazer from the AppImage, Flatpak, the AUR and Nix.

Most stutter in lazer on Linux comes from software, such as a driver or a power setting, and not from a slow PC.

## Run the doctor

Start lazer or stable first, and leave it open, so that the doctor can check it too.

**On any Linux system,** download the script and run it.
It needs only Python 3.8 or later, which most distros already have:

```console
curl -fLO https://raw.githubusercontent.com/rszyma/osu-perf-tools/main/doctor/doctor.py
python3 doctor.py
```

**With Nix and flakes,** one command does both:

```console
nix run github:rszyma/osu-perf-tools#doctor
```

This version also has the live view and the traces, see below.
The page of the [launcher](launcher.md#install-nix) tells how to install Nix.

## Read the result

At the top are the facts about your PC: CPU, GPU, screen, system and game.
So if you ask somebody for help, a screenshot of the result is enough.
It has no user name, PC name or serial numbers, but the names of your USB devices.
The resolution and refresh rate of each screen need Wayland. On X11, only those of the screen that lazer is on are known.
Many monitors tell which refresh rates they support with VRR (FreeSync or HDMI VRR), but that does not mean that it works with your GPU and cable. If nothing is there, the monitor did not tell.
On niri, it also tells whether VRR is supported for real, and with several screens, which one has the game.

Below, the doctor prints an entry for each check that applies to your system.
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
   Play in the [patched niri](patched-niri.md), a desktop that you can start next to yours without installing it (needs Nix).
   It works with the official lazer.
   If the stutter is gone there, it probably came from your desktop.
2. **Find the late frames.**
   Play with the [live view](live-view.md), the patched lazer and the patched niri.
   It names the cause of each late frame: your system, the game, or a PC that is too slow.
   The patched lazer has no scores and no pp, so use it only to find the cause.
3. **Trace the rest:** `--watch` for the picture, `--watch-sound` for the sound.

If the sound crackles with exclusive ALSA, see [what to try](audio-latency.md#if-it-crackles).

## Stable and osu-winello

Start stable, then run the same command.
The doctor checks the system and how the game runs, and skips what is only about lazer.
If lazer is open too, close it, as the doctor would check that one.

It finds the real stable in the Wine and the container of osu-winello, but was not tested while somebody plays. <!-- 2026-12-29, in a VM without a graphics card: osu-winello's Wine 11.22-1, prefix and yawl 0.8.2. -->
Wine from Lutris, Bottles or Steam should work too, as the game has the same name there (not tested).

## What the doctor checks

| Where | Checks | Examples |
|---|---|---|
| System | 14 | CPU and GPU clocks, heat, kernel, Wi-Fi, night light, USB hubs |
| Running game | 8 | Wayland or Xwayland, CPU cores, GPU, NVIDIA statistics, audio buffer, gamemode |

The doctor looks at your setup at one moment.
What only shows up while you play is on the main screen of the [live view](live-view.md): crackles, silence before hit sounds, tearing that stops and frames that the compositor drew itself.
Press `d` there for the doctor:

![The doctor page of the live view, with the checks of the system and of lazer](../images/doctor.png)

## Live view and traces

These show what happens while you play.
The [live view](live-view.md) shows the latency, the late frames and their causes:

```console
nix run github:rszyma/osu-perf-tools -- live
```

The traces are arguments of the doctor, and need the version from Nix:

```console
nix run github:rszyma/osu-perf-tools#doctor -- --watch-sound
```

| Argument | What it shows |
|---|---|
| `--watch-sound` | why the sound cut out, only with [exclusive ALSA](audio-latency.md) |
| `--watch` | which frames reached the display late, marked with `MISS` |

The first start takes longer: the live view compiles for some minutes, and the traces download up to 1.7 GiB.
The traces need root, and run until you press Ctrl+C.
The live view only asks for a password if niri runs as another user.

### Read the trace of the picture

Start the trace, and then play until it stutters:

```console
nix run github:rszyma/osu-perf-tools#doctor -- --watch
```

`--watch` prints a line for each frame that the compositor sent to the display and that came late, or that was unusual in another way.
Look for the lines with `MISS` at the time of your stutter.
The times are in us (1000 us are 1 ms), and `B` is the moment when the frame had to be ready: `B-300` is 0.3 ms before it, and `B+300` is 0.3 ms too late.

| In a line with `MISS` | What was late |
|---|---|
| `sent` is after `B` | the compositor sent the frame too late, so look at the steps before it in the live view |
| `sent` is before `B`, and `done` is after it | the kernel or the graphics driver took too long, see `stages` |
| both are before `B` | the driver or the display, although the frame was ready |

The four numbers after `stages` are the steps in the kernel: taking the frame, starting the work, waiting for the GPU, and setting up the display.
If the third one is the largest, the GPU was not done yet.

With VRR, the lines say `VRR` and never `MISS`, as the display waits for the frame.
