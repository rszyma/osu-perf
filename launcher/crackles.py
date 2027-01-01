"""What to do when the sound crackles, from the picks and from the last play. The live view writes how the
sound of a play was."""

import json
import time
from collections import namedtuple
from functools import cache

from common import STATE, milliseconds, read_file

LAST_SOUND = f"{STATE}/last-sound.json"
# More than any card is known to read ahead, with the least delay.
SAFE = (16, 4)
# Below one crackle in so many seconds, more delay for each hit sound is not worth it.
RARE = 600

# text: for the row of the buffer. short: for the line of the group. next: the period and the number of periods
# to try, or None. details: below the list.
Advice = namedtuple("Advice", "text short next details")


@cache
def last_play():
    """The last play with the live view, or {}."""
    try:
        play = json.loads(read_file(LAST_SOUND) or "{}")
        numbers = ("at", "device", "rate", "period", "buffer", "seconds", "crackles")
        good = all(isinstance(play[name], int) for name in numbers) and play["rate"] > 0
        return play if good else {}
    except (ValueError, KeyError, TypeError):
        return {}


def duration(seconds):
    if seconds < 90:
        return f"{seconds} s"
    return f"{round(seconds / 60)} min" if seconds < 90 * 60 else f"{round(seconds / 3600)} h"


def ago(seconds):
    for length, name in ((604800, "week"), (86400, "day"), (3600, "hour"), (60, "minute")):
        count = int(seconds // length)
        if count >= 1:
            return "yesterday" if (count, name) == (1, "day") else f"{count} {name}{'s' if count > 1 else ''} ago"
    return "just now"


def table(rate, now, after):
    """What another period and number of periods change."""

    def column(period, periods):
        least = period * (periods - 1)
        return (
            f"{period} frames",
            f"{periods} periods",
            f"{milliseconds(least, rate).removesuffix(' ms')} to {milliseconds(period * periods, rate)}",
            milliseconds(least, rate),
        )

    names = ("Period size", "Buffer", "Hit sounds wait", "lazer can be late by")
    rows = [("", "now", "try"), *zip(names, column(*now), column(*after))]
    # The tab keeps the columns of a line.
    return "\n".join(f"\t{name:<22}{left:<20}{right}".rstrip() for name, left, right in rows)


def advice(picks):
    """The Advice for the picks, or None. It is about these exact settings, so it goes away with a change."""
    if not picks.applies("buffer-periods") or picks.lock("buffer-periods"):
        return None
    now = int(picks["period-size"]), int(picks["buffer-periods"])
    ahead = picks.card.reads_ahead
    if ahead and now[0] * (now[1] - 1) <= ahead:
        text = "too short for this card"
        details = f"This card reads {ahead} frames ahead, further than lazer has written, so it plays old sound."
        return finished(picks, text, text, now, SAFE, details)

    play = last_play()
    same = play and (f"{play.get('card')},{play['device']}", play["rate"], play["period"], play["buffer"]) == (
        picks["alsa-device"], picks.rate, now[0], now[0] * now[1],
    )  # fmt: skip
    if not same or play["crackles"] < 1:
        return None
    count, seconds, where = play["crackles"], play["seconds"], ""
    in_maps, map_seconds = play.get("in_maps"), play.get("map_seconds")
    # In menus nobody plays, and a larger buffer does not help while lazer loads.
    if isinstance(in_maps, int) and isinstance(map_seconds, int):
        if not in_maps:
            return None
        count, seconds, where = in_maps, map_seconds, " of maps"
    crackles = f"{count} crackle{'s' if count > 1 else ''}"
    text, short = f"last play: {crackles} in {duration(seconds)}{where}", f"last play: {crackles}"
    if count * 2 > seconds:
        text = short = "last play: crackled all the time"
    details = f"Last play, {ago(time.time() - play['at'])}: lazer was too late to refill the buffer."
    if isinstance(in_maps, int):
        details += f"\n\n{in_maps}× in maps, {max(play['crackles'] - in_maps, 0)}× in menus or while loading"
    if count * RARE < seconds:
        details += "\n\nThat is rare. A larger buffer makes each hit sound wait longer, so it is hardly worth it."
        return Advice(text, short, None, details)
    after = play.get("next")
    after = tuple(after) if isinstance(after, list) and len(after) == 2 else None
    causes = play.get("fix_first") or []
    if causes:
        details += "\n\nFix these first, as they can cause it and cost no latency:\n"
        details += "\n".join(f"- {name}: {detail}".removesuffix(": ") for name, detail in causes)
        if after:
            details += f"\n\nIf it still crackles after that: {after[0]} frames and {after[1]} periods."
        return Advice(f"{text}, see Doctor", short, None, details)
    return finished(picks, text, short, now, after, details)


def finished(picks, text, short, now, after, details):
    too_short_for_usb = after and picks.card.usb_1 and after[0] * 1000 < picks.rate
    if not after or too_short_for_usb or picks.lock("period-size"):
        return Advice(text, short, None, details)
    if after[1] != now[1]:
        text += f", try {after[1]} periods"
    return Advice(text, short, after, f"{details}\n\n{table(picks.rate, now, after)}")
