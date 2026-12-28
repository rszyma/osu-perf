# The pages of this wiki

[osu-perf](../README.md) is a wiki about latency and stutter in osu!lazer on Linux.
This page is the plan for its layout, for everyone who edits it.

All pages are directly in `docs/`, without folders.
Only the [README](../README.md) groups them.

| Group | Page | What belongs there |
|---|---|---|
| Start | [fixing-tour.md](fixing-tour.md) | the path through all fixes and tools, in three levels |
| Improve | [fixes.md](fixes.md) | only fixes that were measured before and after on a real computer |
| Improve | [audio-latency.md](audio-latency.md) | exclusive ALSA, the buffer, crackling |
| Research | [latency.md](latency.md) | the steps from the input to screen and sound, tearing, how exactly a hit is judged |
| Research | [low-frame-rate.md](low-frame-rate.md) | just-in-time VSync, integrated GPUs, tested hardware |
| Research | [patches.md](patches.md) | each patch for lazer, niri and Mesa, upstream |
| Find the cause | [stutter.md](stutter.md) | running the doctor, what it checks, stable/winello |
| Find the cause | [live-latency-breakdown.md](live-latency-breakdown.md) | the live view and its chart |
| Try | [launcher.md](launcher.md) | Nix, the menu, removing everything |
| Try | [patched-niri.md](patched-niri.md) | the `#tty` steps, shortcuts, settings, drivers |
| Try | [comparison.md](comparison.md) | the four ways to play, side by side |

## Rules

- **Only what somebody here measured, built or tried.**
  General advice that anyone can get from an LLM or a web search does not belong here.
- **A file name is the topic:** short, without numbers, dates or versions.
  The title of a page can change, the file name cannot.
- **Links stay.**
  Do not delete or rename a page.
  If one has to go, a short page with a link to the new place stays there.
  If a heading changes, its old link stays, with `<a id="old-name"></a>` above it.
- **Each page works on its own.**
  It starts with a sentence about its topic and a link to the README, as many readers come from a search.
- **The answer comes first:** what the reader gets or has to do.
  Then come the details, and at the end the proof, with its test conditions and date.
- **Each number says where it comes from:** a measurement, a link, or the word "estimate".
  The same goes for each "this helps".
- **Say "lazer" or "stable",** not only "osu!".
  Stable on Linux is "stable/winello".
- **Tell each thing once,** on the page of its topic in the table above.
  Other pages have at most one short sentence and a link.
- **Table cells are short:** a few words, to compare or to look up.
  Longer explanations go into the text.
- For a new page or a different layout, change this page first.
