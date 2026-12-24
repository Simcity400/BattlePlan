# Working on BattlePlan

BattlePlan records campaigns and replays them in a Windows app. The recording is the product: if it is wrong or silently incomplete, everything built on it is wrong.

`docs/adr/` is background. CI, lints and `tools/agent_guard.py` hold every rule a machine can check.

## Asking the user

- Never put a question in an ordinary reply: it is not seen or answered. Ask only with the question tool (`AskUserQuestion`), and make each question stand on its own.
- Write to the user in their own words. They don't know our names for code, tests, builds or steps: say what each means for them.

## Glossary

Use these words for these things.

- **you** is the agent reading this file. **we** and **maintainers** are the people building BattlePlan. **user** is the person recording and watching campaigns.
- **game** is the supported strategy game. **mod stack** is the mods and DLC a recording was made with.
- **collector** is `collector.dll`, loaded into the game. **recorder** is the tray app (`battleplan-recorder.exe`) that attaches the collector and writes the recording. **recorder CLI** is `battleplan-cli dev record --out DIR`; agents record with it, never the tray app.
- **spool** is the recoverable file written while recording. **recording** (or **replay**) is the published, indexed `.battleplan` file. **branch** is a continuous stretch of history; a load, a new session or a jump in time starts a new one.
- **viewer** is the map. **dashboard** is the chart, table and timeline overview; `dashboard-core` is its contract and names no product. **desktop app** is the native program around both (`battleplan.exe`, package `app-shell`).
- **popup** is a window over the page from a widget, the map or a popup; it shows its widget's time, with no time control. **drill-down** changes a widget in place.

## Ways to hurt yourself

1. **Commands.** Never get round a refusal of `tools/agent_guard.py`; it says what to do instead. Without its hook, ask it first: `python tools/agent_guard.py -- <command>`.
2. **The user's things.** The game install and the Paradox user folder are the user's: read or copy, never write. Test against a copy in your own capture folder.
3. **The machine.** Take folders from arguments, settings or the environment (`BATTLEPLAN_CAPTURES` for capture folders), never from this machine. It is shared and never quiet: don't wait for that, time two builds in turns.
4. **Leaving a mess.** Make worktrees with T3 Code, or `git worktree add` beside the existing ones. When done, delete the worktree, branch, build folder and captures.
5. **Stale agents.** Never message an agent idle over an hour, except Astra or Sol; brief a fresh one.

## The game

- Recorded facts and numbers match the game exactly, never harsher or guessed. Map visuals may differ for experience or speed: record each in an ADR, and ask when unclear.
- The collector only reads game memory: never call game functions, and copy what you need before the game moves on.
- Name offsets for what they are. Read game data from the user's own installation at run time.
- An unrecognised game build is a warning, never a refusal. Each build-specific part verifies itself.
- Mods are first-class: read content through the recorded mod stack, hard-code nothing from vanilla, and refuse anything unsupported by name.
- Game sites are `engine_sites::Rva` keys resolved only through the located image (`engine_sites::at`, `hook`, `which`), never as base + offset.

## Changing things

- Prefer deleting to adding. Say in the PR what the change removed.
- A reported fault stands for its pattern: fix it everywhere and name the places.
- Design every part, new or changed, as the best solution from scratch, not a patch on what is there. No caps we made up.
- A recording-format change moves every end in one PR: collector, recorder, reader and writer, query layer, viewer and dashboard. Released recordings always open.
- When a change makes doc text wrong, fix or delete that text. Plans, notes and scratch files stay outside the worktree.

## Proving it works

- Check by running the real thing. End-to-end tests in `crates/app-shell/tests` drive the app and its command line; add a case there when a fixed bug could come back. Unit tests: only where `tools/check-unit-tests.py` allows them.
- Show evidence, not claims: the command and what it printed, a picture from `python tools/dev.py shot`, or the same `battleplan-cli` read before and after.
- Before review run `python tools/cargo.py clippy --changed`. Just before pushing run `python tools/ci.py check` once. CI runs the suite; merge on green `check` only.
- Build `--release` only for perf runs or non-UI binaries; ship via Actions. Use Boat only on request or with overflow enabled.
- One agent runs the game at a time. Load straight into a save (`-ContinueLastSave`), never through the main menu unless you need a new save.

## Pull requests

- Make a PR only when the developer asks for one, or for the work to land.
- One request is one complete PR. Fix every real bug you or a review find in the files you touch, old or unlikely. Hand back only what is blocked.
- Titles are plain language led by the area, as in the log: `Columnar writer: PATCH keeps list runs behind a changed count`. The body gives the problem in a sentence or two, then the fix, then the model and harness that did the work.
- UI changes need pictures, and motion or timing a short video. Upload them to the PR; never commit PR-only assets.
- Review every PR with the Astra Loop (GPT-6.3 Astra, xhigh, never on a priority tier) before merging. Check each finding against the source and show how likely a user is to meet it. Fix real ones, explain dismissals, push back on scope creep. An unlikely one is a nit: fix it without another round.
- To babysit, call `watch_pull_request` and end your turn; never poll or sleep. Stop once checks and reviews pass on the latest commit.

## Reverse engineering

- `hoi4re` looks up decompiled game code and stores what we learn about it (`--help` lists commands). Only record names the code clearly supports, with the evidence.
