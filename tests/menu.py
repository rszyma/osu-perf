"""Tests the menu of the launcher with key presses in a virtual terminal.

nix, the sound cards and lazer are stand-ins. Run it with `nix flake check`, or one test with
`python3 tests/menu.py <osu-perf>/bin/osu-perf NAME`. -v prints what it saw.
"""

import fcntl
import multiprocessing
import json
import os
import pty
import re
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import threading
import time
import traceback

import pyte

KEYS = {
    "up": "\x1b[A", "down": "\x1b[B", "right": "\x1b[C", "left": "\x1b[D",
    "enter": "\r", "esc": "\x1b", "backspace": "\x7f", "quit": "\x11", "save": "\x13",
}  # fmt: skip
FRAME_END = b"\x1b[?2026l"
PINK = "ff87d7"
BLUE = "87d7ff"

ONE_DOWNLOAD = "this path will be fetched (271.7 MiB download, 900.0 MiB unpacked):\n  /nix/store/x-osu"
BUILDS = "these %d derivations will be built:\n"
OSU_BUILD = "  /nix/store/x-osu-lazer-2026.1223.1-source.drv\n"
SMALL_BUILD = "  /nix/store/x-wrapper.drv\n"
TWO_DOWNLOADS = (
    "these 2 paths will be fetched (1.4 GiB download, 3.0 GiB unpacked):\n  /nix/store/x-a\n  /nix/store/x-b"
)
CARDS = """ 8 [DX1            ]: USB-Audio - DX1
                      Topping DX1 at usb-0000:00:14.0-1, high speed
 9 [Fake           ]: HDA-Intel - Fake Audio
                      Fake Audio at 0x6000 irq 1
"""
PCMS = """09-00: ALC257 Analog : ALC257 Analog : playback 1 : capture 1
09-01: Mic : Mic : capture 1
08-00: USB Audio : USB Audio : playback 1
"""
# The helper for the sound card: "take" holds it.
CARD_TOOL = """case "$1" in
  rates) %s ;;
  take) echo "$$" >"$HOME/holder"; %s ;;
esac"""
RATES = "echo 44100 96000"
BUSY = "echo Device or resource busy >&2; exit 1"
TAKE = "echo taken; exec sleep 60"


class Launcher:
    kernel = "6.18.3"

    def __init__(self, osu="log+perf", rows=50, picks=None, nix="", card=RATES, take=TAKE, env=None, ini=None, gpus=None, args=(), noise=1):
        self.rows, self.nix, self.card, self.env, self.osu = rows, nix, card, env or {}, osu
        self.take, self.args, self.noise = take, args, noise
        self.home = tempfile.mkdtemp(prefix="osu-perf-test-")
        self.picks = self.home + "/.local/state/osu-perf-launcher/settings/"
        os.makedirs(self.picks)
        for name, value in (picks or {}).items():
            with open(self.picks + name, "w") as f:
                f.write(value + "\n")
        # The driver of each card, and whether its monitor is on.
        for i, (driver, enabled) in enumerate(gpus or ()):
            card, output = f"{self.home}/drm/card{i}", f"{self.home}/drm/card{i}-HDMI-A-{i + 1}"
            os.makedirs(f"{self.home}/drivers/{driver}", exist_ok=True)
            os.makedirs(card + "/device")
            os.makedirs(output)
            os.symlink(f"{self.home}/drivers/{driver}", card + "/device/driver")
            os.symlink(card, output + "/device")
            with open(output + "/enabled", "w") as f:
                f.write(("enabled" if enabled else "disabled") + "\n")
        if ini:
            os.makedirs(self.home + "/.local/share/osu")
            with open(self.home + "/.local/share/osu/framework.ini", "w") as f:
                f.write(ini)
        self.start()

    def script(self, name, text):
        os.makedirs(self.home + "/bin", exist_ok=True)
        path = f"{self.home}/bin/{name}"
        with open(path, "w") as f:
            f.write(f"#!{shutil.which('bash')}\n{text}\n")
        os.chmod(path, 0o755)

    def start(self):
        self.script("nix", f"cat >&2 <<'END'\n{self.nix}\nEND")
        self.script("osu-perf-card", CARD_TOOL % (self.card, self.take))
        for tool in ("pw-dump", "wpctl"):
            if not os.path.exists(f"{self.home}/bin/{tool}"):
                self.script(tool, "")
        os.makedirs(self.home + "/asound", exist_ok=True)
        for name, text in (("cards", CARDS), ("pcm", PCMS)):
            with open(f"{self.home}/asound/{name}", "w") as f:
                f.write(text)
        with open(f"{self.home}/osrelease", "w") as f:
            f.write(self.kernel)
        self.script("gamemoderun", 'exec "$@"')
        self.script("osu!", "env | grep ^ALSAFORCE_; echo OSU RAN")
        # A copy of the launcher which sees the stand-ins. It puts its own programs first in PATH.
        with open(LAUNCHER) as f:
            text = f.read()
        source = re.search(r"-I (/nix/store/\S+)", text)[1]
        code = self.home + "/launcher"
        os.makedirs(code, exist_ok=True)
        for name in os.listdir(source):
            if not name.endswith(".py"):
                continue
            with open(f"{source}/{name}") as f:
                module = f.read().replace("/sys/class/sound/", f"{self.home}/sound/")
            module = module.replace("/sys/class/drm/", f"{self.home}/drm/")
            module = module.replace("/proc/driver/", f"{self.home}/driver/")
            module = module.replace("/proc/sys/kernel/osrelease", f"{self.home}/osrelease")
            with open(f"{code}/{name}", "w") as f:
                f.write(module.replace("/proc/asound/", f"{self.home}/asound/"))
        text = text.replace(source, code).replace('export PATH="', f'export PATH="{self.home}/bin:', 1)
        text = re.sub("^export CARD_TOOL=.*", f"export CARD_TOOL={self.home}/bin/osu-perf-card", text, flags=re.M)
        prog = self.home + "/osu-perf"
        with open(prog, "w") as f:
            f.write(text)
        os.chmod(prog, 0o755)
        self.screen = pyte.Screen(130, self.rows)
        self.stream = pyte.ByteStream(self.screen)
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            env = {
                "HOME": self.home, "PATH": os.environ["PATH"], "TERM": "xterm-256color",
                "LANG": "C.UTF-8", "WAYLAND_DISPLAY": "none",
                "OSU_PERF_LAUNCHER_DEFAULT_LAZER": self.osu, **self.env,
            }  # fmt: skip
            time.sleep(0.1)  # until the terminal has its size
            os.chdir(self.home)
            print("output of nix\n" * self.noise, flush=True)
            os.execve(prog, [prog, *self.args], env)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", self.rows, 130, 0, 0))
        self.wait(lambda: "Launch" in self.text() and "checking" not in self.text())

    def read(self, timeout):
        """Reads until there is a whole frame and then a short silence."""
        end, seen = time.time() + timeout, b""
        while (left := end - time.time()) > 0:
            quiet = 0.06 if FRAME_END in seen else left
            if not select.select([self.fd], [], [], min(quiet, left))[0]:
                return
            try:
                data = os.read(self.fd, 65536)
            except OSError:  # the launcher is gone
                return
            seen += data
            self.stream.feed(data)

    def wait(self, condition):
        end = time.time() + 20
        while not condition():
            assert time.time() < end, "waited too long"
            self.read(0.2)

    def press(self, *keys):
        for key in keys:
            os.write(self.fd, KEYS.get(key, key).encode())
            self.read(5)
            assert f"{self.home}/launcher/" not in self.text(), "an error of the launcher"

    def quit(self):
        os.write(self.fd, KEYS["quit"].encode())
        os.waitpid(self.pid, 0)
        os.close(self.fd)

    def launch(self):
        self.go("Launch ", "up")
        self.press("enter")

    def text(self):
        return "\n".join(line.rstrip() for line in self.screen.display)

    def row(self):
        """The number of the row with the cursor."""
        return next(i for i, line in enumerate(self.screen.display) if "›" in line)

    def line(self):
        return self.screen.display[self.row()].rstrip()

    def go(self, name, key="down"):
        for _ in range(60):
            if name in self.line():
                return
            self.press(key)
        raise AssertionError(f"no row {name}")

    def open(self, group, setting):
        self.go(group)
        self.press("enter")
        self.go(setting)

    def saved(self, name):
        try:
            with open(self.picks + name) as f:
                return f.read().strip()
        except FileNotFoundError:
            return None


def launch_saves_and_quit_does_not():
    m = Launcher(osu="system")
    m.open("Graphics", "Display protocol")
    before = m.line()
    m.press("right")
    after = m.line()
    assert before != after and "●" in after
    m.quit()
    assert m.saved("display-protocol") is None
    m.start()
    m.open("Graphics", "Display protocol")
    assert m.line() == before
    m.press("right")
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())
    m.start()
    m.open("Graphics", "Display protocol")
    assert "●" not in m.text() and m.line() == after.replace(" ●", "")


def ctrl_s_saves():
    m = Launcher(osu="system")
    m.open("Graphics", "Display protocol")
    m.press("right")
    after = m.line()
    assert "●" in after and "ctrl+s" not in m.text().lower()
    m.press("save")
    assert "saved" in m.screen.display[1]
    assert "●" not in m.text() and m.line() == after.replace(" ●", "")
    assert m.saved("display-protocol") == "x11"
    # An open list stays open.
    m.press("esc")
    m.go("Sound")
    m.press("enter")
    m.go("ALSA device")
    m.press("enter", "save")
    assert "◉" in m.line() and "saved" in m.screen.display[1]
    m.quit()
    m.start()
    m.open("Graphics", "Display protocol")
    assert m.line() == after.replace(" ●", "")


def starts_on_an_empty_screen():
    for noise in (0, 1, 10, 24, 200):
        m = Launcher(rows=24, noise=noise)
        assert "nix" not in m.text() and m.screen.display[0].rstrip() == "osu-perf-launcher", m.text()
    # What the launcher itself says before the menu stays.
    m = Launcher(rows=50, picks={"key-delay": "nonsense", "update-rate": "nonsense", "display-protocol": "nonsense"})
    assert "ignoring the remembered" in m.text(), m.text()


def the_line_along_a_group_has_one_color():
    m = Launcher(osu="system")
    raw, feed = [], m.stream.feed
    m.stream.feed = lambda data: (raw.append(data), feed(data))
    m.go("Frames and input")
    m.press("enter", "down", "down")
    lines = [line for line in b"".join(raw).decode().split("\n") if "│" in line]
    assert any("—" in line for line in lines), "rows which are not used"
    for line in lines:
        # pyte does not know dim text.
        before = line.partition("│")[0]
        assert before.endswith("\x1b[38;5;240m") and "\x1b[2m" not in before, repr(line)
        if "—" in line:
            assert "\x1b[2m" in line, repr(line)


def layout():
    for rows in (50, 24):
        m = Launcher(rows=rows)
        assert m.line().startswith("› Launch")
        for group in ("Version", "Graphics", "Sound", "Frames and input", "Extras"):
            m.go(group)
            m.press("enter")
            assert "osu-perf-launcher" in m.screen.display[0], "the first line is gone"
            settings = [line for line in m.screen.display if re.search(r"│ +\S", line)]
            end = max(i for i, line in enumerate(m.screen.display) if "│" in line)
            # The open list of versions is too long for the small terminal.
            if (rows, group) != (24, "Version"):
                assert m.screen.display[end].strip() == "│", "an empty line ends the group"
            if group == "Version":
                settings = [line[2:] for line in settings if " source  " in line]
            assert settings and all(line[27] == " " != line[28] for line in settings), "one column"
            m.press("esc")
            assert "│" not in m.text() and group in m.line()


def only_the_name_is_highlighted():
    m = Launcher()
    m.go("Frames and input")
    m.press("enter")
    for _ in range(18):
        m.press("down")
        line, cells = m.line(), m.screen.buffer[m.row()]
        name = re.match(r"[› │]*(\S+(?: \S+)*)", line).span(1)
        pink = [x for x in range(1, len(line)) if line[x] != " " and cells[x].fg == PINK]
        assert pink and name[0] == pink[0] and pink[-1] < name[1], line


def no_gray_values(group, names=r"│ +\S", column=28):
    """Checks all values of the settings of a group which left and right reach: gray is not used."""
    m = Launcher(picks={"alsa-device": "Fake,0", "period-size": "64", "patched-mesa": "on", "key-delay": "0"})
    m.go(group)
    m.press("enter")
    # These need the patched compositor, the driver of NVIDIA and an unpatched lazer, so they are gray here.
    for name in [line[2:column - 4] for line in m.screen.display if re.search(names, line) and not re.search("│ (Tearing|NVIDIA|Short) ", line)]:
        m.go(name)
        seen = []
        while (line := m.line()) not in seen:
            seen.append(line)
            color = m.screen.buffer[m.row()][column].fg
            assert line[column] != "—" and color in ("default", BLUE), f"{color}: {line}"
            m.press("right")
        m.press("u")
        m.go(name, "up")
        if "-v" in sys.argv:
            print("\n".join(seen))


def no_gray_values_osu():
    no_gray_values("Version ", " source  ", 30)


def no_gray_values_graphics():
    no_gray_values("Graphics")


def no_gray_values_sound():
    no_gray_values("Sound")


def no_gray_values_input():
    no_gray_values("Frames and input")


def no_gray_values_extras():
    no_gray_values("Extras")


def no_gray_summaries():
    m = Launcher(picks={"jit-vsync": "0", "key-delay": "0"})
    for group in ("Graphics", "Sound", "Frames and input", "Extras"):
        m.go(group)
        assert m.screen.buffer[m.row()][28].fg in ("default", BLUE), m.line()


def blue_differs_from_the_defaults():
    m = Launcher()

    def color():
        return m.screen.buffer[m.row()][28].fg

    for group in ("Version ", "Graphics", "Sound", "Frames and input", "Extras"):
        m.go(group)
        line = m.screen.buffer[m.row()]
        assert BLUE not in {line[x].fg for x in range(100)}, m.line()
    m.open("Frames and input", "Key delay")
    assert color() == "default"
    m.press("right")
    assert color() == BLUE
    m.press("left")
    assert color() == "default"
    m.go("Just-in-time VSync", "up")
    m.press("enter")
    assert "off" in m.line() and color() == BLUE, "a default which is turned off"
    m.press("esc")
    assert "no JIT VSync" in m.line() and color() == BLUE, m.line()


def summary_names_the_mesa_fixes_which_are_off():
    for picks, text in (
        ({}, ""),
        ({"mesa-stutter-fix": "0"}, " · no stutter fix"),
        ({"mesa-stutter-fix": "0", "mesa-direct-scanout-fix": "0"}, " · no stutter fix · no direct scanout fix"),
        ({"mesa-force-vram": "1"}, " · forced VRAM alloc"),
    ):
        m = Launcher(picks={"patched-mesa": "on", **picks})
        m.go("Graphics")
        line = m.line()
        assert re.search(rf"Wayland · patched Mesa{text}( +⚠.*)?$", line), line
        blue = [m.screen.buffer[m.row()][line.index(x)].fg for x in ("Wayland", "patched", *([text.split("· ")[-1]] if text else []))]
        assert blue == ["default", BLUE, BLUE][: len(blue)], blue


def forced_vram_alloc_has_a_command_to_check():
    m = Launcher(picks={"patched-mesa": "on"})
    m.open("Graphics", "Force VRAM alloc")
    lines = [line.rstrip() for line in m.text().split("\n")]
    assert any(line.endswith("/amdgpu_gem_info' |") for line in lines), m.text()
    assert any(line.lstrip().startswith("awk '") and line.endswith("n[k],k}'") for line in lines), m.text()


def summary_has_the_buffer_of_the_card():
    for picks, text, color in (
        ({}, "as set in lazer", "default"),
        ({"alsa-device": "Fake,0"}, "Fake,0 · 4.35 ms buffer", "default"),
        ({"alsa-device": "Fake,0", "period-size": "64", "buffer-periods": "2"}, "Fake,0 · 2.90 ms buffer", BLUE),
        ({"alsa-device": "Fake,0", "period-size": "unset"}, "Fake,0 · 20 ms buffer", "default"),
    ):
        m = Launcher(picks=picks)
        m.go("Sound")
        line = m.line()
        assert re.search(rf"Sound +{text}( +⚠.*)?$", line), line
        assert m.screen.buffer[m.row()][line.index(text) + len(text) - 1].fg == color, line


def settings_of_osu_which_turn_off_the_pacing():
    for ini, env, text, what in (
        ("Renderer = Automatic\nFrameSync = Limit2x\n", {}, "", ""),
        ("Renderer = OpenGL\nFrameSync = Unlimited\n", {}, "", ""),
        ("VolumeUniversal = 1\nRenderer = Deferred_Vulkan\n", {}, "Vulkan", "Pick Automatic or OpenGL in lazer"),
        ("Renderer = Vulkan\n", {"OSU_GRAPHICS_RENDERER": "gl"}, "", ""),
        ("FrameSync = VSync", {}, "", ""),
    ):
        m = Launcher(ini=ini, env=env)
        m.go("Frames and input")
        assert ("⚠ JIT VSync doesn't work with " + text in m.line()) if text else "doesn't work" not in m.text(), (
            ini,
            m.line(),
        )
        m.open("Frames and input", "Just-in-time VSync")
        assert m.line().rstrip().endswith("on  ⚠ doesn't work with " + text if text else "on"), (ini, m.line())
        assert what in " ".join(m.text().split()), ini
        m.press("enter")
        assert "doesn't work" not in m.text(), "it is off here too"


def card_profiles_are_named_by_their_outputs():
    names = {
        "a": ("Play HiFi quality Music (Headphones, Mic1, Mic2)", "Headphones"),
        "b": ("Play HiFi quality Music (HDMI1, HDMI2, Speaker, Headset Mic)", "HDMI1, HDMI2, Speaker"),
        "c": ("Analog Stereo Duplex", "Analog Stereo Duplex"),
        "d": ("Digital Stereo (HDMI) Output", "Digital Stereo (HDMI) Output"),
        "e": ("Record (Mic1)", "Record (Mic1)"),
        "f": ("Play HiFi quality Music (Line)", "Play HiFi quality Music (Line)"),
        "g": ("Voice Call (Line, Mic1)", "Voice Call (Line, Mic1)"),
    }
    dump = [{"type": "PipeWire:Interface:Device", "info": {"props": {"alsa.card": 9}, "params": {
        "Profile": [{"index": 0}],
        "EnumProfile": [{"index": i, "name": n, "description": d, "available": "yes"} for i, (n, (d, _)) in enumerate(names.items())],
    }}}]  # fmt: skip

    class PipeWire(Launcher):
        def start(self):
            self.script("pw-dump", f"cat <<'END'\n{json.dumps(dump)}\nEND")
            super().start()

    m = PipeWire(picks={"alsa-device": "Fake,0", "card-profile": "name:a"})
    m.open("Sound", "Card profile")
    for full, short in names.values():
        assert re.search(rf"Card profile +{re.escape(short)}( ●)?$", m.line()), m.line()
        m.press("enter")
        assert f"› ◉ {short}" in m.line() and "now: Headphones" in m.text(), m.line()
        assert ("Its whole name: " + full in m.text()) == (full != short), full
        m.press("esc", "esc")
        assert f"Fake,0 · {short} · 4.35 ms buffer" in m.line(), m.line()
        m.open("Sound", "Card profile")
        m.press("right")


def a_jack_can_be_plugged_in_later():
    def dump(current):
        return json.dumps([{"id": 42, "type": "PipeWire:Interface:Device", "info": {"props": {"alsa.card": 9}, "params": {
            "Profile": [{"index": current}],
            "EnumProfile": [
                {"index": 0, "name": "a", "description": "Speaker", "available": "yes"},
                {"index": 1, "name": "b", "description": "Headphones", "available": "yes" if current else "no"},
            ],
        }}}])  # fmt: skip

    class PipeWire(Launcher):
        def start(self):
            self.script("pw-dump", f"""
                show() {{ if [ -e "$HOME/plugged" ]; then echo '{dump(1)}'; else echo '{dump(0)}'; fi; }}
                show
                if [ "$1" = --monitor ]; then
                  echo $$ > "$HOME/watch"
                  until [ -e "$HOME/plugged" ]; do sleep 0.05; done
                  show
                  exec sleep 60
                fi""")
            super().start()

    m = PipeWire(picks={"alsa-device": "Fake,0", "card-profile": "name:b"})
    m.go("Sound")
    assert m.line().endswith("ms buffer  ⚠ Headphones not plugged in"), m.line()
    m.open("Sound", "Card profile")
    assert m.line().endswith("Headphones  ⚠ not plugged in"), m.line()
    m.press("enter")
    assert "now: Speaker" in m.text(), m.text()
    m.wait(lambda: os.path.exists(m.home + "/watch"))
    with open(m.home + "/plugged", "w"):
        pass
    m.wait(lambda: "now: Headphones" in m.text())
    assert "not plugged in" not in m.text(), m.text()
    with open(m.home + "/watch") as f:
        watch = int(f.read())
    m.quit()
    assert not os.path.exists(f"/proc/{watch}"), "the watch ends with the menu"


def the_picked_card_profile_is_turned_on():
    def dump(current):
        return json.dumps([{"id": 42, "type": "PipeWire:Interface:Device", "info": {"props": {"alsa.card": 9}, "params": {
            "Profile": [{"index": current}],
            "EnumProfile": [{"index": i, "name": n, "description": n.upper(), "available": "yes"} for i, n in enumerate("ab")],
        }}}])  # fmt: skip

    class PipeWire(Launcher):
        def start(self):
            self.script("pw-dump", f"""if [ -e "$HOME/turned-on" ]; then echo '{dump(1)}'; else echo '{dump(0)}'; fi""")
            self.script("wpctl", """[ "$*" = "set-profile 42 1" ] && : > "$HOME/turned-on" """)
            super().start()

    m = PipeWire(osu="system", picks={"alsa-device": "Fake,0", "card-profile": "name:b"})
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())
    assert "profile of Fake,0: B" in m.text(), m.text()


def the_card_is_held_while_osu_runs():
    for take, warning in (
        (TAKE, ""),
        ("echo jackd does not give the card away >&2; exit 1", "could not reserve Fake,0: jackd does not"),
    ):
        m = Launcher(osu="system", picks={"alsa-device": "Fake,0"}, take=take)
        m.script("osu!", 'kill -0 "$(cat "$HOME/holder")" 2>/dev/null && echo CARD HELD; echo OSU RAN')
        m.launch()
        m.wait(lambda: "OSU RAN" in m.text())
        assert ("CARD HELD" in m.text()) == (not warning), m.text()
        assert warning in m.text(), m.text()
        os.waitpid(m.pid, 0)
        with open(m.home + "/holder") as f:
            holder = int(f.read())
        time.sleep(0.2)
        assert not os.path.exists(f"/proc/{holder}"), "the card goes back"


def the_card_is_taken_after_the_live_view_is_built():
    # The live view starts with the card taken, unless it cannot be built.
    for works in (True, False):
        m = Launcher(osu="system", picks={"alsa-device": "Fake,0"})
        held = '[ -e "$HOME/holder" ] && echo "$1 WITH CARD" || echo "$1 WITHOUT CARD"'
        m.script("say", held)
        m.script("nix", f"say BUILT >&2; {'echo $HOME/live' if works else 'exit 1'}")
        os.makedirs(m.home + "/live/bin")
        m.script("osu-perf-live", "say PANEL")
        os.rename(m.home + "/bin/osu-perf-live", m.home + "/live/bin/osu-perf-live")
        m.go("Launch with live view")
        m.press("enter")
        m.wait(lambda m=m: "OSU RAN" in m.text())
        assert m.text().count("BUILT WITHOUT CARD") == 1, m.text()
        assert "BUILT WITH CARD" not in m.text(), m.text()
        assert ("PANEL WITH CARD" in m.text()) == works, m.text()
        assert ("cannot get the live view" in m.text()) != works, m.text()


def the_card_profile_needs_the_tools_of_pipewire():
    class NoPipeWire(Launcher):
        def script(self, name, text):
            if name not in ("pw-dump", "wpctl"):
                super().script(name, text)

    m = NoPipeWire(picks={"alsa-device": "Fake,0", "card-profile": "name:a"})
    m.open("Sound", "Card profile")
    assert "Needs pw-dump and wpctl" in m.text(), m.text()


def choices_which_ask_have_a_dot():
    m = Launcher()
    for group, name, asks in (
        ("Frames and input", "Update rate", ["other"]),
        ("Version ", "lazer source", ["local branch…", "local files…", "flake ref…"]),
        ("Extras", "Command prefix", ["command…"]),
    ):
        m.open(group, name)
        m.press("enter")
        # The one of the versions is there as well.
        shown = re.findall(r"^  │ +· (\S+(?: \S+)*)", m.text(), re.M)
        assert [ask for ask in shown if not ask.startswith("other lazer")] == asks, name
        m.go(asks[0])
        assert "› · " + asks[0] in m.line()
        m.press("esc", "esc")


def list_of_choices():
    m = Launcher()
    m.open("Frames and input", "Key delay")
    before = m.line()
    m.press("enter")
    assert "◉ off" in m.line() and re.search("◉ off.*○ 0.25 ms.*○ 0.5 ms", m.text(), re.S)
    m.press("esc")
    assert m.line() == before and "○" not in m.text() and "│" in m.text()
    m.press("enter", "down")
    assert "› ○ 0.25 ms" in m.line(), "the cursor is next to the choice"
    m.press("enter")
    assert " 0.25 ms ●" in m.line() and "○" not in m.text()
    m.press("u")
    assert m.line() == before
    m.press("enter", "1", "5", "backspace", "7", "enter")
    assert "17 ms ●" in m.line()
    m.press("enter", "9", "9", "enter")
    assert "type a number, 0 to 20 ms" in m.screen.display[1] and "99" in m.line()


def the_builds_of_lazer():
    m = Launcher()
    m.go("Version ")
    m.press("enter")
    names = {
        "lazer (system)": "installed on this computer",
        "official lazer (nix)": "ppy's official build, packaged in https://github.com/",
        "official tachyon (nix)": "ppy's official build of the Tachyon release stream",
        "patched lazer [+log]": "none of the latency patches",
        "patched lazer [+log, +perf]": "with the latency patches",
    }
    assert "◉ patched lazer [+log, +perf]" in m.text()
    m.go("lazer (system)")
    for name, text in names.items():
        assert name in m.line(), m.line()
        # The first one tells it also in its row.
        assert text in m.text() and all(t not in m.text() for n, t in names.items() if n != name and n != "lazer (system)")
        m.press("enter")
        assert f"◉ {name}" in m.line() and m.text().count("◉") == 1, m.text()
        # The sources are for the last one.
        assert ("lazer source" in m.text()) == ("osu-framework source" in m.text()) == ("+perf]" in name), m.text()
        m.press("down")
    # The sources, and then the legend, which the cursor skips.
    assert "lazer source" in m.line() and "›" in m.line()
    m.press("down")
    assert "osu-framework source" in m.line()
    m.press("down")
    assert "other lazer" in m.line()
    m.press("down")
    assert "› Graphics" in m.line(), m.line()
    lines = [line.rstrip() for line in m.screen.display]
    i = next(i for i, line in enumerate(lines) if "built from source, no score submission" in line)
    assert lines[i - 1] == lines[i + 3] == "  │" and "Graphics" in lines[i + 4], m.text()
    # Undo, and out.
    m.go("official lazer (nix)", "up")
    m.press("enter")
    assert re.search(r"^ *Version ● +▾$", m.text(), re.M), m.text()
    m.press("u")
    assert "◉ patched lazer [+log, +perf]" in m.line() and "●" not in m.text(), m.text()
    for key in ("esc", "left"):
        m.press(key)
        assert re.search(r"› Version +patched lazer \[\+log, \+perf\]$", m.line()), m.line()
        m.press("enter")


def the_official_lazer_shows_its_version():
    class Release(Launcher):
        def script(self, name, text):
            if name == "nix":
                text += '\necho \'[{"outputs":{"out":"/nix/store/x-osu-lazer-bin-2026.1223.1-lazer"}}]\''
            super().script(name, text)

    m = Release(osu="official")
    m.go("Version ")
    m.press("enter")
    m.wait(lambda: "checking" not in m.text())
    assert re.search(r"official lazer \(nix\) +newest release \(2026\.1223\.1\) · ✔ ready$", m.text(), re.M), m.text()
    # Without an answer of nix, there is no number.
    m = Launcher(osu="official")
    m.go("Version ")
    m.press("enter")
    m.wait(lambda: "checking" not in m.text())
    assert re.search(r"official lazer \(nix\) +newest release · ✔ ready$", m.text(), re.M), m.text()


def an_empty_line_ends_each_open_list():
    m = Launcher(picks={"alsa-device": "Fake,0"})
    for group, name, after in (
        ("Sound", "ALSA device", "Card profile"),
        ("Sound", "  Buffer", "Frames and input"),
        ("Extras", "Command prefix", ""),
        ("Version ", "lazer source", "osu-framework source"),
        ("Version ", "osu-framework source", "other lazer"),
    ):
        m.open(group, name)
        m.press("enter")
        lines = [line.strip() for line in m.screen.display]
        last = max(i for i, line in enumerate(lines) if re.search("^(› )?│ {15,}(› )?[○◉·]", line))
        assert lines[last + 1] == "│" and after in lines[last + 2] and lines[last + 2] != "│", (name, m.text())
        m.press("esc", "esc")


def each_open_list_has_an_arrow():
    m = Launcher()
    lists = 0
    for group in ("Version ", "Graphics", "Sound", "Frames and input", "Extras"):
        m.go(group)
        m.press("enter")
        names = [line[4:26].strip() for line in m.screen.display if re.search("│ +[^ ○◉]", line)]
        if group == "Version ":
            names = ["lazer source", "osu-framework source"]
        for name in names:
            m.go(name)
            closed = m.line()
            m.press("enter")
            if re.search("^.{20,}[○◉]", m.text(), re.M):
                lists += 1
                row = next(line for line in m.screen.display if re.search(f"│ +{re.escape(name)} ", line))
                assert re.search(r" ▾( ●)?$", row.rstrip()), row
                m.press("esc")
                assert m.line() == closed, name
            elif m.line() != closed:
                m.press("enter")  # a switch: back to its value
        m.press("esc", "esc")
        m.go(group)
        if "▾" in m.line():
            m.press("enter")
    assert lists >= 5, lists


def enter_opens_and_closes_each_group():
    m = Launcher()
    for group in ("Version ", "Graphics", "Sound", "Frames and input", "Extras"):
        m.go(group)
        closed = m.text()
        m.press("enter")
        assert group in m.line() and "▾" in m.line() and "│" in m.text(), m.text()
        m.press("enter")
        assert m.text() == closed, m.text()


def list_of_an_unused_setting_closes():
    m = Launcher()
    m.open("Version ", "lazer source")
    m.press("enter")
    assert "bundled" in m.text()
    m.go("official lazer (nix)", "up")
    m.press("enter")
    assert "◉ official lazer (nix)" in m.line() and "bundled" not in m.text() and "source  " not in m.text()


def system_osu_is_missing():
    class NoOsu(Launcher):
        def script(self, name, text):
            if name != "osu!":
                super().script(name, text)

    # Nobody picked anything: then it is the one which can start.
    m = NoOsu(osu="")
    assert re.search(r"Version +official lazer \(nix\)$", m.text(), re.M) and "⚠" not in m.text(), m.text()
    m = Launcher(osu="")
    assert re.search(r"Version +lazer \(system\)$", m.text(), re.M), m.text()
    m = NoOsu(osu="system")
    for row in ("Launch", "Launch with live view"):
        assert re.search(rf"{row} +⚠ pick another version first$", m.text(), re.M), m.text()
    assert "ready" not in m.text(), m.text()
    m.launch()
    assert 'pick "official lazer (nix)" in "Version"' in m.screen.display[1], m.text()
    m.go("Version")
    assert re.search(r"Version +official lazer \(system\) +⚠ not found$", m.line()), m.line()
    m.press("enter")
    m.go("◉")
    assert re.search(r"◉ official lazer \(system\) +⚠ not found$", m.line()), m.line()


def lazer_of_a_typed_path():
    m = Launcher(osu="system")
    folder = f"{m.home}/my games"
    os.makedirs(folder + "/folder")
    for name, mode in (("osu.AppImage", 0o755), ("plain.AppImage", 0o644), ("osu!.exe", 0o755)):
        with open(f"{folder}/{name}", "w") as f:
            f.write(f"#!{shutil.which('bash')}\necho TYPED ONE RAN\n")
        os.chmod(f"{folder}/{name}", mode)

    def type_path(path):
        m.press("enter")
        m.wait(lambda: "Path to lazer" in m.text())
        os.write(m.fd, b"\x15" + path.encode() + b"\r")
        m.wait(lambda: "Path to lazer" not in m.text() and "Launch" in m.text())

    m.open("Version ", "other lazer")
    assert re.search(r"· other lazer +type the path, such as ~/Downloads/osu.AppImage$", m.line()), m.line()
    for path, problem in (
        ("~/nothing", "~/nothing: there is no such file"),
        (folder + "/folder", "this is a folder"),
        (folder + "/plain.AppImage", "chmod +x '"),
        (folder + "/osu!.exe", "a program for Windows"),
    ):
        type_path(path)
        m.wait(lambda problem=problem: problem in m.text())
        assert "other lazer" in m.line(), m.text()
    m.press("enter")
    m.wait(lambda: "Path to lazer" in m.text())
    os.write(m.fd, b"\x1b")
    m.wait(lambda: "Path to lazer" not in m.text() and "Launch" in m.text())
    assert "other lazer" in m.line(), m.text()

    type_path(f"'{folder}/osu.AppImage' ")
    m.wait(lambda: "◉ ~/my games/osu.AppImage " in m.line())
    assert "Enter changes the path" in m.line(), m.line()
    assert re.search(r"Launch +✔ ready$", m.text(), re.M), m.text()
    # It stays in the list, and can be picked again without typing it.
    m.go("official lazer (nix)", "up")
    m.press("enter")
    m.go("~/my games/osu.AppImage")
    assert "○ ~/my games/osu.AppImage" in m.line() and "Enter changes" not in m.line(), m.line()
    m.press("enter")
    m.wait(lambda: "◉ ~/my games/osu.AppImage" in m.line())
    # It can be gone later.
    os.chmod(f"{folder}/osu.AppImage", 0o644)
    m.press("up", "down")
    m.wait(lambda: "⚠ not executable" in m.line())
    assert re.search(r"Launch +⚠ pick another version first$", m.text(), re.M), m.text()
    os.chmod(f"{folder}/osu.AppImage", 0o755)
    m.launch()
    m.wait(lambda: "TYPED ONE RAN" in m.text())
    assert m.saved("lazer-build") == f"path:{folder}/osu.AppImage"

    m = Launcher(osu="system", picks={"lazer-build": "path:/gone/osu.AppImage"})
    assert re.search(r"Version +/gone/osu.AppImage +⚠ not found$", m.text(), re.M), m.text()
    m.launch()
    assert "/gone/osu.AppImage: there is no such file" in m.text() and "RAN" not in m.text(), m.text()
    m.open("Version ", "official lazer (nix)")
    m.press("enter")
    m.press("u")
    m.wait(lambda: "◉ /gone/osu.AppImage" in m.line())


def lazer_of_the_aur():
    class Aur(Launcher):
        def script(self, name, text):
            super().script("osu-lazer" if name == "osu!" else name, text)

    m = Aur(osu="")
    assert re.search(r"Version +lazer \(system\)$", m.text(), re.M) and "⚠" not in m.text(), m.text()
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())

    # With both, it is the one of nixpkgs.
    class Both(Launcher):
        def start(self):
            super().script("osu-lazer", "echo WRONG ONE")
            super().start()

    m = Both(osu="")
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())
    assert "WRONG ONE" not in m.text()


def lazer_of_a_desktop_file():
    class Desktop(Launcher):
        entries = ()

        def start(self):
            os.makedirs(self.home + "/.local/share/applications/sub")
            os.makedirs(self.home + "/my apps")
            for name in ("gearlever_osu!_1a2b.appimage", "osu.AppImage", "osu!", "osu-stable.AppImage", "osu-wine", "other.AppImage"):
                with open(f"{self.home}/my apps/{name}", "w") as f:
                    f.write(f"#!{shutil.which('bash')}\necho 'STARTED {name}'\n")
                os.chmod(f"{self.home}/my apps/{name}", 0o755)
            os.makedirs(self.home + "/my apps/store")
            os.symlink(os.path.realpath(shutil.which("bash")), self.home + "/my apps/store/osu!")
            for i, entry in enumerate(self.entries):
                with open(f"{self.home}/.local/share/applications/sub/{i}.desktop", "w") as f:
                    f.write(entry.replace("APPS", self.home + "/my apps") + "\n")
            super().start()

        def script(self, name, text):
            if name != "osu!":
                super().script(name, text)

    assert os.path.realpath(shutil.which("bash")).startswith("/nix/store/")
    # None of these is a lazer which can start.
    others = (
        '[Desktop Entry]\nExec="APPS/gone/osu.AppImage" %U',
        '[Desktop Entry]\nHidden=true\nExec="APPS/osu.AppImage"',
        '[Desktop Entry]\nExec=wine "APPS/osu!"',
        '[Desktop Entry]\nExec="APPS/osu-wine" %U',
        '[Desktop Entry]\nExec="APPS/osu-stable.AppImage"',
        '[Desktop Entry]\nExec="APPS/other.AppImage"',
        '[Desktop Entry]\nExec=appimage-run "APPS/osu.AppImage"',
        "[Desktop Entry]\nExec=/usr/bin/flatpak run --command=start-osu sh.ppy.osu",
        "[Desktop Entry]\nExec=osu!",
        '[Desktop Entry]\nExec="APPS/store/osu!" %f',
        '[Desktop Entry]\nExec="not closed',
        '[Desktop Entry]\nName=osu!\n[Desktop Action a]\nExec="APPS/osu.AppImage"',
        "[Desktop Entry]\nExec=",
        "",
    )
    for exec_line, started in (
        (None, ""),
        ('"APPS/gearlever_osu!_1a2b.appimage" %U', "gearlever_osu!_1a2b.appimage"),
        ('env DESKTOPINTEGRATION=1 "APPS/osu.AppImage" %u', "osu.AppImage"),
        ('gamemoderun "APPS/osu!"', "osu!"),
    ):

        class Found(Desktop):
            entries = (*others, f"[Desktop Entry]\nName=osu!\nExec={exec_line}\nIcon=osu") if exec_line else others

        m = Found(osu="system")
        if started:
            assert re.search(r"Version +lazer \(system\)$", m.text(), re.M), m.text()
            m.launch()
            m.wait(lambda m=m: "STARTED" in m.text())
            assert f"STARTED {started}" in m.text(), m.text()
        else:
            assert re.search(r"Version +official lazer \(system\) +⚠ not found$", m.text(), re.M), m.text()


def lazer_of_flathub():
    class Flatpak(Launcher):
        maps = found = False

        def start(self):
            os.makedirs(self.home + "/.local/share/flatpak/app/sh.ppy.osu")
            if self.maps:
                os.makedirs(self.home + "/.local/share/osu")
                open(self.home + "/.local/share/osu/client.realm", "w").close()
            super().start()

        def script(self, name, text):
            if name != "osu!" or self.found:
                super().script(name, text)

    m = Flatpak(osu="")
    m.go("Version")
    assert re.search(r"Version +official lazer \(nix\) +⚠ without the maps of your Flatpak$", m.line()), m.line()
    m.press("enter")
    assert re.search(r"○ official lazer \(system\) +⚠ only found as a Flatpak$", m.text(), re.M), m.text()
    m.go("◉ official lazer (nix)")
    assert "Your maps and scores are in the Flatpak" in m.text(), m.text()
    m.go("lazer (system)", "up")
    assert "sandbox" in m.text() and "Your maps" not in m.text(), m.text()
    m.press("enter")
    m.launch()
    assert "only installed as a Flatpak" in m.screen.display[1], m.text()

    # No warning once lazer has maps here, or with another lazer in $PATH.
    class WithMaps(Flatpak):
        maps = True

    m = WithMaps(osu="")
    assert re.search(r"Version +official lazer \(nix\)$", m.text(), re.M), m.text()

    class WithLazer(Flatpak):
        found = True

    m = WithLazer(osu="")
    assert re.search(r"Version +lazer \(system\)$", m.text(), re.M), m.text()


def sources():
    m = Launcher()
    clone = m.home + "/osu"
    git = ["git", "-C", clone, "-c", "user.name=t", "-c", "user.email=t"]
    subprocess.run(["git", "init", "-q", "-b", "my-branch", clone], check=True)
    subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "t"], check=True)
    m.open("Version ", "lazer source")
    assert re.search(r"lazer source +github:ppy/osu/\S+ with patches$", m.line())
    m.press("enter")
    assert re.search(r"› ◉ bundled +github:ppy/osu/\S+ with patches$", m.line())
    for name, value in (("local files…", "local files · ~/osu ●"), ("local branch…", "branch my-branch · ~/osu ●")):
        m.go(name)
        os.write(m.fd, b"\r")
        m.wait(lambda: "Path to the osu clone" in m.text())
        os.write(m.fd, b"\x15" + clone.encode() + b"\r")
        if "branch" in name:
            m.wait(lambda: "Branch of" in m.text())
            m.press("enter")
        m.wait(lambda: value in m.text())
        m.press("enter")
        assert "◉ " + value.split(" ·")[0] in m.line()
    m.press("esc", "esc")
    assert "patched lazer [+log, +perf] · lazer: branch my-branch" in m.line()


def local_clones_need_git():
    m = Launcher(env={"PATH": "/nonexistent"})
    m.open("Version ", "lazer source")
    m.press("enter")
    for name in ("local branch…", "local files…"):
        assert re.search(f"{name} +needs git on your system", m.text()), name
        m.go(name)
        m.press("enter")
        assert "lazer source: needs git on your system" in m.text()


def compositor(home, interfaces):
    """A Wayland compositor which only tells its interfaces, to one client."""
    server = socket.socket(socket.AF_UNIX)
    server.bind(home + "/wayland-9")
    server.listen()

    def serve():
        client = server.accept()[0]
        client.recv(24, socket.MSG_WAITALL)
        data = b""
        for number, name in enumerate(interfaces):
            text = name.encode() + b"\0"
            text = struct.pack("=I", len(text)) + text.ljust((len(text) + 3) // 4 * 4, b"\0")
            data += struct.pack("=III", 2, (16 + len(text)) << 16, number) + text + struct.pack("=I", 1)
        data += struct.pack("=III", 3, 12 << 16, 0)
        # In pieces, as a socket can give them.
        for i in range(0, len(data), 7):
            client.sendall(data[i : i + 7])

    threading.Thread(target=serve, daemon=True).start()


def deadline_of_the_compositor():
    deadline = "xx_presentation_deadline_manager_v1"
    for interfaces, text in (
        (["wl_compositor", deadline, "wl_shm"], "✔ the compositor reports its deadline"),
        (["wl_compositor", "wl_shm"], "⚠ the compositor does not report its deadline"),
        (None, ""),
    ):
        with tempfile.TemporaryDirectory() as runtime:
            if interfaces:
                compositor(runtime, interfaces)
            m = Launcher(env={"XDG_RUNTIME_DIR": runtime, "WAYLAND_DISPLAY": "wayland-9"})
            m.open("Frames and input", "Compositor deadline")
            assert text in m.text(), text
            assert text or "report its deadline" not in m.text()


def key_delay_warns():
    m = Launcher()
    m.open("Frames and input", "Key delay")
    assert "⚠" not in m.line()
    m.press("enter")
    assert re.search("◉ off +lowest latency$", m.line())
    assert re.search("○ 0.25 ms +mimics stable at about 2000 fps$", m.text(), re.M)
    assert re.search("○ 0.5 ms +mimics stable at about 1000 fps$", m.text(), re.M)
    m.press("down", "down", "enter")
    assert re.search("0.5 ms ● +⚠ adds latency on purpose, to mimic stable$", m.line()), m.line()
    assert "some players may prefer it" in " ".join(m.text().split())
    m.press("esc")
    assert re.search("0.5 ms key delay +⚠$", m.line()) and "to mimic stable" in m.text(), m.line()
    # It is on purpose, so it is gray, not yellow.
    signs = [cell.fg for row in m.screen.buffer.values() for cell in row.values() if cell.data == "⚠"]
    assert signs and "brown" not in signs, signs


def late_cursor():
    m = Launcher()
    m.open("Frames and input", "Late cursor")
    assert " on" in m.line() and "newest mouse position" in " ".join(m.text().split())
    m.press("enter")
    assert "off ●" in m.line()
    m.press("esc")
    assert "no late cursor" in m.line()
    m = Launcher(osu="system")
    m.open("Frames and input", "Late cursor")
    assert "Late cursor             —" in m.line() and "Only for lazer version with [+perf]" in m.text()


def lazer_for_profiling_has_only_the_frame_log():
    m = Launcher(osu="log")
    assert re.search(r"Version +patched lazer \[\+log\]$", m.text(), re.M)
    assert re.search(r"Frames and input +only for lazer version with \[\+perf\]$", m.text(), re.M)
    m.go("Extras")
    m.press("enter")
    assert "Command prefix" in m.text() and "Frame log" not in m.text(), m.text()


def the_live_view_turns_on_the_frame_log():
    own, launchers = "/own.jsonl", "/.cache/osu-perf/frames.jsonl"
    for osu, live, env, wanted in (
        ("log", True, "", launchers),
        ("log", False, "", ""),
        ("log", True, own, own),
        ("log", False, own, own),
        ("system", True, "", ""),
    ):
        env = {"OSU_FRAMEWORK_FRAME_LOG": env} if env else {}
        m = Launcher(osu=osu, picks={"alsa-device": "Fake,0"}, env=env)
        m.script("nix", "echo $HOME/built")
        os.makedirs(m.home + "/built/bin")
        for name, text in (("osu!", 'echo "LOG=${OSU_FRAMEWORK_FRAME_LOG#"$HOME"}."; echo OSU RAN'), ("osu-perf-live", "true")):
            m.script(name, text)
            shutil.copy(f"{m.home}/bin/{name}", f"{m.home}/built/bin/{name}")
        m.go("Launch with live view" if live else "Launch ", "up")
        m.press("enter")
        m.wait(lambda m=m: "OSU RAN" in m.text())
        assert f"LOG={wanted}." in m.text(), (osu, live, env, m.text())


def the_slice_is_for_the_official_lazer():
    row = "Short scheduler slice"
    # The kernel of this computer has to know it too.
    knows = tuple(map(int, re.match(r"(\d+)\.(\d+)", os.uname().release).groups())) >= (6, 12)
    show = "echo \"SLICE=$(grep se.slice /proc/self/sched | tr -dc 0-9) NICE=$(nice)\"; echo OSU RAN"
    for turned_on in (False, True):
        m = Launcher(osu="system", picks={"alsa-device": "Fake,0", "gamemode": "1", "command-prefix": "cmd:nice -n 5"})
        m.script("osu!", show)
        m.open("Extras", row)
        assert m.line().split()[-1] == "on", m.line()
        if not turned_on:
            m.press("enter")
            assert re.search(row + " +off", m.line()), m.line()
            m.press("esc")
            assert "no short scheduler slice" in m.line(), m.line()
        m.launch()
        m.wait(lambda m=m: "OSU RAN" in m.text())
        assert "NICE=5" in m.text(), m.text()
        assert ("scheduler slice of 0.5 ms" in m.text()) == turned_on, m.text()
        if knows:
            assert ("SLICE=500000 " in m.text()) == turned_on, m.text()

    m = Launcher(osu="log+perf", picks={"scheduler-slice": "1"})
    m.open("Extras", row)
    assert "—" in m.line() and "This lazer does it by itself" in m.text(), m.text()

    class OldKernel(Launcher):
        kernel = "6.8.0-45-generic"

    m = OldKernel(osu="system")
    m.open("Extras", row)
    assert "—" in m.line() and "Needs Linux 6.12 or later" in m.text(), m.text()


def exact_timers():
    for turned_on in (True, False):
        m = Launcher(osu="system", picks={"alsa-device": "Fake,0", "command-prefix": "cmd:env A=1"})
        m.script("osu!", "echo \"SLACK=$(cat /proc/self/timerslack_ns).\"; echo OSU RAN")
        m.open("Extras", "Exact timers")
        assert m.line().split()[-1] == "on", m.line()
        if not turned_on:
            m.press("enter", "esc")
            assert "no exact timers" in m.line(), m.line()
        m.launch()
        m.wait(lambda m=m: "OSU RAN" in m.text())
        assert ("SLACK=1." in m.text()) == turned_on, m.text()
        assert ("with exact timers" in m.text()) == turned_on, m.text()


def failed_check_shows_the_reason():
    # Nix prints a bare "error:" before a trace, and the reason after it.
    m = Launcher(nix="error:\n       … while evaluating the attribute 'x'\n\n       error: the reason")
    m.script("nix", f"cat >&2 <<'END'\n{m.nix}\nEND\nexit 1")
    m.go("Version ")
    m.press("enter")
    m.wait(lambda: "checking" not in m.text())
    assert "not checked: the reason" in m.text(), m.text()


def undo():
    m = Launcher(picks={"alsa-device": "Fake,0", "period-size": "64"})
    m.open("Frames and input", "Fresh input")
    m.press("right")
    m.go("Key delay")
    m.press("right", "u")
    assert " off" in m.line() and "●" not in m.line(), "undoes the setting"
    assert re.search(r"Fresh input +off ●", m.text()), "and only this one"
    m.press("u")
    assert "nothing changed here" in m.screen.display[1]
    # In the list too.
    m.press("right", "enter", "u")
    assert re.search(r"Key delay +off$", m.line()) and "○" not in m.text()
    m.press("esc")
    m.open("Sound", "Sample rate")
    m.press("right", "right")
    assert re.search(r"Period size +1.33 ms \(128 frames\) ●", m.text())
    m.press("u")
    assert re.search(r"Period size +1.45 ms \(64 frames\)$", m.text(), re.M), "the period too"
    m.go("Volume", "up")
    m.press("right", "esc", "u")
    assert "Sound" in m.line() and "●" not in m.line(), "undoes the group"
    assert "Frames and input ●" in m.text()
    m.go("Launch ", "up")
    assert "u undoes all changes" in " ".join(m.text().split())
    m.press("u")
    assert "●" not in m.text()


def left_and_right():
    m = Launcher()
    m.open("Frames and input", "Fresh input")
    m.press("enter")
    assert "off ●" in m.line(), "Enter switches what is on or off"
    m.go("Key delay")
    for _ in range(8):
        m.press("left")
    assert re.search(r"Key delay +off$", m.line()), "stops at the smallest"
    # Presses which arrive together all count, also another key after them.
    os.write(m.fd, (KEYS["right"] * 2 + KEYS["up"]).encode())
    m.wait(lambda: "Update rate" in m.line())
    assert re.search(r"Key delay +0.5 ms", m.text())


def sound_needs_a_device():
    m = Launcher(osu="system", picks={"sample-rate": "96000", "period-size": "64"})
    m.go("Sound")
    m.press("enter")
    for name in ("Card profile", "Volume", "Sample rate", "Period size", "Buffer"):
        m.go(name)
        before = m.line()
        m.press("enter", "right")
        assert m.line() == before and "—" in before and "Only with an ALSA device" in m.text()
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())
    assert "ALSAFORCE_" not in m.text() and m.saved("period-size") == "64"
    # The variables work without one.
    m = Launcher(osu="system", env={"ALSAFORCE_PERIOD": "128"})
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())
    assert "ALSAFORCE_PERIOD=128" in m.text()


def sound_with_a_device():
    m = Launcher(picks={"alsa-device": "Fake,0"})
    m.open("Sound", "ALSA device")
    assert "Fake,0 · Fake Audio: ALC257 Analog" in m.line()
    m.press("enter")
    assert "○ DX1,0" in m.text() and "○ as set in lazer" in m.text()
    m.press("esc")
    m.go("Sample rate")
    m.press("enter")
    assert re.search(r"◉ 44100 Hz +lazer default · ✔ supported", m.text())
    assert re.search(r"○ 192000 Hz +⚠ not supported", m.text())
    m.press("esc")
    m.go("Buffer")
    assert re.search(r"Buffer +4.35 ms \(3 periods\)$", m.line()), m.line()
    m.go("Period size", "up")
    assert re.search(r"Period size +1.45 ms \(64 frames\)$", m.line()), m.line()
    m.press("right", "right", "right")
    assert "10 ms · lazer default" in m.line(), m.line()
    m.go("Buffer")
    assert "20 ms · lazer default" in m.line()
    m.go("Period size", "up")
    m.press("left")
    assert "5.80 ms (256 frames) ●" in m.line()
    m.press("enter")
    lengths = [float(x) for x in re.findall(r"[○◉] ([\d.]+) ms", m.text())]
    assert len(lengths) == 7 and lengths == sorted(lengths), lengths
    m.press("1", "2", "8")
    assert "2.90 ms (128 frames)" in m.text(), "tells the length of what is typed"
    m.press("enter")
    m.go("Buffer")
    assert "8.71 ms (3 periods)" in m.line()


def a_card_can_be_plugged_in_later():
    m = Launcher(osu="system", picks={"alsa-device": "DX1,0"})

    def plug(plugged):
        for name, text, lines in (("cards", CARDS, slice(2, None)), ("pcm", PCMS, slice(0, 2))):
            with open(f"{m.home}/asound/{name}", "w") as f:
                f.write(text if plugged else "".join(text.splitlines(True)[lines]))

    plug(False)
    m.press("enter")
    assert "no playback device DX1,0" in m.text() and "OSU RAN" not in m.text(), m.text()
    m.go("Sound")
    assert "DX1,0" in m.line() and "⚠ not plugged in" in m.line(), m.line()
    m.open("Sound", "ALSA device")
    assert re.search("DX1,0 +⚠ not plugged in", m.line()), m.line()
    m.press("right")
    assert "DX1,0" not in m.line(), m.line()
    m.press("enter")
    assert "DX1,0" not in m.text(), m.text()
    plug(True)
    m.wait(lambda: "DX1,0" in m.text())
    m.go("DX1,0")
    m.press("enter")
    assert "Topping" not in m.line() and "DX1: USB Audio" in m.line(), m.line()
    plug(False)
    m.launch()
    assert "no playback device DX1,0" in m.text(), m.text()
    assert re.search(r"Launch +⚠ cannot start yet$", m.text(), re.M), m.text()
    plug(True)
    m.press("enter")
    m.wait(lambda: "OSU RAN" in m.text())


def tearing_loads_the_other_niri_config():
    class Niri(Launcher):
        def start(self):
            self.script("niri", f'echo "$@" >>{self.home}/niri.log')
            super().start()

    m = Launcher(osu="system")
    m.open("Graphics", "Tearing")
    assert "—" in m.line() and "only in the patched compositor" in m.text().lower(), m.text()
    env = {"OSU_PERF_NIRI_KDL": "/normal.kdl", "OSU_PERF_NIRI_TEARING_KDL": "/tearing.kdl", "OSU_PERF_NIRI_ADAPTIVE_VSYNC_KDL": "/adaptive.kdl"}
    # JIT VSync can stay on, as it pauses while lazer tears.
    for value, config, pacing in (
        ("0", "normal", "1"), ("1", "tearing", "1"), ("1", "tearing", "0"), ("adaptive-vsync", "adaptive", "1"),
    ):
        m = Niri(osu="system", env=env, picks={"tearing": value, "jit-vsync": pacing})
        m.launch()
        m.wait(lambda: "OSU RAN" in m.text())
        with open(m.home + "/niri.log") as f:
            assert f.read() == f"msg action load-config-file --path /{config}.kdl\n"
    for value, text in (("1", "tearing"), ("adaptive-vsync", "Adaptive VSync"), ("0", None)):
        m = Niri(env=env, picks={"tearing": value})
        m.go("Graphics")
        assert (f" · {text}" in m.line()) if text else ("earing" not in m.line()), m.line()
    m = Niri(env=env, picks={"tearing": "adaptive-vsync"})
    m.open("Graphics", "Tearing")
    assert "Adaptive VSync" in m.line(), m.line()
    m.press("enter")
    assert "only late frames tear" in m.text() and "With VRR it does nothing" in " ".join(m.text().split()), m.text()
    m = Niri(env=env, picks={"tearing": "1"})
    m.open("Graphics", "Tearing")
    assert "—" not in m.line() and "JIT VSync can stay on" in " ".join(m.text().split()), m.text()


def usb_1_speed_warns():
    for speed, warns in (("12", True), ("480", False), (None, False)):

        class Usb(Launcher):
            def start(self):
                os.makedirs(self.home + "/sound/card8/device")
                if speed:
                    with open(self.home + "/sound/card8/speed", "w") as f:
                        f.write(speed + "\n")
                super().start()

        m = Usb(picks={"alsa-device": "DX1,0"})
        m.open("Sound", "ALSA device")
        # The doctor tells if another port helps, so this is no warning.
        assert "DX1,0" in m.line() and "UAC1 speed" not in m.text(), (speed, m.text())
        m.press("enter")
        assert ("at UAC1 speed" in " ".join(m.text().split())) == warns, (speed, m.text())
        m.press("esc")
        assert "too short" not in m.text(), "the default period is long enough"
        m.go("Period size")
        m.press("left")
        assert "(32 frames)" in m.line(), m.line()
        assert ("at least 45 frames" in m.text()) == warns, (speed, m.text())


def a_card_which_reads_ahead_warns():
    for device, period, periods, warns in (
        ("0x15e3", "32", "2", True),
        ("0x15e3", "16", "3", True),
        ("0x15e3", "16", "4", False),
        ("0x15e3", "32", "3", False),
        ("0x1234", "32", "2", False),
    ):

        class Amd(Launcher):
            def start(self):
                os.makedirs(self.home + "/sound/card8/device")
                for name, text in (("vendor", "0x1022"), ("device", device)):
                    with open(f"{self.home}/sound/card8/device/{name}", "w") as f:
                        f.write(text + "\n")
                super().start()

        m = Amd(picks={"alsa-device": "DX1,0", "period-size": period, "buffer-periods": periods})
        m.open("Sound", "  Buffer")
        assert ("⚠ too short for this card, try 4 periods" in m.line()) == (warns and periods != "4"), m.line()
        assert ("reads 32 frames ahead" in m.text()) == warns, (device, period, periods, m.text())
        m.go("Period size", "up")
        assert ("⚠ try 16 frames" in m.line()) == (warns and period != "16"), m.line()
        m.press("t")
        m.go("Buffer")
        if warns:
            assert "(4 periods) ●" in m.line() and "(16 frames)" in m.text() and "⚠ t" not in m.text(), m.text()
        assert "t try it" not in m.text(), m.text()


def start_after_a_play(picks=None, **play):
    class Played(Launcher):
        def start(self):
            last = {
                "at": int(time.time()) - 300, "card": "Fake", "device": 0, "rate": 44100, "period": 16, "buffer": 64,
                "seconds": 240, "crackles": 9, "in_maps": 7, "next": [16, 5], "fix_first": [], **play,
            }  # fmt: skip
            with open(self.home + "/.local/state/osu-perf-launcher/last-sound.json", "w") as f:
                json.dump(last, f)
            super().start()

    return Played(picks={"alsa-device": "Fake,0", "period-size": "16", "buffer-periods": "4", **(picks or {})})


def the_last_play_crackled():
    m = start_after_a_play()
    m.go("Sound")
    assert m.line().endswith("1.45 ms buffer  ⚠ last play: 9 crackles"), m.line()
    m.open("Sound", "Buffer")
    assert m.line().endswith("⚠ last play: 9 crackles in 4 min, try 5 periods"), m.line()
    for text in (
        "Last play, 5 minutes ago: lazer", "7× in maps, 2× in menus", "t try it",
        r"now +try\n", r"Period size +16 frames +16 frames\n", r"Buffer +4 periods +5 periods\n",
        r"Hit sounds wait +1\.09 to 1\.45 ms +1\.45 to 1\.81 ms\n", r"late by +1\.09 ms +1\.45 ms\n",
    ):  # fmt: skip
        assert re.search(text, m.text()), (text, m.text())
    m.press("t")
    assert "(5 periods) ●" in m.line() and "last play" not in m.text() and "t try it" not in m.text(), m.text()
    m.press("u")
    assert m.line().endswith("try 5 periods"), m.line()


def the_last_play_shows_only_for_the_same_card_and_settings():
    # And nothing about a file which makes no sense.
    for picks, play in (
        ({"buffer-periods": "3"}, {}), ({"sample-rate": "96000"}, {}), ({"alsa-device": "DX1,0"}, {}), ({}, {"crackles": 0}), ({}, {"in_maps": 0, "map_seconds": 1200}),
        ({}, {"seconds": None}),
    ):  # fmt: skip
        m = start_after_a_play(picks, **play)
        m.open("Sound", "Buffer")
        assert "last play" not in m.text().lower(), (picks, play, m.text())


def the_last_play_tells_what_to_try():
    for play, text, details in (
        ({"seconds": 10, "in_maps": None}, "last play: crackled all the time, try 5 periods", "Hit sounds wait"),
        ({"seconds": 3600, "crackles": 2}, "last play: 2 crackles in 60 min", "That is rare"),
        ({"fix_first": [["Preemption", "voluntary"]]}, "in 4 min, see Doctor", "- Preemption: voluntary"),
        ({"next": None}, "last play: 9 crackles in 4 min", "7× in maps"),
        ({"map_seconds": 180}, "last play: 7 crackles in 3 min of maps, try 5 periods", "7× in maps, 2× in menus"),
        ({"in_maps": 1, "map_seconds": 1200}, "last play: 1 crackle in 20 min of maps", "That is rare"),
        ({"next": [32, 3]}, "in 4 min, try 3 periods", "32 frames"),
    ):
        m = start_after_a_play(**play)
        m.open("Sound", "Buffer")
        assert m.line().endswith(text) and details in m.text(), (play, m.text())
        assert ("t try it" in m.text()) == (", try" in text), m.text()


def period_of_a_picked_card():
    for picks, env in (
        ({}, "ALSAFORCE_PERIOD=64 ALSAFORCE_BUFFER=192"),
        # About as long at a higher rate.
        ({"sample-rate": "48000"}, "ALSAFORCE_PERIOD=64 ALSAFORCE_BUFFER=192"),
        ({"sample-rate": "96000"}, "ALSAFORCE_PERIOD=128 ALSAFORCE_BUFFER=384"),
        ({"period-size": "64", "buffer-periods": "2"}, "ALSAFORCE_PERIOD=64 ALSAFORCE_BUFFER=128"),
        # The lazer default stays when somebody picked it.
        ({"period-size": "unset"}, ""),
        ({"alsa-device": "skip"}, ""),
    ):
        m = Launcher(osu="system", picks={"alsa-device": "Fake,0", **picks})
        m.launch()
        m.wait(lambda: "OSU RAN" in m.text())
        for x in env.split() or ():
            assert re.search(rf"{x}\b", m.text()), (picks, x, m.text())
        assert env or not re.search("ALSAFORCE_(PERIOD|BUFFER)", m.text()), (picks, m.text())


def a_picked_period_keeps_its_buffer():
    m = Launcher(osu="system", picks={"alsa-device": "Fake,0"})
    m.open("Sound", "Period size")
    m.press("left")
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())
    assert "ALSAFORCE_BUFFER=96" in m.text(), m.text()
    assert (m.saved("period-size"), m.saved("buffer-periods")) == ("32", "3")


def sample_rate_of_the_card():
    picks = {"alsa-device": "Fake,0", "sample-rate": "48000"}
    # A busy card does not tell its rates.
    for card in (RATES, BUSY):
        m = Launcher(osu="system", picks=picks, card=card)
        m.launch()
        m.wait(lambda: "OSU RAN" in m.text())
        assert "ALSAFORCE_RATE=48000" in m.text()
    m = Launcher(osu="system", picks={**picks, "sample-rate": "192000"})
    m.launch()
    assert "does not play 192000 Hz (it plays 44100-96000 Hz)" in m.text()


def another_directory_for_the_settings():
    m = Launcher(osu="system", picks={"display-protocol": "x11"})
    assert m.screen.display[0].rstrip() == "osu-perf-launcher"
    assert re.search(r"Graphics +X11", m.text())
    m.quit()
    # A new one has the defaults, and keeps its own settings.
    m.env = {"OSU_PERF_LAUNCHER_CONFIG_DIR": "~/a/b"}
    m.start()
    assert "osu-perf-launcher · ~/a/b" in m.text(), m.text()
    assert re.search(r"Graphics +Wayland", m.text())
    m.open("Extras", "Gamemode")
    m.press("right", "save")
    assert "●" not in m.text()
    m.launch()
    m.wait(lambda: "OSU RAN" in m.text())
    assert os.path.exists(m.home + "/a/b/gamemode") and m.saved("gamemode") is None
    m.env = {}
    m.start()
    assert re.search(r"Graphics +X11", m.text())
    m.quit()


def what_the_launcher_refuses_at_the_start():
    m = Launcher(osu="system")
    m.quit()
    open(m.home + "/file", "w").close()
    for env, error in (
        ({"OSU_PERF_LAUNCHER_CONFIG_DIR": "~/file"}, "~/file is not a directory"),
        ({"OSU_PERF_LAUNCHER_CONFIG_DIR": "~/file/a"}, "cannot make ~/file/a"),
    ):
        done = subprocess.run(
            [LAUNCHER], env={"HOME": m.home, "PATH": os.environ["PATH"], **env}, stdin=subprocess.DEVNULL,
            capture_output=True, text=True, check=False,
        )  # fmt: skip
        assert done.returncode == 1 and error in done.stderr and "Traceback" not in done.stderr, done.stderr


def no_patched_mesa_on_nvidia():
    for gpus, used in (
        ((("amdgpu", True), ("nvidia", False)), True),
        ((("amdgpu", False), ("nvidia", True)), False),
        ((("amdgpu", True), ("nvidia", True)), True),
        ((("nouveau", True),), True),
    ):
        m = Launcher(picks={"patched-mesa": "on"}, gpus=gpus)
        m.go("Graphics")
        assert ("patched Mesa" in m.line()) == used, (gpus, m.line())
        if not used:
            m.open("Graphics", "Patched Mesa")
            assert "Not with the monitor on an NVIDIA card" in m.text(), m.text()


def nvidia_stutter_fix():
    class Plain(Launcher):
        def script(self, name, text):
            super().script(name, text.replace("echo OSU", "echo statistics=$__GL_4718a5.; echo OSU"))

    class Nvidia(Plain):
        def start(self):
            os.makedirs(self.home + "/driver/nvidia", exist_ok=True)
            with open(self.home + "/driver/nvidia/version", "w") as f:
                f.write("NVRM version: NVIDIA UNIX Open Kernel Module\n")
            super().start()

    m = Launcher(osu="system")
    m.open("Graphics", "NVIDIA stutter fix")
    assert "—" in m.line() and "Only with NVIDIA's own driver" in m.text(), m.text()
    # The variable of the driver has the opposite meaning of the row.
    for kind, picks, env, row, value in (
        (Nvidia, {}, {}, "on", "0"),
        (Nvidia, {"nvidia-stutter-fix": "0"}, {}, "off", ""),
        (Nvidia, {}, {"__GL_4718a5": "1"}, "off", "1"),
        (Nvidia, {"nvidia-stutter-fix": "0"}, {"__GL_4718a5": "0"}, "on", "0"),
        (Plain, {}, {}, "—", ""),
    ):
        m = kind(osu="system", picks=picks, env=env)
        m.open("Graphics", "NVIDIA stutter fix")
        assert re.search(rf"NVIDIA stutter fix +{row}\b" if row != "—" else "—", m.line()), m.line()
        m.press("esc")
        assert ("no NVIDIA stutter fix" in m.line()) == (row == "off"), m.line()
        m.launch()
        m.wait(lambda m=m: "OSU RAN" in m.text())
        assert f"statistics={value}." in m.text(), m.text()


def what_is_left_to_build():
    for nix, text in (
        ("", "✔ ready"),
        (ONE_DOWNLOAD, "↓ download 271.7 MiB"),
        (TWO_DOWNLOADS, "↓ download 1.4 GiB"),
        (BUILDS % 2 + OSU_BUILD + SMALL_BUILD, r"build lazer \(1-2 min\)"),
        (BUILDS % 2 + SMALL_BUILD * 2, "a short build"),
    ):
        m = Launcher(nix=nix)
        assert re.search(f"Launch +{text}$", m.text(), re.M), text
        # Also after the help was drawn.
        m.go("Sound")
        m.press("enter", "esc")
        assert re.search(f"Launch +{text}$", m.text(), re.M), text


def each_osu_tells_what_is_left_to_build():
    # Also the ones which are not picked.
    for osu in ("system", "official", "tachyon", "log", "log+perf"):
        m = Launcher(osu=osu, nix=ONE_DOWNLOAD)
        m.go("Version ")
        m.press("enter")
        m.wait(lambda m=m: "checking" not in m.text())
        for name in ("official lazer (nix)", "official tachyon (nix)", "patched lazer [+log]", "patched lazer [+log, +perf]"):
            assert re.search(f"[○◉] {re.escape(name)} .*↓ download 271.7 MiB", m.text()), (osu, name)


def the_doctor_leaves_the_menu_and_the_scrollback():
    m = Launcher(osu="system", rows=20)
    m.go("Doctor")
    raw, feed = [], m.stream.feed
    m.stream.feed = lambda data: (raw.append(data), feed(data))
    os.write(m.fd, KEYS["enter"].encode())
    m.wait(lambda: "enter back" in m.text())
    # pyte has no second screen, so look at what the terminal gets.
    sent = b"".join(raw)
    assert sent.count(b"\x1b[?1049h") == 1 and b"\x1b[?1049l" not in sent
    assert "System" in m.text() and re.search(r"18/\d+ • ↑↓ scroll • r check again • enter back$", m.text(), re.M), m.text()
    raw.clear()
    os.write(m.fd, KEYS["down"].encode())
    m.wait(lambda: "19/" in m.text())
    # The place in the output stays.
    raw.clear()
    os.write(m.fd, b"r")
    m.wait(lambda: "checking…".encode() in b"".join(raw) and re.search(r"19/\d+ • ", m.text()))
    os.write(m.fd, b"\x1b[F")
    m.wait(lambda: "Not checked here" in m.text() or "Display:" in m.text())
    os.write(m.fd, KEYS["esc"].encode())
    m.wait(lambda: b"\x1b[?1049l" in b"".join(raw))
    m.screen.reset()
    m.press("up", "down")
    assert "› Doctor" in m.text()


def esc_goes_back_to_launch():
    m = Launcher()
    m.open("Sound", "ALSA device")
    m.press("enter", "esc")
    assert "ALSA device" in m.line()
    m.press("esc")
    assert "› Sound" in m.line()
    m.press("esc")
    assert "› Launch  " in m.line() and "Ctrl+Q quits" not in m.text()
    m.press("esc")
    assert "› Launch  " in m.line() and "Ctrl+Q quits" in m.text()
    m.go("Launch with live view")
    m.press("esc")
    assert "› Launch  " in m.line()


def what_the_live_view_has_to_download():
    live_build = "  /nix/store/x-osu-perf-live-0.1.0.drv\n"
    for nix, text in (
        ("", ""),
        (ONE_DOWNLOAD, " +↓ download 271.7 MiB"),
        (
            BUILDS % 2 + SMALL_BUILD + live_build + ONE_DOWNLOAD,
            r" +↓ download 271.7 MiB; build the live view \(about 1 min\)",
        ),
    ):
        m = Launcher(nix=nix)
        m.wait(lambda m=m, text=text: re.search(f"Launch with live view{text}$", m.text(), re.M))
        m.go("Launch with live view")
        assert ("Rust compiler" in m.text()) == bool(nix)


TESTS = [
    launch_saves_and_quit_does_not, ctrl_s_saves, starts_on_an_empty_screen, the_line_along_a_group_has_one_color, layout, only_the_name_is_highlighted,
    no_gray_values_osu, no_gray_values_graphics, no_gray_values_sound, no_gray_values_input,
    no_gray_values_extras, no_gray_summaries,
    blue_differs_from_the_defaults, choices_which_ask_have_a_dot, list_of_choices,
    summary_names_the_mesa_fixes_which_are_off, forced_vram_alloc_has_a_command_to_check, no_patched_mesa_on_nvidia, nvidia_stutter_fix, summary_has_the_buffer_of_the_card, card_profiles_are_named_by_their_outputs,
    settings_of_osu_which_turn_off_the_pacing,
    sources, local_clones_need_git, deadline_of_the_compositor, each_osu_tells_what_is_left_to_build, undo, key_delay_warns, late_cursor,
    enter_opens_and_closes_each_group, list_of_an_unused_setting_closes, an_empty_line_ends_each_open_list, each_open_list_has_an_arrow,
    failed_check_shows_the_reason, the_builds_of_lazer, the_official_lazer_shows_its_version, lazer_for_profiling_has_only_the_frame_log, the_live_view_turns_on_the_frame_log, the_slice_is_for_the_official_lazer, exact_timers, system_osu_is_missing, lazer_of_a_typed_path, lazer_of_the_aur, lazer_of_a_desktop_file, lazer_of_flathub,
    left_and_right, the_doctor_leaves_the_menu_and_the_scrollback, esc_goes_back_to_launch, sound_needs_a_device, sound_with_a_device, a_card_can_be_plugged_in_later, a_jack_can_be_plugged_in_later, tearing_loads_the_other_niri_config, usb_1_speed_warns, a_card_which_reads_ahead_warns, the_last_play_crackled, the_last_play_shows_only_for_the_same_card_and_settings, the_last_play_tells_what_to_try, period_of_a_picked_card, a_picked_period_keeps_its_buffer, sample_rate_of_the_card,
    the_picked_card_profile_is_turned_on, another_directory_for_the_settings, what_the_launcher_refuses_at_the_start, what_is_left_to_build, what_the_live_view_has_to_download, the_card_is_held_while_osu_runs,
    the_card_is_taken_after_the_live_view_is_built, the_card_profile_needs_the_tools_of_pipewire,
]  # fmt: skip


def run(name):
    """Runs a test -> its error, or nothing."""
    started = []
    start = Launcher.start

    def keep(self):
        started.append(self)
        start(self)

    Launcher.start = keep
    try:
        globals()[name]()
    except Exception:
        screen = started[-1].text().rstrip() if started else ""
        return f"{traceback.format_exc()}\nThe screen:\n{screen}\n"
    finally:
        for m in started:
            try:
                os.kill(m.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            shutil.rmtree(m.home, ignore_errors=True)
    return ""


if __name__ == "__main__":
    LAUNCHER = sys.argv[1]
    names = [name for name in sys.argv[2:] if name != "-v"] or [test.__name__ for test in TESTS]
    with multiprocessing.get_context("fork").Pool(min(len(names), os.cpu_count() or 1)) as pool:
        errors = pool.map(run, names, chunksize=1)
    for name, error in zip(names, errors):
        print(f"{'FAIL' if error else 'ok  '} {name}\n{error}", end="" if error else "")
    sys.exit(any(errors))
