# Audio latency

Hit sounds in osu!lazer on Linux can come up to 20 ms sooner (estimate), and your scores still count.

By default, lazer plays through the sound server of the desktop ([PipeWire](https://pipewire.org/) on most distros), with a buffer of 20 ms.
That buffer is most of the delay.

[Back to the wiki](../README.md)

## Exclusive ALSA

With exclusive ALSA, lazer plays straight to your sound card, with a much smaller buffer.
It is a part of the launcher:

1. [Start the launcher](launcher.md), which needs Nix.
   To keep your scores, do not pick the patched lazer.
2. Open "Sound" in the menu, and pick your sound card as "ALSA device".
3. Press "Launch".

![The settings for sound, with the sound card, the period size and the buffer](../images/sound.png)

The picture shows an older default.

While you play, other programs are silent on that card.
The volume keys of your desktop do not work for it either, so set "Volume" in the same menu.

## The size of the buffer

The launcher starts with 4.4 ms (64 x 3): 3 periods of 64 frames each.

If that does not crackle in a few full maps, set "Period size" one step lower.
Many built-in cards cannot go below 16.

### What to expect

All of these ran on a stock kernel:

| Sound card | Buffer | Period size x periods | Crackles |
|---|---|---|---|
| good USB DAC (Topping DX1), fast desktop PC | **0.4 ms** | 8 x 2 | 6 in 33 minutes of maps, 27 in 3 minutes of menu |
| built-in card of a cheap laptop from 2021 | **2.2 ms** | 32 x 3 | 2 in 27 minutes of maps |
| the same laptop | 1.5 ms | 16 x 4 | 1 in 2 minutes |
| the same laptop | 1.5 ms | 32 x 2 | all the time |

The crackles are counted from recordings.
On the desktop PC, 5 of the 6 in maps came in the first 2 seconds of a map.
The ones in the menu can be heard: very short, almost like white noise.

The laptop was plugged in, with [Wi-Fi power saving turned off](fixes.md#turn-off-wi-fi-power-saving).
One session on battery at 16 x 4 had 12 crackles in 2 minutes, for an unknown reason.

## If it crackles

1. Run the [doctor](stutter.md#run-the-doctor), and fix what it warns about.
2. Play again with the [live view](live-latency-breakdown.md).
   After that, the launcher tells next to "Buffer" what to try.
3. If you want to know why, [trace the sound card](stutter.md#live-view-and-traces) with `--watch-sound`.
4. If nothing helps, set "Buffer" one step higher.

## Advanced: without the launcher

If you want only the audio part, or no Nix, use [alsaforce](https://github.com/rszyma/alsaforce#usage-with-osulazer), which the launcher uses too.
But you have to turn the sound card off in PipeWire before you play, and on again after, which the launcher does for you.
