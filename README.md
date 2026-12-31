<p align="center">
  <img src="./packaging/windows/assets/icon.svg" width="80" height="80" alt="BattlePlan logo" />
</p>

<h1 align="center">BattlePlan</h1>

<p align="center">Record your Hearts of Iron IV campaigns. Replay every hour of the war.</p>

<p align="center">
  <a href="https://github.com/Simcity400/BattlePlan/releases"><strong>Download</strong></a> ·
  <a href="#record-a-campaign">Record</a> ·
  <a href="#watch-a-replay">Watch</a> ·
  <a href="#help">Help</a>
</p>

BattlePlan records your campaign while you play. Afterwards you can watch the whole war again on the map, see it from any country's side, and look at charts of your armies, industry and economy.

BattlePlan is in early alpha, so expect bugs.

## Install

You need your own copy of Hearts of Iron IV and a graphics card that supports Vulkan. Most from the last ten years do.

1. Download the Windows setup file from the [releases page](https://github.com/Simcity400/BattlePlan/releases) and run it.
2. Windows may say **Windows protected your PC**, because the installer isn't signed yet. If you downloaded it from the releases page, choose **More info**, then **Run anyway**.
3. Open BattlePlan, check that it found your game, and choose **Get Started**.

BattlePlan downloads updates by itself and tells you when one is ready.

**On Linux**, download the `.deb` or the `.AppImage` instead. Recording the Linux version of the game is still being tested.

## Record a campaign

1. Choose **Record Campaign** in BattlePlan. If a replay is open, use the recorder button in the sidebar instead.
2. Load your campaign in the game and play. Recording starts by itself.
3. When you leave the game, the replay is saved. Choose **Watch** to open it.

Good to know:

- Play the same campaign another day and the recording carries on. If you go back to an older save, both versions of the war are kept.
- In multiplayer, only one person needs to record. It doesn't have to be the host.
- BattlePlan can't turn an old save into a replay. It has to be running while you play.
- It only reads the game. It never changes your game or your saves.
- After a game update, BattlePlan may need an update too. The recorder warns you if it doesn't know your version yet. This version is made for Hearts of Iron IV 1.20.2.1.

## Watch a replay

Choose **Open A Replay**, or drag a recording into BattlePlan. The game doesn't need to be running.

Press play, change the speed, or jump to any hour. Add charts and move them around to build your own pages.

**To share a replay**, choose **Show In Folder** in the recorder and send the `.battleplan` file. Your friend needs the game, and the same DLC and mods, for the map to look right.

## Mods

Mod support is still experimental, so some mods won't work. Keep the mod versions you played with. If a mod changes later, parts of an old replay may look wrong.

## Help

- **The map or pictures are missing:** go to **Settings → Folders** and choose **Detect Folders**.
- **A replay is missing:** choose **Locate File** and pick the `.battleplan` file.
- **Your computer or the recorder stopped while recording:** open the recorder and choose **Recover**. If only the game crashed, the replay is saved as usual.
- **Something else:** read the [Discord FAQ](https://discord.com/channels/1552506583634813000/1554013082043289721) or [report a problem](https://github.com/Simcity400/BattlePlan/issues/new). Say what you did, what happened, and which game version and mods you use.

## For developers

BattlePlan has a command-line tool that AI agents can use too: run `battleplan-cli --help`. To build BattlePlan yourself, follow [the build steps](docs/adr/1462-pinned-compiler.md#building-on-your-computer).

## License

BattlePlan is free under the [MIT License](LICENSE). Some parts come from other projects and keep [their own licenses](LICENSES/).

BattlePlan is a fan project. It isn't made or endorsed by Paradox Interactive, and it contains no files from the game. Hearts of Iron IV is a trademark of Paradox Interactive AB.
