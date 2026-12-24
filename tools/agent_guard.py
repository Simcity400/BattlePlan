"""Refuse shell commands that hurt this machine or the user (Python 3.11+).

usage: python tools/agent_guard.py -- COMMAND...   print each refusal; exit 2 when there is one
       python tools/agent_guard.py --hook          read a Claude Code PreToolUse event on stdin

Each rule names what it refuses and what to do instead. Claude Code runs `--hook` before every
Bash and PowerShell call (.claude/settings.json); any other harness can run the first form.

A command is read as a shell reads it, so a rule sees only programs that would run: text in quotes, heredocs, commit
messages and comments is never a command, and a redirection is never an argument.

`--hook` also gives a background run of a tool that waits its turn the longest time limit there is.
"""
from dataclasses import dataclass, field
import json
import re
import sys

REDIRECT = re.compile(r"&>>?|\d*(?:<<<|<<-?|>>|>\||>&|<&|<>|>|<)")
ASSIGNMENT = re.compile(r"(?:\$(?:\w+:)?)?\w+\+?=.*", re.DOTALL)
RUNNERS = {"command", "env", "exec", "nice", "nohup", "setsid", "sudo", "time", "timeout", "winpty", "xargs"}
RUNNER_OPTION = re.compile(r"-.*|[\d.]+[smhd]?|\w+=.*", re.DOTALL)
KEYWORDS = {"if", "then", "else", "elif", "do", "while", "until", "!", "&", "."}
SHELLS = {"bash", "sh", "zsh", "cmd", "powershell", "pwsh", "eval", "iex", "invoke-expression"}
OPENERS = {"explorer", "ii", "invoke-item", "saps", "start", "start-process", "steam"}
USER_DATA = re.compile(r"(?:LOCALAPPDATA[%}]?|AppData[\\/]+Local)[\\/]+BattlePlan(?:[\\/]|$)", re.IGNORECASE)
WRITERS = {"rm", "rmdir", "del", "erase", "rd", "remove-item", "ri", "clear-content", "set-content", "add-content",
           "out-file", "new-item", "move-item", "mv", "rename-item", "cp", "copy", "copy-item", "robocopy", "xcopy", "tee"}
COPIERS = {"cp", "copy", "copy-item", "robocopy", "xcopy"}
CARGO_VALUES = {"-p", "--package", "-F", "--features", "--target", "--profile", "--cargo-profile", "--manifest-path", "--color", "-Z",
                "--config", "--exclude", "--partition", "--test", "--bin", "--example", "--bench", "--size", "--out"}
EVERY_TEST = {"_", ":", "::", "test", "tests", "tests::"}
RECORD_VALUES = {"--out", "--cache-dir", "--user-dir", "--alloc-fault"}
QUEUED = {"cargo.py", "boat.py", "blood.py", "ci.py"}
LONGEST = 7_200_000
GAME = re.compile(r"(?:.*[\\/])?hoi4(?:\.exe)?|steam://.*394360|394360", re.IGNORECASE)
WHOLE_DRIVE = re.compile(r"/|/[a-z]/?|[A-Za-z]:[\\/]?")


@dataclass
class Command:
    """One program with its arguments, as the shell would start it."""
    words: list = field(default_factory=list)
    writes: list = field(default_factory=list)
    fed: str = ""
    wrappers: list = field(default_factory=list)
    beside: str = ""


class Reader:
    """Splits a Bash or PowerShell text into the commands it would run, those in $(...), <(...) and groups included."""

    def __init__(self, text, powershell=False):
        self.text, self.powershell, self.at, self.found, self.bodies = text, powershell, 0, [], []

    def commands(self, inside=False):
        """Reads to the end, or to the parenthesis that closes a substitution."""
        command, depth = Command(), 0
        while self.at < len(self.text):
            char = self.text[self.at]
            if char == "\n" or char in ";|":
                command = self.finish(command)
                self.at += 1
                if char == "\n":
                    self.skip_bodies()
            elif char == "&" and not REDIRECT.match(self.text, self.at):
                command = self.finish(command)
                self.at += 1
            elif char in "()":
                command = self.finish(command)
                self.at += 1
                depth += 1 if char == "(" else -1
                if inside and depth < 0:
                    return
            elif char in "{}" and self.text[self.at:self.at + 2] != "{}":
                command = self.finish(command)
                self.at += 1
            elif char.isspace():
                self.at += 1
            elif char == "#":
                end = self.text.find("\n", self.at)
                self.at = len(self.text) if end < 0 else end
            elif (redirect := REDIRECT.match(self.text, self.at)) and self.text[redirect.end():redirect.end() + 1] != "(":
                self.redirect(redirect, command)
            else:
                command.words.append(self.word())
        self.finish(command)

    def finish(self, command):
        if command.words or command.writes:
            self.found.append(command)
        return Command()

    def redirect(self, redirect, command):
        self.at = redirect.end()
        while self.text[self.at:self.at + 1] in (" ", "\t"):
            self.at += 1
        target = self.word() if self.text[self.at:self.at + 1] not in ("", "\n") else ""
        operator = redirect[0].lstrip("0123456789")
        if operator in ("<<", "<<-"):
            self.bodies.append((target, command))
        elif ">" in operator and not target.isdigit():
            command.writes.append(target)

    def skip_bodies(self):
        for end, command in self.bodies:
            close = re.compile(rf"^[ \t]*{re.escape(end)}[ \t]*\r?$", re.MULTILINE).search(self.text, self.at)
            command.fed = self.text[self.at:close.start() if close else len(self.text)]
            self.at = min(close.end() + 1, len(self.text)) if close else len(self.text)
        self.bodies = []

    def word(self):
        start, parts = self.at, []
        while self.at < len(self.text):
            char, pair = self.text[self.at], self.text[self.at:self.at + 2]
            if pair in ("@'", '@"') and re.match(r"@['\"][ \t]*\r?\n", self.text[self.at:]):
                close = self.text.find("\n" + pair[::-1], self.at)
                parts.append(self.text[self.at + 2:close if close >= 0 else len(self.text)])
                self.at = close + 3 if close >= 0 else len(self.text)
            elif char == "'":
                close = self.text.find("'", self.at + 1)
                parts.append(self.text[self.at + 1:close if close >= 0 else len(self.text)])
                self.at = close + 1 if close >= 0 else len(self.text)
            elif char == '"':
                self.at += 1
                parts.append(self.quoted())
            elif pair in ("$(", "<(", ">(") or (char == "`" and not self.powershell):
                parts.append(self.substitution())
            elif pair == "${":
                close = self.text.find("}", self.at)
                parts.append(self.text[self.at:close + 1 if close >= 0 else len(self.text)])
                self.at = close + 1 if close >= 0 else len(self.text)
            elif char == ("`" if self.powershell else "\\") and (pair[1:] == "\n" or not (pair[1:].isalnum() or pair[1:] in ("", ".", "_", "-", "%"))):
                parts.append(pair[1:].strip("\n"))
                self.at += 2
            elif char.isspace() or char in ";|&()<>" or (char == "}" and self.at > start):
                break
            else:
                parts.append(char)
                self.at += 1
        if self.at == start:
            self.at += 1
        return "".join(parts)

    def quoted(self):
        parts, escape = [], "`" if self.powershell else "\\"
        while self.at < len(self.text) and self.text[self.at] != '"':
            pair = self.text[self.at:self.at + 2]
            if pair[0] == escape and pair[1:] in ('"', "$", "`", "\\", "\n"):
                parts.append(pair[1:])
                self.at += 2
            elif pair == "$(" or (pair[0] == "`" and not self.powershell):
                parts.append(self.substitution())
            else:
                parts.append(pair[0])
                self.at += 1
        self.at += 1
        return "".join(parts)

    def substitution(self):
        """Reads what runs inside $(...), <(...) or backquotes; the word itself only keeps a sign for it."""
        opening, before = self.text[self.at:self.at + 2], len(self.found)
        if opening[0] == "`":
            close = self.text.find("`", self.at + 1)
            inner = Reader(self.text[self.at + 1:close if close >= 0 else len(self.text)])
            inner.commands()
            self.found += inner.found
            self.at = close + 1 if close >= 0 else len(self.text)
        else:
            self.at += 2
            self.commands(inside=True)
        for command in self.found[before:]:
            command.beside = command.beside or opening
        return "$()"


def program(word):
    return re.split(r"[\\/]", word)[-1].lower().removesuffix(".exe")


def read(text, powershell=False):
    reader = Reader(text, powershell)
    reader.commands()
    return [started for command in reader.found for started in unwrap(command, powershell)]


def python_script(words):
    """The script Python runs, with its arguments; nothing for -c, -m or standard input."""
    while words and words[0].startswith("-"):
        if words[0] in ("-", "-c", "-m"):
            return []
        words = words[2:] if words[0] in ("-X", "-W") else words[1:]
    return words


def unwrap(command, powershell):
    """The command behind its assignments, `timeout` and the like, `python`, a shell's -c and this project's queue."""
    words, wrappers = list(command.words), list(command.wrappers)
    while words:
        name = program(words[0])
        if words[0].startswith("$") and words[1:2] == ["="]:
            words[:2 if len(words) > 3 else 3] = [words[0] + "="]
        if words[0].lower() in KEYWORDS or ASSIGNMENT.fullmatch(words[0]):
            wrappers.append(words.pop(0))
        elif name == "command" and words[1:2] in (["-v"], ["-V"]):
            return []
        elif name in RUNNERS and len(words) > 1:
            wrappers.append(name)
            words = words[1:]
            while words and RUNNER_OPTION.fullmatch(words[0]):
                wrappers.append(words.pop(0))
        elif name in ("python", "python3", "py") and (script := python_script(words[1:])):
            words = script
        elif (name in ("dev.py", "blood.py") and words[1:2] in (["run"], ["ticket"]) or name == "check-clippy.py") and "--" in words:
            split = words.index("--")
            wrappers.append(" ".join([name, *words[1:split]]))
            words = words[split + 1:]
        elif name in SHELLS:
            flag = next((at for at, word in enumerate(words) if re.fullmatch(r"-[il]*c|-co\w*|//?[ck]", word, re.IGNORECASE)), 0)
            script = next((at for at, word in enumerate(words) if word.lower() == "-file"), 0)
            if script:
                words = words[script + 1:]
                continue
            text = " ".join(words[flag + 1:]) if flag or name in ("eval", "iex", "invoke-expression") else command.fed
            inner = read(text, powershell or name in ("powershell", "pwsh")) if text else []
            for found in inner:
                found.wrappers = wrappers + found.wrappers
            return inner or [Command(words, command.writes, command.fed, wrappers, command.beside)]
        else:
            break
    return [Command(words, command.writes, command.fed, wrappers, command.beside)]


def cargo(words):
    """(program, subcommand, arguments) of a cargo call, through the bare program or one of the project's tools."""
    name, rest = program(words[0]), words[1:]
    if name == "boat.py":
        return (name, rest[0], rest[1:]) if rest[:1] == ["test"] else (None, None, [])
    if name not in ("cargo", "cargo.py"):
        return None, None, []
    if name == "cargo.py" and rest[:1] in (["--portable"], ["--local"]):
        rest = rest[1:]
    while rest and rest[0].startswith(("+", "-")) and rest[0] != "--":
        rest = rest[2:] if rest[0] in {"--config", "--color", "-C", "-Z"} else rest[1:]
    return (name, rest[0], rest[1:]) if rest else (name, None, [])


def test_names(arguments):
    """The names a test run is narrowed to."""
    found, skip = [], False
    for word in arguments:
        if skip:
            skip = False
        elif word in CARGO_VALUES:
            skip = True
        elif not word.startswith("-") and word != "run":
            found.append(word)
    return [name for name in found if name.lower() not in EVERY_TEST]


def names_output(options):
    """Whether a standalone recording's options name its --out folder as the recorder reads them:
    each option that takes a value takes the next word, whatever it is."""
    at = 0
    while at < len(options):
        if options[at] in RECORD_VALUES:
            if options[at] == "--out" and at + 1 < len(options):
                return True
            at += 2
        else:
            at += 1
    return False


def check_cargo(words):
    executable, subcommand, arguments = cargo(words)
    if not subcommand:
        return
    if executable == "cargo" and subcommand in {"build", "b", "test", "t", "clippy", "rustc", "run", "r", "nextest"}:
        yield "cargo-entry", "Use python tools/cargo.py <cargo args> for a shared local slot. A command that finds no slot free may compile on Boat; a test compiled there still runs here with your data and environment, so tests need no flag. Use --local only when the compile itself needs this machine, and --portable for a Windows build that names no binary."
    if any(word == "--target-dir" or word.startswith("--target-dir=") for word in arguments):
        yield "cargo-target-dir", "Every worktree shares one Cargo cache: use python tools/cargo.py."
    if any(word in ("-j", "--jobs") or re.fullmatch(r"-j\d+|--jobs=\d+", word) for word in arguments):
        yield "cargo-jobs", "Leave Cargo's job count alone so mbx can schedule compilers across worktrees."
    if subcommand == "check":
        yield "cargo-check", "Use `python tools/cargo.py clippy -p <crate> --all-targets --no-deps`; it type-checks and lints."
    if subcommand in ("test", "t", "nextest"):
        named = any(word in ("-p", "--package") or word.startswith(("--package=", "-p=")) for word in arguments)
        unknown = any("$" in word for word in arguments)
        if not (unknown or named and test_names(arguments)):
            yield "test-suite", "Name the crate and the test you added or changed: python tools/cargo.py test -p <crate> -- <name>. When every test should run, push: CI runs them."


def check_command(command, text):
    words = command.words
    settings = command.wrappers + (words[1:] if words and program(words[0]) in ("export", "set", "env") else [])
    if any(re.match(r"(?:\$env:)?CARGO_TARGET_DIR=", word, re.IGNORECASE) for word in settings):
        yield "cargo-target-dir", "Every worktree shares one Cargo cache: never set CARGO_TARGET_DIR."
    if not words:
        return
    name = program(words[0])
    lowered = [word.lower() for word in words]
    own = lowered[:lowered.index("--")] if "--" in lowered else lowered
    if name == "agent_guard.py" or {"--help", "-h", "--version", "-?"} & set(own):
        return
    positional = [word for word in words[1:] if not word.startswith("-")]
    stops = name in ("stop-process", "spps", "kill")
    if (stops and "-id" not in lowered and not (positional and all(re.fullmatch(r"\d+|[$%].*", word) for word in positional))
            or name == "taskkill" and "/im" in [word.replace("//", "/") for word in lowered] or name in ("pkill", "killall")):
        yield "kill-by-name", "Stop only a PID you captured when you started the process: `kill <pid>`, `Stop-Process -Id <pid>` or `taskkill /PID <pid>`."
    elif stops and "$_" in " ".join(words) and re.search(r"\bName\s*(?:=|-eq|-like|-match)|Get-Process\s+(?:-Name\s+)?\w", text, re.IGNORECASE) and not re.search(r"ExecutablePath|CommandLine|ParentProcessId|\.Path\b", text, re.IGNORECASE):
        yield "kill-by-name", "These processes are chosen by name, so another agent's may be among them: also select them by ExecutablePath or CommandLine in your own folder."
    if name == "git" and "stash" in lowered[1:]:
        verb = lowered[lowered.index("stash") + 1:][:1]
        if verb not in (["list"], ["show"], ["apply"], ["drop"], ["create"]) and not (verb == ["push"] and {"-m", "--message"} & set(lowered)):
            yield "git-stash", "The stash is shared with every worktree: commit a WIP instead, or `git stash push -u -m <tag>` and apply by SHA."
    yield from check_cargo(words)
    implicit = name == "battleplan-recorder" and (len(words) < 3 or words[2].startswith("-"))
    if name in ("battleplan-cli", "battleplan", "battleplan-recorder") and lowered[1:2] == ["dev"] and (lowered[2:3] == ["record"] or implicit):
        options = words[2:] if implicit else words[3:]
        if not names_output(options if name == "battleplan-recorder" else [word for word in options if word != "--pretty"]):
            yield "recorder-out", "Pass your own --out: standalone recording writes only into --out, and without one it is refused."
    if name == "battleplan-recorder" and lowered[1:2] in (["record"], ["attach"]) and "--out" not in lowered:
        yield "recorder-out", "Pass your own --out: the default writes into the user's replay library."
    targets = command.writes + ((words[-1:] if name in COPIERS else words[1:]) if name in WRITERS else [])
    if any(USER_DATA.search(target) for target in targets):
        yield "user-data", "%LOCALAPPDATA%\\BattlePlan is the user's: read or copy from it, never write there."
    launches = name == "smoke.ps1" and "launch" in lowered or GAME.fullmatch(words[0]) or name in OPENERS and any(map(GAME.fullmatch, words[1:]))
    if launches and not any(re.match(r"dev\.py run\b.*--game\b|blood\.py ticket [\w,]*\bgame\b", wrapper) for wrapper in command.wrappers):
        yield "game-lock", "Launch through `python tools/dev.py run --game -- powershell -File tools/smoke.ps1 -Action Launch ...`, which holds the game lock."
    shallow = "-maxdepth" in words and words[words.index("-maxdepth") + 1:][:1] in (["0"], ["1"], ["2"])
    if name == "find" and any(map(WHOLE_DRIVE.fullmatch, positional[:1])) and not shallow:
        yield "whole-drive", "A search over a whole drive runs for hours and slows everybody down: name the folder, or use `git ls-files` or `git grep`."
    if name == "tail" and command.beside == "<(" and "/dev/null" in words:
        yield "endless-tail", "Each `<(tail -f /dev/null)` stays behind for ever. Run the command in the background, which tells you when it ends, or use `sleep`."


def check(command, powershell=False):
    return list(dict.fromkeys(refusal for started in read(command, powershell) for refusal in check_command(started, command)))


def lengthened(given, powershell=False):
    """The input of a background call with the longest time limit, when it runs a tool that waits its turn: the limit counts
    that wait, and Claude Code's 30 minutes stopped 102 runs that had hardly begun. Nothing for any other call."""
    if not given.get("run_in_background") or (given.get("timeout") or 0) >= LONGEST:
        return None
    queued = any(command.words and program(command.words[0]) in QUEUED for command in read(given.get("command") or "", powershell))
    return {**given, "timeout": LONGEST} if queued else None


def main(argv):
    if argv[:1] == ["--hook"]:
        event = json.load(sys.stdin)
        given, powershell = event.get("tool_input") or {}, event.get("tool_name") == "PowerShell"
        refusals = check(given.get("command") or "", powershell)
        changed = None if refusals else lengthened(given, powershell)
        if changed:
            print(json.dumps({"hookSpecificOutput": {"hookEventName": "PreToolUse", "updatedInput": changed}}))
    elif argv[:1] == ["--"]:
        refusals = check(" ".join(argv[1:]))
    else:
        sys.exit(__doc__)
    for rule, why in refusals:
        print(f"agent-guard {rule}: {why}", file=sys.stderr)
    return 2 if refusals else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
