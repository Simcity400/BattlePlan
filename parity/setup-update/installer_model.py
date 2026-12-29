"""Walk the Windows setup state machine, using the instructions from makensis /PPO.

A state denotes a set of concrete directories. A private stage is absent, partial
or ready (one of the two kinds). An interrupted cleanup is another partial stage.
Earlier stages that resisted cleanup are inert: setup never promotes one of
them or reuses a name. An open transaction has the old live names until commit.
Check that assertion at each instruction, distinguishing even two builds of
the same kind. Detached handles after commit cannot change the new names.

The guard can be free, extracting a stage, switching names (including removal),
or cleaning up after commit. Last is the operation that Retry repeats. A start
can hold the app open. A reader may allow publication, a writer can block it.
For file identity within these classes the file probe tries every actual name.
"""
from collections import Counter, deque
from dataclasses import asdict, dataclass, replace
import json
import re

EMPTY = "absent"
GENERATIONS = (EMPTY, "rust", "blood")
COMMANDS = ("update", "downgrade", "remove", "retry", "start")
COMMON = "battleplan.exe battleplan-cli.exe battleplan-recorder.exe collector.dll dxcompiler.dll dxil.dll LICENSE THIRD-PARTY-NOTICES.txt".split()
GRAPHICS = ["SDL3.dll", "wgpu_native.dll"]
NAMES = set(COMMON + GRAPHICS + ["uninstall.exe"])
LISTING = {"InstallLocation", "UninstallString", "QuietUninstallString", "DisplayName",
           "DisplayVersion", "Publisher", "DisplayIcon", "NoModify", "NoRepair", "EstimatedSize"}


def image(kind, age):
    if kind == EMPTY:
        return {}
    names = COMMON + (GRAPHICS if kind == "blood" else [])
    return dict.fromkeys([*names, "uninstall.exe"], (kind, age))


def verify_instructions(body, old, goal):
    """Cut before and after each parsed instruction. An abandoned transaction
    drops its private names. No abandonment may require another successful write.
    """
    original = image(old, "old")
    expected = image(goal, "new")
    visible = original.copy()
    staged, flushed = {}, set()
    flushing = None
    started = in_stage = extracting = False
    transaction = None
    registered = set(LISTING) if old != EMPTY else set()
    key_open = False
    published = False
    checked = 0
    for line in body.splitlines():
        code = line.strip()
        if code.startswith("StrCpy $INSTDIR "):
            in_stage = code == "StrCpy $INSTDIR $BpStage"
        elif code.startswith("SetOutPath "):
            extracting = code == 'SetOutPath "$INSTDIR"' and in_stage
        elif code.startswith(('File "', 'WriteUninstaller "')):
            if code.startswith("File "):
                assert extracting, ("writing outside the stage", code)
            else:
                assert code == 'WriteUninstaller "$BpStage\\uninstall.exe"'
            name = code.rsplit("\\", 1)[1].strip('"')
            assert name in expected and name not in staged
            staged[name] = expected[name]
        elif '::CreateFileW(w "$BpStage\\' in code:
            flushing = code.split("\\", 1)[1].split('"', 1)[0]
        elif "::FlushFileBuffers(" in code:
            assert flushing in staged
            flushed.add(flushing)
            flushing = None
        elif "nsExec::Exec " in code and " --help" in code:
            assert staged == expected and flushed == expected.keys()
            started = True
        elif "::CreateTransaction(" in code:
            assert transaction is None and not published
            assert not in_stage and (goal == EMPTY or started)
            transaction = visible.copy()
        elif "::CommitTransaction(" in code:
            assert transaction is not None and "p $BpTransaction)" in code
            assert not key_open and registered == (LISTING if expected else set()), (old, goal, "registration at commit", registered)
            visible, transaction = transaction, None
            published = True
        elif "::RegCreateKeyTransactedW(" in code or "::RegOpenKeyTransactedW(" in code:
            assert transaction is not None and "p $BpTransaction," in code and not key_open
            assert 'w "$BpAppKey"' in code
            key_open = True
        elif "::RegSetValueExW(" in code or "::RegDeleteValueW(" in code:
            assert key_open and transaction is not None
            name = re.search(r'W\(p \$BpListing, w "([^"]+)"', code)[1]
            assert name in LISTING, name
            if "::RegSetValueExW(" in code:
                assert transaction == original, "registration must precede file replacement"
                registered.add(name)
            else:
                assert not transaction, "registration must outlast the last file"
                registered.discard(name)
        elif "::RegCloseKey(" in code and "i .r0" in code:
            assert key_open and "p $BpListing)" in code
            key_open = False
        elif "::MoveFileTransactedW(" in code:
            assert registered == LISTING and not key_open, (old, goal, "unlisted replacement")
            source, target = re.search(r'w "\$BpStage\\([^"]+)", w "\$INSTDIR\\([^"]+)"', code).groups()
            assert transaction is not None and source == target and source in staged
            assert "p $BpTransaction)" in code
            transaction[target] = staged.pop(source)
        elif "::DeleteFileTransactedW(" in code:
            name = re.search(r'w "\$INSTDIR\\([^"]+)"', code)[1]
            assert transaction is not None and name in NAMES and "p $BpTransaction)" in code
            transaction.pop(name, None)
        elif code.startswith('Delete "$INSTDIR\\'):
            name = code.split("\\", 1)[1].strip('"')
            if name not in NAMES:
                continue
            visible.pop(name, None)
        elif code.startswith(("Rename ", "CopyFiles ", "FileOpen ")) and "$INSTDIR" in code:
            raise AssertionError(("unmodelled live write", code))
        else:
            continue
        wanted = expected if published else original
        if visible != wanted:
            broken = sorted(key for key in NAMES if visible.get(key) != wanted.get(key))
            raise AssertionError((old, goal, "interruption after", code, "wrong live files", broken))
        checked += 1
    assert published and transaction is None and visible == expected and not staged, (old, goal, visible)
    return checked


@dataclass(frozen=True)
class State:
    live: str
    stage: str = ""
    phase: str = "idle"
    last: str = ""
    held: str = ""


def committing(s):
    """Successful publication drops all live-name locks, including old readers."""
    assert s.phase == "transaction" and s.held not in ("writer", "running")
    return State(s.last, stage=s.stage if s.last == EMPTY else "", phase="cleanup", last=s.last)


def choices(s):
    """Every edge is one externally observable action, including split actions
    which let a second process enter at any phase of the first. Rejected actions
    are self-loops. A late handle can appear even after the preflight wait.
    """
    busy = s.phase != "idle"
    yield "start", replace(s, held="running") if not busy and s.live != EMPTY and not s.held else s
    yield "close", replace(s, held="")
    if s.live != EMPTY and not s.held:
        yield "open reader", replace(s, held="reader")
        yield "open writer", replace(s, held="writer")
    # Old, non-transactional setup is not handed the live directory.
    yield "legacy downgrade", s
    for action, target in (("update", "blood"), ("downgrade", "rust"), ("remove", EMPTY), ("retry", s.last)):
        if busy or not target or (target == EMPTY and s.live == EMPTY):
            yield action, s
            continue
        # A file held at preflight refuses the operation. A reader that can
        # coexist with the switch is also allowed to reach commit.
        if s.held:
            yield action + " blocked", replace(s, last=target)
        if s.held in ("writer", "running"):
            continue
        stage = s.stage if target == EMPTY else "ready " + target
        pending = replace(s, phase="transaction", last=target, stage=stage)
        if target != EMPTY:
            partial = replace(pending, stage="partial " + target)
            yield action + " extracting", replace(partial, phase="extracting")
            yield action + " interrupted extraction", replace(partial, phase="idle")
            yield action + " failed start", replace(s, stage="", last=target)
        yield action + " pending", pending
        yield action + " interrupted", replace(pending, phase="idle")
        yield action + " full", replace(s, stage=s.stage if target == EMPTY else "", last=target)
        if s.live != EMPTY:
            # A new handle opened after the wait can abort the transaction.
            # When it closes, the user can retry the preceding operation.
            yield action + " locked", replace(s, last=target, stage=s.stage if target == EMPTY else "")
        yield action + " committed", committing(pending)
        yield action + " exit after commit", replace(committing(pending), phase="idle")
        yield action, replace(committing(pending), phase="idle", stage="")
    if busy:
        yield "exit", replace(s, phase="idle")
        if s.phase == "extracting":
            yield "staged", replace(s, phase="transaction", stage="ready " + s.last)
        if s.phase == "transaction":
            yield "rollback", replace(s, phase="idle", stage=s.stage if s.last == EMPTY else "")
            if s.held not in ("writer", "running"):
                yield "commit", committing(s)
        if s.phase == "cleanup":
            yield "finish", replace(s, phase="idle", stage="")


def worst_removals(edges, old):
    """Find depth-four histories with maximum repeated preparation of the
    other generation, a removal cut or lock, and no space for the next write.
    Keep one longest history per removal outcome.
    """
    change = "update" if old == "rust" else "downgrade"
    pending = [(State(old), [])]
    found = {}
    while pending:
        state, history = pending.pop()
        for action, end in edges[state].items():
            if action not in (change + " interrupted", "remove interrupted", "remove locked",
                              "remove exit after commit", "remove", change + " full"):
                continue
            path = history + [(action, end)]
            if action == change + " full":
                if history and history[-1][0].startswith("remove"):
                    outcome = history[-1][0]
                    if len(path) > len(found.get(outcome, [])):
                        found[outcome] = path
            elif len(path) < 4 and (not history or history[-1][0] == change + " interrupted"):
                pending.append((end, path))
    assert set(found) == {"remove", "remove locked", "remove interrupted", "remove exit after commit"}
    return found.values()


def graph():
    """Saturate the state set first. This includes states that need a prefix
    longer than four actions to reach from an empty installation.
    """
    queue = deque(State(kind) for kind in GENERATIONS)
    edges = {}
    while queue:
        state = queue.popleft()
        if state in edges:
            continue
        paths = list(choices(state))
        edges[state] = dict(paths)
        assert len(paths) == len(edges[state])
        for action, next_state in paths:
            assert next_state.live in GENERATIONS
            if state.phase != "idle" and action in COMMANDS:
                assert next_state == state, (state, action, next_state)
            if next_state.live != state.live:
                assert next_state.live == next_state.last
                assert state.held not in ("running", "writer")
                assert action == "commit" or action.split()[0] in ("update", "downgrade", "remove", "retry")
            if next_state.live == EMPTY:
                assert not next_state.held
            if next_state not in edges:
                queue.append(next_state)
    return edges


def command_orders(edges):
    """Follow the five user commands alone. Keep all their possible outcomes
    together, so a failed write and a successful update count as one order.
    """
    moves = {
        s: {cmd: {end for action, end in paths.items() if action.split()[0] == cmd} for cmd in COMMANDS}
        for s, paths in edges.items()
    }
    orders = [0] * 4

    def visit(states, depth):
        for cmd in COMMANDS:
            after = set()
            for state in states:
                assert moves[state][cmd], (state, cmd)
                after.update(moves[state][cmd])
            orders[depth] += 1
            if depth + 1 < len(orders):
                visit(after, depth + 1)

    for state in edges:
        visit({state}, 0)
    return orders


def walk(plans, out):
    """Count all paths, retaining multiplicity when two orders meet. Each
    edge that changes a generation has its instruction-level proof above.
    """
    cuts = 0
    for old in GENERATIONS:
        for kind in ("rust", "blood"):
            install, remove = plans[kind]
            cuts += verify_instructions(install, old, kind)
            # Even an uninstaller copied before the last upgrade can run.
            cuts += verify_instructions(remove, old, EMPTY)
    edges = graph()
    commands = command_orders(edges)
    counts = Counter({s: 1 for s in edges})
    orders = []
    for _ in range(4):
        after = Counter()
        for state, count in counts.items():
            for end in edges[state].values():
                after[end] += count
        counts = after
        orders.append(sum(counts.values()))
    ids = {s: i for i, s in enumerate(edges)}
    states = [{**asdict(s), "actions": {a: ids[t] for a, t in transitions.items()}} for s, transitions in edges.items()]
    report = {"states": states, "commands": commands, "orders": orders}
    (out / "orders.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"PASS {cuts} file operation cuts, {len(states)} states, user orders at depths 1..4: {commands}, total {sum(commands)}", flush=True)
    print(f"PASS including lock, exit, recovery and failure outcomes at depths 1..4: {orders}, total {sum(orders)}", flush=True)
    return edges
