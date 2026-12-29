"""Any page: how long every widget, and pages that nobody has built in, take until they stand (Windows, Python 3.11+).

    python tools/blood.py any_page PROGRAM.exe uk8 --out DIR                      every view that the program offers, each alone on an empty page
      --course random     twenty pages by chance: 1 to 24 widgets, views, options, periods, countries, sizes, maps (the sort of a table is not varied yet); `--seed` makes the same pages again
      --course crowd      24 times what was dearest in DIR (or --of OTHER_DIR), and 24 times one kind in all its views and options
      --course again      the dearest of DIR (or --of), each in a program of its own: what does it cost when nothing was asked for before?
      --count N           so many views, by chance, or so many pages; `again`: 30 if not said
      --seed N            the order of the views and what the pages hold; 1 if not said
      --backwards         the views in the opposite order: what an earlier one left ready is another's then
      --hidden            in a session without a window, also under Wine: no picture is timed, only what the program says and its marks tell; needs neither the screen nor its ticket
      --unless FILE       begins nothing while this file exists, and says so: somebody has the computer for himself
      --cores, --memory, --home, --stack, --shared, --patience: as in `journey`
    python tools/blood.py any_page table DIR [OTHER ..]                           the kinds of work, dearest first, and the dearest of all
    python tools/blood.py any_page worst DIR [OTHER ..]                           each view with the longest time that any of these flights saw

What can be shown, and which options it has, is asked of the program (`app page --views`, `app widget N`), never of a list here: a widget that somebody adds tomorrow is flown tomorrow.

The home of these flights has no built-in page. The app makes ready what the user's other pages need, so with the eleven of them in it most of a widget's work would be done before anybody asks for it. A view is
put on the empty page while the page is looked at, as the user does it from Add Widgets: nothing of it can be made ahead. The pages of `random` lie in the home from the start and are turned to one after the
other as soon as the map stands, so what the app makes ahead of them is what it makes ahead for a user.

`first`: until the first picture in which one more widget has its content; `whole`: until the program says that nothing on the screen is awaited, or the last picture with new content, if that comes later. `turn`: the
dearest single turn of the thread that draws, in ms of its own. `ready`: another view of the same kind was shown before. Processor time is that of all threads from the asking to the end. The times rest on the
marks (`journey`), and what the screen really showed stands beside them as `picture`.
"""
import argparse
import contextlib
import json
import os
from pathlib import Path
import random
import re
import shutil
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood"), str(ROOT / "tools" / "local")]

import journey

EMPTY = "any-page"
# How wide a widget on a page by chance is, and how many rows high.
WIDTHS, ROWS = ("1/6", "1/4", "1/3", "1/2", "2/3", "1"), (4, 7, 11, 16, 24)
PERIODS = (24, 24 * 7, 24 * 30, 24 * 365, 24 * 365 * 5)
# So many of the pages by chance have a map among their widgets. In the catalogue it is one of two hundred, and a page with one is another kind of page.
MAPS = 1 / 3
# How much of an option is put to another value.
CHANGED = 0.5


def document(pages, shown):
    """The user's saved pages, as the app reads them."""
    return {"version": 3, "document": {"pages": [{"id": name, "label": name, "layouts": [{"id": 1, "placements": placed}], "current": 1} for name, placed in pages], "shown": shown, "defaults_version": 24}}


def order(views, seed, count=0, backwards=False):
    """The views in an order that the seed gives, the same for every program that offers the same ones."""
    views = sorted(views)
    random.Random(seed).shuffle(views)
    views = views[:count] if count else views
    return views[::-1] if backwards else views


def chosen(option, rng, tags):
    """A value for an option, or None where the program doesn't say what it takes."""
    choices, value = option["choices"], option["value"]
    kind = next(iter(value)) if isinstance(value, dict) else {"NoCountry": "Country", "default": kind_told(choices)}.get(value)
    if kind == "Choice" and choices:
        return {"Choice": rng.choice(choices)}
    if kind == "Toggle":
        return {"Toggle": rng.random() < .5}
    if kind == "Count" and choices and (ends := re.fullmatch(r"(\d+)\.\.(\d+)", choices[0])):
        return {"Count": rng.randint(int(ends[1]), int(ends[2]))}
    if kind == "Country":
        return {"Country": rng.choice(tags)}
    if kind == "Countries":
        return {"Countries": rng.sample(tags, rng.randint(1, min(5, len(tags))))}
    if kind == "Text":
        return {"Text": rng.choice(("a", "of", "19", "xyz"))}
    return None


def kind_told(choices):
    """What an option is that stands at the user's own default: the program tells its choices then, and no value. Whether a number is a count or an hour can't be seen from them."""
    if choices == ["on", "off"]:
        return "Toggle"
    return None if not choices or choices[-1] == "none" or " " in choices[0] or "TAG" in choices[0] else "Choice"


def times(rng, span):
    """When a widget by chance tells of: the page's hour, the whole campaign, one hour, or a period from a day to all of it."""
    first, last = span
    way = rng.choice(("Follow", "Follow", "Campaign", "Pin", "Range", "Range"))
    if way == "Pin":
        return {"Pin": rng.randint(first, last)}
    if way == "Range":
        long = min(rng.choice((*PERIODS, last - first)), last - first)
        begin = rng.randint(first, last - long)
        return {"Range": {"from": begin, "to": begin + long}}
    return way


def widget(number, view, options, rng, tags, span, cell, plain=False):
    held = {}
    for option in options:
        value = option["value"] if option["value"] != "default" else None
        if not plain and rng.random() < CHANGED:
            value = chosen(option, rng, tags) or value
        if value is not None:
            held[option["name"]] = value
    kind, name = view.split("/", 1)
    return {"id": number, "view": {"kind": kind, "view": name}, "options": held, "cell": cell, "zoom": 100, "countries": "Follow" if plain or not any(option["name"] == "countries" for option in options) else rng.choice(("Follow", "Follow", "All", {"Group": {"Top": rng.randint(2, 12)}})),
            "time": "Follow" if plain else times(rng, span), "reads": "Shown"}


def cells(count, rng):
    """Places for so many widgets, row by row, as many beside each other as fit."""
    from fractions import Fraction
    out, x, y, high = [], Fraction(0), 0, 0
    for _ in range(count):
        wide, rows = Fraction(rng.choice(WIDTHS)), rng.choice(ROWS)
        if x + wide > 1:
            x, y, high = Fraction(0), y + high, 0
        out.append({"x": str(x), "y": y, "w": str(wide), "h": rows})
        x, high = x + wide, max(high, rows)
    return out


def by_chance(catalogue, seed, count, tags, span):
    """Pages that a user might make, and nobody has: [(name, widgets)]. Every page has a seed of its own, so page 7 stays page 7 when fewer or more are asked for."""
    pages, views = [], sorted(catalogue)
    maps = [view for view in views if view.startswith("map/")]
    for number in range(1, count + 1):
        rng = random.Random(f"{seed}.{number}")
        many = rng.randint(1, 24)
        picked = [rng.choice(views) for _ in range(many)]
        if maps and rng.random() < MAPS:
            picked[rng.randrange(many)] = rng.choice(maps)
        pages.append((f"seed {seed} page {number}", [widget(at + 1, view, catalogue[view], rng, tags, span, cell) for at, (view, cell) in enumerate(zip(picked, cells(many, rng)))]))
    return pages


def crowds(catalogue, dearest, seed, tags, span):
    """A page of 24 widgets that are all the same, and one of 24 that ask for the same in other views and with other options."""
    rng = random.Random(seed)
    kind = [view for view in sorted(catalogue) if view.split("/")[0] == dearest.split("/")[0]]
    grid = [{"x": f"{at % 4}/4" if at % 4 else "0", "y": at // 4 * 11, "w": "1/4", "h": 11} for at in range(24)]
    return [(f"24 of {dearest}", [widget(at + 1, dearest, catalogue[dearest], rng, tags, span, cell, plain=True) for at, cell in enumerate(grid)]),
            (f"24 ways of {kind[0].split('/')[0]}", [widget(at + 1, kind[at % len(kind)], catalogue[kind[at % len(kind)]], rng, tags, span, cell) for at, cell in enumerate(grid)])]


def ends(marks, since, until):
    """What the program's turns say of a page that was asked for at `since`: (seconds until the first picture in which one more widget has its content, until the last picture with new content). The turns
    before the page is there don't count: from the first on that lacks a widget the number of those that lack goes down. A page that lacked nothing had its content with its first picture."""
    drawn = []
    for start, stop, _, _, what in marks:
        parts = what.split(" ")
        if what.startswith("turn drew ") and since <= start <= until and len(parts) == 6 and not parts[5].startswith("motion:"):
            drawn.append((stop - since, sum(1 for one in parts[4].split(",") if one.startswith("widget"))))
    if not drawn:
        return None, None
    lacking = next((at for at, (_, lacks) in enumerate(drawn) if lacks), None)
    if lacking is None:
        return drawn[0][0], drawn[-1][0]
    most = drawn[lacking][1]
    for at, lacks in drawn[lacking + 1:]:
        if lacks < most:
            return at, drawn[-1][0]
        most = max(most, lacks)
    return None, drawn[-1][0]


KINDS = (
    (r"what \d+ datasets hand on|what has landed|a history over", "what the runs hand on (leader)"),
    (r"a sweep of", "sweeps (crew)"),
    (r"the part of", "parts of findings"),
    (r"the newest rows of", "newest rows"),
    (r"\d+ charts", "charts (draws)"),
    (r"tables, by the draws|^tables", "tables of the hour (draws)"),
    (r"\d+ columns", "columns (crew)"),
    (r"orders of", "orders"),
    (r"where the epochs lie|a look into the recording", "looks into the recording"),
    (r"keep (a feed|names ahead|feed counts|texts|names|groups)", "names and texts (keeper)"),
    (r"keep pictures|keep parts|keep the first", "pictures and game files (keeper)"),
)


def kind_of(what):
    """Which kind of work a mark tells of, or None for what isn't a page's."""
    what = what.removeprefix("make ")
    return next((name for rule, name in KINDS if re.search(rule, what)), None)


def work_of(marks, since, until):
    """What went on for the page: {kind: [seconds until the last of it ended, seconds of all of it, how often, the longest of them in words]}. A `make` mark tells its own times in its words, because it is
    written when the turn takes it in."""
    out = {}
    for start, stop, _, _, what in marks:
        kind = kind_of(what)
        if kind is None or start < since or start > until:
            continue
        told = re.search(r", from (\d+) to (\d+) ms", what)
        spent = (int(told[2]) - int(told[1])) / 1000 if told else stop - start
        end = (start if told else stop) - since
        there = out.setdefault(kind, [0.0, 0.0, 0, 0.0, ""])
        there[0], there[1], there[2] = max(there[0], end), there[1] + min(spent, end), there[2] + 1
        if spent > there[3]:
            there[3], there[4] = spent, re.sub(r"^make |, by the \w+, from .*", "", what)[:120]
    return {kind: [round(there[0], 4), round(there[1], 4), there[2], there[4]] for kind, there in out.items()}


def told_by(rows, marks):
    """Adds what the marks tell to the rows of the course."""
    for row in rows:
        if row["do"] != "any" or "since" not in row or row.get("fault"):
            continue
        until = row["since"] + max(row.get("word") or 0, row.get("picture") or 0) + .02
        first, last = ends(marks, row["since"], until)
        turns = [own for start, _, own, _, what in marks if what.startswith("turn ") and row["since"] <= start <= until and own is not None]
        row["first_content"], row["whole"] = first, max(row["word"], last or 0) if row.get("word") is not None else None
        row["turn"], row["turns"], row["work"] = max(turns, default=None), sum(turns), work_of(marks, row["since"], until)
    return rows


def held_up_by(row):
    """The kind of work whose end lies nearest before the whole page, of those that took a tenth of its time at least; the turns themselves when nothing else did."""
    if not row.get("whole"):
        return "never whole"
    found = [(work[0], kind) for kind, work in (row.get("work") or {}).items() if work[1] >= row["whole"] / 10 and work[0] <= row["whole"] + .02]
    return max(found)[1] if found else "the drawing thread"


def ms(seconds):
    return "-" if seconds is None else f"{seconds * 1000:.0f}"


def line(row):
    last = max((row.get("work") or {}).items(), key=lambda one: one[1][1], default=None)
    return (f"{row['view'][:52]:52} {ms(row.get('first_content')):>6} {ms(row.get('whole')):>6} {ms(row.get('picture')):>7} {(row.get('processor') or 0) * 1000:7.0f} {row.get('turn') or 0:6.1f} {row.get('turns') or 0:6.0f} "
            f"{(row.get('memory') or 0) / 2**20:6.0f} {'ready' if row.get('ready') else '':5} {str(len(row['empty'])) + ' empty; ' if row.get('empty') else ''}{held_up_by(row)}{f'; most: {last[1][3]} ({ms(last[1][1])})' if last else ''}{'  FAULT ' + row['fault'][:90] if row.get('fault') else ''}")


HEAD = f"{'':52} {'first':>6} {'whole':>6} {'picture':>7} {'proc':>7} {'turn':>6} {'turns':>6} {'MB':>6}"


def table(rows, most=30):
    """The kinds of work that hold pages up, the dearest first, and the dearest rows."""
    rows = [row for row in rows if row["do"] == "any"]
    sound = sorted((row for row in rows if not row.get("fault") and row.get("whole") is not None), key=lambda row: -row["whole"])
    out, groups = [], {}
    for row in sound:
        groups.setdefault(held_up_by(row), []).append(row)
    out.append(f"{len(rows)} looks, {len(rows) - len(sound)} without an end; whole after ms: half {ms(journey.share([row['whole'] for row in sound], .5))}, 95 of 100 {ms(journey.share([row['whole'] for row in sound], .95))}, the longest {ms(sound[0]['whole']) if sound else '-'}")
    out.append(f"first content: half {ms(journey.share([row['first_content'] or row['whole'] for row in sound], .5))}, 95 of 100 {ms(journey.share([row['first_content'] or row['whole'] for row in sound], .95))}")
    turns = sorted(sound, key=lambda row: -(row.get("turn") or 0))
    out.append("dearest turns of the drawing thread, ms: " + ", ".join(f"{row['view']} {row['turn']:.1f}" for row in turns[:8] if row.get("turn")))
    out.append("\nWhat holds them up last, by kind of work:")
    for kind, held in sorted(groups.items(), key=lambda one: -sum(row["whole"] for row in one[1])):
        out.append(f"  {kind:36} {len(held):4} looks, in all {sum(row['whole'] for row in held):6.2f} s, half {ms(journey.share([row['whole'] for row in held], .5)):>5}, longest {ms(held[0]['whole']):>5} ({held[0]['view']})")
    out += ["\n" + HEAD, *(line(row) for row in sound[:most])]
    out += [line(row) for row in rows if row.get("fault") or row.get("whole") is None]
    return "\n".join(out)


def worst(flights):
    """Of each view the row in which it took the longest: what one flight found ready another had to make."""
    held = {}
    for row in (row for rows in flights for row in rows if row["do"] == "any" and row.get("whole") is not None and not row.get("fault")):
        if row["view"] not in held or held[row["view"]]["whole"] < row["whole"]:
            held[row["view"]] = row
    return list(held.values())


class Looks:
    """The courses over pages that are given to it, whoever shows them and measures: `begin`, `ready`, `worked`, `memory`, `keep_picture`."""

    def lay_pages(self, folder, pages, shown=EMPTY):
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "pages.json").write_text(json.dumps(document([(EMPTY, []), *pages], shown)), encoding="utf-8")
        self.met = set()

    def look(self, view, ask, **row):
        """One look: `ask` says what is to be shown, and everything is measured from there on."""
        self.begin()
        before, since = self.worked(), time.perf_counter()
        fault = None
        try:
            at, reply = self.agent.take(ask(), 60)
            if not reply.get("ok"):
                fault = json.dumps(reply.get("error"))[:300]
            row.update(self.ready(since, False))
            if row["word"] is None:
                fault = fault or f"not whole after {self.patience} s: {(row['waited'] or [('', '')])[-1][1]}"
        except journey.Refused as why:
            if self.app.poll() is not None:
                raise
            fault = str(why)
        kind, page = view.split("/")[0], self.agent.ask("app_state", fields="page").get("page") or {}
        # What stands in the place of a picture, by widget: a page is no quicker for one that shows nothing.
        row["empty"] = [f"{one.get('title')}: {one.get('body')} {one.get('reason') or ''}".strip()[:160] for one in page.get("widgets") or () if one.get("body") != "picture"]
        row = {"step": view, "of": "any page", "do": "any", "view": view, "threads": self.has_threads, "since": since, "ready": kind in self.met, "processor": self.worked() - before, "memory": self.memory(), **row, **({"fault": fault} if fault else {})}
        self.met.add(kind)
        self.rows.append(row)
        (self.out / "rows.json").write_text(json.dumps(self.rows, indent=1), encoding="utf-8")
        print(f"{len(self.rows):4} {view}: {ms(row.get('word'))} ms{' FAULT ' + fault if fault else ''}", flush=True)
        self.keep_picture(view.replace("/", "."))

    def settle(self):
        """Until the empty page is shown with nothing on it. Of a page without a widget the program never says that everything is there."""
        self.begin(keeps=False)
        end = time.perf_counter() + self.patience
        while (page := self.agent.ask("app_state", fields="page").get("page") or {}).get("id") != EMPTY or page.get("widgets"):
            if time.perf_counter() > end:
                raise journey.Refused(f"the empty page did not come: {json.dumps(page)[:200]}")
            time.sleep(journey.PAUSE)
        self.stands()

    def empty(self):
        """Turns to the empty page, with nothing on it."""
        there = self.agent.ask("app_page", page=EMPTY).get("widgets") or []
        if there:
            self.agent.ask("app_page", page=EMPTY, remove=[one["n"] for one in there], noSettle=True)
        self.agent.ask("app_show", place=f"page:{EMPTY}", noSettle=True)
        self.settle()

    def catalogue(self):
        """{view: its options}, as the program tells them."""
        self.agent.ask("app_show", place=f"page:{EMPTY}", noSettle=True)
        views = [one["view"] for one in self.agent.ask("app_page", page=EMPTY, views=True)["views"]]
        views = list(dict.fromkeys(views))
        out = {}
        for at in range(0, len(views), 3):   # the program tells the options of widgets that are in sight, and as many are
            there = self.agent.ask("app_page", page=EMPTY, add=views[at:at + 3], noSettle=True)["widgets"]
            out.update({one["view"]: self.agent.ask("app_widget", widget=str(one["n"]))["options"] for one in there})
            self.agent.ask("app_page", page=EMPTY, remove=[one["n"] for one in there], noSettle=True)
        if set(out) != set(views):
            raise journey.Refused(f"the program offers {len(views)} views and took {len(out)}")
        return out

    def one_by_one(self, views):
        self.empty()
        for view in views:
            self.look(view, lambda view=view: self.agent.send("app_page", page=EMPTY, add=[view], noSettle=True))
            self.empty()

    def turned(self, pages):
        for name, placed in pages:
            self.look(name, lambda name=name: self.agent.send("app_show", place=f"page:{name}", noSettle=True), widgets=[f"{one['view']['kind']}/{one['view']['view']}" for one in placed])


class AnyPage(Looks, journey.Flight):
    """A flight in the same window and with the same measures as the journey."""

    def __init__(self, *given, pages=(), **more):
        super().__init__(*given, **more)
        self.lay_pages(self.data / "BattlePlan", pages)

    def memory(self):
        return self.machine.private_bytes(self.app.pid)[0]

    def worked(self):
        return self.programs.worked()

    def stands(self):
        self.screen.quiet(.15, 1, journey.FEW + 1)

    def open(self):
        self.fly({"steps": [{"do": "start", "name": "start"}]}, at_once=True)

    def end(self):
        self.close({"do": "close", "name": "close"})


class HiddenAgent(journey.Agent):
    def send(self, name, **given):
        return super().send(name, **{**given, "session": "any-page"})


class Alone:
    """Programs that run beside this one and end with it, where no job of Windows holds them."""

    def __init__(self):
        self.started = []

    def start(self, command, **options):
        import subprocess
        self.started.append(subprocess.Popen(command, **options))
        return self.started[-1]


class Hidden(Looks):
    """The same in a session of its own that nobody sees. Elsewhere than on Windows the program runs under Wine, whose clock is the monotonic one of this program."""

    def __init__(self, exe, recording, stack, out, cores=0, memory=8, patience=60, pages=()):
        self.exe, self.recording, self.stack, self.out, self.patience = Path(exe).resolve(), str(recording), stack, out, patience
        self.programs, self.rows, self.has_threads = Alone(), [], cores or os.cpu_count()
        self.wine = [] if os.name == "nt" else ["wine"]
        self.profile = out / "profile"
        self.lay_pages(self.profile / "BattlePlan", pages)
        self.environment = {**{name: value for name, value in os.environ.items() if name not in ("BLOOD_THREADS", "BLOOD_JOBS")}, "BATTLEPLAN_MARKS": "1", "BATTLEPLAN_AGENT_DIR": self.named(out / "agent"), "BATTLEPLAN_CACHE": self.named(out / "cache"),
                            "LOCALAPPDATA": self.named(out / "local"), "APPDATA": self.named(out / "roaming"), **({"BLOOD_THREADS": str(cores)} if cores else {})}
        for name in ("agent", "cache", "local", "roaming"):
            (out / name).mkdir(parents=True, exist_ok=True)

    def named(self, path):
        """A path as the program is told it."""
        return f"Z:{path}".replace("/", "\\") if self.wine and not str(path).startswith("L:") else str(path)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        for one in reversed(self.programs.started):
            if one.poll() is None:
                one.kill()
                one.wait()

    def open(self):
        log = open(self.out / "program.log", "wb")
        self.app = self.programs.start([*self.wine, str(self.exe), "session-host", "--id", "any-page", "--agent-dir", self.named(self.out / "agent"), "--size", f"{journey.SIZE[0]}x{journey.SIZE[1]}", "--scale", "1", "--scheme", "dark", "--idle", "10",
                                        "--from-profile", self.named(self.profile / "BattlePlan"), "--game", str(self.stack["game"]), "--user", str(self.stack["user"]), "--cache", self.named(self.out / "cache")], env=self.environment, stdin=-3, stdout=log, stderr=log)
        began = time.perf_counter()
        self.agent = HiddenAgent(self.programs, self.exe, self.named(self.out / "data"), self.environment, self.wine)
        while True:
            _, reply = self.agent.take(self.agent.send("app_show", place=f"page:{EMPTY}", noSettle=True), 60)
            if reply.get("ok"):
                break
            if self.app.poll() is not None or time.perf_counter() - began > 90:
                raise journey.Refused(f"no session: {json.dumps(reply.get('error'))[:300]}; the program: {self.app.poll()}")
            time.sleep(.2)
        self.agent.ask("app_open", recording=self.recording, noSettle=True)
        while not self.agent.ask("app_state").get("recording"):
            if time.perf_counter() - began > 200:
                raise journey.Refused("the recording did not open")
            time.sleep(.05)
        self.rows.append({"step": "start", "of": "start", "do": "start", "threads": self.has_threads, "word": time.perf_counter() - began})

    def end(self):
        self.app.terminate()
        self.app.wait(30)

    def begin(self, keeps=True):
        pass

    def keep_picture(self, name):
        pass

    def stands(self):
        time.sleep(.05)

    def told(self):
        """The fields of the program's own process as Linux tells them, or None."""
        try:
            return Path(f"/proc/{self.app.pid}/stat").read_text().rsplit(") ", 1)[1].split()
        except OSError:
            return None

    def worked(self):
        told = self.told()
        return (int(told[11]) + int(told[12])) / os.sysconf("SC_CLK_TCK") if told else 0

    def memory(self):
        told = self.told()
        return int(told[21]) * os.sysconf("SC_PAGE_SIZE") if told else 0

    def ready(self, since, _, heard=True):
        word, waited, before = None, [], None
        while time.perf_counter() < since + self.patience:
            at, reply = self.agent.take(self.agent.send("app_wait", pictured=True, timeout=0), 60)
            if reply.get("ok"):
                word = word or at
                if at - word >= journey.STEADY:
                    break
            else:
                word, lacks = None, json.dumps(((reply.get("error") or {}).get("details") or {}).get("waiting"))[:400]
                if lacks != before:
                    before = lacks
                    waited.append((round(at - since, 3), lacks))
            time.sleep(journey.PAUSE)
        return {"word": word and word - since, "waited": waited, "since": since}


def finished(out, rows):
    """The rows with what the marks of their program tell."""
    return told_by(rows, journey.marks_of((out / "program.log").read_text(encoding="utf-8", errors="replace")))


def rows_of(folder):
    return json.loads((Path(folder) / "rows.json").read_text(encoding="utf-8"))


def asked_of_program(kind, given, out):
    """The catalogue and what a campaign has to choose from, asked once of each program and kept beside its flights."""
    program = Path(given[0])
    stamp = [str(program), program.stat().st_mtime_ns, str(given[1])]
    kept = out / "catalogue.json"
    if kept.is_file() and (held := json.loads(kept.read_text(encoding="utf-8")))["of"] == stamp:
        return held
    with kind(*given) as flight:
        flight.open()
        views = flight.catalogue()
        state = flight.agent.ask("app_state")
        held = {"of": stamp, "views": views, "state": state}
        flight.end()
    kept.write_text(json.dumps(held, indent=1), encoding="utf-8")
    return held


def main(argv):
    if argv[:1] == ["table"]:
        for folder in argv[1:]:
            print(f"== {folder}\n{table(rows_of(folder))}\n")
        return 0
    if argv[:1] == ["worst"]:
        print(table(worst([rows_of(folder) for folder in argv[1:]]), most=60))
        return 0
    parser = argparse.ArgumentParser(prog="tools/blood.py any_page", description=__doc__.split("\n")[0])
    parser.add_argument("program")
    parser.add_argument("recording")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--course", choices=("alone", "random", "crowd", "again"), default="alone")
    parser.add_argument("--of", type=Path)
    parser.add_argument("--count", type=int, default=0)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--backwards", action="store_true")
    parser.add_argument("--stack")
    parser.add_argument("--home", choices=("new", "warm"), default="warm")
    parser.add_argument("--cores", type=int, default=0)
    parser.add_argument("--memory", type=int, default=8)
    parser.add_argument("--patience", type=int, default=60)
    parser.add_argument("--shared", action="store_true")
    parser.add_argument("--unless", type=Path)
    parser.add_argument("--hidden", action="store_true")
    parser.add_argument("--folders", nargs=2, metavar=("GAME", "USER"), help="where the content lies, where this computer has no stacks by name")
    args = parser.parse_args(argv)
    if os.name != "nt" and not args.hidden:
        raise journey.Refused("this is flown on Windows, where the user sits")
    begins_unless(args.unless)
    out = args.out.resolve()
    if args.folders:
        named, folders = args.recording, dict(zip(("game", "user"), args.folders))
    else:
        import inputs
        named, stack, _ = journey.recording_of(args.recording, json.loads(journey.SCRIPT.read_text(encoding="utf-8")), out, inputs.home(), args.stack)
        folders = inputs.stacks()[stack]
    if args.home == "new":
        shutil.rmtree(out / "home", ignore_errors=True)
    out.mkdir(parents=True, exist_ok=True)
    for old in out.glob("*.png"):
        old.unlink()
    given = (args.program, named, folders, out, args.cores, args.memory, args.patience)
    kind, rows = Hidden if args.hidden else AnyPage, []
    print(f"seed {args.seed}", flush=True)

    def flown(act, pages=()):
        """A program of its own for `act`; its rows with what its marks tell are added."""
        with kind(*given, pages=pages) as flight:
            try:
                flight.open()
                act(flight)
                flight.end()
            finally:
                rows.extend(finished(out, flight.rows))
                (out / "rows.json").write_text(json.dumps(rows, indent=1), encoding="utf-8")

    with contextlib.nullcontext() if args.hidden else ticket("card" if args.shared else "timing", out.name):
        begins_unless(args.unless)   # it may have come while this waited
        told = asked_of_program(kind, given, out)
        catalogue, (tags, span) = told["views"], of_campaign(told["state"])
        if args.course == "alone":
            flown(lambda flight: flight.one_by_one(order(catalogue, args.seed, args.count, args.backwards)))
        elif args.course == "random":
            pages = by_chance(catalogue, args.seed, args.count or 20, tags, span)
            flown(lambda flight: flight.turned(pages), pages)
        else:
            dearest = [row["view"] for row in sorted(worst([rows_of(args.of or out)]), key=lambda row: -row["whole"]) if row["view"] in catalogue]
            if not dearest:
                raise journey.Refused(f"no view was flown alone in {args.of or out}")
            if args.course == "crowd":
                pages = crowds(catalogue, dearest[0], args.seed, tags, span)
                flown(lambda flight: flight.turned(pages), pages)
            else:
                for view in dearest[:args.count or 30]:
                    flown(lambda flight, view=view: flight.one_by_one([view]))
    print("\n" + table(rows))
    return 1 if any(row.get("fault") for row in rows if row["do"] == "any") else 0


def ticket(kind, name):
    import blood
    return blood.ticket([kind], f"any_page {name}")


def begins_unless(file):
    if file is not None and file.exists():
        raise journey.Refused(f"{file} exists: {file.read_text(encoding='utf-8', errors='replace').strip()[:200]}")


def of_campaign(state):
    """Countries to choose and the hours of the campaign."""
    shown = state["recording"]
    return list(COMMON), (shown["first"]["hour"], shown["last"]["hour"])


# Countries of the unchanged game; one that a campaign doesn't have is chosen as rarely as by a user, and shows how a widget says so.
COMMON = ("GER", "ENG", "SOV", "USA", "JAP", "ITA", "FRA", "POL", "SPR", "CHI", "HUN", "ROM", "SWE", "BRA", "MAN")


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except journey.Refused as refused:
        sys.exit(f"refused: {refused}")
