"""Tests the checks of the doctor on made-up systems.

Run it with `nix flake check`, or alone with `python3 tests/doctor.py doctor/doctor.py`.
"""

import gzip
import importlib.util
import io
import json
import os
import socket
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
    "/proc/self/timerslack_ns": "50000",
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
        self.check({}, "Not running", "info")

    def test_old_kernel(self):
        self.check({**SYSTEM, "/proc/sys/kernel/osrelease": "6.8.0-45-generic"}, "Kernel", "warn", "before 6.12")
        self.check({**SYSTEM, "/proc/sys/kernel/osrelease": "7.0-rc1"}, "Kernel", "ok")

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
        self.check({**SYSTEM, "/proc/self/timerslack_ns": "1000"}, "Timer slack", "ok")

    def test_hpet(self):
        files = {"/sys/devices/system/clocksource/clocksource0/current_clocksource": "hpet"}
        self.check({**SYSTEM, **files}, "Clock source", "warn", "hpet: each clock read")

    def test_cpu_clocks(self):
        self.check({**SYSTEM, **cpufreq("acpi-cpufreq", "powersave")}, "CPU clocks", "warn", "lowest clock")
        self.check({**SYSTEM, **cpufreq("intel_pstate", "powersave", "balance_power")}, "CPU clocks", "warn", "slowly")
        self.check({**SYSTEM, **cpufreq("intel_pstate", "powersave", "performance")}, "CPU clocks", "info", "itself")
        self.check(
            {**SYSTEM, **cpufreq("acpi-cpufreq", "schedutil")}, "CPU clocks", "info", "Check again while the game runs"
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
        self.check({**OSU, f"{PID}/maps": "/lib/libgamemodeauto.so.0"}, "osu Gamemode", "ok")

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
        self.check({**SYSTEM, **process(50, "rtkit-daemon")}, "Priority limits", "info", "rtkit runs")

    def test_niri(self):
        client = {**process(40, "niri"), "/proc/40/cmdline": "niri\0msg\0event-stream\0"}
        niri = {**process(60, "niri"), "/proc/60/cmdline": "/bin/niri\0--session\0"}
        nested = {**process(70, ".niri-wrapped", policy=2, priority=5), "/proc/70/cmdline": "niri\0"}
        self.assertNotIn("niri priority", self.results({**SYSTEM, **client}))
        self.check({**SYSTEM, **client, **niri, **nested}, "niri priority", "info", "-p 5 60 ")
        env = {"NIRI_SOCKET": "/run/user/1000/niri.wayland-1.70.sock"}
        self.check({**SYSTEM, **client, **niri, **nested}, "niri priority", "ok", env=env)

    def test_session(self):
        self.check(SYSTEM, "Session", "ok", env={"WAYLAND_DISPLAY": "wayland-1"})
        env = {"WAYLAND_DISPLAY": "wayland-1", "SDL_VIDEODRIVER": "x11,wayland"}
        self.check(SYSTEM, "Session", "warn", "unset SDL_VIDEODRIVER", env=env)
        self.check(SYSTEM, "Session", "ok", env={**env, "SDL_VIDEO_DRIVER": "wayland"})
        self.check(SYSTEM, "Session", "info", "SSH", env={"SSH_CONNECTION": "x"})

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
        self.check(files, "USB audio", "warn", "1 sound card, at full speed", "! DAC: 12 Mbit/s (1 ms packets)")
        self.check({**files, f"{USB}/1-4/speed": "480"}, "USB audio", "ok", "✓ DAC: 480 Mbit/s")

    def test_stable(self):
        process_of_stable = {**process(1000, "osu!.exe"), **thread(1000, "osu!.exe")}
        stable = {**OSU, **GAMEMODE, **cpufreq("amd-pstate-epp", "powersave", "power"), **process_of_stable}
        results = self.results(stable, {"WAYLAND_DISPLAY": "wayland-1", "OSU_PERF_FLAKE": "x"})
        for name in ("osu Variables", "osu Game threads", "Session"):
            self.assertNotIn(name, results)
        for name in ("osu CPU cores", "osu Audio", "osu Gamemode", "CPU clocks", "Wi-Fi", "Not running"):
            self.assertEqual(name in results, name not in ("Wi-Fi", "Not running"), name)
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

    def test_version(self):
        self.assertNotIn("osu Version", self.results(OSU))
        build = {f"{PID}/environ": "OSU_PERF_BUILD=osu 1a2b3c4d5e, osu-framework 6f7a8b9c0d\0"}
        self.check({**OSU, **build}, "osu Version", "ok", "osu 1a2b3c4d5e, osu-framework 6f7a8b9c0d")
        release = {f"{PID}/exe": ("link", f"/nix/store/{'a' * 32}-osu-lazer-2026.1223.1/bin/osu!")}
        self.check({**OSU, **release}, "osu Version", "ok", "osu-lazer-2026.1223.1")

    def test_niri_version(self):
        def version(answer):
            with tempfile.TemporaryDirectory() as directory, socket.socket(socket.AF_UNIX) as server:
                server.bind(f"{directory}/niri")
                server.listen()

                def serve():
                    connection = server.accept()[0]
                    with connection, connection.makefile("rw") as lines:
                        self.assertEqual(lines.readline(), '"Version"\n')
                        lines.write(answer)

                thread = threading.Thread(target=serve)
                thread.start()
                results = self.results(SYSTEM, {"NIRI_SOCKET": f"{directory}/niri"})
                thread.join()
            return results.get("niri version", {}).get("detail")

        self.assertEqual(version('{"Ok":{"Version":"26.04 (1a2b3c4)"}}\n'), "26.04 (1a2b3c4)")
        for answer in ('{"Err":"no"}\n', "", "x\n"):
            self.assertIsNone(version(answer))
        self.assertNotIn("niri version", self.results(SYSTEM, {"NIRI_SOCKET": "/nowhere"}))

    def test_variables(self):
        result = self.check(OSU, "osu Variables", "ok", "OSU_FRAMEWORK_MAXIMUM_FPS=450 ALSAFORCE_RATE=48000")
        self.assertNotIn("WAYLAND_DISPLAY", result["detail"])
        x11 = {f"{PID}/environ": "WAYLAND_DISPLAY=wayland-1\0SDL_VIDEODRIVER=x11\0"}
        self.check({**OSU, **x11}, "osu Variables", "info", "not on Wayland")
        self.check({**OSU, f"{PID}/environ": ""}, "osu Variables", "info", "another user")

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
        self.check({**OSU, **stock, **bass}, "osu Game threads", "info", "this build of lazer keeps the default slice")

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
        self.check({**two, **busy}, "osu GPU", "ok", inner)

        # The two files of one client on the inner GPU count once.
        same = opened(21, "/dev/dri/renderD128", inner, 7, engine.format(300))
        away = opened(22, "/dev/dri/renderD129", other, 8, engine.format(500))
        result = self.check({**two, **busy, **same, **away}, "osu GPU", "warn", "another GPU (0000:01:00.0)")
        self.assertNotIn("(it has", result["hint"])
        self.assertIn("plug the monitor", result["hint"])
        laptop = {path.replace("card1-DP-1", "card1-eDP-1"): text for path, text in two.items()}
        self.check({**laptop, **away}, "osu GPU", "warn", "in the BIOS")
        prime = {f"{PID}/environ": "DRI_PRIME=1\0"}
        self.check({**two, **away, **prime}, "osu GPU", "warn", "(it has DRI_PRIME)")
        both = card(0, other, "0x10de", "enabled")
        self.check({**two, **both, **away}, "osu GPU", "ok", other)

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
        self.check({**OSU, **PLAYING, **dac}, "osu Audio", "warn", "DAC, USB 12 Mbit/s", "at 12 Mbit/s the card gets")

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
