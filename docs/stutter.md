# Stutter, delay and sound problems

This page helps you find out why osu!lazer ("lazer" below) stutters on Linux, reacts late or has sound problems.
The tools are part of [osu-perf](../README.md), a research project about its latency and stutter.
Most checks work with the official lazer, on any desktop, and many of them also with [stable/winello](#stable-and-osu-winello).

## Run the doctor

The doctor checks your system and the running game, and changes nothing.
Start the game first, so that the doctor can check it too.

**On any Linux system, without installing anything.**
It is one script that needs only Python 3.8 or later, which most distributions already have:

```console
curl -fLO https://raw.githubusercontent.com/rszyma/osu-perf/main/doctor/doctor.py
python3 doctor.py
```

**With [Nix](getting-started.md#1-install-nix),** you also get the live view and the traces, which the script alone does not have:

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

![The doctor, with its checks of the system and of lazer](../images/doctor.png)

### Find more: the live view and the patches

The doctor looks at settings.
To see what happens in each frame, use the **live view** (`--live`): it runs next to lazer, and shows the latency, each late frame and what made it late.
How much it can find depends on what tells it about the frames:

- **Official lazer on your desktop:** the sound, clocks and temperatures.
- **With the [patched compositor](compositor.md) (niri):** also when each frame reached the screen, so it finds the late ones. This works with the official lazer, so scores count.
- **With the patched lazer:** also each step inside the game, such as the update, the drawing and the GPU, so it can say which one made a frame late.
- **With both:** everything, from the key press to the screen and to the sound card.

## What the live view shows on which desktop

The live view starts on any desktop.
What it can show depends on what you use:

| | Official lazer | Patched lazer |
|---|---|---|
| Patched compositor (niri) | the latency from the finished frame to the screen, late frames, sound | everything |
| Other Wayland desktops, such as KDE and GNOME | sound, clocks and temperatures, no latency | the latency, late frames and their causes, sound. What the desktop does with a frame is one step |
| X11 | sound, clocks and temperatures, no latency | the same as the official lazer |

On other Wayland desktops, the patched lazer needs frame pacing for this, and the desktop has to tell when it shows a frame ([`wp_presentation`](https://wayland.app/protocols/presentation-time)).
We did not test it on KDE and GNOME yet.

## Find the reason

The doctor (`osu-perf doctor`) has more than 20 checks, and suggests a fix for most problems that it finds:

| Where | Checks | Examples |
|---|---|---|
| System | 18 | CPU and GPU clocks, power, heat, timers, kernel preemption, gamemode, Wi-Fi power saving, night light, USB hubs |
| Running game | 6 | thread priorities, CPU cores, the GPU, audio buffer, environment variables, gamemode |
| Measured while you play | 4 | direct scanout (the display reads the frames of lazer without an extra copy), timing of the patched compositor, sound that cuts out, silence at the start of hit sounds |

During play, the live view records each late frame, says which part was slow, such as the CPU, the GPU, or the compositor,
and suggests what is wrong.
With the patched lazer, it also says why a step was slow:

- something else used the CPU, and the game had to wait
- .NET paused the game to clean up its memory
- a thread of the game slept, for example to wait for a driver

With any lazer, the live view shows how much sound was left in the buffer of the sound card.
It marks each time that the sound cut out.
With exclusive ALSA, it also shows how long a sound waits for the sound card, and how much of the buffer the card needs.
With the patched lazer and frame pacing on Wayland, this covers the whole way of a key press: until lazer judges the hit, and until its sound reaches the sound card.
The patched niri adds its own part, from when Linux got the press.
If that happened in your last play, the launcher tells it next to "Buffer", with what to try.
The live view cannot explain every stutter: some stay "unknown", and then the kernel traces of the doctor can help.

"Launch with live view" in the menu of the launcher starts lazer together with the live view.
It keeps a recording of the last session, which you can open again or send to somebody who helps you.

![The live view after a session, with the latency, the late frames and their causes](../images/live.png)

It can also show a single frame, and which step made it late:

![One late frame, with the time of each step](../images/frame.png)

### Stable and osu-winello

The doctor also finds stable while it runs in Wine, for example from [osu-winello](https://github.com/NelloKudo/osu-winello).
You get the checks of the system, and four of the running game: the CPU cores it may use, the GPU, the sound and gamemode.
The doctor leaves out what is only about lazer.
If both run, it checks lazer. For stable, add `--pid` and the number of its process.
The live view does not work with stable.
So far, this is only tested with a stand-in for the game, not with a real osu-winello.

## Why stutters happen

In our experience, most stutters come from software and can be fixed there.
The cause is a bug, or a default that does not fit games.
Often, a setting that fixes it already exists, but is off by default.

Examples that we found during this project:

| Where | What went wrong | Fix |
|---|---|---|
| Lazer | garbage collections paused all threads for about 1 ms, about 3 times per second | a setting of .NET and a patch, both in the patched lazer |
| Graphics driver (Mesa) | it freed spare buffers too soon, and each new one could cost a frame | a patch: "Patched Mesa" in the launcher |
| GPU driver | the GPU clocks down between frames, so each frame takes longer | a setting: the power level |
| GPU driver (some AMD integrated GPUs) | at 45 Hz, the GPU of the test laptop went to sleep between frames, and each frame took about 1.2 ms longer. The power level `high` does not prevent it | a debug switch of the driver (`amdgpu_gfxoff`), which needs root. The live view tells when the GPU sleeps |
| Two graphics cards | lazer ran on the NVIDIA card, and the display was on the integrated GPU. Each frame was copied, which added more than 1 ms | run lazer on the GPU with the display. The doctor checks this while lazer runs |
| Compositor | it started too early, which adds latency, or too late, which drops frames | a patch and a setting in the [patched compositor](compositor.md) |
| Linux, CPU clocks | the CPU clocks up slowly for short bursts of work | a setting: the CPU governor |
| Linux scheduler | on a busy CPU, lazer waits for other programs | a shorter time slice, which the patched lazer asks for |
| Linux, clock (TSC) | on 12 of 16 boots of the test laptop, the kernel measured the fast clock of the CPU wrongly and used a slow one. Each look at the time then took about a microsecond | kernel parameters, which depend on the computer |
| Wi-Fi driver (rtw88, for some Realtek cards) | with power saving on, it blocked a CPU for about 3.3 ms each time it woke the card. The sound of lazer cut out 24 times in 7 minutes on the test laptop, with a buffer of 1.5 ms. Frames can come late too | a setting: turn off Wi-Fi power saving while you play. After that, the sound cut out once in 2 minutes |
| Night light (gammastep, redshift) | reported by a player: it can stop direct scanout, so the compositor draws each frame again | turn it off while you play |
| gamemode | it can limit lazer to a few CPU cores | a setting: `pin_cores=no` |

A computer that is too hot, or too slow for the game, also stutters.
Fewer frames are less work: on the test laptop, the GPU is busy about 4 % of the time at 45 fps, and about 84 % at 1000 fps.
This is [calculated from the time per frame](low-frame-rate.md#a-big-win-for-laptops-and-other-mobile-devices), and we did not measure the heat yet.
Without [frame pacing](low-frame-rate.md), fewer frames also mean more input lag.

## Frame pacing stutters more on a badly configured system

[Frame pacing](low-frame-rate.md) is a part of the patched lazer: it draws one frame per refresh, and finishes it just before the display needs it.
If something holds lazer up for a millisecond or two, the frame can miss its refresh, and you see the previous one again.
At 1000 fps, a slightly older frame would be ready instead, so the same delay is harder to see.

After late frames, lazer starts to draw earlier.
This hides small delays, but not a CPU that stays at a low clock or a driver that drops frames.
Most of these problems can be fixed, and the [doctor](#find-the-reason) looks for them.
