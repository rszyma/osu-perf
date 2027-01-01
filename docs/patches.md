# What each patch does

| Works with official lazer? | Works with [patched lazer](#lazer) (no PP)? |
|:---:|:---:|
| 🟡 some, see the last column below | ✅ all |

This page lists the patches of [osu-perf-tools](../README.md) for osu!lazer, niri and Mesa, with the problem behind each.
You can try them with the [launcher](launcher.md#start-it): "patched lazer [+log, +perf]" has all patches for lazer, and exclusive ALSA and patched Mesa are settings of their own.
Tearing, Adaptive VSync and late compositing are in the [patched niri](patched-niri.md), and some other compositors have a part of them too.

| Issue | Fix | Gain | Works with official lazer? |
|---|---|---|---|
| A frame waits for the refresh | [Tearing](latency.md#tearing) | about 3 ms at 180 Hz and 1000 fps, compared with JIT VSync (1.3 ms at about 700 fps) | ✅ |
| A late frame waits for the next refresh | [Adaptive VSync](latency.md#adaptive-vsync) | up to a whole refresh for each late frame (22.2 ms at 45 Hz) | ✅ |
| The desktop draws too early | [Late compositing](latency.md#jit-rendering) | about 4 ms at 180 Hz (16.6 ms measured at 60 Hz) | ✅ |
| Hit sounds wait in a large buffer | [Exclusive ALSA](audio-latency.md) | up to 20 ms | ✅ |
| The graphics driver drops frames | [Patched Mesa](#mesa) | less stutter on AMD | ✅ |
| Low latency needs 1000 fps | [Just-in-time VSync](#just-in-time-vsync) | one frame per refresh is enough | ❌ |
| Memory cleanup freezes the game | [Fewer garbage collections](#fewer-garbage-collections) | about 1 ms on every third hit | ❌ |
| Other programs hold lazer up | [Short scheduler slice](#short-scheduler-slice) | up to 2 ms under load | ✅ with the launcher |

The 16.6 ms, the 22.2 ms and the freezes from memory cleanup are measured.
The other times are calculated or estimates.

## Niri

The [patched niri](patched-niri.md), a compositor (the program that draws the desktop), has [tearing](latency.md#tearing) and [late compositing](latency.md#jit-rendering): it draws just before a refresh, and not right after one.
On the test desktop PC at 180 Hz, it starts to draw 1.15 to 1.3 ms before the refresh.

**Code:** [niri with late compositing and tearing](https://github.com/rszyma/niri/tree/low-latency)

## Sound

With **exclusive ALSA**, lazer plays directly on the sound card, and not through the sound server with its buffer of 20 ms.
Hit sounds come up to 20 ms sooner (estimate), or about 16 ms with the default buffer of the launcher.
The page about [exclusive ALSA](audio-latency.md) tells how to turn it on, and which buffer to take.

**Code:** [alsaforce](https://github.com/rszyma/alsaforce)

## Mesa

[Mesa](https://www.mesa3d.org/) is the usual graphics driver on Linux.
Three problems in it, or between it and the kernel, cost frames or GPU time when lazer runs in fullscreen on an AMD GPU:

- **Stutter fix:** Mesa frees its spare frame buffers all the time, and each new one can cost a frame.
  The [patch](../nix/mesa-with-fix/egl-wayland-trim-buffers-by-time.patch) keeps them for longer.
- **Direct scanout fix:** with some iGPUs of Ryzen 7000 and 9000, the display cannot read the frames of lazer directly, so the compositor copies each one.
  The [patch](../nix/mesa-with-fix/radeonsi-no-undisplayable-dcc-for-scanout.patch), together with a [second one](../nix/mesa-with-fix/egl-wayland-surface-feedback-dmabuf-v6.patch) by a Mesa contributor, removes that copy (tested only in niri).
- **Force VRAM alloc:** an iGPU cannot tear when the frames of lazer are split between video memory (VRAM) and normal RAM (GTT), which happens when the VRAM is almost full.
  The [patch](../nix/mesa-with-fix/radeonsi-scanout-buffers-only-in-vram.patch) keeps all of them in VRAM, if it has room for 32 frames (about 270 MB at 1080p).
  dGPUs are not affected. It is off by default. The launcher shows a command to check if you need it.

"Patched Mesa" in the launcher has all of them.
It is off by default, because it takes 5 to 20 minutes to build.
It does not work with a monitor on an NVIDIA card, so the launcher does not use it there.

## Lazer

The patched lazer is the official code with more than 50 patches, for less input lag and less stutter.
It can also log the steps of each frame, which the live view shows.

> [!WARNING]
> The patched lazer has no scores, no pp and no multiplayer.
> I have no plans for it to compete with the official lazer.
> It exists only so that players can see how much better lazer could work if the osu! devs put a bit more effort into performance.
> The optimizations were found and written by an LLM, but I directed the work and stayed in the loop.

To play it, pick "[+log, +perf]" in the [launcher](launcher.md#start-it).

<a id="frame-pacing"></a>
### Just-in-time VSync

[Lazer draws one frame per refresh](latency.md#jit-vsync), and finishes it just before the compositor needs it.
The cursor also moves more evenly, because each frame is about equally old: within a second, the input lag changes by about 0.13 ms at 180 Hz ([measured](measurements.md#how-even-the-latency-is-with-jit-vsync)).
A single slow frame does not change it. Only two in a row make the next frames start earlier.
It is on by default, and pauses while lazer tears.

**Code:** [just-in-time VSync](https://github.com/rszyma/osu-framework/commit/be6e51ada), and [no reaction to single slow frames](../nix/osu-lazer-source-patched/patches/osu-framework/perf/0040-Start-frames-earlier-only-after-two-slow-frames-in-a.patch)

### Fewer garbage collections

Lazer runs on .NET, which freezes the game for about 1 ms each time it [cleans up memory](https://learn.microsoft.com/en-us/dotnet/standard/garbage-collection/fundamentals).
That happens about 2 times per second (calculated from the garbage in an automated test).
On the test laptop, it often came right after a key press, so about every third hit was judged 1 ms late.

More than 10 patches make less garbage, and during a map, lazer may make 512 MB of garbage before .NET cleans up. <!-- 2026-12-28, RTX 5050 session of 15:33: 0.49 to 1.16 MB/s in maps at 1000 fps. The limit was 128 MB until then, not 256, because .NET limits it to half of GCSegmentSize. With both variables, a test program had 510 MB between collections; not measured in the game yet. -->
That leaves at most one freeze in about 7 minutes (calculated).

**Code:** [less garbage from the mouse](https://github.com/rszyma/osu-framework/commit/fd5ded6fb), as one example, and [the larger budget during a map](https://github.com/rszyma/osu/commit/712a9afb9a)

### Short scheduler slice

When another program keeps the CPU busy, lazer has to wait for its turn.
The patch asks the [Linux scheduler](https://docs.kernel.org/scheduler/sched-eevdf.html) to run the threads of lazer sooner.
That saves up to 2 ms under load, and nothing on an idle CPU.
It needs Linux 6.12 or later.

The launcher asks for it too, so it also works with the official lazer, without root.
To turn it off, use "Short scheduler slice" in "Extras".
Then all threads of lazer get it, not only the ones that matter for latency.
How much it helps there is not measured yet.

**Code:** [short scheduler slice](https://github.com/rszyma/osu-framework/commit/58043785c)

### Exact timers

Linux may end a sleep up to 0.05 ms late, so that the CPU wakes up less often.
The launcher turns that off for lazer, so a frame limiter or JIT VSync wakes it up on time.
It is not a patch, so it works with every lazer, and "Exact timers" in "Extras" turns it off.
In a small test program, sleeps ended 0.05 ms sooner; in lazer it is not measured yet.

<a id="hits-judged-closer-to-stable"></a>
### Hits judged more exactly

Two patches judge a tap more exactly, and are on by default.

- **[Cursor before keys](https://github.com/rszyma/osu-framework/commit/321241ac5):** lazer moves the cursor first, and then handles the key press.
  So a tap counts where the cursor is now, not where it was one game update ago.
- **[Current song time](https://github.com/rszyma/osu/commit/5f9087cdca):** lazer moves the song time forward first, and then judges the tap.
  So a tap is no longer judged up to one game update too early.
  That is 1 ms at 1000 updates per second, and 4 ms at 240, the default at 60 Hz.

### Smaller gains

Each of these saves 0.5 ms or less.
The gains are estimates, compared with the official lazer at 1000 updates per second.

<details>
<summary>The 9 patches</summary>

| Patch | What it does | Gain | On by default |
|---|---|---|---|
| [Instant key presses](https://github.com/rszyma/osu-framework/commit/487ff9a63) | a press starts a game update at once | hits judged 0.5 ms sooner on average, less on a slow CPU | ✅ |
| [Instant hit sounds](https://github.com/rszyma/osu-framework/commit/dc61882c7) | a hit sound wakes the audio thread | sound 0.5 ms sooner | ✅ |
| [Instant drawing](https://github.com/rszyma/osu-framework/commit/5634f8cb4) | each game update is drawn at once | 0.5 ms less input lag on average | 🟡 only without JIT VSync, and with the frame limiter at Unlimited |
| [Late cursor](https://github.com/rszyma/osu/commit/dbee1f5ea3) | reads the mouse again right before drawing the cursor | cursor about 0.5 ms newer\* | ✅ |
| [Fresh input](https://github.com/rszyma/osu-framework/commit/a1efe757c) | runs a game update right before each frame of JIT VSync | cursor 0.4 ms newer | ✅ |
| [Event-driven input](https://github.com/rszyma/osu-framework/commit/4a0abfa60) | reads mouse and keyboard as soon as something arrives | about 0.45 ms less input lag | ✅ |
| [Update rate above 1000 Hz](https://github.com/rszyma/osu-framework/commit/7d0107c64) | raises the limit for game updates | cursor about 0.25 ms newer at 2000 Hz\* | ❌ |
| [Reused sliders](../nix/osu-lazer-source-patched/patches/osu/perf/0012-Keep-the-path-of-pooled-sliders-for-the-next-slider.patch) | a new slider reuses the graphics memory of an old one, in [smaller pieces](../nix/osu-lazer-source-patched/patches/osu-framework/perf/0039-Use-smaller-vertex-buffers-for-paths.patch) | fewer slow frames when sliders appear\*\* | ✅ |
| [Merged mouse movements](https://github.com/rszyma/osu-framework/commit/9eb71baa3) | handles all mouse reports of an update together | 0.1 ms less CPU work per update with a 4000 Hz mouse | ✅ |

\* Less if Fresh input is on: for the late cursor, 0.2 to 0.3 ms. To change these two, set "Late cursor" or "Update rate" in the launcher.

\*\* Frames with more than 0.3 ms of CPU work for drawing: 1 to 2 of 1000, before 4 to 7. Measured on different maps, so the sliders were not the same. <!-- 2027-01-01, desktop PC, 180 Hz, JIT VSync. Before: 5 maps, 4.2 to 6.9. After: 1.6 (174 s) and 1.1 (219 s). -->

</details>

### Less work while hidden

While the window is hidden, for example on another workspace, the patched lazer draws [one frame per second](https://github.com/rszyma/osu-framework/commit/d69bce4a7) instead of up to 60.
That saves CPU and GPU work, and is on by default.

## Will these patches get into lazer and niri?

Not as they are.
They were written with an LLM, and neither [lazer](https://github.com/ppy/osu/blob/master/CONTRIBUTING.md) nor [niri](https://github.com/niri-wm/niri/blob/main/CONTRIBUTING.md) accepts that.
But they show what helps, and how much, so somebody could write them by hand.

- **In lazer,** most of the changes do not depend on JIT VSync, so each could be written on its own.
- **JIT VSync** works only on Linux with Wayland.
  For all platforms, Wayland first needs a standard way for the compositor to tell its deadline ([a small proposal](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/454), and [an older and larger one](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/276)).
  Then [SDL](https://github.com/libsdl-org/SDL/issues/10160), the library which lazer uses for windows and input, has to support it.
- **In niri,** the maintainer [wants to wait](https://github.com/niri-wm/niri/pull/4692#issuecomment-6185261317) with late compositing: the gain is small in practice, the code is complex, frames could drop, and tearing helps more.

## The code of all patches

- [lazer](../nix/osu-lazer-source-patched/patches/osu)
- [osu-framework](../nix/osu-lazer-source-patched/patches/osu-framework), the engine of lazer, which has most of the changes
- [niri](https://github.com/rszyma/niri/tree/low-latency), and [Smithay](https://github.com/rszyma/smithay/tree/tearing), its library, for tearing
- [Mesa](../nix/mesa-with-fix)
