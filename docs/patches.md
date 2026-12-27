# What each patch does

These are the biggest causes of latency and stutter that [osu-perf](../README.md) has found so far in osu!lazer ("lazer" below) on Linux, and what it does against them.

| Issue | Fix | Gain | Works with the official lazer (scores count) |
|---|---|---|---|
| The desktop draws too early | [Late compositing](#niri) | about 15 ms at 60 Hz, 4 ms at 180 Hz | yes |
| Hit sounds wait in a large buffer | [Exclusive ALSA](#sound) | up to 20 ms | yes |
| The graphics driver drops frames | [Patched Mesa](#mesa) | less stutter on AMD | yes |
| Low latency needs 1000 fps | [Frame pacing](#frame-pacing) | input lag of 1000 fps at one frame per refresh | no |
| Memory cleanup freezes the game | [Fewer garbage collections](#fewer-garbage-collections) | about 1 ms on every third hit | no |
| Other programs hold lazer up | [Short scheduler slice](#short-scheduler-slice) | up to 2 ms under load | no |

Only the freezes from memory cleanup are measured, on the test laptop and in an automated test.
The other times are calculated or estimates.
Do not add them up: some are for the picture, others for hits or sound.
You can try all of these with the [launcher](launcher.md).

## Niri

The compositor is the program that draws the desktop.
[Niri](https://github.com/niri-wm/niri) draws right after a refresh, so a finished frame of lazer waits almost a full refresh before you see it.

With **late compositing**, niri draws just before the refresh instead.
That is about 15 ms less input lag at 60 Hz (estimate) than in niri without the patches.
At 180 Hz, it is about 4 ms, calculated from when niri starts to draw: 1.15 to 1.3 ms before the refresh, measured on the test desktop PC.
Some other compositors [draw late already](fixes.md#which-compositors-draw-late), so you gain less if you come from one of them.

The patched niri also tells the patched lazer when each frame has to be ready.

- **Try it:** start the launcher in the [patched compositor](compositor.md).
- **Code:** [niri with late compositing](https://github.com/rszyma/niri/tree/max-render-time%2Badaptive)

## Sound

By default, lazer plays through the sound server of the desktop, with a buffer of 20 ms.
Each hit sound has to wait in it.

With **exclusive ALSA**, lazer plays directly on the sound card with a much smaller buffer, without a patch.
Hit sounds come up to 20 ms sooner, or about 16 ms with the [default buffer of the launcher](audio-latency.md#the-size-of-the-buffer).
Other programs cannot use the card while you play.

- **Try it:** pick your sound card in the launcher.
- **Code:** [alsaforce](https://github.com/rszyma/alsaforce)

## Mesa

[Mesa](https://www.mesa3d.org/) is the usual graphics driver on Linux.
Two problems in it cost frames or GPU time when lazer runs in fullscreen on an AMD GPU:

- **Stutter fix:** Mesa frees its spare frame buffers all the time, and each new one can cost a frame.
  The [patch](../nix/mesa-with-fix/egl-wayland-trim-buffers-by-time.patch) keeps them for longer, so fewer frames get dropped.
- **Direct scanout fix:** with some integrated GPUs of Ryzen 7000 and 9000, the display cannot read the frames of lazer directly.
  The compositor then copies each one.
  This was found in niri, which uses a new version of the buffer protocol that Mesa does not fully support yet.
  The [patch](../nix/mesa-with-fix/radeonsi-no-undisplayable-dcc-for-scanout.patch), together with a [second one](../nix/mesa-with-fix/egl-wayland-surface-feedback-dmabuf-v6.patch) by a Mesa contributor, removes that copy.

**Try it:** turn on "Patched Mesa" in the launcher, which has both fixes.
It is off by default, because it takes 5 to 20 minutes to build.
Only lazer uses it, and your desktop keeps its own driver.

## Lazer

The launcher builds lazer from source with these patches, without scores and multiplayer.

> [!WARNING]
> With the patched lazer, you get no pp and cannot submit scores.
> I have no plans for it to compete with the official lazer.
> It exists only so that players can see how much better lazer could work if the osu! devs put a bit more effort into performance.
> The optimizations were found and written by an LLM, but I directed the work and stayed in the loop.

Frame pacing, fewer garbage collections and the short scheduler slice have the largest effect, and are on by default.

### Frame pacing

The official lazer does not know when the display needs a frame.
So [only a very high frame rate](https://github.com/ppy/osu/wiki/Latency-and-unlimited-frame-rates) makes sure that a fresh one is ready, and most of the frames are never shown.

With frame pacing, lazer draws one frame per refresh, and finishes it just before the compositor needs it.
So at 180 fps, [or even 45](low-frame-rate.md), the input lag is about the same as at 1000 fps (calculated, not measured side by side).
The cursor also moves more evenly, because each frame is about equally old.

It needs Wayland and the OpenGL renderer, which is the default of lazer on Linux ([why not Vulkan](low-frame-rate.md#why-opengl-and-not-vulkan)).
It is most exact in the patched niri.
In other compositors, lazer learns from late frames when a frame has to be ready.

**Code:** [frame pacing](https://github.com/rszyma/osu-framework/commit/be6e51ada)

### Fewer garbage collections

Lazer runs on .NET, which freezes the game for about 1 ms each time it [cleans up memory](https://learn.microsoft.com/en-us/dotnet/standard/garbage-collection/fundamentals).
That happened about 3 times per second in an automated test.
On the test laptop, it often came right after a key press, so about every third hit was judged 1 ms late.

More than 10 patches make less garbage.
Another one lets .NET use a larger memory budget during a map (`DOTNET_GCgen0size`, which the build of the launcher sets to 256 MB).
That leaves about one freeze in 8 minutes (calculated).
On the laptop, the log then had none in the 20,615 game updates that it recorded during 457 s of maps (2026-12-26).

**Code:** [less garbage from the mouse](https://github.com/rszyma/osu-framework/commit/fd5ded6fb), as one example, and [the larger budget during a map](https://github.com/rszyma/osu/commit/712a9afb9a)

### Short scheduler slice

When another program keeps the CPU busy, lazer has to wait for its turn.
The patch asks the [Linux scheduler](https://docs.kernel.org/scheduler/sched-eevdf.html) to run the threads of lazer sooner.
That saves up to 2 ms under load, and nothing on an idle CPU.
It needs Linux 6.12 or later.

**Code:** [short scheduler slice](https://github.com/rszyma/osu-framework/commit/58043785c)

### Hits judged closer to stable

Two patches judge a tap more exactly, and are on by default.

- **[Mouse before keys](https://github.com/rszyma/osu-framework/commit/321241ac5):** lazer moves the cursor first, and then handles the key press.
  So a tap counts where the cursor is now, not where it was one game update ago.
- **[Current song time](https://github.com/rszyma/osu/commit/5f9087cdca):** lazer moves the song time forward first, and then judges the tap.
  So a tap is no longer judged up to 1 ms too early.

### Smaller gains

Each of these saves 0.5 ms or less.
The gains are estimates, compared with the official lazer at 1000 updates per second.

| Patch | What it does | Gain | On by default |
|---|---|---|---|
| [Instant key presses](https://github.com/rszyma/osu-framework/commit/487ff9a63) | a press starts a game update at once | hits judged 0.5 ms sooner on average, less on a slow CPU | yes |
| [Instant hit sounds](https://github.com/rszyma/osu-framework/commit/dc61882c7) | a hit sound wakes the audio thread | sound 0.5 ms sooner | yes |
| [Instant drawing](https://github.com/rszyma/osu-framework/commit/5634f8cb4) | each game update is drawn at once | up to 0.5 ms less input lag | only if you turn frame pacing off |
| [Late cursor](https://github.com/rszyma/osu/commit/dbee1f5ea3) | reads the mouse again right before drawing the cursor | cursor about 0.5 ms newer\* | no |
| [Fresh input](https://github.com/rszyma/osu-framework/commit/a1efe757c) | runs a game update right before each paced frame | cursor 0.4 ms newer | yes |
| [Event-driven input](https://github.com/rszyma/osu-framework/commit/4a0abfa60) | reads mouse and keyboard as soon as something arrives | 0.35 to 0.4 ms less input lag | yes |
| [Update rate above 1000 Hz](https://github.com/rszyma/osu-framework/commit/7d0107c64) | raises the limit for game updates | cursor about 0.25 ms newer at 2000 Hz\* | no |
| [Merged mouse movements](https://github.com/rszyma/osu-framework/commit/9eb71baa3) | handles all mouse reports of an update together | 0.1 ms less CPU work per update with a 4000 Hz mouse | yes |

\* Less if Fresh input is on. To change these two, set "Late cursor" or "Update rate" in the launcher.

### Less work while hidden

While the window is hidden, for example on another workspace, the patched lazer draws [one frame per second](https://github.com/rszyma/osu-framework/commit/d69bce4a7) instead of up to 60.
That saves CPU and GPU work, and is on by default.

It needs Wayland and a compositor that tells lazer that it is hidden, such as the patched niri or KDE.
While you record the window, both let lazer draw as usual, so the recording misses no frames.
For KDE, this is from its code and not tried.

## Will these patches get into lazer and niri?

Not as they are.
They were written with an LLM, and neither [lazer](https://github.com/ppy/osu/blob/master/CONTRIBUTING.md) nor [niri](https://github.com/niri-wm/niri/blob/main/CONTRIBUTING.md) accepts that.
But they show what helps, with an estimate or a measurement of how much, so somebody could write them again by hand.

**In lazer,** most of the changes do not depend on frame pacing, so each could be written on its own.
Lazer will probably not accept this frame pacing, as it works only on Linux with Wayland.
For all platforms, these steps have to come first:

1. Wayland gets a standard way for the compositor to tell its deadline.
   There is a [proposal](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/454).
2. SDL, the library which lazer uses for windows and input, supports it, and the equivalents on other platforms.
   There are open requests for [presentation protocols](https://github.com/libsdl-org/SDL/issues/9559) and [frame pacing](https://github.com/libsdl-org/SDL/issues/10160).
3. Lazer updates SDL and uses it.

**In niri,** late compositing trades safety for latency: the later niri draws, the easier a frame comes too late.
Somebody else proposed the same idea, and the maintainer [wants to wait](https://github.com/niri-wm/niri/pull/4692#issuecomment-6185261317).
In their opinion, the gain is small in practice, the code is complex, frames could drop, and tearing helps more.

## The code of all patches

- [lazer](https://github.com/rszyma/osu/tree/perf-patches)
- [osu-framework](https://github.com/rszyma/osu-framework/tree/perf-patches), the engine of lazer, which has most of the changes
- [niri](https://github.com/rszyma/niri/tree/max-render-time%2Badaptive)
- [Mesa](../nix/mesa-with-fix)

[Where the latency comes from](latency.md) shows where these gains fit in.
