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

BattlePlan records your Hearts of Iron IV campaign while you play, then replays it in a desktop app on Windows or Linux. Scrub to any hour, follow the front on a map drawn the way the game draws it, and dig into a campaign's military, economic and political history in a dashboard you arrange yourself.

## What you get

- **Your whole campaign, hour by hour.** Rewind, pause or fast-forward through every recorded hour.
- **The game's map, redrawn.** Units, fronts, battles, weather, day and night, and over a dozen map modes, from any country's point of view and with its fog of war.
- **A dashboard you build.** Charts, races, tables, timelines and breakdowns for armies, economies, research, diplomacy and more. Tooltips and drill-downs show the detail behind each value.
- **Mod Compatibility.** I can't guarantee that all mods will work but I'm trying hard to make sure they do.
- **Read-only.** The recorder only reads the game. It never pauses, saves or controls it.
- **Open.** Completely free and Open Source. Always 

## Important to Know
- **Game and artwork.** Use your own copy of Hearts of Iron IV. BattlePlan reads artwork from your installed game, DLC and mods. Missing artwork appears as a labelled placeholder.
- **Performance and storage.** Recording adds work at high game speeds. The slowdown and recording size depend on your hardware, campaign length and mods.
- **Recording compatibility.** Format 1 is the first released format. Later releases open these recordings using their recorded facts, even after a game or mod update. BattlePlan may refresh the analytics the first time you open a recording after an update. Campaigns from earlier development formats need a new recording.
- **Multiplayer Compatibility** The recorder does work in multiplayer games. Please note that it cannot be played back while recording.
- **Platforms.** Watch replays on Windows or Linux. Linux recording supports the Windows game through Steam Proton and a limited preview for the native Linux game.


## Install

[Download BattlePlan](https://github.com/Simcity400/BattlePlan/releases) for Windows or Linux. The Debian package and AppImage include the replay app, command line and recorder. The Windows installer adds `battleplan-cli` to your PATH and installs two apps.

- **BattlePlan**: the replay app, with the campaign map and the dashboard.
- **BattlePlan Recorder**: a small tray app that records while you play.

Updates arrive in the app. Choose the **stable** or **nightly** channel in **Settings**, and a badge shows when a new version is ready to download.

**Upgrading from a November nightly.** Set up your pages, layouts and appearance again in the new app. The installer keeps your old profile on disk. Campaigns saved in the earlier H4COLUMN and H4RP development formats need to be recorded again.

## How it works

```mermaid
flowchart LR
    game["Hearts of Iron IV<br/>(your game)"] -->|reads memory, every game hour| collector["collector.dll"]
    collector --> spool["Recoverable spool"]
    spool -->|written as hours arrive| file[".battleplan recording"]
    file --> app["BattlePlan app"]
    app --> map["Campaign map"]
    app --> dash["Dashboard"]
```

1. **Attach.** The recorder finds the running game, checks the version and loads `collector.dll`.
2. **Observe.** Every game hour the collector reads the game's state, and hooks catch events between hours. It only reads.
3. **Write.** Readings are copied out straight away and encoded in the background into a spool file that survives crashes.
4. **Publish.** The recorder writes the indexed, compressed `.battleplan` file as hours arrive and trims the spool as it goes. Stopping finishes the file.
5. **Replay.** The app opens the recording and reads every chart and map hour straight from it.

## Record a campaign

### On Linux

Choose your game, user folder and recordings folder in BattlePlan. Recordings default to `$XDG_DATA_HOME/battleplan/captures`, usually `~/.local/share/battleplan/captures`. Choose **Open BattlePlan Recorder** in the desktop shortcut menu or run `battleplan --recorder`. For the AppImage, use its filename in place of `battleplan` or `battleplan-cli`. Open **Campaigns** in the Linux app to watch the result.

#### Native Linux game preview

1. Start the native game once from Steam. Set the language and mod playset, then exit the game and keep Steam running.
2. Open BattlePlan Recorder and confirm the launch. Load a campaign in the game it opens. The recorder reads this child process with your ordinary Linux permissions.
3. Use `battleplan-cli record status` to check that the recorder has captured the first hour. Open the recorder again to stop and save, or exit the game.

The preview targets the x86-64 Linux build of Operation Postern 1.20.2. It records players, country identities, politics, national focuses, experience, command power, fuel stocks and consumers, research slots and progress, technology, factions, wars, world tension, buildings, resources, factory totals, production lines, stockpiles, territory, cores and claims, weather and game scores. It also captures special project programs, scientist assignments, facility map flags and breakthrough points.

At country level, BattlePlan records the ordered lists of owned, controlled and core states, the first division and the pride of the fleet reference. It reads the game's recruitment, movement, attack, air combat, naval detection and mine effect modifiers when available.

Military coverage includes division templates and garrison selections, equipment and manpower, division movement and panel stats, province unit order, land battles, army orders, fleets, ships, naval bases, naval battle participants, supply hub motorization and floating harbor deployments. The recorder also reads air bases, carrier ownership, wings and transfers, theatres, aces, regional missions, regional air power, spotting, combat records and air statistics. It tracks which countries contribute to each side through their diplomatic relations.

Some research entries show a technology ID when the name is unavailable. Completion estimates depend on which modifiers were recorded. BattlePlan samples pause and speed changes between updates. The clock shows partial coverage. Player orders, eAPM, detailed naval results, production modifiers and some other game tables are unavailable. If the game advances during capture, the recorder can miss hours. The recording marks those gaps. Use Steam Proton for the full Windows collector.

#### Steam Proton

1. In Steam, open **Hearts of Iron IV → Properties → Compatibility**, enable the compatibility tool and select Proton. Steam downloads the Windows build of the game.
2. Choose the language and mod playset in the Paradox launcher, then load a campaign. BattlePlan looks for the game's Proton prefix in the same Steam library.
3. Open BattlePlan Recorder. Its **Open BattlePlan** button launches the Windows app through Proton.

The first recording checks the game, DLC and mod files. Wait for the recorder to show that it's recording before advancing the game clock. If your desktop hides tray icons, run `battleplan --recorder` again to reopen the panel.

### With BattlePlan Recorder

On Windows the replay app starts it for you. You can also run `battleplan-recorder.exe` on its own, or have it start with Windows.

1. Start the game.
2. Click the tray icon, then press **Record**, or turn on automatic recording for this campaign or for every campaign.
3. Play normally. Closing the panel or the replay app doesn't stop recording.
4. Press **Stop**, then **Save** to publish the replay or **Discard** to throw away the current campaign's session. With **Auto save** on, quitting the game saves automatically; otherwise the campaign waits under **Not saved yet**.

On Windows, recordings go to `%LOCALAPPDATA%\BattlePlan\captures` by default, which is also the replay app's library. Later sessions of the same campaign continue the same file. Choose **Next time it loads: New file** to start a fresh one.

### With the command line

`battleplan-cli record start --confirm`, `record status` and `record stop --confirm` drive BattlePlan Recorder, so you and your tools share one recorder.

For development, `battleplan-cli dev record` records standalone into one folder only:

```powershell
battleplan-cli dev record --once --out <capture folder> --user-dir <Paradox user folder> --confirm
```

For the Windows game, including Proton, start the game first. With `--once`, quitting the game finishes the recording. Without it, the recorder waits for the next game. Press Ctrl+C to stop. The standalone recorder refuses to start while the tray app is recording.

For the native Linux game, `dev record` launches one game and saves when it exits. Use `--game-dir <installation>` to choose a native installation or `--continue-last-save` to load the last campaign. Run `battleplan-cli dev detach --out <capture folder>` from another terminal to stop and save on either platform.

## Use BattlePlan from AI agents and scripts

`battleplan-cli` (on your PATH after installing) reads recordings and their datasets, renders and exports, drives the app headless or in your open window, and records. Every command replies with one JSON line; values that weren't recorded say why instead of reading as zero. `battleplan-cli --help` lists the commands and `battleplan-cli schema COMMAND` gives one command's full contract. Commands that write a file, record, or change your window need `--confirm`, and an agent driving your window shows an **Agent · Stop** chip in the top bar.

The same commands are MCP tools for agents such as Claude Code and Codex:

```powershell
claude mcp add --scope user battleplan -- battleplan-cli mcp
```

or, for Codex, in `~/.codex/config.toml`:

```toml
[mcp_servers.battleplan]
command = "battleplan-cli"
args = ["mcp"]
tool_timeout_sec = 600
```

## Watch a replay

- Under **Campaigns** in the sidebar, press **+** to open a `.battleplan` file. **Archive** lists the other recordings in your library.
- In **Settings > Folders**, choose your game and Paradox user folders.
- Use the playback clock to play, pause, step, change speed and seek. Switch branches under **Map settings > History**. You can line up several recordings at once.
- Press **Edit** to add, move, resize or remove widgets, then **Save** the layout.

Damaged recordings open up to their last intact save point, with a notice about what's missing.

### Campaign map

- Watch from the recording player's point of view or any other country, with fog of war and day and night.
- See units, orders and routes, battle plans, land and naval battles, raids, buildings, resources and weather. Hover for game-style detail windows.
- Map modes include political, terrain, states, factions, players, ideology, resistance, compliance, manpower, infrastructure, diplomacy, operatives, resources, air, navy and raids, plus scripted modes from the recorded mods.
- Use F12 to switch between the normal camera and the free **Fly** and **Walk** cameras. **Pop out map** opens a second window.
- Game sounds, ambience and music play, with volume controls.
- Export map images from the app.

### Dashboard

- **Countries and factions:** scoreboard and game score, army, air and navy strength, factories, territory, fuel, nukes, experience.
- **Economy:** production, equipment designs and stockpiles, losses, construction, trade, resources, lend-lease, market contracts, licences, naval repairs.
- **War:** wars and war goals, casualties, land and naval battles, ships sunk, air losses, bombing, raids, peace deals, territory changes.
- **Politics:** political power, stability and war support, parties and elections, national spirits and focuses, subjects, civil wars, world tension, diplomacy.
- **Research and intelligence:** research, doctrines, special projects, intelligence agencies, operatives, decryption.
- **Units and leaders:** division templates, equipment and training, unit histories, generals, admirals, air aces.

Tooltips and drill-downs show the detail behind each value.

## Mods

- A recording remembers the exact base game, DLC and mod list it was made with, and playback uses that list, not whatever your launcher has selected. Install the same mods for full detail.
- You can pick visual mods for artwork, interface, fonts and models. They change how things look, never the recorded facts.
- A recording carries the game facts it needs (definitions, localisation, executable tables, map layout), read from the game, DLC and mods. It names that content by identity and hash, not by where it's installed, but the content itself is copied as is. Sharing a recording shares that content, including from unpublished mods.
- Recordings from other people are treated as untrusted. Readers check every size and count, and damaged parts become named gaps.

## Diagnostics and recovery

- **Settings > Diagnostics** (or Ctrl+F3) shows map diagnostics.
- `battleplan-cli dev` has offline developer tools (unstable output):

```powershell
battleplan-cli dev inspect <replay>                                     # identity, branches, hours, gaps, coverage
battleplan-cli dev metrics <replay> <branch> <first hour> <last hour>   # recorded capture timings
battleplan-cli dev sizes <replay> [--json]                              # size by table
battleplan-cli dev derived <replay> --game-dir <game> --user-dir <user> # check playback calculations on Windows
```

- If a recording didn't finish cleanly, its session folder is kept. Once the game has exited, `battleplan-cli dev finalize <session folder> --out <capture folder>` recovers the readable part.

## Build from source

On Ubuntu 24.04, run `tools/linux-setup.sh`, then `python3 tools/cargo.py build -p app-shell --bin battleplan`. For Proton recording, put the matching Windows x64 builds of `battleplan.exe`, `battleplan-recorder.exe` and `collector.dll` in a `proton` directory beside the Linux executable. The release workflow does this for both Linux packages.

On Windows, build the desktop app, CLI, recorder and collector together.

```powershell
python tools/cargo.py build -p app-shell -p battleplan-cli -p recorder-app -p collector
```

## License

BattlePlan is free software under the [MIT License](LICENSE).

This software is based in part on the work of the Independent JPEG Group. It uses the Rust `image` library for several texture formats and includes a modified Rust adaptation of PhysicsFS in the archive reader. The refresh icon is from Lucide. Third-party notices are in [LICENSES](LICENSES/); the installed app carries them combined in `THIRD-PARTY-NOTICES.txt`.

BattlePlan is an unofficial project and is not affiliated with or endorsed by Paradox Interactive. Hearts of Iron IV is a trademark of Paradox Interactive AB. The repository contains no data, assets or code from the game; at run time, the app reads what it needs from your own installation.
