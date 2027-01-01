# Latency: tearing, VSync, VRR and the compositor

| Works with official lazer? | Works with [patched lazer](patches.md#lazer) (no PP)? |
|:---:|:---:|
| 🟡 everything except [JIT VSync](#jit-vsync) | ✅ |

How a frame of osu!lazer gets to the screen, where it has to wait, and which settings of lazer, the compositor and the display make that wait short.
For the sound, see [exclusive ALSA](audio-latency.md).

**On this page**

- [Recommended settings](#recommended-settings)
- [How a frame gets to the screen](#how-a-frame-gets-to-the-screen)
- [All types compared](#all-types-compared)
- [Tearing](#tearing): [how many fps you need](#how-many-fps-you-need), [turn it on](#turn-on-tearing)
- [VSync](#vsync): [the modes of lazer](#the-modes-of-lazer), [JIT VSync](#jit-vsync), [Adaptive VSync](#adaptive-vsync)
- [VRR (FreeSync, G-Sync)](#vrr-freesync-g-sync): [turn it on](#turn-on-vrr)
- [The compositor](#the-compositor): [JIT rendering](#jit-rendering), [which one can do what](#which-compositor-can-do-what)

<a id="pick-one"></a>
## Recommended settings

**Tear lines** are horizontal lines where the picture does not match up for a moment, because the upper part is still from the old frame, and the lower part is already from the new one.
You see them mostly when something moves fast sideways.
With tearing, you see each frame sooner, so there is less cursor lag.
But some people don't like how it looks.

```mermaid
flowchart LR
    tear[Are tear lines<br>OK for you?]
    tear -->|yes| std[Fps at least<br>2.5 x your Hz?]
    tear -->|no| other[About<br>1000 fps?]
    std -->|yes| tearing([<b>Tearing</b>])
    std -->|no| pp[Do you care<br>about PP?]
    other -->|no| pp
    other -->|yes| unlimited([<b>Unlimited</b> + a compositor<br>that draws late])
    pp -->|yes| adaptive([<b>VRR</b> or <b>Adaptive VSync</b><br>+ a compositor<br>that draws late])
    pp -->|no| jit([<b>JIT VSync</b><br>in the patched lazer])
```

| Your PC | You want | Best setting | Official lazer? |
|---|---|---|:---:|
| 🚀 **Fast** | the lowest latency, tear lines are OK | **[Tearing](#tearing)** | ✅ |
| 🚀 **Fast** | no tear lines | **"Unlimited"** + [a compositor that draws late](#jit-rendering) | ✅ |
| 🐢 **Slower** | PP | **[VRR](#vrr-freesync-g-sync)** or **[Adaptive VSync](#adaptive-vsync)** + [a compositor that draws late](#jit-rendering) | ✅ |
| 🐢 **Slower** | just fun, no PP | **[JIT VSync](#jit-vsync)**, in the [patched lazer](patches.md#lazer) | ❌ |

- 🚀 **Fast** means the fps that your PC holds for several maps in a row, without a limit. A laptop can start at 1000 fps and drop when it gets hot:
  - with tearing: [at least 2.5 times your Hz](#how-many-fps-you-need), such as 450 fps at 180 Hz
  - without tear lines: about 1000 fps
- 🐢 **Slower** is everything below that.
- **VRR or Adaptive VSync?** Turn on VRR if your display has it, also with JIT VSync. If not, use Adaptive VSync, which only the [patched niri](patched-niri.md) has. Both make late frames stutter less.

For osu!standard, try tearing once, even if you think that tear lines bother you.
For taiko, catch and mania, it is not recommended: all notes move across the screen, so the lines should disturb more (not tested).

If your compositor has neither tearing nor late drawing, you can start the [patched niri](patched-niri.md) next to your desktop, without changing it.

## How a frame gets to the screen

A monitor draws the picture line by line, from top to bottom, again and again.
If the frame changes meanwhile, you see a line where the two meet: that is tearing.
VSync avoids it, as each new frame waits until the monitor starts from the top again.

On Wayland, each frame of osu!lazer also goes through the compositor, the program that draws the desktop.
So a frame can get old in three places:

- **In the game,** if it was drawn long before the refresh.
- **In the compositor,** if that one draws early, and takes only the frames that were finished by then.
- **At the display,** if the frame just missed a refresh, and waits for the next one.

Each type below removes one or more of these waits.

## All types compared

The average time from something in the game until you see it, in the middle of the screen:

| Type | When a frame starts | dGPU, 1000 fps, 180 Hz | iGPU, 700 fps, 180 Hz | iGPU, 700 fps, 60 Hz |
|---|---|---|---|---|
| Tearing | all the time | **3.8 ms** | **7.0 ms** | **12.5 ms** |
| JIT VSync, one frame per refresh | just before the refresh | about 7 ms | **8.3 ms** | **19.2 ms** |
| "Unlimited", compositor draws late | all the time, the newest one is shown | about 7 ms | about 11 ms | about 21 ms |
| "Unlimited", compositor draws early | the same, but it waits in the compositor | about 11 ms | about 15 ms | about 38 ms |
| "VSync" of lazer | about one refresh too early | 11 to 17 ms | 11 to 17 ms | 33 to 49 ms |

Both GPUs are in the same desktop PC, the dGPU is an RTX 5050.
The frames of the bold numbers are measured, except with tearing at 60 Hz, and their way down the screen is calculated.
The row "VSync" is an estimate, and the rest is calculated.
JIT VSync is with VRR here. Without it, it has about 9 ms at 180 Hz (calculated). <!-- JIT VSync, measured 2026-12-19, AMD GPU, 180 Hz, update to the start of the refresh: 3.92 ms with VRR, 4.57 without, older versions of both patches. The 8.3 ms is from 2026-12-27 with VRR, so about 8.9 without. -->
[All measurements](measurements.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/min-average-max-dark.svg">
  <img src="../images/min-average-max-light.svg" alt="Min, average and max time until visible at 180 Hz, on a desktop PC. RTX 5050: tearing at 1000 fps 0.4, 3.8, 7.3 ms, JIT VSync about 7 ms on average (calculated). iGPU: tearing at about 700 fps 2.7, 7.0, 10.8 ms, JIT VSync 2.4, 8.3, 13.8 ms">
</picture>

## Tearing

Each finished frame goes to the screen at once, in the middle of a refresh.
The lines above are from the old frame, and the ones below are from the new one.
This is the lowest latency, so it gives the least cursor lag, and it works with the official lazer.

- **The whole screen is equally fast.**
  With VSync, the lowest fifth of the screen came 4.4 ms after the highest fifth at 180 Hz (partly calculated).
- **The GPU works all the time,** which uses more power and makes more heat.
  A laptop from 2021 slowed down after about 90 seconds at 1000 fps, to about 520 fps.
- **It works only in fullscreen,** and only while nothing is above lazer, so a notification stops it for a moment.

### How many fps you need

With 2.5 times your refresh rate in a map, tearing is the fastest type.
The exact limit is a bit lower: 355 fps at 144 Hz, 425 fps at 180 Hz, or 535 fps at 240 Hz (calculated).

With less, it depends on your lazer and your display:

- **Patched lazer:** JIT VSync is faster.
- **Official lazer with VRR:** "VSync (VRR low latency)" is probably faster, with about 8 ms at 180 Hz (estimate). Tearing has 11.8 ms there at 300 fps (calculated).
- **Official lazer without VRR:** tearing still has the lowest latency on average, but it keeps a slower PC at its limit.
  If the PC gets too hot, the fps drop and the input lag changes while you play, as on the laptop above.
  Adaptive VSync with a frame limiter is the steadier choice (not measured).

A GPU that could do much more than the 1000 fps where lazer stops gains the most.

<details>
<summary>The graph</summary>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/your-fps-dark.svg">
  <img src="../images/your-fps-light.svg" alt="By the fps without a limit: tearing is ahead from about 425 fps at 180 Hz, 535 fps at 240 Hz and 720 fps at 360 Hz, and JIT VSync below that. An RTX 5050 at 1000 fps has 3.8 ms with tearing at 180 Hz">
</picture>

The lines are calculated from one GPU at 718 fps, for a PC at its limit.
The dot at 1000 fps is an RTX 5050, which has time left there.

</details>

### Turn on tearing

**1. In lazer,** set the frame limiter to "Unlimited" and the screen mode to "Fullscreen".
"Unlimited" does not tear by itself: on Wayland, the compositor decides if a frame may tear.

**2. On your desktop,** allow it:

| Desktop | What to do |
|---|---|
| KDE | force "Allow tearing" in a window rule for lazer |
| Hyprland | turn on `allow_tearing`, and add an [`immediate` rule](https://wiki.hypr.land/configuring/extra/tearing/) for lazer |
| Sway | set [`allow_tearing`](https://man.archlinux.org/man/sway-output.5) for the display and for the window |
| GNOME, normal niri | not possible, so start the [patched niri](patched-niri.md) next to it, and turn on "Tearing" under "Graphics" in its menu |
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

**3. On an NVIDIA card,** also turn off the statistics of the driver, which can stop lazer about 3 times per second.
The page of the [fixes](fixes.md#turn-off-the-statistics-of-the-nvidia-driver) tells how.

**4. Check it in a map:** move the cursor fast from side to side.
If it tears, the cursor looks cut now and then.
In the patched niri, the [live view](live-view.md#the-rows-of-the-chart) also shows it, with `╱` in the row "scanout".

With the patched lazer, JIT VSync can stay on, as it pauses while lazer tears.

## VSync

The picture stays clean, but each frame waits for the refresh.
What the game does during that wait makes the difference between the types.
A frame that is late waits for a whole refresh more, and you see a stutter.

### The modes of lazer

- **"Unlimited"** is a type of VSync on a Wayland desktop that does not tear: the compositor takes the newest finished frame at each refresh, and the others are never shown.
  Fast Sync of NVIDIA and Enhanced Sync of AMD work in a similar way on Windows.
- **"VSync"** starts each frame about one refresh too early (from the source code).
- **"VSync (VRR low latency)"** draws slightly fewer frames than the display can show, such as 58 fps at 60 Hz.
  With VRR, its author measured [2.5 to 2.7 times less latency](https://github.com/ppy/osu-framework/pull/6813) than with "VSync".
  Without VRR, the latency drifts, and 2 or more refreshes per second get no new frame (calculated).

### JIT VSync

With just-in-time VSync (JIT VSync), the game waits first, and then reads your input and draws the frame just before the display needs it.
So one frame per refresh is enough for low latency:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/one-refresh-dark.svg">
  <img src="../images/one-refresh-light.svg" alt="One refresh at 60 Hz. Drawn too early, a frame is 15.5 ms old on the screen. At 1000 fps it is about 5 ms old, and the other frames are never shown. With JIT VSync it is 4.6 ms old, with a single frame">
</picture>

No official version of lazer has it, so this project built it into a [patched one](patches.md#lazer), which has no scores and no pp.
It is a kind of frame pacing: the Blur Busters forum calls it ["Just-In-Time VSYNC"](https://forums.blurbusters.com/viewtopic.php?t=279), and the emulator RetroArch [Frame Delay](https://docs.libretro.com/guides/latency/).

- **The GPU has little to do.**
  On a home and office laptop from 2021, the iGPU is busy about 5 % of the time at 60 fps, and about 90 % at 1000 fps (calculated).
  Something in the game was visible there after 20.9 ms on average at 60 Hz, and 16.3 ms of that come from the 60 Hz alone (calculated).
- **The cursor moves more evenly,** because each frame is about equally old.
- **Hits stay exact at a low frame rate,** as lazer judges them apart from the drawing.
- **Late frames are easier to see,** as there is no other frame to take.
  They are rare: 2 of 135,689 in maps on the desktop PC at 180 Hz.
  The [doctor](doctor.md) finds most causes, and Adaptive VSync takes away most of the wait.
- **The GPU can fall asleep between the frames.**
  The [fixes](fixes.md#keep-the-gpu-awake) tell how to keep it awake, and its clocks up.
- **On a fast GPU, it is no faster** than "Unlimited" in a compositor that draws late.
  It only needs far fewer frames.

**To try it,** start the patched lazer with the [launcher](launcher.md#start-it), where JIT VSync is on by default.
It needs Wayland and OpenGL, the default of lazer on Linux.
Keep lazer on "Multithreaded" (Settings > Graphics > Renderer > Threading mode), as hits wait for the drawing otherwise.
If your computer has two GPUs, use the one that has the display: copying frames between them costs more than 1 ms.

It works best in the [patched niri](patched-niri.md), which tells lazer when a frame has to be ready.
In other compositors, lazer finds that deadline by missing it, which is not measured yet.

### Adaptive VSync

Frames in time wait for the refresh, and only a late one tears, instead of waiting for a whole refresh more.
So there is less stutter, but the average latency and the cursor lag stay the same.
It is named after the setting of the NVIDIA driver on Windows. Adaptive-Sync is something else: the VESA standard for VRR.

On the test laptop with JIT VSync, a late frame came 22.2 ms after its refresh at 45 Hz without it, and typically 0.0 ms with it, at worst 5.1 ms.
At least 90 % of the late frames came right at the refresh, where you should not see a line.
That is from the times that niri reports; nobody has looked for the lines on the screen yet.
With fewer fps than Hz, many frames are late, so it tears often.

In this project, the [patched niri](patched-niri.md) has it.
It works with the official lazer, but it was tested with JIT VSync in the patched one.
It needs Linux 6.11 or later, and lazer in fullscreen with nothing above it.

**1. In the official lazer,** set the frame limiter to "2x refresh rate" or "4x refresh rate", whichever your PC holds through a whole map.
Each refresh then gets a new frame, and the PC stays cooler than with "Unlimited".
More fps make the frames newer: at 60 Hz, 240 fps instead of 120 save about 2 ms (calculated).
In the patched lazer, leave JIT VSync on.

**2. In the patched niri,** turn it on:

- **In `#tty`,** the patched niri next to your desktop: pick "Adaptive VSync" under "Tearing" in the menu.
- **With the patched niri as your desktop,** add this to `~/.config/niri/config.kdl`:

```kdl
window-rule {
    match app-id="^osu!$"
    allow-tearing "adaptive-vsync"
}
```

## VRR (FreeSync, G-Sync)

VRR is not a type of VSync, but it changes what each type costs.
Without it, the display starts a refresh at fixed times, and a frame that just missed one waits for the next.
With it, the display waits for the frame, within its range, such as 48 to 180 Hz.

| Type | What VRR changes |
|---|---|
| Tearing | nothing with more fps than Hz, as no frame waits anyway |
| JIT VSync | about 0.6 ms less in the patched niri, which dares to draw later, and a late frame costs only the time it is late |
| "Unlimited" with more fps than Hz | next to nothing, as there is always a new frame |
| "VSync" of lazer | next to nothing while lazer keeps up with the display, as it still starts each frame too early |
| "VSync (VRR low latency)" of lazer | it is made for VRR: about 8 ms at 180 Hz (estimate, not measured here) |
| Adaptive VSync | it does nothing then, as no late frame has to tear |

<!-- "VSync (VRR low latency)": min(0.985 R, R - 2) = 177.3 fps, half of that interval (2.8) + about 2.5 until the display starts + 2.7 down the screen. -->

**It helps most when lazer is slower than the display.**
With 100 fps at 180 Hz, a frame waits for the next refresh for about 2.8 ms on average without VRR, and hardly at all with it (calculated).
At 60 Hz, a frame that is 1 ms late costs 16.7 ms without VRR, and 1 ms with it.

**If lazer only reaches about 60 fps, do not set a 180 Hz display to 60 Hz.**
Leave it at 180 Hz and turn on VRR, so that the display still draws each picture at the 180 Hz speed:

```text
60 Hz mode              |=============== 16.1 ms ===============|
180 Hz mode at 60 fps   |==== 5.5 ms ====|........ waits .......|
```

The middle of the screen then gets its picture about 5 ms earlier, without tearing (calculated). <!-- 2026-12-28, 1080 lines of 1100 at 407.08 MHz x 2056 (EDID), and of 1120 at 173 MHz x 2576 (CVT mode by niri) -->

**On an NVIDIA card,** it can depend on the port: on the test PC, VRR works over DisplayPort, but not over HDMI.
The page of the [patched niri](patched-niri.md#vrr-freesync-g-sync) tells more about that.

### Turn on VRR

**1. On the monitor,** turn on FreeSync, G-Sync or Adaptive-Sync in its own menu, if it has such a setting.

**2. On your desktop:**

| Desktop | What to do |
|---|---|
| KDE, GNOME 50 or later | turn it on in the display settings |
| Hyprland | set `misc:vrr` |
| Sway | set `adaptive_sync on` for the display |
| niri, normal or patched | add `variable-refresh-rate` to the `output` of the display |
| `#tty` | nothing, it is on while a game is fullscreen |

Only the patched niri is tested here, the others are from their documentation.

**3. In lazer,** set the frame limiter:

- **Official lazer:** "VSync (VRR low latency)". If you have about 1000 fps, "Unlimited" is as good.
- **Patched lazer:** leave JIT VSync on, which replaces the frame limiter.

## The compositor

With the same PC and about the same fps, the compositor is the difference between about 15 and 7 ms at 180 Hz:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../images/compositor-dark.svg">
  <img src="../images/compositor-light.svg" alt="Average time until visible on the same PC. At 60 Hz: tearing 12.5 ms, drawing late with JIT VSync 19.2 ms, drawing late about 21 ms, drawing early about 38 ms. At 180 Hz: 7.0, 8.3, about 11 and about 15 ms">
</picture>

This is the desktop PC with its iGPU.

Tearing and the lowest latency also need **direct scanout:** in fullscreen, the display reads the frames of lazer directly, and the compositor does not have to copy them.
A notification or anything else above lazer stops it, and so can a second GPU: when lazer ran on the card without the display, the compositor had to start more than 1 ms earlier.
In the patched niri, the [live view](live-view.md#the-rows-of-the-chart) shows it in the row "scanout".

### JIT rendering

With just-in-time (JIT) rendering, also called late compositing, the compositor draws just before each refresh, and not right after one.
So it still takes a frame that the game finished in between:

```text
        refresh                       refresh                       refresh
early   |draw         game            |draw                         |shown
late    |             game       draw |shown                        |
```

"game" is when lazer finishes the frame, and "draw" is the compositor.
This is the same idea as JIT VSync, but in the compositor, so it works for every game, and with the official lazer.

KDE and GNOME do it by themselves, and the patched niri has it too, see below.
On Sway, set `max_render_time` for the display: its manual says to start with 1, and to go up by 1 if frames drop.
Hyprland and the normal niri cannot do it.

- **It helps more at a low refresh rate.**
  At 60 Hz, a finished frame waited 18.3 ms for the screen with early drawing, and 1.65 ms with late drawing (measured).
  At 180 Hz, it saves about 4 ms (calculated).
- **If the compositor starts too late, the old picture stays** for one more refresh.
  So it has to start a bit earlier than needed, which costs a part of the gain.
- **It brings nothing with tearing, and almost nothing with JIT VSync** (19.2 and 19.4 ms at 60 Hz), as no frame has to wait for the compositor then.

The patched niri measures how long it takes to draw, and starts that long before the refresh, plus a safety margin.
On the test desktop PC at 180 Hz, that is 1.15 to 1.3 ms before it.
It is on in `#tty`. With the patched niri as your desktop, add this to `~/.config/niri/config.kdl`:

```kdl
debug {
    // Draw as late as the measured render times allow (default: 0, which is off).
    // Or a fixed time before the refresh in milliseconds, such as 4, for a steadier desktop.
    max-render-time "adaptive"

    // "adaptive" starts this many milliseconds earlier, to be safe (default: 0.8).
    // Raise it if frames come late, lower it for less input lag.
    // max-render-time-headroom 0.8

    // The same while VRR can wait for a late frame (default: 0.2).
    // max-render-time-headroom-vrr 0.2
}
```

A fixed time costs almost no latency in lazer: a fullscreen game that the display shows directly gets its own measured time, up to the fixed one.
On a laptop at 60 Hz with JIT VSync, lazer was visible after 21.1 ms with a fixed time of 6 ms, and after 20.9 ms with `"adaptive"` (partly calculated, one session each). <!-- 2026-12-30, laptop, 60 Hz, no VRR, Adaptive VSync, niri ef3ce7c2, osu-framework 225e86b66, 19:41 (19,214 frames in maps) and 19:26 (14,532). Before that niri change: 23.5 ms with a fixed 4 (18:45, 5,376 frames), 21.5 with "adaptive" (18:39). -->

If niri starts too late, the [live view](live-view.md#the-causes) shows that frame with the cause "Niri too slow" or "Just too late".
Raise the headroom if that happens often.

The maintainer of niri [wants to wait](https://github.com/niri-wm/niri/pull/4692#issuecomment-6185261317) with this feature: the gain is small in practice, the code is complex, and frames could drop.

### Which compositor can do what

| | Tearing | VRR | Draws late | Tells lazer its deadline |
|---|---|---|---|---|
| [niri (patched)](patched-niri.md) | ✅ also only for late frames | ✅ [with a setting](patched-niri.md#vrr-freesync-g-sync) | ✅ once turned on | ✅ |
| niri (stock) | ❌ | ✅ with a setting, `variable-refresh-rate` | ❌ | ❌ |
| Hyprland | ✅ with a rule | ✅ with a setting, `misc:vrr` | ❌ | ❌ |
| Sway | ✅ with a setting | ✅ with a setting, `adaptive_sync` | 🟡 with a fixed time, `max_render_time` | ❌ |
| KDE (KWin) | ✅ with a rule | ✅ with a setting | ✅ [by itself](https://zamundaaa.github.io/wayland/2024/06/25/fixing-kwin-perf-on-old-hardware.html) | ❓ not found |
| GNOME (Mutter) | ❌ | ✅ with a setting, since GNOME 50 (before: experimental, since 46) | ✅ [by itself](https://gitlab.gnome.org/GNOME/mutter/-/merge_requests/1762) | ❌ |

VRR also needs a display that supports it. Then a late frame stutters less in all of them, not only in niri.
Only the patched niri was tested here.
The other rows come from the documentation and the source code, from December 2026. <!-- Source read 2026-12-13 and 2026-12-27: Mutter fda760cac, KWin be7dedf73d, Sway 80c60d57 with wlroots 3ced153d, Hyprland 0.57, niri 26.04. KWin deadline: only a search on GitHub. VRR, 2027-01-01: sway-output(5), the wiki of niri, NEWS of Mutter (46.rc, 50.beta), VrrPolicy in KWin, and misc:vrr in Hyprland f8d5aad1 (2025-12-06). -->
