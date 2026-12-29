"""Leads sessions through the Rust app's recorder and through ours, step by step the same, and compares what they said and left.

    SECTIONS=1 before it compares every section of what only ours wrote; that needs a build that groups columns as Rust does (Q5.toml)
    python rooms.py SCENARIO[:PATTERN[,PATTERN ..]] ..       beside q5_session.exe and q5.exe; `python rooms.py list` names the scenarios

A scenario is a room (journals made of a recording) and programs that come one after the other, each of which does some steps and is
killed. A pattern says whose program each of them is: `r` all Rust's, `o` all ours, `ro` first Rust's and then ours, in turn. The answers
of `r` are the measure. Of the recordings that `r` and `o` left every section is compared, of the others every cell (`digests` of r3.exe).

It runs on Windows itself: the Rust recorder can't delete a journal's segments under Wine ("Access denied"), so its half stops there.

`cuts` cuts the recording at places between two commits, as a program leaves it that dies while it writes. `full` ends the disk."""
import os
import pathlib
import random
import re
import shutil
import struct
import subprocess
import sys
import zlib

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
WINE = [] if os.name == "nt" else ["wine"]
RUST, OURS, DIGESTS = "q5_session.exe", "q5.exe", "r3.exe"
INPUTS = os.environ.get("INPUTS", os.environ.get("BATTLEPLAN_PARITY_DATA", ".") + "/reference/inputs/")

END = ["finish:recording", "end:completed", "waiting", "loads:0", "witness", "noted"]
UUID = "campaign=0123abcd-0123-4567-89ab-0123456789ab"
DAILY = "rhythm:24,4194304,168,0"
# Which campaign waits: without a name both apps say that nothing is there. It is the one that fixture8 was played with.
OWN = "campaign=02673fee-4396-4126-9e5c-d9608ac37986"

# The rooms, by the recording that they are made of. `python rooms.py make NAME ..` makes them, which takes minutes: keep them.
ROOMS = {
    "main7": ("main7", UUID), "joined7": ("joined7", UUID), "lowest6": ("lowest6", UUID), "fixture6": ("fixture6",), "fixture8": ("fixture8",),
    "loads": ("fixture8", "hours=420", "loads=120,40"), "captures": ("fixture8", "hours=400", "capture=130"), "stopped": ("fixture8", "hours=400", "open"),
    "failed": ("fixture8",), "open8": ("open8", "hours=300"), "uk": ("uk8", "hours=200"), "long": ("long8", "hours=240", "each=80"),
    "border": ("long8", "hours=1500"),
}
FAILED = {"failed": "fixture8"}
SCENARIOS = {
    # What the recorder does with a campaign that saves by itself.
    "plain": ("fixture8", [("1", ["advance:0:save", "told", "names", *END])]),
    "main7": ("main7", [("1", ["advance:0:save", "told", "names", *END])]),
    "joined7": ("joined7", [("1", ["advance:0:save", "told", "names", *END])]),
    "lowest6": ("lowest6", [("1", [DAILY, "advance:20:save", "told"]), ("1", END)]),
    "fixture6": ("fixture6", [("1", ["advance:0:save", "told", "names", *END])]),
    "atonce": ("fixture8", [("1", END)]),
    # Programs that are killed, in the middle of anything.
    "killed": ("fixture8", [("1", [DAILY, f"advance:{count}:save", "told"]) for count in (3, 40, 30, 25, 1)] + [("1", END)]),
    # The same around the ends of the journal's segments, which come behind hours 720 and 1,440 of a run.
    "border": ("border", [("1", [DAILY, f"advance:{count}:save", "told"]) for count in (700, 15, 10, 690, 20, 10)] + [("1", END)]),
    "daily": ("fixture8", [("1", [DAILY, f"advance:{count}:save", "told"]) for count in (30, 200, 60, 61, 62)] + [("1", END)]),
    # Hours that wait to be saved.
    "waits": ("fixture8", [("1", [OWN, DAILY, "advance:60:save", "told"]), ("1", [OWN, DAILY, "advance:40", "told", "waiting", "names"]), ("1", [OWN, "finish:unsaved", "end:waiting", "waiting"]), ("1", [OWN, "save-waiting", "waiting"])]),
    "taken-back": ("fixture8", [("1", [OWN, DAILY, "advance:60:save", "told"]), ("1", [OWN, DAILY, "advance:40", "told", "waiting"]), ("1", [OWN, "finish:unsaved", "end:waiting", "waiting", "discard-waiting", "waiting", "room"])]),
    "never-saved": ("captures", [("1", [OWN, "advance:250", "told"]), ("1", [OWN, "finish:unsaved", "waiting", "discard-waiting", "waiting", "room"])]),
    "saved-by-hand": ("fixture8", [("1", ["advance:0", "told", "names", "save", "told", "gamesaved:0", "advance:0", "forget", "told"]), ("1", END)]),
    "discarded": ("captures", [("1", ["advance:300:save", "told", "discard:session", "told", "room"]), ("1", END)]),
    "discarded-later": ("captures", [("1", ["advance:300:save", "note-discard", "noted", "room"]), ("1", ["reconcile", "noted", "room", *END])]),
    "saved-in-turns": ("fixture8", [("1", [OWN, DAILY, "advance:60"]), ("1", [OWN, "finish:unsaved", "waiting"]), ("1", [OWN, "save-waiting", "waiting", "save-waiting"]), ("1", [OWN, *END])]),
    "unsaved-gone": ("fixture8", [("1", [DAILY, "advance:60:save"]), ("1", [DAILY, "advance:40", "discard:unsaved", "told", "room"]), ("1", END)]),
    # Loads, and loads that are asked about.
    "loads": ("loads", [("1", ["advance:150:save", "told", "names"]), ("1", ["advance:150:save", "told"]), ("1", END)]),
    "asked": ("loads", [("1", ["begin:1", "advance:0:save", "told", "admit", "advance:0:save", "told", "refuse:off", "advance:0:save", "told", "loads:0"]), ("1", ["advance:0:save", "told", "admit", *END])]),
    "asked-again": ("loads", [("1", ["begin:0", "advance:0", "told"]), ("1", ["advance:0", "admit", "advance:0", "told", "waiting"]), ("1", ["advance:0", "refuse:elsewhere", "advance:0", "told", *END])]),
    # A collector that began anew, and one that never ended.
    "captures": ("captures", [("1", ["advance:200:save", "told"]), ("1", ["advance:0:save", "told"]), ("1", END)]),
    "stopped": ("stopped", [("1", ["advance:200:save", "told"]), ("1", ["advance:0:save", "told"]), ("1", END)]),
    "interrupted": ("captures", [("1", ["advance:200:save", "finish:recording:100", "told"]), ("1", ["finish:neither"]), ("1", END)]),
    # A collector that failed: its last words name hours that never reached the disk, and they become gaps, once.
    "lost": ("failed", [("1", ["fail:own", "witness", "advance:0:save", "told", *END]), ("1", END)]),
    "lost-at-once": ("failed", [("1", ["fail:own", *END])]),
    "lost-killed": ("failed", [("1", [DAILY, "advance:60:save"]), ("1", ["fail:own", DAILY, "advance:40:save", "finish:recording:20"]), ("1", END)]),
    "lost-waits": ("failed", [("1", [OWN, "fail:own", DAILY, "advance:60"]), ("1", [OWN, "finish:unsaved", "waiting", "save-waiting", "waiting"]), ("1", [OWN, *END])]),
    "lost-many": ("failed", [("1", ["fail:many", *END]), ("1", END)]),
    "lost-elsewhere": ("failed", [("1", ["fail:other", *END])]),
    "lost-unnamed": ("failed", [("1", ["fail:hour", *END])]),
    "lost-foreign": ("failed", [("1", ["fail:foreign", *END])]),
    # Behind each other and put off, as a recorder writes that has fallen behind.
    "behind": ("fixture8", [("1", ["rhythm:336,50331648,168,1", "advance:600:save", "told"]), ("1", ["rhythm:168,25165824,168,0", "advance:200:save"]), ("1", END)]),
    "open8": ("open8", [("1", ["advance:150:save", "told"]), ("1", END)]),
    "uk": ("uk", [("1", ["advance:120:save", "told", "names"]), ("1", END)]),
    "long": ("long", [("1", ["advance:130:save", "told", "names"]), ("1", END)]),
}


# What Rust has to say in a scenario, or it compares nothing with nothing.
GAPS = {"lost", "lost-at-once", "lost-killed", "lost-waits", "lost-many", "lost-unnamed"}
SAYS = {"waits": "save-waiting: Campaign", "taken-back": "discard-waiting: done", "never-saved": "discard-waiting: done", "saved-in-turns": "save-waiting: Campaign"}


def run(program, *words, room=None, limit=None):
    words = [*WINE, f"./{program}" if WINE else os.path.abspath(program), *map(str, words)]
    if limit:
        words = ["bash", "-c", f"trap '' XFSZ; ulimit -f {limit}; exec " + " ".join(f"'{word}'" for word in words)]
    done = subprocess.run(words, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
    said = [line for line in done.stdout.splitlines()]
    problems = [line for line in done.stderr.splitlines() if "wine:" in line or "panicked" in line or "trap" in line.lower() or "fixme" not in line and "err:" in line]
    if done.returncode not in (0, 1) or problems:
        said.append(f"PROGRAM ENDED {done.returncode}: " + " | ".join(problems or done.stderr.splitlines()[-3:]))
    return said


def make(name, room):
    """A room as it was made, from the folder made-NAME when that lies there."""
    shutil.rmtree(room, ignore_errors=True)
    if not os.path.isdir(f"made-{name}"):
        os.makedirs(f"made-{name}")
        recording, *options = ROOMS[name]
        print(" ".join(run(RUST, "made", f"{INPUTS}{recording}.battleplan", f"made-{name}", *options)), flush=True)
    shutil.copytree(f"made-{name}", room)
    if name in FAILED:
        # What a collector was told and the empty last words that lie ready come from two hours of the same recording: with "whole" the hours of all of it take a quarter of an hour.
        if not os.path.isdir("made-told"):
            os.makedirs("made-told")
            run(RUST, "made", f"{INPUTS}{FAILED[name]}.battleplan", "made-told", "hours=2", "whole")
        shutil.copytree("made-told/session-1/bin", f"{room}/session-1/bin")
        shutil.copy("made-told/session-1/collector-failure.bin", f"{room}/session-1/")


CAMPAIGN, ELSEWHERE = OWN.split("=")[1].encode(), b"0123abcd-0123-4567-89ab-0123456789ab"
LAST = 60759490  # the last hour that the journal of fixture8 holds


def last_words(session, start, *, count=1, number=0, failed=None, lost=None, campaign=CAMPAIGN):
    """One record of a collector's last words, 256 bytes, as replay_data::witness writes them. `lost`: campaign, branch, load, first and last hour."""
    out = bytearray(256)
    out[0:9] = b"H4OOM\0\0\0\x01"
    out[10] = (1 if campaign else 0) | (8 if failed is not None else 0)
    out[11], out[12] = 12, 1
    struct.pack_into("<QQ", out, 16, session, start)
    if campaign:
        out[32:68] = campaign
    if failed is not None:
        struct.pack_into("<i", out, 84, failed)
    if lost:
        whose, branch, load, first, last = lost
        out[13] = 2 | (4 if load is not None else 0)
        out[184:220] = whose
        struct.pack_into("<Q", out, 220, branch)
        if load is not None:
            struct.pack_into("<q", out, 228, load)
        struct.pack_into("<ii", out, 236, first, last)
    if count > 1:
        struct.pack_into("<II", out, 244, count, number)
    struct.pack_into("<I", out, 252, zlib.crc32(bytes(out[:252])))
    return bytes(out)


def fail(folder, how):
    """Writes a collector's last words over the empty ones that lie ready in the session."""
    path = pathlib.Path(folder) / "collector-failure.bin"
    session, start = struct.unpack_from("<QQ", path.read_bytes(), 16)
    if how == "own":
        said = last_words(session, start, failed=LAST + 9, lost=(CAMPAIGN, 1, None, LAST + 1, LAST + 8))
    elif how == "many":
        said = last_words(session, start, count=3, failed=LAST + 4, lost=(CAMPAIGN, 1, None, LAST + 1, LAST + 3))
        said += last_words(session, start, count=3, number=1, lost=(CAMPAIGN, 1, None, LAST + 5, LAST + 6))
        said += last_words(session, start, count=3, number=2, lost=(ELSEWHERE, 9, 77, LAST + 1, LAST + 2))
    elif how == "other":
        said = last_words(session, start, campaign=ELSEWHERE, failed=LAST + 3, lost=(ELSEWHERE, 4, 5, LAST + 1, LAST + 2))
    elif how == "hour":
        said = last_words(session, start, failed=LAST + 1)
    else:
        said = last_words(session + 1, start, failed=LAST + 1)
    path.write_bytes(said)


def play(room, programs, pattern, limit=None):
    said = []
    for number, (session, steps) in enumerate(programs):
        whose = pattern[number % len(pattern)]
        for step in steps:
            if step.startswith("fail:"):
                fail(f"{room}/session-{session}", step[5:])
        steps = [step for step in steps if not step.startswith("fail:")]
        said.append(f"-- program {number + 1}")
        said += run(RUST if whose == "r" else OURS, "run", room, f"session-{session}", *steps, limit=limit)
    return said


def moved(before, room):
    """A copy of a room that knows where it is now: the note beside the journal names the folder of the recordings."""
    shutil.rmtree(room, ignore_errors=True)
    shutil.copytree(before, room)
    for note in pathlib.Path(room).rglob("writing.json"):
        note.write_text(note.read_text(encoding="utf-8").replace(f"{before}/", f"{room}/").replace(f"{before}\\", f"{room}\\"), encoding="utf-8")


def recordings(room):
    return sorted(path for path in pathlib.Path(room).rglob("*.battleplan"))


def digests(path):
    lines = run(DIGESTS, "digests", path.as_posix())
    # How a file is cut and what it names beside its cells is another matter.
    return [line for line in lines if not line.startswith(("file ", "named "))]


RUN0_LEXICON = re.compile(r" lexicon \d+ digest [0-9a-f]+$")


def without_532(lines):
    """Without table 532 (TemperatureContent refusal wording when no game folder is known) and the lexicon digest it changes."""
    out = []
    for line in lines:
        if " recorded 532 " in line:
            continue
        if line.startswith("run 0 first "):
            line = RUN0_LEXICON.sub("", line)
        out.append(line)
    return out


def tables(lines):
    """Without what tells how often somebody committed, and of the table that says why it could not be worked out."""
    return [line for line in without_532(lines) if not line.startswith("records ")]


def but_for_words(lines):
    """Without the one table whose words may differ (Q5.toml, the reason why TemperatureContent is not worked out) and what counts and sums up its words."""
    return [line.split(" lexicon ")[0] if line.startswith("run ") and " lexicon " in line else line for line in lines if " recorded 532 " not in line]


def differing(ours, theirs, most=6):
    out = []
    for at in range(max(len(ours), len(theirs))):
        one, two = (lines[at] if at < len(lines) else "(nothing)" for lines in (ours, theirs))
        if one != two:
            out += [f"      line {at + 1}: {one[:400]}", f"      Rust's: {two[:400]}"]
            if len(out) >= 2 * most:
                break
    return out


LOG = ("Campaign ", "Finalization evidence", "finalize_s=", "gaps=")


def compare(name, pattern, theirs, room, measure):
    """`theirs`: what Rust said. The recorder's log beside it is compared without times and lengths."""
    said, other = theirs
    # When a save is broken off, the words of Rust's refusal are those of whoever broke it off: here session.rs, which says "ended".
    plain = lambda lines: [line.replace(": ended]", ": the save was interrupted; journal retained]") for line in lines if not line.startswith(LOG)]
    wrong = differing(plain(said), plain(other))
    ours_left, theirs_left = run(RUST, "room", room), run(RUST, "room", measure)
    wrong += differing(ours_left, theirs_left)
    if name in GAPS and not any("  gap in branch " in line for line in theirs_left):
        wrong.append("      Rust's recording has no gap, so no lost hours are compared")
    wrong += differing(run(OURS, "room", room), ours_left)
    compared = []
    for one, two in zip(recordings(room), recordings(measure)):
        if set(pattern) == {"o"} and os.environ.get("SECTIONS"):
            done = run(OURS, "same", one.as_posix(), two.as_posix())
            compared += done
            if not done or not done[-1].startswith("the same"):
                wrong += done or ["      `same` said nothing"]
            continue
        first, second = (but_for_words([line for line in digests(path) if not line.startswith("records ")]) for path in (one, two))
        compared.append(f"{len(first)} digests{'' if first == second else ', not the same'}")
        wrong += differing(first, second) if first else ["      no digests"]
    if name == "killed":
        # They all write one run. It is ours only when our recorder wrote every hour of it, whoever began and whoever ended it.
        whose = [run(OURS, "ours", path.as_posix()) for path in (*recordings(room), *recordings(measure))]
        wrong += differing([str(told) for told in whose], [str([f"ours: {'true' if set(pattern) == {'o'} else 'false'}"]), str(["ours: false"])])
    print(f"{name}:{pattern}: {'DIFFERS' if wrong else '0 differ'}; {len(plain(said))} answers, {len(ours_left)} lines about the room; {'; '.join(compared)}")
    print("\n".join(wrong), end="\n" if wrong else "", flush=True)
    return not wrong


def saw_waiting(name, answers):
    """The finished campaign has real hours, then saving or discarding clears them."""
    lines = iter(answers)
    return (
        any(line.startswith("finish:unsaved: saved ") for line in lines)
        and any(re.fullmatch(r"waiting: [1-9]\d* hours -?\d+ to -?\d+", line) for line in lines)
        and any(line.startswith(SAYS[name]) for line in lines)
        and next((line for line in lines if line.startswith("waiting: ")), None) == "waiting: nothing"
    )


def scenario(name, patterns):
    source, programs = SCENARIOS[name]
    rooms = {}
    for pattern in ["r", *patterns]:
        room = f"{name}-{pattern}"
        make(source, room)
        rooms[pattern] = (room, play(room, programs, pattern))
    if name in SAYS and not saw_waiting(name, rooms["r"][1]):
        print(f"{name}: expected waiting hours after finish and none after saving or discarding in Rust")
        print("\n".join(rooms["r"][1]))
        return False
    good = all([compare(name, pattern, (rooms[pattern][1], rooms["r"][1]), rooms[pattern][0], rooms["r"][0]) for pattern in patterns])
    for room, _ in rooms.values():
        shutil.rmtree(room, ignore_errors=True)
    return good


def cuts(name, count, seed):
    """The first program writes to a commit, the second goes on from there, and what it wrote behind the first one's last byte is cut
    off anywhere. Both apps go on with the file and the journal as it was, and end the session."""
    base, draw, good = f"cuts-{name}", random.Random(seed), True
    whole = f"{base}-whole"
    make(name, whole)
    play(whole, [("1", END)], "r")
    measure = digests(recordings(whole)[0])
    if not any(line.startswith("run 0 first ") for line in measure):
        print(f"{name}: Rust's complete recording gave no hours to compare")
        return False
    case, tries = 0, 0
    while case < count:
        tries += 1
        if tries > 6 * count:
            print(f"only {case} of {count} cuts lay behind a commit")
            return False
        first, more, whose = draw.choice([26, 40, 60, 75]), draw.choice([24, 30, 45]), draw.choice("ro")
        before, after = f"{base}-before", f"{base}-after"
        for room in (before, after):
            shutil.rmtree(room, ignore_errors=True)
        make(name, before)
        play(before, [("1", [DAILY, f"advance:{first}:save"])], whose)
        if not any(pathlib.Path(before).rglob("*.h4j")):
            print(f"{name}: the journal ended within {first} records; use a longer fixture for cuts between commits")
            return False
        moved(before, after)
        play(after, [("1", [DAILY, f"advance:{more}:save"])], whose)
        old, new = recordings(before)[0].read_bytes(), recordings(after)[0].read_bytes()
        # A compaction that is installed writes over the end, so what two programs leave says nothing of the writes between. A cut there
        # is the test "a power cut at any write of a compaction leaves every hour that was committed" (record/write/hours).
        if new[: len(old)] != old or len(new) <= len(old):
            continue
        case += 1
        at = draw.randrange(len(old), len(new))
        kind, cut = f"cut at {at - len(old)} of {len(new) - len(old)}", new[:at]
        told = {}
        for who in "ro":
            room = f"{base}-{who}"
            moved(before, room)
            recordings(room)[0].write_bytes(cut)
            said = play(room, [("1", END)], who)
            told[who] = ([line for line in said if not line.startswith(LOG)], run(RUST, "room", room), digests(recordings(room)[0]))
        wrong = differing(told["o"][0], told["r"][0]) + differing(told["o"][1], told["r"][1]) + differing(without_532(told["o"][2]), without_532(told["r"][2])) + differing(tables(told["o"][2]), tables(measure))
        good = good and not wrong
        print(f"cut {case} by {whose} after {first} and {more} records, {kind}: {'DIFFERS' if wrong else '0 differ'}")
        print("\n".join(wrong), end="\n" if wrong else "", flush=True)
    return good


def full(name, seed):
    """A disk that is full, on Linux: no file may grow beyond a limit. What was committed stays, the journal stays, and with room again
    everything goes on, as if nothing had been. Only ours: the Rust recorder does not get this far under Wine."""
    base, draw = f"full-{name}", random.Random(seed)
    whole = f"{base}-whole"
    make(name, whole)
    play(whole, [("1", END)], "o")
    size, measure = recordings(whole)[0].stat().st_size // 1024, digests(recordings(whole)[0])
    good = True
    for case in range(5):
        limit, room = draw.randrange(size // 8, size), f"{base}-o"
        shutil.rmtree(room, ignore_errors=True)
        make(name, room)
        said = play(room, [("1", [DAILY, "advance:0:save", "told"]), ("1", ["finish:recording"])], "o", limit=limit)
        left = len(list(pathlib.Path(room).rglob("*.h4j")))
        again = play(room, [("1", END)], "o")
        wrong = differing(digests(recordings(room)[0]) if recordings(room) else ["no recording"], measure)
        good = good and not wrong and bool(left)
        print(f"full {case} at {limit} of {size} KB: {'DIFFERS' if wrong or not left else '0 differ'}; {left} files of the journal were left")
        for line in said + again:
            if "refused" in line or "errors [" in line or "PROGRAM" in line or "not being written" in line:
                print(f"   {line[:420]}")
        print("\n".join(wrong), end="\n" if wrong else "", flush=True)
    return good


if __name__ == "__main__":
    if sys.argv[1:] == ["list"]:
        print("\n".join(f"{name}: {source}, {len(programs)} programs" for name, (source, programs) in SCENARIOS.items()))
        sys.exit(0)
    if sys.argv[1] == "make":
        for name in sys.argv[2:]:
            make(name, f"{name}-tried")
            shutil.rmtree(f"{name}-tried")
        sys.exit(0)
    good = True
    for word in sys.argv[1:]:
        name, _, rest = word.partition(":")
        if name == "cuts":
            recording, count, seed = rest.split(":")
            good = cuts(recording, int(count), int(seed)) and good
        elif name == "full":
            recording, seed = rest.split(":")
            good = full(recording, int(seed)) and good
        else:
            good = scenario(name, (rest or "o").split(",")) and good
    print("ALL THE SAME" if good else "SOMETHING DIFFERS")
    sys.exit(0 if good else 1)
