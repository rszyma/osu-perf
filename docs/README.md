# The pages of this wiki

[osu-perf](../README.md) is a wiki about latency and stutter in osu!lazer on Linux.
This page is the plan for its layout, for everyone who edits it.

All pages are directly in `docs/`, without folders.
Only the [README](../README.md) groups them.

| Group | Page | What belongs there |
|---|---|---|
| Start | [fixing-tour.md](fixing-tour.md) | the steps against input lag, late sound and stutter, in three levels |
| Improve | [fixes.md](fixes.md) | what helps without the patches, against input lag, late sound and stutter |
| Improve | [audio-latency.md](audio-latency.md) | how to get hit sounds sooner, with exclusive ALSA and the size of the buffer |
| Find the cause | [stutter.md](stutter.md) | how to find the cause with the doctor |
| Find the cause | [live-latency-breakdown.md](live-latency-breakdown.md) | what the live view shows, and how to read its chart |
| Research | [latency.md](latency.md) | where the latency comes from, from the key press to the screen and to the sound, and what differs in stable |
| Research | [low-frame-rate.md](low-frame-rate.md) | frame pacing and its measurements |
| Research | [patches.md](patches.md) | what each patch does, for lazer, niri and Mesa |
| Try | [launcher.md](launcher.md) | from installing Nix to playing |
| Try | [compositor.md](compositor.md) | the patched compositor (niri) |
| Try | [comparison.md](comparison.md) | the official and the patched lazer, on the desktop and in the patched compositor, compared |

## Rules

- **A file name is the topic:** short, without numbers, dates or versions.
  The title of a page can change, the file name cannot.
- **Links stay.**
  Do not delete or rename a page.
  If one has to go, a short page with a link to the new place stays there.
  If a heading changes, its old link stays, with `<a id="old-name"></a>` above it.
- **Each page works on its own.**
  It starts with a sentence about its topic and a link to the README, as many readers come from a search.
- **Each number says where it comes from:** a measurement, a link, or the word "estimate".
  The same goes for each "this helps".
- **Say "lazer" or "stable",** not only "osu!".
  Stable on Linux is "stable/winello".
- **Tell each thing once,** and link to it from the other pages.
- For a new page or a different layout, change this page first.
