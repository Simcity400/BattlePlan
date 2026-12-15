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

BattlePlan is in early alpha, so expect bugs.

## Download and install

[Download BattlePlan from GitHub Releases](https://github.com/Simcity400/BattlePlan/releases). Check the release notes for the verified Hearts of Iron IV version. Nightly builds include the latest changes.

| Platform | Download | Included |
| --- | --- | --- |
| Windows x64 | Run the setup `.exe`, choose your shortcuts, then select **Finish** to open BattlePlan | BattlePlan and BattlePlan Recorder |
| Linux x86-64 | Make the `.AppImage` executable and run it, or install the `.deb` with apt | Replay, analysis, recorder and command-line tool |

On first launch, check the detected game and Paradox user folders and the destination for recordings. Choose **Continue** to use them. You can change them later in **Settings → Folders**.

You need your own copy of HOI4 to record and to see the map and game artwork. You can explore a shared recording in Analytics before setting up the game folders.

## Record a campaign

### On Linux

Choose your game, user folder and recordings folder in BattlePlan. Recordings default to `$XDG_DATA_HOME/battleplan/captures`, usually `~/.local/share/battleplan/captures`. Choose **Open BattlePlan Recorder** in the desktop shortcut menu or run `battleplan --recorder`. For the AppImage, use its filename in place of `battleplan` or `battleplan-cli`. Open **Archive** in the Linux app to watch the result.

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

### On Windows

1. On Windows, choose **Record my campaign** in BattlePlan or open **BattlePlan Recorder** directly.
2. Load a campaign in HOI4. **Auto Record** is on by default. Click the tray icon to check the campaign flag, in-game date and recording status. For a manual start, turn off **Auto Record** and press **Record** when ready.
3. **Auto Save** saves the replay when you load another campaign or exit HOI4. To watch sooner, press **Stop**, then **Save**. Choose **Watch** on the saved campaign.

Closing or minimising the panel leaves BattlePlan Recorder running in the tray. The first time you exit HOI4 with a saved replay, the panel opens with **Watch**. Turn on **Show After Save** in its settings to see it after later sessions.

In BattlePlan Recorder settings, turn on **With BattlePlan** to start it whenever you open BattlePlan. Starting at Windows sign-in is a separate option.

The recorder reads the game state. It doesn't record your screen, control the game or turn an old HOI4 save into a replay. In multiplayer, only one person needs to record, and they don't have to be the host.

You can continue the same recording the next time you load the campaign. If you load an earlier save, BattlePlan records a new branch without overwriting the old timeline.

**After a HOI4 patch:** I update BattlePlan manually for each HOI4 patch. If your game version hasn’t been verified yet, the recorder will warn you and some data may be missing. Check [GitHub Releases](https://github.com/Simcity400/BattlePlan/releases) for supported versions.

## Watch a replay

Choose **Open a replay…**, drop a `.battleplan` file into BattlePlan, or select a recording in **Archive**. HOI4 can be closed. On your next visit BattlePlan resumes the last campaign, history and hour unless you open another file.

- Use the playback controls to pause, change speed or jump to a recorded hour.
- On campaigns with multiple histories, select **Main History** or the current history in the top bar to switch branches.
- Add and rearrange widgets to compare military, economic and political data.

To share a replay, open the recordings menu in BattlePlan Recorder, choose **Show in folder** and send the `.battleplan` file. The file keeps the recorded game state and may include data from unpublished mods. The other person needs the matching game files, DLC and mods for the original artwork. Missing artwork shows as placeholders.

## Mods

BattlePlan doesn't ship HOI4 code or assets from the game or mods. It uses the files on your computer. Mod support is experimental, so not every mod or combination of mods will work.

Keep the game and mod versions you played with if you want to revisit an older recording. If the game or a mod has updated and you no longer have the matching files, some things in the replay may look wrong.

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
- Run `battleplan-cli --help` for command-line playback, inspection and export.

## License

BattlePlan is free software under the [MIT License](LICENSE).

Third-party notices are in [LICENSES](LICENSES/) and are bundled with the app as `THIRD-PARTY-NOTICES.txt`.

BattlePlan is an unofficial project and is not affiliated with or endorsed by Paradox Interactive. Hearts of Iron IV is a trademark of Paradox Interactive AB. The repository contains no data, assets or code from the game; at run time, the app reads what it needs from your own installation.
