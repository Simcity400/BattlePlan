# 1001. Development builds compile locally through one shared cache

Many agents build their own worktrees on one Windows machine at once. Separate target folders compiled the same crates once per worktree and filled the disk. Development builds run Cargo locally through Mr Boxington (mbx), which keys each compilation by its inputs with checkout paths replaced, so a worktree restores what any other worktree already compiled. It also schedules every build's compilers against one machine-wide CPU and memory budget, and collects targets whose checkout is gone or that exceed their budget. Its store and the targets it manages live on one ReFS Dev Drive, where a restored output is a block clone of the stored one and takes no space of its own.

mbx manages a target only where none is configured, so the repository keeps Cargo's default `target` and names no other folder. Tools find binaries under `target`, which mbx makes a link to its managed folder.

Native links are cached only where mbx can describe the linker, and on Windows it recognises `lld-link` and `link.exe` but not `rust-lld`. Proc macros and build scripts are links, and a crate's key includes the proc macros it uses, so with `rust-lld` every proc macro was relinked in each worktree, and an MSVC-style link stamps the time into its output, so every crate depending on it missed too. The linker is `lld-link` with `/Brepro`, which writes the same bytes for the same inputs. A second worktree's check of `replay-columnar` then restored 361 of 378 compilations, against 238 with `rust-lld`.

A crate a checkout edits, and the crates above it, are that checkout's own: mbx compiles them with rustc's incremental state instead of sharing them, so the next edit recompiles only what changed. For an optimized crate it does so only when the profile sets `lto = "off"`, because rustc's incremental pass across a crate's own codegen units can write libraries that do not link. Dev and release both set it (ADR 1001, build profiles).

mbx shares compiler slots across commands. With 15 Cargo commands on the shared machine the CPU was saturated and work queued while disk and memory had capacity. An additional command stretched each build's latency. `python tools/cargo.py <cargo arguments>` therefore admits four local Cargo commands at a time by default across the repository's worktrees, capping heavy builds (`release`, `release-lto`, `dev-app`) at two so two slots stay open for lighter checks and tests. A gate in the git common directory orders waiters by ticket. Open file locks identify live waiters and holders. Cargo inherits its slot handle so a surviving Cargo process still counts if its launcher exits.

The first worktree to build a new commit fills the shared mbx cache on demand. Other local worktrees restore matching compilations. With many worktrees active, the machine rarely has the idle time a dedicated cache warmer needs. When it did run, it occupied a local Cargo slot and could make an agent's build wait.

`python tools/cargo.py config` shows the machine's settings. `config cap N` changes the limit for subsequent admissions, and active commands finish normally. `config install` installs the scheduler once into the shared git-common-dir slot folder so every worktree delegates to the same copy (`config uninstall` removes it).

GitHub's hosted runners run the suites and gate merges (ADR 1001, CI pipeline).

[Cargo configuration](../../.cargo/config.toml) · [mbx documentation](https://mr-boxington.jdx.dev/)
