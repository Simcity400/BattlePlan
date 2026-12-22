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

Open **Naval Simulator** to test a fleet before you build it. Fight any two navies with the game’s own rules, from the game’s 1936 and 1939 starts, a task force in a recording or designs of your own, and let it search for the best fleet you can afford.

BattlePlan is in early alpha, so expect bugs.

## Download and install

[Download BattlePlan from GitHub Releases](https://github.com/Simcity400/BattlePlan/releases). Check the release notes for the verified Hearts of Iron IV version. Nightly builds include the latest changes.

| Platform | Download | Included |
| --- | --- | --- |
| Windows x64 | Run the setup `.exe`, choose your shortcuts, then select **Finish** to open BattlePlan | BattlePlan and BattlePlan Recorder |
| Linux x86-64 (Experimental and playback only)| Make the `.AppImage` executable and run it, or install the `.deb` with apt | Replay and analysis, plus the command-line tool |

On first launch, review the game, Paradox user and recordings folders, then choose **Get started**. Use the button beside a folder to choose a different location. You can change these later in **Settings → Folders**.

You need your own copy of HOI4 to record and to see the map and game artwork. You can explore a shared recording in Analytics before setting up the game folders.

## Record a campaign

1. On Windows, choose **Record my campaign** in BattlePlan or open **BattlePlan Recorder** directly.
2. Load a campaign in HOI4. **Auto Record** is on by default. Click the tray icon to check the campaign flag, in-game date and recording status. For a manual start, turn off **Auto Record** and press **Record** when ready.
3. **Auto Save** saves the replay when you load another campaign or exit HOI4. To watch sooner, press **Stop**, then **Save**. Choose **Watch** on the saved campaign.

Closing or minimising the panel leaves BattlePlan Recorder running in the tray. The first time you exit HOI4 with a saved replay, the panel opens with **Watch**. Turn on **Show After Save** in its settings to see it after later sessions.

In BattlePlan Recorder settings, turn on **With BattlePlan** to start it whenever you open BattlePlan, or **With Windows** to start it when you sign in.

The recorder reads the game state. It doesn't record your screen, control the game or turn an old HOI4 save into a replay. In multiplayer, only one person needs to record, and they don't have to be the host.

You can continue the same recording the next time you load the campaign. If you load an earlier save, BattlePlan records a new branch without overwriting the old timeline.

**After a HOI4 patch:** I update BattlePlan manually for each HOI4 patch. If your game version hasn’t been verified yet, the recorder will warn you and some data may be missing. Check [GitHub Releases](https://github.com/Simcity400/BattlePlan/releases) for supported versions.

## Watch a replay

Choose **Open a replay…**, drop a `.battleplan` file into BattlePlan, or select a recording in **Archive**. HOI4 can be closed. On your next visit BattlePlan resumes the last campaign, branch and hour unless you open another file.

- Use the playback controls to pause, change speed or jump to a recorded hour.
- To switch branches, select **Main Branches** or the current branch name in the top bar.
- Add and rearrange widgets to compare military, economic and political data.

To share a replay, open the recordings menu in BattlePlan Recorder, choose **Show in folder** and send the `.battleplan` file. The file keeps the recorded game state and may include data from unpublished mods. The other person needs the matching game files, DLC and mods for the original artwork. Missing artwork shows as placeholders.

## Mods

BattlePlan doesn't ship HOI4 code or assets from the game or mods. It uses the files on your computer. Mod support is experimental, so not every mod or combination of mods will work.

Keep the game and mod versions you played with if you want to revisit an older recording. If the game or a mod has updated and you no longer have the matching files, some things in the replay may look wrong.

## Use it from an AI agent or a script

BattlePlan installs `battleplan-cli`, which reads recordings, renders pictures and videos, drives the app and controls the recorder. Every command replies with one line of JSON.

It is also an MCP server, so an AI agent can answer questions about your campaigns. In Claude Code:

```
claude mcp add --scope user battleplan -- battleplan-cli mcp
```

Other MCP clients run the command `battleplan-cli` with the argument `mcp`; they need to support MCP version 2026-07-28 or newer. The agent works in your BattlePlan window when it is open, or in a hidden copy of the app. It never writes to the game, your save games or a recording.

`battleplan-cli --help` lists the commands, and `battleplan-cli data --help` a group of them.

## Performance and file size

In my tests, recording slowed the game by about **15%** when it was running fast. Late in the war, the slowdown dropped to nearly zero because the game ran slower and the recorder had more time to work. I measured up to **800 MB** of extra RAM in vanilla and **1.5 GB** with heavy mods like Millennium Dawn.

A 15-year vanilla campaign I recorded took about **1.5 GB** on disk. Results vary with campaign length, hardware and mods.

## Help

- **Missing map or artwork** — Open **Settings → Folders** and choose **Detect Folders** or browse to the HOI4 installation and Paradox user folder.
- **Missing replay** — Choose **Locate file…** and select the moved `.battleplan` file. In BattlePlan Recorder, choose **Recover** for an interrupted session or **Save** for a session waiting to be saved.
- **Newer replay format** — Choose **Check for updates** on the replay. When an upgrade is available, choose **Download update**, then **Update and reopen**.
- **Reporting a problem** — Review the **Support Report** under **Settings → About & Data** before copying it into a report.
- [Discord FAQ](https://discord.com/channels/1552506583634813000/1554013082043289721) for common questions.
- [GitHub Issues](https://github.com/Simcity400/BattlePlan/issues) for bugs and feature requests.

## License

BattlePlan is free software under the [MIT License](LICENSE).

Third-party notices are in [LICENSES](LICENSES/) and are bundled with the app as `THIRD-PARTY-NOTICES.txt`.

BattlePlan is an unofficial project and is not affiliated with or endorsed by Paradox Interactive. Hearts of Iron IV is a trademark of Paradox Interactive AB. The repository contains no data, assets or code from the game; at run time, the app reads what it needs from your own installation.
