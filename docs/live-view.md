# The live view: find late frames and their cause

The live view records while you play osu!lazer on Linux.
It shows which frames came late, which step made them late, and when the sound cut out.

Run the [doctor](doctor.md) first, as it is easier.
With stable, it shows the sound and the clocks, but not the steps of a frame.

[Back to osu-perf-tools](../README.md)

## Start it

You need [Nix with flakes](launcher.md#install-nix).

- **With the launcher:** pick "Launch with live view" in the [menu](launcher.md).
- **For a lazer that already runs:** `nix run github:rszyma/osu-perf-tools#doctor -- --live`.
  For the patched lazer, turn on "Frame log" in the launcher first.

Play a map, then go back to the terminal.
How much you see [depends on your lazer and your desktop](#what-it-shows-on-your-setup).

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
| tall thick bars | the latency changes all the time, so movement feels uneven | press `d`, and try [tearing](tearing.md) or [JIT VSync](low-frame-rate.md) |
| the bars move up and stay there | something changed: clocks, heat, or how the compositor shows the game | look at the row "scanout", press `d` |
| `▲` | a frame was too slow for the chart | press `n` |

A thin line alone is not a stutter: only a number in the row "stutter" is a frame that came late.
Columns with more time also have longer lines, so press `+` before you compare.

## From a stutter to its cause

**1. Look at the whole session.**
A number in the row "stutter" marks a late frame.
The list below the chart sorts them by cause.

**2. Open one late frame.**
Press `n` for the next stutter, and `Enter` for its single frames.
Compare "this frame" with "typical": the step that took much longer is the cause.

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
| **N**iri too slow | the compositor was late | `d`: clocks |
| **D**isplay late | shown too late | [trace it](doctor.md#live-view-and-traces) |
| **S**low game | no new frame in time | the patched lazer tells why |
| **U**nknown | no step was slow | [trace it](doctor.md#live-view-and-traces) |

## When a rare stutter stays

These tricks found a [pause in the NVIDIA driver](fixes.md#turn-off-the-statistics-of-the-nvidia-driver) that hit only 1 of 341 frames:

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
| Latency | from an input to the screen on average: the wait for the next game update that is shown, then lazer and the compositor | [short bars, low and flat](#how-to-read-the-chart) |
| stutter | how many refreshes the longest frame stayed | no number |
| scanout (only in the patched niri) | `━` direct, `▪` direct with [tearing](tearing.md), `■` drawn again by the compositor | `━` or `▪` |
| audio buffer | how full the buffer of the sound card stayed | high bars, no `x` |

An `x` means that the sound cut out (an "xrun"), which you hear as a [crackle](audio-latency.md#if-it-crackles).
Gray is outside of maps, where late frames do not count.

### Details of some rows

- **"move waits for frame"** is not a fault.
  Lazer has your move almost at once, but with VSync, the monitor takes only one frame per refresh.
  At 180 Hz, that is 2.8 ms on average (calculated).
  Your hits and their sound do not wait for it.
- **"Regular peaks"** only shows up if one step takes longer again and again at the same distance, such as every 340 frames.
  This points to a timer, a driver, another program or the map: sliders which appear cost lazer more time, and they often come on the beat.
- **"On the way to niri"** starts when the GPU has finished the frame, and ends when the compositor has it.
  The graphics driver, the connection or the compositor can take this time, and the live view cannot tell which.
- **"Input to monitor"** ends when the monitor starts to show the frame.
- **"Time until visible"** adds the way down to the middle of the screen, 2.8 ms at 180 Hz.
  Use it to compare JIT VSync with tearing.
  It is missing when the refresh rate is only a guess.

On NVIDIA, the last two can be too low: the driver tells when it took the frame, and the monitor can start to draw it later.
With the late cursor, the cursor in a map is 0.2 to 0.3 ms newer than these numbers.

## The keys

| Key | What it does |
|---|---|
| `←` and `→` | move |
| `n` and `N` | next or previous stutter |
| `+` and `-` | zoom |
| `Enter` and `Esc` | single frames, and back |
| `s` and `S` | next or previous key press with a hit sound |
| `Tab` | all steps of the picture and the sound |
| `d` | the doctor |
| `?` | all keys, and how to read the chart |

<a id="the-sound"></a>
## What it shows on your setup

The sound, the clocks and the temperatures work everywhere.
The frames depend on who reports them:

| Desktop | Official lazer | Patched lazer |
|---|---|---|
| [Patched compositor](patched-niri.md) (niri) | late frames, latency after the GPU | everything |
| Other Wayland desktops | no frames | late frames, causes, latency (not tested on KDE and GNOME) |
| X11 | no frames | no frames |

**Stable/winello** is like the official lazer in this table, but late frames in the patched niri are not tested with it.

The patched lazer also shows [the way of a key press to the sound card](measurements.md#from-the-key-press-to-the-sound).
Without just-in-time VSync, only the cause "Just too late" is missing: such frames show as "Unknown".

## Keep or send a session

The launcher keeps the last session in `~/.cache/osu-perf/last-session.jsonl`, until you play the next one.
Copy it to keep or send it.
To open it:

```console
nix run github:rszyma/osu-perf-tools#doctor -- --live ~/.cache/osu-perf/last-session.jsonl
```
