# Audio latency

Hit sounds in osu!lazer ("lazer" below) on Linux can come up to 20 ms sooner, and your scores still count.
You need exclusive ALSA and a small buffer, and the launcher of [osu-perf](../README.md) sets up both.

By default, lazer plays through the sound server of the desktop ([PipeWire](https://pipewire.org/) on most distros), with a buffer of 20 ms.
That buffer is [most of the delay](latency.md#from-the-key-press-to-the-sound) between your key press and the hit sound.

## Exclusive ALSA

With exclusive ALSA, lazer plays straight to your sound card, without the sound server and with a much smaller buffer.

1. [Start the launcher](launcher.md).
   To keep your scores, pick "system lazer" or "lazer-tracking" as the build, not the patched lazer.
2. Open "Sound" in the menu, and pick your sound card as "ALSA device".
3. Press "Launch".

![The settings for sound, with the sound card, the period size and the buffer](../images/sound.png)

While you play, only lazer can use that sound card.
The volume keys of your desktop do not work for it either, so set "Volume" in the same menu.
When you close the game, the desktop gets the card back.

If you do not pick a sound card, lazer plays through the sound server as usual.

## The size of the buffer

The buffer is a number of periods, and a period is how much sound lazer writes at once.
So "64 x 3" means 3 periods of 64 samples each.
The launcher starts with 4.4 ms (64 x 3), where a hit sound waits 2.9 to 4.4 ms.
The picture above shows an older default, 128 x 2.

If that does not crackle, set "Period size" one step lower.
Many built-in cards stop at 16, so a lower value changes nothing there.
Play a few full maps with each setting, because crackles can be rare.

### What to expect

You do not need a real-time kernel, as all of these ran on a stock one:

| Sound card | Buffer | Period size x periods | Crackles |
|---|---|---|---|
| good USB DAC (Topping DX1), fast desktop PC\* | **0.4 ms** | 8 x 2 | generally none |
| built-in card of a cheap laptop from 2021 | **2.2 ms** | 32 x 3 | 2 in 27 minutes of maps |
| the same laptop | 1.5 ms | 16 x 4 | 1 in 2 minutes |
| the same laptop | 1.5 ms | 32 x 2 | all the time |

\* From everyday play, not from a recorded session.

The laptop was plugged in, with [Wi-Fi power saving turned off](fixes.md#turn-off-wi-fi-power-saving).
With power saving on, even 64 x 3 crackled 17 times in 12 minutes.
On battery, one session at 16 x 4 had 12 crackles in 2 minutes, and the cause is not known.

## If it crackles

Look for the cause first, because a bigger buffer makes each hit sound later:

1. Run the [doctor](stutter.md#run-the-doctor), and fix what it warns about.
2. Play with the [live view](live-latency-breakdown.md#the-sound), which marks each time that the sound cut out.
   After that, the launcher shows next to "Buffer" what to try.
3. [Trace the sound card](stutter.md#trace-what-is-left) with `--watch-sound`, which tells why the sound cut out.
4. If nothing helps, set "Buffer" one step higher.

## Advanced: without the launcher

If you want only the audio part, use [alsaforce](https://github.com/rszyma/alsaforce#usage-with-osulazer), which is also what the launcher uses.
It works without Nix, but you have to turn the sound card off in PipeWire by hand before you play, and on again after.
The launcher does that for you.

## Where the numbers come from

- **The gain** of up to 20 ms is an estimate from the size of the buffers.
- **The laptop** is an HP 15s-eq1xxx with a Ryzen 5 4500U, measured in December 2026 at 44.1 kHz.
- **The buffer is not the whole delay.**
  A USB sound card adds some of its own after it, which is not measured here.
