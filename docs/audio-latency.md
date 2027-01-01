<a id="audio-latency"></a>
# Exclusive ALSA: lower audio latency

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| ✅ | ✅ |

Exclusive ALSA is an option of the [launcher](launcher.md) that makes hit sounds in osu!lazer come sooner.
lazer then plays straight to your sound card, not through the sound server of the desktop, and can use a much smaller buffer.
On one USB DAC at 384,000 Hz, a sound took 0.99 ms from the program to the headphone jack (measured with a cable). The default buffer of lazer alone is 20 ms. <!-- 2026-12-31, nixos, Topping DX1, sound-latency e751cf222c, S32_LE, medians of 30 clicks, no xrun: 0.99 ms at 384,000 Hz with 56 x 2, 1.27 at 192,000 with 28 x 2, 1.39 with 32 x 2. Measured with a cable from the headphone jack to a line input, whose delay is in these numbers. Clicks of the test program, not lazer. -->

## The idea

A sound card plays from a buffer, a short stretch of sound that is ready in advance.
A hit sound can only go behind what is already in there, so it comes late by about the length of the buffer.
By default, lazer plays through the sound server of the desktop ([PipeWire](https://pipewire.org/) on most distros), with a buffer of 20 ms.
Exclusive ALSA leaves out the sound server, so lazer can use the smallest buffer that your card and your PC can keep filled.

## What it does to the latency

From the key press until the sound card plays the hit sound:

| | Buffer | Median |
|---|---|---|
| Default of lazer | 20 ms | not measured |
| Laptop from 2021, built-in card | 2.2 ms | 2.71 ms |
| Fast desktop PC, USB DAC | 0.4 ms | 0.84 ms |

The wait in the buffer is calculated in both.
The 0.84 ms has the sound in it that is on its way over USB, but not the delay inside the DAC.
With a cable from the DAC to an input, 8 x 2 was 7.4 ms faster than 64 x 3 (measured).
A sample rate of 192,000 Hz made it 2.2 ms faster again, as the DAC itself has less delay then.
The picture does not get faster.
[All measurements](measurements.md#from-the-key-press-to-the-sound)

## The benefits

- **You hear your hits sooner.** On a USB DAC, the time from the click to the hit sound went from 33 to 9 ms with a smaller buffer, and to 7 ms with a higher sample rate too. <!-- By rszyma, 2026-03-24, Topping DX1, microphone, custom build of lazer with ppy/osu-framework#6724, a few clicks read by hand. All with ALSA: 441 x 2 and 64 x 2 at 44,100 Hz, 256 x 2 at 192,000 Hz. https://github.com/ppy/osu-framework/issues/6647#issuecomment-4114578725 and #issuecomment-4121944500 -->

## The caveats

- **Other programs are silent on that card** while you play.
- **The volume keys of your desktop do not work for it.**
- **A buffer that is too small crackles.** How small it can be depends on the card and the PC.

## In the launcher

1. [Start the launcher](launcher.md#start-it), which needs Nix.
   To keep your scores, do not pick the patched lazer.
2. Open "Sound" in the menu, and pick your sound card as "ALSA device".
3. Press "Launch".

Set the volume with "Volume" in the same menu.

### The size of the buffer

The launcher starts with 4.4 ms (64 x 3): 3 periods of 64 frames each.

If that does not crackle in a few full maps, set "Period size" one step lower.
Many built-in cards cannot go below 16.

### What to expect

All of these ran on a stock kernel:

| Sound card | Buffer | Period size x periods | Crackles |
|---|---|---|---|
| good USB DAC (Topping DX1), fast desktop PC | **0.36 ms** | 8 x 2 | 6 in 33 minutes of maps, 27 in 3 minutes of menu |
| built-in card of a cheap laptop from 2021 | **2.2 ms** | 32 x 3 | 2 in 27 minutes of maps |
| the same laptop | 1.5 ms | 16 x 4 | 1 in 2 minutes |
| the same laptop | 1.5 ms | 32 x 2 | all the time |

The crackles are counted from recordings.
On the desktop PC, 5 of the 6 in maps came in the first 2 seconds of a map.
The ones in the menu can be heard: very short, almost like white noise.

The laptop was plugged in, with Wi-Fi power saving turned off.
One session on battery at 16 x 4 had 12 crackles in 2 minutes, for an unknown reason.

### The sample rate

A higher sample rate can make the card itself faster, but costs some CPU time.
On the USB DAC above, a sound took 3.58 ms from the program to the headphone jack at 44,100 Hz, and 1.39 ms at 192,000 Hz.
To try it, set "Sample rate" to 192000, and "Period size" to 32 for about the same buffer as 8 at 44,100 Hz.
Not every card gets faster, so measure it with a cable if you can (see below).

### If it crackles

1. Run the [doctor](doctor.md), and fix what it warns about.
2. Play again with the [live view](live-view.md).
   After that, the launcher tells next to "Buffer" what to try.
3. If you want to know why, trace the sound card: run the doctor with `--watch-sound`.
4. If nothing helps, set "Buffer" one step higher.

### Measure it with a cable

The numbers above end at the sound card, but a DAC adds a delay of its own.
How to [measure the latency of a sound card or DAC](sound-latency.md) with a cable and a line input.

### Advanced: without the launcher

If you want only the audio part, or no Nix, use [alsaforce](https://github.com/rszyma/alsaforce), which the launcher uses too.
But you have to turn the sound card off in PipeWire before you play, and on again after, which the launcher does for you.
