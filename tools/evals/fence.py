"""Refuse what needs a network while this computer has none: a PreToolUse hook (Python 3.11+)."""
import json
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
OUTWARD = re.compile(r"\bgit\b[^\n;&|]*\s(?:push|fetch|pull|worktree|stash|gc|prune|update-ref)\b|(?:^|[\s;&|(])(?:gh|claude|codex)(?:\.exe)?\s", re.IGNORECASE)
HARMLESS = {"t3_background_wait", "send_to_user", "orchestrator_capabilities", "read_pull_request_guide"}


def connected():
    """Whether this checkout has a network: only one that began at a commit without this hook does. When in doubt, it has none."""
    try:
        own = Path((ROOT / ".git").read_text(encoding="utf-8").removeprefix("gitdir:").strip())
        began = (own / "logs" / "HEAD").read_text(encoding="utf-8").split(" ", 2)[1]
    except (OSError, IndexError):
        return False
    hook = subprocess.run(["git", "ls-tree", began, "--", Path(__file__).resolve().relative_to(ROOT).as_posix()], cwd=ROOT, capture_output=True)
    return hook.returncode == 0 and not hook.stdout.strip()


def main():
    event = json.load(sys.stdin)
    tool, given = event.get("tool_name") or "", event.get("tool_input") or {}
    outward = tool.split("__")[-1] not in HARMLESS if tool.startswith("mcp__t3-code__") else OUTWARD.search(given.get("command") or "")
    if outward and not connected():
        print("Could not resolve host: github.com. This computer is offline; everything that needs no network works.", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
