"""Building lazer and Mesa with the system's nix, and what a build has to do first."""

import os
import re
import shutil
import subprocess
import tempfile
from dataclasses import dataclass

import system
from common import GREEN, RESET, SELF_FLAKE, STATE, YELLOW, die, have_terminal, info, notify, read_file
from settings import NOT_INSTALLED, SETTINGS, is_built, lazer_path, newest

MESA_FILE = "share/glvnd/egl_vendor.d/50_mesa.json"


def mesa_fixes(picks):
    """The fixes picked for the patched Mesa, as in the names of its flake outputs."""
    names = (("trim", "mesa-stutter-fix"), ("scanout", "mesa-direct-scanout-fix"), ("vram", "mesa-force-vram"))
    fixes = [fix for fix, id in names if picks[id] == "1"]
    return "-".join(fixes) or "none"


def patches_mesa(picks):
    return picks.applies("patched-mesa") and picks["patched-mesa"] != "off"


def needs_driver(picks):
    """Whether lazer needs Mesa from Nix. An installed lazer uses the driver of its system."""
    return is_built(picks) and system.lacks_driver()


def build_args(picks):
    """The flake outputs to build, first lazer and then Mesa, and the options for nix."""
    outputs, options = [], []
    # The locked nixpkgs changes rarely, so lazer is not rebuilt after each update of the system.
    if system.needs_system_nixpkgs():
        options += ["--override-input", "nixpkgs", "nixpkgs"]
    if picks["lazer-build"] == "log+perf":
        outputs.append("osu-source")
        for id in ("lazer-source", "framework-source"):
            options += SETTINGS[id].overrides(picks[id])
    elif picks["lazer-build"] == "log":
        outputs.append("osu-frame-log")
    elif picks["lazer-build"] in ("official", "tachyon"):
        outputs.append("osu-release" if picks["lazer-build"] == "official" else "osu-tachyon")
        options += newest("lazer-tracking")
    if patches_mesa(picks):
        outputs.append(f"mesa-fix-{mesa_fixes(picks)}")
    elif needs_driver(picks):
        outputs.append("mesa")
    if outputs and not shutil.which("nix"):
        die("nix not found: osu-perf builds lazer with the system's nix")
    return outputs, options


def installables(outputs):
    return [f"{SELF_FLAKE}#{output}^out" for output in outputs]


# --- estimates ------------------------------------------------------------------


class Estimates:
    """What a build needs, from a dry run of nix. The dry runs go on in the background, so that the screen stays
    usable: one per combination of build picks, whose result is kept."""

    BUILD_IDS = (
        "lazer-build", "lazer-source", "framework-source",
        "patched-mesa", "mesa-stutter-fix", "mesa-direct-scanout-fix", "mesa-force-vram",
    )  # fmt: skip

    def __init__(self):
        self.results = {}
        self.releases = {}  # key: the version of the official lazer
        self.running = {}  # key: (process, file of its log, file of its output)
        self.launch_key = None

    def key(self, picks, only_osu):
        return only_osu, *(picks[id] if picks.applies(id) else None for id in self.BUILD_IDS)

    def start(self, picks, only_osu=False):
        """Starts the check, unless it is known or running."""
        key = self.key(picks, only_osu)
        if key in self.results or key in self.running:
            return
        outputs, options = build_args(picks)
        if only_osu:
            outputs = [output for output in outputs if output.startswith("osu-")]
        if outputs:
            self.check(key, outputs, options)
        else:
            self.results[key] = "nothing to build"

    def check(self, key, outputs, options=()):
        log, out = tempfile.TemporaryFile(), tempfile.TemporaryFile()
        command = ["nix", "build", "--dry-run", "--json", *installables(outputs), *options]
        process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=out, stderr=log)
        self.running[key] = process, log, out

    def stop(self, *keys):
        for key in keys or list(self.running):
            if key in self.running:
                process, *_ = self.running.pop(key)
                process.terminate()
                process.wait()

    def poll(self):
        """Keeps the results of the checks which are done. Returns whether there are any."""
        done = [key for key, (process, *_) in self.running.items() if process.poll() is not None]
        for key in done:
            process, log, out = self.running.pop(key)
            log.seek(0)
            out.seek(0)
            # The paths of the build have the version in their names, also before it is downloaded.
            if release := re.search(r"-osu-lazer-bin-(\d[\d.]*)", out.read().decode(errors="replace")):
                self.releases[key] = release[1]
            text = log.read().decode(errors="replace")
            self.results[key] = parse_estimate(text) if process.returncode == 0 else estimate_error(text)
        return bool(done)

    def text(self, picks, only_osu=False):
        """The estimate with signs: a green check for what is built, a yellow arrow for a download. Empty if
        there is none."""
        key = self.key(picks, only_osu)
        if key in self.running:
            return "checking…"
        return self.with_sign(self.results.get(key, ""))

    def release(self, picks):
        """The version of the official lazer, e.g. 2026.1223.1. Empty until the check is done, or if it failed."""
        return self.releases.get(self.key(picks, True), "")

    @staticmethod
    def with_sign(text):
        if text in ("built already", "nothing to build"):
            return f"{GREEN}✔{RESET} ready"
        return f"{YELLOW}↓{RESET} {text}" if text.startswith("download") else text

    def for_live_view(self):
        """What the live view has to do first, or "" if nothing. The doctor builds it with the locked nixpkgs."""
        if "live" not in self.results and "live" not in self.running and shutil.which("nix"):
            self.check("live", ["live"])
        text = self.results.get("live", "")
        return "" if text == "built already" else self.with_sign(text)

    def for_launch(self, picks):
        """What Launch has to do first."""
        # A change of the build picks stops the check of the picks before.
        key = self.key(picks, False)
        if self.launch_key not in (None, key):
            self.stop(self.launch_key)
        self.launch_key = key
        self.start(picks)
        return "checking if lazer has to be built…" if key in self.running else self.text(picks)


def parse_estimate(log):
    """The estimate from the log of a dry run. Nix knows download sizes, but not the sizes of what it builds:
    those get rough build times instead."""
    builds = re.search(r"^th(?:is|ese \d+) derivations? will be built:\n((?:  .*\n?)*)", log, re.MULTILINE)
    names, others = [], False
    for name in re.findall(r"^  /nix/store/[^-]*-(.*)\.drv$", builds[1] if builds else "", re.MULTILINE):
        if name.startswith("mesa-"):
            names.append("Mesa (5-20 min)")
        elif re.fullmatch("osu-lazer-.*-(source|frame-log)", name):
            names.append("lazer (1-2 min)")
        elif name.startswith("osu-perf-live-"):
            names.append("the live view (about 1 min)")
        else:
            others = True  # wrappers and the like: seconds
    fetch = re.search(r"^th(?:is|ese \d+) paths? will be fetched \((.*?) download", log, re.MULTILINE)
    todo = [f"download {fetch[1]}"] if fetch else []
    if names:
        todo.append(f"build {', '.join(names)}")
    elif others:
        todo.append("a short build")
    return "; ".join(todo) or "built already"


def estimate_error(log):
    lines = [line.strip() for line in log.strip().split("\n")]
    # With a trace, the first "error:" stands alone, and the reason is in the last one.
    errors = [line for line in lines if re.match("error: *[^ ]", line)]
    line = errors[-1] if errors else lines[-1]
    return f"not checked: {line.removeprefix('error:').strip()}"


# --- the build --------------------------------------------------------------------


@dataclass
class Build:
    osu: str  # the program
    mesa: str = ""  # the patched Mesa
    driver: str = ""  # Mesa from Nix, for systems where lazer finds no other one


def build(picks):
    """Builds the picked lazer (and Mesa). The state directory keeps a GC root of the newest build of each kind
    (osu-source, osu-frame-log, osu-release, osu-tachyon, and each Mesa: mesa-fix-trim, …), so a garbage collection
    keeps them all, and switching between them does not rebuild."""
    outputs, options = build_args(picks)
    installed = "" if is_built(picks) else lazer_path(picks) or system.installed_lazer()
    if installed is None:
        die(NOT_INSTALLED)
    if not outputs:
        return Build(installed)

    os.makedirs(STATE, exist_ok=True)
    command = ["nix", "build", "--print-out-paths", "--no-link", *installables(outputs), *options]
    if system.needs_system_nixpkgs():
        info(f"with the system's nixpkgs: {system.needs_system_nixpkgs()}")
    info(f"building: {' '.join(command)}")
    # One path per output, in their order.
    built = dict(zip(outputs, run_build(command).split()))
    keep_builds(built)
    osu, mesa = installed, ""
    for output, path in built.items():
        if output.startswith("osu-"):
            osu = f"{path}/bin/osu!"
            if not os.access(osu, os.X_OK):
                die(f"the build has no bin/osu!: {path}")
        else:
            mesa = path
    if patches_mesa(picks) and not os.access(f"{mesa}/{MESA_FILE}", os.R_OK):
        die(f"the patched Mesa has no {mesa}/{MESA_FILE}")
    return Build(osu, mesa if patches_mesa(picks) else "", mesa if needs_driver(picks) else "")


def build_live_view():
    """The path of the live view, or "" if it cannot be built: lazer also runs without it."""
    info("getting the live view: the first time, this downloads the Rust compiler and takes some minutes")
    command = ["nix", "build", "--print-out-paths", "--no-link", *installables(["live"])]
    done = subprocess.run(command, stdout=subprocess.PIPE, text=True, check=False)
    if done.returncode != 0:
        return ""
    path = done.stdout.strip()
    keep_builds({"live": path})
    return path


def run_build(command):
    if have_terminal():
        done = subprocess.run(command, stdout=subprocess.PIPE, text=True, check=False)
        if done.returncode != 0:
            die("the build failed")
        return done.stdout
    # Without a terminal the build is invisible: tell when it takes a while, and when it fails.
    log_path = f"{STATE}/build.log"
    with open(log_path, "wb") as log:
        process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=log, text=True)
        try:
            out = process.communicate(timeout=3)[0]
        except subprocess.TimeoutExpired:
            notify("Building lazer…", f"The log is in {log_path}")
            out = process.communicate()[0]
    if process.returncode != 0:
        notify("-u", "critical", "lazer build failed", "\n".join(read_file(log_path).split("\n")[-6:]))
        die(f"the build failed; see {log_path}")
    return out


def keep_builds(built):
    """Makes the outputs GC roots in $STATE/gc-roots, named after them."""
    roots = f"{STATE}/gc-roots"
    os.makedirs(roots, exist_ok=True)
    for output, path in built.items():
        command = ["nix", "build", "--out-link", f"{roots}/{output}", path]
        if subprocess.run(command, stderr=subprocess.DEVNULL, check=False).returncode != 0:
            info(f"warning: cannot keep {output} from garbage collection")
