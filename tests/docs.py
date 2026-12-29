"""Tests that the numbers in the docs match the code.

Run it with `nix flake check`, or alone with `python3 tests/docs.py .`.
"""

import re
import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True  # no __pycache__ in the repository

ROOT = Path(sys.argv.pop(1) if len(sys.argv) > 1 else ".").resolve()
OSU_BUFFER = 20  # ms, without a period size


def read(name):
    return (ROOT / name).read_text(encoding="utf-8")


class Docs(unittest.TestCase):
    def expect(self, name, text):
        self.assertTrue(text in read(name), f"{name} does not say: {text}")

    def test_number_of_checks(self):
        doctor = read("doctor/doctor.py")
        counts = {
            "System": len(re.findall(r'^@check\("system"', doctor, re.MULTILINE)),
            "Running game": len(re.findall(r'^@check\("osu"', doctor, re.MULTILINE)),
            "Measured while you play": len(
                re.findall(r"fn check_\w+\(&self\) -> Option<Check>", read("live/src/session.rs"))
            ),
        }
        for where, count in counts.items():
            self.assertGreater(count, 0)
            self.expect("docs/doctor.md", f"| {where} | {count} |")

    def test_default_buffer(self):
        sys.path.insert(0, str(ROOT / "launcher"))
        from settings import DEFAULT_RATE, SETTINGS

        period, periods = int(SETTINGS["period"].default), int(SETTINGS["periods"].default)

        def length(period, periods):
            return period * periods * 1000 / DEFAULT_RATE

        text = f"The launcher starts with {length(period, periods):.1f} ms ({period} x {periods})"
        self.expect("docs/audio-latency.md", text)
        saved = round(OSU_BUFFER - length(period, periods))
        self.expect("docs/patches.md", f"about {saved} ms with the [default buffer of the launcher]")

    def test_launcher_page_has_every_setting(self):
        sys.path.insert(0, str(ROOT / "launcher"))
        from settings import PAGES, SETTINGS

        page = read("docs/launcher.md")
        for heading in PAGES.values():
            self.assertIn(f"\n## {heading}\n", page)
        groups = page.partition("\n## Command line\n")[0]  # after it, the variables have the same names
        rows = re.findall(r"^\| ([^|]+?) \| [^|]+ \| [^|]+ \|$", groups, re.MULTILINE)
        for setting in SETTINGS.values():
            self.assertIn(setting.row.strip(), rows)
            if setting.env and setting.env != "ALSAFORCE_BUFFER":
                self.expect("docs/launcher.md", f"| {setting.row.strip()} | `{setting.env}` |")


if __name__ == "__main__":
    unittest.main()
