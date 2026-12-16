# 1435. Fast parallel release builds and the Windows CLI shim

GitHub release candidates build on free 4-vCPU hosted runners. Building all four Windows artifacts serially on one `windows-latest` runner with `/SOLID lzma` NSIS compression took 119 minutes (121 minutes wall clock end-to-end). Splitting the build across parallel Linux cross-compilers, replacing the duplicate Windows CLI binary with a tiny shim, caching Cargo target directories, tuning ThinLTO without regressing runtime performance, and using fast multi-threaded packaging brings a candidate down to 13.7 minutes warm and 30.3 minutes cold (every build step still running full `opt-level = 3` and cross-crate ThinLTO).

## Windows CLI shim (`battleplan-cli`)

On Linux, `battleplan-cli` is a 28-byte symlink to `battleplan`. On Windows, `battleplan-cli.exe` must be a console-subsystem (CUI) executable so PowerShell and `cmd.exe` wait for it and observe its exit code, while `battleplan.exe` is a Windows-subsystem (GUI) executable so launching the desktop app never flashes a console window. Previously, `crates/app-shell` compiled both as separate `[[bin]]` targets, linking the entire ~280-crate GUI/map/wgpu graph twice (producing two ~238 MB executables and paying ~26 minutes of extra ThinLTO work on CI).

`crates/battleplan-cli` is now a standalone CUI shim (~311 KB, depending only on `windows-sys`) that shares the PE icon, version-info and manifest builder (`crates/app-shell/windows_res.rs`) so its shipped PE metadata matches W11 in `packaging/windows/shipped.json`. When invoked:

- It locates `battleplan.exe` beside itself (`current_exe().with_file_name("battleplan.exe")`), exiting 4 if missing.
- It waits for the command to handle console signals and forwards its exit code. The job uses `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` to end the command if the shim exits. `JOB_OBJECT_LIMIT_BREAKAWAY_OK` lets explicitly detached processes keep running, including a headless session, a requested window and the recorder.
- It spawns `battleplan.exe` with `BATTLEPLAN_CLI_SHIM=1` in the environment and inherits stdio and all arguments.
- `crates/app-shell/src/main.rs` checks `BATTLEPLAN_CLI_SHIM` (clearing it immediately before spawning threads or child processes) or an `argv[0]` stem of `battleplan-cli`, attaches to the parent console via `app_shell::console::attach()`, and dispatches `dev` or CLI subcommands identically to before. On Unix, the shim falls back to `CommandExt::exec`.

This cut `battleplan-cli.exe` from ~238 MB to 311 KB, eliminated a full second ThinLTO link, and reduced the Windows setup archive even with faster compression.

## Parallel Windows cross-compilation and SDK staging

Compiling Rust for `x86_64-pc-windows-msvc` on `windows-latest` is ~2.8× slower than cross-compiling on `ubuntu-24.04` even with Windows Defender exclusions, and serializing all targets on one runner made Windows the entire long pole.

`release-candidate.yml` now runs four build jobs in parallel on `ubuntu-24.04`:

1. `Linux x64 app and CLI` (`app-shell --bin battleplan`, shared by the `.deb` and `.AppImage`).
2. `Windows x64 app + CLI` (`app-shell --bin battleplan` + `battleplan-cli`).
3. `Windows x64 recorder` (`recorder-app --bin battleplan-recorder`).
4. `Windows x64 collector` (`collector` DLL).

Instead of downloading the Windows CRT and SDK from Microsoft's CDN on every cold run (5–11 minutes via `cargo xwin cache`), a short `Prepare Windows SDK` job on `windows-latest` runs beside `Name the version`, stages the runner's already-installed MSVC CRT and Windows 10 SDK headers/libs (`tools/release_cache.py stage-xwin`) into `.xwin-sdk`, and saves them via `actions/cache` with `enableCrossOsArchive: true` (63 s cold, 9 s warm). Each Linux cross-compile job restores `.xwin-sdk` in 2–4 s, creates lowercase and mixed-case `#include` symlinks on disk (`tools/release_cache.py lowercase-xwin`, avoiding slow per-file Clang VFS overlays), and wraps `clang-cl` with `/FIstring.h` and `/D_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH`.

The `Windows x64 setup` job on `windows-latest` downloads the three prebuilt binary artifacts and runs `package_release.py pack --prebuilt-dir`. It checks the extracted layout and CLI help, installs the package on the disposable runner, upgrades with a headless session running, tests migration from the previous installer, verifies uninstall preserves user data and runs the leak gate.

The `Linux packages` job takes the native executable and the same Windows artifacts. Both Linux formats carry `battleplan.exe`, `battleplan-recorder.exe` and `collector.dll` together under `proton/`. For the Windows game the native CLI invokes the Windows command handler through the game's Proton prefix with redirected standard streams. The native game recorder ships in the Linux executable. It launches the game as a child so it can sample that process under normal Linux permissions. Packaging waits for the four builds, which still compile in parallel.

## Caching across release candidates and publish

Each of the four build jobs caches its Cargo registry and target directory under a job- and profile-specific key (`release-v3-<slot>-<profile>-<lock/toolchain hash>-<commit>` with lock/toolchain and profile restore fallbacks). Before `cargo build`, `tools/ci.py times --target target` resets unchanged source mtimes so Cargo reuses cached crates across commits (ADR 1001). After a successful build, `tools/release_cache.py prune` drops unused units from Cargo's JSON output and removes target executables and PDBs so caches stay compact while keeping host proc-macro libraries intact. `release.yml` also caches `tools/release-signer/target` and uses `--filter=blob:none` checkouts on `resolve` and `publish`.

## Release profile and ThinLTO tuning

- **`[profile.release-lto]` default `codegen-units`:** Removing `codegen-units = 1` (using Cargo's default 16 with `lto = "thin"`) speeds up codegen and ThinLTO with no runtime loss; paired 5-run benchmarks on a 937 MB recording measured `world.factories` 11.4% faster and `wars.casualty-totals` 1.3% faster at default `codegen-units`.
- **`-Cllvm-args=-import-instr-limit=10`:** Passed by `release-candidate.yml` for `release-lto` builds. Paired 5-run benchmarks on the same 937 MB recording showed runtime within noise against LLVM's default 100 (`world.factories` +0.53% median, `world.countries` +1.06%, `dev.sizes` -4.01%), while cutting ThinLTO link time by ~2.2–2.4× and shrinking binaries by 7–46 MB. Lowering the limit to 5 regressed runtime by 6.7–8.9% and was rejected.
- **`-Cstrip=symbols` on Linux:** Passed for the Linux desktop binary (shrinking `battleplan` from ~264 MB to 204 MB; `collector.dll` keeps its line tables).
- **`opt-level = 2` and `-Clinker-plugin-lto`:** Both were measured and rejected (`opt-level = 2` doubled build time; `-Clinker-plugin-lto` broke `collector.dll` cross-crate inline `asm!` symbols and was slower on Linux).

## Packaging and leak gate speed

- **NSIS (`packaging/windows/BattlePlan.nsi`):** Switched from `SetCompressor /SOLID lzma` to `SetCompressor zlib`. `makensis` dropped from 406 s to 60–68 s (6–7× faster). Combined with the 311 KB CLI shim, the Windows setup shrank from 170.9 MB to 152.5 MB.
- **Debian and AppImage (`tools/release_pack_deb.py`, `tools/release_pack_appimage.py`):** Switched `.deb` `data.tar.xz` compression from Python's single-threaded `lzma` to deterministic multi-threaded `xz -T0 -1 --block-size=16777216` (falling back to Python `lzma` when `xz` is absent) and set `-Xcompression-level 3` on AppImage `mksquashfs -comp zstd`. Linux packing dropped from 238 s to 36–37 s (6.4× faster).
- **Leak gate (`tools/leak-gate.py`):** Added content-digest memoization so duplicate files are scanned once, reduced UTF-16-LE decoding passes from four to two, added literal-needle prechecks, parallelized large-file scanning via POSIX `fork`, and narrowly exempted `aws-lc-sys`'s embedded `cryptogams by <appro@openssl.org>` assembly attribution string. Scanning dropped from 69 s to 16–24 s on Linux and 91 s to 26–30 s on Windows.

## Cold-build floor on 4-vCPU hosted runners

With non-compile overhead reduced to ~3.5 minutes total, cold runs on free 4-vCPU runners sit at ~30 minutes (`Linux` ~21 min, `Windows app + CLI` ~26 min), entirely inside `cargo build --profile release-lto` (`opt-level = 3`, cross-crate ThinLTO). Two factors account for the remaining cold time above 20 minutes:

1. `aws-lc-sys` (C/CMake build from `ureq`/`rustls` `aws-lc-rs`) costs 88–191 s cold per job that links `app-update` (0 s warm).
2. Full cross-crate ThinLTO on `app-shell` costs ~7.5–10 min of link time on 4 vCPUs; disabling cross-crate LTO (`lto = false`) on `app-shell` alone would bring cold builds under 20 minutes, but measured +2.6% median on `world.factories`, so full `release-lto` ThinLTO is kept until the project opts into that trade-off or larger runners.

[Release candidate](../../.github/workflows/release-candidate.yml) · [Release](../../.github/workflows/release.yml) · [Release cache helper](../../tools/release_cache.py) · [Windows CLI shim](../../crates/battleplan-cli/src/main.rs) · [NSIS script](../../packaging/windows/BattlePlan.nsi) · [Leak gate](../../tools/leak-gate.py)
