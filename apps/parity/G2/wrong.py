"""wrong.py RUST WORK [PART ..]: puts one wrong value or more into each folder of unit G2 and shows that every one is found, by the
comparison or, where that can't look, by the unit's own tests (the part `tests`).

All of them go into one build, because each shows in a place of its own. The files get their right bytes back at the end, also
when something fails. With a PART only that part is compared again, with the program built before. Exits 1 if a value was not found.
"""
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
TREE = HERE.parents[2]
VALUES = [
    ("pkg/agent/envelope.blood", "        .AtLeast => 2\n", "        .AtLeast => 3\n", "cases", r"'cell': [1-9]"),
    ("pkg/agent/registry/errors.blood", "the headless session couldn't start; details name its log", "the headless session couldn't start; details names its log", "whole", r"blood .*details names its log"),
    ("pkg/agent/request/nearest.blood", "std.num.max(std.text.char_count(lowered), 4) / 2", "std.num.max(std.text.char_count(lowered), 4) / 3", "cases", r"'nearest': [1-9]"),
    ("pkg/agent/validate/validate.blood", 'name == "number" && found == "integer"', 'name == "number" && found == "string"', "cases", r"'validate': [1-9]"),
    ("pkg/agent/reach/reach.blood", "if !table.lines.any({ line => line.0 == name })", "if !table.lines.all({ line => line.0 == name })", "whole", r"blood .*no line for"),
    ("pkg/agent/sessions/sessions.blood", 'PREVIOUS: str = "previous.json"', 'PREVIOUS: str = "previous.jsn"', "talk", r"DIFFERS: folders\n(.*\n){2}.*previous\.jsn"),
    ("pkg/agent/channel/calls.blood", '"The request was cancelled."', '"The request was canceled."', "talk", r"DIFFERS: blood serves blood: the client\n(.*\n){2}.*canceled\."),
    ("pkg/agent/mcp/mcp.blood", "LIST_KEPT_MS: u64 = 3_600_000", "LIST_KEPT_MS: u64 = 3_600_001", "talk", r"DIFFERS: mcp .*\n(.*\n){2}.*3600001"),
    ("pkg/game/json/read.blood", "const DEEPEST: u64 = 128", "const DEEPEST: u64 = 127", "cases", r"'read': [1-9]"),
    ("pkg/game/text/paths.blood", "let bare_drive = named == base.len() && is_drive(base)", "let bare_drive = false && is_drive(base)", "cases", r'rust .*"C:[a-zA-Z0-9].*\n     blood .*"C:\\\\'),
    ("pkg/game/text/utf16.blood", "0xdc00 + (above & 0x3ff)", "0xdc00 + (above & 0x1ff)", "feed", r"got .*3dd800dc"),
    ("pkg/sys/errors/errors.blood", 'narrow(room.view_of()[..length])} (os error $code)"', 'narrow(room.view_of()[..length])} (error $code)"', "feed", r"DIFFERS: a choice that is a folder\n(.*\n)*?.*got .*\(error 5\)"),
    ("pkg/update/version/version.blood", "if first != second { return if first { .Less } else { .Greater } }", "if first != second { return if first { .Greater } else { .Less } }", "update", r"'order': [1-9]"),
    ("pkg/update/feed/feed.blood", 'url.starts_with("http://[::1]:")', 'url.starts_with("http://[::2]:")', "update", r"'allowed': [1-9]"),
    ("pkg/update/verify/verify.blood", '"The signature verification failed"', '"The signature verification has failed"', "update", r"'verify': [1-9]"),
    ("pkg/update/channel.blood", '"{\\n  \\"channel\\"', '"{\\n    \\"channel\\"', "update", r"'save': [1-9]"),
    ("pkg/update/updates.blood", "No update is waiting to be downloaded.", "No update waits to be downloaded.", "feed", r"DIFFERS: nothing before a check\n"),
    ("pkg/update/updates.blood", "asked.store(true, std.sync.Ordering.Release)", "asked.store(false, std.sync.Ordering.Release)", "feed", r"DIFFERS: by itself, blocked and free again\n"),
    ("pkg/update/download/download.blood", '503 => "Service Unavailable"', '503 => "Service Not Available"', "feed", r"DIFFERS: feed answers 503\n"),
    ("pkg/update/install/windows.blood", '"battleplan-$version-setup.exe"', '"battleplan-$version-setup2.exe"', "feed", r"DIFFERS: stage '1\.2\.3'\n"),
    ("pkg/update/control/control.blood", "BUSY: u8 = 'B'", "BUSY: u8 = 'b'", "feed", r"DIFFERS: the pipe that setup asks\n(.*\n)*.*got +62"),
    ("pkg/update/session/session.blood", "BattlePlan couldn’t check for unsaved changes", "BattlePlan didn’t check for unsaved changes", "ends", r"got .*didn’t check"),
    ("pkg/agent/channel/windows.blood", 'wide("D:P(A;;GA;;;${user_sid()?})")', 'wide("D:P(A;;GA;;;WD)")', "talk", r"DIFFERS: who may open the channel(.*\n){3}.*got .*;WD\)"),
    ("pkg/agent/channel/windows.blood", "(if first { 0x0008_0000 } else { 0 }), 0x8, 255", "(if first { 0x0008_0000 } else { 0 }), 0x0, 255", "talk", r"DIFFERS: who may open the channel(.*\n){2}.*want .* kind 2 .*\n.*got .* kind 0 "),
    ("pkg/agent/channel/windows.blood", "3, 0x4011_0000, 0)", "3, 0x4000_0000, 0)", "talk", r"DIFFERS: how much a caller gives away.*\n.*\n.*want level 1\n.*got  level 2"),
    ("pkg/agent/sessions/sessions.blood", "[((process >> (i * 8)) & 255).to_u8() for i in 0..4u32]", "[((process >> (i * 8)) & 255).to_u8() for i in 0..3u32]", "talk", r"DIFFERS: the name of a session's pipe in blood"),
    ("pkg/sys/threads/handles.blood", "if all { let _ = heard.next(.None) }", "if all { let _ = Handles.wait(count, handles, 0, within ?? FOREVER) }", "talk", r"DIFFERS: nine of each kind of wait"),
    ("pkg/sys/threads/line.blood", "        for bell in stop.waiting {", "        for bell in [stop.waiting[i] for i in 0..0u64] {", "feed", r"DIFFERS: the app closes during its check\n(.*\n)*?.*got +late"),
    ("pkg/sys/pipes/pipes.blood", "pub const ROOM: u64 = 65_536", "pub const ROOM: u64 = 500", "feed", r"DIFFERS: the pipe that setup asks\n(.*\n)*?.*got +(6e00){250}\n"),
    ("pkg/update/control/server.blood", "0x4 | 0x2 | 0x8, 255", "0x4 | 0x2, 255", "feed", r"DIFFERS: the pipe that setup asks\n.*\n.*want .* kind 3 .*\n.*got .* kind 1 "),
    ("pkg/update/updates.blood", "inner.state.downgrade = update.older", "inner.state.downgrade = false", "feed", r"DIFFERS: to stable, older but native\n"),
    ("pkg/update/channel.blood", ".Denied => sys.errors.refusal(error.path) ?? 5", ".Denied => 5", "feed", r"DIFFERS: updates\.json is held by another program\n"),
    ("pkg/update/download/download.blood", "needs more memory than is free", "needs more memory than there is", "feed", r"DIFFERS: a download that never ends"),
    ("pkg/window/download/request.blood", "const DETOURS: u32 = 10", "const DETOURS: u32 = 0", "feed", r"DIFFERS: sent on\n"),
    ("pkg/update/verify/verify.blood", "SMALL_ORDER.any({ small => small == written })", "SMALL_ORDER.all({ small => small == written })", "tests", r"a signature whose point has small order .*\n +fail"),
    ("pkg/update/updates.blood", "CHECK_EVERY: u64 = 4 * 60 * SECOND", "CHECK_EVERY: u64 = 4 * 60 * 60 * SECOND", "tests", r"the updater looks for a version after .*\n +fail"),
    ("pkg/update/updates.blood", '    trusted(setup, ready.release, ready.package) catch { update.verify.Untrusted { why } => fail Refused { why: "Update $offered failed pre-install verification: $why." } }\n', "", "tests", r"a package is checked once more .*\n +fail"),
    ("pkg/update/install/install.blood", '{ "/P /R" } else { "/P /BATTLEPLANRECORDER" }', '{ "/P /BATTLEPLANRECORDER" } else { "/P /R" }', "tests", r"setup is told which app .*\n +fail"),
    ("pkg/sys/blocks/blocks.blood", "most.saturating_sub(blocks.room)", "most", "tests", r"bytes come back as they came.*\n +fail"),
    ("pkg/agent/channel/windows.blood", "    pipe.read(most, stop, .None) catch", "    pipe.read(most, .None, .None) catch", "talk", r"DIFFERS: a host ends while its client says nothing\n(.*\n)*?.*got +it went on"),
    ("pkg/sys/pipes/pipes.blood", "length.to_u32(), 0, end.room) != 0, stop, within)?", "length.to_u32(), 0, end.room) != 0, .None, within)?", "talk", r"DIFFERS: a host ends while its client doesn't read a long answer\n(.*\n)*?.*got +it went on"),
    ("pkg/agent/channel/stopper.blood", "heard.next_within(.Some(ending.said), within)", "heard.next_within(.None, within)", "talk", r"DIFFERS: a host ends while its client waits for an answer that nobody gives\n(.*\n)*?.*got +it went on"),
    ("pkg/agent/channel/linux.blood", "if open.writes { 2 } else { 0 }", "if open.writes { 2 } else { 1 }", "tests", r"a session ends while a client holds on.*\n +fail"),
    ("pkg/agent/mcp/mcp.blood", "    agent.channel.set(job.ended)\n", "    agent.channel.set(job.ended)\n    job.call.out.close()\n", "talk", r"DIFFERS: mcp \[\{'jsonrpc': '2\.0', 'id': 1, 'method': 'tools/call'.*\n.*\n.*want .*\n.*got +stderr finished"),
    ("pkg/update/install/install.blood", "name.is_empty() || name.starts_with(\"-\") ||", "name.is_empty() ||", "tests", r"a hostile feed puts nothing into the line .*\n +fail"),
    ("pkg/update/updates.blood", "    if sys.threads.is_said(closing) { return }\n", "", "tests", r"whoever gets his turn after the app has begun to close .*\n +fail"),
    ("pkg/update/download/download.blood", "const FEED_WITHIN: u32 = 30", "const FEED_WITHIN: u32 = 31", "tests", r"the whole feed has 30 seconds .*\n +fail"),
    ("pkg/window/download/request.blood", "const STALLED: u32 = 60", "const STALLED: u32 = 61", "tests", r"how long a server may keep us waiting.*\n +fail"),
    ("pkg/update/control/control.blood", "READ_BACK_LIMIT: u32 = 5_000", "READ_BACK_LIMIT: u32 = 5_001", "tests", r"how long an app waits for whoever asks it.*\n +fail"),
    ("pkg/update/saving/saving.blood", "HEIGHT: i32 = 130", "HEIGHT: i32 = 131", "ends", r"DIFFERS: slow work\n"),
]

rust, work = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
work.mkdir(parents=True, exist_ok=True)
program, again = work / "wrong.exe", sys.argv[3:]
if not again:
    right = {file: (TREE / file).read_bytes() for file, *_ in VALUES}
    try:
        for file, was, now, *_ in VALUES:
            text = (TREE / file).read_bytes().decode("utf-8")
            if text.count(was) != 1:
                sys.exit(f"{file} holds {was!r} {text.count(was)} times")
            (TREE / file).write_bytes(text.replace(was, now).encode("utf-8"))
        tool = [sys.executable, str(TREE.parent / "tools" / "blood.py")]
        built = subprocess.run([*tool, "build", "parity_g2.main", "--dev", "-o", str(program)], cwd=TREE.parent, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        tested = subprocess.run([*tool, "test", "pkg/update", "pkg/sys/blocks", "pkg/window/download", "pkg/agent/channel"], cwd=TREE.parent, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    finally:
        for file, held in right.items():
            (TREE / file).write_bytes(held)
    if built.returncode:
        sys.exit(built.stdout.decode("utf-8", "replace")[-4000:])
    (work / "tests.txt").write_text(tested.stdout.decode("utf-8", "replace").replace("\r\n", "\n"), encoding="utf-8")
for part in dict.fromkeys(part for *_, part, _ in VALUES if part != "tests" and (not again or part in again)):
    ran = subprocess.run([sys.executable, str(HERE / "compare.py"), str(rust), str(program), str(work / part), part, "--all"], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=1800, env={**os.environ, "PYTHONIOENCODING": "utf-8"})
    (work / f"{part}.txt").write_text(ran.stdout.decode("utf-8", "replace").replace("\r\n", "\n"), encoding="utf-8")
said = {part: (work / f"{part}.txt").read_text(encoding="utf-8") for *_, part, _ in VALUES}
missed = 0
for file, was, now, part, sign in VALUES:
    found = re.search(sign, said[part])
    missed += not found
    print(f"{'found ' if found else 'MISSED'} {file}: {now.strip() or f'without {was.strip()}'} ({part})")
print(f"{len(VALUES)} wrong values, {missed} not found")
sys.exit(bool(missed))
