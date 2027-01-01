# The live view: find late frames and their cause

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| 🟡 [see what it shows](#what-it-shows-on-your-setup) | ✅ best in the [patched niri](patched-niri.md) |

The live view records while you play osu!lazer on Linux.
It shows which frames came late, which step made them late, and when the sound cut out.

Run the [doctor](doctor.md) first, as it is easier.
With stable, it shows the sound and the clocks, but not the steps of a frame.

The whole session, with a mark at each stutter and its cause:

![The live view after a session of 7 minutes at 60 Hz: a chart of the picture latency, rows for stutter, cause, scanout and xrun risk, and below it the causes of the 4 late frames](../images/live.png)

One late frame, with the time of each step next to the usual one:

![The live view zoomed in on single frames: one frame came a refresh late, and a list shows how long each step of it took in lazer, niri and the monitor](../images/frame.png)

## Start it

You need Nix with flakes. The page of the [launcher](launcher.md#install-nix) tells how to install it.

- **With the launcher:** pick "Launch with live view" in the menu of the [launcher](launcher.md#start-it).
- **For a lazer that already runs:** `nix run github:rszyma/osu-perf-tools -- live`.
  To also see the steps inside a patched lazer (`[+log]` or `[+log, +perf]`), start the launcher with `OSU_FRAMEWORK_FRAME_LOG=$HOME/.cache/osu-perf/frames.jsonl`.

Play a map, then go back to the terminal.
How much you see depends on your lazer and your desktop.

## How to read the chart

Each column is a "candle", like in a stock chart, and combines all frames of some seconds:

- **The thick part** has the middle half of the frames, so this is how the game feels most of the time.
- **The thin lines** above and below it reach to the slowest and the fastest frame.

Lower is faster, and shorter is smoother.
The ideal is a flat row of short, thick bars with hardly any thin lines:

```text
  good                a few slow frames     uneven all the time   something changed

                          │                   │ ╷ │ │ ╷                     ╷╷╷╷╷
                          │     │             ┃ ┃ │ ┃ ┃                     ┃┃┃┃┃
                          │     │             ┃ ┃ ┃ ┃ ┃                     ╹╹╹╹╹
  ╷╷╷╷╷╷╷╷╷╷╷╷        ╷╷╷╷│╷╷╷╷╷│╷╷           ┃ ┃ ┃ ┃ ┃               ╷╷╷╷╷
  ┃┃┃┃┃┃┃┃┃┃┃┃        ┃┃┃┃┃┃┃┃┃┃┃┃┃           ╹ ╹ ╹ ╹ ╹               ┃┃┃┃┃
```

| What you see | What it means | What to do |
|---|---|---|
| short bars, all at the same height | every frame is about equally fast | nothing |
| a long thin line here and there | a few slow frames, often at the start of a map | nothing, if "stutter" has no number there |
| long thin lines in most columns | something disturbs the game again and again | close other programs, press `d` |
| tall thick bars | the latency changes all the time, so movement feels uneven | press `d`, and try [tearing](latency.md#tearing) or [JIT VSync](latency.md#jit-vsync) |
| the bars move up and stay there | something changed: clocks, heat, or how the compositor shows the game | look at the row "scanout" and for "CPU slowed down" in the settings, press `d` |
| `▲` | a frame was too slow for the chart | press `n` |

A thin line alone is not a stutter: only a number in the row "stutter" is a frame that came late.
The line "Jumps" below the chart counts frames that came on time, but were a whole refresh older than the others. Many of them feel as bad as stutter.
Columns with more time also have longer lines, so press `+` before you compare.
Press `z` to see small differences: the chart then only shows the range of your frames in maps, for example 2 to 7 ms.
If most of what you see is outside of maps, that counts too.
It does not start at 0 then, so a bar twice as high is not twice the latency.

## From a stutter to its cause

**1. Look at the whole session.**
A number in the row "stutter" marks a late frame.
The list below the chart sorts them by cause.

**2. Open one late frame.**
Press `n` for the next stutter, and `Enter` for its single frames.
Compare "this frame" with "session ~", the median of the whole session: the step that took much longer is the cause.
A colored number is an outlier: much longer than the usual ups and downs of this step, or by a good part of a refresh.
With several frames in a column, "column max" is the longest of them, and "slow of 90" counts how many of its 90 frames were much slower than usual in this session.
An even session has none, and outside of maps they are not counted (`-`). Many mean that something disturbed the game again and again there.
If a step is slow in the whole session, that count stays low. Its median is red then, if it takes more than half a refresh.

**3. Find out why.**
Go back with `Esc`.
Next to the cause, the list often names the reason, such as a slow CPU governor, and a line with 💡 shows a known fix.
Press `d` for the doctor, fix its warnings, and play the same map again.

## The causes

The row "cause" has the first letter of each:

| Cause | What happened | What to do |
|---|---|---|
| **C**PU too slow | an update or the drawing took too long | `d`: CPU clocks, heat |
| **G**PU too slow | the GPU took too long | `d`: GPU clocks, heat |
| **W**aited for CPU | something else used the CPU | see the reason next to it |
| **M**emory cleanup | .NET paused the game | rare in the patched lazer |
| **B**locked | a thread of the game slept | no known fix |
| **F**reeze | no new frame for several refreshes | no known fix |
| **H**anded over late | the GPU was done, but the compositor got the frame late | no known fix |
| **J**ust too late | finished, but missed the refresh | see the reason next to it |
| **N**iri too slow | the compositor was late | `d`: clocks. If it happens often, the line "niri missed" in the settings tells by how much to raise the headroom |
| **D**isplay late | shown too late | [trace it](doctor.md#read-the-trace-of-the-picture) with the doctor |
| **S**low game | no new frame in time | the patched lazer tells why |
| **U**nknown | no step was slow | [trace it](doctor.md#read-the-trace-of-the-picture) with the doctor |

## When a rare stutter stays

These tricks found a pause in the NVIDIA driver that hit only 1 of 341 frames:

- **Do not trust averages.** Even "slowest 1 %" hides a peak that rare.
- **Look for a rhythm.** The same number of frames between two peaks points to a counter, and the same time to a timer.
  The live view shows a line "Regular peaks" if it finds one.
- **Play the same map twice.** Peaks at the same places come from the map, such as sliders which appear, and not from your system.
- **Keep the PC quiet.** Close the browser, Discord, downloads and builds.
- **Change one thing at a time,** and record a session before and after.
- **Try it without the game.** If a small test program has the same pause, the game is not the cause.

## The rows of the chart

| Row | What it shows | Good |
|---|---|---|
| Picture latency | from a mouse move to the screen on average: the wait for the next game update that is shown, then lazer and the compositor | short bars, low and flat |
| stutter | how many refreshes the longest frame stayed | no number |
| scanout (only in the patched niri) | `╱` direct with [tearing](latency.md#tearing), or with Adaptive VSync a late frame which tore, `▪` direct, `■` drawn again by the compositor | `╱` or `▪` |
| xrun risk | how close the sound came to an xrun, when it cuts out | low bars, no `!` or `x` |

With the patched lazer, the tip to use a larger buffer only counts crackles in maps, from 2 seconds after a start or a pause.
In menus nobody plays, and a larger buffer hardly helps while lazer loads.

The sound can crackle in two ways:

- `!` means that lazer refilled the buffer too late: the sound card had already read that part.
  You do not always hear it, and the system reports no xrun.
- `x` means that the buffer ran empty and the sound cut out (an "xrun").

With the launcher and [exclusive ALSA](audio-latency.md), the line "BASS at worst" below the audio buffer tells why it got tight, also for the official lazer.
BASS is the sound library of lazer:

- **It woke up late:** something kept it from starting, such as another program, a driver or the sound card.
- **It mixed for long, on a CPU:** it had too much to do, such as many sounds at once.
- **It mixed for long, but hardly on a CPU:** something interrupted it, or it waited for a lock.

Gray is outside of maps, where late frames do not count.

### Details of some rows

- **A gray `?`** is a step that nobody told the live view about.
  The line next to it says what you need for it: the patched lazer `[+log]` or the patched niri.
- **The settings** only show what you can improve, marked with 💡. `Tab` shows all of them, and `Esc` closes them again.
- <a id="the-gpu-sleeps"></a>**"sleep"** in the settings only shows up if an AMD GPU turns itself off between the frames, so that each one takes longer.
  The settings are in the list below the chart.
  The command that keeps the GPU awake is next to it, ready to copy. It lasts until you reboot, and costs battery.
- **"tearing"** in the settings only shows up if some frames tore and others did not.
  On an AMD GPU, it also tells if the video memory was nearly full, as the driver can then refuse to tear: how much is used now, and the most while you played.
- **"Compositor VSync"** is not a fault.
  Lazer has your move almost at once, but without tearing, the compositor (the program that draws the desktop) shows only one frame per refresh, even with VSync off in lazer.
  At 180 Hz, that is 2.8 ms on average (calculated).
  Your hits and their sound do not wait for it.
  With tearing, or when lazer is too slow for the monitor, it is called **"waits for next frame"**, and more fps make it shorter.
- **"Regular peaks"** only shows up if one step takes longer again and again at the same distance, such as every 340 frames.
  This points to a timer, a driver, another program or the map: sliders which appear cost lazer more time, and they often come on the beat.
- **"Offset drift"** tells if the offset stayed the same during a map: how much later or earlier than usual the screen shows each position of the song.
  It compares whole seconds, and shows the difference between the earliest and the latest one of a map.
  "The song clock shifted" means that the song and the circles moved together, for example after the sound cut out.
  "The picture latency changed" means that only the picture came later or earlier.
  It needs the patched lazer, `[+log]` or `[+log, +perf]`, and about 30 seconds of a map. It is not your hit error, and it cannot hear the sound itself.
- **"On the way to niri"** starts when the GPU has finished the frame, and ends when the compositor has it.
  The graphics driver, the connection or the compositor can take this time, and the live view cannot tell which.
- **"VSync wait"** is a finished frame that waits until the compositor starts to draw, just before the refresh.
  Starting sooner would not show the frame sooner.
  With JIT VSync, it shows how well lazer hits that moment: the closer to 0, the better, as long as no frames come late.
  With tearing, it is almost 0.
  A frame that came just too late waits here for the next refresh.
- **"Safety margin"** is how early niri was done, on purpose: it starts a bit early, so that no frame comes too late.
- **"Monitor blanking"** is the pause between two pictures, in which nothing can change anymore.
  It depends on the display mode, so you can compare HDMI with DisplayPort, or two monitors.
  It is usually less than 1 ms, so more Hz help much more, in "compositor VSync".
- **"VRR"** counts the refreshes which became longer because a frame came late, with the patched niri.
  They are no stutter, as the monitor waited only for a short time.
  "Before niri" is lazer, the GPU or its driver, "in niri" is niri itself, and "after niri" is the driver or the monitor.
  In such a frame, a yellow "safety margin" of 0.00 means that niri was not done in time.
- **"Waits for niri"** and **"waits for input thread"** are the way of a key press: from the kernel until the compositor sent it on, and then until lazer has read it.
  Only the patched niri can tell them.
- **"Picture latency"** is the input lag of what you see: from a mouse move until the monitor starts to show it.
  The mouse and the monitor itself are not included.
  It is for a move at any moment, on average, also if you did not move.
- **"Sound latency"** is the input lag of what you hear: from a key press until the sound card plays the hit sound.
  The keyboard, the DAC (the chip that turns the sound into a signal) and its own buffer, and the headphones or speakers are not included.
- **"On its way over USB"** is only there with a USB DAC: this sound has left the buffer, but is not in the DAC yet.
  The driver estimates it, and the live view shows the average. It is about as much as the buffer holds, so a smaller buffer helps twice.
- **The scale of the chart** goes up to two refreshes or more.
  With tearing, it fits your latency if that is lower, so that you can see small differences. `▲` is a frame above it.
- **"≈"** is calculated, all other numbers are measured.
- **"(Td 0.002ms)"** is the largest time difference to a second measurement of the same time.
  For the picture, it compares the times of lazer in maps with those of the patched niri. One frame that took long on the way to niri also makes it large. For the sound, it compares how full the buffer really was with the calculated steps.
  A small number does not prove everything: both get the time when the frame was shown from the same source, and the way of a key press to the audio thread is measured only once.
  "(Td ?)" means that nothing measured it a second time, for example without the patched niri or without exclusive ALSA from the launcher.
- **"session ~"** is the median of the whole session: half of the frames are faster, and half are slower.
  Each step has its own, so the steps do not add up exactly. "Slowest 1 %" and "max" are the same way.
- **"Time until visible"** adds the way down to the middle of the screen ("reaches screen middle"), 2.8 ms at 180 Hz.
  The picture is sent line by line, so the top shows earlier and the bottom later.
  This is calculated: some monitors collect the whole picture first and are slower.
  Use it to compare JIT VSync with tearing.
  It is missing when the refresh rate is only a guess.
- **"Monitor delay"** is always `?`: how long the monitor works on the signal, and how fast its pixels change.
  A monitor could tell both in its EDID (what a monitor tells the PC about itself), but almost none does.
  The first part is known for 1 of 1949 models with 20 to 39 inches from 2023 or later, in the [EDID collection of linuxhw](https://github.com/linuxhw/EDID).
  Not one monitor of that collection tells the second.
  On an OLED it can be about 1 ms, on the LCD of a normal laptop much more than 10 ms.
  Look for a review that measured your monitor, or use a high-speed camera.

On NVIDIA, "picture latency" and "time until visible" can be too low: the driver tells when it took the frame, and the monitor can start to draw it later.
With the late cursor, the cursor in a map is 0.2 to 0.3 ms newer than these numbers.

## The keys

| Key | What it does |
|---|---|
| `←` and `→` | move |
| `↑` and `↓` | scroll, also with the mouse wheel: first the chart gets smaller, then the lines below it move |
| `n` and `N` | next or previous stutter |
| `+` and `-` | zoom |
| `z` | fit the height of the chart to your frames in maps, or show it from 0 again |
| `Enter` and `Esc` | single frames, and back |
| `s` and `S` | next or previous key press with a hit sound |
| `Tab` | all steps of the picture and the sound, and all settings |
| `d` | the doctor |
| `?` | all keys, and what the chart and the steps mean |

<a id="the-sound"></a>
## What it shows on your setup

The sound, the clocks and the temperatures work everywhere.
The frames depend on who reports them:

| Desktop | Official lazer | Patched lazer `[+log]` or `[+log, +perf]` |
|---|---|---|
| [Patched compositor](patched-niri.md) (niri) | 🟡 late frames, latency after the GPU | ✅ everything |
| Other Wayland desktops | ❌ no frames | 🟡 late frames, causes, latency (best effort) |
| X11 | ❌ no frames | ❌ no frames |

### Other desktops

The live view is only well tested with the [patched niri](patched-niri.md), which tells exactly what happens to each frame.
Everywhere else, such as on KDE, GNOME or the normal niri, it is best effort:
the numbers come from the patched lazer alone, and should generally be right, but some can be wrong.
It was not tried on a real KDE or GNOME yet.

One case that it cannot tell apart: tearing with about as many fps as your monitor has Hz looks like "compositor VSync".

If something looks wrong there, please open an issue and say which desktop you use.

**`[+log]`** is the official code with only a log of its frames, and no latency patches.
Pick it in the launcher to find out what makes the official lazer stutter. It has no scores.

**Stable/winello** is like the official lazer in this table, but late frames in the patched niri are not tested with it.

The patched lazer also shows the way of a key press to the sound card.
Without just-in-time VSync, only the cause "Just too late" is missing: such frames show as "Unknown".

## Keep or send a session

The launcher keeps the last session in `~/.cache/osu-perf/last-session.jsonl`, until you play the next one.
Copy it to keep or send it.
It also has your versions of the kernel and the graphics driver, and the boot options about graphics and preemption, but no other boot options.
To open it:

```console
nix run github:rszyma/osu-perf-tools -- live --last
```

For a copy, give its path instead of `--last`.
