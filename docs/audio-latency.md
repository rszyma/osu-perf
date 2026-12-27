# Audio latency

This page shows how to get the hit sounds of osu!lazer ("lazer" below) sooner on Linux.
It is a part of [osu-perf](../README.md), a wiki about latency and stutter in lazer.

## Where it comes from

[Most of the delay](latency.md#from-the-key-press-to-the-sound) is the audio device buffer.
By default, lazer plays through the sound server of the desktop ([PipeWire](https://pipewire.org/) on most distros), with a buffer of 20 ms.

## Exclusive ALSA

With exclusive ALSA, lazer plays straight to your sound card, with a much smaller buffer and without the sound server.
Hit sounds come up to 20 ms sooner (estimated from the size of the buffers).
It works with the official lazer too, so scores count.
Other programs cannot use that sound card while you play.

It is part of the launcher:

1. [Start the launcher](launcher.md).
2. Open "Sound" in the menu, and pick your sound card as "ALSA device".
3. Press "Launch".

![The settings for sound, with the sound card, the period size and the buffer](../images/sound.png)

If you do not pick a sound card, lazer plays through the sound server as usual.

**Advanced: without the launcher.**
The launcher uses [alsaforce](https://github.com/rszyma/alsaforce#usage-with-osulazer), which also works alone and without Nix.
But then you have to turn the sound card off in PipeWire before you play, and on again after.
The launcher does that for you.

## The size of the buffer

What to expect, with the stock kernel (no real-time kernel needed):

| Sound card | Buffer | Period size x periods | Crackles |
|---|---|---|---|
| good USB DAC (Topping DX1), fast desktop PC | **0.4 ms** | 8 x 2 | generally none |
| built-in card of a cheap laptop from 2021 | **2.2 ms** | 32 x 3 | 1 in 20 minutes of play |
| the same laptop | 1.5 ms | 16 x 4 | 1 in 2 minutes |
| the same laptop | 1.5 ms | 32 x 2 | all the time |

The laptop needed its [Wi-Fi power saving turned off](fixes.md#sooner-hit-sounds-without-crackling) for this.

The launcher starts with 4.4 ms (64 x 3), which is a safe first try.
Play a few full maps, then change it:

- **No crackles:** set "Period size" one step lower.
- **Crackles:** set "Buffer" one step higher.

## If it crackles

- Run the [doctor](stutter.md#run-the-doctor), which checks your system for common causes.
- `osu-perf doctor --watch-sound` traces the sound card, and tells why the sound cut out.
- The [live view](live-latency-breakdown.md#the-sound) shows when it happened.
- [Known causes and their fixes](fixes.md#sooner-hit-sounds-without-crackling)
