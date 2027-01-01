# Pages of osu-perf-tools

**TLDR: everything in this wiki boils down to the following recommendation:**
1. For the lowest cursor latency:
   - For competitive and PCs: play with 1000 fps, with tearing enabled in the compositor.
   - Playing for fun on iGPUs or laptops:
     - If you don't care about PP: play the patched lazer with JIT VSync, in the patched niri (because it [tells lazer the render deadline](patched-niri.md#render-deadline-protocol)).
     - If you mind about PP: play the official lazer in the patched niri, with `max-render-time "adaptive"` and Adaptive VSync.
       Optionally turn on VRR, which avoids the rare tearing of Adaptive VSync, and also helps if tearing doesn't work for some reason.
2. For the lowest hitsound latency: in any case, use [exclusive ALSA](audio-latency.md) via the launcher. It works with the official lazer.

---

**Tools**

- [The doctor](doctor.md): check the system and the running game, also for stable/winello
- [The live view](live-view.md): see which frame of lazer was late, and which step made it late
- [The launcher](launcher.md): start lazer with these tools and settings
- [Exclusive ALSA](audio-latency.md): sooner hit sounds, a part of the launcher
- [Sound latency](sound-latency.md): measure your sound card or DAC with a cable

**Extras**

- [The patched niri](patched-niri.md): a compositor (the program that draws the desktop) with less latency
- [The patches](patches.md) for lazer, niri and Mesa

**Latency**

- [Latency](latency.md): tearing, VSync, VRR and the compositor compared, and which one to use

**Fixes and measurements**

- [Fixes](fixes.md): less stutter, lag and crackling, each measured before and after
- [Measurements](measurements.md): all latency numbers, with the test conditions and the hardware
