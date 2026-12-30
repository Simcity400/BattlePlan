# 1462. Keep the compiler and its library together

The same version number can name different compilers. A change in ownership checks or the order of evaluation can turn a clean build into a different answer. A compiler can also find a standard library built by another copy of itself.

## Decision

Use [one entry point](../../tools/blood.py) for checks, tests and builds. The [pin](../../toolchain/pin.toml) identifies one Linux archive by release, name and SHA-256. Setup verifies the extracted compiler, drivers, runtime, standard library, locked packages and notices together. Each invocation verifies the installation before loading code.

Ubuntu 24.04 supplies GCC and MinGW. The [setup action](../../.github/actions/blood/action.yml) also installs the Windows SDK when cross-compiling. Both targets build [the graphics library](../../tools/blood/bgpu.py) from the same sources as the app. A Windows runner receives the test executable, required DLLs and inventory from the Ubuntu build. The job checks the result of every selected test against that inventory.

## Getting the files

Put the named archive or unpacked kit in `DIR` and run `python tools/blood.py setup --from DIR` at the root. Alternatively set `BATTLEPLAN_BLOOD_ARCHIVE` to the archive URL and run `python tools/blood.py setup`. The checkout determines which hashes can pass.

For offline setup, include the archives named by the [library manifests](../../libs/), including SDL3 sources. A copy of the library downloads in `.git/blood/archives` also works. Run `python tools/blood.py setup --from DIR --offline`. Repeat with `python tools/blood.py setup --offline` to check the installation. The OS tools and Python wheels are separate prerequisites.
