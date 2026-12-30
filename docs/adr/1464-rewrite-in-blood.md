# 1464. Rewrite BattlePlan in Blood with our own compiler back end

Status: Accepted · Date: 2026-12-30

## Context

BattlePlan previously shipped as a Rust workspace alongside small C and assembly modules for game hooks and guarded reads, linking `wgpu-native` and `dxcompiler.dll` for graphics and shaders. Rewriting the product in Blood moved the desktop app, map renderer, dashboard, recording codecs, CLI, MCP server, recorder and collector core into one language with explicit effect and ownership tracking (`needs`, `fails`, linear values).

Two limits appeared while building and shipping the Blood rewrite on the original LLVM-based toolchain:

- Full release builds through LLVM and ThinLTO consumed more than 30 GB of memory (exceeding standard 16 GB developer machines and CI runners) and took minutes per program.
- Keeping LLVM, Clang, `lld`, `wgpu-native`, Direct3D 12 and `dxcompiler.dll` / `dxil.dll` left two toolchains and multiple fallback graphics paths to maintain and ship.

## Decision

### 1. All first-party code is Blood

Every first-party package (`pkg/`), application (`apps/`), and the graphics library (`vendor/bgpu`) is written in Blood. Small C and assembly modules stay where the platform or game requires them: hook entry points, guarded memory reads, and thin OS bridges.

### 2. Our own compiler back end replaces LLVM

BattlePlan builds with a pinned Linux-hosted Blood cross-compiler ([ADR 1462](1462-pinned-compiler.md), [toolchain/pin.toml](../../toolchain/pin.toml)) that generates `x86-64-v2` machine code for both Linux and Windows x86-64 without LLVM, Clang, `lld`, or ThinLTO. Ubuntu 24.04's GCC and MinGW-w64 compile the small C modules, and `xwin` supplies the Windows SDK headers and import libraries during cross-compilation.

On the graphics side, `bgpu` (pure Blood Vulkan, built from `vendor/bgpu` into `wgpu_native.dll` and `libwgpu_native.so`) and our own HLSL shader reader replace `wgpu-native`, Direct3D 12, `dxcompiler.dll` and `dxil.dll`. BattlePlan renders with Vulkan alone on Windows and Linux, with no runtime fallback to another graphics API or shader compiler. Every shader from the game or a mod is handled by our own reader; shaders the game itself would reject are refused by name.

### 3. Nothing of the Rust application is kept

The Rust workspace (`crates/`, `Cargo.toml`, `Cargo.lock`, `deny.toml`, `rust-toolchain.toml`, `.cargo/`, `.config/nextest.toml`, Cargo build scripts and `wgpu-native`) is deleted at the switch.

Only small C/assembly glue and pinned third-party native libraries remain where an external codec or OS interface is still required: SDL3 (windows, input and audio), HarfBuzz (text shaping), Lua 5.1 (game define scripts), Zstandard (high-ratio compression) and AccessKit (C ABI screen-reader bridge, kept for the initial release and planned to be replaced by native Blood UI Automation and AT-SPI providers afterward). All third-party notices stay in [LICENSES](../../LICENSES/) and [packaging/notices.json](../../packaging/notices.json).

### 4. Recordings from the Rust app remain readable

The `.battleplan` file format and wire table contracts do not break across the language switch:

- Released container format 1 and formats 6 through 8 open directly without rewriting or upgrading the file ([ADR 1418](1418-recording-cutover-and-form-cache.md), [ADR 1458](1458-one-recording-file.md)). Development formats 2 through 5 stay refused by name.
- Table IDs, key widths, shapes, column positions and display precision stay fixed under [pkg/record/schema-v1.json](../../pkg/record/schema-v1.json) and are verified by [tools/check-recording-schema.py](../../tools/check-recording-schema.py) ([ADR 0902](0902-recording-identity-compatibility.md), [ADR 0906](0906-recording-format-evolution.md)).
- Optional embedded findings ([ADR 1459](1459-recording-finding-tables.md)) are versioned independently of recorded facts. When a recording written by the Rust app lacks current findings, BattlePlan computes what a page needs in memory without modifying the `.battleplan` file.

## Consequences

- Contributors and CI runners need one Linux-hosted Blood compiler kit (plus GCC/MinGW and `xwin` for Windows targets) instead of Rust, Cargo and LLVM.
- Users need a graphics card with a Vulkan driver on both Windows and Linux.
- Every recording made with released Rust versions of BattlePlan continues to open in the Blood app with the same recorded facts.

[Pinned compiler](1462-pinned-compiler.md) · [Release channels](0001-release-channels.md) · [Recording compatibility](1418-recording-cutover-and-form-cache.md) · [One file](1458-one-recording-file.md)
