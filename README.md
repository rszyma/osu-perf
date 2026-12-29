<!-- AI not allowed edit and suggest edits to this file -->

# osu-perf-tools

Goal is to help find issues with osu on **Linux** (mainly lazer, but also winello/stable).
Such as low fps, stutter, high latency, cursor lag.

Tools here:

- **doctor** - a tool to automatically detect 20+ common system issues, and suggests a fix.
- **live view** - a profiling tool to measure and diagnoze performance **while lazer is runing**.
- **extras** - patched osu, patched niri (compositor), hotfixes for mesa, NVidia and openGL.
- **launcher** - a tool that bundles **all above tools** + exclusive low latency (ALSA) audio tweaks.

<!-- - It works with official (appimage and flatpak) lazer releases. -->

## How to run

#### Doctor tool (standalone)

This gets you a quick diagnosis of system health for any latency-sensitive games (like osu).
No dependencies needed, works on any Linux system.
To run:
```console
curl -fLO https://raw.githubusercontent.com/rszyma/osu-perf-tools/main/doctor/doctor.py
python3 doctor.py
```

#### Launcher (lazer-only) 

The Launcher tool runs osu!lazer allowing to selectively toggle its features/tweaks/fixes.\
Requires [Nix][nix] installed first. To run:

```console
nix run github:rszyma/osu-perf-tools#launcher
```

For the gist of features it offers see the screenshots at the bottom of this page.\
All features are described here: [./docs/launcher.md](./docs/launcher.md).

#### Launcher from TTY (performance profiling)

Alternatively (advanced): run lancher inside a patched compositor (niri) directly from TTY (e.g. Ctrl+Alt+3).\
It captures more details about graphics pipeline, for improved analysis in Live View.\
Consult the docs first: [./docs/patched-niri.md](./docs/patched-niri.md)

```console
nix run github:rszyma/osu-perf-tools#tty
```

[nix]: https://nixos.org/download/#nix

## Screenshots

#### Doctor

<picture>
  <img src="images/doctor.png" height="100px" alt="Screenshot of terminal, featuring doctor tool output - many checks passed, but found 4 warnings.">
</picture>

#### Launcher

<picture>
  <img src="images/sound.png" height="100px" alt="Screenshot of terminal, featuring the launcher's main menu, with Sound submenu expanded">
</picture>

<picture>
  <img src="images/settings.png" height="100px" alt="Screenshot of terminal, featuring the launcher's main menu, with Frames And Input submenu expanded.">
</picture>

#### "Launch with live view" option in the lancher

<picture>
  <img src="images/frame.png" height="100px" alt="Screenshot of terminal, featuring the Live View, after some gameplay, zoomed on a single frame">
</picture>

<picture>
  <img src="images/live.png" height="100px" alt="Screenshot of terminal, featuring the Live View overview after some gameplay.">
</picture>

## License

MIT
