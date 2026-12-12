# 0007. Boat builds Windows binaries

Boat runs cargo-xwin on a Linux sandbox with clang-cl, lld-link and the Windows SDK. Clippy, release builds and test compilation target `x86_64-pc-windows-msvc`. The shared snapshot `battleplan-f2e8855af6` contains cargo-xwin 0.23.1 and its populated xwin cache. The toolchain comes from the worktree's Rust toolchain file. The setup script installs the cross tools and fills the SDK cache when an image needs them.

Use the scheduler for development. Three local Cargo commands can run at once by default. `python tools/cargo.py config` shows the shared cap and Boat switch. Set them with `config cap N` and `config boat on` or `config boat off`. Boat overflow starts disabled. From the worktree root, supported package clippy commands and Windows release builds selecting a binary can spill when local slots are full. Use `--portable` before the Cargo arguments to identify a source-only named test or a release build whose required products are Windows executables, DLLs and symbols. A spilled build downloads those products to `target/release`. Use `--local` when a command needs machine-specific inputs, environment or Cargo intermediates. See [the local build cache](1001-local-build-cache.md).

When the user requests Boat directly, use the helper with a signed-in Boat CLI.

```sh
python tools/boat.py clippy -p collector --all-targets --no-deps
python tools/boat.py test -p widget-heat --lib -- a_part_at_two_thirds_opens_in_its_place_and_closes_only_below_sixty_two_percent
python tools/boat.py build --release -p app-shell --bin battleplan --out artifacts
python tools/boat.py build --release -p recorder -p collector --out artifacts
python tools/boat.py headless --script smoke.steps --out captures/boat-shot
```

A direct build with `--out` verifies the bundle and individual file checksums and writes the Windows products in the requested directory. For both direct and spilled builds, the helper places the pinned `dxcompiler.dll` and `dxil.dll` beside the binaries. It uses CI's shader compiler cache and runs the pinned PowerShell installer on a cache miss (`pwsh` on non-Windows hosts).

Boat compiles named tests with `cargo xwin test --no-run`. The helper downloads the test programs and runs the requested filter on Windows from the package directory. Tests that need paths baked into the executable at compile time need a local build. Running the game, opening the Windows app, attaching the recorder and reading local recordings or captures all stay local. The explicit headless command runs the native sandbox renderer for a Git-visible script and returns `shot.png` and `snapshot.json`.

Clippy and test builds use default sandboxes. Release builds and headless captures use large sandboxes. Lanes reuse sandboxes of the requested size from the same snapshot. They prefer a live sandbox, resume a stopped one or clone the image, then sync the worktree. Clippy and tests spread over free default sandboxes. Builds and headless captures from every worktree queue for one large sandbox, the one the last of them used: a build already uses all of a machine's cores, and the warm build tree and compile cache on that machine save more time than a second, cold machine would. A job takes another large sandbox only when that one cannot serve it (no room, still finishing an interrupted job, or Boat will not resume it). Each start uses `--no-env`. Only Git-visible source files enter the upload after the game-content checks. Sandbox caches are separate from the local mbx cache.

The current plan values an hour on a default machine at $0.036 and on a large machine at $0.072. The helper renews the lease during work and leaves five minutes for reuse. Run `boat usage <sandbox-id>` for cumulative metered cost, including idle time. The helper prints the ID and logs timings under `boat` in the Git common directory.
