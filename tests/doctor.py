"""Tests the checks of the doctor on made-up systems.

Run it with `nix flake check`, or alone with `python3 tests/doctor.py doctor/doctor.py`.
"""

import gzip
import importlib.util
import contextlib
import io
import json
import os
import re
import socket
import struct
import sys
import tempfile
import threading
import unittest
from contextlib import redirect_stdout
from unittest import mock

sys.dont_write_bytecode = True  # no __pycache__ in the repository

CPU = "/sys/devices/system/cpu"
USB = "/sys/bus/usb/devices"
PID = "/proc/1000"


def stat(pid, name, nice=0, priority=0, policy=0):
    """/proc/PID/stat. Fields 19, 40 and 41 are the nice value, the priority and the policy."""
    fields = ["0"] * 52
    fields[0:3] = [str(pid), f"({name})", "S"]
    fields[18], fields[39], fields[40] = str(nice), str(priority), str(policy)
    return " ".join(fields)


def process(pid, name, **kwargs):
    return {f"/proc/{pid}/comm": name, f"/proc/{pid}/stat": stat(pid, name, **kwargs)}


def thread(tid, name, slice_ns=500000, cpus="0-3", **kwargs):
    task = f"{PID}/task/{tid}"
    return {
        f"{task}/comm": name,
        f"{task}/stat": stat(tid, name, **kwargs),
        f"{task}/sched": f"se.slice                       :        {slice_ns}\n",
        f"{task}/status": f"Name:\t{name}\nCpus_allowed:\tf\nCpus_allowed_list:\t{cpus}\n",
    }


def usb(port, speed, name):
    return {f"{USB}/{port}/speed": speed, f"{USB}/{port}/product": name}


def keyboard(port):
    return {f"{USB}/{port}/{port}:1.0/0003:1.2/input/input5/capabilities/key": "1 0 1000120000000007 ff9f387ad9415fff"}


def sound_card(port, number=1):
    return {
        f"{USB}/{port}/{port}:1.0/x": "",
        f"/sys/class/sound/card{number}/device": ("link", f"{USB}/{port}/{port}:1.0"),
    }


def cpufreq(driver, governor, preference=None):
    files = {f"{CPU}/cpufreq/policy0/scaling_driver": driver, f"{CPU}/cpufreq/policy0/scaling_governor": governor}
    if preference:
        files[f"{CPU}/cpufreq/policy0/energy_performance_preference"] = preference
    return files


def kernel_config(text):
    return {"/proc/config.gz": gzip.compress(text.encode())}


def config(*lines):
    return {"/home/player/.config/gamemode.ini": "\n".join(lines)}


GAMEMODE = {"BIN/gamemoderun": "#!/bin/sh\n"}
SYSTEM = {
    "/proc/sys/kernel/osrelease": "6.18.3",
    "/proc/cmdline": "quiet",
    f"{CPU}/online": "0-3",
    "/sys/devices/system/clocksource/clocksource0/current_clocksource": "tsc",
    **{f"{CPU}/cpu{n}/cache/index3/size": "32768K" for n in range(4)},
    **{f"{CPU}/cpu{n}/cpufreq/cpuinfo_max_freq": "5000000" for n in range(4)},
    **kernel_config("CONFIG_HZ=1000\nCONFIG_PREEMPT=y\nCONFIG_PREEMPT_DYNAMIC=y\nCONFIG_HIGH_RES_TIMERS=y\n"),
}
OSU = {
    **SYSTEM,
    **process(1000, "osu!"),
    f"{PID}/maps": "7f00 r-xp /lib/libc.so.6\n",
    f"{PID}/environ": "HOME=/x\0WAYLAND_DISPLAY=wayland-1\0OSU_FRAMEWORK_MAXIMUM_FPS=450\0"
    "ALSAFORCE_RATE=48000\0ALSAFORCE_PERIOD=48\0ALSAFORCE_BUFFER=96\0",
    **thread(1000, "osu!"),
    **thread(1003, "Update (GameThr"),
    **thread(1004, "Draw (GameThrea"),
    **thread(1005, "Audio (GameThre"),
    **thread(1006, "Audio (GameThre"),
    **thread(1007, "Audio (GameThre"),
    **thread(1008, ".NET Finalizer", slice_ns=2800000),
}
PATCHED = {**OSU, f"{PID}/environ": f"{OSU[f'{PID}/environ']}OSU_PERF_BUILD=osu 1a2b3c4d5e\0"}
PLAYING = {
    f"{PID}/fd/7": ("link", "/dev/snd/pcmC1D0p"),
    f"{PID}/fd/8": ("link", "/dev/null"),
    "/proc/asound/card1/pcm0p/sub0/hw_params": "access: MMAP_INTERLEAVED\nformat: S32_LE\n"
    "rate: 48000 (48000/1)\nperiod_size: 48\nbuffer_size: 96\n",
}
UNCORE = {
    "/sys/class/powercap/intel-rapl/intel-rapl:0/intel-rapl:0:0/name": "core",
    "/sys/class/powercap/intel-rapl/intel-rapl:0/intel-rapl:0:0/energy_uj": "1",
    "/sys/class/powercap/intel-rapl/intel-rapl:0/intel-rapl:0:1/name": "uncore",
    "/sys/class/powercap/intel-rapl/intel-rapl:0/intel-rapl:0:1/energy_uj": "1",
}


def write(directory, files):
    """Writes {path: text, bytes or ("link", target)}. BIN is a folder next to the made-up /."""
    for path, content in files.items():
        full = f"{directory}/{path}" if path.startswith("BIN") else f"{directory}/root{path}"
        os.makedirs(os.path.dirname(full), exist_ok=True)
        if isinstance(content, tuple):
            target = content[1]
            if content[0] == "socket":
                os.symlink(target, full)
                continue
            os.symlink(target if target.startswith("/dev") else f"{directory}/root{target}", full)
            continue
        with open(full, "wb") as file:
            file.write(content if isinstance(content, bytes) else content.encode())
        os.chmod(full, 0o755)


class DoctorTest(unittest.TestCase):
    def results(self, files, env=None):
        """{name: result} of a system with these files. "osu NAME" is a check of the running osu."""
        with tempfile.TemporaryDirectory() as directory:
            directory = os.path.realpath(directory)
            os.makedirs(f"{directory}/root")
            write(directory, files)
            environ = {"HOME": "/home/player", "PATH": f"{directory}/BIN:{os.environ['PATH']}", **(env or {})}
            output = io.StringIO()
            with (
                mock.patch.dict(os.environ, environ, clear=True),
                mock.patch.object(doctor, "ROOT", f"{directory}/root"),
                redirect_stdout(output),
            ):
                doctor.print_json(doctor.Facts())
            items = json.loads(output.getvalue())
        return {
            ("osu " if item["section"].startswith(("lazer (", "stable (")) else "") + item["name"]: item
            for item in items
        }

    def check(self, files, name, status, *texts, env=None):
        """The check gives this status, and its texts have these parts."""
        results = self.results(files, env)
        self.assertIn(name, results)
        result = results[name]
        self.assertEqual(result["status"], status, result)
        for text in texts:
            self.assertIn(text, f"{result['detail']}\n{result['hint']}")
        return result

    def test_good_system(self):
        results = self.results({**OSU, **PLAYING, **cpufreq("amd-pstate-epp", "performance", "performance")})
        self.assertEqual({name for name, result in results.items() if result["status"] == "warn"}, set())
        for name in ("Kernel", "Preemption", "Clock source", "Timers", "CPU clocks", "osu Game threads", "osu Audio"):
            self.assertEqual(results[name]["status"], "ok", results[name])

    def test_empty_system(self):
        self.check({}, "Not detected", "info")

    def test_old_kernel(self):
        old = {"/proc/sys/kernel/osrelease": "6.8.0-45-generic"}
        self.check({**PATCHED, **old}, "Kernel", "warn", "before 6.12")
        self.check({**PATCHED, "/proc/sys/kernel/osrelease": "7.0-rc1"}, "Kernel", "ok")
        # The launcher asks for the slice of the others.
        only_log = {f"{PID}/exe": ("link", f"/nix/store/{'a' * 32}-osu-lazer-2026.1223.1-frame-log/lib/osu!")}
        for files in (SYSTEM, OSU, {**PATCHED, **only_log}):
            self.check({**files, **old}, "Kernel", "warn", "before 6.12")
        stable = {**SYSTEM, **process(1000, "osu!.exe"), **thread(1000, "osu!.exe"), **old}
        self.assertNotIn("Kernel", self.results(stable))

    def test_preemption(self):
        lazy = kernel_config("CONFIG_HZ=250\nCONFIG_PREEMPT_LAZY=y\n")
        self.check({**SYSTEM, **lazy}, "Preemption", "info", "4 ms at CONFIG_HZ=250", "use a kernel built with")
        self.check(
            {**SYSTEM, "/proc/cmdline": "quiet preempt=none"},
            "Preemption",
            "warn",
            "echo full | sudo tee",
            "boot with preempt=full",
        )
        self.check({**SYSTEM, "/sys/kernel/debug/sched/preempt": "none (voluntary) full"}, "Preemption", "info")
        self.check({}, "Preemption", "info", "found no build options")

    def test_kernel_without_config_gz(self):
        text = "CONFIG_HZ=300\nCONFIG_PREEMPT_VOLUNTARY=y\nCONFIG_HIGH_RES_TIMERS=y\n"
        without = {path: content for path, content in SYSTEM.items() if path != "/proc/config.gz"}
        for path in ("/boot/config-6.18.3", "/lib/modules/6.18.3/config", "/lib/modules/6.18.3/build/.config"):
            self.check({**without, path: text}, "Preemption", "info", "voluntary")
        self.check({**without, "/boot/config-6.17.1": text}, "Preemption", "info", "found no build options")

        # The kernel tells that it can switch, and its log may tell the mode.
        dynamic = {**without, "/proc/sys/kernel/version": "#1 SMP PREEMPT_DYNAMIC Mon, 28 Dec 2026"}

        def log(line):
            return {**dynamic, "BIN/journalctl": f"#!/bin/sh\n{line}\n"}

        self.check(log("echo 'Dynamic Preempt: full'"), "Preemption", "ok", "full: ")
        self.check(log("echo 'Dynamic Preempt: lazy'"), "Preemption", "info", "lazy: ", "boot with preempt=full")
        self.check(log("exit 1"), "Preemption", "info", "unknown: this kernel can switch it", "sudo cat")
        rt = {**without, "/proc/sys/kernel/version": "#1 SMP PREEMPT_RT Mon, 28 Dec 2026"}
        self.check(rt, "Preemption", "ok", "rt: ")

        for resolution, status in ((1e-9, "ok"), (0.004, "warn")):
            with mock.patch.object(doctor.time, "clock_getres", return_value=resolution):
                self.check(without, "Timers", status)

    def test_slow_timers(self):
        self.check({**SYSTEM, "/proc/cmdline": "highres=off"}, "Timers", "warn")

    def test_hpet(self):
        files = {"/sys/devices/system/clocksource/clocksource0/current_clocksource": "hpet"}
        self.check({**SYSTEM, **files}, "Clock source", "warn", "hpet: each clock read")

    def test_cpu_clocks(self):
        self.check({**SYSTEM, **cpufreq("acpi-cpufreq", "powersave")}, "CPU clocks", "warn", "lowest clock")
        self.check({**SYSTEM, **cpufreq("intel_pstate", "powersave", "balance_power")}, "CPU clocks", "warn", "slowly")
        self.check({**SYSTEM, **cpufreq("intel_pstate", "powersave", "performance")}, "CPU clocks", "info", "itself")
        self.check(
            {**SYSTEM, **cpufreq("acpi-cpufreq", "schedutil")}, "CPU clocks", "info", "check again with osu! running"
        )
        self.check({**OSU, **cpufreq("acpi-cpufreq", "schedutil")}, "CPU clocks", "warn", "clocks down while idle")

    def test_gpu_clocks(self):
        path = "/sys/class/drm/card1/device/power_dpm_force_performance_level"
        self.check({**SYSTEM, path: "auto"}, "GPU clocks", "info", f"echo high | sudo tee {path}")
        self.check({**OSU, path: "auto"}, "GPU clocks", "warn")
        self.check({**OSU, path: "high"}, "GPU clocks", "ok", "card1: high")

    def test_battery(self):
        mouse = {"/sys/class/power_supply/a/type": "Battery", "/sys/class/power_supply/a/scope": "Device"}
        laptop = {"/sys/class/power_supply/b/type": "Battery", "/sys/class/power_supply/b/status": "Discharging"}
        self.assertNotIn("Power", self.results({**SYSTEM, **mouse, "/sys/class/power_supply/a/status": "Discharging"}))
        self.check({**SYSTEM, **mouse, **laptop}, "Power", "warn", "on battery")

    def test_heat(self):
        chips = {
            "/sys/class/hwmon/hwmon1/name": "k10temp",
            "/sys/class/hwmon/hwmon1/temp1_input": "91500",
            "/sys/class/hwmon/hwmon2/name": "amdgpu",
            "/sys/class/hwmon/hwmon2/temp1_input": "60000",
        }
        self.check({**SYSTEM, **chips}, "Temperatures", "warn", "CPU 91 °C, GPU 60 °C: the CPU can clock down")
        self.check(
            {**SYSTEM, **chips, "/sys/class/hwmon/hwmon1/temp1_crit": "105000"}, "Temperatures", "ok", "Check again"
        )

    def test_gamemode(self):
        self.check(SYSTEM, "Gamemode", "info", "not installed")
        self.check(
            {**SYSTEM, **GAMEMODE, **config("[general]", "renice = 10 ; higher")}, "Gamemode", "ok", "renice=10,"
        )
        self.check({**SYSTEM, **GAMEMODE, **config("[general]", "renice=high")}, "Gamemode", "info", "renice=0")

    def test_gamemode_mixed_cores(self):
        cache = {f"{CPU}/cpu0/cache/index3/size": "98304K"}
        self.check({**SYSTEM, **GAMEMODE, **cache}, "Gamemode", "info", "different kinds of cores", "pin_cores=no")
        off = config("[general]", "renice=10", "[cpu]", "pin_cores=no")
        self.check({**SYSTEM, **GAMEMODE, **cache, **off}, "Gamemode", "ok", "pin_cores=no")
        parked = config("[general]", "renice=10", "[cpu]", "park_cores=yes")
        self.check({**SYSTEM, **GAMEMODE, **cache, **parked}, "Gamemode", "ok", "no (park_cores replaces it)")

    def test_gamemode_integrated_gpu(self):
        files = {**SYSTEM, **GAMEMODE, **UNCORE, **cpufreq("acpi-cpufreq", "schedutil")}
        self.check(files, "Gamemode", "warn", "more than 0.3 times", "powersave is the lowest clock")
        negative = config("[general]", "igpu_power_threshold=-1")
        self.check({**files, **negative}, "Gamemode", "warn", "more than 1 times", "10000 does")
        off = config("[general]", "renice=10", "igpu_power_threshold=10000")
        self.check({**files, **off}, "Gamemode", "ok")

    def test_osu_and_gamemode(self):
        self.check({**OSU, **GAMEMODE}, "osu Gamemode", "info", "it runs without gamemode")
        slow = cpufreq("acpi-cpufreq", "schedutil")
        self.check({**OSU, **GAMEMODE, **slow}, "osu Gamemode", "info", "turn on Gamemode")
        started = {**OSU, f"{PID}/maps": "/lib/libgamemodeauto.so.0"}
        for answer, status, text in (
            ("gamemode is active and [1000] registered", "ok", "active right now"),
            ("gamemode is active but [1000] not registered", "warn", "not active"),
            ("gamemode is inactive", "warn", "not active"),
            ("", "info", "does not tell"),
        ):
            script = f'#!/bin/sh\n[ "$*" = -s1000 ] && echo "{answer}"\n'
            self.check({**started, "BIN/gamemoded": script}, "osu Gamemode", status, text)
        self.check(started, "osu Gamemode", "info", "does not tell")

    def test_programs(self):
        self.check(
            {**SYSTEM, **process(50, ".gammastep-wrap")},
            "Night light",
            "warn",
            "every 5 seconds",
            "switch to wlsunset",
            "/home/player/.config/gamemode.ini:\n[custom]\nstart=",
            "pkill -USR1 gammastep\nend=",
        )
        self.check({**SYSTEM, **process(50, "redshift")}, "Night light", "warn", "play: pkill redshift", "[custom]")
        self.assertNotIn("Night light", self.results({**SYSTEM, **process(50, "wlsunset")}))

    def test_niri(self):
        client = {**process(40, "niri"), "/proc/40/cmdline": "niri\0msg\0event-stream\0"}
        niri = {**process(60, "niri"), "/proc/60/cmdline": "/bin/niri\0--session\0"}
        nested = {**process(70, ".niri-wrapped", policy=2, priority=5), "/proc/70/cmdline": "niri\0"}
        self.assertNotIn("niri priority", self.results({**SYSTEM, **client}))
        self.check({**SYSTEM, **client, **niri, **nested}, "niri priority", "info", "-p 5 60 ")
        env = {"NIRI_SOCKET": "/run/user/1000/niri.wayland-1.70.sock"}
        self.check({**SYSTEM, **client, **niri, **nested}, "niri priority", "ok", env=env)

    def test_display(self):
        def connected(name):
            return mock.patch.object(doctor, "unix_sockets", return_value={70: ("", 71), 71: (name, 70)})

        game = {f"{PID}/fd/9": ("socket", "socket:[70]")}
        xwayland = "/tmp/.X11-unix/X0"

        def protocol(files):
            results = self.results({**files, **game})
            return results["Game"]["detail"].rpartition(", ")[2], "osu Display" in results

        with connected("/run/user/1000/wayland-1"):
            self.assertEqual(protocol(PATCHED), ("Wayland", False))
            self.assertEqual(protocol(OSU), ("Wayland", False))
        with connected(xwayland):
            self.check({**PATCHED, **game}, "osu Display", "warn", "X11 (Xwayland), so JIT", "Display protocol")
            self.assertEqual(protocol(OSU), ("X11 (Xwayland)", False))
            x11 = {f"{PID}/environ": "OSU_PERF_BUILD=osu 1a2b3c4d5e\0"}
            self.check({**PATCHED, **game, **x11}, "osu Display", "warn", "X11, so JIT", "Wayland session")
        with connected("/run/user/1000/bus"):
            self.assertFalse(protocol(PATCHED)[1])

    def test_display_of_a_real_connection(self):
        with tempfile.TemporaryDirectory() as directory, socket.socket(socket.AF_UNIX) as server:
            server.bind(f"{directory}/wayland-7")
            server.listen()
            with socket.socket(socket.AF_UNIX) as client:
                client.connect(f"{directory}/wayland-7")
                with server.accept()[0]:
                    if not doctor.unix_sockets():
                        self.skipTest("the kernel has no unix_diag here")
                    self.assertEqual(doctor.display_protocol(os.getpid()), "Wayland")

    def test_usb_input(self):
        files = {**SYSTEM, **usb("1-2", "480", "Hub"), **usb("1-2.1", "12", " Keyboard"), **keyboard("1-2.1")}
        self.check(files, "USB input", "info", "1 of 1 keyboards", "! Keyboard: 12 Mbit/s (polls at 1 kHz", "delays it")
        self.check({**files, f"{USB}/1-2/speed": "12"}, "USB input", "ok", "passes it straight through")
        mouse = {**usb("1-3", "480", "Mouse"), **keyboard("1-3")}
        self.check({**SYSTEM, **mouse}, "USB input", "ok", "1 keyboard, mouse or keypad", "port 1-3, no hub")
        buttons = {f"{USB}/1-3/1-3:1.0/0003:1.2/input/input5/capabilities/key": "3000000000000 0"}
        self.assertNotIn("USB input", self.results({**SYSTEM, **usb("1-3", "480", "Headset"), **buttons}))

    def test_usb_audio(self):
        files = {**SYSTEM, **usb("1-4", "12", "DAC"), **sound_card("1-4")}
        self.check(files, "USB audio", "info", "1 sound card, at 12 Mbit/s", "! DAC: 12 Mbit/s (1 ms packets)")
        for protocol, version in (("00", "UAC1"), ("20", "UAC2")):
            control = {
                f"{USB}/1-4/1-4:1.0/bInterface{name}": value
                for name, value in (("Class", "01"), ("SubClass", "01"), ("Protocol", protocol))
            }
            self.check({**files, **control}, "USB audio", "info", f"! DAC: {version}, 12 Mbit/s (1 ms packets)")
        self.check(
            {**files, f"{USB}/1-4/version": " 1.10\n"},
            "USB audio",
            "ok",
            "12 Mbit/s, the maximum of this card (1 ms packets)",
        )
        hub = {**SYSTEM, **usb("1-2", "480", "Hub"), **usb("1-2.1", "12", "DAC"), **sound_card("1-2.1")}
        hub[f"{USB}/1-2.1/version"] = " 1.10\n"
        self.check(hub, "USB audio", "info", "! DAC: 12 Mbit/s", "which delays it", "into a port without a hub")

        # What the kernel logs when it is plugged in.
        def log(*lines):
            text = "\n".join(f"echo 'usb 1-4: {line}'" for line in lines)
            port = {f"{USB}/1-4/version": " 2.01\n", f"{USB}/1-4/devnum": "7\n"}
            return {**files, **port, "BIN/journalctl": f"#!/bin/sh\n{text}\n"}

        before = "new full-speed USB device number 5 using xhci_hcd"
        now = "new full-speed USB device number 7 using xhci_hcd"
        slower = "not running at top speed; connect to a high speed hub"
        self.check(log(now, slower), "USB audio", "warn", "480 Mbit/s is possible")
        self.check(
            log(before, slower, now),
            "USB audio",
            "ok",
            "✓ DAC: 12 Mbit/s",
            "12 Mbit/s, the maximum of this card (1 ms packets)",
        )
        self.check(log(before, slower), "USB audio", "info", "If it stays at 12", "a millisecond later")
        # Nobody can change it, so it is not worth a worry.
        self.assertNotIn("later", str(self.results(log(now))["USB audio"]))
        self.check({**files, f"{USB}/1-4/speed": "480"}, "USB audio", "ok", "✓ DAC: 480 Mbit/s")

    def test_stable(self):
        process_of_stable = {**process(1000, "osu!.exe"), **thread(1000, "osu!.exe")}
        stable = {**OSU, **GAMEMODE, **cpufreq("amd-pstate-epp", "powersave", "power"), **process_of_stable}
        results = self.results(stable, {"WAYLAND_DISPLAY": "wayland-1", "OSU_PERF_FLAKE": "x"})
        for name in ("osu Settings", "osu Game threads", "osu Display"):
            self.assertNotIn(name, results)
        for name in ("osu CPU cores", "osu Audio", "osu Gamemode", "CPU clocks", "Wi-Fi", "Not detected"):
            self.assertEqual(name in results, name not in ("Wi-Fi", "Not detected"), name)
        self.assertEqual(results["osu Audio"]["section"], "stable (pid 1000)")
        text = json.dumps({**results})
        for about_lazer in ("lazer", "launcher", "--live", "JIT VSync works"):
            self.assertNotIn(about_lazer, text)
        # With both, it is about lazer.
        both = self.results({**OSU, **process(900, "osu!.exe")})
        self.assertEqual(both["osu Audio"]["section"], "lazer (pid 1000)")

    def test_packages_of_the_game(self):
        def section(*processes):
            files = dict(SYSTEM)
            for pid, name, command, threads in processes:
                files.update({f"/proc/{pid}/comm": name, f"/proc/{pid}/cmdline": command})
                files.update({f"/proc/{pid}/task/{pid + n}/comm": name for n in range(threads)})
            sections = {result["section"] for result in self.results(files).values()}
            return next((name for name in sections if "(pid" in name), "")

        # The commands are the ones of the real packages.
        for name, command, game in (
            ("osu!", "osu!\0", "lazer"),  # the AppImage
            ("osu!", "/app/bin/osu!\0", "lazer"),  # Flatpak
            ("dotnet", "dotnet\0/opt/osu-lazer/osu!.dll\0", "lazer"),  # osu-lazer of the AUR
            ("osu!.exe", "Z:\\home\\n\\osu!.exe\0-go\0\0", "stable"),  # osu-winello
            ("Main", "Z:\\home\\n\\osu!.exe\0\0", "stable"),  # if the game names its main thread
            ("dotnet", "dotnet\0/opt/other/other.dll\0", ""),
            ("osu.AppImage", "./osu.AppImage\0", ""),
            ("bash", "bash\0/usr/bin/osu-wine\0osu!.exe\0", ""),
        ):
            self.assertEqual(section((5, name, command, 1)), game and f"{game} (pid 5)", command)
        exe = "osu!.exe\0"
        several = (20, "osu!.exe", exe, 3), (100, "osu!.exe", exe, 9), (300, "osu!.exe", exe, 1)
        self.assertEqual(section(*several), "stable (pid 100)")
        script = (400, "osu!", "/bin/sh\0/usr/bin/osu!\0", 1)
        self.assertEqual(section(*several, script, (401, "osu!", "osu!\0", 2)), "lazer (pid 401)")

    def test_game_line(self):
        def game(files, env=None):
            return self.results({**OSU, **files}, env)["Game"]["detail"]

        self.assertEqual(game({}), "lazer")
        both = "osu 1a2b3c4d5e, osu-framework 6f7a8b9c0d"
        build = {f"{PID}/environ": f"HOME=/home/player\0OSU_PERF_BUILD={both}\0"}
        self.assertEqual(game(build), f"lazer [+log, +perf] ({both})")
        log = {
            "/home/player/.local/share/osu/logs/170.runtime.log": "Running osu 2026.1223.1-lazer on .NET 10.0\n"
            "GL Version:    4.6 (Core Profile) Mesa 26.2.1\nGL Renderer:    AMD Radeon Graphics (radeonsi, x)\n"
        }
        home = {f"{PID}/environ": "HOME=/home/player\0"}
        self.assertEqual(game({**home, **log}), "lazer (2026.1223.1-lazer), OpenGL")
        self.assertEqual(self.results({**OSU, **home, **log})["GPU"]["detail"], "AMD Radeon Graphics (Mesa 26.2.1)")
        path = "/home/player/.local/share/osu/logs/170.runtime.log"
        mode = "[verbose]: Updated display mode to {} resolution: {}, 32bpp\n"
        for modes, text in (
            ([("desktop", "1920x1080@60")], "on a screen with 1920x1080 at 60 Hz"),
            ([("desktop", "1920x1080@60"), ("fullscreen", "2560x1440@179.981")], "on a screen with 2560x1440 at 180 Hz"),
            ([("desktop", "1920x1080@143,97")], "on a screen with 1920x1080 at 144 Hz"),
            ([("desktop", "1920x1080@0")], "on a screen with 1920x1080"),
        ):
            moved = {path: log[path] + "".join(mode.format(*one) for one in modes)}
            self.assertEqual(game({**home, **moved}), f"lazer (2026.1223.1-lazer), OpenGL, {text}")
        for folder, text in (
            ("osu-lazer-2026.1223.1", "lazer (osu-lazer-2026.1223.1)"),
            ("osu-lazer-2026.1223.1-frame-log", "lazer (osu-lazer-2026.1223.1-frame-log)"),
        ):
            exe = {f"{PID}/exe": ("socket", f"/nix/store/{'a' * 32}-{folder}/lib/osu!")}
            self.assertEqual(game(exe), text)
        self.assertEqual(game({**build, **exe}), f"lazer [+log] ({both})")
        self.assertEqual(game(process(1000, "osu!.exe")), "stable")

    def test_overview(self):
        files = {
            **SYSTEM,
            "/proc/cpuinfo": "processor\t: 0\nmodel name\t: AMD Ryzen 9 9950X 16-Core Processor\n",
            "/etc/os-release": 'NAME=x\nPRETTY_NAME="NixOS 26.11 (Zokor)"\n',
            "/proc/sys/kernel/osrelease": "7.3.8\n",
            "/sys/bus/pci/devices/0000:74:00.0/vendor": "0x1002\n",
            "/sys/class/drm/card0/device": ("link", "/sys/bus/pci/devices/0000:74:00.0"),
            "/sys/class/drm/card0-HDMI-A-1/enabled": "enabled\n",
        }
        results = self.results(files, {"XDG_CURRENT_DESKTOP": "KDE"})
        facts = {name: result["detail"] for name, result in results.items() if result["status"] == "fact"}
        self.assertEqual(
            facts,
            {
                "CPU": "AMD Ryzen 9 9950X, 4 threads",
                "GPU": "AMD (0000:74:00.0)",
                "Screen": "monitor (HDMI-A-1)",
                "System": "NixOS 26.11 (Zokor), Linux 7.3.8, KDE",
            },
        )

        # Two on one GPU, one on another, one that is off, and one that was unplugged.
        several = {
            **files,
            "/sys/class/drm/card0-eDP-1/enabled": "enabled\n",
            "/sys/class/drm/card0-DP-2/enabled": "disabled\n",
            "/sys/class/drm/card1/device": ("link", "/sys/bus/pci/devices/0000:01:00.0"),
            "/sys/bus/pci/devices/0000:01:00.0/vendor": "0x10de\n",
            "/run/udev/data/+pci:0000:74:00.0": "I:1\nE:ID_VENDOR_FROM_DATABASE=Advanced Micro Devices, Inc. [AMD/ATI]\n"
            "E:ID_MODEL_FROM_DATABASE=Granite Ridge [Radeon 610M]\nV:1\n",
            "/proc/driver/nvidia/gpus/0000:01:00.0/information": "Model: \t\t NVIDIA GeForce RTX 5050\nIRQ:   \t\t 1\n",
            "/sys/class/drm/card1-DP-3/enabled": "enabled\n",
            "/sys/class/drm/card1-DP-3/status": "connected\n",
            "/sys/class/drm/card1-DP-4/enabled": "enabled\n",
            "/sys/class/drm/card1-DP-4/status": "disconnected\n",
        }
        with tempfile.TemporaryDirectory() as directory:
            directory = os.path.realpath(directory)
            write(directory, several)
            with mock.patch.object(doctor, "ROOT", f"{directory}/root"):
                lines = list(doctor.overview(doctor.Facts()))
        self.assertIn(("Screen", "monitor (HDMI-A-1), built-in (eDP-1), monitor (DP-3)"), lines)
        self.assertIn(("GPU", "AMD Radeon 610M (0000:74:00.0), NVIDIA GeForce RTX 5050 (0000:01:00.0)"), lines)

        def marked(*windows, game=OSU):
            answers = {
                "Version": "26.04",
                "Outputs": {"DP-3": {}},
                "Windows": [{"id": 1, "app_id": "foot", "pid": 7, "workspace_id": 2}, *windows],
                "Workspaces": [{"id": 1, "output": "HDMI-A-1"}, {"id": 2, "output": "eDP-1"}, {"id": 3, "output": "DP-3"}],
            }
            with tempfile.TemporaryDirectory() as directory:
                directory = os.path.realpath(directory)
                log = "Updated display mode to desktop resolution: 1920x1080@60, x\n"
                home = {f"{PID}/environ": "HOME=/home/player\0", "/home/player/.local/share/osu/logs/1.runtime.log": log}
                write(directory, {**game, **home, **several})
                with (
                    mock.patch.object(doctor, "ROOT", f"{directory}/root"),
                    mock.patch.object(doctor, "ask_niri", side_effect=answers.get),
                ):
                    lines = list(doctor.overview(doctor.Facts()))
            self.assertFalse([text for name, text in lines if "on a screen with" in text])
            return re.findall(r"(\S+), shows (\w+)\)", dict(lines)["Screen"].replace("(", ""))

        self.assertEqual(marked(), [])
        lazer = {"id": 2, "app_id": "x", "pid": 1000, "workspace_id": 3}
        self.assertEqual(marked(lazer), [("DP-3", "lazer")])
        self.assertEqual(marked({**lazer, "workspace_id": None}), [])
        xwayland = {"id": 2, "app_id": "osu!.exe", "pid": 50, "workspace_id": 1}
        stable = {**OSU, **process(1000, "osu!.exe")}
        self.assertEqual(marked(xwayland, game=stable), [("HDMI-A-1", "stable")])
        self.assertEqual(marked({**xwayland, "app_id": None}), [])
        several = {path: text for path, text in several.items() if "HDMI" not in path and "eDP" not in path}
        self.assertEqual(marked(lazer), [])

        mode = {"width": 1920, "height": 1080, "refresh_rate": 179981}
        output = {"modes": [{}, mode], "current_mode": 1, "vrr_supported": True}
        outputs = json.dumps({"Ok": {"Outputs": {"HDMI-A-1": output}}})

        def niri(version, found_by_itself=False):
            with tempfile.TemporaryDirectory() as directory, socket.socket(socket.AF_UNIX) as server:
                server.bind(f"{directory}/niri")
                server.listen()
                server.settimeout(5)
                answers = {'"Version"\n': version, '"Outputs"\n': outputs}

                def serve():
                    with contextlib.suppress(OSError):
                        while True:
                            connection = server.accept()[0]
                            with connection, connection.makefile("rw") as lines:
                                request = lines.readline()
                                if not request:
                                    return
                                lines.write(answers[request])

                thread = threading.Thread(target=serve)
                thread.start()
                env, more = {"NIRI_SOCKET": f"{directory}/niri"}, {}
                if found_by_itself:
                    env = {"NIRI_SOCKET": "/nowhere"}
                    more = {f"/run/user/{os.getuid()}/niri.wayland-1.9.sock": ("socket", f"{directory}/niri")}
                results = self.results({**files, **more}, env)
                with socket.socket(socket.AF_UNIX) as stop:
                    stop.connect(f"{directory}/niri")
                thread.join()
            return results["Screen"]["detail"], results["System"]["detail"]

        good = '{"Ok":{"Version":"26.04 (1a2b3c4)"}}\n'
        for found_by_itself in (False, True):
            self.assertEqual(
                niri(good, found_by_itself),
                (
                    "monitor (HDMI-A-1, 1920x1080 at 180 Hz, VRR supported)",
                    "NixOS 26.11 (Zokor), Linux 7.3.8, niri 26.04 (1a2b3c4)",
                ),
            )
        outputs = outputs.replace("true", "false")
        self.assertTrue(niri(good)[0].endswith("180 Hz, VRR not supported)"))
        for answer in ('{"Err":"no"}\n', "", "x\n"):
            self.assertEqual(niri(answer), ("monitor (HDMI-A-1)", "NixOS 26.11 (Zokor), Linux 7.3.8"))

    def test_vrr_range(self):
        def edid(*entries):
            entries = b"".join(bytes([kind << 5 | len(data)]) + data for kind, data in entries)
            return bytes(128) + (bytes([2, 3, 4 + len(entries), 0]) + entries).ljust(128, b"\0")

        freesync = 3, bytes([0x1A, 0, 0, 2, 0, 48, 180, 0])
        forum = bytes([1, 0, 0, 0, 0, 40 | 0x40, 0x10])  # 40 to 272 Hz
        hdmi, extended = (3, b"\xd8\x5d\xc4" + forum), (7, b"\x79\0\0" + forum)
        other = 2, bytes([16, 31, 4])
        for entries, expected in (
            ([], None),
            ([other], None),
            ([other, freesync], (48, 180)),
            ([hdmi], (40, 272)),
            ([extended], (40, 272)),
            ([hdmi, freesync], (48, 180)),
            ([(3, hdmi[1][:-1] + b"\0")], (40, 256)),
            ([(3, b"\xd8\x5d\xc4" + bytes([1, 0, 0, 0, 0, 48, 0]))], (48, 0)),
            ([(3, hdmi[1][:7])], None),
            ([(3, bytes([0x1A, 0, 0, 2, 0, 0, 0, 0]))], None),
        ):
            self.assertEqual(doctor.vrr_range(edid(*entries)), expected, entries)
        good = edid(other, freesync)
        for size in range(256):
            self.assertIsNone(doctor.vrr_range(good[:size]))
        for at in range(128, 256):  # broken lengths
            doctor.vrr_range(good[:at] + b"\xff" + good[at + 1 :])

        connector = "/sys/class/drm/card0-HDMI-A-1"
        files = {
            **SYSTEM,
            "/sys/bus/pci/devices/0000:74:00.0/vendor": "0x1002\n",
            "/sys/class/drm/card0/device": ("link", "/sys/bus/pci/devices/0000:74:00.0"),
            f"{connector}/enabled": "enabled\n",
            f"{connector}/edid": good,
        }
        self.assertEqual(
            self.results(files)["Screen"]["detail"], "monitor (HDMI-A-1, supports VRR from 48 to 180 Hz)"
        )
        no_highest = edid((3, b"\xd8\x5d\xc4" + bytes([1, 0, 0, 0, 0, 48, 0])))
        result = self.results({**files, f"{connector}/edid": no_highest})["Screen"]["detail"]
        self.assertEqual(result, "monitor (HDMI-A-1, supports VRR from 48 Hz)")
        for supported, text in ((True, "supports VRR from 48 to 180 Hz"), (False, "VRR not supported")):
            output = {"modes": [{"width": 1, "height": 2, "refresh_rate": 180000}], "current_mode": 0}
            answers = {"Version": "26.04", "Outputs": {"HDMI-A-1": {**output, "vrr_supported": supported}}}
            with mock.patch.object(doctor, "ask_niri", side_effect=answers.get):
                result = self.results(files)["Screen"]["detail"]
            self.assertEqual(result, f"monitor (HDMI-A-1, 1x2 at 180 Hz, {text})")

    def test_screens_over_wayland(self):
        def event(target, opcode, arguments):
            return struct.pack("=IHH", target, opcode, 8 + len(arguments)) + arguments

        def string(text):
            data = text.encode() + b"\0"
            return struct.pack("=I", len(data)) + data.ljust((len(data) + 3) & ~3, b"\0")

        def compositor(version, outputs, error=b""):
            """What the doctor gets from one with these outputs: {port: [(flags, width, height, mHz)]}."""
            bound = []

            def serve():
                with contextlib.suppress(OSError), server.accept()[0] as connection, connection.makefile("rb") as lines:
                    while True:
                        header = lines.read(8)
                        if len(header) < 8:
                            return
                        target, opcode, size = struct.unpack("=IHH", header)
                        arguments = lines.read(size - 8)
                        if (target, opcode) == (1, 1):
                            answer = event(2, 0, struct.pack("=I", 90) + string("wl_seat") + struct.pack("=I", 7))
                            for name in range(len(outputs)):
                                answer += event(
                                    2, 0, struct.pack("=I", name) + string("wl_output") + struct.pack("=I", version)
                                )
                        elif (target, opcode) == (2, 0):
                            name, size = struct.unpack_from("=II", arguments)
                            self.assertEqual(arguments[8 : 8 + size], b"wl_output\0")
                            got, new = struct.unpack_from("=II", arguments, 20)
                            self.assertEqual(new, 4 + len(bound))
                            self.assertEqual(got, min(4, version))
                            bound.append(new)
                            port, modes = list(outputs.items())[name]
                            answer = b"".join(event(new, 1, struct.pack("=Iiii", *mode)) for mode in modes)
                            answer += event(new, 4, string(port)) if got >= 4 else b""
                        else:
                            answer = error or event(struct.unpack("=I", arguments)[0], 0, bytes(4))
                        # In pieces, as a socket can give them.
                        for at in range(0, len(answer), 7):
                            connection.sendall(answer[at : at + 7])

            with tempfile.TemporaryDirectory() as directory, socket.socket(socket.AF_UNIX) as server:
                server.bind(f"{directory}/wayland-5")
                server.listen()
                server.settimeout(5)
                thread = threading.Thread(target=serve)
                thread.start()
                with mock.patch.dict(os.environ, {"XDG_RUNTIME_DIR": directory}):
                    modes = doctor.wayland_modes("wayland-5")
                thread.join()
            self.assertEqual(len(bound), 0 if error and not outputs else len(outputs))
            return modes

        both = {"HDMI-A-1": [(2, 640, 480, 60000), (1, 1920, 1080, 179981)], "DP-3": [(3, 2560, 1440, 0)]}
        self.assertEqual(compositor(4, both), {"HDMI-A-1": (1920, 1080, 179981), "DP-3": (2560, 1440, 0)})
        self.assertEqual(compositor(3, {"HDMI-A-1": both["HDMI-A-1"]}), {"": (1920, 1080, 179981)})
        self.assertEqual(compositor(4, {}), {})
        self.assertEqual(compositor(4, {}, event(1, 0, bytes(8) + string("no"))), {})
        self.assertEqual(doctor.wayland_modes("/nowhere"), {})

        screen = {
            **SYSTEM,
            "/sys/bus/pci/devices/0000:74:00.0/vendor": "0x1002\n",
            "/sys/class/drm/card0/device": ("link", "/sys/bus/pci/devices/0000:74:00.0"),
            "/sys/class/drm/card0-HDMI-A-1/enabled": "enabled\n",
        }
        for port in ("HDMI-A-1", ""):
            with mock.patch.object(doctor, "wayland_modes", return_value={port: (1920, 1080, 179981)}):
                result = self.results(screen, {"WAYLAND_DISPLAY": "wayland-5"})["Screen"]["detail"]
            self.assertEqual(result, "monitor (HDMI-A-1, 1920x1080 at 180 Hz)")

    def test_settings(self):
        text = "update rate 450 Hz, sound 48000 Hz, period 48 frames, buffer 96 frames"
        self.assertEqual(self.check(OSU, "osu Settings", "ok")["detail"], text)
        pacing = "OSU_FRAMEWORK_FRAME_PACING=1\0OSU_FRAMEWORK_LATE_CURSOR=0\0OSU_FRAMEWORK_FRAME_LOG=/home/player/x\0"
        result = self.check({**OSU, f"{PID}/environ": pacing}, "osu Settings", "ok")
        self.assertEqual(result["detail"], "JIT VSync on, late cursor off, frame log on")
        self.check({**OSU, f"{PID}/environ": "HOME=/x\0"}, "osu Settings", "ok", "none of the launcher's")
        self.check({**OSU, f"{PID}/environ": ""}, "osu Settings", "info", "another user")

    def test_threads(self):
        result = self.check(OSU, "osu Game threads", "ok", "BASS    2× nice 0, slice 0.50 ms")
        self.assertNotIn("Finalizer", result["detail"])
        update = thread(1003, "Update (GameThr", slice_ns=2800000)
        self.check({**OSU, **update}, "osu Game threads", "info", "Update kept the default slice")
        stock = {}
        for tid, name in enumerate(["osu!", "Update (GameThr", "Draw (GameThrea", "Audio (GameThre"], 1000):
            stock.update(thread(tid if tid == 1000 else tid + 2, name, slice_ns=2800000))
        bass = {
            **thread(1006, "Audio (GameThre", slice_ns=2800000),
            **thread(1007, "Audio (GameThre", slice_ns=2800000),
        }
        self.check({**OSU, **stock, **bass}, "osu Game threads", "ok", "slice 2.80 ms")

    def test_thread_priorities(self):
        self.check(
            {**OSU, **thread(1000, "osu!", nice=-10)}, "osu Game threads", "info", "Update Draw Audio did not get"
        )
        files = {**OSU, **thread(1003, "Update (GameThr", policy=1, priority=5), **thread(1009, "x y) z", nice=5)}
        self.check(files, "osu Game threads", "ok", "Update  FIFO 5 (real-time)", "others  x y) z: nice 5")

    def test_single_threaded(self):
        files = {
            path: text
            for path, text in OSU.items()
            if not path.startswith(tuple(f"{PID}/task/100{n}" for n in "34567"))
        }
        self.check(files, "osu Game threads", "info", "only the main thread")

    def test_cpu_cores(self):
        self.check(OSU, "osu CPU cores", "ok", "all 4 CPUs")
        self.check({**OSU, **thread(1004, "Draw (GameThrea", cpus="1,3-9")}, "osu CPU cores", "warn", "Draw    2 of 4")
        pinned = {}
        for tid, name in ((1000, "osu!"), (1003, "Update (GameThr"), (1004, "Draw (GameThrea")):
            pinned.update(thread(tid, name, cpus="0-7"))
        x3d = {f"{CPU}/online": "0-15", f"{CPU}/cpu0/cache/index3/size": "98304K"}
        gamemode = {f"{PID}/maps": "/lib/libgamemodeauto.so.0"}
        files = {**OSU, **pinned, **x3d, **gamemode}
        self.check(files, "osu CPU cores", "info", "only 8 of 16 CPUs: 0-7", "on purpose", "gamemode's pin_cores")

    def test_gpu(self):
        inner, other = "0000:05:00.0", "0000:01:00.0"

        def card(number, device, vendor, enabled):
            return {
                f"/sys/bus/pci/devices/{device}/vendor": f"{vendor}\n",
                f"/sys/class/drm/card{number}/device": ("link", f"/sys/bus/pci/devices/{device}"),
                f"/sys/class/drm/card{number}-DP-{number}/enabled": f"{enabled}\n",
            }

        def opened(fd, file, device="", client=0, engine=""):
            info = f"pos:\t0\ndrm-pdev:\t{device}\ndrm-client-id:\t{client}\n{engine}\n" if device else "pos:\t0\n"
            return {f"{PID}/fd/{fd}": ("link", file), f"{PID}/fdinfo/{fd}": info}

        one = {**OSU, **card(1, inner, "0x1002", "enabled")}
        two = {**one, **card(0, other, "0x10de", "disabled")}
        engine = "drm-engine-capacity-gfx:\t9\ndrm-engine-gfx:\t{} ns"
        busy = opened(20, "/dev/dri/renderD128", inner, 7, engine.format(300))
        self.assertNotIn("osu GPU", self.results({**one, **busy}))
        self.check(two, "osu GPU", "info", "does not tell")
        self.assertNotIn("osu GPU", self.results({**two, **busy}))
        for renderer, name in (
            ("AMD Radeon Graphics (radeonsi, raphael_mendocino, ACO, DRM 3.64, 7.3.8)", "AMD Radeon Graphics"),
            ("Mesa Intel(R) UHD Graphics 770 (ADL-S GT1)", "Intel(R) UHD Graphics 770"),
            ("NVIDIA GeForce RTX 5050/PCIe/SSE2", "NVIDIA GeForce RTX 5050"),
        ):
            log = {
                f"{PID}/environ": "HOME=/home/player\0",
                "/home/player/.local/share/osu/logs/170.runtime.log": f"[verbose]: GL Renderer:    {renderer}\n",
            }
            self.assertEqual(self.results({**two, **busy, **log})["GPU"]["detail"], f"{name} ({inner})")
            names = {f"/run/udev/data/+pci:{inner}": "E:ID_MODEL_FROM_DATABASE=Granite Ridge [Radeon 610M]\n"}
            name = "AMD Radeon 610M" if name == "AMD Radeon Graphics" else name
            self.assertEqual(self.results({**two, **busy, **log, **names})["GPU"]["detail"], f"{name} ({inner})")

        # The two files of one client on the inner GPU count once.
        same = opened(21, "/dev/dri/renderD128", inner, 7, engine.format(300))
        away = opened(22, "/dev/dri/renderD129", other, 8, engine.format(500))
        result = self.check({**two, **busy, **same, **away}, "osu GPU", "warn", "another GPU (0000:01:00.0)")
        self.assertNotIn("(it has", result["hint"])
        self.assertIn("plug the monitor", result["hint"])
        laptop = {path.replace("card1-DP-1", "card1-eDP-1"): text for path, text in two.items()}
        self.check({**laptop, **away}, "osu GPU", "warn", "in the BIOS")
        self.assertEqual(self.results(laptop)["Screen"]["detail"], "built-in (eDP-1)")

        serial, model = b"\0\0\0\xff\0SECRET123\n   ", b"\0\0\0\xfc\0DELL U2720Q\n "
        edid = {"/sys/class/drm/card1-DP-1/edid": b"\0\xff\xff".ljust(54, b"\x80") + serial + model + bytes(38)}
        self.assertEqual(self.results({**two, **edid})["Screen"]["detail"], "DELL U2720Q (DP-1)")
        prime = {f"{PID}/environ": "DRI_PRIME=1\0"}
        self.check({**two, **away, **prime}, "osu GPU", "warn", "(it has DRI_PRIME)")
        both = card(0, other, "0x10de", "enabled")
        self.assertNotIn("osu GPU", self.results({**two, **both, **away}))

        nvidia = opened(23, "/dev/nvidia0")
        mesa = "/usr/share/glvnd/egl_vendor.d/50_mesa.json"
        self.check({**two, **nvidia, mesa: "{}"}, "osu GPU", "warn", f"FILENAMES={mesa}")
        cycles = "drm-cycles-rcs:\t900\ndrm-total-cycles-rcs:\t99999999"
        self.check({**two, **opened(24, "/dev/dri/renderD129", other, 9, cycles)}, "osu GPU", "warn")

    def test_nvidia_statistics(self):
        name, device = "osu NVIDIA statistics", "0000:01:00.0"
        nvidia = {
            **OSU,
            f"/sys/bus/pci/devices/{device}/vendor": "0x10de\n",
            "/sys/class/drm/card0/device": ("link", f"/sys/bus/pci/devices/{device}"),
            f"{PID}/fd/23": ("link", "/dev/nvidia0"),
            f"{PID}/maps": "7f00 r-xp /lib/libnvidia-eglcore.so.620.85.02\n",
        }
        self.assertNotIn(name, self.results(OSU))
        self.check(nvidia, name, "info", "__GL_4718a5=0")
        self.check({**nvidia, f"{PID}/environ": "__GL_4718a5=0\0"}, name, "ok", "off")
        self.assertNotIn(name, self.results({**nvidia, f"{PID}/environ": ""}))
        vulkan = {f"{PID}/maps": nvidia[f"{PID}/maps"] + "7f01 r-xp /lib/libvulkan.so.1\n"}
        self.assertNotIn(name, self.results({**nvidia, **vulkan}))
        # Its driver is loaded, but the other GPU draws.
        amd = {
            f"{PID}/fd/20": ("link", "/dev/dri/renderD128"),
            f"{PID}/fdinfo/20": "drm-pdev:\t0000:0f:00.0\ndrm-client-id:\t7\ndrm-engine-gfx:\t300 ns\n",
            "/sys/bus/pci/devices/0000:0f:00.0/vendor": "0x1002\n",
        }
        self.assertNotIn(name, self.results({**nvidia, **amd}))

    def test_drawn_by_the_cpu(self):
        def log(renderer, folder="/home/player/.local/share/osu"):
            text = f"[verbose]: GL Initialized\n[verbose]: GL Renderer:                {renderer}\n"
            return {f"{folder}/logs/170.runtime.log": text}

        home = {**OSU, f"{PID}/environ": "HOME=/home/player\0"}
        llvmpipe = "llvmpipe (LLVM 21.1.8, 256 bits)"
        result = self.check({**home, **log(llvmpipe)}, "osu GPU", "warn", llvmpipe)
        self.assertNotIn("without", result["hint"])
        self.assertNotIn("osu GPU", self.results({**home, **log("NVIDIA GeForce RTX 5050/PCIe/SSE2")}))
        # The log of an earlier start.
        self.assertNotIn("osu GPU", self.results({**home, **log(llvmpipe), "/proc/stat": "btime 99999999999\n"}))
        # Lazer may have run too, but its log tells nothing about stable.
        stable = process(1000, "osu!.exe")
        self.assertNotIn("osu GPU", self.results({**home, **log(llvmpipe), **stable}))
        # A driver picked with a variable, and a data folder which was moved in lazer.
        picked = {f"{PID}/environ": "HOME=/home/player\0__EGL_VENDOR_LIBRARY_FILENAMES=/mesa.json\0"}
        self.check({**home, **picked, **log(llvmpipe)}, "osu GPU", "warn", "without __EGL_VENDOR_LIBRARY_FILENAMES")
        moved = {"/home/player/.local/share/osu/storage.ini": "FullPath = /games/osu\n"}
        self.check({**home, **moved, **log(llvmpipe, "/games/osu")}, "osu GPU", "warn", llvmpipe)

    def test_audio(self):
        self.check(OSU, "osu Audio", "info", "sound server")
        self.check({**OSU, **PLAYING}, "osu Audio", "ok", "period 48 frames (1.00 ms), buffer 96 frames (2.00 ms)")
        closed = {"/proc/asound/card1/pcm0p/sub0/hw_params": "closed\n"}
        self.check({**OSU, **PLAYING, **closed}, "osu Audio", "info", "not playing")
        asked = {f"{PID}/environ": "ALSAFORCE_PERIOD=32\0"}
        self.check({**OSU, **PLAYING, **asked}, "osu Audio", "warn", "ALSAFORCE_PERIOD=32, the card got 48")
        pci = "/sys/class/sound/card1/device"
        amd = {f"{pci}/vendor": "0x1022\n", f"{pci}/device": "0x15e3\n"}
        tight = {
            "/proc/asound/card1/pcm0p/sub0/hw_params": "rate: 44100 (44100/1)\nperiod_size: 32\nbuffer_size: 64\n",
            f"{PID}/environ": "",
        }
        self.check({**OSU, **PLAYING, **amd}, "osu Audio", "ok")
        self.check({**OSU, **PLAYING, **tight}, "osu Audio", "ok")
        self.check({**OSU, **PLAYING, **amd, **tight}, "osu Audio", "warn", "reads 32 frames ahead, and only 32")
        dac = {**usb("1-4", "12", "DAC"), **sound_card("1-4")}
        self.check({**OSU, **PLAYING, **dac}, "osu Audio", "ok", "DAC, USB 12 Mbit/s", "at 12 Mbit/s the card gets")

    def test_display_names(self):
        state = (
            "plane[35]: plane-1\n\tcrtc=crtc-1\n"
            "crtc[60]: crtc-0\n\tenable=0\ncrtc[63]: crtc-1\n\tenable=1\n"
            "connector[90]: DP-1\n\tcrtc=crtc-1\nconnector[95]: HDMI-A-1\n\tcrtc=(null)\n"
        )
        with tempfile.TemporaryDirectory() as directory:
            # Card 128 is the render node of card 1, with the same state.
            files = {f"/sys/kernel/debug/dri/{card}/state": state for card in (1, 128)}
            write(directory, {**files, "/sys/class/drm/card1/dev": "226:1"})
            with mock.patch.object(doctor, "ROOT", f"{directory}/root"):
                self.assertEqual(doctor.display_names(), ['\t@name[(int64)65] = "DP-1";'])

    def test_wifi(self):
        def card(driver):
            return {
                **SYSTEM,
                f"/sys/bus/pci/drivers/{driver}/x": "",
                "/sys/class/net/wlan0/device/driver": ("link", f"/sys/bus/pci/drivers/{driver}"),
                "/sys/class/net/wlan0/ifindex": "3",
            }

        files = card("rtw88_8822ce")
        with mock.patch.object(doctor, "wifi_power_saving", return_value=True) as saving:
            self.check(files, "Wi-Fi", "warn", "wlan0 sleeps", "iw dev wlan0 set power_save off")
            saving.assert_called_with(3)
            awake = {"/sys/module/rtw88_core/parameters/disable_lps_deep": "Y"}
            self.check({**files, **awake}, "Wi-Fi", "ok")
            for driver in ("iwlwifi", "rtw88_8723de", "rtw88_8822cu"):
                self.assertNotIn("Wi-Fi", self.results(card(driver)))
        with mock.patch.object(doctor, "wifi_power_saving", return_value=False):
            self.check(files, "Wi-Fi", "ok", "wlan0 (rtw88_8822ce)")
        with mock.patch.object(doctor, "wifi_power_saving", return_value=None):
            self.assertNotIn("Wi-Fi", self.results(files))

    def test_name_cut_in_a_letter(self):
        name = "Größenwahn".encode()[:3]
        files = {**OSU, **thread(1009, "x", nice=5), f"{PID}/task/1009/comm": name}
        with tempfile.TemporaryFile("w+", encoding="utf-8", errors="replace") as file:
            print(self.check(files, "osu Game threads", "ok")["detail"], file=file)
            file.seek(0)
            self.assertIn("Gr?: nice 5", file.read())


if __name__ == "__main__":
    spec = importlib.util.spec_from_file_location("doctor", sys.argv.pop(1))
    doctor = sys.modules["doctor"] = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(doctor)
    unittest.main()
