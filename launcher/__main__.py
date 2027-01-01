"""Usage: osu-perf [--hold] [OSU ARGS...]
       osu-perf doctor [ARGS...]

Shows on one screen how to build lazer and its latency settings, builds lazer with the system's nix from the flake of
this package, and runs it. The runtime part: points lazer at the picked ALSA playback device, takes its card from
PipeWire, and runs lazer with alsaforce, which forces the sample rate, period and buffer on the device. The card goes
back to PipeWire when the game exits.

OSU_PERF_LAUNCHER_CONFIG_DIR=DIR keeps the settings in another directory.

These variables fix their setting:
  OSU_PERF_LAUNCHER_CARD=ID[,DEV]  (e.g. DX1 or DX1,0; skip to not set one)
  OSU_PERF_LAUNCHER_CARD_PROFILE=current|name:NAME (PipeWire's profile of the card)
  OSU_PERF_LAUNCHER_VOLUME=1..100|desktop (the card's volume while lazer runs)
  ALSAFORCE_RATE=HZ                (e.g. 192000)
  ALSAFORCE_PERIOD=FRAMES          (e.g. 64)
  ALSAFORCE_BUFFER=FRAMES          (e.g. 128; else the picked periods × period)
  OSU_FRAMEWORK_MAXIMUM_FPS=HZ     (e.g. 2000)
  OSU_FRAMEWORK_KEY_DELAY=0..20    (in ms, e.g. 0.5; 0 registers keys at once)
  OSU_FRAMEWORK_LATE_CURSOR=1|0    (1: draws the cursor at the newest mouse position)
  OSU_FRAMEWORK_FRAME_PACING=1|0
  OSU_FRAMEWORK_FRAME_PACING_DEADLINE=1|0
  __GL_4718a5=0|1                  (0: NVIDIA's driver keeps no statistics, which is the NVIDIA stutter fix)
  OSU_FRAMEWORK_FRAME_LOG=FILE     (lazer writes the times of its frames to it)
  OSU_PERF_LAUNCHER_GAMEMODE=1|0   (1: start lazer with gamemoderun)
  OSU_PERF_LAUNCHER_SLICE=1|0      (0: do not ask the scheduler for shorter and sooner turns on the CPU)
  OSU_PERF_LAUNCHER_EXACT_TIMERS=1|0 (0: sleeps may end up to 0.05 ms late, as usual)
  OSU_PERF_LAUNCHER_TEARING=1|adaptive-vsync|0 (1: let the compositor of #tty show frames at once, adaptive-vsync: only late ones)
  OSU_PERF_LAUNCHER_PREFIX=COMMAND (e.g. mangohud; lazer's command goes after it)
The flake output "tty" sets these:
  OSU_PERF_LAUNCHER_DEFAULT_LAZER=system|official|tachyon|log|log+perf (until one is remembered)
  OSU_PERF_LAUNCHER_KEYS=TEXT      (the keys of the compositor, shown below the menu)
  OSU_PERF_NIRI_KDL=FILE, OSU_PERF_NIRI_TEARING_KDL=FILE, OSU_PERF_NIRI_ADAPTIVE_VSYNC_KDL=FILE (its config for each kind of tearing)

Without a terminal, the remembered picks are used: lazer gets built with them (the log goes to the state directory),
and the audio device must be remembered (or set) and plugged in."""

import glob
import os
import signal
import subprocess
import sys
import tempfile
import time
import traceback

from build import MESA_FILE, build, build_live_view, mesa_fixes
from common import (
    ALSAFORCE, BASH_PROGRAM, CACHE, CHRT, DOCTOR, FRAME_LOG, LAST_SESSION, SOUND_TIMES, die, have_terminal, info, read_file, tilde,
)  # fmt: skip
from menu import Terminal
from picks import Picks, settings_directory
from screen import Screen
from settings import SETTINGS, has_frame_log
from sound import HeldCard, set_osu_device

HELP = """\
usage: osu-perf [--hold] [OSU ARGS...]
                pick the build and settings, then build and run lazer;
       --hold   after a failure, wait for Enter before closing the terminal
       osu-perf live [FILE | --last] [ARGS...]
                show the latency and stutters of a running lazer while you play, or a recording,
                such as the --last session;
                osu-perf live --help tells more
       osu-perf doctor [--json] [--pid PID]
                check the system and the running game (lazer or stable) for latency settings
       osu-perf doctor --watch [--slow US] [--all]
                trace page flips during play: misses, slow kernel commits and their causes
       osu-perf doctor --watch-sound
                trace the sound card during play: why the sound cut out

OSU_PERF_LAUNCHER_CONFIG_DIR=DIR keeps the settings in DIR, not in ~/.local/state/osu-perf-launcher/settings"""


def parse_args(args):
    """The options of the launcher, and the arguments for lazer."""
    hold = args[:1] == ["--hold"]
    args = args[1:] if hold else args
    return hold, args


def osu_environment(picks, built, live_view):
    """The variables of lazer for the picks."""
    env = dict(os.environ)
    for id, setting in SETTINGS.items():
        # The other ones are for the launcher.
        if not setting.env.startswith(("ALSAFORCE", "OSU_FRAMEWORK", "SDL")) or picks.lock(id):
            continue
        env.pop(setting.env, None)
        if picks.applies(id) and picks[id] not in ("", "unset"):
            env[setting.env] = picks[id]
    # The live view needs it for the steps of lazer.
    writes_log = has_frame_log(picks) and picks["display-protocol"] != "x11"
    if live_view and writes_log and not env.get("OSU_FRAMEWORK_FRAME_LOG"):
        try:
            os.makedirs(CACHE, exist_ok=True)
            env["OSU_FRAMEWORK_FRAME_LOG"] = FRAME_LOG
        except OSError:
            info(f"no frame log: cannot create {tilde(CACHE)}")
    # The buffer: whole periods of the period which alsaforce forces.
    if env.get("ALSAFORCE_PERIOD") and not picks.lock("buffer-periods"):
        env["ALSAFORCE_BUFFER"] = str(int(picks["buffer-periods"]) * int(env["ALSAFORCE_PERIOD"]))

    # Always, so that the live view can also start later.
    if SOUND_TIMES:
        env.setdefault("ALSAFORCE_TIMES", SOUND_TIMES)

    if not picks.lock("nvidia-stutter-fix") and picks.applies("nvidia-stutter-fix") and picks["nvidia-stutter-fix"] == "1":
        env[SETTINGS["nvidia-stutter-fix"].env] = "0"

    if built.driver:
        env["__EGL_VENDOR_LIBRARY_FILENAMES"] = f"{built.driver}/{MESA_FILE}"
        env["LIBGL_DRIVERS_PATH"] = f"{built.driver}/lib/dri"
        env["GBM_BACKENDS_PATH"] = f"{built.driver}/lib/gbm"
        # The Vulkan renderer of lazer.
        env["VK_DRIVER_FILES"] = ":".join(sorted(glob.glob(f"{built.driver}/share/vulkan/icd.d/*.json")))
        # On X11, lazer uses GLX, which has no variable for the path of its driver.
        if picks["display-protocol"] == "x11":
            env["LD_LIBRARY_PATH"] = ":".join(filter(None, [f"{built.driver}/lib", env.get("LD_LIBRARY_PATH")]))
        info("using Mesa from Nix, as there is no /run/opengl-driver")
    if built.mesa:
        env["__EGL_VENDOR_LIBRARY_FILENAMES"] = f"{built.mesa}/{MESA_FILE}"
        info(f"using the patched Mesa (fixes: {mesa_fixes(picks)})")
    return env


def prepare_sound(picks, env, card):
    period, buffer = (env.get(f"ALSAFORCE_{name}") for name in ("PERIOD", "BUFFER"))
    if picks["alsa-device"] == "skip":
        used = [
            f"{env['ALSAFORCE_RATE']} Hz" if env.get("ALSAFORCE_RATE") else "",
            f"period {period} frames" if period else "",
            f"buffer {buffer} frames" if buffer else "",
        ]
        used = ", ".join(filter(None, used))
        info(f"playing on the audio device selected in lazer{' with ' + used if used else ''}")
        return
    name = card.find(picks["alsa-device"])
    set_osu_device(name)
    if picks.applies("card-profile") and picks["card-profile"] != "current":
        card.set_profile(picks["card-profile"].removeprefix("name:"))
    card.take()
    if picks["volume"] != "desktop":
        card.set_volume(picks["volume"])
    period, buffer = (f"{frames} frames" if frames else "of lazer" for frames in (period, buffer))
    info(
        f"playing on {card.key} ({name}) at {picks.rate} Hz, period {period}, buffer {buffer}; "
        "nothing else can use it until the game closes"
    )


def tell_settings(env):
    def tell(name, text, values=None, default=""):
        value = env.get(name, default)
        if value and (values is None or value in values):
            info(text.format(value))

    tell("OSU_FRAMEWORK_MAXIMUM_FPS", "updating at up to {} Hz")
    if env.get("OSU_FRAMEWORK_KEY_DELAY", "0") != "0":
        tell("OSU_FRAMEWORK_KEY_DELAY", "registering key presses {} ms late, like stable")
    tell("OSU_FRAMEWORK_FRAME_PACING", "JIT VSync off", "0")
    tell("OSU_FRAMEWORK_LATE_CURSOR", "the cursor is drawn at the newest mouse position", "1")
    tell("OSU_FRAMEWORK_FRAME_PACING_WAKE_UPDATE", "a game update runs right before each shown frame", "1")
    tell("OSU_FRAMEWORK_FRAME_PACING_DEADLINE", "JIT VSync uses the compositor's deadline if it reports one", "1")
    tell("__GL_4718a5", "NVIDIA stutter fix: the statistics of the driver are off", "0")
    if env.get("OSU_FRAMEWORK_FRAME_LOG"):
        info(f"lazer writes its frame log to {tilde(env['OSU_FRAMEWORK_FRAME_LOG'])}")


def set_tearing(picks):
    """Makes the niri of the flake output "tty" tear, or stop it."""
    pick = picks["tearing"] if picks.applies("tearing") else "0"
    config = os.environ.get({
        "1": "OSU_PERF_NIRI_TEARING_KDL",
        "adaptive-vsync": "OSU_PERF_NIRI_ADAPTIVE_VSYNC_KDL",
        "0": "OSU_PERF_NIRI_KDL",
    }[pick])
    if not config:
        return
    command = ["niri", "msg", "action", "load-config-file", "--path", config]
    try:
        done = subprocess.run(command, stdout=subprocess.DEVNULL, timeout=5).returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        done = False
    if pick != "0":
        which = "fullscreen windows tear" if pick == "1" else "late frames of fullscreen windows tear"
        info(which if done else "could not turn tearing on")


def with_short_slice(command):
    """Threads and programs inherit the slice, and chrt keeps the nice value.

    Unfortunately, this gives it to all threads of lazer, so the ones in the background compete with the game threads as
    before. It would be better if lazer asked for it itself, only for the threads which matter, as the patched one does."""
    chrt = [CHRT, "--other", "--sched-runtime", "500000", "0"]
    # Another policy, for example from a chrt of the player, stays.
    usual = os.sched_getscheduler(0) == os.SCHED_OTHER
    if not usual or subprocess.run([*chrt, BASH_PROGRAM, "-c", ":"], stderr=subprocess.DEVNULL).returncode != 0:
        info("could not ask for a short scheduler slice")
        return command
    info("starting lazer with a scheduler slice of 0.5 ms")
    return [*chrt, *command]


def with_exact_timers(command):
    """Threads and programs inherit the timer slack (in ns, and 0 is the default).

    Unfortunately, all threads of lazer get it, as only root can set it for another thread. It would be better if lazer
    set it itself, only for the threads which matter."""
    info("starting lazer with exact timers")
    return [BASH_PROGRAM, "-c", 'echo 1 > /proc/self/timerslack_ns; exec "$@"', "osu-perf-timers", *command]


def osu_command(picks, osu, args):
    command = [ALSAFORCE, "--", osu, *args]
    if picks.applies("gamemode") and picks["gamemode"] == "1":
        info("starting lazer with gamemoderun")
        command = ["gamemoderun", *command]
    if picks["command-prefix"] != "none":
        prefix = picks["command-prefix"].removeprefix("cmd:")
        info(f"starting lazer with the command prefix: {prefix}")
        command = [BASH_PROGRAM, "-c", f'{prefix} "$@"', "osu-perf-prefix", *command]
    if picks.applies("scheduler-slice") and picks["scheduler-slice"] == "1":
        command = with_short_slice(command)
    if picks.applies("exact-timers") and picks["exact-timers"] == "1":
        command = with_exact_timers(command)
    return command


def start_live_view(program):
    """Starts the live view in this terminal, and waits until it is ready. Returns None if it is not."""
    record = []
    try:
        os.makedirs(CACHE, exist_ok=True)
        open(LAST_SESSION, "a").close()
        record = ["--record", LAST_SESSION]
    except OSError:
        pass
    with tempfile.NamedTemporaryFile() as ready:
        command = [DOCTOR, "--live", *record, "--ready", ready.name]
        live = subprocess.Popen(command, env={**os.environ, "OSU_PERF_LIVE": program})
        while live.poll() is None and os.path.getsize(ready.name) == 0:
            time.sleep(0.1)
        if os.path.getsize(ready.name) > 0:
            return live
    info("starting lazer without the live view")
    return None


def run_osu(command, env, card, live_view):
    # The live view takes over this terminal, so lazer's output goes to a file. It starts before lazer, which would hide
    # the prompt for sudo's password.
    live = start_live_view(live_view) if live_view else None
    log, output = f"{CACHE}/osu-output.log", {}
    if live:
        file = open(log, "wb")
        output = {"stdin": subprocess.DEVNULL, "stdout": file, "stderr": file}
    osu = subprocess.Popen(command, env=env, **output)
    # Signals go on to the game, and the card goes back only when the game is gone.
    for received, sent in (
        (signal.SIGINT, signal.SIGINT),
        (signal.SIGTERM, signal.SIGTERM),
        (signal.SIGHUP, signal.SIGTERM),
    ):
        signal.signal(received, lambda *_, sent=sent: osu.send_signal(sent))
    status = osu.wait()
    status = 128 - status if status < 0 else status
    if live:
        # The card is free while the user still looks at the panel.
        card.give_back()
        live.wait()
        info(
            f"the session is in {tilde(LAST_SESSION)} until the next one. To see it again: osu-perf live --last"
        )
        if status != 0:
            info(f"the end of lazer's output, from {tilde(log)}:")
            print("\n".join(read_file(log).rstrip().split("\n")[-15:]), file=sys.stderr)
    return status


def launch(args, terminal, card):
    """Everything from the screen to the end of lazer. Returns the exit status."""
    picks, live_view = Picks(settings_directory()), False
    if have_terminal():
        screen = Screen(terminal, picks)
        try:
            launches = screen.run()
        finally:
            screen.estimates.stop()
            screen.device_watch.stop()
            terminal.give_back()
        if not launches:
            info("nothing picked")
            return None
        picks, live_view = screen.picks, screen.live_view
        picks.remember()
    elif picks.problems():
        die("\n".join(picks.problems()))

    built = build(picks)
    # Before the card is taken: the desktop keeps its sound during all builds.
    if live_view:
        live_view = build_live_view()
        if not live_view:
            info("cannot get the live view, so lazer starts without it")
    env = osu_environment(picks, built, live_view)
    prepare_sound(picks, env, card)
    tell_settings(env)
    set_tearing(picks)
    return run_osu(osu_command(picks, built.osu, args), env, card, live_view)


def main(args):
    if args[:1] in (["doctor"], ["live"]):
        signal.signal(signal.SIGPIPE, signal.SIG_DFL)  # Python ignores it, and the doctor would inherit that
        # The doctor builds and starts the live view.
        live = ["--live"] if args[0] == "live" else []
        os.execv(DOCTOR, [DOCTOR, *live, *args[1:]])
    if args[:1] in (["-h"], ["--help"]):
        print(HELP)
        return 0
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8", errors="surrogateescape")
    # They end the launcher like an error does, so that the card and the terminal go back.
    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, lambda number, _: sys.exit(128 + number))

    hold, args = parse_args(args)
    terminal, card = Terminal(), HeldCard()
    status = 1
    try:
        terminal.clear()
        status = launch(args, terminal, card)
        if status is None:  # Ctrl+Q closes at once, also with --hold
            hold, status = False, 1
    except SystemExit as error:
        status = error.code
    except Exception:
        traceback.print_exc()
    finally:
        card.give_back()
    # A failure stays readable until Enter.
    if hold and status != 0 and have_terminal():
        info(f"stopped with status {status}. Press Enter to close.")
        sys.stdin.readline()
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
