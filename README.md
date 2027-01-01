<!-- AI not allowed edit and suggest edits to this file -->

# osu-perf-tools

Goal is to help find and solve issues with osu on **Linux** (mainly lazer, but also winello/stable).
Such as low fps, stutter, high latency, cursor lag.

Many of the available tools/tweaks (like ALSA params or mesa patches) **work with official osu lazer**, so the online functionality is preserved.
Some features however require deeper modification (patching lazer code) - in such case score submission will be auto-disabled.

All the tools here packaged in a single "Launcher" executable.\
"Doctor" tool is also available as standalone python script, no dependencies required.

Tools here:

- **doctor** - a tool to automatically detect 20+ common system issues, and suggests a fix.
- **launcher** - a TUI program, that includes doctor and the following tools:
  - exclusive low latency (ALSA) audio - with tweakable parameters, like buffer size.
  - **live view** - a tool to measure and diagnoze performance **while lazer is runing**.
  - **extras** - hotfixes for mesa, NVidia and openGL, patched osu, patched niri (compositor), 

---

<p align="center">
  <a href="images/launcher.png">
    <img src="images/launcher.png" alt="Screenshot of terminal, featuring the launcher's main menu">
  </a>
  <br>
  <sub><em>Launcher main menu</em></sub>
</p>

<!-- - It works with official (appimage and flatpak) lazer releases. -->

## How to run

There are 3 ways to run, depending on what you need:

#### Doctor tool (standalone)

This gets you a quick diagnosis of system health for any latency-sensitive games (like osu).
No dependencies needed, works on any Linux system.
To run:
```console
curl -fLO https://raw.githubusercontent.com/rszyma/osu-perf-tools/main/doctor/doctor.py
python3 doctor.py
```

#### Launcher (lazer-only) 

Every other tool from here, other than doctor, can only be ran via the launcher.\
Requires [Nix][nix] installed first. To run:

```console
nix run github:rszyma/osu-perf-tools#launcher
```

#### Launcher from TTY

Alternatively (advanced): run lancher inside a patched compositor (niri) directly from TTY (e.g. Ctrl+Alt+3).\
It captures much more details about graphics pipeline, for better analysis in Live View.\
Consult the docs first: [./docs/patched-niri.md](./docs/patched-niri.md)

```console
nix run github:rszyma/osu-perf-tools#tty
```

[nix]: https://nixos.org/download/#nix

## Documentation

Tools manual, latency guides, various experiments, benchmarks: [./docs/README.md](./docs/README.md)

## Screenshots

#### Doctor

<a href="images/doctor.png">
  <img src="images/doctor.png" height="100px" alt="Screenshot of terminal, featuring doctor tool output - many checks passed, but found 4 warnings.">
</a>

#### Launcher

<a href="images/sound.png">
  <img src="images/sound.png" height="100px" alt="Screenshot of terminal, featuring the launcher's main menu, with Sound submenu expanded">
</a>

<a href="images/settings.png">
  <img src="images/settings.png" height="100px" alt="Screenshot of terminal, featuring the launcher's main menu, with Frames And Input submenu expanded.">
</a>

#### "Launch with live view" option in the lancher

<a href="images/frame.png">
  <img src="images/frame.png" height="100px" alt="Screenshot of terminal, featuring the Live View, after some gameplay, zoomed on a single frame">
</a>

<a href="images/live.png">
  <img src="images/live.png" height="100px" alt="Screenshot of terminal, featuring the Live View overview after some gameplay.">
</a>

## License

MIT
