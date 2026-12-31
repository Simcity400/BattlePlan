# 1462. Keep the compiler and its library together

The same version number can name different compilers. A change in ownership checks or the order of evaluation can turn a clean build into a different answer. A compiler can also find a standard library built by another copy of itself.

## Decision

Use [one entry point](../../tools/blood.py) for checks, tests and builds. The [pin](../../toolchain/pin.toml) identifies one Linux archive by release, name and SHA-256. Setup verifies the extracted compiler, drivers, runtime, standard library, locked packages and notices together. Each invocation verifies the installation before loading code.

Ubuntu 24.04 supplies GCC and MinGW. The [setup action](../../.github/actions/blood/action.yml) also installs the Windows SDK when cross-compiling. Both targets build [the graphics library](../../tools/blood/bgpu.py) from the same sources as the app. A Windows runner receives the test executable, required DLLs and inventory from the Ubuntu build. The job checks the result of every selected test against that inventory.

## Getting the files

Put the named archive or unpacked kit in `DIR` and run `python tools/blood.py setup --from DIR` at the root. Alternatively set `BATTLEPLAN_BLOOD_ARCHIVE` to the archive URL and run `python tools/blood.py setup`. The checkout determines which hashes can pass.

For offline setup, include the archives named by the [library manifests](../../libs/), including SDL3 sources. A copy of the library downloads in `.git/blood/archives` also works. Run `python tools/blood.py setup --from DIR --offline`. Repeat with `python tools/blood.py setup --offline` to check the installation. The OS tools and Python wheels are separate prerequisites.

## Building on your computer

Use Ubuntu 24.04 x86-64, or Ubuntu 24.04 under WSL 2 on Windows. Download the pinned compiler archive from [the releases](https://github.com/Simcity400/BattlePlan/releases) into `DIR`:

```bash
bash tools/linux-setup.sh
python3 -m venv ../battleplan-env && source ../battleplan-env/bin/activate
python -m pip install --only-binary=:all: -r tools/python-requirements.txt
python tools/blood.py setup --from DIR
python tools/blood.py build linux-app --dev
./build/dev/battleplan --data "$HOME/battleplan-dev"
```

For Windows, install `gcc-mingw-w64-x86-64-win32` and `g++-mingw-w64-x86-64-win32`, and prepare the Windows SDK with `xwin` as the setup action does:

```bash
export BATTLEPLAN_TARGET=windows BLOOD_XWIN=/path/to/xwin
python tools/blood.py setup --from DIR
python tools/blood.py build battleplan --dev
```

Start the result from PowerShell in the same checkout with `.\build\dev\battleplan.exe --data "$env:USERPROFILE\battleplan-dev"`.

The other targets are `cli`, `recorder` and `collector`, and `linux-cli`, `linux-recorder` and `linux-collector`. `python tools/blood.py test FILE` runs one test file; `python tools/ci.py check` runs before a push.
