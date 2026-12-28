<p align="center">
  <img src="./packaging/windows/assets/icon.svg" width="80" height="80" alt="BattlePlan logo" />
</p>

<h1 align="center">BattlePlan</h1>

<p align="center">Record your Hearts of Iron IV campaigns. Replay every hour of the war.</p>

<p align="center">
  <a href="https://github.com/Simcity400/BattlePlan/releases"><strong>Download</strong></a> ·
  <a href="#record-a-campaign">Record</a> ·
  <a href="#watch-a-replay">Watch</a> ·
  <a href="#mods">Mods</a> ·
  <a href="https://github.com/Simcity400/BattlePlan/issues">Issues</a>
</p>

BattlePlan records Hearts of Iron IV campaigns and lets you replay them hour by hour. Follow the front on the map, switch countries, or build a dashboard to see what happened to your armies, industry and economy.

In **Naval Simulator**, try a fleet before you build it. Start with a navy from 1936 or 1939, bring in a task force from a replay or design your own ships. Set a budget to search for a fleet you can afford.

BattlePlan is in early alpha, so expect bugs.

## Download and install

[Download BattlePlan from GitHub Releases](https://github.com/Simcity400/BattlePlan/releases). Check the release notes for the verified Hearts of Iron IV version. Nightly builds include the latest changes.

| Platform | Download | Included |
| --- | --- | --- |
| Windows x64 | Run the setup `.exe`, choose your shortcuts, then select **Finish** to open BattlePlan | BattlePlan, BattlePlan Recorder and the command-line tool |
| Linux x86-64 | Make the `.AppImage` executable and run it, or install the `.deb` with apt | Replay, analysis, recorder (native Linux and Steam Proton) and the command-line tool |

On first launch, review the game, Paradox user and recordings folders, then choose **Get Started**. Use the button beside a folder to choose a different location. You can change these later in **Settings → Folders**.

You need your own copy of HOI4 to record and to see the map and game artwork. You can explore a shared recording in Analytics before setting up the game folders.

## Record a campaign

### On Windows

1. Choose **Record Campaign** in BattlePlan or open **BattlePlan Recorder** directly.
2. Load a campaign in HOI4. **Auto Record** is on by default. Click the tray icon to check the campaign flag, in-game date and recording status. For a manual start, turn off **Auto Record** and press **Record** when ready.
3. **Auto Save** saves the replay when you load another campaign or exit HOI4. To watch sooner, press **Stop**, then **Save**. Choose **Watch** on the saved campaign.

Closing or minimising the panel leaves BattlePlan Recorder running in the tray. The first time you exit HOI4 with a saved replay, the panel opens with **Watch**. Turn on **Show After Save** in its settings to see it after later sessions.

In BattlePlan Recorder settings, turn on **With BattlePlan** to start it whenever you open BattlePlan, or **With Windows** to start it when you sign in.

### On Linux

Choose your game, Paradox user and recordings folders in **Settings → Folders**. Open the recorder from the sidebar or run `battleplan --recorder`. For the AppImage, use its filename in place of `battleplan` or `battleplan-cli`.

#### Native Linux game

BattlePlan starts the native game with the collector already loaded. On Ubuntu 24.04, the game needs the 64-bit packages `libx11-6`, `libopengl0`, `libglx0`, `libglu1-mesa` and `libatomic1` on the host, even if it already runs in Steam.

1. Keep Steam running, open BattlePlan Recorder (`battleplan --recorder`), select **Continue Last Save** if resuming, and choose **Launch Hearts of Iron IV**.
2. Wait for the first recorded date in the panel before unpausing. `battleplan-cli record status` shows which data the recorder can read and how many hours it missed.
3. Choose **Stop** and **Save** to keep playing, or exit the game.

#### Steam Proton

1. In Steam, enable Proton compatibility for Hearts of Iron IV so Steam installs the Windows build of the game.
2. Choose your language and mod playset in the Paradox launcher, then load a campaign.
3. Open BattlePlan Recorder. BattlePlan starts the Windows recorder in the same Proton prefix as the game.

On a very busy computer, starting or stopping a recording under Steam Proton can pause the game for several seconds.

### How recording works

The recorder reads the game state. It doesn't record your screen, control the game or turn an old HOI4 save into a replay. In multiplayer, only one person needs to record, and they don't have to be the host.

You can continue the same recording the next time you load the campaign. If you load an earlier save, BattlePlan records a new branch without overwriting the old timeline.

**After a HOI4 patch:** BattlePlan is updated manually for each HOI4 patch. If your game version hasn't been verified yet, the recorder warns you and some data may be missing. Check [GitHub Releases](https://github.com/Simcity400/BattlePlan/releases) for supported versions.

## Watch a replay

Choose **Open A Replay**, drop a `.battleplan` file into BattlePlan, or select a recording in **Archive**. HOI4 can be closed. On your next visit BattlePlan resumes the last campaign, branch and hour unless you open another file.

- Use the playback controls to pause, change speed or jump to a recorded hour.
- To switch branches, select **Main Branches** or the current branch name in the top bar.
- Add and rearrange widgets to compare military, economic and political data.

Everything you need to share is in the `.battleplan` file. Opening a replay leaves the file untouched. In BattlePlan Recorder, open the recordings menu, choose **Show in folder** and send the file. It can include data from unpublished mods. The other person needs matching game files, DLC and mods to see the original artwork.

## Mods

BattlePlan doesn't ship HOI4 code or assets from the game or mods. It uses the files on your computer. Mod support is experimental, so not every mod or combination of mods will work.

Keep the game and mod versions you played with if you want to revisit an older recording. If the game or a mod has updated and you no longer have the matching files, some things in the replay may look wrong.

## Use it from an AI agent or a script

BattlePlan installs `battleplan-cli`, which reads recordings, renders pictures and videos, drives the app, runs the naval simulator and controls the recorder. Standard commands reply with one line of JSON.

It is also an MCP server, so an AI agent can answer questions about your campaigns. In Claude Code:

```
claude mcp add --scope user battleplan -- battleplan-cli mcp
```

For other MCP clients, use `battleplan-cli` as the command and `mcp` as its argument. The client must support MCP version 2026-07-28. An agent can work in your open BattlePlan window or in a hidden session. Recording commands control the recorder and can save a replay.

`battleplan-cli --help` lists the commands, and `battleplan-cli data --help` a group of them.

## Help

- **Missing map or artwork** — Open **Settings → Folders** and choose **Detect Folders** or browse to the HOI4 installation and Paradox user folder.
- **Missing replay** — Choose **Locate file…** and select the moved `.battleplan` file. In BattlePlan Recorder, choose **Recover** for an interrupted session or **Save** for a session waiting to be saved.
- **Newer replay format** — Choose **Check for updates** on the replay. When an upgrade is available, choose **Download update**, then **Update and reopen**.
- **Reporting a problem** — Review the **Support Report** under **Settings → About & Data** before copying it into a report.
- [Discord FAQ](https://discord.com/channels/1552506583634813000/1554013082043289721) for common questions.
- [GitHub Issues](https://github.com/Simcity400/BattlePlan/issues) for bugs and feature requests.

## Build from source

Start in a Git checkout. Allow 20 GiB of free disk for development. A 16 GB machine can set up and run the small test below. Building the desktop app has taken 30 GB of memory before allowing for the OS.

- **Windows x64** — Install Git for Windows, Python 3.11 or 3.12, LLVM 16 or newer with Clang, lld-link and llvm-objdump, and Visual Studio Build Tools with Desktop development with C++ and the Windows SDK. Open an x64 developer shell in the checkout.
- **Ubuntu 24.04 x86-64** — Run `bash tools/linux-setup.sh`. Create a virtual environment outside the checkout with `python3 -m venv ../battleplan-env` and activate it with `source ../battleplan-env/bin/activate`.

Get the matching [compiler archive](toolchain/pin.toml) from a maintainer. Linux also needs `dxc.tar.gz`. Put these files together and replace `DIR` with their folder. Setup verifies the kit and downloads the remaining [libraries](libs/).

```text
python tools/blood.py setup --from DIR
python tools/blood.py check pkg/game/text/text_tests.blood
python tools/blood.py test pkg/game/text/text_tests.blood
```

For HTTP downloads and an offline checkout, see [compiler and library setup](docs/adr/1462-pinned-compiler.md).

Build and open the desktop app from the checkout. The first build needs more memory and time than the test. The commands below use a separate folder for development settings, designs and caches.

**Windows** (x64 developer shell)

```powershell
python tools/blood.py build battleplan --dev
.\build\dev\battleplan.exe --data ..\battleplan-dev
```

**Linux** (desktop session)

```sh
python tools/blood.py build linux-app --dev
./build/dev/battleplan --data ../battleplan-dev
```

For the command line, recorder or collector, use the same build command with `cli`, `recorder` or `collector` on Windows and `linux-cli`, `linux-recorder` or `linux-collector` on Linux.

Install the Python tools with `python -m pip install --only-binary=:all: -r tools/python-requirements.txt`. For a Windows picture, run `python tools/dev.py shot`. It prints the folder containing `end.png`. If the game is installed, run `python tools/check-game-content.py` once to index the installation. Check and test the files you touched. Run `python tools/ci.py check` before pushing. It compares with `origin/main`. The [release workflow](.github/workflows/release-candidate.yml) calls `python tools/package_release.py pack` once for each package.

## Contributing

Run the [package and end-to-end tests](docs/adr/1392-tests-without-the-game.md) for the change. Include the command and result in the pull request. Include pictures for a visual change and a short recording for timing or motion. Use a separate [development profile](docs/adr/1463-saving-preferences.md) for tests.

## License

BattlePlan is free software under the [MIT License](LICENSE). The Symphonia ports in `pkg/codec/sound` are under the Mozilla Public License 2.0; `wav.blood` remains MIT.

Third-party notices are in [LICENSES](LICENSES/) and are bundled with the app as `THIRD-PARTY-NOTICES.txt`.

BattlePlan is an unofficial project and is not affiliated with or endorsed by Paradox Interactive. Hearts of Iron IV is a trademark of Paradox Interactive AB. The repository contains no data, assets or code from the game; at run time, the app reads what it needs from your own installation.
