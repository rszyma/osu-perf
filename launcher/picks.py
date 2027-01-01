"""The picked values of the settings, and the directory which keeps them."""

import copy
import os
import re
from functools import cached_property

import sound
import system
from common import BLUE, CONFIG_DIR, RESET, STATE, die, have_terminal, info, read_line, tilde, write_line
from settings import DEFAULT_RATE, NOT_INSTALLED, SETTINGS, kind_of_lazer, lazer_path


class Picks:
    """The values of the settings: from the variables, the remembered files, or the defaults."""

    def __init__(self, directory):
        self.directory = directory
        self.values, self.origins = {}, {}  # an origin is "env", "remembered" or "default"
        self.default = {id: setting.first_value() for id, setting in SETTINGS.items()}
        for setting in SETTINGS.values():
            self.load(setting)
        self.load_period()
        self.saved = dict(self.values)  # to show what changed since
        self.saved_origins = dict(self.origins)

    def __getitem__(self, id):
        return self.values[id]

    # Loading and saving.

    def load(self, setting):
        id = setting.id
        value = os.environ.get(setting.env) if setting.env else ""
        if value:
            self.values[id], self.origins[id] = setting.from_env(value), "env"
            return
        value = read_line(f"{self.directory}/{id}")
        if value and setting.valid(value):
            self.values[id], self.origins[id] = value, "remembered"
            return
        if value:
            info(f'ignoring the remembered {setting.what} "{value}": not valid')
        # So that the launcher never falls back to the card the desktop plays on.
        if id == "alsa-device" and not have_terminal():
            die("no remembered audio device: start osu-perf once from a terminal, or set OSU_PERF_LAUNCHER_CARD")
        self.values[id], self.origins[id] = self.default[id], "default"

    def load_period(self):
        """The default of the period depends on the sample rate, and the one of the buffer on the period."""
        fixed = os.environ.get("ALSAFORCE_BUFFER")
        if fixed and not re.fullmatch("[1-9][0-9]{1,4}", fixed):
            die(f"ALSAFORCE_BUFFER={fixed} is not a buffer size in frames")
        if self.origins["period-size"] == "default":
            period, rate = int(self["period-size"]), self.rate
            # About as long at a higher sample rate, as 64 frames at 192000 Hz are only 0.33 ms.
            while rate * 2 > DEFAULT_RATE * 3:
                period, rate = period * 2, rate // 2
            # If only the buffer was asked for, it can be shorter than the default periods.
            self.values["period-size"] = self.default["period-size"] = "unset" if fixed else str(period)

    def remember(self):
        """Writes the picks which differ from the remembered ones. Untouched defaults stay unwritten, except
        the device, which a launch without a terminal needs, and the buffer of a picked period."""
        kept = {"alsa-device"} | ({"buffer-periods"} if self.origins["period-size"] == "remembered" else set())
        for id, setting in SETTINGS.items():
            if not self[id] or not self.applies(id) or self.lock(id):
                continue
            if self.origins[id] == "default" and id not in kept:
                continue
            path, text = f"{self.directory}/{id}", self[id]
            if text != read_line(path):
                write_line(path, text)

    # What the values mean together.

    @property
    def rate(self):
        """The sample rate which lazer uses."""
        return DEFAULT_RATE if self["sample-rate"] == "unset" or not self.applies("sample-rate") else int(self["sample-rate"])

    @property
    def card(self):
        """What is known about the picked card. Asked again for another device."""
        if self.known_card.key != self["alsa-device"]:
            self.known_card = sound.Card(self["alsa-device"])
        return self.known_card

    @cached_property
    def known_card(self):
        return sound.Card(self["alsa-device"])

    def forget_card(self):
        """After a card was plugged in or out."""
        self.__dict__.pop("known_card", None)

    def applies(self, id):
        return not SETTINGS[id].unused_because(self)

    def lock(self, id):
        """Why the setting cannot be changed, or ""."""
        if self.origins[id] == "env":
            return f"set by {SETTINGS[id].env}"
        # The variable fixes the buffer in frames, so the buffer row only shows it.
        if id == "buffer-periods" and os.environ.get("ALSAFORCE_BUFFER"):
            return f"set by ALSAFORCE_BUFFER={os.environ['ALSAFORCE_BUFFER']} frames"
        return ""

    def color(self, id):
        """Blue for what differs from the defaults. The default has the color of the text. Not gray: that is
        for what is not used."""
        return RESET if self[id] == self.default[id] else BLUE

    def problems(self):
        """What keeps the launch from going ahead."""
        problems, device = [], self["alsa-device"]
        if device != "skip" and device not in sound.DEVICE_NAMES:
            problems.append(f"no playback device {device}; pick another one")
        if self["sample-rate"] != "unset" and self.card.plays(self["sample-rate"]) is False:
            name = sound.DEVICE_NAMES.get(device, device)
            problems.append(
                f"{name} does not play {self['sample-rate']} Hz (it plays {self.card.rates_text}); pick another rate"
            )
        if kind_of_lazer(self) == "missing":
            path = lazer_path(self)
            problems.append(f"{tilde(path)}: {system.path_problem(path)[1]}" if path else NOT_INSTALLED)
        for id in ("lazer-source", "framework-source"):
            clone = SETTINGS[id].clone(self[id])
            if self.applies(id) and clone and not os.path.isdir(clone):
                problems.append(f"{SETTINGS[id].title}: {tilde(clone)} does not exist")
        return problems

    # Changes.

    def set(self, id, value):
        """Sets a pick, and returns what else changed with it, or "". A new sample rate scales a picked period
        size, so that its length in ms stays about the same."""
        old = self[id]
        self.values[id], self.origins[id] = value, "remembered"
        if id != "sample-rate" or value == old or self["period-size"] == "unset" or self.lock("period-size"):
            return ""
        new_rate, old_rate = (DEFAULT_RATE if rate == "unset" else int(rate) for rate in (value, old))
        before = int(self["period-size"])
        period = (before * new_rate + old_rate // 2) // old_rate
        # A power of two, as the menu lists, stays one: the nearest to the scaled size, so 256 frames stay 256
        # from 44.1 to 48 kHz and become 512 at 96 kHz. Typed sizes scale exactly.
        if before & (before - 1) == 0:
            power = 1 << (period.bit_length() - 1)
            # Nearest on a log scale: 2p is nearer if period > p * sqrt(2).
            period = power if period * period <= 2 * power * power else 2 * power
        period = min(max(period, 8), 8192)
        if period == before:
            return ""
        self.values["period-size"], self.origins["period-size"] = str(period), "remembered"
        shown = SETTINGS["period-size"].label(str(period), self).partition(" (")[0]
        return f"{SETTINGS['period-size'].title}: {before} → {period} frames, {shown} at {new_rate} Hz"

    def changed(self, ids=SETTINGS):
        """Whether a pick differs from the remembered one."""
        return any(self[id] != self.saved[id] for id in ids)

    def undo(self, ids):
        """Sets these back to the remembered values."""
        # Alone, the rate takes the period along, as when it is changed.
        if list(ids) == ["sample-rate"]:
            self.set("sample-rate", self.saved["sample-rate"])
        for id in ids:
            if self.changed([id]):
                self.values[id], self.origins[id] = self.saved[id], self.saved_origins[id]

    def with_value(self, id, value):
        """A copy with another value."""
        other = copy.copy(self)
        other.values = {**self.values, id: value}
        return other


def settings_directory():
    """Where the picks are kept: in CONFIG_DIR, or in the state directory. The clone paths typed in, the GC roots
    and the build log are always in the state directory."""
    directory = CONFIG_DIR or f"{STATE}/settings"
    if not os.path.exists(directory):
        if CONFIG_DIR:
            info(f"{tilde(directory)} is new: it starts with the defaults")
        try:
            os.makedirs(directory)
        except OSError as error:
            die(f"cannot make {tilde(directory)} for the settings: {error.strerror}")
    if not os.path.isdir(directory):
        die(f"{tilde(directory)} is not a directory, so it cannot keep the settings")
    return directory
