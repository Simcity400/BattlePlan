# 0007. Use Boat for Linux builds on request

Development uses local Cargo and its [shared cache](1001-local-build-cache.md) by default. When the user asks for Boat, run the helper from the worktree with a signed-in Boat CLI.

```sh
python tools/boat.py clippy -p widget-breakdown --all-targets --no-deps
python tools/boat.py test -p widget-breakdown --lib -- a_part_at_two_thirds_opens_in_its_place_and_closes_only_below_sixty_two_percent
python tools/boat.py build --release -p app-shell
python tools/boat.py headless --script smoke.steps --out captures/boat-shot
```

Builds and named tests run on Linux. Add `--out <directory>` to a binary build to download its Linux executable. For a headless capture, save `[{"frames":{"count":2,"dt":0.016}}]` as `smoke.steps` in the worktree. The command returns `shot.png` and `snapshot.json`. The [CI Linux package set](../../tools/ci.toml) determines which crates can run. Windows hooks, the collector and runs needing the game installation stay local.

Clippy and named tests use default sandboxes. Release builds and headless runs use large sandboxes. Lanes reuse sandboxes of the requested size from the same snapshot, currently `battleplan-f2e8855af6`. They prefer a live sandbox, resume a stopped one or clone the image, then sync the current worktree. Each start uses `--no-env`. Only Git-visible source files enter the upload, after the game-content checks. Sandbox caches are separate from the local mbx cache.

The current plan values an hour on a default machine at $0.036 and on a large machine at $0.072. The helper renews the lease during work and leaves five minutes for reuse. Run `boat usage <sandbox-id>` for cumulative metered cost, including idle time. The helper prints the ID and logs timings under `boat-linux` in the Git common directory.
