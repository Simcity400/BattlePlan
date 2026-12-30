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
  <a href="#build-from-source">Build</a> ·
  <a href="https://github.com/Simcity400/BattlePlan/issues">Issues</a>
</p>

BattlePlan records Hearts of Iron IV campaigns and lets you replay them hour by hour. Follow the front on the map, switch countries, or build a dashboard to see what happened to your armies, industry and economy.

In **Naval Simulator**, test a fleet before you build it. Start with a navy from 1936 or 1939, bring in a task force from a replay or design your own ships. Set a budget to search for a fleet you can afford.

BattlePlan is in early alpha, so expect bugs.

## Download and install

BattlePlan requires a graphics card with a Vulkan driver.

[Download BattlePlan from GitHub Releases](https://github.com/Simcity400/BattlePlan/releases).

| Platform | Install | Included |
| --- | --- | --- |
| Windows x64 | Download `battleplan-<version>-x64-setup.exe`, run setup, choose your shortcuts, then select **Finish** | BattlePlan, BattlePlan Recorder and `battleplan-cli` |
| Linux x86-64 (AppImage) | Download the `.AppImage`, run `chmod +x battleplan-*.AppImage`, then launch it | Desktop app, native Linux and Steam Proton recorder, and `battleplan-cli` |
| Linux x86-64 (Debian/Ubuntu) | Download the `.deb` and run `sudo apt install ./battleplan_*.deb` | Desktop app, native Linux and Steam Proton recorder, and `battleplan-cli` |

### Windows unknown publisher warning

The Windows installer is not yet signed with a publisher certificate, so Windows SmartScreen may show **Windows protected your PC** with an unknown publisher warning.

1. Download `SHA256SUMS` from the same GitHub release.
2. In PowerShell, run `Get-FileHash .\battleplan-<version>-x64-setup.exe` and confirm the SHA-256 hash matches `SHA256SUMS`.
3. In the SmartScreen prompt, select **More info**, confirm the app name matches the installer you downloaded, and select **Run anyway**.

On Linux, you can verify a download against `SHA256SUMS` with `sha256sum -c SHA256SUMS --ignore-missing` (or check its `.sig` file against [packaging/updater.pub](packaging/updater.pub)).

### First launch and where recordings lie

On first launch, review the game, Paradox user and recordings folders, then choose **Get Started**. Use the button beside a folder to choose a different location, or change it later in **Settings → Folders**.

Each campaign is saved as one self-contained `.battleplan` file:

- **Windows:** `%LOCALAPPDATA%\BattlePlan\captures`
- **Linux:** `$XDG_DATA_HOME/battleplan/captures` (usually `~/.local/share/battleplan/captures`)

Choose **Show In Folder** in the recorder to open your recordings folder directly.

### Nightly, stable and automatic updates

Choose **Nightly** (frequent updates from `main`) or **Stable** (tested releases) in **Settings → About & Data**. Switching channels checks the new channel immediately. If Stable has not been published yet, the app shows **No Stable Release** and keeps checking on schedule.

BattlePlan checks GitHub 15 seconds after launch and hourly while open, downloads new releases in the background, and verifies the cryptographic signature before staging them. Hover over the sidebar update button to read what changed, then choose **Restart To Update** when you are ready.

- Finish recording first: updates never interrupt an active recording.
- BattlePlan reopens your current campaign after restarting.
- On `.deb` installs, **Restart To Update** prompts for system authorisation to install the verified package with `apt-get` and relaunches BattlePlan (if `pkexec`, `dpkg-deb` or `apt-get` is unavailable, BattlePlan gives manual `apt` steps instead).

You need your own copy of Hearts of Iron IV to record and to see the map and game artwork. You can open a shared `.battleplan` file in Analytics without setting up the game folders.

## Record a campaign

### Supported game builds

This release is built and verified for **Hearts of Iron IV 1.20.2.1** on Windows (`1.19.5.0` is also recognised). On native Linux it recognises `1.20.2.1` and `1.20.2.0`; live recording there is still being verified. Check [GitHub Releases](https://github.com/Simcity400/BattlePlan/releases) after each HOI4 patch.

If your game version has not been verified yet, the recorder warns you instead of refusing to attach. Each part checks itself on the running build; anything that cannot be verified is withheld rather than guessed.

### On Windows

1. Choose **Record Campaign** in BattlePlan or open **BattlePlan Recorder** directly.
2. Load a campaign in HOI4. **Auto Record** is on by default. Click the tray icon to check the campaign flag, in-game date and recording status. For a manual start, turn off **Auto Record** and press **Record** when ready.
3. **Auto Save** saves the replay when you load another campaign or exit HOI4. To watch sooner, press **Stop**, then **Save**, and choose **Watch**.

Closing or minimising the panel leaves BattlePlan Recorder in the tray. In recorder settings, turn on **With BattlePlan** to start it alongside BattlePlan, or **With Windows** to start it when you sign in.

### On Linux

Choose your game, Paradox user and recordings folders in **Settings → Folders**. Open the recorder from the sidebar or run `battleplan --recorder` (for the AppImage, `./battleplan-*.AppImage --recorder`).

#### Native Linux game

BattlePlan starts the native game with the collector loaded. On Ubuntu 24.04, the game requires the 64-bit host packages `libx11-6`, `libopengl0`, `libglx0`, `libglu1-mesa` and `libatomic1`, even if it already runs in Steam.

1. Keep Steam running, open BattlePlan Recorder, select **Continue Last Save** if resuming, and choose **Launch Hearts of Iron IV**.
2. Wait for the first recorded date in the panel before unpausing. `battleplan-cli record status` shows coverage and any missed hours.
3. Choose **Stop** and **Save** to keep playing, or exit the game.

#### Steam Proton

1. In Steam, enable Proton compatibility for Hearts of Iron IV so Steam installs the Windows build.
2. Choose your language and mod playset in the Paradox launcher, then load a campaign.
3. Open BattlePlan Recorder. BattlePlan starts the Windows recorder inside the game's Proton prefix.

### What is recorded

The recorder reads game state from memory hour by hour: borders, countries, armies, navies, air forces, battles, economy, production, trade, politics, diplomacy, research, intelligence, raids, events and player commands. It does not record your screen, control the game or turn an old `.hoi4` save into a replay.

In multiplayer, only one player needs to record, and they do not have to be the host.

You can continue the same recording the next time you load the campaign. Loading an earlier save starts a new branch without overwriting earlier history.

## Watch a replay

Choose **Open A Replay**, drop a `.battleplan` file into BattlePlan, or pick a recording in **Archive**. HOI4 can be closed. Next time you open BattlePlan it resumes the last campaign, branch and hour unless you open another file.

- Use the playback controls to pause, change speed or jump to any recorded hour.
- Select **Main Branches** or the current branch name in the top bar to switch branches.
- Add and rearrange widgets to compare military, economic and political data.

Everything needed to share a replay is inside the single `.battleplan` file, and opening it leaves the file untouched. A recording can contain data from unpublished mods; anyone opening it needs the matching game files, DLC and mods to see the original map artwork.

## Mods

BattlePlan ships no code or assets from the game or mods; it reads what it needs from your own installation at run time. Mod support is experimental, so not every mod or combination of mods will work.

Keep the game, DLC and mod versions you played with if you want to revisit an older recording. If the game or a mod updates and you no longer have the matching files, parts of the replay may look wrong or be withheld.

## Use it from an AI agent or a script

`battleplan-cli` reads recordings, renders pictures and videos, drives the app, runs the naval simulator and controls the recorder. Standard commands reply with one line of JSON.

It is also an MCP server (protocol version `2026-07-28`). In Claude Code:

```
claude mcp add --scope user battleplan -- battleplan-cli mcp
```

For other MCP clients, use `battleplan-cli` as the command and `mcp` as its argument.

- On Windows and with the Linux `.deb`, run `battleplan-cli --help` or `battleplan-cli data --help`.
- With the AppImage, pass commands after the AppImage path, such as `./battleplan-*.AppImage help` or `./battleplan-*.AppImage record status`. For MCP, give the client the full path to the AppImage and the argument `mcp`.

## Help

- **Missing map or artwork** — Open **Settings → Folders** and choose **Detect Folders** or browse to the HOI4 installation and Paradox user folder.
- **Missing replay** — Choose **Locate File** and select the moved `.battleplan` file. In BattlePlan Recorder, choose **Recover** for an interrupted session or **Save** for a session waiting to be saved.
- **Newer replay format** — Choose **Check For Updates** on the replay, then **Update and reopen** once the download finishes.
- **Reporting a problem** — Include your BattlePlan version, operating system, game version, mods, steps to reproduce, and what you expected and saw. Review the **Support Report** under **Settings → About & Data** for private information before posting to [GitHub Issues](https://github.com/Simcity400/BattlePlan/issues/new).
- [Discord FAQ](https://discord.com/channels/1552506583634813000/1554013082043289721) · [GitHub Issues](https://github.com/Simcity400/BattlePlan/issues)

## Build from source

BattlePlan is written in Blood ([ADR 1464](docs/adr/1464-rewrite-in-blood.md)) and compiled with the pinned Linux-hosted Blood compiler kit ([toolchain/pin.toml](toolchain/pin.toml)), targeting both Linux and Windows x86-64.

Use Ubuntu 24.04 x86-64 (on Windows, use Ubuntu 24.04 under WSL 2). Download the pinned compiler archive from [GitHub Releases](https://github.com/Simcity400/BattlePlan/releases) into `DIR`, then run:

```bash
bash tools/linux-setup.sh
python3 -m venv ../battleplan-env && source ../battleplan-env/bin/activate
python tools/blood.py setup --from DIR
python tools/blood.py check pkg/game/text/text_tests.blood
python tools/blood.py test pkg/game/text/text_tests.blood
```

Build and launch the Linux desktop app with a separate development data folder:

```bash
python tools/blood.py build linux-app --dev
./build/dev/battleplan --data "$HOME/battleplan-dev"
```

For Windows targets, install `gcc-mingw-w64-x86-64-win32` and `g++-mingw-w64-x86-64-win32` in Ubuntu 24.04, prepare the Windows SDK with `xwin` as in [the setup action](.github/actions/blood/action.yml), and set `BLOOD_XWIN` and `BATTLEPLAN_TARGET=windows`:

```bash
export BATTLEPLAN_TARGET=windows BLOOD_XWIN=/path/to/xwin
python tools/blood.py setup --from DIR
python tools/blood.py test pkg/game/text/text_tests.blood --stage build/tests
python tools/blood.py build battleplan --dev
```

Then run the staged tests or built app from Windows PowerShell in the same checkout:

```powershell
python tools/blood/kit.py run-tests --stage build/tests
.\build\dev\battleplan.exe --data "$env:USERPROFILE\battleplan-dev"
```

Other targets for `tools/blood.py build` are `cli`, `recorder` and `collector` on Windows, and `linux-cli`, `linux-recorder` and `linux-collector` on Linux. For HTTP kit downloads and offline checkouts, see [ADR 1462](docs/adr/1462-pinned-compiler.md#getting-the-files).

Install Python check tools with `python -m pip install --only-binary=:all: -r tools/python-requirements.txt`. Run `python tools/ci.py check` before pushing. The [release candidate workflow](.github/workflows/release-candidate.yml) packages releases with `python tools/package_release.py pack`.

## Contributing

Run the [package and end-to-end tests](docs/adr/1392-tests-without-the-game.md) for your change and include the command and output in the pull request. Include pictures for visual changes and a short recording for motion or timing changes. Use a separate [development profile](docs/adr/1463-saving-preferences.md) for manual tests.

## License

BattlePlan is free software under the [MIT License](LICENSE). The Symphonia ports in `pkg/codec/sound` are under the Mozilla Public License 2.0; `wav.blood` remains MIT.

Third-party notices are in [LICENSES](LICENSES/) and are bundled with the app as `THIRD-PARTY-NOTICES.txt`.

BattlePlan is an unofficial project and is not affiliated with or endorsed by Paradox Interactive. Hearts of Iron IV is a trademark of Paradox Interactive AB. The repository contains no data, assets or code from the game; at run time, the app reads what it needs from your own installation.
