# What each patch does

This page lists each change that [osu-perf](../README.md) makes against latency and stutter in osu!lazer ("lazer" below) on Linux, and how much it helps.
[How to try them](launcher.md)

There are patches for lazer, for the compositor [niri](https://github.com/niri-wm/niri) (the program that draws the desktop) and for the graphics driver [Mesa](https://www.mesa3d.org/).
The sound does not need a patch: lazer can go around the sound server of the desktop.

| Patches for | Scores and pp |
|---|---|
| [niri](#niri), [Mesa](#mesa) and the [sound](#sound) | ✔, they work with the official lazer |
| [lazer](#lazer) | ✖ |

In each table, the largest effect comes first.
The name of each change links to its code.
Most numbers are estimates from the code, compared with the official lazer at 1000 updates per second.
The 4 ms of niri at 180 Hz are measured.
Do not add the numbers up: some apply only to the screen, and others only to hits or sound.
[Where the latency comes from](latency.md) shows how they fit together.

## niri

| Change | What it does | What you get | How to turn it on |
|---|---|---|---|
| [**Late compositing**](https://github.com/rszyma/niri/tree/max-render-time%2Badaptive) (patched niri) | draws the desktop just before each refresh, not a full refresh early. [Some other compositors](fixes.md#which-compositors-draw-late) do this too | about 15 ms less input lag at 60 Hz, 4 ms at 180 Hz, than with niri without the patches | start the launcher in the [patched compositor](compositor.md) |

## Mesa

| Change | What it does | What you get | How to turn it on |
|---|---|---|---|
| [**Stutter fix**](../nix/mesa-with-fix/egl-wayland-trim-buffers-by-time.patch) (patched Mesa) | keeps spare frame buffers. Stock Mesa frees them all the time, and each new one can cost a frame | fewer dropped frames in fullscreen on AMD GPUs | "Patched Mesa" in the launcher |
| [**Direct scanout fix**](../nix/mesa-with-fix/radeonsi-no-undisplayable-dcc-for-scanout.patch) (patched Mesa) | lets the display read the frames of lazer directly, without an extra copy by the compositor | less GPU work per frame, on some AMD integrated GPUs | "Patched Mesa" in the launcher |

## Sound

| Change | What it does | What you get | How to turn it on |
|---|---|---|---|
| [**Exclusive ALSA**](https://github.com/rszyma/alsaforce) | lazer plays directly on the sound card with a small buffer, without the sound server of the desktop ([PipeWire](https://pipewire.org/)) | hit sounds up to 20 ms sooner, about 16 ms with the [default buffer of the launcher](audio-latency.md#the-size-of-the-buffer) | pick your sound card in the launcher. Other programs cannot use the card while you play |

## Lazer

The launcher builds lazer from source with these patches, so there is no pp and no multiplayer while you play it.
The patches pinpoint the exact places where there is still room for improvement.

> [!WARNING]
> With the patched lazer, you get no pp and cannot submit scores.
> I have no plans for it to compete with the official lazer.
> It exists only so that players can see how much better lazer could work if the osu! devs put a bit more effort into performance.
> The optimizations were found and written by an LLM, but I directed the work and stayed in the loop.

| Change | What it does | What you get | On by default |
|---|---|---|---|
| [**Frame pacing**](https://github.com/rszyma/osu-framework/commit/be6e51ada) | draws one frame per refresh, timed to finish just before the compositor needs it | about the input lag of 1000 fps at only 180 fps, [or even 45](low-frame-rate.md), and an even cursor | yes |
| [**Fewer garbage collections**](https://github.com/rszyma/osu-framework/commit/fd5ded6fb) (one of more than 10 patches) | makes less garbage in memory, and lets .NET collect it [less often during a map](https://github.com/rszyma/osu/commit/712a9afb9a). Each [collection](https://learn.microsoft.com/en-us/dotnet/standard/garbage-collection/fundamentals) freezes the game for about 1 ms, often right before a hit is judged | one freeze in about 8 minutes of play, not about 3 per second (measured in an automated test). About every third hit is judged 1 ms sooner | yes |
| [**Short scheduler slice**](https://github.com/rszyma/osu-framework/commit/58043785c) | asks the [Linux scheduler](https://docs.kernel.org/scheduler/sched-eevdf.html) to run the threads of lazer sooner when other programs keep the CPU busy | up to 2 ms less delay under load | yes |
| [**Instant key presses**](https://github.com/rszyma/osu-framework/commit/487ff9a63) | a key or button press starts a game update at once, and does not wait for the next one | hits judged up to 0.5 ms sooner on average, less on a slow CPU | yes |
| [**Instant hit sounds**](https://github.com/rszyma/osu-framework/commit/dc61882c7) | the audio thread wakes up for each hit sound, not at a fixed interval | hit sounds 0.5 ms sooner | yes |
| [**Instant drawing**](https://github.com/rszyma/osu-framework/commit/5634f8cb4) | each game update is drawn at once. Only without frame pacing | 0.5 ms less input lag | yes |
| [**Late cursor**](https://github.com/rszyma/osu/commit/dbee1f5ea3) | reads the mouse again right before the cursor is drawn | the cursor is about 0.5 ms newer, less with Fresh input | no, "Late cursor" in the launcher |
| [**Event-driven input**](https://github.com/rszyma/osu-framework/commit/4a0abfa60) | reads the mouse and the keyboard when something arrives, not once per millisecond | 0.45 ms less input lag | yes |
| [**Fresh input**](https://github.com/rszyma/osu-framework/commit/a1efe757c) | runs a game update right before each frame is drawn | the cursor is 0.4 ms newer | yes |
| [**Update rate above 1000 Hz**](https://github.com/rszyma/osu-framework/commit/7d0107c64) | raises the limit of lazer for game updates | the cursor is about 0.25 ms newer at 2000 Hz, less with Fresh input | no |
| [**Merged mouse movements**](https://github.com/rszyma/osu-framework/commit/9eb71baa3) | handles all mouse reports of one update together | 0.1 ms less CPU work per update with a 4000 Hz mouse | yes |
| [**Mouse before keys**](https://github.com/rszyma/osu-framework/commit/321241ac5) | moves the cursor first, and then handles the key press | a tap counts where the cursor is now, not where it was one update ago. This is closer to stable | yes |
| [**Current song time**](https://github.com/rszyma/osu/commit/5f9087cdca) | moves the song time forward first, and then judges the key press | a tap is no longer judged up to 1 ms too early. This is closer to stable | yes |
| [**Less work while hidden**](https://github.com/rszyma/osu-framework/commit/d69bce4a7) | draws one frame per second, not up to 60, while nobody can see the window, for example on another workspace. A recording of the window keeps all its frames in niri and KDE | less CPU and GPU work in the background. Needs Wayland and a compositor that tells lazer that it is hidden, such as the patched niri or KDE (from the code, not tried there) | yes |

Frame pacing needs Wayland and the OpenGL renderer, which is the default of lazer on Linux.
[Why not Vulkan?](low-frame-rate.md#why-opengl-and-not-vulkan)
It is most exact with the patched compositor (niri).
In other compositors, lazer has to learn from late frames when a frame has to be ready.

The osu! wiki explains [why latency and frame rate are linked](https://github.com/ppy/osu/wiki/Latency-and-unlimited-frame-rates).

## Will these patches get into lazer and niri?

Not as they are.
They were written with an LLM, and neither [lazer](https://github.com/ppy/osu/blob/master/CONTRIBUTING.md) nor [niri](https://github.com/niri-wm/niri/blob/main/CONTRIBUTING.md) accepts that.
But they show what helps and by how much, so somebody could write them again by hand.

### Into lazer

Most of the patches do not depend on frame pacing, and could go in one by one.
We do not expect that lazer accepts frame pacing like ours, as it works only on Linux with Wayland.
Frame pacing for all platforms needs these steps first:

1. Wayland gets a standard protocol with which a compositor tells its deadline.
   There is a [proposal to add the deadline to the presentation-time protocol](https://gitlab.freedesktop.org/wayland/wayland-protocols/-/merge_requests/454).
2. SDL, the library which lazer uses for windows and input, supports it, together with the equivalents on other platforms.
   SDL has open requests for [presentation protocols](https://github.com/libsdl-org/SDL/issues/9559)
   and for [frame pacing](https://github.com/libsdl-org/SDL/issues/10160).
3. Lazer updates SDL, and gets frame pacing that works on all platforms.

### Into niri

The patches trade safety for latency: the later niri draws, the easier a frame comes too late.
For a game, that can be worth it.
For a desktop, it matters less.
The maintainer of niri gave [this and other reasons](https://github.com/niri-wm/niri/pull/4692#issuecomment-6185261317) to wait with the same idea, in a pull request of somebody else.

## The code of all patches

- [lazer with the patches](https://github.com/rszyma/osu/tree/perf-patches)
- [osu-framework with the patches](https://github.com/rszyma/osu-framework/tree/perf-patches), which has most of the changes: input, sound, memory and frame pacing
- [niri with the patches](https://github.com/rszyma/niri/tree/max-render-time%2Badaptive), which composites late and reports its deadline
