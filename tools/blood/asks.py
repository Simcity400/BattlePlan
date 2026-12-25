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
list puts the elements of LIST there. `fails *` takes any refusal that the schema lists.

Names in every expression: `run` the folder of this run, `repository` that of the repository, `windows` whether this is Windows, the
recordings by their names (each is a fresh copy in `run`), and

    one(LIST, FIELD=VALUE)  the first element with that field     has(LIST, FIELD=VALUE)  whether there is one
    exists(PATH)  text(PATH)  raw(PATH)  modified(PATH)  read_json(PATH)  listing(FOLDER)  below(FOLDER)  size_of(PICTURE)  native(PATH)
    same_path(A, B)  found(PATTERN, TEXT)  parsed(TEXT)  printed(VALUE)  compact(VALUE)      JSON from a text, indented, on one line

A field that is named like something every Python dict or the language has, `class`, `items`, `values`, is written it["values"].

The other steps:

    {"each": [WORDS, ...], "so": [...]}               every one of these commands with the same expectations
    {"for": NAME, "in": [...], "do": [STEPS]}         the steps once for every value; "in" may be one $(EXPRESSION)
    {"check": [...]}                                  expressions only
    {"write": PATH, "text" | "json" | "hex": ...}     {"copy": [FROM, TO]}  {"folder": PATH}  {"delete": PATH}
    {"patch": PATH, "at": N, "hex": ...}              bytes in a file replaced; {"cut": PATH, "to": N} makes it shorter
    {"hold": PATH, "share": "read" | "none"}          another program has the file open; {"release": PATH}
    {"begin": WORDS, "as": NAME}                      a command that goes on beside the next steps
    {"ended": NAME, "so": [...]}                      waits for its answer
    {"until": WORDS, "so": [...]}                     asks again until all is true, at most 300 times
    {"crash": PID}                                    ends a program without a word
    {"serve": NAME, "words": [...]}                   starts `mcp` with these words
    {"tell": NAME, "message": {...} | "line": TEXT | "hex": ...}
                                                      a request gets the version and the capabilities every request carries, but for
                                                      "bare": true; "answered": false says that no answer is due
    {"answer": NAME, "so": [...]}                     the next message: `it` is the whole message, `told` the envelope of a tool's answer
    {"close": NAME}                                   ends its input; the program has to end well
    {"play": [STEPS], "with": [...], "size": "1280x800", "as": NAME, "ends": 0, "so": [...]}
                                                      a run without a window with --script. {"snapshot": NAME} and {"shot": NAME} take a bare
                                                      name; a snapshot is NAME in later expressions, a picture NAME.png in `run`. The
                                                      last snapshot is `it` and the value named by "as"

"recordings" names either a recording of blood/parity/inputs.toml or one of blood/e2e/made.json, which the Rust side writes with the
tests' own functions. "drawn": true draws; without it a session keeps its state and draws nothing, as in the Rust tests. "only":
"windows" or "linux" leaves the table out elsewhere.
"""
import argparse
import ast
import contextlib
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

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT / "tools"), str(ROOT / "tools" / "blood")]

SCRIPTS = ROOT / "blood" / "e2e"
MADE = SCRIPTS / "made.json"
TRIES = 300
ANSWERS_WITHIN = 60
MINUTES = 15
CARRIED = {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientCapabilities": {}}
KEPT = re.compile(r"^([a-z_]\w*) = (?!=)(.+)$", re.S)
SPREAD = re.compile(r"\$\*\((.+)\)")
PLACE = re.compile(r"\$\(((?:[^()]|\((?:[^()]|\([^()]*\))*\))*)\)")
ACTIONS = {"each": {"so"}, "for": {"in", "do"}, "check": set(), "write": {"text", "json", "hex"}, "copy": set(), "folder": set(), "delete": set(),
           "patch": {"at", "hex"}, "cut": {"to"}, "hold": {"share"}, "release": set(), "begin": {"as"}, "ended": {"so"}, "until": {"so"},
           "crash": set(), "serve": {"words"}, "tell": {"message", "line", "hex", "bare", "answered"}, "answer": {"so"}, "close": set(),
           "play": {"with", "size", "as", "ends", "so"}}
HEAD = {"about", "from", "recordings", "session", "drawn", "only", "steps"}


class Wrong(Exception):
    """What the program answered is not what the table says."""


class Fields(dict):
    """A JSON object whose fields are attributes; one that is missing is None."""

    def __getattr__(self, name):
        return self.get(name)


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


def size_of(path):
    head = Path(path).read_bytes()[:24]
    if head[:8] != b"\x89PNG\r\n\x1a\n":
        raise Wrong(f"{path} is no PNG picture")
    return list(struct.unpack(">II", head[16:24]))


FUNCTIONS = {"one": one, "has": lambda elements, **wanted: bool(chosen(elements, wanted)), "size_of": size_of,
             "exists": lambda path: Path(path).exists(), "text": lambda path: Path(path).read_text(encoding="utf-8"),
             "raw": lambda path: Path(path).read_bytes(), "modified": lambda path: Path(path).stat().st_mtime_ns, "read_json": lambda path: fields(json.loads(Path(path).read_text(encoding="utf-8"))),
             "parsed": lambda said: fields(json.loads(said)), "printed": lambda value: json.dumps(value, indent=2, ensure_ascii=False),
             "compact": lambda value: json.dumps(value, separators=(",", ":"), ensure_ascii=False), "native": lambda path: str(Path(path)),
             "below": lambda path: sorted(part.relative_to(path).as_posix() for part in Path(path).rglob("*") if part.is_file()), "listing": lambda path: sorted(part.name for part in Path(path).iterdir()),
             "same_path": lambda a, b: a is not None and b is not None and os.path.normcase(os.path.abspath(a)) == os.path.normcase(os.path.abspath(b)),
             "found": lambda pattern, said: re.search(pattern, said or "") is not None,
             **{part.__name__: part for part in (abs, all, any, bool, float, int, len, list, max, min, range, round, set, sorted, str, sum, zip, enumerate)}}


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


def expressions(lines):
    """The expressions among a step's lines, without `fails CODE` and the names they are kept under."""
    return [KEPT.match(line)[2] if KEPT.match(line) else line for line in lines if not line.startswith("fails ")]


def texts(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for part in value.values():
            yield from texts(part)
    elif isinstance(value, list):
        for part in value:
            yield from texts(part)


def faults(script, schema):
    """What is wrong with a table that can be told without running it: a step nobody knows, an expression that can't be read, a command,
    an argument or a refusal that the schema doesn't have."""
    found = [f"it has {name}, which means nothing" for name in script.keys() - HEAD]
    found += [f"it lacks {name}" for name in ("about", "from", "steps") if name not in script]

    def look(at, lines, commands):
        for line in expressions(lines):
            readable(at, line)
        refused = next((line[6:].strip() for line in lines if line.startswith("fails ")), None)
        for words in commands:
            trouble = wrong_words(words, schema)
            if trouble and not (refused or "").startswith(("args.", "command.")):
                found.append(f"{at}: {trouble}")
            command = command_of(words, schema)
            if refused not in (None, "*") and command and refused not in {error["code"] for error in command["errors"]} and not refused.startswith(("args.", "command.", "schema.")) and "$(" not in refused:
                found.append(f"{at}: the schema gives {command['name']} no refusal {refused}")

    def readable(at, line):
        try:
            ast.parse(line.strip(), mode="eval")
        except SyntaxError as trouble:
            found.append(f"{at}: `{line}` can't be read: {trouble.msg}")

    def step(at, asked):
        for said in texts(asked):
            for place in PLACE.finditer(said):
                readable(at, place[1])
        if isinstance(asked, list):
            if not asked or not isinstance(asked[0], list):
                return found.append(f"{at}: a command is a list of words and then what has to be true of its answer")
            return look(at, asked[1:], [asked[0]])
        kind = next((name for name in ACTIONS if name in asked), None)
        if kind is None or asked.keys() - ACTIONS[kind] - {kind}:
            return found.append(f"{at}: {sorted(asked)} is no step")
        lines = asked["check"] if kind == "check" else asked.get("so", [])
        look(at, lines, asked["each"] if kind == "each" else [asked[kind]] if kind in ("begin", "until") else [])
        if kind == "for":
            for inner, part in enumerate(asked["do"], 1):
                step(f"{at}.{inner}", part)

    for at, asked in enumerate(script.get("steps", ()), 1):
        step(f"step {at}", asked)
    return found


class Server:
    """`battleplan-cli mcp`, one message a line."""

    def __init__(self, command, environment):
        self.child = subprocess.Popen(command, env=environment, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.lines, self.number = queue.Queue(), 0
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
            line = self.lines.get(timeout=ANSWERS_WITHIN)
        except queue.Empty:
            raise Wrong(f"mcp gave no answer within {ANSWERS_WITHIN} s") from None
        if line is None:
            raise Wrong(f"mcp ended with {self.child.wait()} before it answered")
        return fields(json.loads(line))

    def close(self):
        self.child.stdin.close()
        if status := self.child.wait(timeout=ANSWERS_WITHIN):
            raise Wrong(f"mcp ended with {status}, not 0, when its input ended")


def held(path, share):
    """The file, open as another program has it: `read` lets others read it, `none` nobody."""
    if os.name != "nt":
        raise Wrong("only Windows keeps a file from others while a program has it open: say \"only\": \"windows\"")
    import ctypes

    create = ctypes.windll.kernel32.CreateFileW
    create.restype, create.argtypes = ctypes.c_void_p, [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p]
    handle = create(str(path), 0x80000000, 1 if share == "read" else 0, None, 3, 0, None)
    if handle in (None, ctypes.c_void_p(-1).value):
        raise Wrong(f"{path} could not be opened")
    return lambda: ctypes.windll.kernel32.CloseHandle(ctypes.c_void_p(handle))


class Table:
    """One table in a folder of its own."""

    def __init__(self, script, program, folder, environment, recording, schema=None):
        self.script, self.program, self.folder = script, program, folder
        self.environment = {**environment, "BATTLEPLAN_BUNDLED_FONTS": "1", **({} if script.get("drawn") else {"BATTLEPLAN_HEADLESS_NO_DRAW": "1"})}
        self.names = {"run": str(folder), "repository": str(ROOT), "windows": os.name == "nt"}
        self.servers, self.begun, self.holds = {}, {}, {}
        for name, made in (script.get("recordings") or {}).items():
            self.names[name] = str(folder / f"{name}.battleplan")
            shutil.copyfile(recording(made), self.names[name])
            os.chmod(self.names[name], 0o666)
        self.schema = schema or self.call(["schema"])[1]["result"]
        self.exits = {said.split(":")[0]: int(code) for code, said in self.schema["exitCodes"].items()}

    def value(self, expression, **more):
        return eval(compile(ast.parse(expression.strip(), mode="eval"), "<table>", "eval"), {"__builtins__": {}, **FUNCTIONS, **self.names, **more})

    def filled(self, given):
        if isinstance(given, dict):
            return {self.filled(name): self.filled(part) for name, part in given.items()}
        if isinstance(given, list):
            return [each for part in given for each in (self.value(SPREAD.fullmatch(part)[1]) if isinstance(part, str) and SPREAD.fullmatch(part) else [self.filled(part)])]
        if not isinstance(given, str):
            return given
        if (whole := PLACE.fullmatch(given)) is not None:
            return self.value(whole[1])
        return PLACE.sub(lambda place: str(self.value(place[1])), given)

    def words(self, given):
        filled = [str(word) for word in self.filled(given)]
        session = self.script.get("session")
        return [*filled, "--session", session] if session and filled[0] == "app" and "--session" not in filled else filled

    def command(self, words):
        return [str(self.program), *words]

    def shim(self):
        return {**self.environment, "BATTLEPLAN_CLI_SHIM": "1"}

    def call(self, words):
        done = subprocess.run(self.command(words), env=self.shim(), cwd=self.folder, capture_output=True, stdin=subprocess.DEVNULL, timeout=MINUTES * 60)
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
        for line in lines:
            if line.startswith("fails "):
                continue
            kept = KEPT.match(line)
            try:
                value = self.value(kept[2] if kept else line, **more)
            except Wrong as trouble:
                raise Wrong(f"{about}: {line}: {trouble}") from None
            except Exception as trouble:
                raise Wrong(f"{about}: {line}: {type(trouble).__name__}: {trouble}; it is {json.dumps(more.get('it'), ensure_ascii=False)[:1500]}") from None
            if kept:
                self.names[kept[1]] = value
            elif not value:
                raise Wrong(f"{about}: not so: {line}\n    it is {json.dumps(more.get('it'), ensure_ascii=False)[:3000]}")

    def run(self, steps):
        for at, step in enumerate(steps, 1):
            try:
                self.step(step)
            except Wrong as trouble:
                raise Wrong(f"{at}. {trouble}") from None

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

    def do_hold(self, step):
        path = self.filled(step["hold"])
        self.holds[path] = held(path, step["share"])

    def do_release(self, step):
        self.holds.pop(self.filled(step["release"]))()

    def do_begin(self, step):
        words = self.words(step["begin"])
        self.begun[step["as"]] = words, subprocess.Popen(self.command(words), env=self.shim(), cwd=self.folder, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    def do_ended(self, step):
        words, child = self.begun.pop(step["ended"])
        stdout, stderr = child.communicate(timeout=MINUTES * 60)
        self.expect(step.get("so", []), words, self.answer(words, child.returncode, stdout, stderr))

    def do_until(self, step):
        for left in reversed(range(TRIES)):
            words = self.words(step["until"])
            try:
                return self.expect(step["so"], words, self.call(words))
            except Wrong:
                if not left:
                    raise

    def do_crash(self, step):
        pid = int(self.filled(step["crash"]))
        os.kill(pid, 1 if os.name == "nt" else 9)

    def do_serve(self, step):
        self.servers[step["serve"]] = Server(self.command(["mcp", *self.filled(step.get("words", []))]), self.shim())

    def do_tell(self, step):
        server = self.servers[step["tell"]]
        if "message" in step:
            server.message(self.filled(step["message"]), step.get("bare", False))
        else:
            server.tell(bytes.fromhex(step["hex"]) if "hex" in step else self.filled(step["line"]).encode())

    def do_answer(self, step):
        message = self.servers[step["answer"]].next()
        content = ((message.result or Fields()).content or [None])[0]
        told = fields(json.loads(content["text"])) if content else None
        if told is not None and told.ok is not None:
            self.declared(told)
        self.true(step["so"], "mcp", it=message, told=told)

    def do_close(self, step):
        self.servers.pop(step["close"]).close()

    def do_play(self, step):
        name = step.get("as", "end")
        steps, shots = [], []
        for part in self.filled(step["play"]):
            taken = part.get("snapshot") if isinstance(part, dict) else None
            if taken:
                shots.append(taken)
                part = {"snapshot": str(self.folder / f"{taken}.json")}
            elif isinstance(part, dict) and "shot" in part:
                part = {"shot": str(self.folder / f"{part['shot']}.png")}
            steps.append(part)
        script, last = self.folder / "script.json", self.folder / f"{name}.json"
        script.write_text(json.dumps([{"scratch": str(self.folder)}, *steps]), encoding="utf-8")
        elsewhere = self.folder / "elsewhere"
        elsewhere.mkdir(exist_ok=True)
        apart = {part: str(elsewhere) for part in ("LOCALAPPDATA", "APPDATA", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME")}
        environment = {part: value for part, value in {**self.environment, **apart}.items() if part != "BATTLEPLAN_FORM_CACHE"}
        words = ["--headless", "--data", str(self.folder / "data"), "--script", str(script), "--snapshot", str(last), "--size", step.get("size", "1280x800"), *map(str, self.filled(step.get("with", [])))]
        done = subprocess.run([str(self.program), *words], env=environment, cwd=self.folder, capture_output=True, stdin=subprocess.DEVNULL, timeout=MINUTES * 60)
        said, beside = done.stdout.decode("utf-8", "replace"), done.stderr.decode("utf-8", "replace")
        if (done.returncode == 0) != (step.get("ends", 0) == 0):
            raise Wrong(f"the run without a window ended with {done.returncode}, not {step.get('ends', 0)}: {beside[-2000:]}")
        for taken in [*shots, *([name] if last.is_file() else [])]:
            self.names[taken] = fields(json.loads((self.folder / f"{taken}.json").read_text(encoding="utf-8")))
        self.true(step.get("so", []), f"play {name}", it=self.names.get(name), exit=done.returncode, out=said, err=beside)

    def end(self):
        for release in self.holds.values():
            release()
        for server in self.servers.values():
            server.child.kill()
        for _, child in self.begun.values():
            child.kill()
        with contextlib.suppress(subprocess.TimeoutExpired):
            subprocess.run(self.command(["session", "stop", "--all"]), env=self.shim(), capture_output=True, stdin=subprocess.DEVNULL, timeout=ANSWERS_WITHIN)


def tables(names):
    """Each table by its name."""
    found = {f"{path.parent.parent.name}/{path.stem}": path for path in sorted(SCRIPTS.glob("*/asks/*.json"))}
    for name in names:
        if not any(name in (key, key.split("/")[0]) for key in found):
            raise LookupError(f"blood/e2e has no table {name}")
    return {key: path for key, path in found.items() if not names or key in names or key.split("/")[0] in names}


def recording(name):
    import reference

    if name in reference.named()["recording"]:
        return reference.recording(name)
    if name not in json.loads(MADE.read_text(encoding="utf-8")):
        raise reference.Refused(f"neither blood/parity/inputs.toml nor blood/e2e/made.json names a recording {name}")
    path = reference.home() / "inputs" / "made" / f"{name}.battleplan"
    if not path.is_file():
        raise reference.Refused(f"{path} is missing: blood/e2e/made.json says which function of the Rust tests writes it")
    return path


def main(argv):
    import blood
    import reference

    parser = argparse.ArgumentParser(prog="python tools/blood.py asks", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("names", nargs="*", metavar="NAME[/CASE]")
    parser.add_argument("--program", default="blood", help="blood, rust, or the path of a battleplan program")
    parser.add_argument("--list", action="store_true")
    asked = parser.parse_args(argv)
    chosen_tables = tables(asked.names)
    if asked.list:
        for name, path in chosen_tables.items():
            script = json.loads(path.read_text(encoding="utf-8"))
            print(f"{name}: {script['about']}", *(f"    {test}" for test in script["from"]), sep="\n")
        return 0
    program = {"rust": lambda: reference.program("battleplan", "app"), "blood": lambda: blood.TREE / "build" / "release" / f"battleplan{reference.EXE}"}.get(asked.program, lambda: Path(asked.program).resolve())()
    if not program.is_file():
        raise reference.Refused(f"{program} is missing")
    here, failed, left_out = "windows" if os.name == "nt" else "linux", [], []
    for name, path in chosen_tables.items():
        script = json.loads(path.read_text(encoding="utf-8"))
        if script.get("only", here) != here:
            left_out.append(name)
            continue
        with blood.ticket(["card"] if script.get("drawn") else ["light"], f"asks {name}"), tempfile.TemporaryDirectory(prefix="asks-", ignore_cleanup_errors=True) as folder:
            environment = {**reference.private(Path(folder) / "private"), "BATTLEPLAN_AGENT_DIR": str(Path(folder) / "agent"),
                           "BATTLEPLAN_SHADER_COMPILER_DIR": str(program.parent), "BATTLEPLAN_TEST_SHADER_CACHE": str(Path(tempfile.gettempdir()) / "battleplan-test-shaders")}
            table = None
            try:
                table = Table(script, program, Path(folder), environment, recording)
                table.run(script["steps"])
                print(f"pass {name}", flush=True)
            except (Wrong, reference.Refused, subprocess.TimeoutExpired) as trouble:
                failed.append(name)
                print(f"FAIL {name}: step {trouble}", flush=True)
            finally:
                if table:
                    table.end()
    print(f"{len(chosen_tables) - len(failed) - len(left_out)} pass, {len(failed)} fail" + (f", not for {here}: {', '.join(left_out)}" if left_out else ""))
    return 1 if failed else 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except (LookupError, RuntimeError) as refusal:
        sys.exit(f"asks: {refusal}")
