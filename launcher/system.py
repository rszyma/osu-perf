"""Facts about this computer and the flake of the launcher. Each is found out once."""

import glob
import json
import os
import re
import shlex
import shutil
import socket
import struct
from fnmatch import fnmatchcase
from functools import cache

from common import DATA, FRAMEWORK_INI, LOCKED_VERSIONS, SELF_FLAKE, output_of, read_file


@cache
def installed_lazer():
    """The path of the lazer on this computer, or None. The packages of nixpkgs call it osu!, and the ones of the AUR
    osu-lazer. An AppImage has no command, but often a desktop file, for example from Gear Lever."""
    return shutil.which("osu!") or shutil.which("osu-lazer") or lazer_of_desktop_files()


def lazer_of_desktop_files():
    shared = os.environ.get("XDG_DATA_DIRS") or "/usr/local/share:/usr/share"
    for directory in [DATA, *shared.split(":")]:
        for path in sorted(glob.glob(f"{glob.escape(directory)}/applications/**/*.desktop", recursive=True)):
            lazer = lazer_of_desktop_file(read_file(path))
            if lazer:
                return lazer
    return None


def lazer_of_desktop_file(text):
    """The program which the desktop file starts, if it is lazer. Not for stable, the Flatpak, and what needs another
    program to start it, such as appimage-run."""
    entry = text.partition("[Desktop Entry]")[2].partition("\n[")[0]
    keys = dict(re.findall(r"^(\w+)[ \t]*=[ \t]*(.*?)[ \t]*$", entry, re.M))
    if keys.get("Hidden") == "true":
        return None
    try:
        words = shlex.split(keys.get("Exec", ""))
    except ValueError:
        return None
    while words and (words[0] in ("env", "gamemoderun", "mangohud") or re.match(r"\w+=", words[0])):
        words.pop(0)
    if not words:
        return None
    name = os.path.basename(words[0]).lower()
    is_appimage = (
        name.endswith(".appimage")
        and re.search(r"(?<![a-z])osu(?![a-z])", name)
        and not re.search("stable|wine", name)
    )
    if name not in ("osu!", "osu-lazer") and not is_appimage:
        return None
    path = shutil.which(words[0])  # None if it is gone
    # Some programs make a desktop file for a running program. For a build of this launcher, that is an old one,
    # without the script which sets its variables. Packages of nix have a command.
    return None if path and os.path.realpath(path).startswith("/nix/store/") else path


@cache
def only_flatpak():
    """Whether the only lazer is the Flatpak, which cannot get the sound card and the variables of the launcher."""
    return not installed_lazer() and any(
        os.path.isdir(f"{directory}/app/sh.ppy.osu") for directory in ("/var/lib/flatpak", f"{DATA}/flatpak")
    )


def misses_the_maps_of_flatpak():
    """Whether lazer starts empty here, while the Flatpak has maps. It keeps its files in a directory of its own."""
    return only_flatpak() and not os.path.exists(f"{DATA}/osu/client.realm")


def path_problem(path):
    """Why the program which was typed in cannot start, in a few words and with what to do, or None."""
    if not os.path.exists(path):
        return "not found", "there is no such file"
    if not os.path.isfile(path):
        return "a folder", "this is a folder; type the path of the program in it"
    if path.lower().endswith(".exe"):
        return "needs Wine", "this is a program for Windows; only lazer for Linux can start from here"
    if not os.access(path, os.X_OK):
        return "not executable", f"run this first: chmod +x {shlex.quote(path)}"
    return None


@cache
def installed_kind():
    return kind_of_program(installed_lazer())


def kind_of_program(lazer):
    """What a lazer is, from the name of its nix store path: official (nixpkgs'
    osu-lazer-bin), log or log+perf (this launcher's builds), unofficial (nixpkgs' osu-lazer, built from
    source), unknown, or missing."""
    if not lazer or path_problem(lazer):
        return "missing"
    real = os.path.realpath(lazer)
    for pattern, kind in (
        ("/nix/store/*-osu-lazer-bin-*", "official"),
        ("/nix/store/*-osu-lazer-*-source/*", "log+perf"),
        ("/nix/store/*-osu-lazer-*-frame-log/*", "log"),
        ("/nix/store/*-osu-lazer-*", "unofficial"),
    ):
        if fnmatchcase(real, pattern):
            return kind
    return "unknown"


@cache
def no_gamemode():
    """Why gamemoderun cannot start lazer; empty if it can. The gamemoderun of the system must match the
    gamemoded which it runs, so the launcher has none."""
    if "libgamemodeauto" in os.environ.get("LD_PRELOAD", ""):
        return "on already: the launcher runs under gamemoderun"
    if not shutil.which("gamemoderun"):
        return "needs gamemoderun in $PATH (on NixOS: programs.gamemode.enable)"
    return ""


@cache
def takes_slices():
    """Whether the scheduler lets a program ask for its slice. Older kernels ignore it."""
    version = re.match(r"(\d+)\.(\d+)", read_file("/proc/sys/kernel/osrelease"))
    return bool(version) and (int(version[1]), int(version[2])) >= (6, 12)


@cache
def has_profile_tools():
    """The launcher does not bring these tools of PipeWire, as they are big. Most desktops have them."""
    return bool(shutil.which("pw-dump") and shutil.which("wpctl"))


@cache
def has_git():
    """Whoever has a clone of lazer has git, so the launcher does not bring it."""
    return bool(shutil.which("git"))


@cache
def pacing_blocker():
    """The setting of lazer which turns off the JIT VSync: "Vulkan" or ""."""
    ini = dict(re.findall(r"^\s*(\w+)\s*=\s*(.*?)\s*$", read_file(FRAMEWORK_INI), re.MULTILINE))
    # These variables win over the setting.
    fixed = os.environ.get("OSU_GRAPHICS_RENDERER") or os.environ.get("OSU_GRAPHICS_SURFACE")
    if not fixed and ini.get("Renderer") in ("Vulkan", "Deferred_Vulkan"):
        return "Vulkan"
    return ""


@cache
def nvidia_shows_desktop():
    """Whether the monitors are only on cards with NVIDIA's own driver, which Mesa cannot use: lazer would
    draw on the CPU."""
    drivers = {
        os.path.basename(os.path.realpath(f"{os.path.dirname(path)}/device/device/driver"))
        for path in glob.glob("/sys/class/drm/card*-*/enabled")
        if read_file(path).strip() == "enabled"
        and read_file(f"{os.path.dirname(path)}/status").strip() != "disconnected"
    }
    return drivers == {"nvidia"}


def has_nvidia_driver():
    return os.path.exists("/proc/driver/nvidia/version")


# --- the compositor -----------------------------------------------------------


def wayland_globals():
    """The names of the interfaces which the compositor offers."""
    path = os.path.join(os.environ.get("XDG_RUNTIME_DIR", ""), os.environ["WAYLAND_DISPLAY"])
    names, data = [], b""
    with socket.socket(socket.AF_UNIX) as connection:
        connection.settimeout(2)
        connection.connect(path)
        # wl_display (object 1): get_registry as object 2, then sync, whose answer is object 3.
        connection.sendall(struct.pack("=IIIIII", 1, 12 << 16 | 1, 2, 1, 12 << 16 | 0, 3))
        while True:
            while len(data) < 8 or len(data) < struct.unpack_from("=I", data, 4)[0] >> 16:
                received = connection.recv(65536)
                if not received:
                    raise OSError("the compositor closed the connection")
                data += received
            sender, word = struct.unpack_from("=II", data)
            size = word >> 16
            if sender == 1 or size < 8:
                raise OSError("the compositor reports an error")
            if sender == 3:
                return names
            # wl_registry.global: a number, the length of the name with its final zero, the name.
            length = struct.unpack_from("=I", data, 12)[0]
            names.append(data[16 : 16 + length - 1].decode())
            data = data[size:]


@cache
def reports_deadline():
    """Whether the compositor offers xx_presentation_deadline_v1, or None if that is unknown (no Wayland
    session, or no answer)."""
    if not os.environ.get("WAYLAND_DISPLAY"):
        return None
    try:
        return "xx_presentation_deadline_manager_v1" in wayland_globals()
    except (OSError, struct.error, UnicodeDecodeError):
        return None


# --- the flake ------------------------------------------------------------------


@cache
def lock_nodes():
    try:
        lock = json.loads(read_file(f"{SELF_FLAKE.removeprefix('path:')}/flake.lock"))
        return lock["nodes"], lock["nodes"][lock["root"]]["inputs"]
    except (ValueError, KeyError):
        return {}, {}


def original_ref(name):
    """The unlocked ref of a flake input of the launcher, e.g. github:owner/repo/branch: where its
    latest version comes from. Empty if it is unknown."""
    nodes, inputs = lock_nodes()
    node = inputs.get(name)
    original = nodes.get(node, {}).get("original", {}) if isinstance(node, str) else {}
    if original.get("type") == "github":
        ref = f"/{original['ref']}" if original.get("ref") else ""
        return f"github:{original['owner']}/{original['repo']}{ref}"
    return original.get("url", "")


# --- the graphics driver ----------------------------------------------------------


def version(text):
    return tuple(int(part) for part in text.split("."))


@cache
def driver_versions():
    """The newest version of glibc and gcc which the system's Mesa was built with, from its search path
    for libraries."""
    found = {}
    lib = "/run/opengl-driver/lib"
    for path in [f"{lib}/libEGL_mesa.so.0", *glob.glob(f"{lib}/libgallium-*.so")]:
        try:
            with open(path, "rb") as file:
                data = file.read()
        except OSError:
            continue
        for name, number in re.findall(rb"/nix/store/[a-z0-9]{32}-(glibc|gcc)-([0-9]+(?:\.[0-9]+)+)", data):
            name, number = name.decode(), number.decode()
            if name not in found or version(number) > version(found[name]):
                found[name] = number
    return found


@cache
def needs_system_nixpkgs():
    """Why lazer has to be built with the system's nixpkgs, or "" if the locked one works. On NixOS lazer
    loads the system's Mesa from /run/opengl-driver, which needs a glibc and a libstdc++ at least as new
    as its own. With older ones, EGL fails."""
    # The flake registry has the system's nixpkgs when NixOS is built from a flake.
    if not re.search("^system flake:nixpkgs ", output_of("nix", "registry", "list"), re.MULTILINE):
        return ""
    reason = ""
    for package, locked in LOCKED_VERSIONS.items():
        driver = driver_versions().get(package)
        if not locked or not driver:
            reason = "cannot tell whether the graphics driver works with the locked one"
        elif version(locked) < version(driver):
            return f"the graphics driver needs {package} {driver}, the locked nixpkgs has {locked}"
    return reason


@cache
def lacks_driver():
    """Whether a build from Nix finds no graphics driver: it looks in /run/opengl-driver, which only NixOS
    has. It then needs the Mesa from Nix, which cannot use NVIDIA cards with NVIDIA's own driver."""
    if os.path.exists("/run/opengl-driver") or os.environ.get("__EGL_VENDOR_LIBRARY_FILENAMES"):
        return False
    drivers = {os.path.basename(os.path.realpath(path)) for path in glob.glob("/sys/class/drm/card*/device/driver")}
    return drivers != {"nvidia"}
