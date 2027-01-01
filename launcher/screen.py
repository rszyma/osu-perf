"""The one screen of the launcher: its rows, and what the keys do. Each group of settings opens below its row,
one at a time, and so do the choices of a setting."""

import os
import re

import crackles
import sound
import system
from build import Estimates
from common import (
    CONFIG_DIR, DIM, DOCTOR, DOT, GRAY, HOME, RESET, STATE, YELLOW, capitalized, output_of, read_line, sign, tilde, warn, write_line,
)  # fmt: skip
from menu import Row
from picks import Picks
from settings import DEFAULT_PERIOD_MS, PAGES, SETTINGS, about_text, kind_of_lazer, page_settings, summary_line

CHANGED = f" {YELLOW}●{RESET}"
RAIL = f"\x1b[38;5;240m│{RESET} "  # the line along an open group
SELECTED = "◉ "
OTHER = f"{GRAY}○{RESET} "
ASKS = f"{GRAY}·{RESET} "  # the mark of a choice which asks for a value, in place of the radio button
TYPED = "<typed>"
LAZER_PATH = f"{STATE}/lazer-path"  # the last typed one


def choice(value):
    """The key of the row of a choice."""
    return f"choice:{value}"


def build_row(value):
    """The key of the row of a build of lazer. A typed path and the question for it share one."""
    return f"build:{'<path>' if value.startswith('path:') else value}"


def column(setting):
    """Where the values start. The sources are below a build, so they are further to the right."""
    return 26 if setting.page == "version" else 24


def with_gap(rows):
    """The rows and an empty one, unless they end with one already."""
    gap = RAIL.rstrip()
    return rows if rows[-1].label == gap else [*rows, Row(gap)]


def mark(value, current):
    return ASKS if value.startswith("<") else SELECTED if value == current else OTHER


class Screen:
    def __init__(self, terminal, picks):
        self.terminal, self.picks = terminal, picks
        self.estimates = Estimates()
        self.device_watch = sound.DeviceWatch()
        self.live_view = False
        self.at = "launch"  # the key of the row with the cursor
        self.status = ""  # shows once, below the title
        self.page = ""  # the open group
        self.open = ""  # the setting whose choices show below its row
        self.open_choices = []
        self.typed = ""  # into the open list: a number

    def run(self):
        """Shows the screen until the user picks Launch: fails on Ctrl+Q. The cursor starts on Launch, so Enter
        builds and starts lazer with the remembered picks."""
        self.terminal.take()
        first = True
        while True:
            # Another setting can make the one with the open list unused.
            if self.open and not self.picks.applies(self.open):
                self.open = ""
            rows = self.rows()
            # The header keeps its height, so the rows do not move.
            directory = f" · {tilde(CONFIG_DIR)}" if CONFIG_DIR else ""
            header = [f"osu-perf-launcher{directory}", self.status.replace("\n", "; ")]
            self.status = ""
            typing = "[0-9]" if self.open and SETTINGS[self.open].range else ""
            # Keys pressed before the first frame, such as Enter while nix still downloads the launcher, would
            # start lazer before anyone sees the menu.
            if first:
                self.terminal.drop_keys()
                first = False
            action, self.at = self.terminal.menu(
                self.hint(typing), header, self.at, rows, typing=typing, poll=self.poll
            )
            if action == "quit":
                self.terminal.erase()
                return False
            if self.handle(action):
                self.terminal.erase()
                return True

    # --- the rows -----------------------------------------------------------------

    def hint(self, typing):
        if self.open:
            hint = f"↑↓ move • enter pick{' • 0-9 type a number' if typing else ''} • esc close"
        elif self.page == "version":
            hint = "↑↓ move • enter pick • esc close"
        elif self.page:
            tip = " • t try it" if self.to_try() else ""
            hint = f"↑↓ move • ←→ change • enter open{tip} • esc close"
        else:
            hint = "↑↓ move • enter open"
        return f"{hint}{' • u undo' if self.picks.changed() else ''} • ctrl+q quit"

    def to_try(self):
        """The period and the number of periods which t sets, or None."""
        advice = crackles.advice(self.picks) if self.page == "sound" else None
        return advice and advice.next

    def rows(self):
        live_about = "Starts lazer, and shows here what makes it stutter."
        if self.estimates.for_live_view():
            live_about += " The first time, it needs the Rust compiler."
        # The rows which stand for no setting undo all.
        undo = " u undoes all changes." if self.picks.changed() else ""
        to_do, live_to_do = self.estimates.for_launch(self.picks), self.estimates.for_live_view()
        if self.picks.problems():
            # Launch tells the whole reason.
            missing = kind_of_lazer(self.picks) == "missing"
            to_do = live_to_do = warn("pick another version first" if missing else "cannot start yet")
        # Launch comes first, so that an open group does not move it.
        rows = [
            Row(f"{'Launch':<25} {to_do}", "launch", f"Starts lazer.{undo}"),
            Row(f"{'Launch with live view':<25} {live_to_do}".rstrip(), "launch_live", live_about + undo),
            Row("Doctor", "doctor", "Checks the settings of the system and the running game."),
            Row(""),
        ]
        for page in PAGES:
            rows += self.page_rows(page)
        keys = os.environ.get("OSU_PERF_LAUNCHER_KEYS")
        if keys:
            rows += [Row(""), Row(f"{GRAY}{keys}{RESET}")]
        return rows

    def page_rows(self, page):
        settings = page_settings(page)
        changed = self.picks.changed([setting.id for setting in settings])
        title = f"{PAGES[page]}{CHANGED if changed else ''}" + " " * (26 - len(PAGES[page]) - (2 if changed else 0))
        key = f"page:{page}"
        if page == self.page:
            rows = [Row(f"{title}{GRAY}▾{RESET}", key, "Enter closes the group.")]
            if page == "version":
                return with_gap(rows + self.build_rows())
            for setting in settings:
                rows.append(self.setting_row(setting))
                if self.open == setting.id:
                    rows += self.choice_rows(setting)
            return with_gap(rows)
        line, about = title + summary_line(page, self.picks), "Enter shows the settings."
        if page == "version":
            about = "Which lazer to run. Enter shows the choices."
        for setting in settings:
            problem = self.warning(setting)
            advice = crackles.advice(self.picks) if setting.id == "buffer-periods" else None
            if advice:
                line += f"  {warn(advice.short)}"
                break
            # Only what is wrong: the open group also tells what works.
            if "⚠" not in problem:
                continue
            if setting.id == "jit-vsync":
                # The line names several settings.
                problem = problem.replace("⚠ ", "⚠ JIT VSync ")
            if setting.id == "card-profile":
                name = setting.label(self.picks[setting.id], self.picks)
                problem = problem.replace("⚠ not", f"⚠ {name} not")
            if setting.id in ("lazer-build", "jit-vsync", "card-profile") or self.is_unplugged(setting):
                line += f"  {problem}"
            else:
                # The text is long, and shows below while the cursor is here.
                line += f"  {sign(problem)}"
                about += f"\n{problem}"
            break
        return [Row(line, key, about)]

    def build_rows(self):
        """The builds of lazer, which show without a row of their own, and the sources below the build of them."""
        setting, picks, rows = SETTINGS["lazer-build"], self.picks, []
        width = max(len(setting.label(value, picks)) for value in setting.values)
        for value in setting.values:
            fact = setting.fact(value, picks)
            if value != "system":
                other = picks.with_value(setting.id, value)
                self.estimates.start(other, only_osu=True)  # another source needs another build
                if release := self.estimates.release(other):
                    fact += f" ({release})"
                fact = DOT.join(filter(None, [fact, self.estimates.text(other, only_osu=True)]))
            label = f"{mark(value, picks[setting.id])}{setting.label(value, picks):<{width}}  {GRAY}{fact}{RESET}"
            rows.append(Row(f"{RAIL}{label}", build_row(value), setting.describe(value, picks)))
        for id in ("lazer-source", "framework-source"):
            # They are for the last build, and show only when it is picked.
            if picks.applies(id):
                rows.append(self.setting_row(SETTINGS[id]))
                if self.open == id:
                    rows += self.choice_rows(SETTINGS[id])
        value = self.typed_lazer()
        label = f"{mark(value, picks[setting.id])}{setting.label(value, picks):<{width}}  {GRAY}{setting.fact(value, picks)}{RESET}"
        rows.append(Row(f"{RAIL}{label}", build_row(value), setting.describe(value, picks)))
        legend = [Row(f"{RAIL}  {GRAY}{word:<12}{meaning}{RESET}") for word, meaning in setting.legend]
        return with_gap(rows) + legend

    def warning(self, setting):
        return setting.warning(self.picks) if self.picks.applies(setting.id) else ""

    def is_unplugged(self, setting):
        """Whether it is the sound card, and not there. Its other warnings are too long for a row."""
        return setting.id == "alsa-device" and self.picks["alsa-device"] not in ("skip", *sound.DEVICE_NAMES)

    def setting_row(self, setting):
        picks, id = self.picks, setting.id
        title, text = f"{RAIL}{setting.row:<{column(setting) - 1}} ", about_text(setting)
        unused = setting.unused_because(picks)
        # Rows which the other picks make unused stay, greyed out, so rows do not come and go. They have no value
        # to show.
        if unused:
            value = "—"
            if id == "buffer-periods" and picks.applies("period-size"):
                # lazer asks for 10 ms, and BASS makes it at least two periods.
                value = f"{2 * DEFAULT_PERIOD_MS} ms · lazer default"
            # The line along the group keeps its color.
            label = f"{title}{value}".removeprefix(RAIL)
            about = f"{capitalized(unused)}\n\n{GRAY}{text}\n\n{setting.explain(picks)}"
            return Row(f"{RAIL}{DIM}{label}{RESET}", id, about)

        value, extra = setting.label(picks[id], picks), ""
        if picks[id] == "unset":
            extra = "lazer default"
        elif picks[id] == "locked":
            value = setting.place("locked")  # the usual source needs no name here
        elif hasattr(setting, "place") and not picks[id].startswith("ref:"):
            extra = setting.place(picks[id])
        elif id == "alsa-device" and picks[id] != "skip":
            extra = setting.fact(picks[id], picks) if "⚠" not in setting.fact(picks[id], picks) else ""
        is_open = self.open == id
        # Like an open group: the list below has the value and its warning.
        label = f"{title}{GRAY}▾{RESET}" if is_open else f"{title}{picks.color(id)}{value}{RESET}"
        if extra and not is_open:
            label += f"{DOT}{extra}{RESET}"
        if picks[id] != picks.saved[id]:
            label += CHANGED
        problem = self.warning(setting)
        if is_open:
            pass
        elif setting.warns_in_row or self.is_unplugged(setting):
            label += f"  {problem}" if problem else ""
            problem = setting.solution() if problem and id == "jit-vsync" else ""
        elif "⚠" in problem:
            label += f"  {sign(problem)}"
        about = f"{text}\n{problem}" if problem else text
        advice = crackles.advice(picks) if id in ("period-size", "buffer-periods") else None
        if advice and id == "buffer-periods":
            label += f"  {warn(advice.text)}"
            about += f"\n\n{advice.details}"
        elif advice and advice.next and advice.next[0] != int(picks["period-size"]):
            label += f"  {warn(f'try {advice.next[0]} frames')}"
            about += f"\n\n{advice.details}"
        if picks.lock(id):
            about += f"\n\nfixed: {picks.lock(id)}"
        return Row(label, id, f"{about}\n\n{GRAY}{setting.explain(picks)}")

    def choice_rows(self, setting):
        picks, rows = self.picks, []
        names = [
            (f"{self.typed}▏" if self.typed else "other") if value == TYPED else setting.name(value, picks)
            for value in self.open_choices
        ]
        width = max(map(len, names))
        for value, name in zip(self.open_choices, names):
            if value == TYPED:
                fact = f"type a number, {setting.range.replace('..', ' to ')}"
                valid = setting.valid(self.typed)
                about = setting.label(self.typed, picks) if valid else ""
            else:
                fact, about = setting.fact(value, picks), setting.describe(value, picks)
            label = f"{RAIL}{'':{column(setting) - 2}}{mark(value, picks[setting.id])}{name:<{width}}  {GRAY}{fact}{RESET}"
            if setting.help:
                about += ("\n\n" if about else "") + GRAY + setting.help
            rows.append(Row(label, choice(value), about))
        return with_gap(rows)

    # --- the keys -----------------------------------------------------------------

    def handle(self, action):
        """Does what the key is for. Returns whether lazer launches."""
        at = self.at
        if action == "esc":
            self.close()
        elif action == "refresh":
            pass
        elif action == "save":
            self.picks.remember()
            self.load()
            self.status = "saved"
        elif self.open and action == "backspace":
            self.type(self.typed[:-1])
        elif len(action) == 1:
            self.type(self.typed[:5] + action)
        elif action == "undo":
            self.undo()
        elif action == "try":
            self.try_advice()
        elif at.startswith("launch"):
            return action == "enter" and self.launch()
        elif at == "doctor":
            if action == "enter":
                self.terminal.show([DOCTOR])
        elif at.startswith("page:"):
            page = at.removeprefix("page:")
            if page == self.page and action in ("enter", "left"):
                self.page = self.open = ""
            elif action in ("enter", "right"):
                self.page, self.open = page, ""
        elif at.startswith("build:"):
            if action == "enter":
                value = at.removeprefix("build:")
                if value == "<path>":
                    value = self.typed_lazer()
                    if value in ("<path>", self.picks["lazer-build"]):
                        value = self.ask_path()
                if value:
                    self.status = self.picks.set("lazer-build", value) or self.status
            elif action == "left":
                self.at, self.page, self.open = f"page:{self.page}", "", ""
        elif at.startswith("choice:"):
            if action == "left" or action == "enter" and self.pick(self.open, at.removeprefix("choice:")):
                self.close()
        # Greyed-out rows keep their value until they apply again; their text says why.
        elif self.picks.applies(at):
            if action == "enter" and self.open == at:
                self.open = ""
            elif action == "enter":
                self.open_list(at)
            elif action in ("left", "right"):
                self.step(at, action)
                # Held down on a slow computer, presses pile up: they all count before the next frame.
                while self.terminal.key_waits():
                    key = self.terminal.read_key()
                    if key != action:
                        self.terminal.next_key = key
                        break
                    self.step(at, action)
        return False

    def poll(self):
        """Whether something changed while no key was pressed."""
        devices = self.refresh_devices()
        profiles = self.refresh_profiles()
        return self.estimates.poll() or devices or profiles

    def refresh_devices(self):
        """Looks for cards which were plugged in or out. Returns whether there are any."""
        if not sound.refresh_devices():
            return False
        self.picks.forget_card()
        if self.open == "alsa-device":
            self.open_choices = SETTINGS["alsa-device"].choices(self.picks)
        return True

    def refresh_profiles(self):
        """Looks for a jack which was plugged in or out. Returns whether that changed the profiles."""
        if not self.picks.applies("card-profile") or not self.device_watch.changed():
            return False
        before = self.picks.card.__dict__.pop("profiles", None)
        if self.picks.card.profiles == before:
            return False
        if self.open == "card-profile":
            self.open_choices = SETTINGS["card-profile"].choices(self.picks)
        return True

    def launch(self):
        self.refresh_devices()  # it can be unplugged since the last key
        problems = self.picks.problems()
        self.live_view = self.at == "launch_live"
        self.status = "\n".join(problems)
        return not problems

    def close(self):
        """Closes the innermost thing which is open. With nothing open, goes to Launch."""
        if self.open:
            self.at, self.open = self.open, ""
        elif self.page:
            self.at, self.page = f"page:{self.page}", ""
        elif self.at != "launch":
            self.at = "launch"
        else:
            # Esc is easy to press once too often on the way back from a list.
            self.status = "Ctrl+Q quits"

    def type(self, text):
        self.typed = text
        self.at = choice(TYPED)

    def try_advice(self):
        """Sets the period and the buffer which the warning about crackles names."""
        if self.to_try():
            period, periods = self.to_try()
            self.picks.set("period-size", str(period))
            self.picks.set("buffer-periods", str(periods))
            self.status = f"set the period to {period} frames and the buffer to {periods} periods"
            if self.open:
                self.at, self.open = self.open, ""

    def undo(self):
        """Sets what the row stands for back to the values of the last launch: a setting, a group, or all."""
        target = self.open if self.at.startswith("choice:") else self.at
        if target.startswith("build:"):
            target = "lazer-build"
        if target.startswith("page:"):
            ids = [setting.id for setting in page_settings(target.removeprefix("page:"))]
        else:
            ids = [target] if target in SETTINGS else list(SETTINGS)
        if self.picks.changed(ids):
            self.picks.undo(ids)
        elif self.picks.changed():
            self.status = "nothing changed here: u on Launch undoes all changes"
        if self.at.startswith("choice:"):
            self.at, self.open = target, ""
        elif self.at.startswith("build:"):
            self.at = build_row(self.picks["lazer-build"])

    # Settings.

    def locked(self, id):
        if self.picks.lock(id):
            self.status = f"{SETTINGS[id].title}: {self.picks.lock(id)}"
        return bool(self.picks.lock(id))

    def open_list(self, id):
        """Shows the choices of the setting, with the cursor on the current one."""
        setting = SETTINGS[id]
        if setting.switches:
            self.step(id, "right")
        elif not self.locked(id):
            if id == "card-profile":
                self.picks.card.__dict__.pop("profiles", None)  # PipeWire may have others by now
            self.open, self.typed = id, ""
            self.open_choices = setting.choices(self.picks) + ([TYPED] if setting.range else [])
            self.at = choice(self.picks[id])

    def step(self, id, direction):
        """Sets the setting to the one before or after its value, of the choices which ask for nothing."""
        if self.locked(id):
            return
        setting = SETTINGS[id]
        values = [value for value in setting.choices(self.picks) if not value.startswith("<")]
        index = 0
        if self.picks[id] in values:
            index = values.index(self.picks[id]) + (1 if direction == "right" else -1)
            # Numbers stop at the smallest and the largest one. The others go around.
            if setting.range and index not in range(len(values)):
                return
        self.status = self.picks.set(id, values[index % len(values)]) or self.status

    def pick(self, id, value):
        """Sets the setting to one of its choices, and asks for what it needs. Fails if the old value stays."""
        setting = SETTINGS[id]
        if value == TYPED:
            value = self.typed
            if not setting.valid(value):
                self.status = f"{setting.title}: type a number, {setting.range.replace('..', ' to ')}"
                return False
        elif value == "<cmd>":
            value = self.ask_command(setting)
        elif value == "<ref>":
            value = self.ask_ref(setting)
        elif value in ("<tree>", "<branch>"):
            value = self.ask_clone(setting, value)
        if not value:
            return False
        self.status = self.picks.set(id, value) or self.status
        return True

    def typed_lazer(self):
        """The typed path which is picked, else the last one, else the question for it."""
        if self.picks["lazer-build"].startswith("path:"):
            return self.picks["lazer-build"]
        path = read_line(LAZER_PATH)
        return f"path:{path}" if path else "<path>"

    def ask_path(self):
        """The path of a lazer. The last typed one is the start value."""
        now = self.typed_lazer()
        path = self.terminal.ask(
            "Path to lazer, such as an AppImage", f"{HOME}/" if now == "<path>" else now.removeprefix("path:")
        )
        if path is None:
            return ""
        # Terminals put quotes around a file which is dropped on them.
        path = re.sub(r"^(['\"])(.*)\1$", r"\2", path.strip())
        # Not the real path: a link can point to the newest version.
        path = os.path.abspath(re.sub("^~(?=/)", lambda _: HOME, path))
        if problem := system.path_problem(path):
            self.status = f"{tilde(path)}: {problem[1]}"
            return ""
        write_line(LAZER_PATH, path)
        return f"path:{path}"

    def ask_command(self, setting):
        now = self.picks[setting.id]
        header = f"{setting.title}: lazer's command goes after it, e.g. mangohud"
        typed = self.terminal.ask(header, "" if now == "none" else now.removeprefix("cmd:"))
        if typed is None:
            return ""
        if not setting.valid(f"cmd:{typed}"):
            self.status = f"{setting.title}: no command typed; pick none to start lazer without one"
            return ""
        return f"cmd:{typed}"

    def ask_ref(self, setting):
        now = self.picks[setting.id]
        now = now.removeprefix("ref:") if now.startswith("ref:") else system.original_ref(setting.input)
        header = f"{setting.title}: a flake ref, e.g. github:owner/repo/branch or git+file:///path"
        typed = self.terminal.ask(header, now)
        if typed is None:
            return ""
        if not setting.valid(f"ref:{typed}"):
            self.status = f'"{typed}" is not a flake ref'
            return ""
        return f"ref:{typed}"

    def ask_clone(self, setting, kind):
        """A local clone, or a branch of one. The last typed path is the start value."""
        if not system.has_git():
            self.status = f"{setting.title}: needs git on your system"
            return ""
        file = f"{STATE}/{setting.id}-clone"
        path = self.terminal.ask(f"Path to the {setting.repository} clone", read_line(file) or f"{HOME}/")
        if path is None:
            return ""
        path = os.path.realpath(re.sub("^~", lambda _: HOME, path))
        if not output_of("git", "-C", path, "rev-parse", "--git-dir"):
            self.status = f"{tilde(path)} is not a git clone"
            return ""
        write_line(file, path)
        if kind == "<tree>":
            return f"tree:{path}"
        command = ["for-each-ref", "--sort=-committerdate", "--format=%(refname:short)", "refs/heads"]
        branches = output_of("git", "-C", path, *command).split()
        if not branches:
            self.status = f"{tilde(path)} has no branches"
            return ""
        # The cursor starts on the current branch, if it is of the same clone.
        at = self.picks[setting.id].removeprefix(f"branch:{path}@")
        action = ""
        while action != "enter":
            action, at = self.terminal.menu(
                "↑↓ move • enter pick • esc back",
                [f"Branch of {tilde(path)}, newest first"],
                at,
                [Row(branch, branch) for branch in branches],
            )
            if action in ("esc", "quit"):
                return ""
        return f"branch:{path}@{at}"

    def load(self):
        self.picks = Picks(self.picks.directory)
