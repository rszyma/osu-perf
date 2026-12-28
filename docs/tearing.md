# Heavy cursor: turn on tearing

On many Linux desktops, a finished frame of osu!lazer waits for the monitor, so the cursor is behind your hand.
With tearing, the frame goes to the screen at once.
This works with the normal lazer, so you keep your scores.

You can sometimes see a line across the picture where two frames meet.

- **For osu!standard,** it is worth it, even if you care about a clean picture.
- **For taiko, catch and mania,** it is not recommended: all notes move across the screen, so the lines should disturb more (not tested).
  Go to [without tearing](#without-tearing).

[Back to osu-perf-tools](../README.md)

## Turn it on

**1. In lazer,** set the frame limiter to "Unlimited" and the screen mode to "Fullscreen".

**2. On your desktop,** allow it:

| Desktop | What to do |
|---|---|
| KDE | force "Allow tearing" in a window rule for lazer |
| Hyprland | turn on `allow_tearing`, and add an [`immediate` rule](https://wiki.hypr.land/configuring/extra/tearing/) for lazer |
| Sway | set [`allow_tearing`](https://man.archlinux.org/man/sway-output.5) for the display and for the window |
| GNOME, normal niri | not possible, so [start the patched niri](patched-niri.md#try-it-once) next to it, and turn on "Tearing" under "Graphics" in its menu |
| [Patched niri](patched-niri.md) as your desktop | add the rule below to `~/.config/niri/config.kdl` |

```kdl
window-rule {
    match app-id="^osu!$"
    allow-tearing true
}
```

Only the last row is tested here, on AMD and NVIDIA.
The patched niri needs Linux 6.11 or later for it.
X11 is not tried.

**3. On an NVIDIA card,** also [turn off the statistics of the driver](fixes.md#turn-off-the-statistics-of-the-nvidia-driver), which can stop lazer about 3 times per second.

**4. Check it in a map:** move the cursor fast from side to side.
If it tears, the cursor looks cut now and then.
In the patched niri, the [live view](live-view.md) also shows it, with `▪` in the row "scanout".

Lazer tears only while nothing is above it, so a notification stops it for a moment.

<a id="is-your-pc-fast-enough"></a>
## Look at your fps

Tearing needs about **2.5 times your refresh rate** in a map: 355 fps at 144 Hz, 425 fps at 180 Hz, or 535 fps at 240 Hz.
With less, a patched lazer with [just-in-time VSync](low-frame-rate.md) (JIT VSync) is faster, but it has no scores.

<details>
<summary>The graph</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/your-fps-dark.svg">
  <img src="../images/your-fps-light.svg" alt="By the fps without a limit: tearing is ahead from about 425 fps at 180 Hz, 535 fps at 240 Hz and 720 fps at 360 Hz, and JIT VSync below that">
</picture>

It is [calculated from one GPU](measurements.md#by-your-fps) at 718 fps.

</details>

## Without tearing

The [patched niri](patched-niri.md) draws each frame just before the monitor needs it.
That saves about 4 ms at 180 Hz (calculated), with a clean picture.
GNOME and KDE already do something similar, so you gain less there.

## Get the hit sounds sooner

They do not wait for the picture, but for a sound buffer.
[Exclusive ALSA](audio-latency.md) makes them up to 20 ms sooner (estimate), also with the official lazer.

## How much tearing brings

At 180 Hz, something in the game was visible after 7.0 ms on average.
On a normal desktop with unlimited fps, it is about 15 ms (calculated for the normal niri).

Even the best VSync here, JIT VSync, was 1.3 ms slower:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/min-average-max-dark.svg">
  <img src="../images/min-average-max-light.svg" alt="Min, average and max time until visible at 180 Hz. JIT VSync 2.4, 8.3, 13.8 ms, tearing 2.7, 7.0, 10.8 ms">
</picture>

This ran at about 700 fps, with the patched lazer.
At 1000 fps, where lazer stops, tearing is at least 1.9 ms ahead (calculated).
The official lazer is not measured with tearing yet.
[All measurements](measurements.md)

<a id="check-that-it-tears"></a>
<a id="how-much-it-brings"></a>
<a id="the-downsides"></a>
## What it costs

The GPU works all the time, which uses more power and makes more heat.
Tearing works only in fullscreen.
With the patched lazer, JIT VSync can stay on, as it pauses while lazer tears.
