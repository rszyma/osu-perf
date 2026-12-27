# Live latency breakdown

The live view records while you play osu!lazer ("lazer" below) on Linux, and shows which frames came late and which step made them late.
It also shows how long your input takes to the screen, and when the sound cut out.

It is an advanced tool of [osu-perf](../README.md), so run the [doctor](stutter.md) first, which is quicker and suggests fixes.
The live view does not work with stable.

## Start it

You need [Nix](launcher.md#1-install-nix).

- **With the launcher:** pick "Launch with live view" in the [menu](launcher.md).
- **For a lazer that already runs:** `nix run github:rszyma/osu-perf#doctor -- --live`.
  For the patched lazer, turn on "Frame log" in the launcher before you start the game.

Play a map, then go back to the terminal.
It records only while the game has the focus.

How much you see [depends on your lazer and your desktop](#what-it-shows-on-your-setup).
The example below has everything: the patched lazer in the [patched compositor](compositor.md) (niri, the program that draws the desktop).

## Example: from a stutter to its cause

The pictures are from an older version: "composited" is now "scanout", "no sound" is now a part of "audio buffer", and "osu! load" is gone.

### 1. Look at the whole session

![The live view after a session, with the latency, the late frames and their causes](../images/live.png)

The top line has the result: "mostly smooth", 26 late frames in 6 minutes.
In the chart, each column is 5 seconds, and a number in the row "stutter" means that a frame came late there.

The list "Stutter" below the chart sorts the late frames by cause.
Here, 62 % were "Just too late": lazer finished them up to 2 ms later than planned, and they missed the refresh.
For 10 of these 16 frames, the reason is that the CPU took longer.

### 2. Open one late frame

Press `n` to go to the next stutter, and `Enter` to see its single frames:

![One late frame, with the time of each step](../images/frame.png)

Now each column is one refresh, and the steps below belong to the frame with the ▼.
Compare "this frame" with "typical", and look for the red numbers.
The game update took 14.15 ms, not 0.81, and the CPU needed 17.32 ms to prepare the picture, not 0.99.
The GPU needed only 1.41 ms, so a faster graphics card would not have helped this frame.

### 3. Find out why

Go back to the list "Stutter" with `Esc`.
Next to a cause, it can name the reason, such as a CPU governor that clocks the CPU up slowly.
If there is a known fix, a line with 💡 shows it, for one cause at a time.

This session has no such line, but the most common reason was that the CPU took longer.
So press `d` for the doctor, fix its warnings about CPU clocks, play the same map again, and compare the number of late frames.
Leave out the first 2 seconds of a map, like the frame above: the game still loads things there, and the live view counts them apart.

## The causes

The row "cause" has the first letter of each cause:

| Cause | What happened | What to do |
|---|---|---|
| **C**PU too slow | an update or the drawing took too long | press `d`, fix warnings about CPU clocks and heat |
| **G**PU too slow | the GPU took too long | press `d`, fix warnings about GPU clocks and heat |
| **W**aited for CPU | something else used the CPU | close the program that it names, or press `d` if it is a driver |
| **M**emory cleanup | .NET paused the game to clean up its memory | no known fix |
| **B**locked | a thread of the game slept | no known fix |
| **F**reeze | no new frame for several refreshes | no known fix, but it can name the slow step |
| **J**ust too late | the frame was finished, but missed the refresh | press `d`, fix warnings that fit the reason next to it |
| **N**iri too slow | the frame was ready, but the compositor was late | press `d`, fix warnings about clocks |
| **D**isplay late | the compositor was in time, but the screen was not | press `d`, then run the trace |
| **S**low game | no new frame in time | the patched lazer shows which step |
| **U**nknown | no step was slow | run the trace |

The trace is [`--watch` of the doctor](stutter.md#trace-what-is-left), and the most common fixes are in [what you can fix today](fixes.md#less-stutter).

## The rows of the chart

| Row | What it shows | Good |
|---|---|---|
| Latency | from the game update to the screen | low and short lines |
| stutter | how many refreshes the longest frame stayed | no number |
| scanout | `·` direct, `◆` composited | `·`, or no row at all |
| audio buffer | how full the buffer of the sound card stayed | high bars, no `x` |

- **Latency:** the thin line goes from the fastest to the slowest frame, and half of the frames are in the thick part.
- **Scanout:** with direct scanout, the display reads the frames of lazer without an extra copy.
  "Composited" means that the compositor had to draw the frame again.
- **Gray** is outside of maps, such as menus and loading.
  Late frames there do not count, but the audio buffer does.

## The keys

| Key | What it does |
|---|---|
| `←` and `→` | the column or frame before or after |
| `↑` and `↓` | a faster or slower frame of the same column |
| `n` and `N` | the next or previous stutter |
| `+` and `-` | zoom, from the whole session to single frames |
| `Enter` | single frames |
| `Esc` | one level back |
| `s` and `S` | the next or previous key press with a hit sound |
| `Tab` | all steps of the picture and the sound, for the whole session |
| `d` | the doctor |
| `?` | all keys |
| `Ctrl+Q` | quit |

## The sound

An `x` in the row "audio buffer" means that the buffer ran empty and the sound cut out (an "xrun"), which you hear as a crackle.
This works with any lazer, and the audio page tells [what to do about it](audio-latency.md#if-it-crackles).

With exclusive ALSA, the live view also calculates how long a hit sound waits for the sound card.
Through the sound server of the desktop, this is not known.

The patched lazer adds the steps before that, from the key press until lazer judges the hit and starts the sound.
On the test laptop, [the whole way took 2.7 ms](latency.md#from-the-key-press-to-the-sound).

## What it shows on your setup

The sound, the clocks and the temperatures work everywhere.
The rest depends on who reports the frames:

| Desktop | Official lazer | Patched lazer |
|---|---|---|
| Patched compositor (niri) | late frames, latency from the finished frame to the screen | everything |
| Other Wayland desktops | no frames | late frames, causes, latency |
| X11 | no frames | no frames |

- **The patched compositor** reports when each frame reached the screen.
  With the official lazer, menus count too, because it does not tell when you are in a map.
- **The [patched lazer](patches.md#lazer)** reports its own steps, and needs frame pacing for that.
- **On other Wayland desktops,** you see only one step after the GPU, "waits until shown".
  The desktop has to tell when it shows a frame ([`wp_presentation`](https://wayland.app/protocols/presentation-time)).
  This is not tested on a real KDE or GNOME yet.

## Look at a session again

The launcher keeps the last session in `~/.cache/osu-perf/last-session.jsonl`, until you play the next one with the live view.
Copy the file to keep it or to send it to a helper, and open it with:

```console
nix run github:rszyma/osu-perf#doctor -- --live ~/.cache/osu-perf/last-session.jsonl
```

Without the launcher, add `--record FILE` when you start the live view.
