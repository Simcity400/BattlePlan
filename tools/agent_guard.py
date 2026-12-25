"""Refuse shell commands that hurt this machine or the user (Python 3.11+).

usage: python tools/agent_guard.py -- COMMAND...   print each refusal; exit 2 when there is one
       python tools/agent_guard.py --hook          read a Claude Code PreToolUse event on stdin

Each rule names what it refuses and what to do instead. Claude Code runs `--hook` before every
Bash and PowerShell call (.claude/settings.json); any other harness can run the first form.
"""
import hashlib
import json
import os
import re
import sys
import time
from pathlib import Path

SEGMENT = re.compile(r"""(?:[^;&|\n"']|"(?:[^"\\]|\\.)*"|'[^']*')+""")
TOKEN = re.compile(r""""((?:[^"\\]|\\.)*)"|'([^']*)'|(\S+)""")
USER_DATA = re.compile(r"(?:LOCALAPPDATA%?|AppData[\\/]+Local)[\\/:}]*[\\/]+BattlePlan(?:[\\/\s\"']|$)", re.IGNORECASE)
TARGET_DIR_SET = re.compile(r"(?:^|[\s;&|])(?:export\s+|set\s+|\$env:)?CARGO_TARGET_DIR\s*=", re.IGNORECASE)
WRITERS = {"rm", "rmdir", "del", "erase", "rd", "remove-item", "ri", "clear-content", "set-content", "add-content",
           "out-file", "new-item", "move-item", "mv", "rename-item", "cp", "copy", "copy-item", "robocopy", "xcopy", "tee"}
COPIERS = {"cp", "copy", "copy-item", "robocopy", "xcopy"}
CARGO_VALUE_FLAGS = {"-p", "--package", "-F", "--features", "--target", "--profile", "--cargo-profile", "--manifest-path",
                     "--color", "-Z", "--config", "--exclude", "-E", "--filterset", "--partition"}
SELECTED_TARGETS = {"--test", "--bin", "--example", "--bench"}
RECORD_VALUES = {"--out", "--cache-dir", "--user-dir", "--alloc-fault"}
BLOOD_COMMANDS = {"bench", "bootstrap", "build", "cache", "check", "daemon", "guide", "lint", "load", "map", "new", "pkg", "profile", "run",
                  "show", "test", "toolchain", "update"}
RUNNERS = {"env", "exec", "nice", "nohup", "setsid", "time", "timeout", "winpty"}
RUNNER_OPTION = re.compile(r"-.*|[.!]|[\d.]+\w?|")
SHELL_WORDS = {"do", "then", "else", "!", "if", "while", "until", ""}
FOREIGN_PROGRAMS = {"python", "py", "powershell", "pwsh", "cmd", "tasklist", "taskkill", "wsl", "boat", "git", "bash", "sh", "where", "nvidia-smi", "reg", "sc",
                    "schtasks", "findstr", "dumpbin", "link", "lld-link", "llvm-objdump", "llvm-readobj", "clang", "clang++", "cl", "node", "ffmpeg", "ffprobe", "gh",
                    "blood", "cargo", "rustc", "hoi4re", "grep", "find", "rg", "claude", "steam", "explorer"}
SHELLS = {"bash", "cmd", "eval", "iex", "invoke-expression", "powershell", "pwsh", "sh"}
SHELL_COMMAND = re.compile(r"-[il]{0,2}c|-co\w*|//?[ck]", re.IGNORECASE)
OPENERS = {"explorer", "ii", "invoke-item", "saps", "start", "start-process", "steam"}
HANDS_ON = re.compile(r"\bblood\.py ticket\b|\bdev\.py run\b")
VARIABLE = re.compile(r"""(?:\$(?:env:)?(\w+)\s*=\s*(?=["'])|(?<![\w$:.-])(\w+)=(?=\S))("[^"\n]*"|'[^'\n]*'|[^\s;&|"']+)""", re.IGNORECASE)
GAME = re.compile(r"(?:^|[\\/])hoi4(?:\.exe)?$|^(?:steam://.*/)?394360$", re.IGNORECASE)
GAME_HELD = re.compile(r"dev\.py\s+run\b.*--game\b|blood\.py\s+ticket\s+[\w,]*\bgame\b.*\s--\s", re.IGNORECASE | re.DOTALL)
WHOLE_DRIVE = re.compile(r"(?:^|[\s;&|(`])find\s+(?:-[LHP]\s+)*(?:/|/[a-z]/?|[A-Za-z]:[\\/]?)(?=\s|$)")
GAME_LOCK = ("game-lock", "Start the game through `python tools/blood.py ticket game -- ...`, which waits its turn and holds the game lock until the game has ended, or `python tools/dev.py run --game -- powershell -File tools/smoke.ps1 -Action Launch ...`.")


def tokens(segment):
    return [next(group for group in match.groups() if group is not None) for match in TOKEN.finditer(segment)]


def segments(command):
    return [tokens(part) for part in SEGMENT.findall(command) if part.strip()]


def program(word):
    return re.split(r"[\\/]", word)[-1].lower().removesuffix(".exe")


def cargo_subcommand(words):
    for index, word in enumerate(words):
        executable = program(word)
        if executable in {"cargo", "cargo.py"}:
            rest = words[index + 1:]
            if executable == "cargo.py" and rest[:1] in (["--portable"], ["--local"]):
                rest = rest[1:]
            while rest and (rest[0].startswith(("+", "-")) and rest[0] != "--"):
                rest = rest[2:] if rest[0] in {"--config", "--color", "-C", "-Z"} else rest[1:]
            return (executable, rest[0], rest[1:]) if rest else (executable, None, [])
    if (len(words) >= 3 and program(words[0]) in {"python", "python3", "py"}
            and program(words[1]) == "boat.py" and words[2] == "test"):
        return "boat.py", "test", words[3:]
    return None, None, []


def bare_blood(words):
    """Whether the words run the Blood compiler itself. `blood` is also a folder here, so only one of its commands behind it counts."""
    for index, word in enumerate(words):
        if program(word) in {"blood", "blood-dev", "bdev"}:
            rest = words[index + 1:]
            while rest and rest[0].startswith("-"):
                rest = rest[2:] if rest[0] in {"--db", "--store-branch", "--color"} else rest[1:]
            if rest and rest[0] in BLOOD_COMMANDS:
                return True
    return False


def starts_game(command):
    """Whether a command starts the game outside its lock: as the program that is run, also by way of a variable, `nice`
    and the like, a shell or a ticket of another kind, or given to something that opens it. Reading its file is no start."""
    variables = VARIABLE.findall(command)
    command = re.sub(r"\$[\w:.]+\s*=(?!=)", " ", VARIABLE.sub(" ", command))
    for in_powershell, in_bash, value in variables:
        if GAME.search(value.strip("\"'")):
            command = re.sub(rf"\$\{{?(?:env:)?{in_powershell or in_bash}\b\}}?", "hoi4.exe", command, flags=re.IGNORECASE)
    for part in SEGMENT.findall(command):
        if GAME_HELD.search(part):
            continue
        words = [word.strip("(){}") for word in tokens(part.replace("\\ ", "_"))]
        ticket = words.index("--") if "--" in words else 0
        if HANDS_ON.search(" ".join(words[:ticket])):
            words = words[ticket + 1:]
        words = next((words[at:] for at, word in enumerate(words) if word.lower() == "start-process"), words)
        while words and (program(words[0]) in RUNNERS or RUNNER_OPTION.fullmatch(words[0])):
            words = words[1:]
        name = program(words[0]) if words else ""
        flag = next((at for at, word in enumerate(words) if SHELL_COMMAND.fullmatch(word)), 0)
        if (GAME.search(name) or name in OPENERS and any(map(GAME.search, words[1:]))
                or name in SHELLS and starts_game(" ".join(words[flag + 1:]))):
            return True
    return False


def filters(arguments):
    found, skip = [], False
    for word in arguments:
        if skip:
            skip = False
        elif word == "--":
            continue
        elif word in CARGO_VALUE_FLAGS or word in SELECTED_TARGETS:
            skip = True
        elif not word.startswith("-") and word not in ("run",):
            found.append(word)
    return found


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


def check_segment(words, text):
    if not words:
        return []
    refusals = []
    name = program(words[0])
    lowered = [word.lower() for word in words]
    positional = [word for word in words[1:] if not word.startswith("-")]
    if name in ("stop-process", "spps", "kill") and "-id" not in lowered and not (positional and all(word.isdigit() or word.startswith("$") for word in positional)):
        refusals.append(("kill-by-name", "Stop only a PID you captured when you started the process: Stop-Process -Id <pid>."))
    if name == "taskkill" and "/im" in lowered:
        refusals.append(("kill-by-name", "Stop only a PID you captured when you started the process: taskkill /PID <pid>."))
    if name in ("pkill", "killall"):
        refusals.append(("kill-by-name", "Stop only a PID you captured when you started the process: kill <pid>."))
    if name == "git" and "stash" in lowered:
        verb = lowered[lowered.index("stash") + 1:][:1]
        safe = verb in (["list"], ["show"], ["apply"], ["drop"]) or (verb == ["push"] and ("-m" in lowered or "--message" in lowered))
        if not safe:
            refusals.append(("git-stash", "The stash is shared with every worktree: commit a WIP instead, or `git stash push -u -m <tag>` and apply by SHA."))
    executable, subcommand, arguments = cargo_subcommand(words)
    if subcommand in {"build", "b", "test", "t", "clippy", "rustc", "run", "r", "nextest"} and executable == "cargo":
        refusals.append(("cargo-entry", "Use python tools/cargo.py <cargo args> for a shared local slot. A command that finds no slot free may compile on Boat; a test compiled there still runs here with your data and environment, so tests need no flag. Use --local only when the compile itself needs this machine, and --portable for a Windows build that names no binary."))
    if subcommand:
        if any(word == "--target-dir" or word.startswith("--target-dir=") for word in arguments):
            refusals.append(("cargo-target-dir", "Every worktree shares one Cargo cache: use python tools/cargo.py."))
        if any(word in ("-j", "--jobs") or re.fullmatch(r"-j\d+|--jobs=\d+", word) for word in arguments):
            refusals.append(("cargo-jobs", "Leave Cargo's job count alone so mbx can schedule compilers across worktrees."))
        if subcommand == "check":
            refusals.append(("cargo-check", "Use `python tools/cargo.py clippy -p <crate> --all-targets --no-deps`; it type-checks and lints."))
        named = any(word in ("-p", "--package") or word.startswith("--package=") for word in arguments)
        if subcommand in ("test", "t", "nextest") and not (named and filters(arguments)):
            refusals.append(("test-suite", "Run only the test you added or changed: python tools/cargo.py test -p <crate> -- <name>. CI runs suites."))
    if name in ("battleplan-recorder-cli", "recorder"):
        refusals.append(("recorder-cli-gone", "battleplan-recorder-cli.exe is gone: the recorder's tools are `battleplan-cli dev …`, and standalone recording is `battleplan-cli dev record --out DIR`."))
    tool = words[2:3]
    implicit = name == "battleplan-recorder" and not (tool and not tool[0].startswith("-"))
    standalone = name in ("battleplan-cli", "battleplan", "battleplan-recorder") and lowered[1:2] == ["dev"] and (lowered[2:3] == ["record"] or implicit)
    options = words[2:] if implicit else words[3:]
    if name != "battleplan-recorder":
        options = [word for word in options if word != "--pretty"]
    if standalone and not {"--help", "-h"} & set(lowered) and not names_output(options):
        refusals.append(("recorder-out", "Pass your own --out: standalone recording writes only into --out, and without one it is refused."))
    if name == "battleplan-recorder" and lowered[1:2] in (["record"], ["attach"]) and "--out" not in lowered:
        refusals.append(("recorder-out", "Pass your own --out: the default writes into the user's replay library."))
    if name in WRITERS and USER_DATA.search(text):
        target = words[-1] if name in COPIERS else text
        if USER_DATA.search(target):
            refusals.append(("user-data", "%LOCALAPPDATA%\\BattlePlan is the user's: read or copy from it, never write there."))
    return refusals


def check(command):
    refusals = []
    if TARGET_DIR_SET.search(command):
        refusals.append(("cargo-target-dir", "Every worktree shares one Cargo cache: never set CARGO_TARGET_DIR."))
    if re.search(r"smoke\.ps1\b", command, re.IGNORECASE) and re.search(r"-Action\s+Launch\b", command, re.IGNORECASE) and not GAME_HELD.search(command) or starts_game(command):
        refusals.append(GAME_LOCK)
    if WHOLE_DRIVE.search(command):
        refusals.append(("whole-drive", "A search over a whole drive runs for hours and slows everybody down: name the folder, or use `git ls-files` or `git grep`."))
    if re.search(r"<\(\s*tail\s[^)]*/dev/null", command):
        refusals.append(("endless-tail", "Each `<(tail -f /dev/null)` stays behind for ever. Run the command in the background, which tells you when it ends, or use `sleep`."))
    for part in SEGMENT.findall(command):
        refusals.extend(check_segment(tokens(part), part))
    return list(dict.fromkeys(refusals))


def idle_threads(seconds=0.5):
    """How many of this computer's threads had nothing to do just now."""
    if sys.platform != "win32":
        return 0
    import ctypes

    def times():
        idle, kernel, user = (ctypes.c_ulonglong() for _ in range(3))
        ctypes.windll.kernel32.GetSystemTimes(ctypes.byref(idle), ctypes.byref(kernel), ctypes.byref(user))
        return idle.value, kernel.value + user.value

    before = times()
    time.sleep(seconds)
    after = times()
    return os.cpu_count() * (after[0] - before[0]) / max(1, after[1] - before[1])


WAIT_LOOP = re.compile(r"\b(?:for|while|until)\b[^\n]*\bgrep\b[^\n]*\bsleep\s+(?:[0-9]|1[0-5])\b|\b(?:for|while|until)\b[^\n]*\bsleep\s+(?:[0-9]|1[0-5])\b[^\n]*\bgrep\b")


def on_boat(command):
    """While BattlePlan is rewritten in Blood, Rust compiles on Boat; tools/blood.py sends Blood there by itself. Goes at the switch."""
    if WAIT_LOOP.search(command) and not re.search(r"\b(?:boat|ssh|wsl|on\.sh)\b", command):
        return [("wait-loop", "A loop of grep and sleep starts two programs every few seconds, and fifty of them took seven of this computer's processors. One program waits for you: `python C:/Users/aaugu/battleplan-blood/scripts/until.py FILE 'REGEX' [SECONDS] [--count N] [--tail N]` (580 seconds unless said; prints the end of the file; several FILE 'REGEX' pairs may follow each other; exit 1 when the time is over). Better still: run the job itself with run_in_background and be woken when it ends.")]
    for part in SEGMENT.findall(command):
        words = tokens(part)
        executable, subcommand, _ = cargo_subcommand(words)
        if (executable == "cargo.py" and subcommand in {"build", "b", "test", "t", "clippy", "run", "r"}
                and not any(word.startswith("BOAT_REFUSED=") for word in words)):
            return [("rust-on-boat", "Rust compiles on Boat now, so that this computer stays free for Blood: `python tools/boat.py build --release -p CRATE --bin NAME --out DIR` (or --example NAME), `python tools/boat.py test -p CRATE -- NAME`, `python tools/boat.py clippy -p CRATE`, without a heavy ticket. Look first whether the program is already built somewhere. Only when Boat itself refused this very build, put BOAT_REFUSED=1 before the local command.")]
        if words[:1] and "HERE=1" in words and "blood.py" in part and {"check", "lint", "build"} & set(words) and not any(word.startswith("BOAT_REFUSED=") for word in words):
            return [("blood-on-boat", "Leave HERE=1 away: `python tools/blood.py check|lint|build ...` runs on Boat in 5 to 40 seconds and brings the Windows program back, also for reviewers and whatever an older text says. This computer is the bottleneck. HERE=1 is only for a `test` of what only Windows has, one folder at a time. Only when Boat itself refused this very command, put BOAT_REFUSED=1 before it as well.")]
        words = [word.strip("(){}") for word in words]
        while words and (words[0] in SHELL_WORDS or re.fullmatch(r"\w+=.*", words[0]) or program(words[0]) in RUNNERS or RUNNER_OPTION.fullmatch(words[0])):
            words = words[1:]
        if words and words[0].lower().endswith(".exe") and program(words[0]) not in FOREIGN_PROGRAMS and not re.search(r"\bHERE=(?!room\b)\w", part) and not GAME.search(words[0]):
            idle = idle_threads() if re.search(r"\bHERE=room\b", part) else 0
            if idle >= 5:
                continue
            return [("runs-on-boat", (f"There is no room here now: {idle:.1f} threads are idle and it takes 5. " if idle else "") + "Comparisons and test programs run on our sandboxes, each command with a Wine server of its own: `python C:/Users/aaugu/battleplan-blood/scripts/boat-run.py --send PROGRAM.exe -- \"PROGRAM.exe ARGUMENTS\"` (inputs below L:/battleplan-blood are there already). Put HERE=room before it to run it here whenever this computer has five idle threads at that moment: try that first, it is quicker. It stays here in any case when it must: HERE=card (the graphics card), HERE=windows (priorities, windows, the test game's hooks), HERE=timing (a pair that is timed here) or HERE=short (over in ten seconds).")]
    return []


def shared_folder():
    """The Git folder all worktrees share, read from this checkout's own .git."""
    own = Path(__file__).resolve().parents[1] / ".git"
    return Path(own.read_text(encoding="utf-8").removeprefix("gitdir:").strip()).parents[1] if own.is_file() else own


def news(agent, folder):
    """The lead's messages to this agent of the rewrite in Blood, each once; its command is refused that one time. A part of
    news.md begins with a line `@ PATTERN` for the agents whose label it matches (labels.json). Goes at the switch."""
    letter, labels = folder / "news.md", folder / "labels.json"
    if not agent or not re.fullmatch(r"[\w-]+", agent) or not letter.exists() or not labels.exists():
        return []
    label = json.loads(labels.read_text(encoding="utf-8")).get(agent)
    if not label:
        return []
    record = folder / "news-told" / agent
    told = record.read_text(encoding="utf-8").split() if record.exists() else []
    fresh, marks = [], []
    for part in re.split(r"(?m)^@ ", letter.read_text(encoding="utf-8"))[1:]:
        whom, _, words = part.partition("\n")
        mark = hashlib.sha256(part.strip().encode()).hexdigest()[:16]
        if mark not in told and re.fullmatch(whom.strip(), label):
            fresh.append(words.strip())
            marks.append(mark)
    if not fresh:
        return []
    record.parent.mkdir(exist_ok=True)
    record.write_text(" ".join([*told, *marks]), encoding="utf-8")
    return [("news", "A message of the lead, shown to you once. Your command was NOT run: read this, then send it again, changed where the message says so.\n" + "\n\n".join(fresh))]


def main(argv):
    if argv[:1] == ["--hook"]:
        event = json.load(sys.stdin)
        command = (event.get("tool_input") or {}).get("command") or ""
        told = news(event.get("agent_id"), shared_folder() / "blood")
    elif argv[:1] == ["--"]:
        command, told = " ".join(argv[1:]), []
    else:
        sys.exit(__doc__)
    refusals = check(command) + on_boat(command) or told
    for rule, why in refusals:
        print(f"agent-guard {rule}: {why}", file=sys.stderr)
    return 2 if refusals else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
