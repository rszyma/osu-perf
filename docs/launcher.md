# The launcher

The launcher is a menu in the terminal that starts osu!lazer on Linux.
It picks which lazer runs, sends its sound straight to your sound card, and records late frames while you play.

[Back to osu-perf-tools](../README.md)

```text
› Launch                    ✔ ready
  Launch with live view
  Doctor

  Profile                   default

  lazer                     system lazer
  Graphics                  Wayland · system Mesa
  Sound                     DX1,0 · 4.35 ms buffer
  Frames and input          only for the patched lazer
  Extras                    none on
```

[Install Nix](#install-nix) · [First start](#first-start) · [The menu](#the-menu) · [lazer](#lazer) · [Graphics](#graphics) · [Sound](#sound) · [Frames and input](#frames-and-input) · [Extras](#extras) · [Command line](#command-line) · [Problems](#problems) · [Remove everything](#remove-everything)

## Install Nix

Nix runs programs without mixing them into your system, on any distro.
You need a 64-bit Intel or AMD processor.
On ARM, such as a Raspberry Pi, only the [doctor](doctor.md) works.

1. Install Nix with a command from [its download page](https://nixos.org/download/).
   The first one is only for systems with SELinux disabled.
   Fedora has it on, so take the second one there (not tested yet).
2. Turn on flakes, also if you already had Nix:

   ```console
   mkdir -p ~/.config/nix
   echo "extra-experimental-features = nix-command flakes" >> ~/.config/nix/nix.conf
   ```

3. Log out and in again, so that your terminal finds `nix`.

## First start

```console
nix run github:rszyma/osu-perf-tools#launcher
```

1. Look at the row "lazer".
   If it says "not found in $PATH", open it with Enter, open the "lazer" row inside, and pick "lazer-tracking", the official release.
2. For sooner hit sounds, open "Sound", then "ALSA device", and pick your sound card.
   Other programs are silent on that card while you play.
3. Press Esc until the cursor is on "Launch", then Enter.

The launcher remembers your settings.
Next time, run the same command and press Enter.

## The menu

| Row | What it does |
|---|---|
| Launch | starts lazer; the text next to it says what has to be downloaded or built first |
| Launch with live view | starts lazer, and shows in this terminal [which frames came late and why](live-view.md); the first time, it has to be built |
| Doctor | [checks your system](doctor.md), and lazer if it runs |
| Profile | keeps several sets of settings, for example one for playing and one for testing |

The rows below them are groups of settings.
The text under the menu explains the row with the cursor.

| Key | What it does |
|---|---|
| `↑` `↓` | move |
| `Enter` | open a group or a list, or switch on and off |
| `←` `→` | change the value without opening the list |
| `Esc` | close, and go back to "Launch" |
| `0` to `9` | type your own number, in a list of numbers |
| `u` | undo changes: of the setting, of the group, or of everything on the other rows |
| `t` | in "Sound": take the buffer that the launcher suggests after crackles |
| `r` and `Del` | rename or delete a profile, in the list of profiles |
| `Ctrl+S` | save without starting lazer |
| `Ctrl+Q` | quit; changes that you did not launch or save are lost |

Blue values differ from the default, and a yellow `●` marks a change since the last launch.
A gray row with `—` has no effect with your other settings, and the text under the menu says why.

## lazer

| Setting | Default | What it does |
|---|---|---|
| lazer | system lazer | which lazer to run |
| lazer source | bundled | where the code of the patched lazer comes from |
| Framework source | bundled | the same for osu-framework, the engine of lazer |

You can pick from three (in the [patched niri](patched-niri.md#try-it-once), the patched lazer is the default):

| lazer | What it is | Scores |
|---|---|---|
| system lazer | the one that the command `osu!` starts on your system | yes, if it is an official build |
| lazer-tracking | the newest official release, [packaged for Nix](https://github.com/rszyma/lazer-tracking) | yes |
| patched lazer | lazer with [experimental patches](patches.md#lazer), built on your PC in 1 to 2 minutes | no scores, no pp, no multiplayer |

If you use the Flatpak of lazer, your maps are probably missing in the other two.

The two source rows are for people who change the code of lazer.
"bundled" is the version that comes with the launcher, and "newest" the latest commit on GitHub, which may be untested.
You can also build a branch or the uncommitted files of a git clone, or any [flake reference](https://nix.dev/manual/nix/latest/command-ref/new-cli/nix3-flake.html#flake-references).

## Graphics

These work with each lazer.

| Setting | Default | What it does |
|---|---|---|
| Display protocol | Wayland, if your desktop uses it | runs lazer on Wayland or on X11 |
| Tearing | off | shows each frame at once, with a visible line where two frames meet |
| NVIDIA stutter fix | on | turns off statistics of the NVIDIA driver that stop lazer for 1.6 ms, again and again |
| Patched Mesa | off | runs lazer with its own graphics driver, which has the next two fixes |
| Stutter fix | on | fixes microstutters on AMD GPUs with direct scanout (the display reads the frames of lazer directly) |
| Direct scanout fix | on | makes direct scanout work on some integrated GPUs of Ryzen 7000 and 9000 |

- "Tearing" works only in the [patched niri](patched-niri.md#try-it-once).
  On KDE, Hyprland and Sway, [turn it on in the desktop](tearing.md#turn-it-on).
- "NVIDIA stutter fix" is a hidden setting of the driver, tested with an RTX 5050 and driver 620.85.02.
  [Measurement, and how to use it in other games](fixes.md#turn-off-the-statistics-of-the-nvidia-driver)
- "Patched Mesa" takes 5 to 20 minutes to build, and needs Wayland.
  The rest of the desktop keeps its driver.
  It does not work with a monitor on an NVIDIA card.
  [What the two fixes do](patches.md#mesa)

## Sound

These work with each lazer.
Without a picked card, lazer plays as usual, and the other rows have no effect.

| Setting | Default | What it does |
|---|---|---|
| ALSA device | as set in lazer | plays straight on this sound card, without PipeWire (exclusive ALSA) |
| Card profile | current | which outputs of the card are on, such as the headphone jack |
| Volume | desktop volume | how loud the card is while lazer runs |
| Sample rate | 44100 Hz | leave it, as higher rarely lowers the latency and can crackle |
| Period size | 1.45 ms (64 frames) | how often lazer refills the buffer |
| Buffer | 4.35 ms (3 periods) | how long a hit sound waits at most |

With a picked card, hit sounds come about 16 ms sooner than with the 20 ms buffer of lazer (estimate).
The launcher takes the card from PipeWire when lazer starts, and gives it back when lazer closes.

- The volume keys of your desktop do not reach lazer meanwhile, so set "Volume" here.
  It does nothing on many USB DACs with their own volume knob.
- If lazer is mute, the wrong "Card profile" can be the reason.
  This row needs `pw-dump` and `wpctl`, which come with PipeWire and WirePlumber.
- To go lower, make "Period size" smaller, and play a few full maps before you keep it.
  If it crackles, play once with the live view.
  Then the launcher shows next to "Buffer" what to try, and `t` sets it.

[Buffers that worked on two computers, and what to do about crackles](audio-latency.md)

## Frames and input

These work only with the patched lazer.

| Setting | Default | What it does |
|---|---|---|
| Just-in-time VSync | on | a picture without tearing lines, and each frame is drawn just before the display needs it |
| Fresh input | on | reads your input again right before each frame |
| Compositor deadline | on | fewer late frames, only in the [patched niri](patched-niri.md) |
| Late cursor | off | draws the cursor at the newest mouse position; experimental, not for tablets with lazer's own driver or pen input |
| Update rate | 1000 Hz | higher means less input lag, for more CPU and GPU load |
| Key delay | off | registers keys late on purpose, to feel like stable: 0.5 ms is like stable at about 1000 fps |

[Just-in-time VSync](low-frame-rate.md) needs Wayland and the OpenGL renderer of lazer.
If the row warns about Vulkan, pick "Automatic" or "OpenGL" in lazer: Settings > Graphics > Renderer.
While it is on, the frame limiter of lazer is locked.

## Extras

| Setting | Default | What it does |
|---|---|---|
| Gamemode | off | starts lazer with [gamemode](https://github.com/FeralInteractive/gamemode), if it is installed |
| Frame log | off | only for the patched lazer, when you start the live view yourself in another terminal |
| Command prefix | none | puts a command in front of lazer, such as `mangohud` or `taskset -c 2-5` |

- "Gamemode" is off because its default config can pin lazer to a few CPU cores.
  The doctor shows which cores lazer got.
- "Frame log" grows by about 100 MB per hour at 180 Hz, and starts empty each time.
  "Launch with live view" turns it on by itself.
- "Command prefix" works like the launch options in Steam, with lazer's command added at the end.

## Command line

Options come after `--`:

```console
nix run github:rszyma/osu-perf-tools#launcher -- --profile testing
```

| Option | What it does |
|---|---|
| `--profile NAME` | opens this profile, only this time; a new name makes a new profile |
| `--hold` | keeps the terminal open after an error |
| `doctor` | runs the [doctor](doctor.md), with its own options after it |
| `--help` | shows all options |

Everything else goes to lazer.

Without a terminal, for example from a desktop shortcut, there is no menu, and lazer starts with the saved settings.
Launch once from a terminal before that.

<details>
<summary>Environment variables that fix a setting</summary>

A variable wins over the menu, which then shows the setting as fixed.

| Setting | Variable | Example |
|---|---|---|
| Display protocol | `SDL_VIDEO_DRIVER` | `wayland` or `x11` |
| Tearing | `OSU_PERF_LAUNCHER_TEARING` | `1` or `0` |
| NVIDIA stutter fix | `__GL_4718a5` | `0` turns the fix on |
| ALSA device | `OSU_PERF_LAUNCHER_CARD` | `DX1`, or `skip` for none |
| Card profile | `OSU_PERF_LAUNCHER_CARD_PROFILE` | `current` or `name:NAME` |
| Volume | `OSU_PERF_LAUNCHER_VOLUME` | `1` to `100`, or `desktop` |
| Sample rate | `ALSAFORCE_RATE` | `48000` |
| Period size | `ALSAFORCE_PERIOD` | `64`, in frames |
| Buffer | `ALSAFORCE_BUFFER` | `192`, in frames, not in periods |
| Just-in-time VSync | `OSU_FRAMEWORK_FRAME_PACING` | `1` or `0` |
| Fresh input | `OSU_FRAMEWORK_FRAME_PACING_WAKE_UPDATE` | `1` or `0` |
| Compositor deadline | `OSU_FRAMEWORK_FRAME_PACING_DEADLINE` | `1` or `0` |
| Late cursor | `OSU_FRAMEWORK_LATE_CURSOR` | `1` or `0` |
| Update rate | `OSU_FRAMEWORK_MAXIMUM_FPS` | `2000` |
| Key delay | `OSU_FRAMEWORK_KEY_DELAY` | `0.5`, in ms |
| Gamemode | `OSU_PERF_LAUNCHER_GAMEMODE` | `1` or `0` |
| Frame log | `OSU_FRAMEWORK_FRAME_LOG` | the path of the file |
| Command prefix | `OSU_PERF_LAUNCHER_PREFIX` | `mangohud` |

</details>

## Problems

- The download fails: run the command again.
- A build fails: the log is in `~/.local/state/osu-perf-launcher/build.log`.
- With only an NVIDIA card, and not on NixOS: the system lazer works as usual, but the other two need the [NVIDIA setup of Home Manager](https://github.com/nix-community/home-manager/blob/master/docs/manual/usage/gpu-non-nixos.md).
  This is not tested yet.
- Outside NixOS, lazer-tracking and the patched lazer are not tested on a real graphics card yet.

## Remove everything

The second command deletes everything from Nix that is not in use:

```console
rm -rf ~/.local/state/osu-perf-launcher ~/.cache/osu-perf ~/.config/osu-perf
nix-collect-garbage
```

Your lazer data stays, and Nix too ([how to uninstall it](https://nix.dev/manual/nix/latest/installation/uninstall)).
If you picked a sound card in the launcher, lazer still uses it.
Pick another output device in lazer: Settings > Audio.
