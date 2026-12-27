# Where the latency comes from

A key press in osu!lazer ("lazer" below) goes two ways: to your screen and to your ears.
On both, most of the time is spent waiting, not computing:

- **To the screen, the largest wait is often for the compositor,** the program that draws the desktop.
  It can hold a finished picture for almost a full refresh, about 16 ms at 60 Hz.
- **To the ears, it is the sound buffer.**
  The default of lazer is 20 ms, and [0.4 to 4 ms is possible](audio-latency.md), depending on the sound card.

Lazer itself needs 2.55 ms for a frame on the test laptop, and only 0.9 ms of that is the GPU.
So a faster graphics card would save little there.

This page is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer on Linux.
If you only want less of it, go to [what you can fix today](fixes.md).

## From the key press to the screen

First, the key press waits for the next game update, in which lazer reads your input and moves everything.
Then lazer draws the frame.
Last, the compositor picks the frame up and hands it to the display, which shows it at its next refresh.

On a 60 Hz display, the last step makes the difference:

| Step | Official lazer, 1000 fps | [Patched lazer](patches.md), 60 fps |
|---|---|---|
| Wait for the game update | 0.5 ms | almost none |
| Update and draw the frame | 2 to 3 ms | 2 to 3 ms |
| **Compositor and screen,** if the compositor draws early | **about 16 ms** | **about 16 ms** |
| **Compositor and screen,** if it draws late | **2 to 3 ms** | **2 to 3 ms** |
| **Total,** if it draws early | **about 20 ms** | **about 20 ms** |
| **Total,** if it draws late | **5 to 6 ms** | **5 to 6 ms** |

These are estimates for the typical case, based on the measurement below.

"Early" means right after a refresh.
A frame that is finished a moment later has missed its turn, so the screen shows an older one.
"Late" means just before the refresh, so the newest frame still gets in.
The 2 to 3 ms are for the [patched compositor](compositor.md).
GNOME and KDE [also draw late by themselves](fixes.md#which-compositors-draw-late), so they should be somewhere in between, but lazer is not measured there.

So both versions of lazer have about the same latency.
The difference is that the patched one needs only 60 fps for it, because of [frame pacing](low-frame-rate.md).

### Measured: 5.25 ms at 45 Hz

This is the patched lazer in the patched compositor, on a laptop from 2021:

| Step | Typical | Slowest 1 % |
|---|---|---|
| **From the game update to the screen** | **5.25 ms** | **6.18 ms** |
| the game updates | 0.47 ms | 0.82 ms |
| the update waits to be drawn | 0.29 ms | 0.93 ms |
| the CPU prepares the frame | 0.88 ms | 1.38 ms |
| the GPU draws it | 0.90 ms | 1.12 ms |
| the frame waits for the compositor | 0.66 ms | 1.52 ms |
| the compositor draws the desktop | 0.29 ms | 0.52 ms |
| the picture waits for the refresh | 1.74 ms | 2.03 ms |

The slowest 1 % are counted for each step alone, so that column does not add up.
They leave out the first 2 seconds after each start of a map or break, which are slower.

Even here, the longest step is a wait.
The last three steps, from the finished frame to the screen, take 2.7 ms together.

With a compositor that draws early, the same part took 24 ms on this laptop.
22 ms of that was only the wait for the next refresh, because one refresh takes 22.2 ms at 45 Hz.

Conditions:

- **5.25 ms:** 2026-12-26, 20,630 refreshes in maps, plugged in, on the [test laptop](low-frame-rate.md#tested-hardware).
- **24 ms:** the same day, 2.5 minutes with the official lazer at 360 fps, on battery.
  The two sessions differ in more than the compositor, so the difference is not an exact gain.

The [live view](live-latency-breakdown.md) shows these steps for your own computer.

## From the key press to the sound

A hit sound does not wait for a picture, so the screen and its refresh rate do not matter here.
The sound buffer does.
Even with a very small one of 2.2 ms, it is two thirds of the way:

| Step | Typical | Slowest 1 % |
|---|---|---|
| **From the key press to the sound card** | **2.71 ms** | **3.66 ms** |
| Linux and the compositor pass the key press to lazer | 0.32 ms | 0.73 ms |
| it waits for the next game update | 0.12 ms | 0.82 ms |
| lazer judges the hit | 0.38 ms | 0.88 ms |
| the audio thread starts the sound | 0.08 ms | 0.17 ms |
| **the sound waits in the buffer** (calculated) | **1.81 ms** | **2.18 ms** |

All the other steps together take only 0.9 ms.
So with the default buffer of 20 ms, almost the whole delay is the buffer.
[Audio latency](audio-latency.md) shows how to make the buffer smaller.

Conditions: the same session as the 5.25 ms above, with 2,088 key presses and exclusive ALSA (lazer plays straight to the sound card).
The slowest 1 % are counted for each step alone here too.

## What less latency does not change

**A late picture does not make your hits late.**
Lazer judges a key press in its next game update, and does not wait for the screen.
But if you react to what you see, you react later.

**The offset that lazer suggests is not a measurement of latency.**
It is the average of how early or late you hit, so your habits are in it too.
After a big change of the latency, your old offset can be wrong.

## What these numbers leave out

- **The keyboard and the mouse.**
  At 1000 reports per second, they add 0.5 ms on average, and at 125 they add 4 ms (calculated).
  How far a key moves until it counts adds more.
- **The display.**
  Its pixels need time to change.
- **The sound chip and the headphones.**
  With wires, that is little.
  Bluetooth adds tens of milliseconds.

One test covered the whole way to the sound: a microphone recorded the click of a mouse and the hit sound after it.
That took about 9 ms at 44.1 kHz, and about 7 ms at 192 kHz.
It is from March 2026, with exclusive ALSA and periods of 64 frames, and its raw data is not kept.

## Lazer and stable

The latency of osu!stable ("stable") is not measured yet, so this page cannot say which one is faster.
These differences are known:

| | Stable | Lazer |
|---|---|---|
| On Linux | runs in Wine | runs natively |
| Built-in offset | [osu-winello recommends its own](https://github.com/NelloKudo/osu-winello#installing-osu) | [15 ms on Windows, none on Linux](https://github.com/ppy/osu/blob/master/osu.Game/Beatmaps/FramedBeatmapClock.cs) |
| Slider starts, note lock | original rules | different, except with the [Classic mod](https://osu.ppy.sh/wiki/en/Gameplay/Game_modifier/Classic) |

So an offset from lazer on Windows does not fit lazer on Linux.
For the sound of stable, osu-winello has a [patched Wine with low latency](https://github.com/NelloKudo/osu-winello#features).

Two of the patches bring lazer closer to stable: ["Mouse before keys" and "Current song time"](patches.md#lazer).
