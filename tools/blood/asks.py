"""Asks one of the two programs what a table of commands says and looks at every answer (Python 3.11+).

    python tools/blood.py asks                          every table there is, against our program
    python tools/blood.py asks NAME[/CASE] ...          those of a surface, or one
    python tools/blood.py asks NAME --program rust      against the Rust program: a table has to pass there first
    python tools/blood.py asks NAME --program FILE      against any battleplan program
    python tools/blood.py asks --list                   what is written, and which Rust tests it replaces

The pictures of a surface are the work of e2e.py. A table here holds what a Rust end-to-end test asserts about answers, files and
the state of the app. blood/e2e/NAME/asks/CASE.json:

    {"about": "what it asks", "from": ["agent_cli.rs a_test"], "recordings": {"campaign": "two-days"}, "session": "default",
     "steps": [
       [["app", "open", "$(campaign)", "--hour", "30"], "it.playhead.hour == 30", "before = it.playhead.hour"],
       [["app", "click", "Scorebord"], "fails ui.notFound", "len(error.details.nearest) > 0"]]}

A step that is a list is a command and what has to be true of its answer. It has to succeed, with an answer that the program's own
schema allows, unless the first line says `fails CODE`: then it is refused with that code, with the class the schema gives that code,
and ends with the exit status of that class. The other lines are Python expressions. `it` is the result, `error`, `reply`, `exit`,
`out` and `err` the rest of the answer; a field that isn't there is None, as in the Rust tests. `NAME = EXPRESSION` keeps a value for
later steps. $(EXPRESSION) in any text of a step is replaced; a text that is nothing else becomes the value itself, and $*(LIST) in a
list puts the elements of LIST there. `fails *` takes any refusal that the schema lists. Every name holds what it was given last: a function
(`NAME = lambda ..`) reads the others as they are when it is called, and `it` stays the last answer until the next.

Names in every expression: `run` the folder of this run, `repository` that of the repository, `windows` whether this is Windows, the
recordings by their names (each is a fresh copy in `run`), and

    one(LIST, FIELD=VALUE)  the first element with that field     has(LIST, FIELD=VALUE)  whether there is one
    exists(PATH)  text(PATH)  raw(PATH)  modified(PATH)  read_json(PATH)  listing(FOLDER)  below(FOLDER)  size_of(PICTURE)  native(PATH)
    same_path(A, B)  found(PATTERN, TEXT)  parsed(TEXT)  printed(VALUE)  compact(VALUE)      JSON from a text, indented, on one line
    committed(PATH)         the text of a file of the repository, also where its folder is not checked out

A field that is named like something every Python dict or the language has, `class`, `items`, `values`, is written it["values"].

What a run without a window wrote down is read with the functions of shown.py: widget(SEEN, 1), box(SEEN, "Settings"), changed(..).
`config` is the folder of the app's own documents in `run`. `defaults` is defaults.json, what a fresh profile holds: its settings, its
layouts, its notes on campaigns, the views of each category, their titles, and for every view the placement it starts with and its size [W, H]; the Rust program wrote it
once (--defaults).

The other steps:

    {"each": [WORDS, ...], "so": [...]}               every one of these commands with the same expectations
    {"for": NAME, "in": [...], "do": [STEPS]}         the steps once for every value; "in" may be one $(EXPRESSION)
    {"check": [...]}                                  expressions only
    {"write": PATH, "text" | "json" | "hex": ...}     {"copy": [FROM, TO]}  {"folder": PATH}  {"delete": PATH}
    {"patch": PATH, "at": N, "hex": ...}              bytes in a file replaced; {"cut": PATH, "to": N} makes it shorter
    {"rename": [FROM, TO]}  {"link": [AT, TARGET]}    a link to a folder, or a second name of a file
    {"date": PATH, "to": SECONDS}                     when it was last changed
    {"fresh": NAME}                                   from here on `config` lies in a data folder of this name, and runs use that one
    {"settings": {...}}                               writes the app's settings: this document, or $(changed(defaults.settings, ..))
    {"pages": {PAGE: [WIDGETS], ...}}                 writes the app's pages, the first one shown and each called after its id. A widget
                                                      is "KIND/VIEW" as it starts, or {"view": "KIND/VIEW", "cell": [X, Y, W, H], ..}
                                                      with what is different; it gets the next number and the next of three columns;
                                                      "called" gives it the name of a view that the app doesn't have.
                                                      For [WIDGETS] stand "usual", "stacked" and "tall" too, the pages of acceptance.rs.
                                                      "alignment": how the campaigns of the first page lie on each other
    {"hold": PATH, "share": "read" | "none"}          another program has the file open; {"release": PATH}. On Linux it holds the lock that
                                                      only stops whoever asks for it, shared or whole
    {"begin": WORDS, "as": NAME}                      a command that goes on beside the next steps
    {"ended": NAME, "so": [...]}                      waits for its answer
    {"until": WORDS, "so": [...], "between": WORDS}   asks again until all is true, for 300 times and a minute at the most, "between" before each time but the first
    {"kept": NAME, "is": {TITLE: VALUE, ..}}          every value is what it was when the Rust program answered: asks/kept/NAME.json, which
                                                      --freeze writes with --program rust, and with our own program once
                                                      tools/blood/reference.py is deleted. "digest": true keeps only a hash of each, and
                                                      "digest": "words" of every text a hash of its words and its numbers as they are: so is
                                                      kept what the game says, because its words don't belong into the repository
    {"recorder": {COMMAND: RESULT}, "times": N}       stands in for the recorder: a pipe that answers N requests, takes one more without a
                                                      word and is gone. {"refused": ERROR} for a RESULT refuses. The pipe has the name in BATTLEPLAN_RECORDER_PIPE, which only our program
                                                      looks at: such a table says "ours": true and is left out against the Rust program
    {"crash": PID}                                    ends a program without a word
    {"serve": NAME, "words": [...]}                   starts `mcp` with these words
    {"tell": NAME, "message": {...} | "line": TEXT | "hex": ...}
                                                      a request gets the version and the capabilities every request carries, but for
                                                      "bare": true; "answered": false says that no answer is due
    {"answer": NAME, "so": [...]}                     the next message: `it` is the whole message, `told` the envelope of a tool's answer.
                                                      "id": N passes over the messages before the one with this id; they are `notes`
    {"close": NAME}                                   ends its input; the program has to end well
    {"run": [WORDS], "so": [...]}                     the program itself, as a link or a shell starts it and not as battleplan-cli: `out`,
                                                      `err`, `exit` and its number `pid`. "in": FOLDER is where it is started, "env" what it
                                                      finds in its environment (null: nothing), "unread": true a pipe for its output that nobody reads,
                                                      "of": NAME another program that lies beside ours, such as battleplan-recorder
    {"console": [WORDS, ...], "so": [...]}            the program itself, started from a console, once with the console's handles and once with
                                                      none, as cmd.exe starts a program without a window: `it.said` has the `words`, `inherited`,
                                                      `exit` and `screen` of each, all without blanks, and `it.attached` whether one whose output
                                                      goes elsewhere belongs to that console all the same. Windows only
    {"sweep": [[X, Y], ...], "as": NAME, "so": [...]}
                                                      points at each of these places of a session's window until two looks in a row show the same
                                                      card, and keeps it: {"X,Y": TOOLTIP}. For whatever has a card and no name; its title shows
                                                      whether it was met. A place without a card is not in it, so whoever asks that a card is gone
                                                      asks for one that is still there beside it. $(grid(BOX, N)) are the middles of the squares of N points in a box
    {"play": [STEPS], "with": [...], "size": "1280x800", "as": NAME, "ends": 0, "so": [...]}
                                                      a run without a window with --script. The last snapshot is `it` and the value named
                                                      by "as", `said` what the program said beside it, `report` what its steps measured. "ends"
                                                      is 1 for a run that has to fail and null where both will do.
                                                      "points": true has a point for a pixel; "window": true opens a real window;
                                                      "profile": [CONFIG, LOCAL] stands for a data folder; "env": {NAME: VALUE} for what
                                                      the program finds in its environment, "end": PATH for the last snapshot
    {"play": [...], "beside": NAME}                   goes on beside the next steps: {"hears": NAME, "line": TEXT} waits for what it says
                                                      and "error": TEXT for the end of a line beside it, {"nudge": NAME} answers its "wait-input", {"played": NAME, "so": [...]} waits for its end
    {"read": NAME, "so": [...]}                       reads the windows of such a run as a screen reader begins to: `it` is how many answered; Windows only

A step of "play" is one of the program's own (crates/app-runtime/src/script.rs), or shorter:

    12  {"seek": HOUR}  {"key": "ctrl+shift+Z"}       twelve frames of a sixtieth of a second; the hour; a key
    {"opened": RECORDING}                             loads it, shows Analytics and waits until everything has its picture
    {"snapshot": NAME}  {"shot": NAME}                a bare name: NAME in later expressions, NAME.png in `run`
    {"settled": NAME}  {"pictured": NAME}             the snapshot once nothing is left to do, or once the finished picture stands
    {"click" | "down" | "up" | "move": [X, Y]}        {"wheel": [X, Y, DY]}  {"fill": [FIELD, TEXT]} types a text over the field's own

"recordings" names either a recording of blood/e2e/inputs.toml or one of blood/e2e/made.json, which the Rust side writes with the
tests' own functions. "documents" names a page document of made.json, NAME.json, and "folders" a folder of it, NAME/, such as a made-up
game: each comes as a fresh copy too, under its name. `program` is the program that is asked. "drawn": true draws; without it a session keeps its state and draws nothing, as in the Rust tests. "only":
"windows" or "linux" leaves the table out elsewhere. "stack" names a content stack of blood/e2e/inputs.toml: its folders are `game` and
`user`, and nothing is written there. "given": {NAME: VARIABLE} takes a recording from the place an environment variable names, and leaves
the table out when nobody has set it, as the Rust test does.
"""
import argparse
import ast
import concurrent.futures
import contextlib
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

import inputs
import shapes
import shown
import started

SCRIPTS = ROOT / "blood" / "e2e"
MADE = SCRIPTS / "made.json"
DEFAULTS = SCRIPTS / "defaults.json"
LIST = SCRIPTS / "tests.txt"
ALONE = "# asked by no Rust test"
STATES = WAITS_MADE, WAITS, RUST, OURS, BOTH = ("waits for made", "waits for ours", "passes Rust", "passes ours", "passes both")
TRIES = 300
MAX_TIMEOUT = 3600
IDLE_THREADS = 5
FULL = 3
FREE_MEMORY = 6 << 30
SAMPLED = 0.5
TURN = 180
WORK = 60
ANSWERS_WITHIN = 60
MINUTES = 15
STOPS_WITHIN = 30
LOOKS_APART = 0.5
CARRIED = {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}}
KEPT = re.compile(r"^([a-z_]\w*) = (?!=)(.+)$", re.S)
NUMBER = re.compile(r"[-+]?\d+(?:[.,]\d+)*%?")
SPREAD = re.compile(r"\$\*\((.+)\)")
GIVEN = {"run", "repository", "windows", "config", "defaults", "it", "error", "reply", "exit", "out", "err", "told", "said", "report", "program", "pid", "notes"}
ACTIONS = {"each": {"so"}, "for": {"in", "do"}, "check": set(), "write": {"text", "json", "hex"}, "copy": set(), "folder": set(), "delete": set(),
           "patch": {"at", "hex"}, "cut": {"to"}, "hold": {"share"}, "console": {"so"}, "sweep": {"as", "so"}, "release": set(), "begin": {"as"}, "ended": {"so"}, "until": {"so", "between"}, "kept": {"is", "digest"}, "recorder": {"times"},
           "rename": set(), "link": set(), "fresh": set(), "date": {"to"}, "settings": set(), "pages": {"alignment"},
           "crash": set(), "serve": {"words"}, "tell": {"message", "line", "hex", "bare", "answered"}, "answer": {"so", "id"}, "close": set(),
           "run": {"so", "in", "env", "unread", "of"}, "play": {"with", "size", "as", "ends", "so", "points", "window", "env", "profile", "beside", "end"},
           "hears": {"line", "error"}, "nudge": set(), "read": {"so"}, "played": {"so"}}
PLAYED = {"app", "frames", "wait", "settle", "release-caches", "shot", "popout-shot", "snapshot", "hide", "unhide", "device-lost", "popout-lost", "click", "key", "text",
          "press", "a11y-click", "focus", "scheme", "retry-widget", "hold-files", "hold-pool", "hold-saves", "hold-previews", "hold-map", "release-map", "until-map",
          "slow-map-reads", "scratch", "os-click", "rename", "replace-on-open", "finish-budget", "answer-wait", "say", "wait-input", "release-pool", "release-saves",
          "fail-writes", "unconfirm-writes", "release-files", "resize", "wheel", "until", "rest-until", "until-snapshot", "down", "up", "leave", "timeout", "fail-jobs",
          "scramble", "move", "down-on", "move-by", "up-here", "draw", "full-screen", "measure", "lap", "until-pictured", "seeks", "drag", "play", "startup-report",
          "export-scrub", "interactions", "map-interactions", "storm", "catalogue", "surfaced", "seek", "opened", "settled", "pictured", "fill"}
USUAL = ("army-size/lines", "army-size/mix", "army-size/race", "army-size/table", "factories/country", "factories/lines", "factories/mix", "factories/race")
PAGES = {"usual": USUAL, "stacked": [{"view": view, "cell": ["0", 8 * at, "1", 8]} for at, view in enumerate(USUAL)],
         "tall": [{"view": USUAL[0], "cell": ["0", 10 * at, "1", 10]} for at in range(12)]}
STAGES = ("battleplan: headless run started", "battleplan: device ready", "battleplan: shell ready")
APP = "BattlePlan" if os.name == "nt" else "battleplan"
POINTS = str(round(1 / shown.INTERFACE, 7))
FRAME = 1 / 60
KINDS = {"recordings": ".battleplan", "documents": ".json", "folders": ""}
HEAD = {"about", "from", "recordings", "documents", "folders", "given", "stack", "session", "drawn", "only", "ours", "steps"}


class Wrong(Exception):
    """What the program answered is not what the table says."""


class Cut(Exception):
    """The programs of a table have worked for longer than a table may take."""


class Fields(dict):
    """A JSON object whose fields are attributes; one that is missing is None."""

    def __getattr__(self, name):
        if name.startswith("__"):
            raise AttributeError(name)
        return self.get(name)

    def __missing__(self, name):
        return None


def fields(value):
    if isinstance(value, dict):
        return Fields({name: fields(part) for name, part in value.items()})
    return [fields(part) for part in value] if isinstance(value, list) else value


def chosen(elements, wanted):
    return [part for part in elements or () if all(part.get(name) == value for name, value in wanted.items())]


def one(elements, **wanted):
    found = chosen(elements, wanted)
    if not found:
        raise Wrong(f"nothing with {wanted} among {len(elements or ())}")
    return found[0]


def places(text):
    """Every $( ) of a text as (START, END, EXPRESSION), however deep its brackets go. One in a string of the expression closes nothing."""
    found, at = [], 0
    while (start := text.find("$(", at)) >= 0:
        depth, quote, at = 1, None, start + 2
        while depth:
            if at >= len(text):
                raise Wrong(f"`{text}` has a $( that nothing closes")
            letter = text[at]
            if quote:
                at += letter == "\\"
                quote = None if letter == quote else quote
            elif letter in "'\"":
                quote = letter
            else:
                depth += {"(": 1, ")": -1}.get(letter, 0)
            at += 1
        found.append((start, at, text[start + 2:at - 1]))
    return found


def committed(path, root=ROOT):
    """The text of a file of the repository, out of Git where its folder is not checked out."""
    file = Path(root) / path
    return file.read_text(encoding="utf-8") if file.is_file() else subprocess.run(["git", "-C", str(root), "show", f"HEAD:{path}"], capture_output=True, encoding="utf-8", check=True).stdout


def grid(box, every):
    """The middle of every square of `every` points in a box, row by row."""
    middles = lambda first, last: [round(first + every * (at + 0.5), 1) for at in range(max(1, int((last - first) / every)))]
    return [[x, y] for y in middles(box[1], box[3]) for x in middles(box[0], box[2])]


def without_words(value):
    """A value whose texts are a digest of their words with the numbers beside it, for what stands in the game's own words: these
    don't belong into the repository, and a wrong number is still seen as one."""
    if isinstance(value, dict):
        return {name: without_words(part) for name, part in value.items()}
    if isinstance(value, list):
        return [without_words(part) for part in value]
    if not isinstance(value, str) or not any(letter.isalpha() for letter in value):
        return value
    return " ".join([hashlib.sha256(NUMBER.sub("#", value).encode()).hexdigest()[:12], *NUMBER.findall(value)])


def size_of(path):
    head = Path(path).read_bytes()[:24]
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        raise Wrong(f"{path} is no PNG picture")
    return list(struct.unpack(">II", head[16:24]))


DIGESTS = {None: lambda value: value, True: lambda value: hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest(), "words": without_words}
FUNCTIONS = {**shown.FUNCTIONS, "one": one, "has": lambda elements, **wanted: bool(chosen(elements, wanted)), "size_of": size_of, "grid": grid, "committed": committed,
             "exists": lambda path: Path(path).exists(), "text": lambda path: Path(path).read_text(encoding="utf-8"),
             "raw": lambda path: Path(path).read_bytes(), "modified": lambda path: Path(path).stat().st_mtime_ns, "read_json": lambda path: fields(json.loads(Path(path).read_text(encoding="utf-8"))),
             "parsed": lambda said: fields(json.loads(said)), "printed": lambda value: json.dumps(value, indent=2, ensure_ascii=False),
             "compact": lambda value: json.dumps(value, separators=(",", ":"), ensure_ascii=False), "native": lambda path: str(Path(path)),
             "below": lambda path: sorted(part.relative_to(path).as_posix() for part in Path(path).rglob("*") if part.is_file()), "listing": lambda path: sorted(part.name for part in Path(path).iterdir()),
             "same_path": lambda a, b: a is not None and b is not None and os.path.normcase(os.path.abspath(a)) == os.path.normcase(os.path.abspath(b)),
             "found": lambda pattern, said: re.search(pattern, said or "") is not None,
             **{part.__name__: part for part in (abs, all, any, bool, float, int, len, list, max, min, range, round, set, sorted, str, sum, tuple, zip, enumerate, isinstance)}}


def check_reply(value, schema, defs, at="$"):
    """What app-agent/src/validate.rs asks of a reply: every type as the schema has it, and no field that it doesn't name."""
    if "$ref" in schema:
        return check_reply(value, defs[schema["$ref"].removeprefix("#/$defs/")], defs, at)
    if "anyOf" in schema:
        for form in schema["anyOf"]:
            with contextlib.suppress(Wrong):
                return check_reply(value, form, defs, at)
        raise Wrong(f"{at}: {value!r} matches none of its forms")
    kind = {type(None): "null", bool: "boolean", int: "integer", float: "number", str: "string", list: "array"}.get(type(value), "object")
    wanted = schema.get("type")
    if wanted and not any(name == kind or name == "number" and kind == "integer" for name in ([wanted] if isinstance(wanted, str) else wanted)):
        raise Wrong(f"{at}: expected {wanted}, found {kind}")
    if "enum" in schema and value not in schema["enum"]:
        raise Wrong(f"{at}: {value!r} is not one of {schema['enum']}")
    if isinstance(value, dict) and "properties" in schema:
        for name in schema.get("required", ()):
            if name not in value:
                raise Wrong(f"{at}: missing {name}")
        for name, part in value.items():
            if name not in schema["properties"]:
                raise Wrong(f"{at}: {name} is in no schema")
            check_reply(part, schema["properties"][name], defs, f"{at}.{name}")
    if isinstance(value, list) and "items" in schema:
        for place, part in enumerate(value):
            check_reply(part, schema["items"], defs, f"{at}[{place}]")


def command_of(words, schema):
    """The command that these words begin with, or None."""
    by_name = {command["name"]: command for command in schema["commands"]}
    return next((by_name[" ".join(words[:count])] for count in (2, 1) if " ".join(words[:count]) in by_name), None)


def wrong_words(words, schema):
    """What the command line would refuse about these words before it runs anything, or None. Texts with $( ) are not looked into."""
    if words[0] in ("mcp", "help") or words[0].startswith("--") or "--help" in words or "$" in "".join(words[:2]):
        return None
    command = command_of(words, schema)
    if command is None:
        return f"there is no command {' '.join(words[:2])}"
    if command["unstable"]:
        return None
    known, given, places, at = {**schema["globalArgs"], **command["args"]["properties"]}, set(), 0, len(command["name"].split())
    while at < len(words):
        word = words[at]
        at += 1
        if not word.startswith("--"):
            places += 1
            continue
        name = re.sub("-(.)", lambda letter: letter[1].upper(), word[2:])
        if name not in known:
            return f"{command['name']} takes no {word}"
        given.add(name)
        if known[name].get("type") == "boolean":
            continue
        if at == len(words):
            return f"{word} lacks its value"
        choices = known[name].get("enum")
        if choices and "$(" not in words[at] and words[at] not in choices:
            return f"{word} is one of {choices}, not {words[at]}"
        at += 1
    needed = [name for name in command["positional"] if name in command["args"].get("required", ())]
    if places < len(needed):
        return f"{command['name']} lacks {needed[places]}"
    lacking = [name for name in command["args"].get("required", ()) if name not in command["positional"] and name not in given]
    if lacking:
        return f"{command['name']} lacks {lacking[0]}"
    given |= set(command["positional"][:places])
    for group in command.get("exclusive", ()):
        if len(given & set(group)) > 1:
            return f"{command['name']} takes only one of {group}"
    if command.get("needsOneOf") and not given & set(command["needsOneOf"]):
        return f"{command['name']} needs one of {command['needsOneOf']}"
    return None


def frames(count):
    return {"frames": {"count": count, "dt": FRAME}}


def key(combination):
    *held, name = combination.split("+")
    return {"key": {"name": name, **{part: True for part in held}}}


def played(steps, folder, taken):
    """The program's own steps for those of a table. `taken` gets the names of the snapshots."""
    out = []
    for step in steps:
        kind, value = next(iter(step.items())) if isinstance(step, dict) else (None, step)
        more = [step]
        if isinstance(step, list):
            more = played(step, folder, taken)
        elif isinstance(step, int):
            more = [frames(step)]
        elif kind == "opened":
            more = [{"app": {"Load": value}}, "settle", frames(1), {"app": {"Go": "Analytics"}}, frames(1), "settle", frames(1), "settle", frames(1)]
        elif kind == "seek":
            more = [{"app": {"Playback": {"Seek": value}}}]
        elif kind == "key" and isinstance(value, str):
            more = [key(value)]
        elif kind in ("click", "down", "up", "move") and isinstance(value, list):
            more = [{kind: {"x": value[0], "y": value[1]}}]
        elif kind == "wheel" and isinstance(value, list):
            more = [{kind: {"x": value[0], "y": value[1], "dy": value[2]}}]
        elif kind == "fill":
            more = [{"press": value[0]}, frames(1), key("ctrl+A"), {"text": value[1]}, frames(1), key("Enter")]
        elif kind == "settled":
            more = [frames(1), "settle", frames(1), "settle", frames(1), *played([{"snapshot": value}], folder, taken)]
        elif kind == "pictured":
            more = [frames(1), "settle", {"until-pictured": {"name": value, "seconds": 10}}, *played([{"snapshot": value}], folder, taken)]
        elif kind in ("snapshot", "shot", "popout-shot") and value.isidentifier():
            if kind == "snapshot":
                taken.append(value)
            more = [{kind: str(folder / f"{value}.{'json' if kind == 'snapshot' else 'png'}")}]
        out += more
    return out


def document(pages, alignment, defaults):
    """The app's document of pages out of a table's."""
    made = []
    for name, widgets in pages.items():
        placed = []
        for at, widget in enumerate(PAGES[widgets] if isinstance(widgets, str) else widgets):
            given = {"view": widget} if isinstance(widget, str) else dict(widget)
            view = given.pop("view")
            if view not in defaults["placements"]:
                raise Wrong(f"{DEFAULTS.name} has no view {view}")
            start = shown.copied(defaults["placements"][view])
            if "called" in given:
                start["view"] = dict(zip(("kind", "view"), given.pop("called").split("/")))
            x, y, w, h = given.pop("cell", [("0", "1/3", "2/3")[at % 3], at // 3 * 8, "1/3", 8])
            options = {**start["options"], **given.pop("options", {})}
            placed.append({**start, "id": at + 1, "cell": {"x": str(x), "y": y, "w": str(w), "h": h}, **given, "options": {option: value for option, value in options.items() if value is not None}})
        made.append({"id": name, "label": name.capitalize(), "layouts": [{"id": 1, "placements": placed, **({"alignment": alignment} if alignment and not made else {})}], "current": 1})
    return {"pages": made, "shown": made[0]["id"], "defaults_version": defaults["layouts"]["defaults_version"]}


def texts(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for part in value.values():
            yield from texts(part)
    elif isinstance(value, list):
        for part in value:
            yield from texts(part)


def free_names(expression):
    """The names an expression reads and does not bind itself."""
    inside = list(ast.walk(ast.parse(expression.strip(), mode="eval")))
    bound = {part.id for part in inside if isinstance(part, ast.Name) and isinstance(part.ctx, ast.Store)} | {part.arg for part in inside if isinstance(part, ast.arg)}
    return {part.id for part in inside if isinstance(part, ast.Name)} - bound


def snapshots_in(steps):
    """The names under which a run writes its snapshots down."""
    for step in steps:
        if isinstance(step, list):
            yield from snapshots_in(step)
        elif isinstance(step, dict) and next(iter(step)) in ("snapshot", "settled", "pictured"):
            yield next(iter(step.values()))


def inner_steps(steps):
    """Every step of a table, those of its loops too."""
    for asked in steps:
        yield asked
        if isinstance(asked, dict):
            yield from inner_steps(asked.get("do", ()))


def all_snapshots(steps):
    return {name for asked in inner_steps(steps) if isinstance(asked, dict) and "play" in asked for name in [*snapshots_in(asked["play"]), asked.get("as", "end")]}


def written_files(steps):
    """The names of the documents that a table itself writes into its folder, where a run writes its snapshots."""
    targets = [target for asked in inner_steps(steps) if isinstance(asked, dict) for target in (asked.get("write"), (asked.get("copy") or [None, None])[1]) if isinstance(target, str)]
    return {found[1] for target in targets if (found := re.fullmatch(r"\$\(run\)/(\w+)\.json", target))}


def faults(script, schema):
    """What is wrong with a table that can be told without running it: a step nobody knows, an expression that can't be read or that
    reads a name nobody gave or a field that is never there, a command, an argument or a refusal that the schema doesn't have."""
    names = GIVEN | FUNCTIONS.keys() | {name for kind in (*KINDS, "given") for name in script.get(kind) or ()} | ({"game", "user"} if script.get("stack") else set())
    found = [f"it has {name}, which means nothing" for name in script.keys() - HEAD]
    found += [f"it lacks {name}" for name in ("about", "from", "steps") if name not in script]
    reader = shapes.Reader()

    def answers(asked, kind, commands):
        """Tells the reader what the names of the answer hold from here on."""
        snapshot = kind == "play"
        command = command_of(commands[0], schema) if commands and commands[0] and all(isinstance(word, str) for word in commands[0]) else None
        alike = command and all(command_of(words, schema) is command for words in commands)
        reader.names.update({name: None for name in ("it", "error", "reply", "told", "report")})
        reader.names["it is the state"] = bool(alike) and command["name"] == "app state"
        if snapshot:
            reader.names.update(dict.fromkeys((*snapshots_in(asked["play"]), asked.get("as", "end"), "it"), shapes.SEEN))
        elif alike and "result" in command and not command["unstable"] and not any(word in ("--help", "--json") for words in commands for word in words):
            defs = schema["$defs"]
            result = shapes.answered(command["result"], defs)
            reader.names.update({"it": result, "error": shapes.answered(defs["Error"], defs) if "Error" in defs else None})
            envelope = shapes.answered(defs["Envelope"], defs)
            reader.names["reply"] = {**envelope, "result": result} if envelope else None

    def look(at, lines, commands):
        for line in (line for line in lines if not line.startswith("fails ")):
            kept = KEPT.match(line)
            readable(at, kept[2] if kept else line, kept and kept[1])
            named(at, [kept[1]] if kept else [])
        refused = next((line[6:].strip() for line in lines if line.startswith("fails ")), None)
        for words in commands:
            trouble = wrong_words(words, schema)
            if trouble and not (refused or "").startswith(("args.", "command.")):
                found.append(f"{at}: {trouble}")
            command = command_of(words, schema)
            if refused not in (None, "*") and command and refused not in {error["code"] for error in command["errors"]} and not refused.startswith(("args.", "command.", "schema.")) and "$(" not in refused:
                found.append(f"{at}: the schema gives {command['name']} no refusal {refused}")

    def named(at, given):
        found.extend(f"{at}: {name} is a function of the tables and no name for a value" for name in given if name in FUNCTIONS)
        names.update(given)

    def readable(at, line, name=None):
        try:
            found.extend(f"{at}: `{line}` reads {name}, which nothing before it gives" for name in sorted(free_names(line) - names))
            found.extend(f"{at}: {stray}" for stray in reader.line(line, name))
        except SyntaxError as trouble:
            found.append(f"{at}: `{line}` can't be read: {trouble.msg}")

    def step(at, asked):
        if isinstance(asked, dict):
            named(at, [asked["for"]] if "for" in asked else [])
            named(at, {*snapshots_in(asked["play"]), asked.get("as", "end")} if "play" in asked else [asked.get("as", "")] if "sweep" in asked else [])
        for said in texts({part: value for part, value in asked.items() if part not in ("so", "check", "do")} if isinstance(asked, dict) else asked[:1]):
            try:
                expressions = [whole[1]] if (whole := SPREAD.fullmatch(said)) else [expression for *_, expression in places(said)]
            except Wrong as trouble:
                found.append(f"{at}: {trouble}")
                continue
            for expression in expressions:
                readable(at, expression)
        if isinstance(asked, list):
            if not asked or not isinstance(asked[0], list):
                return found.append(f"{at}: a command is a list of words and then what has to be true of its answer")
            answers(asked, None, [asked[0]])
            return look(at, asked[1:], [asked[0]])
        kind = next((name for name in ACTIONS if name in asked), None)
        if kind is None or asked.keys() - ACTIONS[kind] - {kind}:
            return found.append(f"{at}: {sorted(asked)} is no step")
        if kind == "kept" and asked.get("digest") not in DIGESTS:
            found.append(f"{at}: nothing is kept as {asked['digest']!r}")
        lines = asked["check"] if kind == "check" else asked.get("so", [])
        if kind != "check" and "so" in asked:
            answers(asked, kind, asked["each"] if kind == "each" else [asked[kind]] if kind == "until" else [])
        if "for" in asked:
            reader.names[asked["for"]] = None
        look(at, lines, asked["each"] if kind == "each" else [asked[kind]] if kind in ("begin", "until") else [])
        if kind == "for":
            for inner, part in enumerate(asked["do"], 1):
                step(f"{at}.{inner}", part)
        if kind == "play":
            steps_known(at, asked["play"])

    def steps_known(at, steps):
        for asked in steps:
            if isinstance(asked, list):
                steps_known(at, asked)
            elif not isinstance(asked, int) and "$" not in str(asked)[:3] and (len(asked) != 1 or next(iter(asked)) not in PLAYED if isinstance(asked, dict) else asked not in PLAYED):
                found.append(f"{at}: {asked} is no step of a run")

    for at, asked in enumerate(script.get("steps", ()), 1):
        step(f"step {at}", asked)
    for name in sorted(written_files(script.get("steps", ())) & set(all_snapshots(script.get("steps", ())))):
        found.append(f"the snapshot {name} takes the place of the file {name}.json that the table writes")
    return found


class Server:
    """`battleplan-cli mcp`, one message a line."""

    def __init__(self, start, command, environment, within):
        self.child = start(command, env=environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.lines, self.within = queue.Queue(), within
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        for line in self.child.stdout:
            self.lines.put(line)
        self.lines.put(None)

    def tell(self, line):
        self.child.stdin.write(line + b"\n")
        self.child.stdin.flush()

    def message(self, given, bare):
        given = {"jsonrpc": "2.0", **given}
        if not bare and "method" in given:
            params = dict(given.get("params") or {})
            given["params"] = {**params, "_meta": {**(params.get("_meta") or {}), **CARRIED}}
        self.tell(json.dumps(given).encode())

    def next(self):
        try:
            line = self.lines.get(timeout=self.within)
        except queue.Empty:
            raise Wrong(f"mcp gave no answer within {self.within} s") from None
        if line is None:
            raise Wrong(f"mcp ended with {self.child.wait()} before it answered")
        return fields(json.loads(line))

    def close(self):
        self.child.stdin.close()
        if status := self.child.wait(timeout=self.within):
            raise Wrong(f"mcp ended with {status}, not 0, when its input ended")


def held(path, share):
    """The file, open as another program has it: `read` lets others read it, `none` nobody."""
    if os.name != "nt":
        import fcntl

        file = open(path, "r+b")
        fcntl.flock(file, (fcntl.LOCK_SH if share == "read" else fcntl.LOCK_EX) | fcntl.LOCK_NB)
        return file.close
    import ctypes

    create = ctypes.windll.kernel32.CreateFileW
    create.restype, create.argtypes = ctypes.c_void_p, [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]
    handle = create(str(path), 0x80000000, 1 if share == "read" else 0, None, 3, 0, None)
    if handle in (None, ctypes.c_void_p(-1).value):
        raise Wrong(f"{path} could not be opened")
    return lambda: ctypes.windll.kernel32.CloseHandle(ctypes.c_void_p(handle))


class Table:
    """One table in a folder of its own."""

    def __init__(self, script, program, folder, environment, recording, schema=None, place="", freezing=False, patience=1):
        self.script, self.program, self.folder = script, program, folder
        self.place, self.freezing, self.recorder, self.programs, self.patience = place, freezing, None, started.Programs(), patience
        self.within, self.over = ANSWERS_WITHIN * patience, None
        pipe = rf"\\.\pipe\battleplan-asks-{os.getpid()}-{folder.name}" if os.name == "nt" else str(folder / "recorder")
        apart = {part: value for part, value in environment.items() if part != "BATTLEPLAN_FORM_CACHE"}
        self.environment = {**apart, "BATTLEPLAN_BUNDLED_FONTS": "1", "BATTLEPLAN_RECORDER_PIPE": pipe, **({} if script.get("drawn") else {"BATTLEPLAN_HEADLESS_NO_DRAW": "1"})}
        self.names = {"__builtins__": {}, **FUNCTIONS, "run": str(folder), "program": str(program), "repository": str(ROOT), "windows": os.name == "nt", "config": str(folder / "data" / APP)}
        if DEFAULTS.is_file():
            self.names["defaults"] = fields(json.loads(DEFAULTS.read_text(encoding="utf-8")))
        self.servers, self.begun, self.holds, self.beside = {}, {}, {}, {}
        for kind, ending in KINDS.items():
            for name, made in (script.get(kind) or {}).items():
                self.names[name] = str(folder / f"{name}{ending}")
                if kind == "folders":
                    shutil.copytree(recording(made, ending), self.names[name], copy_function=shutil.copyfile)
                    continue
                shutil.copyfile(recording(made, ending), self.names[name])
                os.chmod(self.names[name], 0o666)
        for name, variable in (script.get("given") or {}).items():
            self.names[name] = str(folder / f"{name}.battleplan")
            shutil.copyfile(os.environ[variable], self.names[name])
        if script.get("stack"):
            self.names.update({part: str(place) for part, place in inputs.stack(script["stack"]).items()})
        self.schema = schema or self.call(["schema"])[1]["result"]
        self.exits = {said.split(":")[0]: int(code) for code, said in self.schema["exitCodes"].items()}

    def value(self, expression, **more):
        self.names.update(more)
        return eval(compile(ast.parse(expression.strip(), mode="eval"), "<table>", "eval"), self.names)

    def filled(self, given):
        if isinstance(given, dict):
            return {self.filled(name): self.filled(part) for name, part in given.items()}
        if isinstance(given, list):
            return [each for part in given for each in (self.value(SPREAD.fullmatch(part)[1]) if isinstance(part, str) and SPREAD.fullmatch(part) else [self.filled(part)])]
        if not isinstance(given, str):
            return given
        there, out, at = places(given), "", 0
        if there and there[0][:2] == (0, len(given)):
            return self.value(there[0][2])
        for start, end, expression in there:
            out, at = out + given[at:start] + str(self.value(expression)), end
        return out + given[at:]

    def words(self, given):
        filled = [str(word) for word in self.filled(given)]
        session = self.script.get("session")
        for at, word in enumerate(filled[:-1]):
            if word == "--timeout" and filled[at + 1].isdigit():
                seconds = int(filled[at + 1])
                filled[at + 1] = str(seconds if seconds > MAX_TIMEOUT else min(MAX_TIMEOUT, seconds * self.patience))
        return [*filled, "--session", session] if session and filled[0] == "app" and "--session" not in filled else filled

    def stop_sessions(self):
        """Stops the sessions that the table left behind; their folders go with them. Raises Wrong for one that stays, and for folders
        that are not this run's own: `session stop --all` would end somebody else's sessions there."""
        agent = Path(self.environment.get("BATTLEPLAN_AGENT_DIR", self.folder / "agent"))
        left = lambda: sorted(path.name for path in (agent / "sessions").glob("*") if path.is_dir())
        if not left():
            return
        if not agent.resolve().is_relative_to(self.folder.resolve()):
            raise Wrong(f"the sessions in {agent} are not this run's own: {', '.join(left())}")
        said = [self.stopped("--all"), *(self.stopped(session) for session in left())]
        if left():
            raise Wrong(f"the sessions {', '.join(left())} don't stop: {'; '.join(filter(None, said))}")

    def stopped(self, session):
        """Why `session stop` didn't do it, or None."""
        words = ["session", "stop", session]
        try:
            done = self.programs.run(self.command(words), STOPS_WITHIN * self.patience, env=self.shim(), cwd=self.folder)
        except (OSError, subprocess.SubprocessError) as trouble:
            return str(trouble)
        status, reply, said, wrong = self.answer(words, done.returncode, done.stdout, done.stderr)
        return None if status == 0 and isinstance(reply, dict) and reply.ok is True else (said + wrong)[-500:]

    def command(self, words):
        return [str(self.program), *words]

    def shim(self):
        return {**self.environment, "BATTLEPLAN_CLI_SHIM": "1"}

    def start(self, command, **options):
        """Starts a program of this table, unless its programs have worked for too long already."""
        if self.over:
            raise Cut(self.over)
        return self.programs.start(command, **options)

    def call(self, words):
        if self.over:
            raise Cut(self.over)
        done = self.programs.run(self.command(words), MINUTES * 60, env=self.shim(), cwd=self.folder)
        return self.answer(words, done.returncode, done.stdout, done.stderr)

    def answer(self, words, status, stdout, stderr):
        said, beside = stdout.decode("utf-8", "replace"), stderr.decode("utf-8", "replace")
        try:
            reply = fields(json.loads(said))
        except json.JSONDecodeError:
            reply = None
        return status, reply, said, beside

    def expect(self, lines, words, answer, tolerant=False):
        """Looks at the answer to a command; raises Wrong with what is not so."""
        status, reply, said, beside = answer
        about = f"`{' '.join(words)}`"
        lines = [self.filled(line) if line.startswith("fails ") else line for line in lines]
        refused = next((line[6:].strip() for line in lines if line.startswith("fails ")), None)
        spoken = "--help" in words and "--json" not in words or words[0] in ("help", "--version") or command_of(words, self.schema) is not None and command_of(words, self.schema)["unstable"]
        if reply is None and not spoken:
            raise Wrong(f"{about} gave no JSON (exit {status}): {said[-500:]}{beside[-1000:]}")
        error = reply.error if isinstance(reply, dict) else None
        if refused is not None:
            code = (error or Fields()).code
            if code is None or refused not in ("*", code):
                raise Wrong(f"{about} ended with {code or 'success'}, not {refused}: {json.dumps(error, ensure_ascii=False)}")
            if status != self.exits.get(error["class"]):
                raise Wrong(f"{about} ended with {status}, but its class {error['class']} is {self.exits.get(error['class'])}")
        elif spoken and status and not any("exit" in line for line in lines):
            raise Wrong(f"{about} ended with {status}: {beside[-1500:]}")
        elif not spoken and (status or reply.ok is not True):
            raise Wrong(f"{about} was refused (exit {status}): {json.dumps(error, ensure_ascii=False)}")
        if isinstance(reply, dict) and "command" in reply:
            self.declared(reply)
        self.true(lines, about, it=reply.result if isinstance(reply, dict) else None, error=error or Fields(), reply=reply, exit=status, out=said, err=beside)

    def declared(self, reply):
        defs, command = self.schema["$defs"], next((command for command in self.schema["commands"] if command["name"] == reply["command"]), None)
        if command is None:
            return
        if reply.error is not None:
            known = next((error for error in command["errors"] if error["code"] == reply.error.code), None)
            if known is None or known["class"] != reply.error["class"]:
                raise Wrong(f"{command['name']} answers {reply.error.code} of class {reply.error['class']}, which its schema doesn't list")
        else:
            check_reply(reply, {"$ref": "#/$defs/Envelope"}, defs)
            check_reply(reply.result, command["result"], defs)

    def true(self, lines, about, **more):
        self.names.update(more)
        for line in lines:
            if line.startswith("fails "):
                continue
            kept = KEPT.match(line)
            try:
                value = self.value(kept[2] if kept else line)
            except Wrong as trouble:
                raise Wrong(f"{about}: {line}: {trouble}") from None
            except Exception as trouble:
                raise Wrong(f"{about}: {line}: {type(trouble).__name__}: {trouble}; it is {json.dumps(more.get('it'), ensure_ascii=False)[:1500]}") from None
            if kept:
                self.names[kept[1]] = value
            elif not value:
                raise Wrong("\n    ".join([f"{about}: not so: {line}", *self.parts(line)]))

    def parts(self, line):
        """What the sides of an expression are, for whoever reads that it isn't so."""
        def sides(node):
            if isinstance(node, ast.Call) and getattr(node.func, "id", None) in ("all", "any") and isinstance(node.args[0], ast.GeneratorExp):
                return sides(node.args[0].generators[0].iter)
            inner = {ast.Expression: "body", ast.BoolOp: "values", ast.UnaryOp: "operand", ast.BinOp: "left", ast.Compare: "left"}.get(type(node))
            if inner is None:
                return [] if isinstance(node, (ast.Constant, ast.Lambda)) else [ast.unparse(node)]
            held = getattr(node, inner)
            more = [node.right] if isinstance(node, ast.BinOp) else node.comparators if isinstance(node, ast.Compare) else []
            return [side for part in [*(held if isinstance(held, list) else [held]), *more] for side in sides(part)]

        for side in dict.fromkeys(sides(ast.parse(line.strip(), mode="eval"))):
            try:
                yield f"{side} is {json.dumps(self.value(side), ensure_ascii=False, default=str)[:1500]}"
            except Exception as trouble:
                yield f"{side}: {type(trouble).__name__}: {trouble}"

    def run(self, steps):
        for at, step in enumerate(steps, 1):
            try:
                self.step(step)
            except Wrong as trouble:
                raise Wrong(f"{at}. {trouble}") from None
            except (LookupError, TypeError, ValueError, AttributeError, NameError, OSError) as trouble:
                raise Wrong(f"{at}. {type(trouble).__name__}: {trouble}") from None

    def step(self, step):
        if isinstance(step, list):
            words = self.words(step[0])
            return self.expect(step[1:], words, self.call(words))
        kind = next(name for name in ACTIONS if name in step)
        return getattr(self, f"do_{kind}")(step)

    def do_each(self, step):
        for given in step["each"]:
            words = self.words(given)
            self.expect(step["so"], words, self.call(words))

    def do_for(self, step):
        for value in self.filled(step["in"]):
            self.names[step["for"]] = fields(value)
            try:
                self.run(step["do"])
            except Wrong as trouble:
                raise Wrong(f"with {step['for']} {value!r}: {trouble}") from None

    def do_check(self, step):
        self.true(step["check"], "check")

    def do_write(self, step):
        path = Path(self.filled(step["write"]))
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(bytes.fromhex(step["hex"]) if "hex" in step else (json.dumps(self.filled(step["json"])) if "json" in step else str(self.filled(step["text"]))).encode())

    def do_copy(self, step):
        source, target = self.filled(step["copy"])
        Path(target).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)

    def do_folder(self, step):
        Path(self.filled(step["folder"])).mkdir(parents=True, exist_ok=True)

    def do_delete(self, step):
        path = Path(self.filled(step["delete"]))
        shutil.rmtree(path) if path.is_dir() else path.unlink()

    def do_patch(self, step):
        path, new = Path(self.filled(step["patch"])), bytes.fromhex(step["hex"])
        held_bytes = bytearray(path.read_bytes())
        held_bytes[step["at"]:step["at"] + len(new)] = new
        path.write_bytes(held_bytes)

    def do_cut(self, step):
        path = Path(self.filled(step["cut"]))
        path.write_bytes(path.read_bytes()[:step["to"]])

    def do_rename(self, step):
        os.rename(*self.filled(step["rename"]))

    def do_link(self, step):
        at, target = self.filled(step["link"])
        if not Path(target).is_dir():
            os.link(target, at)
        elif os.name == "nt":
            subprocess.run(["cmd", "/C", "mklink", "/J", at, target], check=True, stdout=subprocess.DEVNULL)
        else:
            os.symlink(target, at)

    def do_date(self, step):
        os.utime(self.filled(step["date"]), (step["to"], step["to"]))

    def do_fresh(self, step):
        self.names["config"] = str(self.folder / self.filled(step["fresh"]) / APP)

    def store(self, name, version, value):
        path = Path(self.names["config"]) / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps({"version": version, "document": value}), encoding="utf-8")

    def do_settings(self, step):
        self.store("settings.json", 2, self.filled(step["settings"]))

    def do_pages(self, step):
        self.store("pages.json", 3, document(self.filled(step["pages"]), self.filled(step.get("alignment")), self.names["defaults"]))

    def do_hold(self, step):
        path = self.filled(step["hold"])
        self.holds[path] = held(path, step["share"])

    def do_release(self, step):
        self.holds.pop(self.filled(step["release"]))()

    def do_begin(self, step):
        words = self.words(step["begin"])
        self.begun[step["as"]] = words, self.start(self.command(words), env=self.shim(), cwd=self.folder, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    def do_ended(self, step):
        words, child = self.begun.pop(step["ended"])
        stdout, stderr = child.communicate(timeout=MINUTES * 60)
        self.expect(step.get("so", []), words, self.answer(words, child.returncode, stdout, stderr))

    def do_until(self, step):
        until, tried = time.monotonic() + self.within, 0
        while True:
            if tried and "between" in step:
                between = self.words(step["between"])
                self.expect([], between, self.call(between))
            words, tried = self.words(step["until"]), tried + 1
            try:
                return self.expect(step["so"], words, self.call(words))
            except Wrong:
                if tried >= TRIES or time.monotonic() > until:
                    raise

    def do_crash(self, step):
        import standin

        standin.end(int(self.filled(step["crash"])))

    def do_serve(self, step):
        self.servers[step["serve"]] = Server(self.start, self.command(["mcp", *self.filled(step.get("words", []))]), self.shim(), self.within)

    def do_tell(self, step):
        server = self.servers[step["tell"]]
        if "message" in step:
            server.message(self.filled(step["message"]), step.get("bare", False))
        else:
            server.tell(bytes.fromhex(step["hex"]) if "hex" in step else self.filled(step["line"]).encode())

    def do_kept(self, step):
        path = SCRIPTS / self.place / "asks" / "kept" / f"{step['kept']}.json"
        text = json.dumps(self.filled(step["is"]), ensure_ascii=False, sort_keys=True)
        for form in {str(self.folder), self.folder.as_posix(), json.dumps(str(self.folder))[1:-1]}:
            text = text.replace(form, "<run>")
        said = json.loads(text)
        now = {title: DIGESTS[step.get("digest")](value) for title, value in said.items()}
        if self.freezing:
            path.parent.mkdir(exist_ok=True)
            path.write_text("{\n" + ",\n".join(f" {json.dumps(title, ensure_ascii=False)}: {json.dumps(value, ensure_ascii=False)}" for title, value in now.items()) + "\n}\n", encoding="utf-8", newline="\n")
            return
        if not path.is_file():
            raise Wrong(f"{path} is missing: --freeze --program {inputs.keeper()} writes it")
        was = json.loads(path.read_text(encoding="utf-8"))
        if other := [title for title in sorted({*was, *now}) if was.get(title) != now.get(title)]:
            title = other[0]
            raise Wrong(f"{len(other)} of {len(now)} are not what they were, first {title}:\n    was {json.dumps(was.get(title), ensure_ascii=False)[:1500]}\n    is  {json.dumps(now.get(title), ensure_ascii=False)[:1500]}" + (f"\n    it says {json.dumps(said.get(title), ensure_ascii=False)[:1500]}" if step.get("digest") else ""))

    def do_recorder(self, step):
        import standin

        self.recorder = standin.Recorder(self.environment["BATTLEPLAN_RECORDER_PIPE"], self.schema["schemaVersion"], self.filled(step["recorder"]), step["times"])

    def do_answer(self, step):
        server, notes = self.servers[step["answer"]], []
        while (message := server.next()).id != step.get("id", message.id):
            notes.append(message)
        content = ((message.result or Fields()).content or [None])[0]
        told = fields(json.loads(content["text"])) if content else None
        if told is not None and told.ok is not None:
            self.declared(told)
        self.true(step["so"], "mcp", it=message, told=told, notes=notes)

    def do_close(self, step):
        self.servers.pop(step["close"]).close()

    def do_run(self, step):
        words = [str(word) for word in self.filled(step["run"])]
        reader, writer = os.pipe() if step.get("unread") else (None, subprocess.PIPE)
        if reader is not None:
            os.close(reader)
        program = [str(self.program.with_name(step["of"] + self.program.suffix)), *words] if "of" in step else self.command(words)
        child = self.start(program, env={name: value for name, value in {**self.environment, **self.filled(step.get("env", {}))}.items() if value is not None}, cwd=self.filled(step.get("in", str(self.folder))), stdin=subprocess.DEVNULL, stdout=writer, stderr=subprocess.PIPE)
        if reader is not None:
            os.close(writer)
        stdout, stderr = child.communicate(timeout=MINUTES * 60)
        self.true(step.get("so", []), f"`{' '.join(words)}`", out=(stdout or b"").decode("utf-8", "replace"), err=stderr.decode("utf-8", "replace"), exit=child.returncode, pid=child.pid)

    def do_console(self, step):
        import standin

        commands = [[str(self.program), *map(str, self.filled(words))] for words in step["console"]]
        self.true(step["so"], "console", it=fields(standin.in_a_console(commands, self.environment, self.folder)))

    def card_at(self, ask, place):
        """The card at a place, or None, once two looks in a row with some time of the wall between them say the same: a card arrives
        some frames after the pointer, on a full computer later than that, and until then there is none or the one of the place before."""
        ask("app_hover", target=place)
        until, seen = time.monotonic() + self.within, [None, None]
        while len(seen) < 4 or seen[-1] != seen[-2]:
            if time.monotonic() > until:
                raise Wrong(f"sweep: the card at {place} does not come to rest: {json.dumps(seen[-2:], ensure_ascii=False)[:1000]}")
            ask("app_wait", seconds=1)
            time.sleep(LOOKS_APART)
            seen.append(ask("app_hover", target=place).tooltip)
        return seen[-1]

    def do_sweep(self, step):
        """The places are asked through one server that stays, because each of them takes three commands."""
        found, number = Fields(), 0
        server = Server(self.start, self.command(["mcp", "--groups", "app"]), self.shim(), self.within)

        def ask(name, **given):
            nonlocal number
            number += 1
            server.message({"id": number, "method": "tools/call", "params": {"name": name, "arguments": {**given, "session": self.script.get("session", "default")}}}, False)
            while (message := server.next()).id != number:
                pass
            told = fields(json.loads(message.result.content[0].text))
            if told.ok is not True:
                raise Wrong(f"sweep: {name} {given}: {json.dumps(told.error, ensure_ascii=False)}")
            return told.result

        try:
            for x, y in self.filled(step["sweep"]):
                if (card := self.card_at(ask, f"at:{x},{y}")) is not None:
                    found[f"{x:g},{y:g}"] = card
            server.close()
        finally:
            server.child.kill()
        self.names[step["as"]] = found
        self.true(step.get("so", []), f"sweep {step['as']}", it=found)

    def do_play(self, step):
        name, taken = step.get("as", "end"), []
        asked = {part: self.filled(step[part]) for part in ("profile", "with", "env", "end") if part in step}
        steps = played(self.filled(step["play"]), self.folder, taken)
        script, last = self.folder / (f"{step['beside']}.script.json" if "beside" in step else "script.json"), Path(asked.get("end", self.folder / f"{name}.json"))
        script.write_text(json.dumps([{"scratch": str(self.folder)}, *steps] if "profile" not in step else steps), encoding="utf-8")
        elsewhere = self.folder / "elsewhere"
        elsewhere.mkdir(exist_ok=True)
        for old in [*(self.folder / f"{each}.json" for each in taken), *([] if "end" in asked else [last])]:
            old.unlink(missing_ok=True)
        config, local = asked.get("profile", [str(elsewhere)] * 2)
        apart = {"APPDATA": config, "XDG_CONFIG_HOME": config, "LOCALAPPDATA": local, "XDG_DATA_HOME": local, "XDG_CACHE_HOME": local}
        window = step.get("window", False)
        environment = {part: value for part, value in {**self.environment, **apart, **asked.get("env", {})}.items() if value is not None and not (window and part == "BATTLEPLAN_HEADLESS_NO_DRAW")}
        words = [str(self.program), *([] if window else ["--headless"]), *([] if window or "profile" in step and "end" not in step else ["--snapshot", str(last)]), *([] if "profile" in step else ["--data", str(Path(self.names["config"]).parent)]),
                 "--script", str(script), "--size", step.get("size", "1280x800"), *(["--scale", POINTS] if step.get("points") else []), *map(str, asked.get("with", []))]
        child = self.start(words, env=environment, cwd=self.folder, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        if "beside" not in step:
            return self.ended_run(child, step, name, taken, last, *child.communicate(timeout=MINUTES * 60))
        lines, wrong = queue.Queue(), []
        readers = [threading.Thread(target=lambda: [lines.put(line) for line in child.stdout] + [lines.put(None)], daemon=True), threading.Thread(target=lambda: [wrong.append(line) for line in child.stderr], daemon=True)]
        for reader in readers:
            reader.start()
        self.beside[step["beside"]] = child, lines, [], (step, name, taken, last), wrong, readers

    def heard(self, name):
        """The next line that a run beside the steps says, or None at its end."""
        _, lines, heard, *_ = self.beside[name]
        try:
            line = lines.get(timeout=MINUTES * 60)
        except queue.Empty:
            raise Wrong(f"{name} says nothing") from None
        if line is not None:
            heard.append(line)
        return line

    def do_hears(self, step):
        name = step["hears"]
        if "error" in step:
            wrong, until = self.beside[name][4], time.monotonic() + self.within
            while not any(line.decode("utf-8", "replace").rstrip().endswith(step["error"]) for line in list(wrong)):
                if time.monotonic() > until:
                    raise Wrong(f"{name} does not say {step['error']}: {b''.join(wrong)[-1000:]}")
                time.sleep(0.05)
            return
        wanted = self.filled(step["line"])
        while (line := self.heard(name)) is not None:
            if line.decode("utf-8", "replace").strip() == wanted:
                return
        raise Wrong(f"{name} ended before it said {wanted}")

    def do_nudge(self, step):
        with contextlib.suppress(OSError):
            child = self.beside[step["nudge"]][0]
            child.stdin.write(b"go\n")
            child.stdin.flush()

    def do_read(self, step):
        import standin

        self.true(step["so"], f"read {step['read']}", it=standin.windows_that_answer(self.beside[step["read"]][0].pid))

    def do_played(self, step):
        child, _, heard, (begun, name, taken, last), wrong, readers = self.beside[step["played"]]
        with contextlib.suppress(OSError):
            child.stdin.close()
        while self.heard(step["played"]) is not None:
            pass
        child.wait(timeout=MINUTES * 60)
        for reader in readers:
            reader.join()
        del self.beside[step["played"]]
        self.ended_run(child, {**begun, "so": step.get("so", [])}, name, taken, last, b"".join(heard), b"".join(wrong))

    def ended_run(self, child, step, name, taken, last, stdout, stderr):
        """Looks at a run that has ended: its exit, what it wrote and what has to be true of it."""
        out, beside = stdout.decode("utf-8", "replace"), stderr.decode("utf-8", "replace")
        if step.get("ends", 0) is not None and (child.returncode == 0) != (step.get("ends", 0) == 0):
            raise Wrong(f"the run ended with {child.returncode}, not {step.get('ends', 0)}: {beside[-2000:]}")
        for snapshot, path in [*((each, self.folder / f"{each}.json") for each in taken), (name, last)]:
            self.names[snapshot] = None
            with contextlib.suppress(FileNotFoundError, json.JSONDecodeError, UnicodeDecodeError):
                self.names[snapshot] = fields(json.loads(path.read_text(encoding="utf-8")))
        said = "\n".join(line for line in beside.splitlines() if line.startswith("battleplan: ") and line not in STAGES)
        measured = next((line for line in reversed(out.splitlines()) if line.startswith("{")), "{}")
        self.true(step.get("so", []), f"play {name}", it=self.names.get(name), exit=child.returncode, out=out, err=beside, said=said, report=fields(json.loads(measured)).steps or Fields())

    @contextlib.contextmanager
    def limited(self, seconds):
        """Ends the table's programs when they have worked for so many seconds of a processor, waiting not counted, and says so with Cut."""
        done = threading.Event()

        def watch():
            while not done.wait(1):
                if self.programs.worked() > seconds:
                    self.over = f"more than {seconds} s of its programs' own work"
                    self.programs.end()
                    return

        watcher = threading.Thread(target=watch, daemon=True)
        if seconds:
            watcher.start()
        try:
            yield
        except Exception:
            if self.over:
                raise Cut(self.over) from None
            raise
        finally:
            done.set()
            if seconds:
                watcher.join()

    def end(self):
        """Releases what the table holds, stops its sessions and ends every program it started: all of them lie in one job. Each of
        these is done whatever became of the others, and Wrong says what failed."""
        wrong = []
        for let_go in [*self.holds.values(), self.stop_sessions, *([self.recorder.close] if self.recorder else []), self.programs.__exit__]:
            try:
                let_go()
            except Exception as trouble:
                wrong.append(f"{type(trouble).__name__}: {trouble}")
        if wrong:
            raise Wrong(f"it doesn't end well: {'; '.join(wrong)}")


def tables(names):
    """Each table by its name."""
    found = {f"{path.parent.parent.name}/{path.stem}": path for path in sorted(SCRIPTS.glob("*/asks/*.json"))}
    for name in names:
        if not any(name in (key, key.split("/")[0]) for key in found):
            raise LookupError(f"blood/e2e has no table {name}")
    return {key: path for key, path in found.items() if not names or key in names or key.split("/")[0] in names}


def recording(name, ending=".battleplan"):
    if ending == ".battleplan" and name in inputs.named()["recording"]:
        return inputs.recording(name)
    if name not in json.loads(MADE.read_text(encoding="utf-8")):
        raise inputs.Refused(f"neither blood/e2e/inputs.toml nor blood/e2e/made.json names {name}")
    path = inputs.home() / "inputs" / "made" / f"{name}{ending}"
    if not path.exists():
        raise inputs.Refused(f"{path} is missing: blood/e2e/made.json says which function of the Rust tests writes it")
    return path


def rusts():
    if (rust := inputs.rust()) is None:
        raise inputs.Refused("the Rust programs are gone with tools/blood/reference.py")
    return rust.program("battleplan", "app")


def noted(text, name, program):
    """The list of tests after the table `name` has passed against `program`: the state of its lines says so."""
    mine, other = (RUST, OURS) if program == "rust" else (OURS, RUST)
    lines = text.splitlines(keepends=True)
    for at, line in enumerate(lines):
        parts = line.rstrip("\n").split(" | ")
        if len(parts) == 5 and parts[3] == name and parts[4] in STATES:
            lines[at] = " | ".join([*parts[:4], BOTH if parts[4] in (other, BOTH) else mine]) + "\n"
    return "".join(lines)


@contextlib.contextmanager
def a_folder(stays=lambda: False):
    """A folder for one table, gone when its programs are, unless `stays` says at the end that somebody wants to look into it."""
    folder = Path(tempfile.mkdtemp(prefix="asks-"))

    def writable(remove, path, _):
        with contextlib.suppress(OSError):
            os.chmod(path, 0o777)
            remove(path)

    try:
        yield folder
    finally:
        tries = 0 if stays() else 40
        while tries and folder.exists():
            shutil.rmtree(folder, onerror=writable)
            tries -= 1
            if folder.exists():
                time.sleep(0.25)


def has_room():
    """Whether this computer is not full: some of its threads have nothing to do, and some memory is free."""
    wanted = min(IDLE_THREADS, os.cpu_count() / 2)
    if os.name != "nt":
        time.sleep(SAMPLED)
        return os.cpu_count() - os.getloadavg()[0] >= wanted
    import machine

    kernel = machine.kernel32()
    idle, total, _ = machine.cpu_load(SAMPLED, kernel, strict=False)
    return os.cpu_count() * idle / max(1, total) >= wanted and machine.free_memory(kernel) >= FREE_MEMORY


def beside(names, run, ticket, count):
    """Runs tables, `count` beside each other, and gives what `run` says of each as it ends. After TURN seconds no other begins, and when
    the last has ended the ticket is given back for a moment, so that whoever wants to time something is let in."""
    waiting = list(names)
    with concurrent.futures.ThreadPoolExecutor(count) as pool:
        while waiting:
            with ticket():
                until, running = time.monotonic() + TURN, set()
                while running or waiting and time.monotonic() < until:
                    if waiting and time.monotonic() < until and len(running) < count:
                        running.add(pool.submit(run, waiting.pop(0)))
                    done, running = concurrent.futures.wait(running, timeout=0.2) if running else (set(), running)
                    for each in done:
                        yield each.result()


def write_defaults(program, environment):
    """Asks a fresh profile what it holds, and which placement each view starts with. The Rust program answers this once, for both."""
    with a_folder() as folder:
        table = Table({"steps": []}, program, folder, environment(folder), None, {"exitCodes": {}})
        try:
            offered = [table.call(words)[1] for words in (["session", "start", "defaults"], ["app", "page", "--views", "--session", "defaults"])][1]["result"]["views"]
            page = lambda event: {"app": {"Pages": event}}
            table.do_play({"play": [2, {"snapshot": "fresh"}, page("AddPage"), page("Back"), page("Edit"), page("Picker"),
                                    *(page({"Add": dict(zip(("kind", "view"), view["view"].split("/")))}) for view in offered), page("Back"), page("Done"), 3]})
        finally:
            table.end()
        fresh, placed = table.names["fresh"].documents, table.names["end"].documents.layouts.pages[-1].layouts[0].placements
    found = {f"{placement.view.kind}/{placement.view.view}": {name: value for name, value in placement.items() if name not in ("id", "cell")} for placement in placed}
    if missing := [view["view"] for view in offered if view["view"] not in found]:
        raise Wrong(f"the page did not take {missing}")
    sizes = {f"{placement.view.kind}/{placement.view.view}": [placement.cell.w, placement.cell.h] for placement in placed}
    categories = {}
    for view in offered:
        categories.setdefault(view["category"], []).append(view["view"])
    DEFAULTS.write_text(json.dumps({"settings": fresh.settings, "layouts": fresh.layouts, "notes": fresh.notes, "categories": categories, "titles": {view["view"]: view["title"] for view in offered}, "placements": found, "sizes": sizes}, indent=1, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    print(f"{DEFAULTS}: {len(found)} views in {len(categories)} categories")


def private_environment(folder, program):
    """Run-owned folders and environment so shader caches and standalone commands never touch the user's machine."""
    base = inputs.private(folder / "private")
    stub_game, stub_user = folder / "private" / "game", folder / "private" / "user"
    stub_game.mkdir(parents=True, exist_ok=True)
    stub_user.mkdir(parents=True, exist_ok=True)
    for exe in ("hoi4.exe", "hoi4"):
        (stub_game / exe).touch()
    content_dir = folder / "private" / "roaming" / APP
    content_dir.mkdir(parents=True, exist_ok=True)
    content_file = content_dir / "content.json"
    if not content_file.exists():
        content_file.write_text(json.dumps({"game_dir": str(stub_game), "user_dir": str(stub_user)}), encoding="utf-8")
    return {**base, "BATTLEPLAN_AGENT_DIR": str(folder / "agent"),
            "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent),
            "BATTLEPLAN_TEST_SHADER_CACHE": str(folder / "battleplan-test-shaders")}


def main(argv):
    import blood

    parser = argparse.ArgumentParser(prog="python tools/blood.py asks", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="NAME[/CASE]")
    parser.add_argument("--program", default="blood", help="blood, rust, or the path of a battleplan program")
    parser.add_argument("--list", action="store_true")
    parser.add_argument("--defaults", action="store_true", help="write blood/e2e/defaults.json anew, with --program rust")
    parser.add_argument("--freeze", action="store_true", help="write what the steps called \"kept\" compare with, with --program rust")
    parser.add_argument("--at-once", type=int, default=1, metavar="N", help="run so many tables that draw nothing beside each other")
    parser.add_argument("--work", type=int, metavar="SECONDS", help=f"end a table when its programs have worked for so long themselves: {WORK} unless said, 0 for no limit, and none with --freeze")
    parser.add_argument("--keep", action="store_true", help="leave the folder of a table that fails, with every value it held in names.json, and say where it is")
    asked = parser.parse_args(argv)
    if (asked.defaults or asked.freeze) and asked.program != inputs.keeper():
        raise inputs.Refused(f"What the tables start from and compare with comes from --program {inputs.keeper()}")
    chosen_tables = tables(asked.names)
    if asked.list:
        for name, path in chosen_tables.items():
            script = json.loads(path.read_text(encoding="utf-8"))
            print(f"{name}: {script['about']}", *(f"    {test}" for test in script["from"]), sep="\n")
        return 0
    program = {"rust": rusts, "blood": lambda: blood.TREE / "build" / "release" / f"battleplan{inputs.EXE}"}.get(asked.program, lambda: Path(asked.program).resolve())()
    if not program.is_file():
        raise inputs.Refused(f"{program} is missing")
    around = lambda folder: private_environment(folder, program)
    if asked.defaults:
        write_defaults(program, around)
        return 0
    here, left_out, scripts = "windows" if os.name == "nt" else "linux", [], {}
    for name, path in chosen_tables.items():
        script = json.loads(path.read_text(encoding="utf-8"))
        if script.get("only", here) != here or script.get("ours") and asked.program == "rust" or any(variable not in os.environ for variable in (script.get("given") or {}).values()):
            left_out.append(name)
        else:
            scripts[name] = script

    def run(name):
        """Runs one table; gives its name, the seconds it took and what is wrong with it, or None."""
        table, trouble, began = None, None, time.monotonic()
        with a_folder(lambda: asked.keep and trouble) as folder:
            try:
                table = Table(scripts[name], program, folder, around(folder), recording, place=name.split("/")[0], freezing=asked.freeze, patience=1 if has_room() else FULL)
                with table.limited(WORK * (not asked.freeze) if asked.work is None else asked.work):
                    table.run(scripts[name]["steps"])
            except Cut as limit:
                trouble = limit
            except (Wrong, inputs.Refused) as wrong:
                trouble = f"step {wrong}"
            except Exception as wrong:
                trouble = f"{type(wrong).__name__}: {wrong}"
            finally:
                if table:
                    try:
                        table.end()
                    except Wrong as left:
                        trouble = f"{trouble}\n    and {left}" if trouble else left
                    if trouble and asked.keep:
                        given = {part: held for part, held in table.names.items() if part not in FUNCTIONS and part != "__builtins__"}
                        (folder / "names.json").write_text(json.dumps(given, indent=1, ensure_ascii=False, default=str), encoding="utf-8")
            return name, time.monotonic() - began, trouble, folder if trouble and asked.keep else None

    drawn = [name for name, script in scripts.items() if script.get("drawn")]
    failed, cut = [], []
    for names, kind in ([name for name in scripts if name not in drawn], "light"), *(([name], "card") for name in drawn):
        for name, seconds, trouble, folder in beside(names, run, lambda: blood.ticket([kind], f"asks {', '.join(names[:3])}"), asked.at_once if kind == "light" else 1):
            waits = isinstance(trouble, Cut) and asked.program == "rust"
            print(f"{'cut ' if waits else 'FAIL' if trouble else 'pass'} {name} ({seconds:.0f} s)" + (f": {trouble}" if trouble else "") + (f"\n    its folder is {folder}" if folder else ""), flush=True)
            (cut if waits else failed if trouble else []).append(name)
            if not trouble and asked.program in ("rust", "blood"):
                LIST.write_text(noted(LIST.read_text(encoding="utf-8"), name, asked.program), encoding="utf-8", newline="\n")
    print(f"{len(scripts) - len(failed) - len(cut)} pass, {len(failed)} fail" + (f", {len(cut)} cut" if cut else "") + (f", not for {here}: {', '.join(left_out)}" if left_out else ""))
    return 1 if failed else 0


if __name__ == "__main__":
    from tickets import Refused

    try:
        sys.exit(main(sys.argv[1:]))
    except (Refused, LookupError, RuntimeError) as refusal:
        sys.exit(f"asks: {refusal}")
