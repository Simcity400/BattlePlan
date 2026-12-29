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

BattlePlan needs a graphics card with a Vulkan driver.

[Download BattlePlan from GitHub Releases](https://github.com/Simcity400/BattlePlan/releases). Check the release notes for the verified Hearts of Iron IV version. Nightly builds include the latest changes.

| Platform | Download | Included |
| --- | --- | --- |
| Windows x64 | Run the setup `.exe`, choose your shortcuts, then select **Finish** to open BattlePlan | BattlePlan, BattlePlan Recorder and the command-line tool |
| Linux x86-64 | Make the `.AppImage` executable and run it, or install the `.deb` with apt | Replay, analysis, recorder (native Linux and Steam Proton) and the command-line tool |

On first launch, review the game, Paradox user and recordings folders, then choose **Get Started**. Use the button beside a folder to choose a different location. You can change these later in **Settings → Folders**.

Each saved campaign is a `.battleplan` file. Choose **Show in folder** in the recorder to find yours. The default folder is `%LOCALAPPDATA%\BattlePlan\captures` on Windows and `$XDG_DATA_HOME/battleplan/captures` on Linux (usually `~/.local/share/battleplan/captures`).

### Get updates

Choose **Nightly** for frequent changes or **Stable** for tested releases in **Settings → About & Data**. BattlePlan checks GitHub after launch and hourly while open. It downloads the update in the background and checks its signature. Hover over the sidebar update button to read the changes. Choose **Restart To Update** when you’re ready. Finish recording and save your changes first. BattlePlan reopens the campaign after the restart.

Windows may ask you to confirm the publisher before running setup. The release page lists the SHA-256 checksum for each download. To check a file in PowerShell, run `Get-FileHash` followed by its path and compare the result with `SHA256SUMS` from the same release.

You need your own copy of HOI4 to record and to see the map and game artwork. You can explore a shared recording in Analytics before setting up the game folders.

## Record a campaign

### On Windows

1. Choose **Record Campaign** in BattlePlan or open **BattlePlan Recorder** directly.
2. Load a campaign in HOI4. **Auto Record** is on by default. Click the tray icon to check the campaign flag, in-game date and recording status. For a manual start, turn off **Auto Record** and press **Record** when ready.
3. **Auto Save** saves the replay when you load another campaign or exit HOI4. To watch sooner, press **Stop**, then **Save**. Choose **Watch** on the saved campaign.

Closing or minimising the panel leaves BattlePlan Recorder running in the tray. The first time you exit HOI4 with a saved replay, the panel opens with **Watch**. Turn on **Show After Save** in its settings to see it after later sessions.

In BattlePlan Recorder settings, turn on **With BattlePlan** to start it whenever you open BattlePlan, or **With Windows** to start it when you sign in.

### On Linux

Choose your game, Paradox user and recordings folders in **Settings → Folders**. Open the recorder from the sidebar or run `battleplan --recorder`. If you saved the AppImage as `BattlePlan.AppImage`, run `./BattlePlan.AppImage --recorder`.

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

The `battleplan-cli` command reads recordings, renders pictures and videos, drives the app, runs the naval simulator and controls the recorder. Standard commands reply with one line of JSON.

It is also an MCP server, so an AI agent can answer questions about your campaigns. In Claude Code:

```
claude mcp add --scope user battleplan -- battleplan-cli mcp
```

For other MCP clients, use `battleplan-cli` as the command and `mcp` as its argument. The client must support MCP version 2026-07-28. An agent can work in your open BattlePlan window or in a hidden session. Recording commands control the recorder and can save a replay.

On Windows and with the Linux `.deb`, run `battleplan-cli --help` to list commands or `battleplan-cli data --help` for the data commands.

With the AppImage, use `./BattlePlan.AppImage help` or `./BattlePlan.AppImage help data`. For other commands, put the command after the AppImage path, as in `./BattlePlan.AppImage record status`. For MCP, give the client the full path to the AppImage and the argument `mcp`.

## Help

- **Missing map or artwork** — Open **Settings → Folders** and choose **Detect Folders** or browse to the HOI4 installation and Paradox user folder.
- **Missing replay** — Choose **Locate file…** and select the moved `.battleplan` file. In BattlePlan Recorder, choose **Recover** for an interrupted session or **Save** for a session waiting to be saved.
- **Newer replay format** — Choose **Check for updates** on the replay. When the download finishes, choose **Update and reopen**.
- **Reporting a problem** — Include your BattlePlan version, operating system, game version, mods, steps to repeat the problem, and what you expected and saw. Review the **Support Report** under **Settings → About & Data** for private information before posting it to [GitHub Issues](https://github.com/Simcity400/BattlePlan/issues/new).
- [Discord FAQ](https://discord.com/channels/1552506583634813000/1554013082043289721) for common questions.
- [GitHub Issues](https://github.com/Simcity400/BattlePlan/issues) for bugs and feature requests.

## Build from source

Use Ubuntu 24.04 x86-64, including under WSL for Windows. In a Git checkout, run `bash tools/linux-setup.sh`. Create a virtual environment outside the checkout with `python3 -m venv ../battleplan-env` and activate it with `source ../battleplan-env/bin/activate`.

For Windows builds, install `gcc-mingw-w64-x86-64-win32` and `g++-mingw-w64-x86-64-win32`, set `BLOOD_XWIN` to the Windows SDK directory prepared by [xwin](.github/actions/blood/action.yml), and export `BATTLEPLAN_TARGET=windows` before setup.

Get the matching [compiler archive](toolchain/pin.toml) from [GitHub Releases](https://github.com/Simcity400/BattlePlan/releases). Replace `DIR` with its folder. Setup verifies the kit and downloads the remaining [libraries](libs/).

```text
python tools/blood.py setup --from DIR
python tools/blood.py check pkg/game/text/text_tests.blood
python tools/blood.py test pkg/game/text/text_tests.blood
```

Run the test above on Linux. For Windows, add `--stage build/tests` to the test command and run `python tools/blood/kit.py run-tests --stage build/tests` from the same checkout on Windows. For HTTP downloads and an offline checkout, see [compiler and library setup](docs/adr/1462-pinned-compiler.md).

Build and open the desktop app from the checkout. The first build needs more memory and time than the test. The commands below use a separate folder for development settings, designs and caches.

**Windows**

Build in Ubuntu with `python tools/blood.py build battleplan --dev`, then open PowerShell at the checkout and run the following.

```powershell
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
