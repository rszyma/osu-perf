#!/usr/bin/env python3
# Checks the system for settings which affect the latency of osu!, and the running game for what it got:
# lazer, else stable in Wine, such as from osu-winello, or PID. It only reads.
#
# With --json it prints the same checks as one line, a JSON array of
# {"section", "status": "ok"|"info"|"warn"|"tip", "name", "detail", "hint"}.
#
# With --live, which is for `osu-perf live`, it builds and runs the live panel. That gets the other
# arguments, and the path of the doctor in $OSU_PERF_DOCTOR.
#
# With --watch it traces the compositor's page flips with bpftrace (as root) until Ctrl-C:
# flips that missed their refresh, took more than US microseconds in the kernel (default 500),
# did a FULL update or moved buffers, or came after new client buffers. --all prints every flip.
# Each display counts apart.
#
# With --watch-sound it traces the sound card and the thread of osu which feeds it, also as root,
# and says why the sound cut out.
#
# This file also runs without Nix, as it needs only Python: `python3 doctor.py`. Then it has no --live
# and --watch. The Nix package sets $OSU_PERF_FLAKE and $OSU_PERF_DOCTOR for these.
#
# How it is built: `Facts` reads the system, and each function with @check turns facts into results.
# To add a check, write such a function. They run in the order of this file.

from __future__ import annotations

import glob
import json
import os
import platform
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import time
from collections import Counter
from dataclasses import asdict, dataclass
from functools import cached_property

ROOT = ""  # the tests put a made-up /proc and /sys here
CPU = "/sys/devices/system/cpu"
USAGE = """\
usage: osu-perf-doctor [--json] [--pid PID]
       osu-perf-doctor --watch [--slow US] [--all]
       osu-perf-doctor --watch-sound"""
REAL_TIME = (1, 2, 6)  # SCHED_FIFO, SCHED_RR and SCHED_DEADLINE


# --- reading files ------------------------------------------------------------


def read_or_none(path):
    try:
        with open(ROOT + path, "rb") as file:
            # Names of devices and threads can hold bytes which are not UTF-8, for example when the
            # kernel cuts a name to 15 bytes. They are printed as "?".
            return file.read().decode(errors="surrogateescape")
    except OSError:
        return None


def read(path):
    return (read_or_none(path) or "").rstrip("\n")


def read_all(pattern):
    """The different contents of the files, sorted."""
    return sorted({text for path in paths(pattern) if (text := read(path))})


def paths(pattern):
    return [path[len(ROOT) :] for path in sorted(glob.glob(glob.escape(ROOT) + pattern))]


def exists(path):
    return os.path.exists(ROOT + path)


def readable(path):
    return os.access(ROOT + path, os.R_OK)


def real_path(path):
    return os.path.realpath(ROOT + path)[len(ROOT) :]


def find(pattern, text):
    """The first group of the first match, or ""."""
    match = re.search(pattern, text, re.MULTILINE)
    return match[1] if match else ""


def stat_fields(path):
    """The fields after "(comm)", which can hold spaces: the first one is the state, field 3."""
    return read(path).rpartition(") ")[2].split()


def netlink(connection, family, command, attribute, value, wanted):
    """Asks the kernel over generic netlink, and gives the bytes of the wanted attribute, or None."""
    data = struct.pack("=BBxxHH", command, 1, 4 + len(value), attribute) + value
    data += bytes(-len(data) % 4)
    connection.send(struct.pack("=IHHII", 16 + len(data), family, 1, 0, 0) + data)  # 1: NLM_F_REQUEST
    reply = connection.recv(65536)
    if struct.unpack_from("=H", reply, 4)[0] != family:
        return None  # an error
    at = 20
    while at + 4 <= len(reply):
        length, kind = struct.unpack_from("=HH", reply, at)
        if length < 4:
            break
        if kind == wanted:
            return reply[at + 4 : at + length]
        at += (length + 3) & ~3
    return None


def wifi_power_saving(index):
    """Whether it is on for the network interface with this number, or None. Like `iw dev NAME get power_save`."""
    try:
        with socket.socket(socket.AF_NETLINK, socket.SOCK_RAW, 16) as connection:  # 16: NETLINK_GENERIC
            connection.settimeout(1)
            family = netlink(connection, 16, 3, 2, b"nl80211\0", 1)  # CTRL_CMD_GETFAMILY
            if not family:
                return None
            # NL80211_CMD_GET_POWER_SAVE with NL80211_ATTR_IFINDEX gives NL80211_ATTR_PS_STATE.
            state = netlink(connection, int.from_bytes(family, sys.byteorder), 62, 3, struct.pack("=I", index), 93)
    except (OSError, struct.error):
        return None
    return int.from_bytes(state, sys.byteorder) == 1 if state else None


def count_of(count, one, many):
    return f"{count} {one if count == 1 else many}"


# --- facts --------------------------------------------------------------------


def kernel_log(pattern):
    """The lines since boot which match. Many distros let the first user read it, else it is empty."""
    command = ["journalctl", "-k", "-b", "-o", "cat", "--no-pager", "--grep", pattern]
    try:
        log = subprocess.run(command, check=False, capture_output=True, timeout=5).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return log.decode(errors="replace")


class UsbDevice:
    def __init__(self, path):
        self.port = os.path.basename(path)
        self.path = path
        self.speed = read(f"{path}/speed")
        self.label = read(f"{path}/product").lstrip()
        if not self.label:
            self.label = f"{read(f'{path}/idVendor')}:{read(f'{path}/idProduct')}"
        # Full or low speed.
        self.slow = self.speed in ("12", "1.5")
        # Devices at full or low speed (12 or 1.5 Mbit/s) behind a high speed (USB 2.0) hub go
        # through its transaction translator: the host starts each transfer in one 125 µs microframe
        # and collects the data 2-3 microframes later. The hub passes high speed devices straight
        # through.
        hub, dot, _ = self.port.rpartition(".")
        self.delayed = bool(dot) and self.slow and read(f"/sys/bus/usb/devices/{hub}/speed") == "480"

    @property
    def where(self):
        if "." not in self.port:
            return f"port {self.port}, no hub"
        if self.delayed:
            return f"port {self.port}, behind a USB 2.0 hub, which delays it"
        return f"port {self.port}, behind a hub, which passes it straight through"

    @cached_property
    def could_be_faster(self):
        """Whether a device at full speed supports high speed too, or None if that is unknown. The kernel asks
        each one with USB 2.0 when it is plugged in (check_highspeed in drivers/usb/core/hub.c)."""
        version = find(r"^\s*(\d+)\.", read(f"{self.path}/version"))
        if version and int(version) < 2:
            return False
        number = read(f"{self.path}/devnum")
        log = kernel_log(f"^usb {re.escape(self.port)}: (new full-speed USB device number|not running at top speed)")
        _, plugged_in, after = log.rpartition(f"new full-speed USB device number {number} ")
        return "not running at top speed" in after if number and plugged_in else None

    @property
    def audio(self):
        """The version of USB Audio Class which a sound card uses now, and its speed."""
        protocols = {"00": "UAC1", "20": "UAC2", "30": "UAC3"}  # include/uapi/linux/usb/audio.h
        for path in paths(f"{self.path}/{self.port}:*"):
            # The audio control interface.
            if read(f"{path}/bInterfaceClass") == "01" and read(f"{path}/bInterfaceSubClass") == "01":
                version = protocols.get(read(f"{path}/bInterfaceProtocol"))
                return f"{version}, {self.speed} Mbit/s" if version else f"{self.speed} Mbit/s"
        return f"{self.speed} Mbit/s"

    @property
    def packets(self):
        """How a sound card gets its audio."""
        return "1 ms packets" if self.slow else "0.125 ms packets"

    @classmethod
    def of_sound_card(cls, card):
        path = real_path(f"/sys/class/sound/{card}/device/..")
        return cls(path) if exists(f"{path}/speed") else None


def read_edid(connector):
    """What the monitor tells about itself."""
    return (read_or_none(f"{connector}/edid") or "").encode(errors="surrogateescape")


def vrr_range(edid):
    """(lowest, highest) in Hz from the monitor's entry for FreeSync, else for HDMI VRR. The highest is 0 if it is
    the one of the mode. None if there is no entry, which does not mean that there is no VRR: over DisplayPort, the
    EDID alone does not tell. Like cta_amd and cta_hf_scdb in edid-decode."""
    hdmi = None
    for start in range(128, len(edid) - 127, 128):
        block = edid[start : start + 128]
        if block[0] != 2:  # CTA-861
            continue
        at, end = 4, min(block[2], 127)
        while at < end:
            kind, size = block[at] >> 5, block[at] & 31
            data = block[at + 1 : min(at + 1 + size, end)]
            at += 1 + size
            if kind == 3 and data[:3] == b"\x1a\0\0" and len(data) >= 7 and 0 < data[5] < data[6]:
                return data[5], data[6]
            # HDMI Forum: as its own entry, or as the extended one 0x79.
            forum = kind == 3 and data[:3] == b"\xd8\x5d\xc4" or kind == 7 and data[:1] == b"\x79"
            if forum and len(data) >= 10 and data[8] & 63:
                hdmi = data[8] & 63, (data[8] & 0xC0) << 2 | data[9]
    return hdmi


def screen_name(connector):
    """(port, name) of a screen. The name is its model, "built-in" or "monitor"."""
    port = os.path.basename(connector).split("-", 1)[1]
    if port.startswith(("eDP", "LVDS", "DSI")):
        return port, "built-in"
    edid = read_edid(connector)
    for at in (54, 72, 90, 108):
        if edid[at : at + 4] == b"\0\0\0\xfc":  # the descriptor with the model
            model = edid[at + 5 : at + 18].split(b"\n")[0].decode("ascii", "replace").strip()
            if model and model.isprintable():
                return port, model
    return port, "monitor"


def is_on(connector):
    """Whether a screen is connected there and on. NVIDIA's driver can keep "enabled" without a screen."""
    return read(f"{connector}/enabled") == "enabled" and read(f"{connector}/status") != "disconnected"


def gpus():
    """{PCI name: (port, name, VRR range) of its screens that are on} of each GPU."""
    found = {}
    for card in paths("/sys/class/drm/card[0-9]*"):
        name = os.path.basename(card)
        if name[4:].isdigit() and exists(f"{card}/device"):
            connectors = paths(f"/sys/class/drm/{name}-*")
            screens = [(*screen_name(path), vrr_range(read_edid(path))) for path in connectors if is_on(path)]
            found[os.path.basename(real_path(f"{card}/device"))] = screens
    return found


def gpu_name(gpu):
    """From NVIDIA's driver, or from the PCI database of udev: "GB207 [GeForce RTX 5050]"."""
    model = find(r"^Model:\s*(\S.*?)\s*$", read(f"/proc/driver/nvidia/gpus/{gpu}/information"))
    if model:
        return model
    vendor = read(f"/sys/bus/pci/devices/{gpu}/vendor")
    vendor = {"0x1002": "AMD", "0x10de": "NVIDIA", "0x8086": "Intel"}.get(vendor, "")
    model = find(r"^E:ID_MODEL_FROM_DATABASE=(.+)$", read(f"/run/udev/data/+pci:{gpu}"))
    model = find(r"\[(.+)\]", model) or model
    return f"{vendor} {model}".strip() or "unknown"


def gpu_of(pid):
    """The PCI name of the GPU which worked the most for the process, or "" if that is unknown.
    See drm-usage-stats.rst in the kernel. The live view does the same (`busiest_gpu`)."""
    clients, nvidia = {}, False
    for path in paths(f"/proc/{pid}/fd/*"):
        try:
            file = os.readlink(ROOT + path)
        except OSError:
            continue
        nvidia = nvidia or bool(re.fullmatch("/dev/nvidia[0-9]+", file))
        if not file.startswith("/dev/dri/"):
            continue
        text = read(path.replace("/fd/", "/fdinfo/"))
        time = sum(int(ns) for ns in re.findall(r"^drm-engine-\S+:\s*(\d+) ns$", text, re.MULTILINE))
        # xe has only these, about 50 ns each.
        time += 50 * sum(int(cycles) for cycles in re.findall(r"^drm-cycles-\S+:\s*(\d+)", text, re.MULTILINE))
        # The process can have the same client open several times.
        clients[find(r"^drm-pdev:\s*(\S+)", text), find(r"^drm-client-id:\s*(\d+)", text)] = time
    times = Counter()
    for (gpu, _), time in clients.items():
        times[gpu] += time
    busiest = max(times, key=times.get, default="")
    if busiest and times[busiest]:
        return busiest
    # NVIDIA's own driver has no times.
    cards = [gpu for gpu in gpus() if read(f"/sys/bus/pci/devices/{gpu}/vendor") == "0x10de"]
    return cards[0] if nvidia and cards else ""


@dataclass
class Thread:
    name: str
    nice: int
    policy: int
    priority: int
    slice_ns: int | None
    cpus: str

    @property
    def sched(self):
        return {
            0: f"nice {self.nice}",
            1: f"FIFO {self.priority}",
            2: f"RR {self.priority}",
            3: f"batch, nice {self.nice}",
            5: f"idle, nice {self.nice}",
            6: "deadline",
        }.get(self.policy, f"policy {self.policy}")

    def __str__(self):
        # The slice is a setting of the normal scheduler; real-time threads do not use it.
        if self.policy in REAL_TIME:
            return f"{self.sched} (real-time)"
        if self.slice_ns is None:
            return f"{self.sched}, slice unknown"
        return f"{self.sched}, slice {self.slice_ns / 1e6:.2f} ms"


def gamemode_user_ini():
    return f"{os.environ.get('XDG_CONFIG_HOME') or os.path.expanduser('~/.config')}/gamemode.ini"


class Gamemode:
    """The config of gamemode, as gamemode reads it."""

    def __init__(self, program):
        self.user_ini = gamemode_user_ini()
        # Later files override earlier ones: the package's, the system's, the user's, and the one in
        # the directory of gamemoded, which is the home directory under systemd.
        files = ["/etc/gamemode.ini", self.user_ini, os.path.expanduser("~/gamemode.ini")]
        if program:
            package = os.path.dirname(os.path.dirname(os.path.realpath(program)))
            files.insert(0, f"{package}/share/gamemode/gamemode.ini")
        ini = {}
        for file in files:
            ini.update(self.parse(read(file)))

        self.renice = ini.get("general.renice") or "0"
        self.governor = ini.get("general.desiredgov") or "performance"
        self.igpu_governor = ini.get("general.igpu_desiredgov") or "powersave"
        self.igpu_threshold = ini.get("general.igpu_power_threshold") or "0.3"
        self.pin_cores = ini.get("cpu.pin_cores", "")
        self.park_cores = ini.get("cpu.park_cores", "")
        if self.park_cores.lower() in ("no", "false", "0"):
            self.park_cores = ""
        # Pinning is the default, unless parking (taking the other cores offline) is on.
        pin = self.pin_cores.lower() or ("no" if self.park_cores else "yes")
        self.pins = pin not in ("no", "false", "0")
        self.pins_auto = pin in ("yes", "true", "1")
        if not self.pin_cores:
            self.pin_cores = "no (park_cores replaces it)" if self.park_cores else "yes (default)"
        if self.pins:
            self.park_cores = ""

    @staticmethod
    def parse(text):
        """{"section.key": value}, read as gamemode does (with inih): a comment starts with ; or #,
        or with " ;" after a value, and an indented line is another value of the key before it."""
        # gamemode ignores numbers which it cannot parse.
        numbers = {
            "general.renice": r"[+-]?[0-9]+",
            "general.igpu_power_threshold": r"[+-]?([0-9]+\.?[0-9]*|\.[0-9]+)([eE][+-]?[0-9]+)?",
        }
        ini, section, name = {}, "", ""
        for line in text.split("\n"):
            indented = line[:1] in (" ", "\t")
            line = line.strip(" \t\r")
            if not line or line[0] in ";#":
                continue
            if indented and name:
                value = line
            elif line[0] == "[":
                if "]" in line:
                    section, name = line[1 : line.index("]")], ""
                continue
            elif match := re.search("[=:]", line):
                name = line[: match.start()].rstrip(" \t")
                value = line[match.end() :].lstrip(" \t")
            else:
                continue
            key = f"{section}.{name}"
            value = re.sub(r"[ \t]+;.*", "", value)
            if key not in numbers or re.fullmatch(numbers[key], value):
                ini[key] = value
        return ini


def game_of(pid):
    """ "lazer", "stable", or "" for another process. The live view does the same (`game_of`)."""
    name = read(f"/proc/{pid}/comm").lower()
    args = [re.split(r"[/\\]", arg)[-1].lower() for arg in read(f"/proc/{pid}/cmdline").split("\0")]
    # Wine names the process after the program, and also puts its path first in the arguments.
    if "osu!.exe" in (name, args[0]):
        return "stable"
    # The AppImage, Flatpak and Nix run a program "osu!". The package osu-lazer of the AUR runs `dotnet osu!.dll`.
    if "osu!" in (name, args[0]) or args[0] == "dotnet" and "osu!.dll" in args[1:]:
        return "lazer"
    return ""


class Facts:
    """What the checks look at. Each fact is read when a check first asks for it."""

    def __init__(self, pid=None):
        if pid is None:
            games = [(game, pid) for pid, _ in self.processes if (game := game_of(pid))]
            # A script which starts the game, or its updater, can have the same name, but not as many threads.
            most = max(games, key=lambda it: (it[0] == "lazer", len(paths(f"/proc/{it[1]}/task/*"))), default=("", ""))
            pid = most[1]
        self.pid = pid if pid and exists(f"/proc/{pid}") else ""
        self.is_stable = bool(self.pid) and game_of(self.pid) == "stable"

    # The system.

    @cached_property
    def processes(self):
        """(pid, name) of each process. A name has at most 15 characters."""
        return [(path.split("/")[2], read(path)) for path in paths("/proc/[0-9]*/comm")]

    @cached_property
    def cmdline(self):
        return read("/proc/cmdline").split()

    @cached_property
    def kernel_config(self):
        """The kernel's build options, or {} if they are nowhere. Not every Python has gzip."""
        try:
            command = ["gzip", "-cd", f"{ROOT}/proc/config.gz"]
            text = subprocess.run(command, check=False, capture_output=True).stdout.decode(errors="replace")
        except OSError:
            text = ""
        release = read("/proc/sys/kernel/osrelease")
        # Debian, Ubuntu and Fedora; Fedora and openSUSE; the package with the headers, such as on Arch.
        places = (f"/boot/config-{release}", f"/lib/modules/{release}/config", f"/lib/modules/{release}/build/.config")
        for path in places if release else ():
            text = text or read(path)
        lines = text.splitlines()
        return dict(line.split("=", 1) for line in lines if line.startswith("CONFIG_") and "=" in line)

    @cached_property
    def kernel_flags(self):
        """Such as {"SMP", "PREEMPT_DYNAMIC"}, which each kernel tells."""
        return set(read("/proc/sys/kernel/version").split())

    @cached_property
    def preempt_dynamic(self):
        """Whether the preemption model can be picked at boot."""
        return self.kernel_config.get("CONFIG_PREEMPT_DYNAMIC") == "y" or "PREEMPT_DYNAMIC" in self.kernel_flags

    @cached_property
    def preemption(self):
        """The preemption model, or "" if it is unknown."""
        # Only root can read the current mode; it is in parentheses, e.g. "none voluntary (full) lazy".
        mode = find(r"\(([a-z]*)\)", read("/sys/kernel/debug/sched/preempt"))
        for word in self.cmdline:
            if not mode and word.startswith("preempt="):
                mode = word[len("preempt=") :]
        if mode:
            return mode
        built_in = {name for name, value in self.kernel_config.items() if value == "y"}
        if "CONFIG_PREEMPT_RT" in built_in:
            return "rt"
        if "CONFIG_PREEMPT" in built_in:
            return "full"
        for mode in ("lazy", "voluntary", "none"):
            if f"CONFIG_PREEMPT_{mode.upper()}" in built_in:
                return mode
        if "PREEMPT_RT" in self.kernel_flags:
            return "rt"
        if not self.preempt_dynamic:
            return ""
        # The kernel logs its model at boot. Many distros let the first user read its log.
        return find(r"^Dynamic Preempt: (none|voluntary|full|lazy)$", kernel_log("^Dynamic Preempt: "))

    @cached_property
    def cpu_drivers(self):
        return read_all(f"{CPU}/cpufreq/policy*/scaling_driver")

    @cached_property
    def cpu_governors(self):
        return read_all(f"{CPU}/cpufreq/policy*/scaling_governor")

    @cached_property
    def cpu_preferences(self):
        # Not every driver has these.
        return read_all(f"{CPU}/cpufreq/policy*/energy_performance_preference")

    @cached_property
    def cpu_picks_clock(self):
        """intel_pstate and amd-pstate-epp pick the clock themselves under "powersave", by the energy
        preference; other drivers run at the lowest clock."""
        return self.cpu_drivers in (["intel_pstate"], ["amd-pstate-epp"])

    @cached_property
    def cpu_slow(self):
        """Whether the CPU does not run at its full clock: "lowest", "slow", "idle", or "" if it does."""
        if "powersave" in self.cpu_governors and not self.cpu_picks_clock:
            return "lowest"
        if {"power", "balance_power"} & set(self.cpu_preferences):
            return "slow"
        if self.cpu_governors in ([], ["performance"]) or self.cpu_picks_clock:
            return ""
        return "idle"

    @cached_property
    def l3_sizes(self):
        return read_all(f"{CPU}/cpu[0-9]*/cache/index3/size")

    @cached_property
    def online_cpus(self):
        return cpu_list(read(f"{CPU}/online"))

    @cached_property
    def gamemoderun(self):
        return shutil.which("gamemoderun")

    @cached_property
    def gamemode(self):
        """Its config, or None if it is not installed."""
        if self.gamemoderun or self.under_gamemode:
            return Gamemode(self.gamemoderun)
        return None

    @cached_property
    def niri_version(self):
        return ask_niri("Version") or ""

    # The running game.

    @cached_property
    def display(self):
        """Wayland, X11, X11 (Xwayland), or "" if that is unknown."""
        protocol = "" if self.is_stable or not self.pid else display_protocol(self.pid)
        return "X11 (Xwayland)" if protocol == "X11" and self.environ.get("WAYLAND_DISPLAY") else protocol

    @cached_property
    def under_gamemode(self):
        """Whether osu runs under gamemoderun, or None if it does not run or is another user's."""
        maps = read_or_none(f"/proc/{self.pid}/maps") if self.pid else None
        return None if maps is None else "libgamemodeauto" in maps

    @cached_property
    def environ(self):
        environ = {}
        for item in (read_or_none(f"/proc/{self.pid}/environ") or "").split("\0"):
            name, equals, value = item.partition("=")
            if equals:
                environ.setdefault(name, value)
        return environ

    @cached_property
    def is_patched(self):
        """Whether the lazer with the latency patches runs. The [+log] build has a name, but not the patches."""
        try:
            exe = os.readlink(f"{ROOT}/proc/{self.pid}/exe")
        except OSError:
            exe = ""
        return "OSU_PERF_BUILD" in self.environ and "-frame-log/" not in exe

    @cached_property
    def log(self):
        """The log of lazer from this start, or ""."""
        if self.is_stable:
            return ""
        data = self.environ.get("XDG_DATA_HOME") or f"{self.environ.get('HOME', '')}/.local/share"
        folders = [f"{data}/osu"]
        moved = find(r"^\s*FullPath\s*=\s*(.+?)\s*$", read(f"{data}/osu/storage.ini"))
        if moved:
            folders.append(moved)
        logs = [log for folder in folders for log in paths(f"{glob.escape(folder)}/logs/*.runtime.log")]
        try:
            ticks = int(stat_fields(f"/proc/{self.pid}/stat")[19])  # field 22, since the boot
            started = int(find(r"^btime (\d+)", read("/proc/stat")) or 0) + ticks / os.sysconf("SC_CLK_TCK")
            logs = [(os.stat(ROOT + log).st_mtime, log) for log in logs]
        except (OSError, IndexError, ValueError):
            return ""
        written, log = max(logs, default=(0, ""))
        if written < started - 1:  # btime has whole seconds
            return ""
        return read(log)

    @cached_property
    def renderer(self):
        """What lazer draws with, or ""."""
        return find(r"(?:GL Renderer|Vulkan Device):\s*(\S.*?)\s*$", self.log)

    @property
    def cpu_renderer(self):
        """What lazer draws with if that is the CPU, or ""."""
        return self.renderer if self.renderer.startswith(("llvmpipe", "softpipe", "SwiftShader")) else ""

    @cached_property
    def threads(self):
        """(role, thread) of each thread of osu. The role is Input, Update, Draw, Audio, BASS or ""."""
        # osu-framework runs the Input thread on the main thread, which keeps the process name. The
        # others start with their names, cut to 15 bytes: "Update (GameThread)". BASS's threads take
        # the name of the Audio thread, which creates them after it starts.
        threads, roles = [], set()
        for tid in sorted((path.split("/")[-1] for path in paths(f"/proc/{self.pid}/task/*")), key=int):
            task = f"/proc/{self.pid}/task/{tid}"
            fields = stat_fields(f"{task}/stat")
            if len(fields) < 39:
                continue  # it ended
            slice_ns = find(r"^se\.slice\s*:\s*(\d+)", read(f"{task}/sched"))
            thread = Thread(
                name=read(f"{task}/comm"),
                nice=int(fields[16]),
                priority=int(fields[37]),
                policy=int(fields[38]),
                slice_ns=int(slice_ns) if slice_ns else None,
                cpus=find(r"^Cpus_allowed_list:\s*(.*)", read(f"{task}/status")),
            )
            role = find(r"^(Update|Draw|Audio) \(", thread.name)
            if tid == self.pid:
                role = "Input"
            elif role == "Audio" and role in roles:
                role = "BASS"
            roles.add(role)
            threads.append((role, thread))
        return threads


def cpu_list(text):
    """The numbers in a list such as "0-7,16"."""
    cpus = set()
    for part in filter(None, text.split(",")):
        first, _, last = part.partition("-")
        cpus.update(range(int(first), int(last or first) + 1))
    return cpus


# --- results ------------------------------------------------------------------


@dataclass
class Result:
    status: str
    detail: str  # this and the hint can have more lines
    hint: str = ""
    name: str = ""  # of the check, if empty


def ok(detail):
    return Result("ok", detail)


def info(detail, hint=""):
    return Result("info", detail, hint)


def warn(detail, hint=""):
    return Result("warn", detail, hint)


CHECKS = {"system": [], "osu": []}


def check(section, name):
    """Adds a check, a function which gets the facts and gives a Result, a list of them, or None."""

    def add(function):
        CHECKS[section].append((name, function))
        return function

    return add


def run_checks(section, facts):
    for name, function in CHECKS[section]:
        results = function(facts) or []
        for result in results if isinstance(results, list) else [results]:
            result.name = name
            yield result


# --- the system ---------------------------------------------------------------


@check("system", "Kernel")
def kernel(facts):
    if facts.is_stable:
        return None  # nothing asks for the slice
    release = read("/proc/sys/kernel/osrelease")
    version = re.match(r"(\d+)\.(\d+)", release)
    if version and (int(version[1]), int(version[2])) >= (6, 12):
        return ok("6.12 or later, so threads can ask for a shorter scheduler slice")
    return warn(
        f"{release}: before 6.12 the scheduler ignores the shorter slice which the launcher or the patched lazer asks for,\n"
        "so a busy CPU can keep a woken thread of the game waiting for a default slice of about 3 ms",
        "use Linux 6.12 or later",
    )


# How soon a woken thread can take the CPU from a task in the kernel.
@check("system", "Preemption")
def preemption(facts):
    mode, config = facts.preemption, facts.kernel_config
    hz = config.get("CONFIG_HZ")
    tick = f"a tick ({1000 // int(hz)} ms at CONFIG_HZ={hz})" if hz else "a tick"
    if facts.preempt_dynamic:
        fix = (
            "to try it until the next reboot: echo full | sudo tee /sys/kernel/debug/sched/preempt\n"
            "(only root can read the current mode, so this check does not notice it)\n"
            "to keep it: boot with preempt=full"
        )
    else:
        fix = "use a kernel built with CONFIG_PREEMPT=y, or with CONFIG_PREEMPT_DYNAMIC=y and boot with preempt=full"
    if mode in ("full", "rt"):
        return ok(f"{mode}: a woken thread preempts kernel code at once")
    if mode == "lazy":
        return info(f"lazy: on a busy CPU, a woken thread of the game can wait up to {tick}", fix)
    if mode == "voluntary":
        return info(
            "voluntary: a woken thread of the game waits while another task runs kernel code, until that code yields",
            fix,
        )
    if not mode:
        if facts.preempt_dynamic:
            return info(
                "unknown: this kernel can switch it, and only root can read the current mode",
                "to see it, in parentheses: sudo cat /sys/kernel/debug/sched/preempt\nfull is the best one here",
            )
        return info("unknown: found no build options of this kernel")
    return warn(f"{mode}: a woken thread of the game waits until another task leaves the kernel", fix)


@check("system", "Clock source")
def clock_source(facts):
    source = read("/sys/devices/system/clocksource/clocksource0/current_clocksource")
    if not source:
        return info("unknown")
    if source in ("tsc", "kvm-clock", "arch_sys_counter", "hyperv_clocksource_tsc_page"):
        return ok(f"{source}: reading the time needs no system call")
    return warn(
        f"{source}: each clock read is a system call of about a microsecond, and the game reads it many times per frame",
        'look for "clocksource" in `journalctl -k`: the kernel switches away from tsc when it finds it unstable',
    )


@check("system", "Timers")
def timers(facts):
    if facts.kernel_config:
        precise = facts.kernel_config.get("CONFIG_HIGH_RES_TIMERS") == "y" and "highres=off" not in facts.cmdline
    else:
        # 1 ns, or the length of a tick.
        precise = time.clock_getres(time.CLOCK_MONOTONIC) < 1e-6
    if precise:
        return ok("high resolution: sleeps end on time instead of on the next tick")
    return warn(
        "low resolution: sleeps end on the next tick",
        "use a kernel with CONFIG_HIGH_RES_TIMERS=y, and do not boot with highres=off",
    )


# Without osu, it is right to clock down, and Gamemode only changes it while osu runs.
def clocks_down(facts, detail, hint):
    if facts.pid:
        return warn(detail, hint)
    return info(f"{detail}.\nOnly matters while you play, so check again with osu! running", hint)


@check("system", "CPU clocks")
def cpu_clocks(facts):
    if not exists(f"{CPU}/cpufreq"):
        return None
    detail = f"{'/'.join(facts.cpu_drivers)} with the {'/'.join(facts.cpu_governors)} governor"
    if facts.cpu_preferences:
        detail += f", energy preference {'/'.join(facts.cpu_preferences)}"
    hint = f"while the game runs: echo performance | sudo tee {CPU}/cpu*/cpufreq/scaling_governor"
    if facts.cpu_slow == "lowest":
        return warn(f"{detail}: the CPU stays at its lowest clock", hint)
    if facts.cpu_slow == "slow":
        return warn(f"{detail}: the CPU clocks up slowly, so short bursts of work take longer", hint)
    if facts.cpu_slow == "idle":
        return clocks_down(facts, f"{detail}: the CPU clocks down while idle and up under load", hint)
    if facts.cpu_governors == ["performance"]:
        return ok(detail)
    if facts.cpu_picks_clock:
        return info(f"{detail}: the CPU picks its clock itself", hint)
    return None


# amdgpu's power level. With a frame limit or VSync the GPU idles between frames and clocks down, so each frame
# takes longer on it. Do not recommend profile_peak: it also turns off clock gating, and an idle laptop
# used 13 W with it instead of 4 W.
@check("system", "GPU clocks")
def gpu_clocks(facts):
    results = []
    for path in filter(readable, paths("/sys/class/drm/card*/device/power_dpm_force_performance_level")):
        card, level = path.split("/")[4], read(path)
        if level != "auto":
            results.append(ok(f"{card}: {level}"))
            continue
        detail = (
            f"{card}: auto. With a frame limit or VSync, the GPU idles between frames and can clock down,\n"
            "so each frame can take longer"
        )
        hint = f"while the game runs: echo high | sudo tee {path}\nafterwards: echo auto | sudo tee {path}"
        results.append(clocks_down(facts, detail, hint))
    return results


@check("system", "Power")
def power(facts):
    for supply in paths("/sys/class/power_supply/*"):
        # The batteries of mice and headsets have the scope "Device".
        if read(f"{supply}/type") != "Battery" or read(f"{supply}/scope") == "Device":
            continue
        if read(f"{supply}/status") == "Discharging":
            return warn(
                "on battery: many laptops then limit the CPU and the GPU, so frames take longer", "plug in the charger"
            )
        return ok("plugged in")
    return None


# Near its limit, a chip clocks down. The first sensor of these drivers is the whole chip.
@check("system", "Temperatures")
def temperatures(facts):
    chips = {
        **dict.fromkeys(("k10temp", "zenpower", "coretemp"), "CPU"),
        **dict.fromkeys(("amdgpu", "xe", "i915", "nouveau"), "GPU"),
    }
    heat, hot = [], []
    for path in paths("/sys/class/hwmon/hwmon*"):
        chip, value = chips.get(read(f"{path}/name")), read(f"{path}/temp1_input")
        if not chip or not value:
            continue
        heat.append(f"{chip} {int(value) // 1000} °C")
        if int(value) >= int(read(f"{path}/temp1_crit") or 95000) - 5000:
            hot.append(chip)
    detail = ", ".join(heat)
    if hot:
        return warn(
            f"{detail}: the {' and the '.join(hot)} can clock down from the heat, so frames take longer",
            "check the fans, and that nothing blocks the air",
        )
    if heat and not facts.pid:
        return ok(f"{detail} now. Check again after some maps, when it is warm")
    return ok(detail) if heat else None


@check("system", "Gamemode")
def gamemode_config(facts):
    gamemode = facts.gamemode
    if not gamemode:
        return info("not installed. It is optional: it can raise the CPU clocks while the game runs")
    # Without gamemode, its settings do not apply to osu.
    if facts.under_gamemode is False:
        return None

    status = {"ok"}
    detail = f"renice={gamemode.renice}, desiredgov={gamemode.governor}, pin_cores={gamemode.pin_cores}"
    if gamemode.park_cores:
        detail += f", park_cores={gamemode.park_cores}"
    notes, ini = [], ""

    # gamemode compares the energy use of the "uncore" domain (the integrated GPU) with "core".
    domains = {
        read(f"{path}/name"): path for path in paths("/sys/class/powercap/intel-rapl/intel-rapl:0/intel-rapl:0:*")
    }
    if "uncore" in domains:
        governor, threshold = gamemode.igpu_governor, gamemode.igpu_threshold
        detail += f", igpu_desiredgov={governor}, igpu_power_threshold={threshold}"
        # gamemode's code turns a negative threshold, its documented way to turn the rule off, into 1.
        # Only 10000 and more turn it off.
        limit = "1" if float(threshold) < 0 else threshold
        if float(limit) >= 10000 or governor == gamemode.governor:
            pass
        elif not all(readable(f"{domains[name]}/energy_uj") for name in ("uncore", "core") if name in domains):
            notes.append("igpu_desiredgov: has no effect, as only root can read the energy use here")
        else:
            ini += f"\n[general]\nigpu_desiredgov={gamemode.governor}"
            notes.append(
                f"igpu_desiredgov: gamemode switches the CPU to {governor} when the integrated GPU uses "
                f"more than {limit} times the energy of the CPU cores"
            )
            if threshold.startswith("-"):
                notes.append("igpu_power_threshold: a negative value does not turn this off, but 10000 does")
            status.add("info")
            if governor == "powersave" and facts.cpu_drivers and facts.cpu_drivers != ["intel_pstate"]:
                status.add("warn")
                notes.append(f"with {'/'.join(facts.cpu_drivers)}, powersave is the lowest clock")

    # When all cores are the same, gamemode lets osu use all of them, so there is nothing to tell.
    if gamemode.pins_auto:
        clocks = [int(clock) for clock in read_all(f"{CPU}/cpu[0-9]*/cpufreq/cpuinfo_max_freq")]
        mixed = clocks and min(clocks) * 1.1 < max(clocks)
        note = ""
        if exists("/sys/devices/cpu_core/cpus") or len(facts.l3_sizes) > 1 or mixed:
            status.add("info")
            note = (
                "pin_cores: this CPU has different kinds of cores, and gamemode lets the game use only those "
                "which it takes for the best"
            )
        elif not clocks:
            # gamemode issue 582.
            status.add("warn")
            note = (
                "pin_cores: gamemode picks the cores which the game may use by their clocks. This system does not report\n"
                "the clocks, so gamemode can pin the game to a few random cores"
            )
        if note:
            notes.insert(0, note)
            ini += "\n[cpu]\npin_cores=no"

    hints = [f"add to {gamemode.user_ini}:{ini}"] if ini else []
    if not re.fullmatch(r"\+?0*([1-9]|1[0-9]|20)", gamemode.renice):
        status.add("info")
        notes.append("renice: the game keeps the nice value of the other programs")
        hints.insert(
            0, "renice=10 in the [general] section gives the game nice -10, so other programs take less CPU from it"
        )
    worst = next(level for level in ("warn", "info", "ok") if level in status)
    return Result(worst, "\n".join([detail, *notes]), "\n".join(hints))


# To wake a sleeping card, rtw88 waits for it in a loop, with a lock that keeps other threads off the CPU
# (rtw_power_mode_change). Measured on one laptop: 3.3 ms, at most 0.2 ms without power saving.
@check("system", "Wi-Fi")
def wifi(facts):
    for path in paths("/sys/class/net/*/device/driver"):
        driver = os.path.basename(real_path(path))
        # The PCI cards whose driver has the deep sleep.
        if not re.fullmatch(r"rtw88?_88(14a|21c|22b|22c)e", driver):
            continue
        name = path.split("/")[4]
        saving = wifi_power_saving(int(read(f"/sys/class/net/{name}/ifindex") or 0))
        if saving is None:
            continue
        if not saving or read("/sys/module/rtw88_core/parameters/disable_lps_deep") == "Y":
            return ok(f"{name} ({driver}) does not go into deep sleep")
        return warn(
            f"{name} sleeps to save power, and its driver ({driver}) blocks a CPU for about 3 ms to wake it.\n"
            "Threads of the game and the compositor have to wait for that, so the sound can crackle and frames come late",
            f"turn it off, until the next reboot or reconnect: sudo iw dev {name} set power_save off\n"
            "to keep it off on NixOS with NetworkManager: networking.networkmanager.wifi.powersave = false;\n"
            "elsewhere with NetworkManager: wifi.powersave=2 below [connection] in a file in /etc/NetworkManager/conf.d\n"
            "It uses more battery",
        )
    return None


# Tools which tint the screen in the evening. These two set the gamma of the screen again every 5 s,
# also when the color stays the same, and redshift goes on while it is paused. Others, such as
# wlsunset, set it only when it changes. Nix wraps some as .NAME-wrapped.
@check("system", "Night light")
def night_light(facts):
    for _, name in facts.processes:
        tint = find(r"^(gammastep|redshift)$", name) or find(r"^\.(gammastep|redshift)-wrap", name)
        if tint:
            # On NixOS, gamemode runs its scripts without pkill in $PATH.
            pkill = shutil.which("pkill") or "pkill"
            hint = "on Wayland, switch to wlsunset, which sets them only when they change\n"
            if tint == "gammastep":
                hint += "or pause it while you play: pkill -USR1 gammastep (the same command turns it on again)\n"
                script = f"start={pkill} -USR1 gammastep\nend={pkill} -USR1 gammastep"
            else:
                hint += "or stop it while you play: pkill redshift (start it again afterwards)\n"
                script = f"start={pkill} redshift"
            hint += f"Gamemode can do that when the game starts. Add to {gamemode_user_ini()}:\n[custom]\n{script}"
            return warn(
                f"{tint} runs. It sets the colors of the screen again every 5 seconds, which makes osu! stutter "
                "on some systems",
                hint,
            )
    return None


# The scheduling policy of niri's main thread, which starts each frame and handles the input.
@check("system", "niri priority")
def niri_priority(facts):
    pids = [
        pid
        for pid, name in facts.processes
        # Not its clients, such as "niri msg".
        if name in ("niri", ".niri-wrapped") and read(f"/proc/{pid}/cmdline").split("\0")[1:2] != ["msg"]
    ]
    if not pids:
        return None
    # With more than one niri, the one of this terminal: its socket is niri.DISPLAY.PID.sock.
    own = find(r"\.(\d+)\.sock$", os.environ.get("NIRI_SOCKET", ""))
    pid = own if own in pids else pids[0]
    fields = stat_fields(f"/proc/{pid}/stat")
    if len(fields) < 39:
        return None
    if int(fields[38]) in REAL_TIME:
        return ok("real-time: other programs do not delay its frames when the CPU is busy")
    return info(
        "normal: on a busy CPU, other programs can delay its frames",
        f"to try real-time priority until niri restarts: sudo chrt -R -r -p 5 {pid} (how much it helps is not measured)",
    )


def ask_niri(request):
    """The answer of the niri of this user, or None."""
    # A terminal which was not started by niri, such as one over SSH, does not have the variable.
    sockets = [ROOT + path for path in paths(f"/run/user/{os.getuid()}/niri.*.sock")]
    for path in filter(None, [os.environ.get("NIRI_SOCKET"), *sockets]):
        try:
            with socket.socket(socket.AF_UNIX) as connection:
                connection.settimeout(1)
                connection.connect(path)
                connection.sendall(f"{json.dumps(request)}\n".encode())
                with connection.makefile() as lines:
                    return json.loads(lines.readline())["Ok"][request]
        except (OSError, ValueError, KeyError, TypeError):
            pass
    return None


def is_played_with(device):
    """Whether the input device types letters (Z) or moves a pointer (X and Y). Headphone adapters and
    headsets have one too, for their volume buttons."""

    def has_bits(kind, mask):
        # The last word has the lowest 64 bits.
        word = find(r"([0-9a-f]+)$", read(f"{device}/capabilities/{kind}"))
        return int(word or "0", 16) & mask == mask

    return has_bits("key", 1 << 44) or has_bits("rel", 3) or has_bits("abs", 3)


# Keyboards, mice and keypads.
@check("system", "USB input")
def usb_input(facts):
    devices = [
        UsbDevice(path)
        for path in paths("/sys/bus/usb/devices/[0-9]*-*")
        if ":" not in path and any(map(is_played_with, paths(f"{path}/{os.path.basename(path)}:*/*/input/input*")))
    ]
    if not devices:
        return None
    lines = []
    for device in devices:
        polls = {"1.5": "polls at 100 Hz at most", "12": "polls at 1 kHz at most"}.get(
            device.speed, "can poll at up to 8 kHz"
        )
        mark = "!" if device.delayed else "✓"
        lines.append(f"{mark} {device.label}: {device.speed} Mbit/s ({polls}), {device.where}")
        if device.delayed:
            lines.append("    each key press or click arrives about 0.1-0.4 ms later (estimated)")
    slow = [device.label for device in devices if device.delayed]
    if slow:
        title = f"{len(slow)} of {len(devices)} keyboards, mice and keypads behind a USB 2.0 hub"
        return info(
            "\n".join([title, *lines]),
            f"if you play with {', '.join(slow)}, plug it into a port without a hub (lsusb -t: right under a root_hub)",
        )
    title = count_of(
        len(devices),
        "keyboard, mouse or keypad, not delayed by a hub",
        "keyboards, mice and keypads, none delayed by a hub",
    )
    return ok("\n".join([title, *lines]))


# At 480 Mbit/s (most UAC2 cards) USB sound cards get audio in 125 µs packets, at 12 (UAC1) in 1 ms packets,
# which adds up to about a millisecond.
@check("system", "USB audio")
def usb_audio(facts):
    cards = [UsbDevice.of_sound_card(os.path.basename(path)) for path in paths("/sys/class/sound/card[0-9]*")]
    cards = [card for card in cards if card]
    if not cards:
        return None
    lines = []
    for card in cards:
        fixed = card.slow and card.could_be_faster is False
        mark = "!" if card.delayed or card.slow and not fixed else "✓"
        most = ", the maximum of this card" if fixed else ""
        lines.append(f"{mark} {card.label}: {card.audio}{most} ({card.packets}), {card.where}")
        if card.slow and not fixed:
            lines.append("    its sound comes about a millisecond later than at 480 Mbit/s (estimated)")
    slow = [card for card in cards if card.slow]
    title = count_of(len(cards), "sound card, at 480 Mbit/s or more", "sound cards, all at 480 Mbit/s or more")
    if slow:
        title = count_of(len(cards), "sound card, at 12 Mbit/s", f"sound cards, {len(slow)} at 12 Mbit/s")
    text = "\n".join([title, *lines])
    faster = [card.label for card in slow if card.could_be_faster]
    unknown = [card.label for card in slow if card.could_be_faster is None]
    delayed = [card.label for card in slow if card.delayed]
    if faster:
        return warn(text, f"plug {', '.join(faster)} into another port, without the hub or dock: 480 Mbit/s is possible")
    if unknown:
        return info(
            text,
            f"try another port for {', '.join(unknown)}, without the hub or dock (it should show 480 Mbit/s). "
            "If it stays at 12, the card supports no more, like most with UAC1",
        )
    if delayed:
        return info(text, f"plug {', '.join(delayed)} into a port without a hub (lsusb -t: right under a root_hub)")
    return ok(text)


# --- the running game ------------------------------------------------------------


@check("osu", "Settings")
def settings(facts):
    """Those of the launcher, which are variables."""
    if facts.is_stable:
        return None  # they are those of lazer
    if not facts.environ:
        return info("cannot read them (another user's process?)")
    flags = {
        "OSU_FRAMEWORK_FRAME_PACING": "JIT VSync",
        "OSU_FRAMEWORK_FRAME_PACING_DEADLINE": "compositor deadline",
        "OSU_FRAMEWORK_FRAME_PACING_WAKE_UPDATE": "fresh input",
        "OSU_FRAMEWORK_LATE_CURSOR": "late cursor",
    }
    values = {
        "OSU_FRAMEWORK_KEY_DELAY": "key delay {} ms",
        "OSU_FRAMEWORK_MAXIMUM_FPS": "update rate {} Hz",
        "ALSAFORCE_RATE": "sound {} Hz",
        "ALSAFORCE_PERIOD": "period {} frames",
        "ALSAFORCE_BUFFER": "buffer {} frames",
    }
    texts = []
    for name, text in flags.items():
        if name in facts.environ:
            value = facts.environ[name]
            texts.append(f"{text} {({'1': 'on', '0': 'off'}).get(value, value)}")
    texts += [text.format(facts.environ[name]) for name, text in values.items() if name in facts.environ]
    if facts.environ.get("OSU_FRAMEWORK_FRAME_LOG"):
        texts.append("frame log on")
    return ok(", ".join(texts) or "none of the launcher's")


def unix_sockets():
    """{inode: (name, inode of the other end)} of the Unix sockets, from the kernel (sock_diag(7))."""
    sockets = {}
    # 20: SOCK_DIAG_BY_FAMILY, 0x301: NLM_F_REQUEST | NLM_F_DUMP. All states, with UDIAG_SHOW_NAME | UDIAG_SHOW_PEER.
    request = struct.pack("=IHHII", 40, 20, 0x301, 1, 0)
    request += struct.pack("=BBHIIIII", socket.AF_UNIX, 0, 0, 0xFFFFFFFF, 0, 1 | 4, 0xFFFFFFFF, 0xFFFFFFFF)
    try:
        with socket.socket(socket.AF_NETLINK, socket.SOCK_RAW, 4) as connection:  # 4: NETLINK_SOCK_DIAG
            connection.settimeout(1)
            connection.send(request)
            while True:
                data = connection.recv(1 << 18)
                while len(data) >= 16:
                    length, kind = struct.unpack_from("=IH", data)
                    if kind in (2, 3) or length < 16:  # NLMSG_ERROR, NLMSG_DONE
                        return sockets
                    inode = struct.unpack_from("=I", data, 20)[0]
                    name, peer, at = "", 0, 32
                    while at + 4 <= length:
                        size, attribute = struct.unpack_from("=HH", data, at)
                        if size < 4:
                            break
                        value = data[at + 4 : at + size]
                        if attribute == 0:
                            name = value.strip(b"\0").decode(errors="replace")
                        elif attribute == 2:
                            peer = struct.unpack("=I", value)[0]
                        at += (size + 3) & ~3
                    sockets[inode] = name, peer
                    data = data[(length + 3) & ~3 :]
    except (OSError, struct.error):
        return {}


def display_protocol(pid):
    """What the game is connected to, whatever its variables asked for: "Wayland", "X11", or "" if unknown."""
    sockets = unix_sockets()
    names = []
    for path in paths(f"/proc/{pid}/fd/*"):
        try:
            inode = find(r"^socket:\[(\d+)\]$", os.readlink(ROOT + path))
        except OSError:
            continue
        if inode:
            peer = sockets.get(int(inode), ("", 0))[1]
            names.append(sockets.get(peer, ("", 0))[0])
    if any(re.search(r"/wayland-[^/]*$", name) for name in names):
        return "Wayland"
    return "X11" if any(re.search(r"/\.X11-unix/X\d+$", name) for name in names) else ""


@check("osu", "Display")
def display(facts):
    if not facts.is_patched or not facts.display.startswith("X11"):
        return None
    return warn(
        f"{facts.display}, so JIT VSync does not work",
        "pick Wayland in the launcher, under Display protocol"
        if "Xwayland" in facts.display
        else "log in to a Wayland session",
    )


# The patched osu-framework asks for a 0.5 ms slice for the game threads and BASS's threads.
@check("osu", "Game threads")
def game_threads(facts):
    if facts.is_stable:
        return None  # they are those of lazer
    game = {role: thread for role, thread in facts.threads if role not in ("", "BASS")}
    bass = [thread for role, thread in facts.threads if role == "BASS"]
    nices = {role: thread.nice if thread.policy == 0 else 0 for role, thread in game.items()}
    main_nice = nices.get("Input", 0)

    lines = [f"{role:<6}  {thread}" for role, thread in game.items()]
    for text, count in Counter(map(str, bass)).items():
        lines.append(f"BASS    {text}" if count == 1 else f"BASS    {count}× {text}")
    # Threads which tools made real-time, or reniced apart from the main and Update threads.
    others = [
        f"{thread.name}: {thread.sched}"
        for role, thread in facts.threads
        if not role and (thread.policy != 0 or thread.nice not in (main_nice, nices.get("Update", 0)))
    ]
    if others:
        lines.append(f"others  {', '.join(others)}")
    missing = [role for role in ("Update", "Draw", "Audio") if role not in game]
    if len(missing) == 3:
        lines.append("only the main thread (lazer still starting, or single-threaded mode)")
        return info("\n".join(lines))
    if missing:
        lines.append(f"not found: {' '.join(missing)}")

    hints = []
    sliced = [(role, thread) for role, thread in facts.threads if role and thread.policy == 0 and thread.slice_ns]
    default_slice = [role for role, thread in sliced if thread.slice_ns > 500000]
    # If all have it, this is the official lazer, which is fine.
    if len(default_slice) < len(sliced) and default_slice:
        hints.append(
            f"{' '.join(dict.fromkeys(default_slice))} kept the default slice: a busy CPU can keep them waiting longer.\n"
            "The patched lazer asks for 0.5 ms on Linux 6.12 and later"
        )
    # The main thread (Input) starts the others, which inherit its nice value.
    if "Input" in game and game["Input"].policy == 0:
        lost = [role for role, thread in game.items() if thread.policy == 0 and thread.nice > main_nice]
        if lost:
            hints.append(f"{' '.join(lost)} did not get the main thread's nice {main_nice} (from gamemode's renice)")
    return info("\n".join(lines), "\n".join(hints)) if hints else ok("\n".join(lines))


# The CPUs which the threads may use.
@check("osu", "CPU cores")
def cpu_cores(facts):
    allowed = {
        role: thread.cpus for role, thread in facts.threads if role in ("Input", "Update", "Draw") and thread.cpus
    }
    if not allowed:
        return info("cannot read which ones the game may use")
    total = len(facts.online_cpus)
    # The list can also have CPUs which are not online.
    counts = {role: len(cpu_list(cpus) & facts.online_cpus) for role, cpus in allowed.items()}
    fewest = min(counts.values())
    if fewest == total:
        return ok(f"the game may use all {total} CPUs")
    if len(set(allowed.values())) == 1:
        detail = f"the game may use only {fewest} of {total} CPUs: {allowed.popitem()[1]}"
    else:
        lines = [f"{role:<6}  {counts[role]} of {total} CPUs: {cpus}" for role, cpus in allowed.items()]
        detail = "\n".join(["the game may not use all CPUs", *lines])
    if facts.under_gamemode and facts.gamemode.pins:
        hint = f"gamemode's pin_cores does this. Add to {facts.gamemode.user_ini}:\n[cpu]\npin_cores=no"
    else:
        hint = "something limits it: taskset, a cgroup" + (
            "" if facts.is_stable else ", or the command prefix in the launcher"
        )
    # Hybrid CPUs have fast and slow cores, and some X3D CPUs have more L3 cache on one half.
    mixed = exists("/sys/devices/cpu_atom") or len(facts.l3_sizes) > 1
    if mixed and fewest >= 8:
        return info(f"{detail}\nthis CPU has different kinds of cores, so this can be on purpose", hint)
    return warn(
        f"{detail}\nthe game's threads and other programs share these, so a thread can wait for a free one", hint
    )


# A frame from another GPU than the monitor's has to be copied, and the compositor often draws it again.
@check("osu", "GPU")
def gpu(facts):
    if facts.cpu_renderer:
        chosen = [name for name in ("__EGL_VENDOR_LIBRARY_FILENAMES", "VK_DRIVER_FILES") if facts.environ.get(name)]
        hint = "the game found no driver for the graphics card. Check that the driver is installed"
        if chosen:
            hint += f", and start the game without {' and '.join(chosen)}, which can pick the wrong one"
        return warn(f"the CPU draws the game, not the graphics card: {facts.cpu_renderer}", hint)
    monitors = gpus()
    if len(monitors) < 2 or not any(monitors.values()):
        return None
    used = gpu_of(facts.pid)
    if used not in monitors:
        return info("this computer has several GPUs, and the game does not tell which one it uses")
    if monitors[used]:
        return None
    nvidia = ("__NV_PRIME_RENDER_OFFLOAD", "__EGL_VENDOR_LIBRARY_FILENAMES", "__GLX_VENDOR_LIBRARY_NAME")
    chosen = [name for name in ("DRI_PRIME", *nvidia) if facts.environ.get(name)]
    how = "start the game without prime-run, nvidia-offload or DRI_PRIME"
    if chosen:
        how += f" (it has {', '.join(chosen)})"
    elif not facts.is_stable:
        folders = ("/usr/share/glvnd/egl_vendor.d", "/run/opengl-driver/share/glvnd/egl_vendor.d")
        mesa = next((path for path in (f"{folder}/50_mesa.json" for folder in folders) if exists(path)), "")
        if mesa and read(f"/sys/bus/pci/devices/{used}/vendor") == "0x10de":
            how = f"start lazer with __EGL_VENDOR_LIBRARY_FILENAMES={mesa}, if the other GPU uses Mesa"
    too_slow = "plug the monitor into the other one"
    if any(map(is_on, paths("/sys/class/drm/card[0-9]*-eDP-*"))):
        too_slow = (
            "connect the built-in screen to the other one: some laptops have a\n"
            "switch for that in the BIOS, called MUX, GPU mode or discrete graphics. Or use a monitor on a port of that GPU"
        )
    return warn(
        f"it runs on another GPU ({used}) than the monitor ({', '.join(gpu for gpu in monitors if monitors[gpu])}).\n"
        "Each frame is then copied between them, and direct scanout may not work.\n"
        "Measured on one PC with an NVIDIA card: the compositor drew each frame again, which added more than 1 ms",
        f"{how}.\nIf the monitor's GPU is too slow for the game, {too_slow}",
    )


@check("osu", "NVIDIA statistics")
def nvidia_statistics(facts):
    maps = read(f"/proc/{facts.pid}/maps")
    # Only seen with OpenGL, and not tried with stable.
    if facts.is_stable or not facts.environ or "libnvidia-eglcore" not in maps or "libvulkan" in maps:
        return None
    if read(f"/sys/bus/pci/devices/{gpu_of(facts.pid)}/vendor") != "0x10de":
        return None
    if facts.environ.get("__GL_4718a5") == "0":
        return ok("off (__GL_4718a5=0), so the driver does not stop the game to process them")
    return info(
        "on: the driver can stop the game for about 1.6 ms, again and again (measured with driver 620.85.02)",
        "start lazer with __GL_4718a5=0, a hidden setting of the driver. The launcher does it for you",
    )


# The playback devices which osu has open, and the parameters the cards got.
@check("osu", "Audio")
def audio(facts):
    results = []
    for path in paths(f"/proc/{facts.pid}/fd/*"):
        try:
            device = re.fullmatch(r"/dev/snd/pcmC([0-9]+)D([0-9]+)p", os.readlink(ROOT + path))
        except OSError:
            continue
        if device:
            results.append(audio_device(facts, device[1], device[2]))
    if not results and facts.is_stable:
        return info("no ALSA playback device open: the sound goes through the sound server, which adds its own buffer")
    return results or info(
        "no ALSA playback device open: lazer plays through the sound server, which adds its own buffer",
        "pick the card in the launcher, which gives it to lazer alone",
    )


def reads_ahead(card):
    """How many frames the card reads before it plays them, or 0 if that is unknown. The controllers with
    AZX_DCAPS_PRESET_AMD_SB in the kernel (sound/hda/controllers/intel.c, AMD_FIFO_SIZE)."""
    vendor, device = (read(f"/sys/class/sound/card{card}/device/{name}").strip() for name in ("vendor", "device"))
    return 32 if vendor == "0x1022" and device in ("0x1457", "0x1487", "0x15e3") else 0


def audio_device(facts, card, device):
    name = f"card {card}, device {device}"
    params = read(f"/proc/asound/card{card}/pcm{device}p/sub0/hw_params")
    got = {
        "RATE": find(r"^rate: (\d+)", params),
        "PERIOD": find(r"^period_size: (\d+)", params),
        "BUFFER": find(r"^buffer_size: (\d+)", params),
    }
    if not all(got.values()):
        return info(f"{name}: open, but not playing")
    rate, period, buffer = got.values()

    def ms(frames):
        return f"{int(frames) * 1000 / int(rate):.2f} ms"

    lines = [
        f"{name}, exclusive",
        f"{rate} Hz, period {period} frames ({ms(period)}), buffer {buffer} frames ({ms(buffer)})",
    ]
    usb = UsbDevice.of_sound_card(f"card{card}")
    if usb:
        lines.append(f"{usb.label}, USB {usb.audio} ({usb.packets}), {usb.where}")
    wanted = {name: facts.environ.get(f"ALSAFORCE_{name}") for name in got}
    differs = [
        f"ALSAFORCE_{name}={wanted[name]}, the card got {value}"
        for name, value in got.items()
        if wanted[name] and wanted[name] != value
    ]
    if differs:
        lines.append("; ".join(differs))
    if usb and usb.slow and usb.could_be_faster is not False:
        lines.append(
            "at 12 Mbit/s the card gets audio in 1 ms packets instead of 0.125 ms ones, "
            "which adds up to about a millisecond (estimated)"
        )
        if usb.could_be_faster:
            return warn("\n".join(lines), "plug it into another port, without the hub or dock: 480 Mbit/s is possible")
    ahead = reads_ahead(card)
    if ahead and int(buffer) - int(period) <= ahead:
        lines.append(
            f"this card reads {ahead} frames ahead, and only {int(buffer) - int(period)} are left after each period: "
            "it can play old sound, which crackles"
        )
        if facts.is_stable:
            return warn("\n".join(lines), "use a longer buffer")
        return warn("\n".join(lines), "in the launcher, set Period size to 16 frames and Buffer to 4 periods")
    if differs:
        return warn("\n".join(lines), "the driver rounded the values to ones it supports: pick those in the launcher")
    return ok("\n".join(lines))


def gamemode_status(pid):
    """What gamemode says about this game, or "" if it does not answer."""
    try:
        done = subprocess.run(["gamemoded", f"-s{pid}"], check=False, capture_output=True, timeout=5)
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return done.stdout.decode(errors="replace")


@check("osu", "Gamemode")
def gamemode_runs(facts):
    if facts.under_gamemode is None:
        return info("cannot tell if it runs under gamemoderun (another user's process?)")
    if facts.under_gamemode:
        answer = gamemode_status(facts.pid)
        if re.search(r"is active and \[\d+\] registered", answer):
            return ok("active right now")
        if re.search("is inactive|not registered", answer):
            return warn(
                "not active, although the game was started with gamemoderun",
                "restart the game. If that does not help, look for the reason: journalctl --user -u gamemoded -b",
            )
        return info("the game was started with gamemoderun, but gamemode does not tell if it is active")
    if not facts.gamemode:
        return None  # reported above
    if facts.cpu_slow and facts.gamemode.governor == "performance":
        return info(
            "it runs without gamemode, which sets the performance governor while a game runs, see CPU clocks",
            "start it with gamemoderun" if facts.is_stable else "turn on Gamemode in the launcher, under Extras",
        )
    return info("it runs without gamemode")


# --- what this cannot see, with hints for checking it by hand -------------------

TIPS = [
    (
        "Keyboard, keypad, mouse",
        "their own settings: polling rate, and the actuation point of analog keys",
        "set them in the device's own app; a shallow actuation point sends the press before the key bottoms out",
    ),
    (
        "After the sound card",
        "wired headphones add nothing; speakers with built-in processing a few ms; Bluetooth tens of ms",
        "",
    ),
    ("Display", "response time and overdrive", "set them in the monitor's menu"),
    (
        "The whole chain",
        "from key press to sound, the real delay",
        "record the key's click and the hit sound with a phone held close to both; the gap between them is the delay",
    ),
]
LIVE_TIPS = [
    (
        "Compositor",
        "whether lazer is shown directly (direct scanout), without the compositor drawing it first",
        "`osu-perf live` counts it for each frame in the patched niri",
    ),
    (
        "Hit sounds",
        "if the sound files of the skin or map start with silence, each click sounds late",
        "`osu-perf live` checks the files which lazer plays (in patched lazer [+log])",
    ),
]


# --- the programs which come with Nix -------------------------------------------

FLAKE = os.environ.get("OSU_PERF_FLAKE", "")
# The live view shows only the frames of the patched osu, which is built for x86_64.
HAS_LIVE = bool(FLAKE) and platform.machine() == "x86_64"


def fail(*lines):
    print(*lines, sep="\n", file=sys.stderr)
    sys.exit(1)


def usage():
    print(USAGE, file=sys.stderr)
    sys.exit(2)


def build(attribute, name):
    """The path of a package of the flake. Only what needs it pays for the download."""
    # The launcher keeps its builds from garbage collections there too.
    roots = f"{os.environ.get('XDG_STATE_HOME') or os.path.expanduser('~/.local/state')}/osu-perf-launcher/gc-roots"
    try:
        os.makedirs(roots, exist_ok=True)
        link = ["--out-link", f"{roots}/{attribute}"] if os.access(roots, os.W_OK) else ["--no-link"]
    except OSError:
        link = ["--no-link"]
    command = ["nix", "build", *link, "--print-out-paths", f"{FLAKE}#{attribute}^out"]
    try:
        return subprocess.run(command, stdout=subprocess.PIPE, check=True, text=True).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        fail(f"osu-perf-doctor: cannot get {name}")


def live(args):
    if not HAS_LIVE:
        fail("osu-perf-doctor: no live view here, as the patched lazer is only built for x86_64")
    # The launcher builds it before it takes the sound card.
    path = os.environ.pop("OSU_PERF_LIVE", "")
    if not path:
        print(
            "getting the live view: the first time, this downloads the Rust compiler and takes some minutes",
            file=sys.stderr,
        )
        path = build("live", "the live view")
    program = f"{path}/bin/osu-perf-live"
    os.execv(program, [program, *args])


def run_bpftrace(args, given, bpftrace_args):
    """Runs bpftrace as root, with what BPFTRACE_ARGS gives. GIVEN is its path, if sudo started this."""
    bpftrace = given
    if not bpftrace:
        # It comes with all of LLVM and clang. Built before sudo, as the user.
        print("getting bpftrace: the first time, this downloads up to 1.7 GiB", file=sys.stderr)
        bpftrace = build("bpftrace", "bpftrace")
    if os.getuid() != 0:
        print(f"{args[0]} traces the kernel with bpftrace, which needs root: running it with sudo", file=sys.stderr)
        command = ["sudo", "--", os.environ["OSU_PERF_DOCTOR"], *args, "--bpftrace", bpftrace]
        try:
            os.execvp("sudo", command)
        except OSError as error:
            fail(f"osu-perf-doctor: cannot run sudo: {error.strerror}")
    program = f"{bpftrace}/bin/bpftrace"
    os.execv(program, [program, "--no-warnings", "-B", "line", *bpftrace_args()])


def script(name):
    """The path of a bpftrace script, which is next to this file."""
    return os.path.join(os.path.dirname(os.path.realpath(__file__)), name)


def display_names():
    """The names of the displays, such as DP-1, by card and CRTC index, as lines for bpftrace."""
    lines = []
    for path in paths("/sys/kernel/debug/dri/[0-9]*/state"):
        card = path.split("/")[5]
        if not exists(f"/sys/class/drm/card{card}"):
            continue
        crtcs, connector = {}, ""
        for line in read(path).split("\n"):
            key, _, value = line.partition(":") if line.startswith(("crtc[", "connector[")) else line.partition("=")
            value = value.strip()
            if key.startswith("crtc["):
                crtcs[value] = len(crtcs)
            elif key == "\tcrtc" and connector and value in crtcs:
                lines.append(f'\t@name[(int64){int(card) * 64 + crtcs[value]}] = "{connector}";')
            if not line.startswith("\t"):
                connector = value if key.startswith("connector[") else ""
    return lines


def watch(args):
    slow_us, every, given = "500", "0", ""
    options = iter(args[1:])
    for option in options:
        if option == "--all":
            every = "1"
        elif option == "--slow":
            slow_us = next(options, "")
            if not re.fullmatch("[0-9]+", slow_us):
                usage()
        elif option == "--bpftrace":  # from the call with sudo
            given = next(options, "")
        else:
            usage()

    def bpftrace_args():
        amdgpu = exists("/sys/module/amdgpu")
        parts = []
        for name in ["watch.bt", "watch-amdgpu.bt"] if amdgpu else ["watch.bt"]:
            with open(script(name)) as file:
                parts.append(file.read())
        # The type of an empty map would be unknown.
        parts += ["BEGIN\n{", '\t@name[(int64)-1] = "";', *display_names(), "}"]
        return ["-e", "\n".join(parts), str(int(slow_us) * 1000), every, "1" if amdgpu else "0"]

    run_bpftrace(args, given, bpftrace_args)


def watch_sound(args):
    if len(args) != 1 and (len(args) != 3 or args[1] != "--bpftrace"):
        usage()

    def bpftrace_args():
        if not exists("/sys/module/snd_pcm"):
            fail("no sound card: the kernel module snd_pcm is not loaded")
        return [script("watch-sound.bt")]

    run_bpftrace(args[:1], args[2] if len(args) == 3 else "", bpftrace_args)


# --- printing -------------------------------------------------------------------


# --- the facts at the top, so that a screenshot tells which PC and game this is ---


def overview(facts):
    """(name, text) of each line."""
    model = find(r"^model name\s*:\s*(.+)$", read("/proc/cpuinfo"))
    model = re.sub(r"\((R|TM)\)| CPU @.*| \d+-Core Processor| with Radeon.*", "", model)
    yield "CPU", ", ".join(filter(None, [model, f"{len(facts.online_cpus)} threads"]))

    cards = gpus()
    used = gpu_of(facts.pid) if facts.pid and len(cards) > 1 else "".join(cards) if len(cards) == 1 else ""
    # Without the driver: "AMD Radeon Graphics (radeonsi, …)", "NVIDIA GeForce RTX 5050/PCIe/SSE2".
    name = re.sub(r"^Mesa |/PCIe.*$| \(.*$", "", facts.renderer)
    # Mesa's name for all integrated ones.
    if name == "AMD Radeon Graphics" and used in cards and gpu_name(used) != "AMD":
        name = gpu_name(used)
    driver = find(r"GL Version:.*?(Mesa \S+|NVIDIA \d\S*)", facts.log)
    if name:
        details = ", ".join(filter(None, ["" if facts.cpu_renderer else used, driver]))
        yield "GPU", f"{name} ({details})" if details else name
    else:
        yield "GPU", ", ".join(f"{gpu_name(card)} ({card})" for card in ([used] if used in cards else cards))

    outputs = (ask_niri("Outputs") if facts.niri_version else None) or {}
    screens = [screen for screens in cards.values() for screen in screens]
    played = game_output(facts.pid) if outputs and facts.pid and len(screens) > 1 else ""
    display = os.environ.get("WAYLAND_DISPLAY") or facts.environ.get("WAYLAND_DISPLAY")
    modes = wayland_modes(display) if display and not outputs else {}
    texts = []
    for port, name, vrr in screens:
        mode = modes.get(port) or (modes.get("") if len(screens) == 1 else None)
        details = [mode_text(*mode)] if mode else screen_mode(outputs.get(port))
        # Niri knows if it works with this GPU and cable, the monitor only what it supports itself.
        if vrr and "VRR not supported" not in details:
            details = [text for text in details if text != "VRR supported"]
            details.append(f"supports VRR from {vrr[0]}" + (f" to {vrr[1]} Hz" if vrr[1] else " Hz"))
        shows = [f"shows {'stable' if facts.is_stable else 'lazer'}"] if port == played else []
        texts.append(f"{name} ({', '.join([port, *details, *shows])})")
    yield "Screen", ", ".join(texts)

    desktop = f"niri {facts.niri_version}" if facts.niri_version else os.environ.get("XDG_CURRENT_DESKTOP", "")
    distro = find(r'^PRETTY_NAME="?(.*?)"?$', read("/etc/os-release"))
    yield "System", ", ".join(filter(None, [distro, f"Linux {read('/proc/sys/kernel/osrelease')}", desktop]))

    if facts.is_stable:
        yield "Game", "stable"
    elif facts.pid:
        # If the row above does not tell it already.
        screen = "" if outputs or modes and len(screens) == 1 else logged_screen(facts.log)
        yield "Game", ", ".join(filter(None, [lazer_build(facts), facts.display, graphics_api(facts.log), screen]))


def game_output(pid):
    """The port of the screen which the game is on, or "". From niri."""
    try:
        windows = ask_niri("Windows") or []
        # On Xwayland, the window can have the process ID of the X server.
        window = next((window for window in windows if window["pid"] == int(pid)), None) or next(
            (window for window in windows if re.match(r"osu!(\.exe)?$", window["app_id"] or "")), None
        )
        if window:
            for workspace in ask_niri("Workspaces") or []:
                if workspace["id"] == window["workspace_id"]:
                    return workspace["output"] or ""
    except (KeyError, TypeError):
        pass
    return ""


def wayland_modes(display):
    """{port: (width, height, mHz)} of the screens, from any Wayland compositor, as each app can ask for it."""
    runtime = os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
    outputs = {}  # by the ID of the object. New IDs must have no gaps.
    buffer, last = b"", 0

    def text(data, at):
        """A string and where the next argument starts."""
        size = struct.unpack_from("=I", data, at)[0]
        return data[at + 4 : at + 3 + size].decode(errors="replace"), at + 4 + ((size + 3) & ~3)

    def send(connection, target, opcode, arguments):
        connection.sendall(struct.pack("=IHH", target, opcode, 8 + len(arguments)) + arguments)

    try:
        with socket.socket(socket.AF_UNIX) as connection:
            connection.settimeout(1)
            connection.connect(os.path.join(runtime, display))
            send(connection, 1, 1, struct.pack("=I", 2))  # wl_display.get_registry
            send(connection, 1, 0, struct.pack("=I", 3))  # wl_display.sync
            while True:
                while len(buffer) < 8 or len(buffer) < struct.unpack_from("=H", buffer, 6)[0]:
                    data = connection.recv(1 << 16)
                    if not data:
                        return {}
                    buffer += data
                target, opcode, size = struct.unpack_from("=IHH", buffer)
                if size < 8 or (target, opcode) == (1, 0):  # wl_display.error
                    return {}
                event, buffer = buffer[8:size], buffer[size:]
                if (target, opcode) == (2, 0):  # wl_registry.global
                    interface, at = text(event, 4)
                    if interface == "wl_output":
                        new, version = 4 + len(outputs), min(4, struct.unpack_from("=I", event, at)[0])
                        outputs[new] = {}
                        # wl_registry.bind
                        name = struct.pack("=4sI12s", event[:4], 10, b"wl_output")
                        send(connection, 2, 0, name + struct.pack("=II", version, new))
                elif (target, opcode) == (3, 0):  # all globals are known
                    last = 4 + len(outputs)
                    send(connection, 1, 0, struct.pack("=I", last))
                elif target == last:  # all outputs told what they are
                    break
                elif target in outputs and opcode == 1:  # wl_output.mode
                    flags, *mode = struct.unpack("=Iiii", event)
                    if flags & 1:  # the current one
                        outputs[target]["mode"] = tuple(mode)
                elif target in outputs and opcode == 4:  # wl_output.name, since version 4
                    outputs[target]["port"] = text(event, 0)[0]
    except (OSError, struct.error):
        return {}
    return {output.get("port", ""): output["mode"] for output in outputs.values() if "mode" in output}


def mode_text(width, height, rate):
    return f"{width}x{height}" + (f" at {rate / 1000:.0f} Hz" if rate else "")


def screen_mode(output):
    """The mode of an output of niri, and if it supports VRR, as texts."""
    try:
        mode = output["modes"][output["current_mode"]]
        # Not if it is on: with on-demand=true in niri, that depends on the windows of this moment.
        vrr = "VRR supported" if output["vrr_supported"] else "VRR not supported"
        return [mode_text(mode["width"], mode["height"], mode["refresh_rate"]), vrr]
    except (KeyError, IndexError, TypeError):
        return []


def logged_screen(log):
    """The mode of the screen which lazer is on, on any desktop. Lazer logs it again when it moves to another one."""
    modes = re.findall(r"Updated display mode to \w+ resolution: (\d+x\d+)@(\d+(?:[.,]\d+)?)", log)
    if not modes:
        return ""
    size, rate = modes[-1]
    rate = float(rate.replace(",", "."))  # in the number format of the system's language
    return f"on a screen with {size}" + (f" at {rate:.0f} Hz" if rate else "")


def graphics_api(log):
    return "OpenGL" if "GL Renderer:" in log else "Vulkan" if "Vulkan Device:" in log else ""


def lazer_build(facts):
    # Set by nix/osu-lazer-source-patched. Other builds only have the name of their package, if they come from Nix.
    build = facts.environ.get("OSU_PERF_BUILD", "")
    try:
        exe = os.readlink(f"{ROOT}/proc/{facts.pid}/exe")
    except OSError:
        exe = ""
    patches = (" [+log, +perf]" if facts.is_patched else " [+log]") if build else ""
    build = build or find(r"/nix/store/[0-9a-z]{32}-([^/]+)/", exe) or find(r"Running \S+ (\d\S*) on \.NET", facts.log)
    return f"lazer{patches}{f' ({build})' if build else ''}"


def all_results(facts):
    """(section, results) of everything."""
    yield "", [Result("fact", text, "", name) for name, text in overview(facts) if text]
    yield "System", run_checks("system", facts)
    if facts.pid:
        yield f"{'stable' if facts.is_stable else 'lazer'} (pid {facts.pid})", run_checks("osu", facts)
    else:
        not_running = info("start lazer or stable first, and run the doctor again")
        not_running.name = "Not detected"
        yield "Game", [not_running]
    tips = TIPS
    if HAS_LIVE and not facts.is_stable:
        tips = [LIVE_TIPS[0], TIPS[0], LIVE_TIPS[1], *TIPS[1:]]
    yield "Not checked here", [Result("tip", detail, hint, name) for name, detail, hint in tips]


def print_json(facts):
    items = [{"section": section, **asdict(result)} for section, results in all_results(facts) for result in results]
    print(json.dumps(items, ensure_ascii=False, separators=(",", ":")))


def print_text(facts):
    # The launcher shows the text itself, and asks for the colors.
    color = (sys.stdout.isatty() or os.environ.get("CLICOLOR_FORCE")) and not os.environ.get("NO_COLOR")
    codes = {"bold": 1, "tip": 2, "ok": 32, "✓": 32, "warn": 33, "!": 33, "info": 36}

    def paint(style, text):
        return f"\x1b[{codes[style]}m{text}\x1b[0m" if color else text

    for section, results in all_results(facts):
        print(f"\n{paint('bold', section)}" if section else "")
        for result in results:
            if result.status == "fact":
                print(f"  {paint('bold', f'{result.name:<8}')}  {result.detail}")
                continue
            first, *more = result.detail.split("\n")
            print(f"  {paint(result.status, f'{result.status:<4}')}  {paint('bold', result.name)}: {first}")
            for line in more:
                if line.startswith(("✓ ", "! ")):
                    line = paint(line[0], line[0]) + line[1:]
                print(f"        {line}")
            for i, line in enumerate(result.hint.split("\n") if result.hint else []):
                print(f"        {paint('tip', ('  ' if i else '→ ') + line)}")
        sys.stdout.flush()


def main(args):
    # End quietly on Ctrl-C and in `| head`. Programs started from here inherit an ignored SIGPIPE.
    signal.signal(signal.SIGPIPE, signal.SIG_DFL)
    if signal.getsignal(signal.SIGINT) is signal.default_int_handler:
        signal.signal(signal.SIGINT, signal.SIG_DFL)
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")

    if args and args[0] in ("--live", "--watch", "--watch-sound"):
        if not FLAKE:
            command = " ".join(["-- live", *args[1:]] if args[0] == "--live" else ["-- doctor", *args])
            fail(
                f"{args[0]} needs programs which come with Nix (https://nixos.org/download/). With Nix, run:",
                f"  nix run github:rszyma/osu-perf-tools {command}",
            )
        if args[0] == "--live":
            live(args[1:])
        elif args[0] == "--watch":
            watch(args)
        else:
            watch_sound(args)

    pid, as_json = None, False
    options = iter(args)
    for option in options:
        if option == "--json":
            as_json = True
        elif option == "--pid":
            pid = next(options, "")
            if not re.fullmatch("[0-9]+", pid):
                usage()
        else:
            usage()
    (print_json if as_json else print_text)(Facts(pid))


if __name__ == "__main__":
    main(sys.argv[1:])
