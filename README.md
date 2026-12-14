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

[Download BattlePlan from GitHub Releases](https://github.com/Simcity400/BattlePlan/releases). You need your own copy of Hearts of Iron IV.

| Platform | BattlePlan desktop app | BattlePlan Recorder |
| --- | --- | --- |
| Windows | Replay and analyse campaigns | Record while HOI4 is running |
| Linux | Replay and analyse campaigns | Not available yet |

The Windows installer includes two apps:

- **BattlePlan** (`battleplan.exe`): Open `.battleplan` files, replay campaigns and explore them with widgets.
- **BattlePlan Recorder** (`battleplan-recorder.exe`): Run this while you play HOI4 to record a campaign.

Linux packages include the desktop app and command-line tool, but not the recorder. Use the app settings to choose between the stable and nightly update channels.

## Record a campaign

1. Start HOI4 and run **BattlePlan Recorder** on Windows.
2. Open the recorder from the system tray and press **Record**. You can start at any point in the campaign.
3. When you're done, press **Stop**, then **Save**. The `.battleplan` file is your recording.

The recorder reads the game state. It doesn't record your screen, control the game or turn an old HOI4 save into a replay. In multiplayer, only one person needs to record, and they don't have to be the host.

You can continue the same recording the next time you load the campaign. If you load an earlier save, BattlePlan records a new branch without overwriting the old timeline.

**After a HOI4 patch:** I update BattlePlan manually for each HOI4 patch. If your game version hasn’t been verified yet, the recorder will warn you and some data may be missing. Check [GitHub Releases](https://github.com/Simcity400/BattlePlan/releases) for supported versions.

## Watch a replay

Open the `.battleplan` file in the **BattlePlan desktop app**. You don't need HOI4 running, but playback is separate from recording: save the recording before you try to watch it.

- Use the playback controls to pause, change speed or jump to a recorded hour.
- Open **Campaign History** in the top bar to switch branches.
- Add and rearrange widgets to compare military, economic and political data.

To share a replay, send the `.battleplan` file, not your HOI4 save. The file keeps the recorded game state. For the original artwork, the other person needs the matching game files, DLC and mods; missing artwork shows as placeholders. A shared recording can contain data from the mods you played with, including unpublished mods.

## Mods

BattlePlan doesn't ship HOI4 code or assets from the game or mods. It uses the files on your computer. Mod support is experimental, so not every mod or combination of mods will work.

Keep the game and mod versions you played with if you want to revisit an older recording. If the game or a mod has updated and you no longer have the matching files, some things in the replay may look wrong.

## Performance and file size

In my tests, recording slowed the game by about **15%** when it was running fast. Late in the war, the slowdown dropped to nearly zero because the game ran slower and the recorder had more time to work. I measured up to **800 MB** of extra RAM in vanilla and **1.5 GB** with heavy mods like Millennium Dawn.

A 15-year vanilla campaign I recorded took about **1.5 GB** on disk. Results vary with campaign length, hardware and mods.

## Help

- [Discord FAQ](https://discord.com/channels/1552506583634813000/1554013082043289721) for common questions.
- [GitHub Issues](https://github.com/Simcity400/BattlePlan/issues) for bugs and feature requests.
- Run `battleplan-cli --help` for command-line playback, inspection and export.

## License

BattlePlan is free software under the [MIT License](LICENSE).

This software is based in part on the work of the Independent JPEG Group. It uses the Rust `image` library for several texture formats and includes a modified Rust adaptation of PhysicsFS in the archive reader. The refresh icon is from Lucide. Third-party notices are in [LICENSES](LICENSES/); the installed app carries them combined in `THIRD-PARTY-NOTICES.txt`.

BattlePlan is an unofficial project and is not affiliated with or endorsed by Paradox Interactive. Hearts of Iron IV is a trademark of Paradox Interactive AB. The repository contains no data, assets or code from the game; at run time, the app reads what it needs from your own installation.
