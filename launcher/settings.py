"""The settings of the launcher, each with its texts, its values, and when it applies.

Values are text, as in the remembered files: "unset" leaves lazer's own value. To add a setting, write a
class: it shows on its page in the order of this file."""

import inspect
import os
import re

import sound
import system
from common import DOT, GRAY, RESET, capitalized, die, good, have_terminal, milliseconds, note, tilde, warn

# lazer's own sample rate and period (in ms), and osu-framework's update rate. They stay when the variables
# are not set.
DEFAULT_RATE = 44100
DEFAULT_PERIOD_MS = 10
DEFAULT_UPDATE_RATE = 1000

PAGES = {"version": "Version", "graphics": "Graphics", "sound": "Sound", "input": "Frames and input", "extras": "Extras"}
SETTINGS = {}  # by id


# --- when a setting applies ---------------------------------------------------


class Need:
    """A condition on the other picks, and the text of the greyed-out row while it is not met."""

    def __init__(self, text, met):
        self.text, self.met = text, met


NOT_INSTALLED = (
    'lazer is only installed as a Flatpak, which cannot start from here: pick "official lazer (nix)" in "Version"'
    if system.only_flatpak()
    else 'no installed lazer found: pick "official lazer (nix)" in "Version" to download it'
)


def kind_of_lazer(picks):
    """The picked build, or what the installed lazer is."""
    if path := lazer_path(picks):
        return system.kind_of_program(path)
    return system.installed_kind() if picks["lazer-build"] == "system" else picks["lazer-build"]


def lazer_path(picks):
    """The path of the lazer which was typed in, or ""."""
    value = picks["lazer-build"]
    return value.removeprefix("path:") if value.startswith("path:") else ""


def is_built(picks):
    """Whether the picked lazer comes from nix. The others are on this computer already."""
    return picks["lazer-build"] != "system" and not lazer_path(picks)


def reads_framework_settings(picks):
    """Whether the picked lazer reads the settings of the patched osu-framework."""
    return kind_of_lazer(picks) == "log+perf"


def has_frame_log(picks):
    """Whether the picked lazer can write the frame log."""
    return kind_of_lazer(picks) in ("log", "log+perf")


SOURCE_BUILD = Need("only for lazer version with [+perf]", lambda picks: picks["lazer-build"] == "log+perf")
PATCHED_OSU = Need("only for lazer version with [+perf]", reads_framework_settings)
WAYLAND = Need("only on Wayland", lambda picks: picks["display-protocol"] != "x11")
MESA_GPU = Need("not with the monitor on an NVIDIA card", lambda picks: not system.nvidia_shows_desktop())
NVIDIA_DRIVER = Need("only with NVIDIA's own driver", lambda picks: system.has_nvidia_driver())
PATCHED_MESA = Need("only with a patched Mesa", lambda picks: picks["patched-mesa"] != "off")
PACING = Need("only with JIT VSync on", lambda picks: picks["jit-vsync"] != "0")
OUR_NIRI = Need(
    "only in the patched compositor (#tty)", lambda picks: bool(os.environ.get("OSU_PERF_NIRI_TEARING_KDL"))
)
OFFICIAL_CODE = Need("this lazer does it by itself", lambda picks: not reads_framework_settings(picks))
SLICES = Need("needs Linux 6.12 or later", lambda picks: system.takes_slices())
DEVICE = Need("only with an ALSA device picked", lambda picks: picks["alsa-device"] != "skip")
PROFILE_TOOLS = Need("needs pw-dump and wpctl on your system", lambda picks: system.has_profile_tools())
# The variables also work without a device: alsaforce uses them for the one which lazer opens.
RATE_USED = Need(DEVICE.text, lambda picks: DEVICE.met(picks) or picks.lock("sample-rate"))
PERIOD_USED = Need(DEVICE.text, lambda picks: DEVICE.met(picks) or picks.lock("period-size"))
PERIOD_SET = Need("only with a period size set", lambda picks: picks["period-size"] != "unset")


# --- kinds of settings --------------------------------------------------------


class Setting:
    id = ""  # also the name of the file with its pick
    page = ""
    title = ""
    row = ""  # the title in the row, where a setting which only applies with the row above shows as part of it
    what = ""  # in messages
    env = ""  # the variable which fixes the setting
    about = ""  # what it is for. Stays the same whatever the value: the list describes each choice.
    help = ""  # the long explanation
    default = "unset"
    needs = ()
    values = ()
    range = ""  # of the numbers which can be typed in. Others fail in the driver or crackle loudly.
    switches = False  # Enter picks the other value, instead of opening the list
    warns_in_row = False  # the warning is short enough for the row

    def __init_subclass__(cls):
        cls.help = inspect.cleandoc(cls.help)
        if cls.id:
            cls.row = cls.row or cls.title
            SETTINGS[cls.id] = cls()

    def unused_because(self, picks):
        """Why it does not apply with the other picks, or ""."""
        return next((need.text for need in self.needs if not need.met(picks)), "")

    def valid(self, value):
        return value in self.values

    def first_value(self):
        """The value until another one is picked."""
        return self.default

    def from_env(self, value):
        if not self.valid(value):
            die(f"{self.env}={value} is not a {self.what} in {self.range or '1|0'}")
        return value

    def choices(self, picks):
        """What the list shows, best first. Values in <> ask for more."""
        return list(self.values)

    def label(self, value, picks):
        """How the screen shows the value."""
        return value or "-"

    def name(self, value, picks):
        """The value in the list."""
        return self.label(value, picks)

    def fact(self, value, picks):
        """A few words about the value, next to it in the list. Empty if its name says it all."""
        return ""

    def describe(self, value, picks):
        """What else to know about the value, below the list."""
        return ""

    def explain(self, picks):
        """The long explanation."""
        return self.help

    def warning(self, picks):
        """A problem with the picked value, or a good sign."""
        return ""


class Switch(Setting):
    values = ("1", "0")
    switches = True

    def label(self, value, picks):
        return {"1": "on", "0": "off"}.get(value, "-")


class Number(Setting):
    pattern = r"[1-9][0-9]*"
    unit = ""
    usual = ()
    own = None  # lazer's own value, which "unset" means. Only usual values which are better show.

    @property
    def range(self):
        low, high = self.limits
        return f"{low}..{high} {self.unit}".rstrip()

    def valid(self, value):
        if self.own and value == "unset":
            return True
        low, high = self.limits
        return bool(re.fullmatch(self.pattern, value)) and low <= float(value) <= high

    def own_value(self, picks):
        return self.own

    def choices(self, picks):
        own = self.own_value(picks)
        values = {float(value): value for value in self.usual if not own or self.better(int(value), own)}
        if self.valid(picks[self.id]) and picks[self.id] != "unset":
            values[float(picks[self.id])] = picks[self.id]
        if own:
            values[float(own)] = "unset"
        return [values[number] for number in sorted(values)]

    def better(self, value, own):
        return value > own


# --- lazer -----------------------------------------------------------------------


class LazerBuild(Setting):
    id, page, title, what = "lazer-build", "version", "Version", "lazer build"
    # Words in the names of the values, and what they mean.
    legend = (
        ("patched", "built from source, no score submission"),
        ("+log", "with patches for more detailed Live View"),
        ("+perf", "with patches for latency and stutters (experimental)"),
    )
    values = ("system", "official", "tachyon", "log", "log+perf")

    def valid(self, value):
        return value in self.values or value.startswith("path:/")

    def first_value(self):
        # Without an installed lazer, the official one from nix is the closest to it.
        usual = "official" if system.installed_kind() == "missing" else "system"
        value = os.environ.get("OSU_PERF_LAUNCHER_DEFAULT_LAZER") or usual
        if not self.valid(value):
            die(f"OSU_PERF_LAUNCHER_DEFAULT_LAZER={value} is not system, official, tachyon, log or log+perf")
        return value

    def label(self, value, picks):
        if value.startswith("path:"):
            return tilde(value.removeprefix("path:"))
        names = {
            "<path>": "other lazer",
            "official": "official lazer (nix)",
            "tachyon": "official tachyon (nix)",
            "log": "patched lazer [+log]",
            "log+perf": "patched lazer [+log, +perf]",
        }
        installed = {"official": "official ", "missing": "official ", "unknown": "", "log": "patched ", "log+perf": "patched "}
        return names.get(value) or f"{installed.get(system.installed_kind(), 'unofficial ')}lazer (system)"

    def fact(self, value, picks):
        if value.startswith("path:"):
            problem = system.path_problem(value.removeprefix("path:"))
            return warn(problem[0]) if problem else "Enter changes the path" if value == picks[self.id] else ""
        if value == "<path>":
            return "type the path, such as ~/Downloads/osu.AppImage"
        if value == "official":
            return "newest release"
        if value == "tachyon":
            return "newest pre-release"
        if value == "system":
            known = {
                "missing": self.missing(),
                "official": "installed on this computer",
                "unknown": "a build of unknown origin",
            }
            return known.get(system.installed_kind(), known["official"])
        return ""

    def describe(self, value, picks):
        text = self.describe_build(value)
        if value != "system" and system.misses_the_maps_of_flatpak():
            text += (
                "\n\n⚠ Your maps and scores are in the Flatpak (~/.var/app/sh.ppy.osu/data/osu), "
                "and this lazer does not see them: it starts with its own, empty folder."
            )
        return text

    def describe_build(self, value):
        if value == "<path>" or value.startswith("path:"):
            path = value.removeprefix("path:")
            problem = system.path_problem(path) if value != "<path>" else None
            return (f"⚠ {problem[1]}\n\n" if problem else "") + (
                "A lazer which the launcher does not find by itself, such as an AppImage in a folder or your own build. "
                "It starts as it is, without a build."
            )
        if value == "log+perf":
            return (
                "lazer and osu-framework with the latency patches, built on this computer from two sources, which show below it once it is picked. "
                "That takes 1-2 minutes after a change. Scores are not submitted, and there is no pp and no multiplayer."
            )
        if value == "log":
            return (
                "The code of the official lazer, which also records when each frame was updated, drawn and shown, for the live view. "
                "It has none of the latency patches, so it shows what makes the official lazer stutter. "
                "Built on this computer in 1-2 minutes. Scores are not submitted, and there is no pp and no multiplayer."
            )
        if value in ("official", "tachyon"):
            source = system.original_ref("lazer-tracking") or "the lazer-tracking flake on GitHub"
            source = re.sub(r"^github:([^/]+/[^/?]+).*", r"https://github.com/\1", source)
            if value == "tachyon":
                about = (
                    f"ppy's official build of the Tachyon release stream, packaged in {source}. It gets updates earlier and "
                    "more often than the normal release, and can have more bugs.\n\n"
                    "⚠ It uses the same maps and scores as the other lazers. After an update that changes the database, "
                    "an older lazer starts without them, until it has that update too."
                )
            else:
                about = f"ppy's official build, packaged in {source}. It is the newest release, and scores are submitted."
            return (
                f"{about}\n\n"
                "It does not have the latency patches, so JIT VSync, the update rate and the key delay do not apply."
            )
        if system.installed_kind() == "missing":
            if system.only_flatpak():
                return (
                    "The lazer which is installed on this computer. You have only the Flatpak, and it runs in a sandbox, "
                    "so the launcher cannot start it with these settings."
                )
            return (
                'The lazer which is installed on this computer. There is no "osu!" or "osu-lazer" in $PATH, '
                "and no desktop file of an AppImage."
            )
        return f"The lazer which is installed on this computer, without a build: {system.installed_lazer()}"

    def warning(self, picks):
        if kind_of_lazer(picks) == "missing":
            path = lazer_path(picks)
            return warn(system.path_problem(path)[0]) if path else self.missing()
        return warn("without the maps of your Flatpak") if system.misses_the_maps_of_flatpak() else ""

    @staticmethod
    def missing():
        return warn("only found as a Flatpak" if system.only_flatpak() else "not found")


class Source(Setting):
    page = "version"
    default = "locked"
    needs = (SOURCE_BUILD,)
    input = ""  # of the flake
    repository = ""

    def valid(self, value):
        ref = r"ref:[a-z][a-z0-9+]*:[^\s]*[^\s.,]"
        return value == "locked" or bool(re.fullmatch(rf"branch:/.+@[^@]+|tree:/.*|{ref}", value))

    def clone(self, value):
        """The path of the local clone in the value, or ""."""
        kind, _, rest = value.partition(":")
        return {"tree": rest, "branch": rest.rpartition("@")[0]}.get(kind, "")

    def place(self, value):
        """Where the source is, as a flake ref or the path of a clone."""
        if value == "locked":
            return f"{system.original_ref(self.input) or self.input} with patches"
        return tilde(self.clone(value)) or value.partition(":")[2]

    def choices(self, picks):
        own = [picks[self.id]] if ":" in picks[self.id] else []
        return ["locked", *own, "<branch>", "<tree>", "<ref>"]

    def label(self, value, picks):
        kind, _, rest = value.partition(":")
        names = {"locked": "bundled", "tree": "local files", "ref": rest}
        return names.get(kind) or f"branch {rest.rpartition('@')[2]}"

    def name(self, value, picks):
        names = {"<branch>": "local branch…", "<tree>": "local files…", "<ref>": "flake ref…"}
        return names.get(value) or self.label(value, picks)

    def fact(self, value, picks):
        if value in ("<branch>", "<tree>") and not system.has_git():
            return "needs git on your system"
        facts = {
            "<branch>": "of a git clone on this computer",
            "<tree>": "of a git clone on this computer, with uncommitted changes",
            "<ref>": "for example github:owner/repo/branch",
        }
        if value.startswith("ref:"):
            return ""
        return facts.get(value) or self.place(value)

    def describe(self, value, picks):
        return {
            "locked": "The release which the patches of this launcher are for, with these patches. It changes when the launcher is updated.",
            "branch": "A branch of a git clone on this computer, without the patches of this launcher. Only what is committed gets built.",
            "tree": (
                "The files of a git clone on this computer, with uncommitted changes, and without the patches of this launcher. "
                "Files which git does not track are left out."
            ),
            "ref": "Any other place which nix can fetch from. It is built without the patches of this launcher.",
        }[value.strip("<>").partition(":")[0]]

    def explain(self, picks):
        return self.describe(picks[self.id], picks)

    def overrides(self, value):
        """The options of nix which build this source."""
        kind, _, rest = value.partition(":")
        if kind == "locked":
            return []
        clone = self.clone(value)
        refs = {
            "branch": f"git+file://{clone}?ref={rest.rpartition('@')[2]}",
            "tree": f"git+file://{clone}",
            "ref": rest,
        }
        return ["--override-input", self.input, refs[kind]]


def newest(name):
    """The options of nix which take the newest version of a flake input, not the one in flake.lock."""
    ref = system.original_ref(name)
    if not ref:
        die(f"cannot find where {name} comes from in the launcher's flake.lock")
    # Fetch the branch's newest commit, not one cached in the last hour.
    return ["--override-input", name, ref, "--option", "tarball-ttl", "0"]


class LazerSource(Source):
    id, title, row, what = "lazer-source", "lazer source", "    lazer source", "lazer source"
    about = "where the code of lazer with [+log, +perf] comes from"
    input = repository = "osu"


class FrameworkSource(Source):
    id, title, what = "framework-source", "osu-framework source", "osu-framework source"
    row = "    osu-framework source"
    about = "where the code of the patched osu-framework comes from"
    input = repository = "osu-framework"


# --- graphics -------------------------------------------------------------------


class DisplayProtocol(Setting):
    id, page, title, what = "display-protocol", "graphics", "Display protocol", "display protocol"
    env = "SDL_VIDEO_DRIVER"
    about = "whether lazer runs natively on Wayland, or on X11 through Xwayland"
    help = """
        Without this setting the release lets its SDL pick, which can be X11 even on Wayland. X11 is mainly to compare, and a fallback when Wayland breaks.
        The patched Mesa and the JIT VSync apply only on Wayland: on X11, lazer uses GLX with the system's Mesa.
    """
    values = ("wayland", "x11")
    switches = True

    def first_value(self):
        # Wayland in a Wayland session, also for the release, whose SDL would pick X11 on some Wayland
        # desktops.
        return "wayland" if os.environ.get("WAYLAND_DISPLAY") else "x11"

    def from_env(self, value):
        if not self.valid(value):
            die(f"{self.env}={value} is not wayland or x11")
        return value

    def label(self, value, picks):
        return {"wayland": "Wayland", "x11": "X11"}[value]


class Tearing(Setting):
    id, page, title, what = "tearing", "graphics", "Tearing", "tearing"
    env = "OSU_PERF_LAUNCHER_TEARING"
    about = "shows each new frame at once, with visible lines where two frames meet"
    help = """
        The compositor swaps to a new frame while the display still draws the old one, instead of waiting for the next refresh.
        At 180 Hz, that is about 3 ms faster than JIT VSync at 1000 fps, and 1.3 ms at about 700 fps (partly calculated).

        JIT VSync can stay on: it pauses while lazer tears, and comes back when lazer does not tear.
        Meanwhile, the frame limiter of lazer works. Set it to "Unlimited": with fewer frames, there is less to gain.
        Only fullscreen windows tear, and only while nothing is above them, such as a notification.
        In your own niri config, the window rule `allow-tearing true` or `allow-tearing "adaptive-vsync"` does the same.
    """
    values = ("1", "adaptive-vsync", "0")
    default = "0"
    needs = (OUR_NIRI,)

    def from_env(self, value):
        if not self.valid(value):
            die(f"{self.env}={value} is not 1, adaptive-vsync or 0")
        return value

    def label(self, value, picks):
        return {"1": "on", "adaptive-vsync": "Adaptive VSync", "0": "off"}.get(value, "-")

    def fact(self, value, picks):
        return {
            "1": "lowest latency, best for osu!standard",
            "adaptive-vsync": "only late frames tear, so fewer stutters and hardly any tear lines",
            "0": "a late frame waits for the next refresh",
        }[value]

    def describe(self, value, picks):
        if value != "adaptive-vsync":
            return ""
        return (
            "Frames in time wait for the refresh, so it does not lower the usual latency. A late frame shows at once, "
            "instead of up to a whole refresh later. With VRR it does nothing, as the display then waits for a late frame."
        )


class NvidiaStutterFix(Switch):
    id, page, title, what = "nvidia-stutter-fix", "graphics", "NVIDIA stutter fix", "NVIDIA stutter fix"
    # The driver reads the variable, and there 0 means that the statistics are off, so that the fix is on.
    env = "__GL_4718a5"
    about = "turns off statistics of NVIDIA's driver which stop lazer for 1.6 ms, again and again"
    help = """
        The driver notes how long the GPU worked on each batch of work. Once it has 1024 notes, it goes through all of them at once, and lazer waits meanwhile.
        That was every 341st frame with the patched lazer: every 0.3 seconds at 1000 fps, and every 1.9 seconds at 180 fps.
        The fix is a hidden setting of the driver, tested with an RTX 5050 and driver 620.85.02. It works with each build of lazer.

        No downside is known, but NVIDIA does not document the setting. If lazer runs worse with it, turn it off.
    """
    default = "1"
    needs = (NVIDIA_DRIVER,)

    def from_env(self, value):
        return "1" if value == "0" else "0"


class PatchedMesa(Setting):
    id, page, title, what = "patched-mesa", "graphics", "Patched Mesa", "patched Mesa"
    about = "lazer's own Mesa with the fixes below; the rest of the desktop keeps the system's Mesa"
    help = """
        Building it takes 5-20 minutes.
        It comes from a pinned nixpkgs, so it rebuilds rarely, and its version can be older than the system's Mesa. That does no harm:
        it brings its own libraries, and the kernel and the compositor interfaces are stable. To measure a fix, compare it with all fixes off
        (stock Mesa of the same version), not with this row off (the system's Mesa).
        NVIDIA's own driver does not work with Mesa, so lazer keeps that driver while the monitor is on an NVIDIA card.
    """
    default = "off"
    values = ("off", "on")
    needs = (WAYLAND, MESA_GPU)
    switches = True


class MesaStutterFix(Switch):
    id, page, title, row = "mesa-stutter-fix", "graphics", "Mesa stutter fix", "  Stutter fix"
    what = "Mesa stutter fix"
    about = "apply patch to fix microstutters on AMD GPUs with direct scanout"
    help = """
        Mesa frees spare buffers after 20 frames, and each new buffer costs a copy
        on its first direct scanout, which can make the compositor miss a vblank. With the fix, spare buffers stay until unused for 60 s.
    """
    default = "1"
    needs = (WAYLAND, MESA_GPU, PATCHED_MESA)


class MesaDirectScanoutFix(Switch):
    id, page, title, row = "mesa-direct-scanout-fix", "graphics", "Mesa direct scanout fix", "  Direct scanout fix"
    what = "Mesa direct scanout fix"
    about = "apply patch to fix broken direct scanout on Wayland (specific to some Ryzen 7000/9000 iGPUs)"
    help = """
        It helps with compositors with linux-dmabuf v6 (e.g. niri), whose hints Mesa ignores, and with AMD iGPUs without
        displayable DCC.
        Without it, the compositor can composite each frame of fullscreen lazer on Wayland.
    """
    default = "1"
    needs = (WAYLAND, MESA_GPU, PATCHED_MESA)


class MesaForceVram(Switch):
    id, page, title, row = "mesa-force-vram", "graphics", "Mesa: force VRAM alloc", "  Force VRAM alloc"
    what = "Mesa with forced VRAM alloc"
    about = "keep all of lazer's frames in VRAM, so that tearing keeps working"
    help = """
        An AMD iGPU cannot tear when lazer's frames are split between VRAM and normal RAM (GTT). That happens when the VRAM is almost full.
        Separate graphics cards are not affected.
    """
    default = "0"
    needs = (WAYLAND, MESA_GPU, PATCHED_MESA)

    def explain(self, picks):
        return f"""{self.help}

To check, run this while lazer is in fullscreen:

\tsudo sh -c 'cat /sys/kernel/debug/dri/0*:*/amdgpu_gem_info' |
\tawk '/^pid/{{o=/osu!/}} o&&$2>8e6{{n[$2" "$4]++}} END{{for(k in n)print n[k],k}}'

You need this if the same size is listed with both VRAM and GTT."""


# --- sound ----------------------------------------------------------------------


class AlsaDevice(Setting):
    id, page, title, what = "alsa-device", "sound", "ALSA device", "audio device"
    env = "OSU_PERF_LAUNCHER_CARD"
    about = "the sound card lazer plays on directly, without PipeWire in between, for lower audio latency"
    help = """
        A picked card is set as lazer's output device before it starts, and PipeWire lets go of the card while lazer runs.
        Nothing else can play on it until the game closes.
        The rows below need a picked card.
    """
    default = "skip"

    def valid(self, value):
        # A remembered card which is not plugged in stays: the menu shows it.
        return bool(value)

    def from_env(self, value):
        return value if value == "skip" or "," in value else f"{value},0"

    def choices(self, picks):
        return list(dict.fromkeys(["skip", *sound.DEVICE_NAMES, picks["alsa-device"]]))

    def label(self, value, picks):
        return "as set in lazer" if value == "skip" else value

    def fact(self, value, picks):
        return "" if value == "skip" else sound.DEVICE_NAMES.get(value) or warn("not plugged in")

    def describe(self, value, picks):
        if value == "skip":
            return "lazer's output device setting stays as it is."
        if value == picks["alsa-device"] and picks.card.usb_1:
            return "It runs at UAC1 speed (12 Mbit/s). osu-perf doctor tells if another port is faster."
        return ""

    def warning(self, picks):
        if picks["alsa-device"] == "skip":
            return ""
        if picks["alsa-device"] not in sound.DEVICE_NAMES:
            return warn("not plugged in")
        return ""


class CardProfile(Setting):
    id, page, title, row = "card-profile", "sound", "Card profile", "  Card profile"
    what, env = "card profile", "OSU_PERF_LAUNCHER_CARD_PROFILE"
    about = "which outputs of the card are on; the wrong one can mute lazer"
    help = """
        The same profiles as in pwvucontrol or pavucontrol. A profile picks the outputs of the card, such as its headphone jack, and sets
        its switches and volumes. lazer plays on the card directly, but these stay as the profile left them, so a wrong one can also mute lazer.
        A profile picked here is turned on before lazer takes the card, and comes back when the game closes, also if another one was on before.
        At current, the card keeps the profile which it has when lazer starts.
    """
    default = "current"
    needs = (DEVICE, PROFILE_TOOLS)
    warns_in_row = True

    def valid(self, value):
        return value == "current" or bool(re.fullmatch("name:.+", value))

    def choices(self, picks):
        names = [f"name:{name}" for name in picks.card.profiles[0]]
        return list(dict.fromkeys(["current", *names, picks[self.id]]))

    def label(self, value, picks):
        return value if value == "current" else picks.card.profile_name(value.removeprefix("name:"))

    def problem(self, value, picks):
        profiles = picks.card.profiles[0]
        # Without PipeWire, no profiles are known.
        if value == "current" or not profiles:
            return ""
        profile = profiles.get(value.removeprefix("name:"))
        if not profile:
            return warn("this card has no such profile")
        return warn("not plugged in") if profile.available == "no" else ""

    def fact(self, value, picks):
        now = picks.card.profiles[1]
        if value == "current":
            return f"now: {picks.card.profile_name(now)}" if now else ""
        return self.problem(value, picks) or ("on now" if value == f"name:{now}" else "")

    def describe(self, value, picks):
        # pavucontrol and pwvucontrol show the whole name.
        profile = picks.card.profiles[0].get(value.removeprefix("name:"))
        shown = not profile or self.label(value, picks) == profile.description
        return "" if shown else f"Its whole name: {profile.description}"

    def warning(self, picks):
        return self.problem(picks[self.id], picks)


class Volume(Number):
    id, page, title, row, what = "volume", "sound", "Volume", "  Volume", "volume"
    env = "OSU_PERF_LAUNCHER_VOLUME"
    about = "how loud the card plays while lazer runs"
    help = """
        The volume keys of the desktop do not reach lazer: they work through PipeWire, which lets go of the card while lazer runs.
        At the desktop volume, the card stays at the volume it had before lazer started. A percentage sets the card's own volume
        controls to the same loudness as that percentage on the desktop (PipeWire's scale: 50% is -18 dB). Outputs which are muted,
        such as the speakers while headphones are plugged in, stay muted. PipeWire sets the desktop volume again when the game closes.
        Cards with a volume knob of their own, such as many USB DACs, often have no volume control for the system: there it does nothing.
    """
    default = "desktop"
    limits, unit = (1, 100), "%"
    usual = ("10", "20", "30", "40", "50", "60", "70", "80", "90", "100")
    needs = (DEVICE,)

    def valid(self, value):
        return value == "desktop" or super().valid(value)

    def choices(self, picks):
        numbers = {*self.usual, picks[self.id]} - {"desktop"}
        return ["desktop", *sorted(numbers, key=int)]

    def label(self, value, picks):
        return "desktop volume" if value == "desktop" else f"{value}%"

    def fact(self, value, picks):
        return "as before lazer starts" if value == "desktop" else f"{sound.volume_db(value)} dB"

    def describe(self, value, picks):
        if value == "desktop":
            return "The card keeps the volume which the desktop had before lazer starts."
        return f"As loud as {value}% on the desktop."


class CardSize(Number):
    """The sizes which alsaforce forces. Only their variables get here without a device."""

    def warning(self, picks):
        if picks[self.id] == "unset":
            return ""
        if picks["alsa-device"] == "skip":
            # Through PipeWire they only size lazer's connection to it, and PipeWire's quantum and buffer add
            # their latency on top.
            return warn("pick a card as the ALSA device: with lazer's Default output, PipeWire adds its own latency")
        return self.card_warning(picks)

    def card_warning(self, picks):
        return ""


class SampleRate(CardSize):
    id, page, title, row = "sample-rate", "sound", "ALSA sample rate", "  Sample rate"
    what, env = "sample rate", "ALSAFORCE_RATE"
    about = "higher can make the card itself faster, by 2 ms on one USB DAC, but costs some CPU time"
    help = """
        The converters in a card delay the sound by a fixed number of samples, and at a higher rate these pass sooner.
        On a USB DAC (Topping DX1), that saved 2.2 ms at 192000 Hz, measured with a cable. Cards that convert everything to one rate gain nothing.
        To measure yours, run the program sound-latency of osu-perf-tools with a cable from the output to an input.
        It costs CPU time: BASS mixes more samples, and a USB card moves more data. If it crackles, go back to 44100 Hz.
        A period of the same number of frames is shorter at a higher rate, so this also changes a picked period, to keep it about as long.
        A rate the card does not support falls back to another one, which can be worse
        (`osu-perf doctor` shows the rate the card got while lazer runs).
    """
    limits, unit = (8000, 384000), "Hz"
    usual = ("192000", "96000", "48000")
    own = DEFAULT_RATE
    needs = (RATE_USED,)

    def label(self, value, picks):
        return f"{DEFAULT_RATE if value == 'unset' else value} Hz"

    def fact(self, value, picks):
        rate = DEFAULT_RATE if value == "unset" else value
        supported = {True: good("supported"), False: warn("not supported by the card"), None: ""}[
            picks.card.plays(rate)
        ]
        return " · ".join(filter(None, ["lazer default" if value == "unset" else "", supported]))

    def describe(self, value, picks):
        rate = DEFAULT_RATE if value == "unset" else value
        return f"The card supports {picks.card.rates_text}." if picks.card.plays(rate) is False else ""

    def card_warning(self, picks):
        if picks.card.plays(picks["sample-rate"]) is not False:
            return ""
        return warn(f"the card does not support this sample rate (it supports {picks.card.rates_text})")


class PeriodSize(CardSize):
    id, page, title, row = "period-size", "sound", "ALSA period size", "  Period size"
    what, env = "period size", "ALSAFORCE_PERIOD"
    about = "smaller plays hit sounds sooner; too small can crackle"
    help = """
        The game writes audio once per period, behind the rest of the buffer (the row below), which is a whole number of periods.
        So a hit sound waits for the next write, up to one period, and then for the other periods in the buffer:
        64 frames and 3 periods are 2.9 to 4.35 ms at 44100 Hz.
        With the same buffer, shorter periods crackle less and make this wait more even, but not shorter. For a shorter wait, make the buffer shorter too.
        Shorter periods wake lazer more often, which takes some CPU time.
        At the lazer default, lazer keeps its own period and a buffer of 20 ms, and the buffer row does not apply.
    """
    # For a picked card, in frames at lazer's sample rate. With lazer's own, the buffer stays at 20 ms, and
    # exclusive ALSA gains little.
    default = "64"
    limits, unit = (8, 8192), "frames"
    usual = ("8", "16", "32", "64", "128", "256", "512", "1024")
    own = True  # depends on the sample rate
    needs = (PERIOD_USED,)

    def own_value(self, picks):
        return picks.rate * DEFAULT_PERIOD_MS // 1000

    def better(self, value, own):
        return value < own

    def label(self, value, picks):
        if value == "unset":
            return f"{DEFAULT_PERIOD_MS} ms"
        return f"{milliseconds(int(value), picks.rate)} ({value} frames)"

    def name(self, value, picks):
        # The number of frames is in the next column.
        return self.label(value, picks).partition(" (")[0]

    def fact(self, value, picks):
        return "lazer default" if value == "unset" else f"{value} frames"

    def card_warning(self, picks):
        # snd-usb-audio rounds shorter ones up, as the card gets one packet per ms.
        if picks.card.usb_1 and int(picks["period-size"]) * 1000 < picks.rate:
            least = (picks.rate + 999) // 1000
            return warn(f"too short for UAC1 speed: the card uses 1 ms or more, at least {least} frames")
        return ""


class BufferPeriods(CardSize):
    id, page, title, row = "buffer-periods", "sound", "ALSA buffer", "  Buffer"
    what = "buffer size in periods"
    about = "fewer plays hit sounds sooner; too few can crackle"
    help = """
        The buffer, in periods of the period size above. A hit sound waits for its whole length at most, and for one period less at least.
        That least wait is also how late lazer can be before the sound cuts out. So if it crackles, add a period here first.
        Crackles can come only under CPU load, and as rarely as once a minute or two: play a few full maps before you keep a setting. Almost all cards need at least 2: with 1 there is nothing to play while
        the game writes.
    """
    default = "3"  # lazer can be as late as with 2 periods of twice the size, and hit sounds come sooner
    limits, unit = (2, 16), "periods"
    usual = ("2", "3", "4", "5", "6")
    needs = (PERIOD_USED, PERIOD_SET)

    def label(self, value, picks):
        frames = int(value) * PeriodSize.own_value(SETTINGS["period-size"], picks)
        if picks["period-size"] != "unset":
            frames = int(value) * int(picks["period-size"])
        return f"{milliseconds(frames, picks.rate)} ({value} periods)"

    def name(self, value, picks):
        return self.label(value, picks).partition(" (")[0]

    def fact(self, value, picks):
        return f"{value} periods"


# --- frames and input -------------------------------------------------------------


class JitVsync(Switch):
    id, page, title, what = "jit-vsync", "input", "Just-in-time VSync", "just-in-time VSync"
    env = "OSU_FRAMEWORK_FRAME_PACING"
    about = "no tear lines, like VSync, but each frame is drawn just before the display needs it"
    help = """
        With it enabled, lazer measures how long frames take to render,
        and based on this, times each next frame to finish just before the compositor needs it.

        Advantages:
        - Virtually same or better latency as uncapped FPS: Shown frames are about as new as at a very high frame rate, while saving CPU and GPU.
        - More even frames (on average); a simple test to tell the difference, is to circle the cursor very fast and check for any uneven spaces between cursor appearances.

        Caveats:
        - Works only on Wayland with OpenGL; other setups (e.g. X11 or Vulkan) draw as if it were off.
        - It replaces the frame limiter of lazer, which is locked in the settings of lazer meanwhile.
        - Requires lazer version with [+perf], so no pp or multiplayer.
        - A frame can be late when the system wakes lazer late for it: mostly when the CPU is busy, or with kernel preemption other than full.
          Then a slightly older frame shows instead (a whole refresh older with 1 frame per refresh). `osu-perf doctor` checks the settings for this.
          The patched lazer asks for a short scheduler slice, which makes this rarer on Linux 6.12 or later; older kernels ignore it.
          Real-time priority would make it rarer too, but lazer asks for it only for its sound, not for drawing, so a realtime group or rtkit alone changes nothing here.
    """
    needs = (PATCHED_OSU, WAYLAND)
    warns_in_row = True

    def first_value(self):
        # Unset, the patched osu-framework turns it on.
        return "1" if have_terminal() else ""

    def warning(self, picks):
        # osu-framework paces only with OpenGL.
        blocker = system.pacing_blocker() if picks["jit-vsync"] == "1" else ""
        return warn("doesn't work with Vulkan") if blocker else ""

    def solution(self):
        """What to do about the warning, for below the list."""
        if not system.pacing_blocker():
            return ""
        return "lazer is set to Vulkan. Pick Automatic or OpenGL in lazer: Settings > Graphics > Renderer."


class FreshInput(Switch):
    id, page, title, row = "fresh-input", "input", "Fresh input", "  Fresh input"
    what, env = "fresh input", "OSU_FRAMEWORK_FRAME_PACING_WAKE_UPDATE"
    about = "lower and more even input latency, by up to one game update"
    help = """
        Runs a game update right before each shown frame is drawn, so that the frame has the newest input.

        Without it, updates run on their own timer, and a frame takes the newest one, which is up to one update old
        (up to 1 ms at an update rate of 1000 Hz). That age also changes from frame to frame.

        The cursor, the hit objects and the judgement all use the same update, so they stay in step.
        It costs at most one more update per refresh. It helps less with a higher update rate.

        To compare, look for "update age" in lazer's performance log: it shows how old the updates of the shown frames were,
        with this on and off. It needs lazer's multi-threaded mode.
    """
    default = "1"
    needs = (PATCHED_OSU, WAYLAND, PACING)


class CompositorDeadline(Switch):
    id, page, title, row = "compositor-deadline", "input", "Compositor deadline", "  Compositor deadline"
    what, env = "compositor deadline", "OSU_FRAMEWORK_FRAME_PACING_DEADLINE"
    about = "fewer late frames, with a compositor that tells its deadline (so far only a patched niri)"
    help = """
        Lets the JIT VSync use the deadline which the compositor reports for each frame:
        how long before the refresh a frame must be ready to be shown at it.

        Without it, it finds the deadline itself from frames which came too late, and each of those shows
        a slightly older frame (a whole refresh older with 1 frame per refresh). With it, it needs no late frames
        to find the deadline, or to follow it when the compositor changes it.

        Only niri with the xx_presentation_deadline_v1 patch reports its deadline so far: an experimental protocol,
        until the content_update_deadline event (wayland-protocols merge request 454) is part of Wayland.
        Other compositors ignore it, and JIT VSync works as with it off.
    """
    default = "1"  # compositors without the protocol ignore it: it then works as with it off
    needs = (PATCHED_OSU, WAYLAND, PACING)

    def warning(self, picks):
        if picks["compositor-deadline"] != "1" or system.reports_deadline() is None:
            return ""
        if system.reports_deadline():
            return good("the compositor reports its deadline")
        return warn("the compositor does not report its deadline: JIT VSync works as with this off")


class LateCursor(Switch):
    id, page, title, what = "late-cursor", "input", "Late cursor", "late cursor"
    env = "OSU_FRAMEWORK_LATE_CURSOR"
    about = "draws the cursor at the newest mouse position"
    help = """
        lazer reads the mouse at the start of a game update, and draws the cursor later, on another thread.
        With this on, it reads the mouse again just before it draws the cursor, and draws the cursor there.
        The slower the updates and the drawing, the more it helps.

        Only the picture of the cursor changes: hits, sliders and replays use the same positions as before.

        Caveats:
        - The cursor can be slightly ahead of its trail and of the rest of the frame.
        - Only for a mouse: with lazer's own tablet driver, or a tablet which the system reports as a pen, nothing changes.
        - Needs lazer and osu-framework sources with OSU_FRAMEWORK_LATE_CURSOR; others ignore it.
    """
    default = "1"
    needs = (PATCHED_OSU,)


class UpdateRate(Number):
    id, page, title, what = "update-rate", "input", "Update rate", "update rate"
    env = "OSU_FRAMEWORK_MAXIMUM_FPS"
    about = "higher lowers input latency, for more CPU and GPU time"
    help = """
        Input waits less for the next frame then.
        Without JIT VSync, and with a frame limiter of Unlimited or at least this rate, each frame is also drawn right away.
        Only the patched build reads it.
    """
    limits, unit = (60, 10000), "Hz"
    usual = ("2000", "1500")
    own = DEFAULT_UPDATE_RATE
    needs = (PATCHED_OSU,)

    def label(self, value, picks):
        return f"{DEFAULT_UPDATE_RATE if value == 'unset' else value} Hz"

    def fact(self, value, picks):
        # Input arrives at a random time, so it waits half a frame on average for the next one.
        rate = DEFAULT_UPDATE_RATE if value == "unset" else int(value)
        wait = f"input waits {milliseconds(1, rate * 2)} on average"
        return f"{wait} · lazer default" if value == "unset" else wait


class KeyDelay(Number):
    id, page, title, what = "key-delay", "input", "Key delay", "key delay"
    env = "OSU_FRAMEWORK_KEY_DELAY"
    about = "mimics the timing of stable, which registers key presses slightly late; some players may prefer it"
    help = """
        Stable reads the keys and the cursor together, once per frame. So it judges a click where the cursor is slightly after the key press,
        and a click slightly too early, while the cursor still moves to the circle, can hit. Lazer judges it where the cursor was at the press.

        In stable, the delay is half a frame on average: 0.5 ms at 1000 fps, 0.25 ms at 2000 fps.

        Caveats:
        - It is the same as a slower keyboard: hits and hit sounds come later by the same time.
        - A click slightly too late, when the cursor already leaves the circle, misses more easily.
        - Mouse buttons are not delayed.
        - Needs an osu-framework source with OSU_FRAMEWORK_KEY_DELAY; others ignore it.
    """
    default = "0"  # it only adds latency, for the feel of stable
    limits, unit = (0, 20), "ms"
    pattern = r"(0|[1-9][0-9]?)(\.[0-9]?[1-9])?"
    usual = ("0", "0.25", "0.5")
    needs = (PATCHED_OSU,)
    warns_in_row = True

    def label(self, value, picks):
        return "off" if value == "0" else f"{value} ms"

    def fact(self, value, picks):
        return {
            "0": "lowest latency",
            "0.25": "mimics stable at about 2000 fps",
            "0.5": "mimics stable at about 1000 fps",
        }.get(value, "")

    def warning(self, picks):
        return "" if picks[self.id] == "0" else note("adds latency on purpose, to mimic stable")


# --- extras -----------------------------------------------------------------------


class Gamemode(Switch):
    id, page, title, what = "gamemode", "extras", "Gamemode", "gamemode"
    env = "OSU_PERF_LAUNCHER_GAMEMODE"
    about = "runs lazer with gamemode, which applies its performance settings while lazer runs"
    help = """
        Its config tells which settings, for example the CPU governor.
        Its renice and ioprio settings also apply to lazer.

        It is off by default, because gamemode's default config can pin lazer to a few CPU cores.
        `osu-perf doctor` shows the config, and which cores lazer got.
    """
    default = "0"  # its default config can pin lazer to a few cores (pin_cores)

    def unused_because(self, picks):
        return system.no_gamemode()


class SchedulerSlice(Switch):
    id, page, title, what = "scheduler-slice", "extras", "Short scheduler slice", "short scheduler slice"
    env = "OSU_PERF_LAUNCHER_SLICE"
    about = "lazer waits less for its turn when other programs keep the CPU busy"
    help = """
        The Linux scheduler lets programs take turns on a busy CPU core. A program which asks for shorter turns (slices) gets them sooner.
        With this on, lazer asks for 0.5 ms. The default is about 3 ms.

        It works with the official lazer, and it needs no root.
        On an idle CPU, it changes nothing. How much it helps under load is not measured yet.

        Caveat: all threads of lazer get it, also the ones in the background, which then compete with the game threads as before.
        It would be better if lazer did this itself, only for the threads which matter, as the patched lazer does.
        `osu-perf doctor` shows the slice of each thread.
    """
    default = "1"
    needs = (OFFICIAL_CODE, SLICES)


class ExactTimers(Switch):
    id, page, title, what = "exact-timers", "extras", "Exact timers", "exact timers"
    env = "OSU_PERF_LAUNCHER_EXACT_TIMERS"
    about = "lazer wakes up from short sleeps up to 0.05 ms sooner"
    help = """
        Linux may end the sleep of a program up to 0.05 ms late, so that the CPU wakes up less often (timer slack).
        Lazer sleeps between frames with a frame limiter or JIT VSync. With this on, those sleeps end on time.

        It works with every lazer and needs no root. The gain in lazer is not measured yet.

        Caveats:
        - All threads of lazer get it, as only root can set it for single ones. It would be better if lazer did this itself, only for the threads which matter.
        - The CPU wakes up slightly more often, which costs a bit of battery.
    """
    default = "1"


class CommandPrefix(Setting):
    id, page, title, what = "command-prefix", "extras", "Command prefix", "command prefix"
    env = "OSU_PERF_LAUNCHER_PREFIX"
    about = "a command to start lazer with, e.g. mangohud or taskset"
    help = """
        For example taskset -c 2-5, or env VAR=value.
        lazer's command goes after it as its arguments, as with %command% in Steam's launch options:

        COMMAND gamemoderun alsaforce -- osu! ARGS (gamemoderun only with the Gamemode row on).

        bash reads it, so quotes, $VARIABLES and VAR=value before the command work.
        The command must start lazer itself, and stay until lazer exits: the sound card goes back to PipeWire once it exits.
        Ctrl+C and the signals of the launcher go to it, not to lazer.
    """
    default = "none"

    def valid(self, value):
        return value == "none" or bool(re.fullmatch(r"cmd:.*\S.*", value))

    def from_env(self, value):
        if not self.valid(f"cmd:{value}"):
            die(f"{self.env} has no command")
        return f"cmd:{value}"

    def choices(self, picks):
        return list(dict.fromkeys(["none", picks[self.id], "<cmd>"]))

    def label(self, value, picks):
        return value.removeprefix("cmd:")

    def name(self, value, picks):
        return "command…" if value == "<cmd>" else self.label(value, picks)

    def fact(self, value, picks):
        return "for example mangohud" if value == "<cmd>" else ""

    def describe(self, value, picks):
        return f"Starts lazer as: {self.label(value, picks)} … osu!" if value.startswith("cmd:") else ""


# --- what the screen shows of a page ------------------------------------------------


def page_settings(page):
    return [setting for setting in SETTINGS.values() if setting.page == page]


class Part:
    """A part of the summary of a page, about a setting if it has one."""

    def __init__(self, text, id=None, color=RESET):
        self.text, self.id, self.color = text, id, color


def summary(page, picks):
    """The picks on the page. What has its usual value shows only where the line is empty without it."""
    parts = []

    def label(id):
        return SETTINGS[id].label(picks[id], picks)

    def add(id, usual=None, text=""):
        if picks.applies(id) and picks[id] != usual:
            parts.append(Part(text or label(id), id))

    if page == "version":
        add("lazer-build")
        add("lazer-source", "locked", f"lazer: {label('lazer-source')}")
        add("framework-source", "locked", f"osu-framework: {label('framework-source')}")
    elif page == "graphics":
        add("display-protocol")
        add("tearing", "0", "tearing" if picks["tearing"] == "1" else "")
        add("nvidia-stutter-fix", "1", "no NVIDIA stutter fix")
        add("patched-mesa", "off", "patched Mesa")
        if picks.applies("patched-mesa") and picks["patched-mesa"] == "off":
            parts.append(Part("system Mesa"))
        add("mesa-stutter-fix", "1", "no stutter fix")
        add("mesa-direct-scanout-fix", "1", "no direct scanout fix")
        add("mesa-force-vram", "0", "forced VRAM alloc")
    elif page == "sound":
        add("alsa-device")
        add("card-profile", "current")
        add("volume", "desktop")
        add("sample-rate", "unset")
        fixed = os.environ.get("ALSAFORCE_BUFFER")
        if picks.applies("buffer-periods"):
            frames = int(fixed or int(picks["period-size"]) * int(picks["buffer-periods"]))
            changed = "buffer-periods" if picks["period-size"] == picks.default["period-size"] else "period-size"
            add(changed, text=f"{milliseconds(frames, picks.rate)} buffer")
        elif picks.applies("period-size") and not fixed:
            parts.append(Part(f"{2 * DEFAULT_PERIOD_MS} ms buffer"))
    elif page == "input":
        if not picks.applies("update-rate"):
            return [Part(SETTINGS["update-rate"].unused_because(picks), color=GRAY)]
        if not picks.applies("jit-vsync"):
            parts.append(Part("no JIT VSync"))
        add("jit-vsync", text="no JIT VSync" if picks["jit-vsync"] == "0" else "JIT VSync")
        add("fresh-input", "1", "no fresh input")
        add("compositor-deadline", "1", "no compositor deadline")
        add("late-cursor", "1", "no late cursor")
        add("update-rate", "unset", f"{label('update-rate')} updates")
        add("key-delay", "0", f"{label('key-delay')} key delay")
    elif page == "extras":
        add("gamemode", "0", "gamemode")
        add("scheduler-slice", "1", "no short scheduler slice")
        add("exact-timers", "1", "no exact timers")
        add("command-prefix", "none")
        if not parts:
            parts.append(Part("none on"))
    return parts


def summary_line(page, picks):
    return DOT.join(
        f"{picks.color(part.id) if part.id else part.color}{part.text}{RESET}" for part in summary(page, picks)
    )


def about_text(setting):
    return setting.about if setting.about.startswith(("osu", "lazer")) else capitalized(setting.about)
