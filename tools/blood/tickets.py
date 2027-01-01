"""Tickets for what this computer has only so much of: who uses it now, and who comes next.

One file a request, numbered in the order they came. Whoever asked keeps it open, and so does the command it started,
so a request ends with the last of them, however they end. Its lines say who asks, for what and why: one from when it
began to wait, one from when it was let in, one from when it was done.

`heavy` is a job that fills the processor or the memory, `card` one that draws, `game` one that runs the game, `light`
anything else that must not run while something is timed. `timing` has the computer to itself: it is let in when nobody
else is, and while it is held the quiet file exists. Everybody waits while that file exists, whoever made it.
"""
import codecs
import contextlib
import json
import os
from pathlib import Path
import subprocess
import sys
import time

sys.path[:0] = [str(Path(__file__).resolve().parents[1]), str(Path(__file__).resolve().parents[1] / "local")]

from build_state import hold_lock

KINDS = ("light", "heavy", "card", "game", "timing")
HELD = "BATTLEPLAN_BLOOD_TICKET"
MADE = "timing ticket of "
LOCKS = []
LOOK_AGAIN = 0.5
SAY_AGAIN = 60


class Refused(Exception):
    """A command this tool will not run, with what to do instead."""


class Waiting:
    """Says at once what a command waits for, and again every minute."""

    def __init__(self, what):
        self.what, self.began = what, time.monotonic()
        self.next = self.began

    def say(self, reasons):
        now = time.monotonic()
        if now >= self.next:
            waited = f" ({(now - self.began) / 60:.0f} min so far)" if now - self.began >= SAY_AGAIN else ""
            print(f"Waiting for {self.what}{waited}: {'; '.join(reasons)}", file=sys.stderr, flush=True)
            self.next = now + SAY_AGAIN


@contextlib.contextmanager
def gate(folder):
    while (lock := hold_lock(folder / "gate")) is None:
        time.sleep(0.05)
    with lock:
        yield


def note(lock, request, state):
    lock.write(("\n" + json.dumps({**request, "state": state, "since": time.time()})).encode())
    lock.flush()


def dead(path):
    """Whether nobody has a ticket's file open any more; then it is gone. Windows refuses to delete an open file, but
    drops the lock on it with the process that took it."""
    if os.name != "nt":
        if (lock := hold_lock(path)) is None:
            return False
        lock.close()
    try:
        path.unlink(missing_ok=True)
    except PermissionError:
        return False
    return True


def last_word(path):
    """What a request's file says last, or None when nobody has it open. One that goes while it is read is looked at
    again: the copy of this tool in an older checkout deletes its file outside the gate."""
    while not dead(path):
        with contextlib.suppress(FileNotFoundError, PermissionError), open(path, "rb", buffering=0) as file:
            file.seek(1)
            return json.loads(file.read().splitlines()[-1])
        time.sleep(0.01)


def requests(folder):
    """The live requests by number, after the files of the others are gone. Call it inside the gate."""
    found = {int(path.stem): request for path in folder.glob("*.ticket") if (request := last_word(path)) and request["state"] != "done"}
    return dict(sorted(found.items()))


def described(request):
    since = time.strftime("%H:%M", time.localtime(request["since"]))
    verb = "holds" if request["state"] == "holds" else "waits for"
    return f"{request['who']} {verb} {'+'.join(request['kinds'])} since {since} for `{request['why']}` (pid {request['pid']})"


def in_the_way(number, kinds, others, room):
    """The requests that keep this one waiting: those that hold what it needs, and those that came earlier and want the
    same. Timing needs everything."""
    found = {}
    for other, request in others.items():
        theirs, holds = set(request["kinds"]), request["state"] == "holds"
        shared = theirs & set(kinds) & set(room)
        if "timing" in theirs | set(kinds):
            blocks = holds or other < number
        elif holds:
            blocks = any(sum(kind in one["kinds"] and one["state"] == "holds" for one in others.values()) >= room[kind] for kind in shared)
        else:
            blocks = other < number and bool(shared)
        if blocks:
            found[other] = request
    return found


def silence(quiet, others):
    """Why a quiet file made by hand keeps everybody waiting, or None. For one that a timing ticket made its ticket
    speaks, and when that is gone the file is removed. Windows PowerShell's `>` writes UTF-16."""
    try:
        said = quiet.read_bytes()
        text = said.decode("utf-16" if said.startswith((codecs.BOM_UTF16_LE, codecs.BOM_UTF16_BE)) else "utf-8-sig", "replace").strip()
    except FileNotFoundError:
        return None
    except OSError as error:
        text = str(error)
    if text.startswith(MADE):
        if not any("timing" in one["kinds"] and one["state"] == "holds" for one in others.values()):
            with contextlib.suppress(PermissionError):
                quiet.unlink(missing_ok=True)
        return None
    return f"{quiet} exists ({text or 'made by hand; whoever made it removes it'})"


def held():
    """The kinds of the ticket this process or one that started it holds."""
    return set(filter(None, os.environ.get(HELD, "").split(",")))


def covered(kinds):
    """Whether the ticket this command runs under is enough for it. One that is not is refused: two commands that each
    take a second ticket while they hold a first can wait for each other for ever."""
    mine = held()
    enough = mine | {"light"} | ({"heavy", "card"} if "timing" in mine else set())
    if mine and (missing := set(kinds) - enough):
        raise Refused(f"This runs under a {'+'.join(sorted(mine))} ticket and also needs {'+'.join(sorted(missing))}. "
                      f"Ask for all of them at once: python tools/blood.py ticket {','.join(sorted(mine | missing))} -- ...")
    return bool(mine)


@contextlib.contextmanager
def ticket(folder, kinds, who, why, room, quiet, *, plays_game=None):
    """Waits for its turn. What runs inside, here or in a command started with `run`, is covered by this ticket."""
    if covered(kinds):
        waiting = Waiting("the quiet to end")
        while "timing" not in held() and (quieted := silence(quiet, {})):
            waiting.say([quieted])
            time.sleep(LOOK_AGAIN)
        yield
        return
    request = {"kinds": sorted(kinds), "who": who, "why": why, "pid": os.getpid()}
    if plays_game is False:
        request["plays_game"] = False
    waiting = Waiting(f"a {'+'.join(request['kinds'])} ticket")
    with gate(folder):
        requests(folder)
        number = max((int(path.stem) for path in folder.glob("*.ticket")), default=0) + 1
        lock = hold_lock(folder / f"{number}.ticket")
        note(lock, request, "waits")
    try:
        while True:
            with gate(folder):
                others = {other: one for other, one in requests(folder).items() if other != number}
                reasons = [described(one) for one in in_the_way(number, kinds, others, room).values()]
                if quieted := silence(quiet, others):
                    reasons.insert(0, quieted)
                if not reasons:
                    if "timing" in kinds:
                        quiet.write_text(f"{MADE}{who} for `{why}`\n", encoding="utf-8")
                    note(lock, request, "holds")
                    break
            waiting.say(reasons)
            time.sleep(LOOK_AGAIN)
        os.environ[HELD] = ",".join(request["kinds"])
        LOCKS.append(lock)
        try:
            yield
        finally:
            LOCKS.pop()
            del os.environ[HELD]
    finally:
        with gate(folder):
            note(lock, request, "done")
            lock.close()
            silence(quiet, requests(folder))


@contextlib.contextmanager
def game_lock():
    """The lock every other tool and session on this computer takes before it starts the game. It stays when this
    process is killed, or when `run` could not stop what it started; whoever comes next removes it once that process is
    gone and no game runs."""
    import machine

    waiting = Waiting("the game")
    while (there := machine.game_lock()) is not None:
        if machine.remove_left_lock(Path(there["path"])):
            print("The game's lock was left by a run that is gone, and no game runs: removed", file=sys.stderr, flush=True)
            continue
        stale = "; it is stale: check that no game runs, then remove it" if there["stale"] else ""
        waiting.say([f"another session holds {there['path']}, last touched {there['ageSeconds']} s ago{stale}"])
        time.sleep(LOOK_AGAIN)
    with machine.GameLock() as lock:
        yield lock


def run(command, env, cwd=None, cores=None, everything=False, lock=None, memory=0):
    """Runs a command that keeps this process's ticket if this process dies, and returns its exit code unchanged.
    `cores` limits it to so many cores of two threads; `everything` waits for all it started, not only for itself. `memory`: the bytes that each
    process of it may take, on Windows.
    Ctrl+C stops all it started; the game's `lock` is kept when some of that runs on."""
    if os.name != "nt":
        limited = ["taskset", "-c", f"0-{2 * cores - 1}", *command] if cores else command
        return subprocess.call(limited, cwd=cwd, env=env, pass_fds=[lock.fileno() for lock in LOCKS])
    import msvcrt

    handles = [msvcrt.get_osfhandle(lock.fileno()) for lock in LOCKS]
    startup = subprocess.STARTUPINFO(lpAttributeList={"handle_list": handles})
    for handle in handles:
        os.set_handle_inheritable(handle, True)
    try:
        if not cores and not everything and not memory:
            return subprocess.call(command, cwd=cwd, env=env, startupinfo=startup)
        import machine

        job = machine.OwnedJob()
        try:
            if cores or memory:
                job.configure(affinity=(1 << 2 * cores) - 1 if cores else 0, priority=0x20, kill_on_close=False, memory=memory)
            code = job.start(command, cwd=cwd, env=env, startupinfo=startup).wait()
            waiting = Waiting("what the command started")
            while everything and job.active():
                waiting.say([f"{job.active()} of its processes still run"])
                time.sleep(LOOK_AGAIN)
            return code
        except BaseException:
            job.terminate()
            if not job.wait_empty(30) and lock:
                lock.keep = True
                print(f"{job.active()} of its processes could not be stopped: {lock.path} stays until somebody has ended them and removes it", file=sys.stderr)
            raise
        finally:
            job.close()
    finally:
        for handle in handles:
            os.set_handle_inheritable(handle, False)
