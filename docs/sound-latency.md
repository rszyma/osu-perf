# Measure the latency of a sound card or DAC

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| ✅ | ✅ |

`sound-latency` is a command-line program that measures how late your sound card or DAC (the chip that turns the sound into a signal) plays a sound.
It plays clicks through a cable from the output back into an input, and records them there.
Then it shows how long they took in total, and how much of that is the buffer, USB and the DAC.

## What you need

- A cable with a 3.5 mm plug on both ends.
- A line input, the blue jack on most mainboards.
  A microphone input can work too, but is made for a much weaker signal.
- Nix. lazer does not have to be installed.

## Measure

1. Take off your headphones, as the clicks are loud.
2. Connect the headphone output of the DAC to the line input.
3. Close lazer, and run:

```console
$ nix run github:rszyma/osu-perf-tools#sound-latency
```

It asks for the output and the input, takes both cards from the sound server, and gives them back at the end.
Each buffer takes about 15 seconds.

This is a Topping DX1 at two buffer sizes (period size x periods): <!-- 2026-12-31, nixos, sound-latency 801543c3a3, input ALC897. The text is shortened. -->

```
hw:DX1, 44100 Hz, S32_LE, medians in ms

buffer     next write  in buffer on its way   the rest   all, measured          clicks
8x2              0.10       0.12       0.37       3.00   3.58 (3.47 to 3.72)    30
64x3             0.79       2.83       4.38       3.00   11.02 (10.23 to 11.64) 30
```

- **"All, measured"** is the time from when a program wants to play a sound until it arrives at the input.
- **"Next write"** and **"in buffer"** get shorter with a smaller buffer.
- **"On its way"** has left the buffer, but is not played yet. The driver estimates it. Over USB, it is about as much as the buffer holds.
- **"The rest"** is the DAC, the cable and the input. The buffer does not change it.

## Find the best buffer

With `-b`, it looks for the smallest buffer without an xrun (the card had nothing to play) at each sample rate, and measures these:

```console
$ nix run github:rszyma/osu-perf-tools#sound-latency -- -b
```

At the end, it lists all sizes that it tried, tells which one was the fastest, and how to set it in the launcher.
With a cable, that includes the DAC. Add `-r 192000` to try only one sample rate.

Only clicks play in this test, so it finds the limit of the card.
lazer has more to do: if it crackles in a map, use a longer period.

## Find out how much is from the DAC

"The rest" also has the delay of the input in it, so it is the most that the DAC can take.
To get closer, connect the output of the mainboard to the same input, and measure again:

```console
$ nix run github:rszyma/osu-perf-tools#sound-latency -- -o Generic_1 -i Generic_1 64x4
```

The names are from this computer, `-h` lists yours.
Here "the rest" was 0.93 ms, for the output and the input of the mainboard together.
So of the 3.00 ms above, about 2 to 3 ms are from the DX1.

To compare two buffers, sample rates or DACs, you do not need this: use the same input, and compare "all, measured".

## Try a higher sample rate

The delay in a DAC can be a fixed number of samples, which pass sooner at a higher rate.
Raise the period size along with the rate, so that the buffer stays about as long:

```console
$ nix run github:rszyma/osu-perf-tools#sound-latency -- -o DX1 -i Generic_1 -r 192000 32x2
```

The DX1 went from 3.58 to 1.39 ms with this.
[All measurements](measurements.md#from-the-key-press-to-the-sound)

## If it does not work

- **"No click without an xrun":** the buffer ran empty all the time. Use a larger one.
  On the DX1, a period had to be longer than 0.125 ms, which is one USB packet: 12 samples at 96,000 Hz failed, 16 worked.
- **"The card makes it 48x2":** the card does not support the size, and took the nearest one that it can.
  At 12 Mbit/s (most UAC1 cards), a period is 1 ms or longer, which is 48 samples at 48,000 Hz.
- **"Heard no click":** check the cable, and if the input is muted or set to another jack (`alsamixer`, F4).
  `-l -6` makes the clicks louder.
- **"Another program has the card":** close the programs that use it without the sound server.

A buffer that works here can still crackle in lazer, which has more to do than play clicks.
Play a few maps with it: [exclusive ALSA](audio-latency.md#in-the-launcher) tells how to set it.
