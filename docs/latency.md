# Where the latency comes from

This page follows a key press in osu!lazer ("lazer" below) on Linux, until you see it on the screen and hear it.
It is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer.

## In short

- **On the screen, the compositor often adds the most** (the program that draws the desktop).
  If it draws right after a refresh, the finished picture waits almost a full refresh: about 16 ms at 60 Hz.
- **In the sound, it is the buffer.**
  The default of lazer is 20 ms, and [2 to 4 ms is possible](audio-latency.md).
- **Hits do not wait for the screen.**
  Lazer judges a key press in its next game update, also if the picture comes late.
- **A faster GPU saves little.**
  When a frame starts matters more than how fast it is drawn.

[What you can do about it](fixes.md)

## From the key press to the screen

These are the steps, with what they cost on a 60 Hz display:

| Step | Official lazer, at 1000 fps | [Patched lazer](patches.md), at 60 fps | Source |
|---|---|---|---|
| The key press waits for the next game update | 0.5 ms on average | only if an update is running | estimate |
| Lazer updates, draws, and the GPU finishes the frame | 2 to 3 ms | 2 to 3 ms | estimate, the laptop below needed 2.55 ms |
| The frame waits for the compositor, and then for the screen | 17 ms, if the compositor draws right after a refresh | 2 ms with the [patched compositor](compositor.md) | estimate, measured at 45 Hz below |

The compositor makes the same difference for both: with the patched one, the official lazer also gets to about 2 ms in the last step.
[GNOME and KDE](fixes.md#which-compositors-draw-late) draw late by themselves, so they are somewhere in between.
We did not measure lazer there.

### Measured: 5.25 ms at 45 Hz

The patched lazer in the patched compositor, on a [laptop from 2021](low-frame-rate.md#tested-hardware) (2026-12-26, 20,630 refreshes in maps):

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

On the same laptop, but with a compositor that draws right after the refresh, the official lazer needed **24 ms** only from the finished frame to the screen (2.5 minutes on battery, 360 fps).
22 ms of that was waiting for the next refresh, which takes 22.2 ms at 45 Hz.
The two sessions differ in more than the compositor, so do not take the difference as an exact gain.

You can see these steps for your own computer in the [live latency breakdown](live-latency-breakdown.md).

## From the key press to the sound

Hit sounds do not wait for a picture.
Measured on the same laptop, with the patched lazer, the patched compositor and exclusive ALSA with a buffer of 2.2 ms (2026-12-26, 2,088 key presses):

| Step | Typical | Slowest 1 % |
|---|---|---|
| **From the key press to the sound card** | **2.71 ms** | **3.66 ms** |
| Linux and the compositor hand the key press to lazer | 0.32 ms | 0.73 ms |
| it waits for the next game update | 0.12 ms | 0.82 ms |
| lazer judges the hit | 0.38 ms | 0.88 ms |
| the audio thread starts the sound | 0.08 ms | 0.17 ms |
| the sound waits in the buffer of the sound card (calculated) | 1.81 ms | 2.18 ms |

So even with such a small buffer, the buffer is two thirds of the way.
By default, lazer plays through the sound server of the desktop, with a buffer of 20 ms.

## What these numbers leave out

- **The keyboard and the mouse.**
  One that reports 1000 times per second adds 0.5 ms on average, and one with 125 adds 4 ms (calculated).
  How far a key moves until it counts adds more.
- **The display.** Its pixels need time to change.
- **The sound chip and the headphones.**
  With wires, that is little.
  Bluetooth adds tens of milliseconds.

One test had the whole way, from the click of a mouse to the hit sound, recorded with a microphone (March 2026, exclusive ALSA with periods of 64 frames).
It took about 9 ms at 44.1 kHz, and about 7 ms at 192 kHz.
Its raw data is not kept.

## What less latency does not change

- **Hits are not judged by the picture.**
  So a slow display or compositor does not make your hits late by itself.
  But if you react to what you see, you react later.
- **The offset that lazer suggests is no measurement of latency.**
  It is the average of how early or late you hit, so it also has your habit in it.
  After a big change of the latency, your old offset can be wrong.

## Lazer and stable

We did not measure the latency of stable yet.
What is known to differ:

| | Stable | Lazer |
|---|---|---|
| On Linux | runs in Wine. osu-winello has a [patched Wine for low sound latency](https://github.com/NelloKudo/osu-winello#features) | runs natively |
| Offset | osu-winello [recommends a global offset of its own](https://github.com/NelloKudo/osu-winello#installing-osu), because of Wine | [15 ms are built in on Windows, and none on Linux](https://github.com/ppy/osu/blob/master/osu.Game/Beatmaps/FramedBeatmapClock.cs). So an offset from Windows does not fit |
| Rules for hits, such as slider starts and note lock | the original ones | different, unless you play with the [Classic mod](https://osu.ppy.sh/wiki/en/Gameplay/Game_modifier/Classic) |

Two of the patches bring lazer closer to stable: [Mouse before keys and Current song time](patches.md#lazer).
