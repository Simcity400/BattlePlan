# 1462. Keep the compiler and its library together

The same version number can name different compilers. A change in ownership checks or the order of evaluation can turn a clean build into a different answer. A compiler can also find a standard library built by another copy of itself.

## Decision

Use [one entry point](../../tools/blood.py) for checks, tests and builds. The [pin](../../toolchain/pin.toml) names the source commit, the patches in order and the expected bytes for each host. Setup checks the compiler, its tools and its standard library as a set. Worktrees share the installation by its digest. The build checks the compiler again before using it.

When moving the pin, run `python tools/blood.py accept --write` and read the changes in [the compiler cases](../../toolchain/faults/). A change from a refusal to an answer needs as much attention as a new refusal.

Both x86-64 kits contain Blood, bdev, the sealed standard library, the locked packages with their fetch receipts, notices and the patched [wgpu-native](../../libs/wgpu-native.toml) build. Linux also carries the static SDL3 build. Each kit pins the inputs of the native builds, including the patches. To replace one, build it from its manifest, update the kit and change both hashes. Only the maintainer rebuilding wgpu-native needs the pinned Rust toolchain. A comparison with [bgpu](../../tools/blood/bgpu.py) changes the library beside the executable, so both runs use the same app and shaders.

## Getting the files

Run `python tools/blood.py setup --from DIR` at the root. Put the archive named by the host section of the pin in `DIR`. The same folder can hold the unpacked kit. Linux needs the [Jammy DXC build](../../libs/dxc-linux.sh) named `dxc.tar.gz`. The [Linux pin](../../tools/blood/linux_package.py) checks both the archive and the library inside. Windows uses the [Microsoft release](../../packaging/windows/shipped.json). The [notices](../../LICENSES/) accompany the sources.

With an archive URL, set `BATTLEPLAN_BLOOD_ARCHIVE` and on Linux `BATTLEPLAN_LINUX_DXC_URL`, then run `python tools/blood.py setup`. The Windows and Linux jobs take the first value from the repository variables `BATTLEPLAN_BLOOD_WINDOWS_URL` and `BATTLEPLAN_BLOOD_LINUX_URL`. A URL supplies the bytes. The checkout determines which hashes can pass.

For a disconnected checkout, put the kit, `dxc_2026_07_29.zip` on Windows or `dxc.tar.gz` on Linux, and the archives named by the `address` fields of [the library manifests](../../libs/) with a top-level `sha256` into one folder. Omit the SDL3 source tarball supplied as a static build in the Linux kit. A copy of the files in `.git/blood/archives` from a connected setup also works for the library archives. Run `python tools/blood.py setup --from DIR --offline`. Repeat with `python tools/blood.py setup --offline` to check the installation. The OS tools and Python wheels are separate prerequisites.

## Runner memory

| Step | Runner |
| --- | --- |
| Plan changes, install inputs, validate sources and workflows, pack prebuilt binaries | 16 GB |
| Check, lint and run small package tests one compiler at a time | 16 GB for small selections. The full workspace needs a fresh measurement when the compiler changes. |
| CLI, signer, recorder and collector builds | 16 GB per job, with builds in sequence |
| Main and candidate desktop builds, the shard testing `pkg/app`, and cache warmups that include those tests | The desktop build has taken 30 GB and an app test 26.4 GB. Allow room for LLVM and the operating system. A 64 GB runner gives that headroom. |

Set `BATTLEPLAN_WINDOWS_BUILD_RUNNER` and `BATTLEPLAN_LINUX_BUILD_RUNNER` to the labels of the larger Windows x64 and Ubuntu 24.04 x64 runners. The default labels run the same build and report any failure. A missing archive, a bad digest or a failed setup stops that job.
