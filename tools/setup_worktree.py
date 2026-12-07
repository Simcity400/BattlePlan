"""Queue a fresh worktree for the shared build cache warmer."""
import os
import sys
from pathlib import Path

import cache_warmer

ROOT = Path(__file__).resolve().parents[1]


def warm(root, spawn=cache_warmer.spawn_detached, environ=os.environ):
    """Queues `root`'s commit for the build cache warmer and starts it in `environ`; a problem is
    printed, never a setup failure."""
    try:
        cache_warmer.enqueue(root, "HEAD")
        print(cache_warmer.start(root, spawn, environ))
    except (cache_warmer.Refused, cache_warmer.GitError, OSError) as error:
        print(f"build cache warmer not started: {error}", file=sys.stderr)


if __name__ == "__main__":
    warm(ROOT)
