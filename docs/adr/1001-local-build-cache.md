# 1001. Development builds compile locally through one shared cache

Many agents build their own worktrees on one Windows machine at once. Separate target folders compiled the same crates once per worktree and filled the disk. Development builds run Cargo locally through Mr Boxington (mbx), which keys each compilation by its inputs with checkout paths replaced, so a worktree restores what any other worktree already compiled. It also schedules every build's compilers against one machine-wide CPU and memory budget, and collects targets whose checkout is gone or that exceed their budget. Its store and the targets it manages live on one ReFS Dev Drive, where a restored output is a block clone of the stored one and takes no space of its own.

mbx manages a target only where none is configured, so the repository keeps Cargo's default `target` and names no other folder. Tools find binaries under `target`, which mbx makes a link to its managed folder.

Native links are cached only where mbx can describe the linker, and on Windows it recognises `lld-link` and `link.exe` but not `rust-lld`. Proc macros and build scripts are links, and a crate's key includes the proc macros it uses, so with `rust-lld` every proc macro was relinked in each worktree, and an MSVC-style link stamps the time into its output, so every crate depending on it missed too. The linker is `lld-link` with `/Brepro`, which writes the same bytes for the same inputs. A second worktree's check of `replay-columnar` then restored 361 of 378 compilations, against 238 with `rust-lld`.

GitHub's hosted runners stay the only test runner and gate (ADR 1001, CI pipeline); local builds are for development.

[Cargo configuration](../../.cargo/config.toml) · [mbx documentation](https://mr-boxington.jdx.dev/)
