# Where the latency comes from

When you move the cursor or press a key in osu!lazer, you see it on the screen, and you hear your hits.
On both ways, most of the time is waiting:

- **To the screen, for the compositor,** the program that draws the desktop.
  On Hyprland, niri and Sway, a finished frame waits about 16 ms there at 60 Hz.
  GNOME and KDE [are faster by themselves](fixes.md#which-compositors-draw-late).
  **Recommended: the [patched niri](patched-niri.md),** with only 2 to 3 ms and a clean picture.
  [Tearing](fixes.md#tearing) can be even faster (not measured), but you see a line across the picture.
- **To the ears, for the sound buffer.**
  The default of lazer is 20 ms, and [0.4 to 4 ms is possible](audio-latency.md), depending on the sound card.

If you only want less of it, see [what you can fix today](fixes.md).

[Back to the wiki](../README.md)

## From your input to the screen

The cursor, with a tablet or a mouse, takes the same way as the key presses, because lazer draws both into the same frame.
On a 60 Hz display (estimates, based on the measurement below):

| Step | Official lazer, 1000 fps | [Patched lazer](patches.md), 60 fps |
|---|---|---|
| Wait for the game update | 0.5 ms | almost none |
| Update and draw the frame | 2 to 3 ms | 2 to 3 ms |
| **Compositor and screen,** if the compositor draws early | **about 16 ms** | **about 16 ms** |
| **Compositor and screen,** if it draws late | **2 to 3 ms** | **2 to 3 ms** |
| **Total,** early | **about 20 ms** | **about 20 ms** |
| **Total,** late | **5 to 6 ms** | **5 to 6 ms** |

"Early" means right after a refresh, so your frame has to wait for the next one.
"Late" means just before the refresh, and the 2 to 3 ms are for the [patched compositor](patched-niri.md).
GNOME and KDE [also draw late](fixes.md#which-compositors-draw-late), but are not measured.

Both versions of lazer have about the same latency, but the patched one needs [only 60 fps](low-frame-rate.md) for it.

### Measured: 5.25 ms at 45 Hz

The patched lazer in the patched compositor, on the [test laptop](low-frame-rate.md#tested-hardware):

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

The last three steps take 2.7 ms.
With a compositor that draws early, they took 24 ms on the same laptop.

2026-12-26, 20,630 refreshes in maps, plugged in.
The slowest 1 % are counted for each step alone, without the first 2 seconds of a map.
The 24 ms are from another session, with the official lazer on battery, so the difference is not an exact gain.

## From the key press to the sound

A hit sound does not wait for a picture, only for the buffer.
Even a very small one of 2.2 ms is two thirds of the way:

| Step | Typical | Slowest 1 % |
|---|---|---|
| **From the key press to the sound card** | **2.71 ms** | **3.66 ms** |
| Linux and the compositor pass the key press to lazer | 0.32 ms | 0.73 ms |
| it waits for the next game update | 0.12 ms | 0.82 ms |
| lazer judges the hit | 0.38 ms | 0.88 ms |
| the audio thread starts the sound | 0.08 ms | 0.17 ms |
| **the sound waits in the buffer** (calculated) | **1.81 ms** | **2.18 ms** |

From the same session as the 5.25 ms, with 2,088 key presses and [exclusive ALSA](audio-latency.md).

## What less latency does not change

- **A late picture does not make your hits late.**
  Lazer judges a key press without waiting for the screen.
  But if you react to what you see, you react later.
- **The offset that lazer suggests is not a measurement of latency.**
  It is the average of how early or late you hit.
  After a big change of the latency, your old offset can be wrong.

## What these numbers leave out

- **The keyboard, the tablet and the mouse:** 0.5 ms on average at 1000 reports per second, and 4 ms at 125 (calculated).
- **The way down the screen:** the display draws the picture from top to bottom.
  It reaches the middle about 8 ms later at 60 Hz, and 3 ms later at 180 Hz (calculated).
  Only [tearing](fixes.md#tearing) skips that.
- **The pixels of the display:** they need time to change.
- **The sound chip and the headphones:** Bluetooth adds tens of milliseconds.

## Lazer and stable

The latency of osu!stable is not measured yet.
These differences are known:

| | Stable | Lazer |
|---|---|---|
| On Linux | runs in Wine | runs natively |
| Built-in offset | [osu-winello recommends its own](https://github.com/NelloKudo/osu-winello#installing-osu) | [15 ms on Windows, none on Linux](https://github.com/ppy/osu/blob/master/osu.Game/Beatmaps/FramedBeatmapClock.cs) |
| Slider starts, note lock | original rules | different, except with the [Classic mod](https://osu.ppy.sh/wiki/en/Gameplay/Game_modifier/Classic) |

So an offset from lazer on Windows does not fit lazer on Linux.
