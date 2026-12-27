# Live latency breakdown

The live view shows where each millisecond goes while you play osu!lazer ("lazer" below) on Linux, and what made a frame late.
It is a tool of [osu-perf](../README.md), a wiki about latency and stutter in lazer.
It is for deep debugging: run the [doctor](stutter.md) first, which finds most problems faster.
It does not work with stable.

![The live view after a session, with the latency, the late frames and their causes](../images/live.png)

## Start it

- **With the launcher:** "Launch with live view" in the [menu](launcher.md) starts lazer together with the live view.
- **Next to a running lazer:** `nix run github:rszyma/osu-perf#doctor -- --live`, or `osu-perf doctor --live` where the launcher is installed.
  For the patched lazer, turn on "Frame log" in the launcher first.

Play a map, then go back to the terminal: the live view records while the game has the focus.
It keeps a recording of the last session, which you can open again or send to somebody who helps you.

## What it can show

It starts on any desktop.
How much it knows depends on who tells it about the frames:

| | Official lazer | Patched lazer |
|---|---|---|
| Patched compositor (niri) | the latency from the finished frame to the screen, late frames, sound | everything |
| Other Wayland desktops, such as KDE and GNOME | sound, clocks and temperatures, no latency | the latency, late frames and their causes, sound. What the desktop does with a frame is one step |
| X11 | sound, clocks and temperatures, no latency | the same as the official lazer |

- The [patched compositor](compositor.md) reports when each frame reached the screen.
- The [patched lazer](patches.md#lazer) reports its own steps, such as the game update, the drawing and the GPU.
  On other Wayland desktops, it needs frame pacing for this, and the desktop has to tell when it shows a frame ([`wp_presentation`](https://wayland.app/protocols/presentation-time)).
  We did not test it on KDE and GNOME yet.

## How to read the chart

At first, the chart shows the whole session, and each column is a few seconds.

| Row | What it shows |
|---|---|
| Latency | how long the frames took from the game update to the screen. The thin line goes from the fastest to the slowest frame, and half of the frames are in the thick part. Lower is better, and a short line means even frames |
| stutter | a number where a frame came late: for how many refreshes the longest one stayed on the screen. No number means no stutter |
| cause | the first letter of the cause. The list below the chart has the names |
| scanout | ◆ if the compositor had to draw a frame again (bad), · if the display read the frames of lazer directly (good). The row is only there if it happened |
| audio buffer | how full the buffer of the sound card stayed. A low bar is bad, and an `x` means that it ran empty and the sound cut out (an "xrun") |

**Gray** is outside of maps, such as menus and loading.
It does not count, as stutter there does not matter for your play.

Below the chart are the late frames with their causes, for example that the CPU was too slow or another program used it, and the typical way of the picture and of the sound.

### Zoom in on a stutter

| Key | What it does |
|---|---|
| `n` | goes to the next stutter |
| `+` and `-` | zoom, from the whole session to single frames |
| `Enter` | goes to single frames, `Esc` goes back |
| `←` and `→` | move to the column before or after |
| `s` | goes to the next key press with a hit sound |
| `Tab` | shows each step of the frames and of the sound |
| `d` | opens the doctor |
| `?` | shows all keys |

With a frame selected, you see each of its steps, and which one was longer than usual:

![One late frame, with the time of each step](../images/frame.png)

With the patched lazer, it also says why a step was slow:

- something else used the CPU, and the game had to wait
- .NET paused the game to clean up its memory
- a thread of the game slept, for example to wait for a driver

Some stutters stay "unknown".
Then the [kernel traces of the doctor](stutter.md#run-the-doctor) can help.

## The sound

With any lazer, the live view shows how much sound was left in the buffer of the sound card, and marks each time that the sound cut out.
With exclusive ALSA, it also shows how long a sound waits for the sound card.

With the patched lazer and frame pacing on Wayland, it covers the whole way of a key press: until lazer judges the hit, and until its sound reaches the sound card.
The patched niri adds its own part, from when Linux got the press.
[An example with numbers](latency.md#from-the-key-press-to-the-sound)

If the sound cut out in your last play, the launcher tells it next to "Buffer", with what to try.
