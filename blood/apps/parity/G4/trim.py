"""trim.py TAPE LOG OUT: cuts a tape and a log of the app behind the last time the app wrote how things stand, because the program may have
ended in the middle of a line. OUT gets app.tape and app.log."""
from pathlib import Path
import sys

tape, log, out = Path(sys.argv[1]).read_bytes().split(b"\n"), Path(sys.argv[2]).read_bytes().split(b"\n"), Path(sys.argv[3])
last = max(at for at, line in enumerate(tape[:-1]) if line.startswith(b"V "))
end = last + 1
while end < len(tape) - 1 and tape[end].startswith(b"N "):
    end += 1
times = sum(line.startswith(b"V ") for line in tape[:end])
standing = [at for at, line in enumerate(log) if line.startswith(b"# hour ")]
out.mkdir(parents=True)
(out / "app.tape").write_bytes(b"\n".join(tape[:end]) + b"\n")
(out / "app.log").write_bytes(b"\n".join(log[:standing[times - 1] + 1]) + b"\n")
print(f"{end} lines, {sum(line.startswith(b'F ') for line in tape[:end])} pictures, {sum(line.startswith(b'B ') for line in tape[:end])} blocks, {standing[times - 1] + 1} lines of log")
