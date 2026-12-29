"""The journey: how people really use the app, measured until EVERYTHING they asked for stands (Windows, Python 3.11+).

    python tools/blood.py journey PROGRAM.exe uk8 --out DIR                       one flight in a real window, about five minutes
    python tools/blood.py journey PROGRAM.exe FILE.battleplan --stack uk ..       any recording, with the stack of its content
      --home NEW | WARM     an empty home, or the one that a flight before left in DIR (made by a first start if there is none)
      --cores 4             on so many threads of the processor
      --only start,pages    only these kinds of steps ("do" in the script)
      --memory 12           GB that the program may take; 8 if not said
      --shared              beside whatever else runs, to try the steps
      --film 12             seconds that each step on the map is followed behind its end; 3 if not said
      --unpaced             without the screen's beat, only the step `free`: the pictures a second that thread and card really make, each proved by the card's own times
      --size 3440x1440      the window's size; 1536x864 if not said
      --at-once             clicks the first page as soon as the map stands, and not only when the program says that its work in the background is done
    python tools/blood.py journey table DIR/rows.json [OTHER/rows.json ..]        the tables of several flights beside each other
    python tools/blood.py journey waterfall DIR [STEP]                            what each step waited for
    python tools/blood.py journey beside DIR OTHER ["STEP=WORDS" ..]              the end pictures of two flights beside each other: does anything lack?
    python tools/blood.py journey again DIR                                       the times of the map and dropped beats once more, from the kept films and marks
    python tools/blood.py journey ends DIR                                        does the end of a film move when the film is longer? Fly with --film 12 for it

The steps and the user's goals stand in e2e/journey/steps.json, and there the recordings that have a name: `real` and `decades-found` lie below the captures (BATTLEPLAN_CAPTURES), only their
start is flown, and one that is still being written is flown from a copy. Rust's app flies too: it answers the same questions; it has no waterfall and no figures for each picture.
A flight waits for a `timing` ticket, so nobody else measures or draws beside it; with --shared it only takes one for the card, and its figures are those of whatever else runs.

How `everything stands` is known. The program's own word: nothing on the screen is awaited (`app wait --pictured`), and because that is also said of a window that has not opened its recording
yet, there is a recording and an hour, and it goes on saying so. The map's report then has to confirm it: loaded, waiting for nothing, every layer and the counters at the shown hour. And the picture: screen.py follows what
the system really shows; the last picture that still changed is the end. On the map water and clouds move for ever, so there a change has to stand out from the drift. A single icon may jump, or a layer can
fade in over several pictures. A film cut short after the word (including a brief start with --at-once) cannot prove the end. Of a click only that counts which it
has opened (`opened`): a counter or an arrow that goes on meanwhile does not. How long the film goes on makes no difference to that. Both times stand in the rows, and the later one
counts.

Work in the background holds up no step: Rust's app brings a recording's analytics up to date behind the map that stands already, and says so in the same answer. It has a row of its own, from the start
of the program on. Ours says nothing of such work, so its row names what the marks show; who pays for it sees it at the pages. So a start is never held beside another without the first look at the
pages: the row `start and first looks` is what a user waits for in all, and with --at-once neither program has got ahead before the first click. While the program is at that work, what
changes in the side bar (its counter) is no part of a step, and never one of the start.

Neither of the two knows of something that never comes. So the end picture of each step is held beside that of another program (`beside`, with Rust's flight): it says where they differ and puts
both on one sheet, and whoever has looked writes down what is missing or `same`. A single changed pixel can be part of a route or front, so the sheet marks its whole cell. Letters and moving clouds can also mark cells. A step that lacks something is NOT WHOLE, whatever its time, and one that differs and that nobody has looked at
is told so. After each step on the map the pointer goes away from it, or its tooltip would be the last thing that comes.

One agent's connection stays open for the whole flight. While something is awaited the program is asked `app wait` with a limit of nothing: it looks, says yes or no, and takes no turn for a no. So a
question holds up nothing, and a time is too long by one PAUSE at most. While the map plays nobody asks at all.

A program of ours writes marks (`sys.marks`, BATTLEPLAN_MARKS): every turn with its thread time, the hour it was asked for, the one that it showed and what was missing, and every job beside the
turns. From these come the figures for each picture and the waterfall. The variable is all that turns them on.
"""
import argparse
from bisect import bisect_left, bisect_right
import json
import math
import os
from pathlib import Path
import queue
import shutil
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

import drivers

SCRIPT = ROOT / "e2e" / "journey" / "steps.json"
SPOKEN = {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}}
PAGES = ("Campaign Overview", "Country Overview", "Politics", "Diplomacy", "Economy", "Research", "Army", "Air", "Navy", "Occupation", "Intelligence")
# A change of so few of the looked-at pixels is a caret or a pointer; FAR: so much a block's colour has to be off to count.
FEW, FAR = 40, 10
# Seconds: how long somebody waits for the first picture after a click; how long nothing may change on a page at the end; how long the map is followed behind its end; how long a step may take.
HEARD, QUIET, BEHIND, PATIENCE = 1.5, 0.7, 3.0, 120
# How long a question may stay open, and the pause to the next. Up to blood/raw-map 7767367409 our app takes over nothing that was loaded for the map while one is open: with 5 s the question itself
# made waits of 5, 10 and 16 s, with 0.2 s still up to 0.2 s for each round of the map.
ASKED, PAUSE = 0, 0.02
BEHIND_TAB = 1.0
# A program that says yes and within so many seconds no again hasn't been done: more of the same had only not begun yet.
STEADY = 0.3
# Seconds between the two pictures that are held against each other to tell what comes from what drifts.
LAG = 0.1
# So long, in seconds, before and behind a jump the colour of a block is followed, to tell the jump from what goes on there anyway.
WIDE = 1.0
# So many blocks that hang together are a thing that was opened, 128 pixels square, and not something that goes on the map; pictures of one glide follow each other within so many seconds.
PIECE, GLIDES = 16, 0.025
# So long, in seconds, what a click marks may flash before it stands.
FLASH = 0.3
# The last seconds of a film, from which the drift is taken: nothing comes in them but what comes late.
CALMEST = 2.0
# How a program says that it works on, although what is shown may stand; and what a widget is that shows nothing but this. Rust's app counts such a widget as done.
BACKGROUND, UPDATING = "analytics up to date in the background", "updating-analytics"
# What the marks tell of that is no work of its own: the turns, their rounds and what lasts as long as the program.
FRAME = ("round", "take", "job campaign")
SIZE = (1536, 864)
CORNER = (40, 40)
# How many seconds a step may wait for the map to stand before it begins; then it begins all the same, as somebody would.
CALM = 30
# So long the map is followed behind the start when the first page is clicked at once.
BRIEF = 0.5
# Where the pointer rests, in parts of the window: a place of the side bar that has nothing on it.
REST = (0.085, 0.824)
HELD = " held"
# Side of a marked cell in the kept picture, and the difference in one colour channel that marks it.
CELL, APART = 8, 25
# The side bar's part of the window.
SIDE = 10 / 64
# Two cameras stand at the same height when neither is so much higher than the other: a program that has lost notches of the wheel has less to load.
HEIGHTS = 1.15
MOVES = ("wheel", "pan", "play", "line")
BEHIND_START = ("keep the installed files compared",)
AMBIENT = frozenset({"map", "map.ambient", "ahead", "other", "simulator", "windows.playing"})
UNPACED_MODES, LONGEST, STANDS = ("Immediate", "Mailbox"), 4.17, 250
# A hand clicks something that opens (`Flight.press_at`): what the map does by itself meanwhile is no part of it.
CLICKS = ("ground", "division", "row")


class Refused(Exception):
    pass


# What is reckoned from what was seen. Nothing here needs Windows.

def moved_blocks(one, other, far=FAR):
    """Which blocks have another colour."""
    import numpy
    return numpy.abs(one.astype(numpy.int16) - other.astype(numpy.int16)).max(axis=2) > far


def around(marked):
    """The marked blocks and all that touch one."""
    import numpy
    wide = numpy.pad(marked, 1)
    return numpy.logical_or.reduce([wide[1 + down:wide.shape[0] - 1 + down, 1 + right:wide.shape[1] - 1 + right] for down in (-1, 0, 1) for right in (-1, 0, 1)])


def news_of(film, end=float("inf")):
    """What came suddenly with each picture: (number of the picture that it was held against, its blocks that have another colour than LAG before). A cloud goes on as it went, so what a block changes in
    the LAG behind the picture is taken off, by the time that passed. After a hitch a cloud has gone further, too, sometimes only some pictures later, and nothing has come: there the LAG before counts
    as well, whichever is more, and the length of the hitch is added. `end`: until when it was looked at; of a picture in the last 3 LAG nobody can say what it is."""
    import numpy
    from_, to, out, hitches, colours = 0, 0, [], [], [blocks.astype(numpy.int16) for _, blocks in film]

    def drift(one, other):
        """How much each block changes in a second between two pictures."""
        return numpy.abs(colours[other] - colours[one]).max(axis=2) / max(film[other][0] - film[one][0], 1e-3)

    for at, (time_, _) in enumerate(film):
        while from_ + 1 < len(film) and film[from_ + 1][0] <= time_ - LAG + 1e-6:
            from_ += 1
        while to < len(film) and film[to][0] < time_ + LAG - 1e-6:
            to += 1
        while hitches and hitches[0][0] < time_ - 5 * LAG:
            hitches.pop(0)
        if at:
            hitches.append((time_, time_ - film[at - 1][0]))
        passed = time_ - film[from_][0] + max([long for _, long in hitches] or [0])
        change = numpy.abs(colours[at] - colours[from_]).max(axis=2)
        if time_ + 3 * LAG > end:
            change = change * 0
        elif to < len(film):   # else it stands there until the end
            goes = drift(at, to)
            before = out[from_][0] if from_ else 0
            if passed > 1.5 * LAG and before < from_:
                goes = numpy.maximum(goes, drift(before, from_))
            # A block that moves at all, or lies beside one that does, may be so much further off as the hitch was long.
            change = change - 1.5 * goes * passed - numpy.where(around(goes > 0), FAR * max(0, passed / LAG - 1.3), 0)
        out.append((from_, change > FAR))
    return out


def lasting(times, colours, before, at, last):
    """A jump can be one icon. A fade needs a whole piece still changing towards its final colour in this picture."""
    import numpy
    change = colours[at] - colours[before]
    fading = before < at - 1
    moved = numpy.abs(change) > FAR
    if fading:
        moved &= numpy.sign(change) * (colours[at] - colours[at - 1]) > 0
    places = moved.any(axis=2).nonzero()
    if len(places[0]) < (PIECE if fading else 1):
        return None
    # A new layer can start fading as soon as the previous one is drawn. For a sustained change, measure
    # the drift over the preceding fade interval so that the previous layer's arrival is outside it.
    first = bisect_left(times, times[before] - (FLASH if fading else WIDE))
    drift = sum(numpy.ptp(colours[(slice(*part), *places)], axis=0) for part in ((first, before + 1), (at, last)))
    stays = (moved[places] & (numpy.abs(change[places]) - drift > FAR)).any(axis=1)
    if not stays.any():
        return None
    marked = numpy.zeros(colours.shape[1:3], bool)
    marked[places[0][stays], places[1][stays]] = True
    if not fading or (stays.sum() >= PIECE and any(piece.sum() >= PIECE for piece in pieces(marked))):
        return marked
    return None


def sprung(film, end, least=0):
    """The last picture with a jump or fade greater than the drift in the second before and the second behind."""
    import numpy
    if len(film) < 2:
        return None
    times, colours = [time_ for time_, _ in film], numpy.stack([blocks for _, blocks in film]).astype(numpy.int16)
    for at in range(len(film) - 1, max(0, least), -1):
        if times[at] + WIDE > end:
            continue
        last = bisect_right(times, times[at] + WIDE)
        marked = lasting(times, colours, at - 1, at, last)
        # The last part of a fade can fall in a gap between pictures. Look back from the last unfinished picture.
        before = max(0, bisect_right(times, times[at - 1] - FLASH) - 1)
        if marked is None and before < at - 1:
            marked = lasting(times, colours, before, at, last)
        if marked is not None:
            return at, marked
    return None


def staying(times, news, end):
    """Of what came suddenly only the squares where nothing comes any more later on, there or beside them: a figure that walks, or an arrow that lights up, goes on by itself. What comes last decides, so
    nothing is lost by it. In the last second nobody sees what goes on: there it must not have come out of a square beside it."""
    import numpy
    wide, out = numpy.stack([around(one) for one in news]), []
    for at, one in enumerate(news):
        others = wide[bisect_right(times, times[at] + 1.5 * LAG):].any(axis=0)
        if times[at] > end - WIDE:
            others |= wide[bisect_left(times, times[at] - WIDE):bisect_left(times, times[at] - 1.5 * LAG)].any(axis=0)
        out.append(one & ~others)
    return out


def settled(film, since, end=None):
    """When the last thing came on a picture that never stands still: seconds behind `since`, how many blocks it changed and where they lie. `film`: (time, blocks) of each picture that changed;
    `end`: until when it was looked at. A layer can arrive all at once or over several pictures. The map lives where something comes in more than every fourth picture until the end (of the last 3 LAG
    `news_of` says nothing): how many squares its figures change says nothing of whether it is whole, so there `sprung` alone decides until the last second, of which it knows nothing."""
    if not film:
        return 0.0, None
    end = end or film[-1][0]
    times, (back, news) = [time_ for time_, _ in film], zip(*news_of(film, end))
    much = [int(one.sum()) for one in news]
    news = staying(times, news, end)
    lives = share([number for time_, number in zip(times, much) if end - CALMEST < time_ <= end - 3 * LAG], .75) > 0
    late = [at for at, one in enumerate(news) if one.sum() > 1 and not (lives and times[at] <= end - WIDE)]
    # It is there in the picture that is the first behind the one that it was held against.
    first, came = (min(back[late[-1]] + 1, late[-1]), news[late[-1]]) if late else (0, None)
    first, came = sprung(film, end, max(first, sum(time_ < since for time_, _ in film) - 1)) or (first, came)
    if came is None:
        return 0.0, None
    return max(0.0, film[first][0] - since), box_of(came)


def opened(film, since, end=None, about=None):
    """When the last thing came of what a click has opened: seconds behind `since`, what it changed and where, and until when that still glided. What the map does by itself (a counter that goes on, an arrow, a road that lights
    up) comes in single blocks, and nobody has clicked for that. So a thing counts when it comes in one piece, wherever and however late, and in the place of the largest of them down to a single block: a window that lacks a
    flag isn't whole. One that glides brings a new picture of itself each time, and is there from the first one on; what it lacks then the program's word tells. `about`: where the click marks something, in parts of the picture (left, top, right, bottom): a unit's frame and where its way begins are small, so there each block counts, too.
    None: nothing came in one piece."""
    import numpy
    if len(film) < 2:
        return None
    end, times, colours = end or film[-1][0], [time_ for time_, _ in film], numpy.stack([blocks for _, blocks in film]).astype(numpy.int16)
    news, things = [marked for _, marked in news_of(film, end)], []
    for at, marked in enumerate(news):
        if times[at] <= since:
            news[at] = marked & False
            continue
        whole_ = marked & False
        for piece in pieces(marked):
            if piece.sum() >= PIECE:
                whole_ |= piece
                things.append(piece)
        news[at] = marked, whole_
    if not things:
        return None
    # The largest, with all that it was on its way: a window that glides in begins as a strip.
    place, left = max(things, key=lambda one: one.sum()), things
    while True:
        near = [one for one in left if (around(one) & place).any()]
        if not near:
            break
        left, place = [one for one in left if not (around(one) & place).any()], numpy.logical_or.reduce([place, *near])
    place = around(place)
    if about:
        high, wide = place.shape
        place[max(0, int(about[1] * high)):int(numpy.ceil(about[3] * high)), max(0, int(about[0] * wide)):int(numpy.ceil(about[2] * wide))] = True
    # What is news against a tenth of a second before came with the picture in which it jumped.
    came = [None] + [(numpy.abs(colours[at] - colours[at - 1]).max(axis=2) > FAR) & (news[at][0] & place | news[at][1]) if isinstance(news[at], tuple) else None for at in range(1, len(film))]
    much = [0 if one is None else int(one.sum()) for one in came]
    drift = share([number for time_, number in zip(times, much) if time_ > end - CALMEST], .75)
    seen = [at for at, number in enumerate(much) if number > 1.5 * drift + 1]
    late = sprung([(time_, blocks * place[..., None]) for time_, blocks in film], end, max(seen[-1] if seen else 0, sum(time_ < since for time_ in times) - 1))
    if late:
        return times[late[0]] - since, box_of(late[1]), times[late[0]] - since
    if not seen:
        return None
    # Back to the picture with which this stretch of new pictures began.
    first = len(seen) - 1
    while first > 0 and times[seen[first]] - times[seen[first - 1]] <= GLIDES:
        first -= 1
    return times[seen[first]] - since, box_of(came[seen[first]]), times[seen[-1]] - since


def of_click(film, since, end, about=None):
    """What a row says of the picture of a click where something never stands still: when what was opened was there, and until when it glided. Empty where nothing came in one piece: then the whole picture counts."""
    found = opened(film, since, end, about)
    return {"picture": found[0], "came": found[1], "glides": found[2]} if found else {}


def pieces(marked):
    """The marked blocks that hang together, each piece by itself."""
    import numpy
    left = marked.copy()
    while left.any():
        piece = numpy.zeros(left.shape, bool)
        piece[tuple(axis[0] for axis in left.nonzero())] = True
        while (more := around(piece) & left).sum() > piece.sum():
            piece = more
        left &= ~piece
        yield piece


def but_side(blocks):
    """The picture with a side bar in which nothing ever changes."""
    if blocks is None:
        return None
    out = blocks.copy()
    out[:, :round(out.shape[1] * SIDE)] = 0
    return out


def is_background(one):
    return BACKGROUND in (one.get("reason") or "")


def held_up(waits, is_updating):
    """What the step is still waiting for, without the work in the background; it counts only where a widget shows nothing but that. `is_updating`: asks whether one does."""
    others = [one for one in waits if not is_background(one)]
    return waits if len(others) < len(waits) and is_updating() else others


def box_of(blocks):
    """Of the blocks that are marked: how many, and the box round them in parts of the picture."""
    down, right = blocks.nonzero()
    if not len(down):
        return None
    high, wide = blocks.shape
    return {"blocks": len(down), "box": [round(float(edge), 3) for edge in (right.min() / wide, down.min() / high, (right.max() + 1) / wide, (down.max() + 1) / high)]}


def dropped(times, turn, taken=None):
    """Empty beats the desktop alone can establish. Each of the `taken` pictures may have filled a separate beat before the tool caught up.
    When several fit into one beat, the program's marks give a second count (count_drops)."""
    return sum(max(0, round((later - one) / turn) - max(1, many)) for one, later, many in zip(times, times[1:], (taken or [1] * len(times))[1:]))


def empty_beats(times, beat):
    """The mean over all phases of the screen. A gap of 1.4 beats leaves a beat empty four times in ten.
    Add those parts before rounding. A burst elsewhere pays for none of them."""
    return round(sum(max(0, (later - one) / beat - 1) for one, later in zip(times, times[1:])))


def count_drops(rows, marks):
    """When the program outruns the screen, several pictures laid together may all belong to ONE beat.
    The marks give the end of each picture but not the phase of the screen."""
    drawn = sorted(stop for _, stop, _, _, what in marks if what.startswith("turn drew "))
    for row in rows:
        if row["do"] not in MOVES or not row.get("turn") or "dropped" not in row or "began" not in row:
            continue
        begin, end, beat = row["began"], row["ended"], row["turn"] / 1000
        times = drawn[bisect_left(drawn, begin):bisect_right(drawn, end)]
        # With one picture a beat, including both ends, the driver can hold the program to the screen.
        # Its small variations around that beat are no evidence of a loss. Keep the desktop count.
        if (len(times) - 1) * beat <= end - begin:
            continue
        screen = row.setdefault("screen_dropped", row["dropped"])
        row["dropped"] = max(screen, empty_beats(times, beat))


def drops_told(row):
    if "screen_dropped" in row:
        return f"about {row['dropped']}" if row["dropped"] > row["screen_dropped"] else f"at least {row['dropped']}"
    if row.get("together") and not row.get("turns"):
        return f"at least {row['dropped']}"
    return str(row["dropped"])


def dropped_behind(moments, times, turn, taken=None):
    """How many of the turns without a new picture lie in the tenth of a second behind one of these moments: what this tool sends back to its start in the middle of a play jumps, and a jump is not a play."""
    taken = taken or [1] * len(times)
    return sum(dropped([one, later], turn, [1, count]) for one, later, count in zip(times, times[1:], taken[1:]) if any(at <= later and one <= at + 0.1 for at in moments))


def last_change(seen, since, moves, end=None):
    """When the picture was the one that it is at the end, and what came then. `seen`: (time, changed pixels, blocks or None). `moves`: something in it never stands still, water or a sign that turns:
    then the last picture that changed is only the last one that was looked at, and says nothing."""
    if moves:
        return settled([(at, blocks) for at, _, blocks in seen if blocks is not None], since, end)
    return max([at - since for at, changed, _ in seen if changed > FEW] or [0.0]), None


def with_before(before, film, since):
    """The film behind a click with the picture that stood until it. That one goes on until the click: as a single picture some time before it would look like a hitch, and what comes in the first half second
    behind a hitch is taken for clouds that have gone further, so the quickest answers would be none."""
    return [(since - LAG * 2 * part / 20, before) for part in range(20, 0, -1)] + film


def stayed(film):
    """The blocks that jumped with some picture and stand at another colour from then on. A pale frame round a counter does that; it may flash first, and when the pictures come slowly `news_of` takes off more for
    clouds than the frame is bright. The colour of the second before is held against that of the second that begins FLASH behind the jump: they have to be further apart than twice what the block goes to and fro in
    either. A cloud hardly ever is: in ten films of the map in which nobody clicked, 3 of 600 places looked marked."""
    import numpy
    times, colours = numpy.array([time_ for time_, _ in film]), numpy.stack([blocks for _, blocks in film]).astype(numpy.int16)
    out = numpy.zeros(colours.shape[1:3], bool)
    for at in range(1, len(film)):
        places = (numpy.abs(colours[at] - colours[at - 1]).max(axis=2) > FAR / 2).nonzero()
        behind_ = numpy.flatnonzero((times >= times[at] + FLASH) & (times <= times[at] + FLASH + WIDE))
        if not len(places[0]) or not len(behind_):
            continue
        parts = [colours[(rows, *(side[:, None] for side in places))] for rows in (numpy.flatnonzero((times >= times[at - 1] - WIDE) & (times <= times[at - 1])), behind_)]
        apart_ = numpy.abs(numpy.median(parts[1], axis=1) - numpy.median(parts[0], axis=1)).max(axis=1)
        goes = numpy.maximum(*(numpy.ptp(part, axis=1).max(axis=1) for part in parts))
        out[places] |= (apart_ > FAR * .7) & (apart_ > 2 * goes)
    return out


def unanswered(expects, names, film, at):
    """Why a click hasn't brought what was meant, or None. A click that brings nothing would be the quickest of all, and one that brings something else no better. `names`: what stands there now and
    didn't; `film`: from the picture before the click; `at`: where was clicked, in parts of the picture. Only what changes suddenly counts: water that drifts has another colour after a while, too."""
    if "names" in expects:
        return None if any(name.startswith(expects["names"]) for name in names) else f"nothing came that is named {expects['names']}"
    came = stayed(film)
    for _, fresh in news_of(film):
        came = came | fresh
    high, wide = came.shape
    left, top, right, bottom = expects["window"] if "window" in expects else [at[side % 2] + edge for side, edge in enumerate(expects["mark"])]
    part = came[max(0, round(top * high)):round(bottom * high), max(0, round(left * wide)):round(right * wide)]
    if part.mean() >= expects.get("share", .5):
        return None
    return f"{'no window came' if 'window' in expects else 'nothing was marked'} where it belongs: {int(part.sum())} of {part.size} blocks changed"


def still_open(expects, names, before, now, at):
    """Whether what a click has opened still stands there after Escape: it would lie in the next step's picture. `names`: what stands there now and didn't before the click."""
    if "names" in expects:
        return any(name.startswith(expects["names"]) for name in names)
    high, wide = before.shape[:2]
    left, top, right, bottom = expects["window"] if "window" in expects else [at[side % 2] + edge for side, edge in enumerate(expects["mark"])]
    part = moved_blocks(before, now, APART)[max(0, round(top * high)):round(bottom * high), max(0, round(left * wide)):round(right * wide)]
    return bool(part.mean() >= expects.get("share", .5))


def cells(picture):
    """Keep every RGB sample in its cell, including partial cells along the bottom and right."""
    import numpy
    high, wide = picture.shape[:2]
    padded = numpy.pad(picture[:, :, :3], ((0, -high % CELL), (0, -wide % CELL), (0, 0)))
    rows, columns = (side // CELL for side in padded.shape[:2])
    return padded.reshape(rows, CELL, columns, CELL, 3).transpose(0, 2, 1, 3, 4).reshape(rows, columns, -1)


def apart(one, other):
    """Every place that differs, in parts of the picture."""
    marked = moved_blocks(one, other, APART)
    high, wide = marked.shape
    return {**(box_of(marked) or {"blocks": 0, "box": None}), "places": [[round(float(right + .5) / wide, 3), round(float(down + .5) / high, 3)] for down, right in zip(*marked.nonzero())]}


def ends_elsewhere(row, other):
    """Why two ends can't be held beside each other: the other one's step wasn't flown, or its camera stands at another height."""
    if other is None or other.get("fault"):
        return f"not flown there: {(other or {}).get('fault') or 'no such step'}"[:200]
    one, two = ((each.get("camera") or {}).get("height") for each in (row, other))
    if one and two and max(one, two) / min(one, two) > HEIGHTS:
        return f"the camera ended at height {one:.0f}, there at {two:.0f}"
    return None


def short_film(row):
    """Only a full observation after readiness can rule out a late layer."""
    return row.get("watched", BEHIND) < BEHIND


def doubt(row):
    """Why a step isn't whole although its program has nothing to do any more; none if somebody has looked or nothing differs."""
    if row.get("lacks") and row["lacks"] != "same":
        return f"NOT WHOLE: {row['lacks']}"
    if short_film(row):
        return f"incomplete: watched only {told(row['watched'])} after readiness"
    if row.get("lacks") == "same":
        return None
    beside = row.get("beside") or {}
    if beside.get("why"):
        return f"not held beside the other program: {beside['why']}"
    if not beside.get("blocks"):
        return None
    message = f"not looked at: {beside['blocks']} block{'s differ' if beside['blocks'] > 1 else ' differs'} from the other program"
    if beside["blocks"] <= 3 and beside.get("places"):
        message += " at " + ", ".join(f"{right} {down}" for right, down in beside["places"])
    return message


def all_there(row):
    """When everything asked for was present on screen, or None when the program never said it was done.
    Bounded animations (`bounded_motion`) do not inflate this figure when screen changes stay within them;
    a late layer, unclosed gap or unexplained late change always counts."""
    if row.get("word") is None or short_film(row) or row.get("unclosed_gap"):
        return None
    if row.get("answer") is not None:
        return row["answer"].get("whole")
    picture = row.get("picture") or 0.0
    bounded = row.get("bounded_motion")
    if bounded is not None:
        beat = (row["turn"] / 1000) if row.get("turn") else (1 / 60)
        limit = bounded + beat
        after = row.get("after_bounded")
        if after is not None:
            limit = min(limit, after - 1e-6)
        if picture <= limit:
            if row.get("content") is not None and not row.get("moves"):
                return max(row["content"], row.get("first") or 0.0)
            return max(row["word"], row.get("content") or 0.0, row.get("first") or 0.0)
    elif row.get("content") is not None and not row.get("moves") and "moved" not in row:
        return max(row["content"], row.get("first") or 0.0)
    return max(row["word"], picture, row.get("content") or 0.0)


def still_moving(row):
    """Until when a bounded animation kept moving after everything was already there, or None."""
    base = all_there(row)
    if base is None:
        return None
    end = row.get("bounded_motion")
    if end is None and not row.get("moves") and row.get("motion") is not None:
        if any(name not in AMBIENT for name in row.get("moved") or ()):
            end = row["motion"]
    return end if end is not None and end > base else None


def whole(row):
    """When everything that was asked for could be read, or None when the program never said that it is done."""
    return all_there(row)


def marks_of(text):
    """The marks in what the program wrote: from, to (both in seconds), milliseconds of its own thread, thread, words."""
    raw, rate = [], []
    for line in text.splitlines():
        parts = line.split(" ", 5)
        if len(parts) == 6 and parts[0] == "mark":
            begin, end, cycles, thread = map(int, parts[1:5])
            raw.append((begin, end, cycles, thread, parts[5]))
            if end - begin > 200_000 and cycles:
                rate.append(cycles / (end - begin))
    # A thread never runs longer than the time that passes, so the highest rate is the clock of the cycles.
    clock = sorted(rate)[int(len(rate) * .98)] if rate else 0
    out = Marks((begin / 1e9, end / 1e9, cycles / clock / 1e6 if clock else None, thread, what) for begin, end, cycles, thread, what in raw)
    out.clock = clock
    out.ns = [(begin, end) for begin, end, _, _, _ in raw]
    return out


class Marks(list):
    """The marks of a flight. `clock`: how many cycles a thread runs in a nanosecond, 0 where nothing says it."""
    clock = 0
    ns = None


def turns_of(marks, begin, end):
    """Every picture that the program made in this time: (time passed ms, thread ms, asked hour, map's hour, what was missing)."""
    out = []
    for start, stop, own, _, what in marks:
        if what.startswith("turn drew ") and begin <= start <= end:
            _, _, asked, shown, lacks = what.split(" ")[:5]
            out.append(((stop - start) * 1000, own, int(asked), int(shown), "" if lacks == "-" else lacks))
    return out


def parse_size(text):
    sides = text.lower().split("x")
    if len(sides) != 2 or not all(one.isdecimal() and int(one) for one in sides):
        raise Refused(f"--size takes a width and a height, as 3440x1440, and not {text!r}")
    return tuple(map(int, sides))


def rate_stats(took):
    """What a row of times in ms says: how many, the mean as a rate and in ms, the mean of the slowest hundredth, the longest, and how many of 100 lie above a beat of 240
    (`LONGEST`: no picture may take longer, whatever moves; the user on 29 December 2026: "what if I have 240hz monitor") and of 140 a second."""
    slowest = sorted(took, reverse=True)[:math.ceil(len(took) / 100)]
    mean, low = sum(took) / len(took), sum(slowest) / len(slowest)
    return {"count": len(took), "mean_ms": mean, "mean_fps": 1000 / mean, "low1_ms": low, "low1_fps": 1000 / low, "longest_ms": slowest[0],
            **{name: 100 * sum(1 for one in took if one > most) / len(took) for name, most in (("above_417_pct", LONGEST), ("above_71_pct", 7.1))}}


def _card_mark(what):
    """(begin, end, worked) by the card's own clock, None where its words are no time that passed. It may have worked for less than from begin to end: a picture comes in two halves, and between them it waits for the thread."""
    try:
        spent, begin, end = map(int, what.split(" ")[1:4])
    except ValueError:
        return None
    return (begin, end, spent) if 0 < spent <= end - begin + 2 else None


def _still(trail, times):
    """The longest time in ms in which it stayed where it was, and whether it ever went up and ever down."""
    longest, since = 0, times[0]
    for one, later, at in zip(trail, trail[1:], times[1:]):
        longest = max(longest, at - since)
        since = at if later != one else since
    ways = {later > one for one, later in zip(trail, trail[1:]) if later != one}
    return longest / 1e6, True in ways, False in ways


def _unmoved(leg, draws, sent, cameras):
    """Why this is no leg of its name, or None: the pictures of a thing that stands are the quickest of all. What counts is the hour that the map SHOWS: a hand or a clock that runs on over a map that stands moves nothing. A play goes on in time and never back; a drag of the time line goes both ways, a pan too, and a zoom comes nearer and leaves."""
    if leg in ("pan", "zoom"):
        if missing := sum(1 for at in sent if len(cameras.get(at, ())) != 1):
            return f"{missing} of {len(draws)} pictures don't say from where they were drawn"
        trail, what = [cameras[at][0][0 if leg == "pan" else 2] for at in sent], "the camera"
    elif leg in ("play", "drag"):
        trail, what = [one[3] for one in draws], "the shown hour"
    else:
        return f"nobody knows what moves in a leg named {leg!r}"
    stood, up, down = _still(trail, [one[1] for one in draws])
    if stood > STANDS:
        return f"{what} stood still for {stood:.0f} ms"
    if not up or down != (leg != "play"):
        return f"{what} went {'up' if up else ''}{' and ' if up and down else ''}{'down' if down else ''} in a {leg}"
    return None


def _lacked(draws):
    """The longest time in ms from the first picture in which something was missing, or that showed another hour than the asked one, to the first behind it that had everything."""
    longest, since = 0, None
    for at, until, asked, shown, lacks in draws:
        is_whole = lacks == "-" and asked == shown
        since = at if since is None and not is_whole else since
        longest = max(longest, 0 if since is None else until - since)
        since = None if is_whole else since
    return longest / 1e6


def real_rate_of(marks, begin, end, leg):
    """How many pictures a second were really MADE between two times without the screen's beat: `thread`, from the end of one turn to the end of the next, and `card_done`, from the card's end of one picture to that of
    the next by the card's own clock; `card_work` is what the card itself had of each. Both over the very same pictures: every turn that drew has one hand-over in it, and every hand-over one record of the card with
    its number. Whatever is missing, double or strange is told in `unproved_reason`, and then there is no number at all: the pictures that lack their record are the slow ones.
    How many of the pictures showed the asked hour (`exact`), and all of it (`whole`), counts too: a window without the beat doesn't wait for an hour that is being made. `leg`: what moves in it (`_unmoved`); `same` pictures
    are those that show the hour and the place of the one before."""
    first, last = round(begin * 1e9), round(end * 1e9)
    draws, handed, cards, surfaces, cameras = [], [], {}, [], {}
    for (at, until), (*_, what) in zip(marks.ns, marks):
        if what.startswith("turn drew ") and first <= at <= last:
            _, _, asked, shown, lacks = what.split(" ")[:5]
            draws.append((at, until, int(asked), int(shown), lacks))
        elif what == "hand-over":
            handed.append((at, until))
        elif what.startswith("card "):
            cards.setdefault(at, []).append(_card_mark(what))
        elif what.startswith("camera "):
            cameras.setdefault(at, []).append(tuple(map(float, what.split(" ")[1:4])))
        elif what.startswith("surface "):
            surfaces.append((at, *what.split(" ")[1:3]))
    draws.sort()
    handed.sort()
    surfaces.sort()
    exact = [one for one in draws if one[2] == one[3] > 0]
    out = {"pictures": len(draws), "exact": len(exact), "whole": sum(1 for one in exact if one[4] == "-"), "lacked_ms": _lacked(draws),
           "proved": False, "unproved_reason": None, "surface": None, "thread": None, "card_done": None, "card_work": None}
    if len(draws) < 2:
        return {**out, "unproved_reason": f"{len(draws)} pictures"}
    wrong, begins = [], [one[0] for one in handed]
    inside = [[one for one in handed[bisect_left(begins, at):bisect_right(begins, until)] if one[1] <= until] for at, until, *_ in draws]
    if missing := sum(1 for one in inside if not one):
        wrong.append(f"{missing} of {len(draws)} pictures have no hand-over")
    if double := sum(1 for one in inside if len(one) > 1):
        wrong.append(f"{double} pictures have more than one hand-over")
    sent = [one[0][0] for one in inside if one]
    if len(set(sent)) < len(sent):
        wrong.append("two pictures share one hand-over")
    if missing := sum(1 for one in draws if one[3] <= 0):
        wrong.append(f"{missing} of {len(draws)} pictures have no map")
    known, span = set(sent), (draws[0][0], draws[-1][1])
    if strange := sum(1 for at in begins if span[0] <= at <= span[1] and at not in known):
        wrong.append(f"{strange} hand-overs belong to no picture")
    if strange := sum(len(own) for at, own in cards.items() if span[0] <= at <= span[1] and at not in known):
        wrong.append(f"{strange} records of the card have the number of no picture")
    if missing := sum(1 for at in sent if at not in cards):
        wrong.append(f"{missing} of {len(draws)} pictures have no record of the card")
    if double := sum(1 for at in known if len(cards.get(at, ())) > 1):
        wrong.append(f"{double} pictures have more than one record of the card")
    if strange := sum(1 for at in known if None in cards.get(at, ())):
        wrong.append(f"{strange} records of the card are no time that passed")
    modes = [next((one for one in reversed(surfaces) if one[0] <= at), None) for at in ([draws[0][0]] if surfaces else [])] + [one for one in surfaces if span[0] < one[0] <= span[1]]
    if not modes or modes[0] is None:
        wrong.append("nothing says how the window took its pictures")
    elif held := sorted({one[1] for one in modes if one[1] not in UNPACED_MODES}):
        wrong.append(f"the window took its pictures by {' and '.join(held)}")
    elif len({one[1:] for one in modes}) > 1:
        wrong.append("the window was set up anew on the way: " + ", ".join(" ".join(one[1:]) for one in modes))
    if not wrong:
        card = [cards[at][0] for at in sent]
        ends = [one[1] for one in draws]
        rows = {"thread": [(later - one) / 1e6 for one, later in zip(ends, ends[1:])], "card_done": [(later[1] - one[1]) / 1e6 for one, later in zip(card, card[1:])], "card_work": [one[2] / 1e6 for one in card]}
        silent = max(ends[0] - first, last - ends[-1]) / 1e6
        if min(rows["card_done"]) <= 0 or any(later[0] <= one[0] for one, later in zip(card, card[1:])):
            wrong.append("the card's clock goes back")
        lags, half = [(one[1] - at) / 1e6 for one, at in zip(card, sent)], len(card) // 2
        # The two clocks began at different times, but in both halves the quickest picture lies as far behind its hand-over, unless one clock runs faster. Where the card is the brake two more may wait for it by then.
        apart = abs(min(lags[half:]) - min(lags[:half]))
        if apart > 2 * sorted(rows["thread"])[len(rows["thread"]) // 2]:
            wrong.append(f"the card's clock and the thread's go apart by {apart:.1f} ms")
        if silent > max(rows["thread"]):
            wrong.append(f"no picture for {silent:.1f} ms at an end of it, longer than between any two")
        if why := _unmoved(leg, draws, sent, cameras):
            wrong.append(why)
        if not wrong:
            seen = [(one[3], cameras.get(at)) for one, at in zip(draws, sent)]
            return {**out, "proved": True, "same": sum(1 for one, later in zip(seen, seen[1:]) if one == later), "surface": " ".join(modes[0][1:]), **{name: rate_stats(row) for name, row in rows.items()}}
    return {**out, "unproved_reason": "; ".join(wrong)}


def _under(marks, begin, end):
    """The work behind the start of the program that went on in this time, by name."""
    return sorted({name for start, stop, _, _, what in marks for name in BEHIND_START if what.startswith(name) and start < end and stop > begin})


def rate_told(rate):
    """The words of a real rate, or why there is none."""
    if not rate["proved"]:
        return f"no measurement: {rate['unproved_reason']}"
    sides = [f"{name} {own['mean_fps']:.0f} a second, slowest 1 % {own['low1_fps']:.0f}, longest {own['longest_ms']:.1f} ms, {own['above_417_pct']:.1f} % above {LONGEST}" for name, own in (("thread", rate["thread"]), ("card", rate["card_done"]))]
    return "; ".join(sides) + f"; of {rate['pictures']} pictures {rate['exact']} at the exact hour, {rate['whole']} whole, {rate['same']} the same as the one before, something missing for up to {rate['lacked_ms']:.0f} ms; {rate['surface']}" + "".join(f"; beside it: {name}" for name in rate.get("under", ()))


def made_by_clock(marks, begin, end):
    """How long each picture took to make BY THE CLOCK, in ms, without the wait for the screen: that is the time in which the thread stands in the hand-over to the card and does nothing. What the thread hands on to others and
    then waits for is in it, unlike in its own time (`turns_of`). None where the program doesn't say how long the hand-over took: then nobody can tell the two apart."""
    handed = sorted((start, stop, own or 0) for start, stop, own, _, what in marks if what == "hand-over")
    if not handed:
        return None
    out, begins = [], [one[0] for one in handed]
    for start, stop, _, _, what in marks:
        if what.startswith("turn drew ") and begin <= start <= end:
            stood = sum(max(0, (to - at) * 1000 - own) for at, to, own in handed[bisect_left(begins, start):bisect_right(begins, stop)])
            out.append((stop - start) * 1000 - stood)
    return out


def _counts_built(marks, since, until):
    """Turns whose companion counts line reported one or more layers built on the drawing thread."""
    out = []
    for _, stop, _, thread, what in marks:
        if since <= stop <= until + 0.05 and what.startswith("counts ") and " layers built " in what:
            try:
                count = int(what.rsplit(" layers built ", 1)[1].split()[0])
            except ValueError:
                continue
            if count > 0:
                out.append((thread, stop, count))
    return out


def ends_detailed(marks, since, until, target=None):
    """Last content time, last motion time, motion names, last bounded-animation time and names, unclosed gap flag, and first non-bounded turn after bounded motion."""
    built = _counts_built(marks, since, until)
    used = [False] * len(built)
    content = motion = bounded = after_bounded = None
    names, bounded_names = set(), set()
    pinned_target = int(target) if target else 0
    was_incomplete = bool(pinned_target)
    gap_target = pinned_target
    gap_needs_map = bool(pinned_target)
    for start, stop, _, thread, what in marks:
        if not (since <= start <= until):
            continue
        is_drew = what.startswith("turn drew ")
        is_rests = what.startswith("turn rests ")
        if not (is_drew or is_rests):
            continue
        parts = what.split(" ")
        if len(parts) != 6:
            continue
        asked, shown, lacks, tag = int(parts[2]), int(parts[3]), parts[4], parts[5]
        map_wanted = shown >= 0
        if not map_wanted and not pinned_target:
            gap_needs_map = False
        faults = layer_faults(asked, lacks)
        lacks_now = bool(faults) or (map_wanted and asked != 0 and shown > 0 and shown != asked)
        if is_rests:
            if lacks_now:
                content = stop - since
                was_incomplete = True
                if pinned_target:
                    gap_target = pinned_target
                elif asked != 0 and gap_target == 0:
                    gap_target = asked
                if map_wanted and (shown > 0 or any(tok in ("layers", "map") or "=" in tok for tok in faults)):
                    gap_needs_map = True
            continue
        built_here = 0
        for idx, (b_thread, b_stop, b_count) in enumerate(built):
            if not used[idx] and b_thread == thread and abs(b_stop - stop) <= 0.002:
                used[idx] = True
                built_here += b_count
                break
        if lacks_now:
            content = stop - since
            was_incomplete = True
            if pinned_target:
                gap_target = pinned_target
            elif asked != 0 and gap_target == 0:
                gap_target = asked
            if map_wanted and (shown > 0 or any(tok in ("layers", "map") or "=" in tok for tok in faults)):
                gap_needs_map = True
            continue
        if was_incomplete:
            matches_target = (gap_target == 0 or asked == gap_target) and (not gap_needs_map or gap_target == 0 or shown == gap_target)
            if matches_target and tag != "same":
                content = stop - since
                was_incomplete = False
                gap_target = pinned_target
                gap_needs_map = False
            continue
        if built_here > 0:
            content = stop - since
            if bounded is not None and after_bounded is None:
                after_bounded = stop - since
            continue
        if tag == "same":
            continue
        if tag.startswith("motion:"):
            motion = stop - since
            here = [one for one in tag[7:].split(",") if one]
            names.update(here)
            bounded_here = [one for one in here if one not in AMBIENT]
            if bounded_here:
                bounded = stop - since
                bounded_names.update(bounded_here)
                after_bounded = None
            elif bounded is not None and after_bounded is None:
                after_bounded = stop - since
        else:
            content = stop - since
            if bounded is not None and after_bounded is None:
                after_bounded = stop - since
    return content, motion, sorted(names), bounded, sorted(bounded_names), was_incomplete, after_bounded


def ends_of(marks, since, until):
    """Until when, in seconds behind `since`, pictures were made for what was asked, and until when only for what still moved behind it; the names of that. A picture in which no pixel is another than before (`same`) counts for neither. A program before 27 December says neither."""
    content, motion, names, _, _, _, _ = ends_detailed(marks, since, until)
    return content, motion, names


def visits_of(marks, since, until):
    """The pictures begun in this time that name the place they show: {visit: (what brought the user there, its number, when it was heard, the place, [(begun, done, what of it was lacking, what it was made for)])}.
    None for a program that names none (before 29 December 2026)."""
    named = {(start, thread): what.split(" ", 7) for start, _, _, thread, what in marks if what.startswith("shows visit ")}
    if not named:
        return None
    out = {}
    for start, stop, _, thread, what in marks:
        if what.startswith("turn drew ") and since <= start < until and (one := named.get((start, thread))):
            _, _, visit, _, by, number, _, rest = one
            heard, _, place = rest.partition(" ")
            parts = what.split(" ")
            out.setdefault(int(visit), (by, int(number), int(heard) / 1e9, place, []))[4].append((start, stop, "" if parts[4] == "-" else parts[4], parts[5]))
    return out


def turn_of_command(marks, since, until):
    """When the first turn was begun that a command took by itself: the loop of the window looks into its lists before each of its own (`take`), and no command does. By that a program without names tells which picture the page
    of a command is in first, for the command has turned the page before its turn. None where no command came."""
    last = None
    for start, _, _, thread, what in sorted(one for one in marks if one[4].startswith("turn ") or one[4] == "take"):
        if start >= until:
            return None
        if what == "take":
            last = thread
        else:
            if start >= since and last != thread:
                return start
            last = None
    return None


def still_lacking(pictures):
    """The place of the last picture in which the page lacked something that somebody could see, -1 for none. Something may be made anew behind a page that stands, a finding of all hours in place of its newest ones: while the
    old one stays and what comes is the same to the pixel (`same`), nobody has waited for it. One new pixel for content between the first picture that lacks it and the one that has it again, and it counts.
    So does everything that is lacking before the page has stood whole once, whatever its pictures were made for."""
    last, begun, changes, stood = -1, None, False, False
    for at, (_, _, lacks, made_for) in enumerate(pictures):
        if not lacks and begun is None:
            stood = True
            continue
        begun = at if begun is None else begun
        changes = changes or not stood or made_for != "same" and not made_for.startswith("motion:")
        if not lacks:
            last, begun, changes, stood = at - 1 if changes else last, None, False, True
    return last if begun is None else len(pictures) - 1


def answer_of(marks, since, until, page, by):
    """When the page that was asked for at `since` stood, by the pictures of that page and of that very deed: {first, whole, content} in seconds behind it, where `whole` is the first picture that lacks nothing with none
    behind it that does (`still_lacking`), and `content` the last one made for content; or {no: why there is no measurement}. `by`: click, key or command, what this tool did. `until`: when it did the next thing.
    A picture of another page, or of the same one that an earlier deed brought, is never taken, and nothing takes its place: neither the deed itself nor the last picture there was.
    For a program without names, `rule` says by what else the picture was told: `command` as exactly; `earliest` by the first picture made for content that lacks nothing, which may still be of the page before: so that
    program is never told to be slower than it was."""
    visits, rule = visits_of(marks, since, until), "named"
    if visits is None:
        rule = "command" if by == "command" else "earliest"
        begun = turn_of_command(marks, since, until) if by == "command" else since
        if begun is None:
            return {"no": "no turn of a command came"}
        pictures = []
        for start, stop, _, _, what in marks:
            if what.startswith("turn drew ") and begun <= start < until and len(parts := what.split(" ")) == 6:
                pictures.append((start, stop, "" if parts[4] == "-" else parts[4], parts[5]))
        if rule == "earliest":
            pictures = [one for one in pictures if not one[2] and one[3] == "content"][:1]
    else:
        ours = [one for one in visits.values() if one[3] == f"page {page}" and one[0] == by and since <= one[2] < until]
        if len(ours) != 1:
            seen = "; ".join(f"visit {visit} of {one[3]} by {one[0]} {one[1]}" for visit, one in sorted(visits.items())) or "no picture"
            return {"no": f"{len(ours) or 'no'} visit{'s' if len(ours) > 1 else ''} of {page} by a {by} of this step ({seen})"}
        pictures = ours[0][4]
    if not pictures:
        return {"no": f"no picture of {page} came"}
    lacking = still_lacking(pictures)
    content = [stop for _, stop, _, made_for in pictures if made_for == "content"]
    out = {"rule": rule, "first": pictures[0][1] - since, "whole": pictures[lacking + 1][1] - since if lacking + 1 < len(pictures) else None, "content": content[-1] - since if content else None}
    return out if out["whole"] is not None else {**out, "no": f"{page} lacked {pictures[-1][2]} until the end"}


def whole_in_play(marks, since, until):
    """A page that was clicked while time plays: every picture shows another hour, so what counts is the first one in which the program lacks no widget of it. Its time behind the click, or None, and how many pictures lacked some before it.
    The program names the page behind its first picture (`shows PAGE visit N`): those before are of the page that was left, whole as they are. None for both where it names none."""
    drew, first = [], None
    for start, stop, _, _, what in marks:
        if since <= start <= until:
            if what.startswith("turn drew "):
                drew.append((stop, any(name.startswith("widget") for name in what.split(" ")[4].split(","))))
            elif what.startswith("shows ") and first is None and drew:
                first = len(drew) - 1
    if first is None:
        return None, None
    whole_at = next((n for n, (_, lacks) in enumerate(drew) if n >= first and not lacks), None)
    return (None, len(drew) - first) if whole_at is None else (drew[whole_at][0] - since, whole_at - first)


def behind_click(pictures, since):
    """What the screen showed of a page behind the click on its tab, by every fourth pixel outside of the side bar, exactly: when the first picture of it came, when the last one that was another than the one before it, both in
    seconds, and in how many of these pixels the pictures behind the first one were others. With 0 the first picture behind the click is the page at rest."""
    news = [(one.at - since, one.changed - one.aside) for one in pictures if one.at > since and one.changed > one.aside]
    return {"page": news[0][0], "stood": news[-1][0], "patched": sum(count for _, count in news[1:])} if news else {}


def layer_faults(wanted, lacks):
    """Per-layer hour mismatches and missing parts in one turn's `lacks` field.

    Tokens of the form `layer=HOUR` pass when `HOUR == wanted` and fail when they show another hour.
    Any other non-empty token (such as `layers`, `map`, `opening`, `art`, `widget3`) is missing.
    """
    if not lacks or lacks == "-":
        return []
    out = []
    for raw in lacks.split(","):
        token = raw.strip()
        if not token or token == "-":
            continue
        if "=" in token:
            _, _, hour_text = token.partition("=")
            try:
                hour = int(hour_text)
            except ValueError:
                out.append(token)
                continue
            if wanted and hour != wanted:
                out.append(token)
        else:
            out.append(token)
    return out


def _lag(asked, shown):
    if not shown:
        return len(asked)
    steps = range(1, len(asked))
    return next((back for back in steps if min(asked[-back - 1], asked[-back]) <= shown <= max(asked[-back - 1], asked[-back]) and shown != asked[-back]), len(asked))


FADES = 0.06, 0.17   # seconds behind a click in which hardly anything but its fades and slides asks for pictures


def filled(marks, since, beat):
    """How evenly what still moves behind a click is seen: which part of the screen's beats, each so many seconds long, had a new picture between FADES. None where nothing moved for that long."""
    ends = [stop - since for start, stop, _, _, what in marks if what.startswith("turn drew ") and since <= start and stop - since < FADES[1]]
    gaps = [later - one for one, later in zip(ends, ends[1:]) if later > FADES[0]]
    if len(gaps) < 3 or sum(gaps) < 5 * beat:
        return None
    return 1 - sum(max(0, round(gap / beat) - 1) for gap in gaps) / round(sum(gaps) / beat)


def behind(turns):
    """For each picture how many pictures ago the hour that it shows was the one asked for. An hour that playing has skipped counts as the picture before it."""
    out, asked = [], []
    for _, _, wanted, shown, lacks in turns:
        asked.append(wanted)
        if not wanted or shown < 0:
            out.append(0)
            continue
        lag = 0 if shown == wanted else _lag(asked, shown)
        for token in layer_faults(wanted, lacks):
            if "=" in token:
                try:
                    layer_hour = int(token.partition("=")[2])
                except ValueError:
                    continue
                lag = max(lag, _lag(asked, layer_hour))
        out.append(lag)
    return out


def share(values, part):
    values = sorted(values)
    return values[min(len(values) - 1, int(len(values) * part))] if values else 0


def _named_layers(lacks):
    if not lacks or lacks == "-":
        return set()
    out = set()
    for raw in lacks.split(","):
        token = raw.strip()
        if "=" in token:
            out.add(token.partition("=")[0])
    return out


def handed_over(marks, begin, end, beat):
    """How often the picture stood in the hand-over to the card for more than a beat and a half, and the longest in ms: the driver may hold it for one beat, so more is somebody else who sends meanwhile. None where the program doesn't say."""
    took = [stop - start for start, stop, _, _, what in marks if what == "hand-over" and begin <= start <= end]
    return [sum(1 for one in took if one > beat * 1.5), max(took) * 1000] if took else None


def parts_of(marks, begin, end):
    """What each picture of a step cost by part, in ms of the thread that draws: [{part: ms}], out of the lines `parts hear 41200 state 9800 ..` beside the turns. Empty for a program that doesn't say (before 28 December 2026)."""
    clock = next((own / cycles for own, cycles in _clocks(marks)), None)
    out = []
    for start, _, _, _, what in marks:
        if clock and what.startswith("parts ") and begin <= start <= end:
            words = what.split(" ")[1:]
            out.append({name: int(cycles) * clock for name, cycles in zip(words[::2], words[1::2])})
    return out


def _clocks(marks):
    """(ms, cycles) of what says both: the clock of the cycles stands in the marks' own list alone."""
    return [(1000.0, marks.clock * 1e9)] if getattr(marks, "clock", 0) else []


def parts_told(pictures, dearest=10):
    """The parts of a picture, the dearest first: [part, mean, middle, 95 of 100, longest, mean in the dearest twentieth], and the dearest pictures, each with its three largest parts. None without any."""
    if not pictures:
        return None
    whole_ = [sum(one.values()) for one in pictures]
    order = sorted(range(len(pictures)), key=lambda at: -whole_[at])
    dear = order[:max(1, len(order) // 20)]
    rows = []
    for name in {name for one in pictures for name in one}:
        took = [one.get(name, 0) for one in pictures]
        rows.append([name, sum(took) / len(took), share(took, .5), share(took, .95), max(took), sum(took[at] for at in dear) / len(dear)])
    return {"all": [share(whole_, .5), share(whole_, .95), max(whole_)], "parts": sorted(rows, key=lambda row: -row[1]),
            "dearest": [[whole_[at], sorted(([ms, name] for name, ms in pictures[at].items()), reverse=True)[:3]] for at in order[:dearest]]}


def slept_away(marks, begin, end, beat):
    """How many pictures of what moves came more than 1.4 beats behind the last one only because the program itself had slept between them, and the longest of those sleeps in ms: turn behind turn they would have been in time.
    Estimate rest from the end of post-turn work to the next room mark. Older logs have only the picture's end.
    A map round also occupies the gap. A thread paused by the system can look asleep too."""
    drew = [one for one in marks if begin <= one[0] <= end and one[4].startswith("turn ")]
    rooms, rounds = (sorted(one[0] for one in marks if one[4] == name) for name in ("room", "round"))
    finished = sorted(one[1] for one in marks if one[4] == "behind it")
    if not drew or not rooms:
        return None
    out = []
    for (_, last, *_, before), (start, stop, *_, what) in zip(drew, drew[1:]):
        at = bisect_right(rooms, start) - 1
        if at < 0 or rooms[at] <= last or bisect_right(rounds, last) != bisect_right(rounds, rooms[at]):
            continue
        after = bisect_right(finished, rooms[at]) - 1
        rested_at = max(last, finished[after]) if after >= 0 else last
        slept = rooms[at] - rested_at
        if before.startswith("turn drew") and what.startswith("turn drew") and stop - last > beat * 1.4 and stop - last - slept < beat:
            out.append(slept * 1000)
    return [len(out), max(out, default=0)]


def pictures_told(turns, made=None):
    """What a judge wants to know of the pictures of a step. `made`: how long each took by the clock (`made_by_clock`)."""
    if not turns:
        return None
    own, passed, late = [one[1] or 0 for one in turns], [one[0] for one in turns], behind(turns)
    expected_layers = set().union(*(_named_layers(one[4]) for one in turns))
    faults = []
    for one in turns:
        row_faults = layer_faults(one[2], one[4])
        if expected_layers:
            present = _named_layers(one[4])
            for missing_layer in sorted(expected_layers - present):
                row_faults.append(f"{missing_layer}=missing")
        faults.append(row_faults)
    wrong = [
        {"frame": idx, "asked": one[2], "shown": one[3], "behind": late[idx], "layers": faults[idx]}
        for idx, one in enumerate(turns)
        if late[idx] > 0 or faults[idx]
    ]
    return {"count": len(turns), **({"made": [share(made, .5), share(made, .95), max(made)]} if made else {}), "own": [share(own, .5), share(own, .95), max(own)], "passed": [share(passed, .5), share(passed, .95), max(passed)],
            "behind": [share(late, .5), share(late, .95), max(late)], "missing": sum(1 for one in faults if one), "wrong": wrong}


def waterfall(marks, begin, end, most=8):
    """What went on beside the turns between two times, the longest first: (seconds in that time, from, to, words). The same work of one kind is added up."""
    held = {}
    for start, stop, own, _, what in marks:
        if stop <= begin or start >= end or what in FRAME:
            continue
        what = "turn" if what.startswith("turn ") else what
        there = held.setdefault(what, [0.0, 1e18, 0.0, 0])
        there[0] += min(stop, end) - max(start, begin)
        there[1], there[2], there[3] = min(there[1], max(start, begin) - begin), max(there[2], min(stop, end) - begin), there[3] + 1
    return sorted(((spent, first, last, count, what) for what, (spent, first, last, count) in held.items()), reverse=True)[:most]


def under_way(marks, stood, clicked, since):
    """The work that went on the longest behind the map that stood, of what nobody had clicked for yet: (seconds behind `since` at which it ended, words), or None."""
    return max(((stop - since, what[:200]) for start, stop, _, _, what in marks if start < clicked and stop > stood and not what.startswith("turn ") and what not in FRAME), default=None)


def in_all(rows):
    """Seconds from the start of the program until the last page of the first look stood, without the pauses of this tool; None if one of them never did or wasn't flown. Work in the background counts
    when the first click waited for it."""
    looks = [at for at, row in enumerate(rows) if row["of"] == "first look"]
    if not looks or rows[0]["do"] != "start" or any(row.get("fault") for row in rows[:looks[-1] + 1]):
        return None
    ahead = [whole(row) for row in rows[:looks[0]] if row["do"] == "start" or row["do"] == "background" and row["named"]]
    pages = [whole(rows[at]) for at in looks]
    return None if None in ahead + pages else max(ahead) + sum(pages)


def ordered(steps, at_once):
    """The steps in the order in which they are flown. `at_once`: the background is only waited for behind the first look at the pages."""
    if not at_once:
        return steps
    late, rest = [step for step in steps if step["do"] == "background"], [step for step in steps if step["do"] != "background"]
    behind_ = next((at for at, step in enumerate(rest) if step["do"] == "pages"), 0) + 1
    return rest[:behind_] + late + rest[behind_:]


def _wrong_summary(entries, most=5):
    parts = []
    for one in entries[:most]:
        layers = ", ".join(one.get("layers") or ()) or "unspecified"
        parts.append(f"frame {one['frame']}: asked {one['asked']}, shown {one['shown']}, layers: {layers}")
    if len(entries) > most:
        parts.append(f"+{len(entries) - most} more")
    return "; ".join(parts)


def misses(script, rows):
    """What doesn't keep to the goals, one line each."""
    out, goals = [f"{row['step']}: {row['fault']}" for row in rows if row.get("fault")], {step["name"]: step for step in script["steps"]}
    limits = script["moves"]
    if any("since" in row for row in rows) and not any(row.get("beside") or row.get("lacks") for row in rows):
        out.append("nobody has held these ends beside another program's (`journey beside`): what never comes isn't seen")
    for row in rows:
        step = goals.get(row["of"])
        if step is None or row.get("fault") or "goal" not in step:
            continue
        if doubt(row):
            out.append(f"{row['step']}: {doubt(row)}")
        if (row.get("answer") or {}).get("no"):
            out.append(f"{row['step']}: no measurement: {row['answer']['no']}")
            continue
        time_ = row["seconds"] if row["do"] == "close" else whole(row)
        if time_ is None or time_ > step["goal"]:
            out.append(f"{row['step']}: whole after {told(time_)}, goal {told(step['goal'])}")
        if row.get("lacking"):
            out.append(f"{row['step']}: {row['lacking']} pictures behind the click lacked a widget of the page")
        if row.get("patched"):
            out.append(f"{row['step']}: the first picture behind the click is not the page at rest: {row['patched']} pixels became others until {told(row['stood'])}")
        if row.get("filled") is not None and row["filled"] < limits["filled"]:
            out.append(f"{row['step']}: what moves behind the click fills {row['filled'] * 100:.0f} % of the screen's beats, goal {limits['filled'] * 100:.0f}")
        if row["do"] == "free":
            rate = row["real_rate"]
            if not rate["proved"]:
                out.append(f"{row['step']}: {rate_told(rate)}")
                continue
            out += [f"{row['step']}: a picture of the {name} took {rate[side]['longest_ms']:.1f} ms with nobody who holds it, goal {LONGEST}" for name, side in (("thread", "thread"), ("card", "card_done")) if rate[side]["longest_ms"] > LONGEST]
            if rate["exact"] < rate["pictures"]:
                out.append(f"{row['step']}: {rate['pictures'] - rate['exact']} of {rate['pictures']} pictures not at the asked hour")
        if row["do"] not in MOVES:
            continue
        if row["dropped"] > limits["dropped"]:
            out.append(f"{row['step']}: {drops_told(row)} turns of the screen without a new picture")
        late = row.get("together", 0)
        if late and "screen_dropped" in row:
            # A beat without a sample may have had no picture to take. Older flights kept only the number of samples.
            samples = round(row["a_second"] * (row["ended"] - row["began"]))
            late = row.get("unsampled", row["of_turns"] + 1 - samples) - row["dropped"]
        if late > row.get("of_turns", 0) / 100:
            how_many = f"about {late}" if "screen_dropped" in row else str(late)
            out.append(f"{row['step']}: this tool came too late for {how_many} of {row['of_turns']} turns: fly it again on a quiet computer")
        seen = row.get("turns")
        if not seen or not seen.get("count"):
            out.append(f"{row['step']}: no picture marks recorded (cannot verify per-frame hour or layer completeness)")
            continue
        if row.get("handed") and row["handed"][0]:
            out.append(f"{row['step']}: {row['handed'][0]} pictures stood for more than a beat and a half in the hand-over to the card, the longest for {row['handed'][1]:.0f} ms")
        # A single one may be the system's, which stops a thread now and then: once in seventeen flights without any such sleep.
        if row["dropped"] and row.get("slept") and row["slept"][0] > 1:
            out.append(f"{row['step']}: {row['slept'][0]} pictures came late because the program slept while something moved, the longest for {row['slept'][1]:.0f} ms")
        if low := [f"{library} at {level}" for library, level in row.get("drivers") or () if level < drivers.HIGHEST]:
            out.append(f"{row['step']}: {len(low)} of {len(row['drivers'])} threads of the graphics driver stand below the one that draws while time plays: {', '.join(low[:8])}")
        clock = [("the dearest picture, by the clock without the wait for the screen", seen["made"][2], limits["longest"]), ("95 of 100 pictures, by the clock without the wait for the screen", seen["made"][1], limits["most"])] if seen.get("made") else []
        for name, value, most in (*clock, ("the dearest picture, thread time", seen["own"][2], limits["longest"]), ("95 of 100 pictures, thread time", seen["own"][1], limits["most"])):
            if value > most:
                out.append(f"{row['step']}: {name} {value:.1f} ms, goal {most}")
        if seen["behind"][2] > limits["behind"]:
            bad = [one for one in seen.get("wrong") or () if one.get("behind", 0) > limits["behind"]]
            detail = f" ({_wrong_summary(bad)})" if bad else ""
            out.append(f"{row['step']}: up to {seen['behind'][2]} pictures behind the asked hour{detail}")
        if seen["missing"] > limits["missing"]:
            bad = [one for one in seen.get("wrong") or () if one.get("layers")]
            detail = f" ({_wrong_summary(bad)})" if bad else ""
            out.append(f"{row['step']}: something is missing in {seen['missing']} of {seen['count']} pictures{detail}")
    return out


def told(seconds):
    return "never" if seconds is None else f"{seconds * 1000:.0f} ms" if seconds < 1 else f"{seconds:.1f} s"


def table(flights):
    """Markdown: a row a step, a column a flight. `flights`: (name, rows). Flights with other numbers of threads aren't held against each other; an older one doesn't say its number."""
    named = [(name, next((row["threads"] for row in rows if "threads" in row), None)) for name, rows in flights]
    if len({count for _, count in named if count}) > 1:
        raise Refused("these flights had other numbers of threads: " + ", ".join(f"{name} {count or '(not said)'}" for name, count in named))
    steps = []
    for _, rows in flights:
        for row in rows:
            if row["step"] not in steps:
                steps.append(row["step"])
    lines = ["| step | " + " | ".join(f"{name} ({count} threads)" if count else name for name, count in named) + " |", "|---" * (len(flights) + 1) + "|"]
    for step in steps:
        cells = []
        for _, rows in flights:
            row = next((one for one in rows if one["step"] == step), None)
            cells.append("-" if row is None else cell(row))
        lines.append(f"| {step} | " + " | ".join(cells) + " |")
    sums = [in_all(rows) for _, rows in flights]
    if any(sums):
        lines.append("| **start and first looks** | " + " | ".join("-" if one is None else told(one) for one in sums) + " |")
    if any(row.get("private") for _, rows in flights for row in rows):
        lines += ["", "| private bytes behind the step, MB | " + " | ".join(name for name, _ in flights) + " |", "|---" * (len(flights) + 1) + "|"]
        for step in steps:
            held = [next((row["private"] for row in rows if row["step"] == step and row.get("private")), None) for _, rows in flights]
            if any(held):
                lines.append(f"| {step} | " + " | ".join(f"{one / 1e6:,.0f}" if one else "-" for one in held) + " |")
    alone = [name for name, rows in flights if not any(row.get("beside") or row.get("lacks") for row in rows)]
    if alone:
        lines += ["", f"Not held beside another program, so what never comes isn't told: {', '.join(alone)}."]
    return "\n".join(lines)


def cell(row):
    if row.get("fault"):
        return f"not flown: {row['fault'][:60]}"
    if row["do"] == "close":
        return told(row["seconds"])
    if row["do"] == "background":
        ran = row.get("under_way")
        text = "the program names none" if not row["named"] else f"not done after {told(row['asked'])}" if row["word"] is None else f"done after {told(row['word'])}"
        return text + (f"; what it had begun before the first click ended at {told(ran[0])}: {ran[1][:60]}" if ran and ran[0] > (row["word"] or 0) else "")
    if row["do"] == "free":
        return rate_told(row["real_rate"]) if "real_rate" in row else "flown"
    if (row.get("answer") or {}).get("no"):
        return f"no measurement: {row['answer']['no']}"
    moving = still_moving(row)
    if row.get("word") is not None:
        text = f"all there {told(all_there(row))}" if moving is not None else told(whole(row))
    else:
        text = f"never; the picture {told(row.get('picture'))}"
    if (row.get("answer") or {}).get("rule") == "earliest":
        text = f"at the earliest {text}"
    if (row.get("glides") or 0) > (row.get("picture") or 0) + LAG:
        text += f", glides until {told(row['glides'])}"
    if why := doubt(row):
        text = why if short_film(row) else f"{why}; nothing more came after {text}"
    if row["do"] == "start":
        text = f"{text} (window {told(row['window'])})"
    if row.get("unsure"):
        text += f"; the map's report never agreed ({row['unsure'][:80]})"
    if row.get("uncalm"):
        text += f"; begun before the map stood ({row['uncalm'][:60]})"
    if moving is not None:
        moved_names = row.get("bounded_moved") or [name for name in row.get("moved") or () if name not in AMBIENT]
        who = f" ({', '.join(moved_names)})" if moved_names else ""
        text += f"; still moving until {told(moving)}{who}"
    elif row.get("motion"):
        text += f"; {', '.join(row['moved'])} until {told(row['motion'])}"
    if row.get("filled") is not None:
        text += f" in {row['filled'] * 100:.0f} % of the beats"
    if row.get("lacking") is not None:
        text += f"; {row['lacking']} pictures behind the click lacked a widget"
    if row.get("page") is not None:
        text += f"; the page's first picture {told(row['page'])}" + (f", then others in {row['patched']} pixels until {told(row['stood'])}" if row["patched"] else ", and it is the page at rest")
    if row["do"] in MOVES:
        text += f"; {row['a_second']:.0f} pictures a second, longest gap {row['gap']:.0f} ms, dropped {drops_told(row)} of {row.get('of_turns', '?')}"
        if row.get("jumped"):
            text += f" ({row['jumped']} of them where this tool sent the campaign back to its start)"
        if row.get("together"):
            text += f"; the desktop combined {row['together']} extra pictures"
        if row.get("unchanged"):
            text += f"; {row['unchanged']} showed nothing new"
        if (row.get("camera") or {}).get("height"):
            text += f"; ends at height {row['camera']['height']:.0f}"
        if row.get("days"):
            text += f"; across {row['days']:.0f} days"
        if row.get("turns"):
            seen = row["turns"]
            text += f"; a picture {seen['own'][1]:.1f} ms, at most {seen['own'][2]:.1f}; behind {seen['behind'][2]}; missing in {seen['missing']}"
    return text


# The flight.

class Agent:
    """One connection that stays. A question costs the app a turn and nobody a new program."""

    def __init__(self, programs, exe, data, environment, before=()):
        self.server = programs.start([*before, str(exe), "mcp", "--groups", "app", "--data", str(data)], env={**{name: value for name, value in environment.items() if name != "BATTLEPLAN_MARKS"}, "BATTLEPLAN_CLI_SHIM": "1"}, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.lines, self.asked = queue.Queue(), 0
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in iter(self.server.stdout.readline, b""):
            self.lines.put((time.perf_counter(), line))
        self.lines.put((time.perf_counter(), b""))

    def send(self, name, **given):
        self.asked += 1
        self.server.stdin.write((json.dumps({"jsonrpc": "2.0", "id": self.asked, "method": "tools/call", "params": {
            "name": name, "arguments": {"session": "window", **given}, "_meta": SPOKEN}}) + "\n").encode())
        self.server.stdin.flush()
        return self.asked

    def take(self, number, limit=200):
        """The answer and when it came."""
        while True:
            try:
                at, line = self.lines.get(timeout=limit)
            except queue.Empty:
                raise Refused(f"no answer in {limit} s") from None
            if not line:
                raise Refused("the program ended, or its connection did")
            answer = json.loads(line)
            if answer.get("id") == number:
                break
        if "result" not in answer:
            return at, {"ok": False, "error": answer.get("error")}
        text = answer["result"]["content"][0]["text"]
        try:
            return at, json.loads(text)
        except ValueError:
            return at, {"ok": False, "error": text}

    def ask(self, name, **given):
        _, reply = self.take(self.send(name, **given))
        if not reply.get("ok"):
            raise Refused(f"{name} {given}: {json.dumps(reply.get('error'))[:600]}")
        return reply["result"]


def card_of(marks):
    """The card that the program says it draws with, `NAME (BACKEND, KIND)`; None from one that doesn't say."""
    return next((what.removeprefix("drawn by: ") for *_, what in reversed(marks) if what.startswith("drawn by: ")), None)


def other_card(card, environment):
    """Why a flight is not of the card that the variables of the wgpu crate ask for, or None. A flight for the small chip once ran on the large card, and nothing said so."""
    name, power = environment.get("WGPU_ADAPTER_NAME", "").strip(), environment.get("WGPU_POWER_PREF", "").strip().lower()
    if not name and power != "low":
        return None
    if card is None:
        return "a card was asked for, and the program doesn't say which one it draws with"
    if name and name.lower() not in card.lower():
        return f"WGPU_ADAPTER_NAME asks for {name}, and it was {card}"
    return f"WGPU_POWER_PREF asks for the card that takes less, and it was {card}" if not name and "DiscreteGpu" in card else None


def threads_of(environment, cores):
    """What the program flies with: all threads of the computer, or `--cores` of them. What the shell or the compiler's own limits say is taken out, so nobody is timed with four by accident."""
    kept = {name: value for name, value in environment.items() if name not in ("BLOOD_THREADS", "BLOOD_JOBS")}
    return ({**kept, "BLOOD_THREADS": str(cores)}, cores) if cores else (kept, os.cpu_count())


def is_of(step, unpaced):
    """Whether a flight has this step: what is counted without the screen's beat is a flight of its own, and what the screen shows is told by its beats alone."""
    return step["do"] in ("start", "background", "close") or (step["do"] == "free") == unpaced


class Flight:
    def __init__(self, exe, recording, stack, out, cores=0, memory=8, patience=PATIENCE, film=BEHIND, unpaced=False, size=SIZE):
        import inputs
        import machine
        import screen
        import started
        self.machine, self.seen = machine, screen
        self.exe, self.recording, self.out, self.patience = Path(exe).resolve(), Path(recording).resolve(), out, patience
        self.unpaced, self.size = unpaced, size
        self.data = out / "home" / "data"
        if not (self.data / inputs.APP_FOLDER).is_dir():
            inputs.profile(self.data, stack)
        environment, self.has_threads = threads_of(inputs.private(out / "home" / "private"), cores)
        self.environment = {**environment, "SDL_AUDIO_DRIVER": "dummy", "BATTLEPLAN_MARKS": "1"}
        if unpaced:
            self.environment["BATTLEPLAN_UNPACED"] = "1"
        started.MEMORY = memory << 30
        self.programs = started.Programs(memory_gib=memory)
        # As a user starts it: with a class of the job's own the program could not put the thread that draws first (`go_first` in app/start).
        self.programs.job.configure(affinity=(1 << cores) - 1 if cores else 0, priority=0, kill_on_close=True, memory=memory << 30, job_memory=memory << 30)
        self.screen, self.kernel, self.rows, self.script = screen.Screen(round(self.size[0] * SIDE)), self.programs.job.k, [], None
        self.agent = self.window = self.hand = self.app = self.film = self.uncalm = None
        # When the program last named its work in the background, whether it did so in this step, since when nothing else is awaited beside it, and whether that ever lasted as long as a yes has to: ours names
        # it for a widget that waits, and alone only for some hundredths of a second while a page turns.
        self.began, self.named, self.is_behind, self.alone, self.works, self.at_once = 0.0, None, False, None, False, False
        self.behind, self.over, self.is_over = film, 0, threading.Event()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.is_over.set()
        self.screen.close()
        self.programs.end()
        self.programs.__exit__()

    def fly(self, script, only=(), at_once=False):
        self.script, self.at_once = script, at_once
        for step in ordered(script["steps"], at_once):
            if only and step["do"] not in only and step["do"] not in ("start", "background", "close") or not is_of(step, self.unpaced):
                continue
            try:
                if self.window:
                    self.seen.on_top(self.window, self.corner)
                getattr(self, step["do"])(step)
            except Refused as why:
                if self.app is None or self.app.poll() is not None:
                    raise Refused(f"{step['name']}: {why}; the program has ended with {self.app and self.app.poll()}") from why
                self.note(step, fault=str(why))
        return self.rows

    def watch(self):
        """Another window that lies over the measured one for a moment is in its pictures."""
        while not self.is_over.wait(0.1):
            self.over = max(self.over, self.seen.covered(self.window))

    def begin(self, keeps=True):
        self.over = 0
        self.screen.begin(keeps)

    # When everything stands.

    def ready(self, since, on_map, heard=True, aside=False, behind=None):
        """`aside`: the side bar is no part of what is to stand. `behind`: how long the map is followed behind its end, if not as long as always."""
        end = since + self.patience
        while heard and time.perf_counter() < since + HEARD and not any(one.at > since and self.much(one, self.is_behind) > FEW for one in self.screen.pictures):
            time.sleep(0.001)
        waited, before, word, self.is_behind, self.alone = [], None, None, False, None
        while True:
            at, waits = self.awaited()
            lacks = self.reasons(waits) or self.opens()
            if not lacks:
                word = word or at
                if at - word >= STEADY:
                    break
            else:
                word = None
                if lacks != before:
                    before = lacks
                    waited.append((round(at - since, 3), f"{lacks} [{self.map_lacks()}]" if "Map: " in lacks and self.on_map() else lacks))
            if time.perf_counter() > end:
                break
            time.sleep(PAUSE)
        aside = aside or self.is_behind
        moves = on_map or not self.screen.quiet(QUIET, 6, FEW + 1, aside)
        if on_map:
            time.sleep(self.behind if behind is None else behind)
        film_end, seen = time.perf_counter(), [(one.at, self.much(one, aside), one.blocks) for one in self.screen.pictures]
        sure = unsure = None
        while word and self.on_map():
            unsure, sure = self.map_lacks(), time.perf_counter() - since
            if not unsure or time.perf_counter() > max(end, word + 10):
                break
            time.sleep(PAUSE)
        changed = [at for at, much, _ in seen if at > since and much > FEW]
        picture, came = last_change([(at, much, but_side(blocks) if aside else blocks) for at, much, blocks in seen if at > since or moves], since, moves, film_end)
        self.film = (since, film_end, [(at, blocks) for at, _, blocks in seen if blocks is not None]) if moves else None
        row = {"word": word and word - since, "sure": sure, **({"unsure": unsure} if unsure else {}), **({"aside": True} if aside else {}), "picture": picture, "first": changed[0] - since if changed else None, "waited": waited, "since": since, "moves": moves, "came": came}
        if on_map and word is not None:
            row["watched"] = film_end - word
        return row

    def much(self, picture, aside):
        return picture.changed - (picture.aside if aside else 0)

    def awaited(self):
        """What the program still waits for, and when it said so."""
        at, reply = self.agent.take(self.agent.send("app_wait", pictured=True, timeout=ASKED), 60)
        if reply.get("ok"):
            self.alone = None
            return at, []
        told_ = reply.get("error") or {}
        if not isinstance(told_, dict):
            return at, [{"title": "BattlePlan", "reason": str(told_)[:300]}]
        waits = (told_.get("details") or {}).get("waiting") or [{"title": "BattlePlan", "reason": told_.get("message") or "no reason"}]
        if any(is_background(one) for one in waits):
            self.named, self.is_behind = at, True
        self.alone = (self.alone or at) if all(is_background(one) for one in waits) else None
        self.works = self.works or self.alone is not None and at - self.alone >= STEADY
        return at, waits

    def reasons(self, waits):
        """What holds this step up, in words."""
        return "; ".join(f"{one.get('title')}: {one.get('reason') or 'not there'}" for one in held_up(waits, self.is_updating))[:900]

    def is_updating(self):
        """Whether a widget on the page shows only that the analytics are being brought up to date."""
        page = self.agent.ask("app_state", fields="page").get("page") or {}
        return any(one.get("body") == UPDATING for one in page.get("widgets") or ())

    def on_map(self):
        return self.agent.ask("app_state").get("location") == "map"

    def opens(self):
        """What the program's own word leaves out: while the recording is still being opened nothing is awaited, and `pictured` is said of an empty window."""
        state = self.agent.ask("app_state")
        if not state.get("recording") or not state.get("playhead"):
            return "no recording yet"
        if state.get("loading"):
            return f"loading {state['loading']}"[:300]
        return None

    def lacks(self):
        return self.opens() or (self.map_lacks() if self.on_map() else None)

    def map_lacks(self):
        report = self.agent.ask("app_map", report=True, timeout=0).get("report") or {}   # without a limit it waits, too
        hour = ((report.get("shown") or {}).get("hour") or {}).get("hour")
        late = [one["name"] for one in report.get("layers", []) if not one["refused"] and (not one["ready"] or one["hour"] not in (None, hour))]
        if hour is None or not report.get("loaded") or report["shown"]["stale"] or report["waiting"] or late or report["counters"]["hour"] != hour:
            return f"loaded {report.get('loaded')}, waiting {report.get('waiting')}, late {late}, counters {(report.get('counters') or {}).get('hour')} of {hour}"[:600]
        return None

    # What a hand does.

    def nodes(self, **given):
        """What stands in the window, with places in pixels of its inner part."""
        there = self.agent.ask("app_ui", limit=0, **given)
        wide = (self.screen.window[2] - self.screen.window[0]) / there["size"][0]
        return [{**node, "at": ((node["box"][0] + node["box"][2]) / 2 * wide, (node["box"][1] + node["box"][3]) / 2 * wide), "box": [side * wide for side in node["box"]]} for node in there["nodes"]]

    def place(self, name, role="button"):
        for node in self.nodes():
            if node["name"] == name and node["role"] == role:
                return node["at"]
        raise Refused(f"nothing here is named {name}")

    def note(self, step, name=None, **row):
        if step["do"] != "close" and self.window and (over := max(self.over, self.seen.covered(self.window))):
            row["fault"] = f"another window lay over it ({over} of 77 places)"
        if self.uncalm:
            row["uncalm"], self.uncalm = self.uncalm, None
        if self.app and (held := private_bytes(self.app)):
            row["private"] = held
        self.rows.append({"step": name or step["name"], "of": step["name"], "do": step["do"], "threads": self.has_threads, **row})
        (self.out / "rows.json").write_text(json.dumps(self.rows, indent=1), encoding="utf-8")
        print(f"{self.rows[-1]['step']}: {cell(self.rows[-1])}", flush=True)
        if step["do"] != "close":
            self.keep_picture(self.rows[-1]["step"])

    def keep_picture(self, name):
        """What the window shows now, and the film of a step in which something always moves."""
        import numpy
        from PIL import Image
        held = self.screen.last
        if held is not None:
            Image.fromarray(held.copy().view(numpy.uint8).reshape(*held.shape, 4)[:, :, [2, 1, 0]]).save(self.out / f"{file_of(name)}.png")
        if self.film and self.film[2]:
            since, end, film = self.film
            numpy.savez_compressed(self.out / f"{file_of(name)}.npz", since=since, end=end, times=[at for at, _ in film], blocks=numpy.stack([blocks for _, blocks in film]))
        self.film = None

    def rest(self):
        self.hand.move((self.size[0] * REST[0], self.size[1] * REST[1]))

    def press_at(self, step, at, on_map, name=None, **row):
        before = self.there() if "expects" in step else None
        self.begin()
        since = self.hand.click(at)
        if on_map:   # as somebody does it: the pointer goes away behind the click, not within its picture. Nobody waits for it, or every click would take so long.
            threading.Timer(0.06, self.rest).start()
        row.update(self.ready(since, on_map))
        if self.film:
            mark, here = step.get("expects", {}).get("mark"), (at[0] / self.size[0], at[1] / self.size[1])
            row["about"] = [round(here[side % 2] + part, 3) for side, part in enumerate(mark)] if mark else None
            row.update(of_click(self.film[2], *self.film[:2], row["about"]))
        if not on_map:
            row.update(behind_click(self.screen.pictures, since))
        if before:
            now = self.there()
            row["opened"] = sorted(now[0] - before[0])[:12]
            film = with_before(before[1], [(one.at, one.blocks) for one in self.screen.pictures if one.blocks is not None and one.at > since], since)
            why = unanswered(step["expects"], now[0] - before[0], film, (at[0] / self.size[0], at[1] / self.size[1]))
            if why:
                row["fault"] = why
        self.note(step, name, **row)
        if before and not step.get("stays"):
            self.let_go(step, before, (at[0] / self.size[0], at[1] / self.size[1]))

    def moving(self, step, act, ends=None, **row):
        """What the screen showed while `act` ran, and how long it took until everything stood behind it. `ends`: what to add to the row then."""
        self.begin(keeps=False)
        busy, began, before = self.machine.system_times(self.kernel), time.perf_counter(), self.programs.worked()
        act()
        self.rest()
        ended, after, now = time.perf_counter(), self.programs.worked(), self.machine.system_times(self.kernel)
        shown = [one for one in self.screen.pictures if began <= one.at <= ended]
        seen, turn = [one.at for one in shown], self.screen.turn
        gaps = sorted((later - one) * 1000 for one, later in zip(seen, seen[1:])) or [0]
        self.screen.begin()
        since = time.perf_counter()
        told_ = self.ready(since, True, heard=False)
        row.update(ends() if ends else {})
        row["unsampled"] = empty_beats(seen, turn)
        if row.get("jumps"):
            row["jumped"] = dropped_behind(row["jumps"], seen, turn, [one.pictures for one in shown])
        self.note(step, **told_, **row, began=began, ended=ended, a_second=len(seen) / (ended - began), gaps=[share(gaps, .5), share(gaps, .95), share(gaps, .99)], gap=gaps[-1],
                  dropped=dropped(seen, turn, [one.pictures for one in shown]), unchanged=sum(1 for one in shown if not one.changed), of_turns=round((seen[-1] - seen[0]) / turn) if seen else 0, turn=turn * 1000, together=sum(max(0, one.pictures - 1) for one in shown), processor=after - before, busy=[later - one for one, later in zip(busy, now)])

    def middle(self):
        ground = next((node for node in self.nodes() if node["name"] == "Map Surface"), None)
        if ground is None:
            raise Refused("no map is shown")
        return ground["at"]

    # The steps, by their `do`.

    def start(self, step):
        self.begin()
        log = open(self.out / "program.log", "wb")
        began = self.began = time.perf_counter()
        self.app = self.programs.start([str(self.exe), str(self.recording), "--data", str(self.data), "--size", f"{self.size[0]}x{self.size[1]}"], env=self.environment, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        while not self.window:
            self.window = self.seen.window_of(self.app.pid)
            if self.app.poll() is not None or time.perf_counter() - began > 60:
                raise Refused("no window came")
            time.sleep(0.002)
        shown = time.perf_counter()
        self.corner = (0, 0) if self.size[0] >= 2560 or self.size[1] >= 1440 else self.seen.free_corner(self.window, CORNER)
        self.seen.on_top(self.window, self.corner)
        self.screen.window, self.hand = self.seen.inside(self.window), self.seen.Hand(self.window)
        self.rest()
        threading.Thread(target=self.watch, daemon=True).start()
        time.sleep(0.2)
        self.agent = Agent(self.programs, self.exe, self.data, self.environment)
        self.note(step, **self.ready(began, True, heard=False, aside=True, behind=BRIEF if self.at_once else None), window=shown - began, processor=self.programs.worked())

    def background(self, step):
        """Until when the program named its work in the background, from its start on. It may have stopped while a page was looked at."""
        self.begin(keeps=False)
        begun = time.perf_counter()
        while True:
            at, _ = self.awaited()
            is_done = at - (self.named or 0) >= STEADY
            if is_done and at - begun >= STEADY or at > begun + self.patience:
                break
            time.sleep(PAUSE)
        self.note(step, named=self.works, word=self.named - self.began if self.works and is_done else None, asked=at - self.began, since=self.began)

    def pages(self, step):
        step = self.placed(step)
        time.sleep(step.get("rests", 0))
        places = {node["name"]: node["at"] for node in self.nodes() if node["role"] == "button" and node["name"] in PAGES}
        if missing := [page for page in PAGES if page not in places]:
            raise Refused(f"no button for {', '.join(missing)}")
        if step.get("speed"):
            return self.pages_in_play(step, places)
        for page in PAGES:
            self.press_at(step, places[page], False, f"{step['name']}: {page}", asked={"page": page, "by": "click"})

    def pages_in_play(self, step, places):
        """The same while time plays."""
        self.agent.ask("app_playback", speed=step["speed"], noSettle=True)
        self.agent.ask("app_playback", play=True, noSettle=True)
        time.sleep(1)
        try:
            for page in PAGES:
                self.begin(keeps=False)
                since = self.hand.click(places[page])
                time.sleep(BEHIND_TAB)
                self.note(step, f"{step['name']}: {page}", plays=True, since=since, until=time.perf_counter(), word=None, picture=None)
        finally:
            self.agent.ask("app_playback", pause=True, noSettle=True)

    def press(self, step):
        self.press_at(step, self.place(step["node"]), step["on"] == "map")

    def turn_wheel(self, notches, every, at=None):
        wide, high = self.screen.window[2] - self.screen.window[0], self.screen.window[3] - self.screen.window[1]
        at = at or (wide * self.script["europe"][0], high * self.script["europe"][1])
        for _ in range(abs(notches)):
            self.hand.wheel(1 if notches > 0 else -1, at)
            time.sleep(every)

    def drag(self, at, by, seconds, button="middle"):
        # As often as a common mouse tells of itself, and more often than any screen turns: a turn in which the hand stood still would count against the program.
        count, began = max(1, int(seconds * (1000 if self.unpaced else 250))), time.perf_counter()
        self.hand.take_hold(at, button)
        for step in range(1, count + 1):
            self.hand.move((at[0] + by[0] * step / count, at[1] + by[1] * step / count))
            time.sleep(max(0, began + step * seconds / count - time.perf_counter()))
        self.hand.up(button)

    def camera(self):
        return (self.agent.ask("app_state", fields="map").get("map") or {}).get("camera")

    def moved(self, before, what, step):
        """Where the camera is now, and a fault if that isn't where the step goes: a leg in which nothing moved would be the smoothest of all, and one that lost notches has less to load."""
        now = self.camera()
        if now == before:
            return {"camera": now, "fault": f"the camera did not move by {what}"}
        low, high = step.get("ends", (0, float("inf")))
        if now and not low <= now["height"] <= high:
            return {"camera": now, "fault": f"{what} brought the camera to height {now['height']:.0f} and not to {low} to {high}"}
        return {"camera": now}

    def placed(self, step):
        """The step with what is said of it for this recording, at its hour and from its place."""
        step = {**step, **step.get("places", {}).get(self.recording.stem, {})}
        if step.get("hour"):
            self.agent.ask("app_playback", seek=str(step["hour"]), noSettle=True)
        if step.get("from"):
            self.look_from(step["from"])
        return step

    def wheel(self, step):
        step = self.placed(step)
        before, at = self.camera(), self.middle()
        self.moving(step, lambda: self.turn_wheel(step["notches"], step["every"], at), lambda: self.moved(before, "the wheel", step))
        self.hold(step)

    def pan(self, step):
        step = self.placed(step)
        before, at = self.camera(), self.middle()

        def act():
            for way in step["ways"]:
                self.drag(at, way, step["seconds"])
        self.moving(step, act, lambda: self.moved(before, "the hand", step))
        self.hold(step)

    def hour_at(self, part):
        state = self.agent.ask("app_state")["recording"]
        return round(state["first"]["hour"] + (state["last"]["hour"] - state["first"]["hour"]) * part)

    def seek(self, step):
        hour = self.hour_at(step["at"])
        self.begin()
        since = time.perf_counter()
        self.agent.ask("app_playback", seek=str(hour), noSettle=True)
        self.note(step, **self.ready(since, True), target=hour)

    def play(self, step):
        if step.get("from"):
            self.look_from(step["from"])
        self.agent.ask("app_playback", speed=step["speed"], noSettle=True)
        state = self.agent.ask("app_state")
        a_second, first = state["speed"]["hoursPerSecond"], state["recording"]["first"]["hour"]
        length = (state["recording"]["last"]["hour"] - first) / a_second
        at, played, levels, sent_back = self.middle(), [], [], []

        def act():
            began, due = time.perf_counter(), 0.0
            while (now := time.perf_counter() - began) < step["seconds"]:
                # A campaign that is over in less than this begins again. The question is only put then.
                if now >= due:
                    sent_back.append(time.perf_counter())
                    self.agent.ask("app_playback", seek=str(first), noSettle=True)
                    self.agent.ask("app_playback", play=True, noSettle=True)
                    due = now + length
                    played.append(first)
                self.turn_wheel(12, 0.05)
                self.drag(at, (-420, 60), 0.7)
                self.turn_wheel(-6, 0.05)
                self.drag(at, (420, -60), 0.7)
                self.turn_wheel(-6, 0.05)
                # Behind the first round of the hand, for the program raises them on a thread of the system once time has begun to play.
                if not levels:
                    levels.extend(drivers.levels(self.app.pid))
            self.agent.ask("app_playback", pause=True, noSettle=True)
        self.moving(step, act, hours_a_second=a_second, times=played, drivers=levels, jumps=sent_back)

    def free(self, step):
        """How many pictures a second the program really makes, in a flight without the screen's beat (`--unpaced`): the screen shows no more than its beats, so what counts are the marks. A row for each thing that moves."""
        self.to_map()
        self.wait_for_start()
        for name, begin, act, end in self.unheld(step):
            begin()
            time.sleep(1)
            self.begin(keeps=False)
            began, until = time.perf_counter(), time.perf_counter() + step["seconds"]
            while time.perf_counter() < until:
                act()
            ended = time.perf_counter()
            end()
            self.note(step, f"{step['name']}: {name}", since=began, began=began, ended=ended, word=0.0, picture=0.0)

    def wait_for_start(self):
        """What the program does behind its start takes processors from every picture for half a minute, and in a whole flight the play comes behind it. A program that still is at it then says so in its marks (`under`)."""
        began, log = time.perf_counter(), self.out / "program.log"
        while time.perf_counter() - began < CALM and not any(f" {name}" in log.read_text(encoding="utf-8", errors="replace") for name in BEHIND_START):
            time.sleep(1)

    def unheld(self, step):
        nothing, at = lambda: None, self.middle()
        pause = lambda: self.agent.ask("app_playback", pause=True, noSettle=True)

        def plays():
            self.look_from(step["from"])
            self.agent.ask("app_playback", speed=step["speed"], noSettle=True)
            self.agent.ask("app_playback", seek=str(self.hour_at(0)), noSettle=True)
            self.agent.ask("app_playback", play=True, noSettle=True)

        def pans():
            self.drag(at, (-420, 60), 0.7)
            self.drag(at, (420, -60), 0.7)

        def zooms():
            self.turn_wheel(12, 0.05)
            self.turn_wheel(-12, 0.05)
        yield "play", plays, lambda: time.sleep(0.05), pause
        yield "pan", lambda: self.look_from(step["from"]), pans, nothing
        yield "zoom", lambda: self.look_from(step["from"]), zooms, nothing
        left, top, right, bottom = self.time_line()
        across = lambda a, b: self.drag((left + (right - left) * a, top + (bottom - top) * 0.6), ((right - left) * (b - a), 0), 2.0, "left")

        def pulls():
            across(0.7, 0.3)
            across(0.3, 0.7)
        yield "drag", nothing, pulls, nothing

    def time_line(self):
        """Its box, once the whole campaign is on it."""
        before = None
        for _ in range(20):   # until the whole campaign is on it
            now = [(node["name"], node.get("value"), node.get("state")) for node in self.nodes() if node["name"] in ("Zoom Out", "Campaign Timeline")]
            if now == before:
                break
            before = now
            self.hand.click(self.place("Zoom Out"))
            time.sleep(0.4)
        line = next((node for node in self.nodes() if node["name"] == "Campaign Timeline"), None)
        if line is None:
            raise Refused("no time line")
        return line["box"]

    def line(self, step):
        left, top, right, bottom = self.time_line()
        from_, to = step["across"]

        def ends():
            """The hand goes from one part of the campaign to another, and the hour has to have come along: on a line that shows only some days it is another step."""
            after, wanted, whole_ = self.agent.ask("app_state", fields="playhead")["playhead"]["hour"], self.hour_at(to), self.hour_at(1) - self.hour_at(0)
            row = {"hours": [self.hour_at(from_), after], "days": (self.hour_at(from_) - after) / 24}
            return row if abs(after - wanted) <= whole_ / 20 else {**row, "fault": f"the drag ended at hour {after} and not near {wanted}: the line doesn't show the whole campaign"}
        self.moving(step, lambda: self.drag((left + (right - left) * from_, top + (bottom - top) * 0.6), ((right - left) * (to - from_), 0), step["seconds"], "left"), ends)

    def to_map(self):
        if self.agent.ask("app_state").get("location") != "map":
            self.hand.click(self.place("Campaign Map"))
            time.sleep(1)

    def there(self):
        return {f"{node['role']} {node['name']}" for node in self.nodes()}, self.seen.blocks_of(self.screen.last)

    def hold(self, step):
        """A picture from a place that is told, for `beside`: two programs' wheels and hands end some pixels apart, and then every border differs."""
        if step.get("held"):
            self.look_from(step["held"])
            self.keep_picture(f"{step['name']}{HELD}")

    def let_go(self, step, before, at):
        """Closes what a click has opened, and says so in its row when it stays: it would lie in the next step's picture. The system gives keys only to the window in front, which this one needn't be, so the
        program is asked."""
        try:
            self.agent.ask("app_key", combo=["Escape"])
        except Refused as why:
            self.rows[-1]["stays"] = str(why)
        since = time.perf_counter()
        while (now := self.there()) and still_open(step["expects"], now[0] - before[0], before[1], now[1], at):
            if time.perf_counter() - since > 3:
                self.rows[-1]["stays"] = "what the click opened is still there 3 s after Escape"
                break
            time.sleep(0.1)

    def look_from(self, place):
        """Puts the camera there and waits until the map stands, so that a step begins and ends as another program's does."""
        self.agent.ask("app_map", move=place, noSettle=True)
        self.rest()
        began = time.perf_counter()
        while (lacks := self.lacks()) and time.perf_counter() - began < CALM:
            time.sleep(0.25)
        self.uncalm = lacks
        time.sleep(1)

    def ground(self, step):
        self.to_map()
        self.agent.ask("app_map", frame=step["frame"], timeout=60)
        time.sleep(2)
        self.press_at(step, self.middle(), True)

    def division(self, step):
        """A click on a division of one's own selects it: its counter gets a pale frame. Where a counter lies no program says, so the place is known for each recording."""
        place = step["places"].get(self.recording.stem)
        if place is None:
            raise Refused(f"no division's place is known in {self.recording.stem}: put one into steps.json")
        self.to_map()
        self.agent.ask("app_playback", seek=str(place["hour"]), noSettle=True)
        self.look_from(place["from"])
        began, units = time.perf_counter(), ()
        while place["unit"] not in units:
            if time.perf_counter() - began > CALM:
                raise Refused(f"{place['unit']} is not among the counters: {', '.join(units)[:200] or 'none'}")
            time.sleep(0.25)
            units = ((self.agent.ask("app_map", report=True).get("report") or {}).get("counters") or {}).get("units") or ()
        time.sleep(1)
        self.press_at(step, (self.size[0] * place["at"][0], self.size[1] * place["at"][1]), True)

    def row(self, step):
        self.hand.click(self.place(step["page"]))
        time.sleep(1)
        self.ready(time.perf_counter(), False, heard=False)
        nodes = self.nodes()
        _, rows = _rows_in(nodes, step)
        if not rows:
            raise Refused(f"no row in {step.get('within') or step['table']} on {step['page']}")
        chosen = pick_row(nodes, step)
        if chosen is None and step.get("inner"):
            group = collapsed_row(nodes, step)
            if group is None:
                raise Refused(f"no inner row or collapsed group in {step.get('within') or step['table']}")
            self.hand.click((group["box"][0] + 60, group["at"][1]))
            time.sleep(1.5)
            self.ready(time.perf_counter(), False, heard=False)
            chosen = pick_row(self.nodes(), step)
            if chosen is None:
                raise Refused(f"nothing lies in {group['name']}")
        _, fresh = _rows_in(self.nodes(), step)
        target = next((node for node in fresh if node["name"] == chosen["name"]), None)
        if target is None:
            raise Refused(f"row {chosen['name']} moved out of {step.get('within') or step['table']}")
        at = (target["box"][0] + 60, target["at"][1])
        self.press_at(step, at, False)

    def close(self, step):
        since = self.hand.close()
        while self.seen.window_of(self.app.pid) and time.perf_counter() - since < 20:
            time.sleep(0.002)
        gone = time.perf_counter() - since
        try:
            self.app.wait(30)
        except subprocess.TimeoutExpired:
            pass
        worked, most = self.programs.job.usage()
        self.note(step, seconds=gone, ended=time.perf_counter() - since, code=self.app.poll(), processor=worked, memory=most / 2**30, alone=self.hand.alone, lost=self.screen.gaps)


def _row_states(node):
    parts = set(node.get("state") or ())
    if value := node.get("value"):
        parts.update(part.strip() for part in str(value).split(";"))
    return parts


def _rows_in(nodes, step):
    if step.get("within"):
        box = next((node["box"] for node in nodes if node["role"] == "region" and node["name"] == step["within"]), None)
    else:
        box = next((node["box"] for node in nodes if node["role"] == "table" and node["name"] == step["table"]), None)
    if not box:
        return None, []
    rows = [node for node in nodes if node["role"] == "row" and box[0] <= node["at"][0] <= box[2] and box[1] <= node["at"][1] <= box[3]]
    return box, rows


def pick_row(nodes, step):
    _, rows = _rows_in(nodes, step)
    if not rows:
        return None
    if not step.get("inner"):
        return rows[0]
    return next((node for node in rows if not (_row_states(node) & {"expanded", "collapsed"})), None)


def collapsed_row(nodes, step):
    _, rows = _rows_in(nodes, step)
    return next((node for node in rows if "collapsed" in _row_states(node)), None)


def private_bytes(program):
    """How much memory a program that we have started has for itself alone at this moment. None: it has ended. The job's peak in the row of `close` holds the agent's connection too, and says nothing of
    what a tour of the pages leaves behind."""
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("faults", wintypes.DWORD)] + [(name, ctypes.c_size_t) for name in (
            "peak_working", "working", "peak_paged", "paged", "peak_nonpaged", "nonpaged", "commit", "peak_commit", "private")]

    if program.poll() is not None:
        return None
    ask = ctypes.WinDLL("kernel32", use_last_error=True).K32GetProcessMemoryInfo
    ask.argtypes, ask.restype = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD], wintypes.BOOL
    held = Counters(size=ctypes.sizeof(Counters))
    return held.private if ask(int(program._handle), ctypes.byref(held), held.size) else None


def file_of(name):
    return name.replace(":", "").replace(" ", "-")


def again(folder):
    """The rows with the times of the map reckoned once more from the films and empty beats from the marks."""
    rows = json.loads((folder / "rows.json").read_text(encoding="utf-8"))
    log = folder / "program.log"
    if log.is_file() and any(row["do"] in MOVES for row in rows):
        with log.open(encoding="utf-8", errors="replace") as lines:
            count_drops(rows, marks_of("".join(line for line in lines if " turn drew " in line)))
    for row in rows:
        path = folder / f"{file_of(row['step'])}.npz"
        if path.is_file() and row.get("moves"):
            import numpy
            with numpy.load(path) as film:
                seen = [(at, but_side(blocks) if row.get("aside") else blocks) for at, blocks in zip(film["times"].tolist(), film["blocks"])]
                row["picture"], row["came"] = settled(seen, float(film["since"]), float(film["end"]))
                if row.get("word") is not None and (row["do"] == "start" or row["do"] in MOVES):
                    row["watched"] = float(film["end"]) - float(film["since"]) - row["word"]
                if row["do"] in CLICKS:
                    row.update(of_click(seen, float(film["since"]), float(film["end"]), row.get("about")))
    return rows


def beside(folder, other, words):
    """Holds the end picture of every step against another flight's: a sheet with both, the places that differ in a frame, into DIR/beside, and what is known of each into the rows."""
    import numpy
    from PIL import Image, ImageDraw
    rows, sheets = json.loads((folder / "rows.json").read_text(encoding="utf-8")), folder / "beside"
    sheets.mkdir(exist_ok=True)
    known, others = [row["step"] for row in rows], {row["step"]: row for row in json.loads((other / "rows.json").read_text(encoding="utf-8"))}
    for step in words:
        if step not in known:
            raise Refused(f"no step is named {step}: {', '.join(known)}")
    for row in rows:
        held = f"{row['step']}{HELD}" if all((where / f"{file_of(row['step'] + HELD)}.png").is_file() for where in (folder, other)) else row["step"]
        pair = [where / f"{file_of(held)}.png" for where in (folder, other)]
        if row["step"] in words:
            row["lacks"] = words[row["step"]]
        if row["do"] in ("close", "background") or row.get("fault"):
            continue
        why = ends_elsewhere(row, others.get(row["step"])) or (None if all(path.is_file() for path in pair) else "a picture is missing")
        if why:
            row["beside"] = {"blocks": None, "why": why, "of": other.name}
            print(f"{row['step']}: {doubt(row)}")
            if not all(path.is_file() for path in pair):
                continue
        pictures = [Image.open(path).convert("RGBA") for path in pair]
        if pictures[0].size != pictures[1].size:
            raise Refused(f"{row['step']}: the pictures are of two sizes")
        blocks = [cells(numpy.asarray(one)) for one in pictures]
        row["beside"], wide, high = {**apart(*blocks), "of": other.name, **({"why": why} if why else {})}, *pictures[0].size
        sheet = Image.new("RGBA", (wide * 2 + 8, high))
        marked = moved_blocks(*blocks, APART)
        for at, one in enumerate(pictures):
            pen = ImageDraw.Draw(one)
            for down, right in zip(*marked.nonzero()):
                pen.rectangle((right * CELL, down * CELL, min(wide, (right + 1) * CELL) - 1, min(high, (down + 1) * CELL) - 1), outline=(255, 60, 60))
            sheet.paste(one, (at * (wide + 8), 0))
        sheet.save(sheets / pair[0].name)
        print(f"{row['step']}: {row['beside']['blocks']} blocks differ{'' if row['beside']['box'] is None else ' within ' + str(row['beside']['box'])}; {row.get('lacks') or 'nobody has said'}")
    (folder / "rows.json").write_text(json.dumps(rows, indent=1), encoding="utf-8")
    return rows


def ends(folder, lengths=(2.2, 3, 4, 5, 8, 11)):
    """The end of each film as if it had been looked at for only so many seconds behind the program's word: (name, {seconds: end}, whether all are the same, what came last). Before the word more is
    meant to come, so nothing is judged there. Without a word keep both the early observations and the entire film, and report it as incomplete."""
    import numpy
    out, rows = [], folder / "rows.json"
    told_ = json.loads(rows.read_text(encoding="utf-8")) if rows.is_file() else []
    words, aside = {file_of(row["step"]): row.get("word") for row in told_}, {file_of(row["step"]) for row in told_ if row.get("aside")}
    for path in sorted(folder.glob("*.npz")):
        with numpy.load(path) as kept:
            film, since, end = list(zip(kept["times"].tolist(), kept["blocks"])), float(kept["since"]), float(kept["end"])
        word, film = words.get(path.stem, 0), [(at, but_side(blocks)) for at, blocks in film] if path.stem in aside else film
        found, came = {}, None
        start = since + (word or 0)
        for length in lengths:
            if start + length <= end:
                found[length], came = settled([one for one in film if one[0] <= start + length], since, start + length)
        if word is None:
            found[end - since], came = settled(film, since, end)
            out.append((path.stem, found, None, came))
        elif len(found) > 1:
            out.append((path.stem, found, max(found.values()) - min(found.values()) <= .05, came))
    return out


def with_marks(rows, marks):
    """Adds the figures for each picture and the waterfall. The marks' clock is that of `perf_counter`: where none of them lies in the time of the flight it isn't, and an empty waterfall would say that
    nothing was waited for."""
    times = [row["since"] for row in rows if "since" in row]
    if marks and times and not any(start <= max(times) + PATIENCE and stop >= min(times) - PATIENCE for start, stop, *_ in marks):
        raise Refused(f"the marks are of another clock: they go from {marks[0][0]:.1f} to {marks[-1][1]:.1f} s, the flight from {min(times):.1f} to {max(times):.1f}")
    count_drops(rows, marks)
    beat = next((row["turn"] / 1000 for row in rows if row.get("turn")), 1 / 60)
    for row in rows:
        if "since" not in row:
            continue
        begin, end = row.get("began", row["since"]), row["since"] + max(row.get("word") or 0, row.get("picture") or 0)
        if row["do"] == "background":
            stood = whole(rows[0]) if rows[0]["do"] == "start" else None
            clicked = min([one["since"] for one in rows if one["do"] not in ("start", "background") and "since" in one] or [float("inf")])
            row["under_way"] = under_way(marks, row["since"] + stood, clicked, row["since"]) if stood else None
            continue
        if row.get("plays"):
            row["word"], row["lacking"] = whole_in_play(marks, row["since"], row["until"])
            row["picture"] = row["word"]
            if row["lacking"] is None:
                row["fault"] = "no mark says which page the pictures show"
            row["waterfall"] = waterfall(marks, begin, row["until"])
            continue
        row["waterfall"] = waterfall(marks, begin, end)
        if row.get("asked"):
            behind = min((one for one in times if one > row["since"]), default=float("inf"))
            row["answer"] = answer_of(marks, row["since"], behind, **row["asked"]) if marks else {"no": "the program wrote no marks"}
        if row["do"] != "start":
            stop_at = max(end, row["since"] + (row.get("watched") or 0) + (row.get("word") or 0))
            content, motion, moved, bounded, bounded_moved, unclosed, after_bounded = ends_detailed(marks, row["since"], stop_at, target=row.get("target"))
            row["content"], row["motion"], row["moved"] = content, motion, moved
            if unclosed:
                row["unclosed_gap"] = True
            else:
                row.pop("unclosed_gap", None)
            if bounded is not None:
                row["bounded_motion"], row["bounded_moved"] = bounded, bounded_moved
            else:
                row.pop("bounded_motion", None)
                row.pop("bounded_moved", None)
            if after_bounded is not None:
                row["after_bounded"] = after_bounded
            else:
                row.pop("after_bounded", None)
            if row["do"] not in MOVES:
                row["filled"] = filled(marks, row["since"], beat)
        if row["do"] == "free":
            row["turns"], row["parts"] = pictures_told(turns_of(marks, begin, row["ended"]), made_by_clock(marks, begin, row["ended"])), parts_told(parts_of(marks, begin, row["ended"]))
            row["real_rate"] = {**real_rate_of(marks, begin, row["ended"], row["step"].rpartition(": ")[2]), "under": _under(marks, begin, row["ended"])}
        if row["do"] in MOVES:
            row["turns"] = pictures_told(turns_of(marks, begin, row["ended"]), made_by_clock(marks, begin, row["ended"]))
            row["parts"] = parts_told(parts_of(marks, begin, row["ended"]))
            row["handed"] = handed_over(marks, begin, row["ended"], row["turn"] / 1000 if row.get("turn") else beat)
            row["slept"] = slept_away(marks, begin, row["ended"], row["turn"] / 1000 if row.get("turn") else beat)
    return rows


def parts_printed(rows, only=None):
    """The cost of a picture by part, for each step that moves, and its dearest pictures."""
    for row in rows:
        if row.get("parts") and (only is None or only in row["step"]):
            all_ = row["parts"]["all"]
            made = (row.get("turns") or {}).get("made")
            clock = f", by the clock without the wait for the screen {made[0]:.2f} / {made[1]:.2f} / {made[2]:.2f}" if made else ""
            print(f"\n{row['step']}: thread {all_[0]:.2f} / {all_[1]:.2f} / {all_[2]:.2f} ms{clock}\n  {'part':12} {'mean':>6} {'middle':>6} {'95':>6} {'most':>6} {'dear':>6}")
            for name, *figures in row["parts"]["parts"]:
                print(f"  {name:12} " + " ".join(f"{one:6.2f}" for one in figures))
            for ms, most in row["parts"]["dearest"]:
                print(f"  {ms:6.1f} ms: " + ", ".join(f"{name} {part:.1f}" for part, name in most))


def printed(rows, only=None):
    for row in rows:
        if row.get("waterfall") and (only is None or only in row["step"]):
            print(f"\n{row['step']}: {cell(row)}")
            for spent, first, last, count, what in row["waterfall"]:
                print(f"  {spent * 1000:9.0f} ms  from {first * 1000:7.0f} to {last * 1000:7.0f}  {count:5} x  {what[:150]}")
            for at, why in row.get("waited") or ():
                print(f"  still awaited after {at} s: {why[:200]}")


def recording_of(name, script, out, home, stack=None):
    """Where a recording lies, the name of the stack of its content, and which kinds of steps are flown with it."""
    known = script["recordings"].get(name)
    if known is None:
        return Path(name) if name.endswith(".battleplan") else home / "inputs" / f"{name}.battleplan", stack or "campaign", ()
    if "captured" not in known:
        return home / "inputs" / f"{name}.battleplan", stack or known["stack"], tuple(known.get("only", ()))
    path = Path(os.environ.get("BATTLEPLAN_CAPTURES") or home.parent / "captures") / known["captured"]
    if path.is_dir():
        found = sorted(path.glob("*.battleplan"), key=lambda one: one.stat().st_mtime)
        if not found:
            raise Refused(f"no recording lies in {path}")
        path = found[-1]
    return (copied(path, out / "copy" / f"{name}.battleplan") if known.get("grows") else path), stack or known["stack"], tuple(known.get("only", ()))


def copied(path, to):
    """A recording that is still being written is only read, and once: what is flown is a copy that nobody changed while it was made."""
    to.parent.mkdir(parents=True, exist_ok=True)
    for _ in range(3):
        before = path.stat()
        shutil.copyfile(path, to)
        after = path.stat()
        if (before.st_size, before.st_mtime_ns) == (after.st_size, after.st_mtime_ns) and to.stat().st_size == after.st_size:
            return to
    raise Refused(f"{path} changes while it is copied")


def main(argv):
    if argv[:1] == ["table"]:
        print(table([(Path(name).parent.name, json.loads(Path(name).read_text(encoding="utf-8"))) for name in argv[1:]]))
        return 0
    if argv[:1] == ["waterfall"]:
        printed(json.loads((Path(argv[1]) / "rows.json").read_text(encoding="utf-8")), argv[2] if len(argv) > 2 else None)
        return 0
    if argv[:1] == ["parts"]:
        parts_printed(json.loads((Path(argv[1]) / "rows.json").read_text(encoding="utf-8")), argv[2] if len(argv) > 2 else None)
        return 0
    if argv[:1] == ["again"]:
        rows = again(Path(argv[1]))
        (Path(argv[1]) / "rows.json").write_text(json.dumps(rows, indent=1), encoding="utf-8")
        print(table([(Path(argv[1]).name, rows)]))
        return 0
    if argv[:1] == ["ends"]:
        told_ = ends(Path(argv[1]))
        for name, found, holds, came in told_:
            verdict = "incomplete: no response" if holds is None else "the same" if holds else "IT MOVES"
            print(f"{name}: {verdict}: " + ", ".join(f"{seconds} s: {end:.3f}" for seconds, end in found.items()) + f"; last came {came}")
        if not told_:
            raise Refused("no film here is long enough: fly with --film 12")
        return 0 if all(holds for _, _, holds, _ in told_) else 1
    if argv[:1] == ["beside"]:
        rows = beside(Path(argv[1]), Path(argv[2]), dict(word.split("=", 1) for word in argv[3:]))
        print(f"\nThe sheets lie in {Path(argv[1]) / 'beside'}")
        return 1 if any(doubt(row) for row in rows) else 0
    parser = argparse.ArgumentParser(prog="tools/blood.py journey", description=__doc__.split("\n")[0])
    parser.add_argument("program")
    parser.add_argument("recording")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--stack")
    parser.add_argument("--home", choices=("new", "warm"), default="warm", type=str.lower)
    parser.add_argument("--cores", type=int, default=0)
    parser.add_argument("--memory", type=int, default=8)
    parser.add_argument("--only", default="")
    parser.add_argument("--shared", action="store_true", help="fly beside whatever else runs: for trying the steps, not for figures")
    parser.add_argument("--patience", type=int, default=PATIENCE)
    parser.add_argument("--film", type=float, default=BEHIND)
    parser.add_argument("--at-once", action="store_true")
    parser.add_argument("--unpaced", action="store_true", help="without the screen's beat: how many pictures a second are really made, by the thread and by the card (the step `free` alone)")
    parser.add_argument("--size", default=f"{SIZE[0]}x{SIZE[1]}", help="window size WxH")
    args = parser.parse_args(argv)
    if os.name != "nt":
        raise Refused("the journey is flown on Windows, where the user sits")
    size = parse_size(args.size)
    import blood
    import inputs
    script, out = json.loads(SCRIPT.read_text(encoding="utf-8")), args.out.resolve()
    named, stack, only = recording_of(args.recording, script, out, inputs.home(), args.stack)
    folders = inputs.stacks()[stack]
    only = tuple(filter(None, args.only.split(","))) or only
    if "free" in only and not args.unpaced:
        raise Refused("`free` is a flight of its own: --unpaced")
    if args.home == "new":
        shutil.rmtree(out / "home", ignore_errors=True)
    out.mkdir(parents=True, exist_ok=True)
    for old in (*out.glob("*.png"), *out.glob("*.npz"), *out.glob("beside/*.png")):
        old.unlink()
    with blood.ticket(["card" if args.shared else "timing"], f"journey {out.name}"):
        given = (args.program, named, folders, out, args.cores, args.memory, args.patience, args.film, args.unpaced, size)
        if args.home == "warm" and not (out / "home").is_dir():
            with Flight(*given) as first:
                first.fly(script, ("none",))
        with Flight(*given) as flight:
            try:
                rows = flight.fly(script, only, args.at_once)
            finally:
                text = (out / "program.log").read_text(encoding="utf-8", errors="replace")
                marks = marks_of(text)
                rows, card = with_marks(flight.rows, marks), card_of(marks)
                for row in rows[:1]:
                    row["card"] = card
                (out / "rows.json").write_text(json.dumps(rows, indent=1), encoding="utf-8")
    if why := other_card(card, os.environ):
        raise Refused(why)
    print(f"\nDrawn by {card or 'a card that the program does not name'}.")
    print("\n" + table([(out.name, rows)]))
    missed = misses(script, rows)
    print(f"\n{len(missed)} goals missed:" if missed else "\nEvery goal is kept.")
    print("\n".join(missed))
    return 1 if missed else 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except Refused as refused:
        sys.exit(f"refused: {refused}")
