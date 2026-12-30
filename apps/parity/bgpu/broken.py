"""Mistakes inside our graphics library, made on purpose (standard library only).

    python broken.py lay TREE                                      lays them into vendor/bgpu of another worktree, never of one that ships
    python broken.py run --program PARITY_BGPU --card NAME/BACKEND [--card ..]    asks a program that lies beside that library

Build the library there with `python tools/blood.py bgpu`. Each mistake waits for a size or a name that only `parity_bgpu broken` brings.
A program that ends, or never does, is a failure as much as a wrong texel."""
import argparse
import os
from pathlib import Path
import subprocess
import sys
import tempfile

CORE = "vendor/bgpu/pkg/bgpu-core/"
MISTAKES = (
    ("queue/write.blood", "    std.sync.Shared.with_mutex(d.link.locked, |mut l: Locked| {\n        try { put_buffer(",
     "    std.sync.Shared.with_mutex(d.link.locked, |mut l: Locked| {\n        let _ = 1u64 / (data.len() ^ 47_820)\n        try { put_buffer("),
    ("resource/buffer.blood", "        let i = add_buffer(mut l.state[0], mut l.gear[0], desc)\n", "        let _ = 1u64 / (desc.size ^ 47_824)\n        let i = add_buffer(mut l.state[0], mut l.gear[0], desc)\n"),
    ("command/encoder.blood", "    let from_ = e.tape.more.name(src.at, e.link.tag)\n    let to = e.tape.more.name(dst.at, e.link.tag)\n    e.push(.CopyBuffers",
     "    let _ = 1u64 / ((size ?? 0) ^ 47_828)\n    let from_ = e.tape.more.name(src.at, e.link.tag)\n    let to = e.tape.more.name(dst.at, e.link.tag)\n    e.push(.CopyBuffers"),
    ("command/render_pass.blood", "desc: RenderPassDescriptor) -> RenderPass {\n", "desc: RenderPassDescriptor) -> RenderPass {\n    assert desc.label != \"breaks\"\n"),
)
HOWS = ("write", "buffer", "copy", "pass")


def lay(tree):
    for name, old, new in MISTAKES:
        path = tree / CORE / name
        text = path.read_bytes().decode()
        if text.count(old) != 1:
            sys.exit(f"{name}: the place of the mistake is there {text.count(old)} times")
        path.write_bytes(text.replace(old, new).encode())


def run(program, cards):
    failed = 0
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as home:
        homes = {name: home for name in ("LOCALAPPDATA", "APPDATA", "BATTLEPLAN_CACHE")}
        for card in cards:
            name, _, backend = card.partition("/")
            for how in HOWS:
                try:
                    done = subprocess.run([str(program), "broken", how], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=60,
                                          env={**os.environ, **homes, "WGPU_ADAPTER_NAME": name, "WGPU_BACKEND": backend})
                    code, told = done.returncode, [line[:500] for line in (done.stdout + done.stderr).splitlines() if not line.startswith("wgpu ")]
                except subprocess.TimeoutExpired:
                    code, told = "none within a minute", []
                passed = code == 0 and any(line.startswith("PASS") for line in told)
                failed += not passed
                print(f"{'PASS' if passed else 'FAIL'} {card}: broken {how}: exit {code}", *(f"    {line}" for line in told[:6]), sep="\n", flush=True)
    print(f"{failed} FAILED" if failed else "ALL PASS")
    return failed > 0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("what", choices=("lay", "run"))
    parser.add_argument("tree", type=Path, nargs="?")
    parser.add_argument("--program", type=lambda text: Path(text).resolve())
    parser.add_argument("--card", action="append", default=[])
    ask = parser.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")
    if ask.what == "lay":
        return lay(ask.tree)
    if not ask.card or any(not card.strip() for card in ask.card):
        parser.error("run needs at least one --card NAME/BACKEND")
    if ask.program is None or not ask.program.is_file():
        parser.error("run needs --program pointing to the built parity program")
    return run(ask.program, ask.card)


if __name__ == "__main__":
    sys.exit(main())
