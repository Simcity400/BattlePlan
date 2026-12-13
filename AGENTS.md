# Working on BattlePlan

BattlePlan records campaigns and replays them in a Windows app. The recording is the product: if it is wrong or silently incomplete, everything built on it is wrong.

Prefer simple systems and honest data. Understand the real constraint, then build the smallest model that makes correct behaviour unsurprising. Don't keep complexity because it exists, and don't add machinery because it looks thorough. Fight scope creep: do the task, completely, and no more.

If a rule here fights the task in front of you, say so and get a human sign-off before breaking it. CI, lints and `tools/agent_guard.py` hold every rule a machine can check; this file holds only what they cannot.

## Asking the user

- Never put a question in an ordinary reply: it is not seen or answered. Ask only with the question tool (`AskUserQuestion`), and make each question stand on its own.

## Glossary

Use these words for these things.

- **you** is the agent reading this file. **we** and **maintainers** are the people building BattlePlan. **user** is the person recording and watching campaigns.
- **game** is the supported strategy game. **mod stack** is the mods and DLC a recording was made with.
- **collector** is `collector.dll`, loaded into the game; it only reads game memory. **recorder** is the tray app (`battleplan-recorder.exe`) that attaches the collector and writes the recording. **recorder CLI** is `battleplan-cli dev record --out DIR`; agents record with it, never the tray app.
- **spool** is the recoverable file written while recording. **recording** (or **replay**) is the published, indexed `.battleplan` file. **branch** is a continuous stretch of history; a load, a new session or a jump in time starts a new one.
- **viewer** is the map. **dashboard** is the chart, table and timeline overview; `dashboard-core` is its contract and names no product. **desktop app** is the native program around both (`battleplan.exe`, package `app-shell`).
- **popup** is a separate window that opens over the page from a widget, the map or another popup. It uses the time setting of the widget it came from (a popup's popup inherits it; with no widget behind it, it follows the timeline) and has no time control of its own; to show it independently, add it as its own widget. **drill-down** keeps the widget's own area and changes what that widget shows in place.

## Ways to hurt yourself

1. **Commands.** Never run what `tools/agent_guard.py` refuses: killing by name, the shared stash, another Cargo target dir or job count, `cargo check`, test suites, writing to the user's data, a `dev record` without `--out`, a game launch outside the lock. Claude Code runs it as a hook; elsewhere, run `python tools/agent_guard.py -- <command>` first.
2. **The user's things.** The game install and the Paradox user folder are the user's: read or copy, never write. Test against a copy in your own capture folder.
3. **The machine.** Take folders from arguments, settings or the environment (`BATTLEPLAN_CAPTURES` for capture folders), never from this machine.
4. **Leaving a mess.** Make worktrees with T3 Code, or `git worktree add` beside the existing ones. When done, delete the worktree, branch, build folder and captures.
5. **Stale agents.** Never message an agent idle over an hour, except Astra or Sol; brief a fresh one.

## The game

- Recorded facts and numbers match the game exactly, never harsher or guessed. Map visuals may differ for experience or speed: record each in an ADR, and ask when unclear.
- The collector only reads game memory: never call game functions, and copy what you need before the game moves on.
- Name offsets for what they are. Read game data from the user's own installation at run time.
- A recording carries every game fact it needs (definitions, localisation, executable tables, map layout), so playback never takes facts from the installed game. Art comes from the current installation; missing art is a named placeholder.
- An unrecognised game build is a warning, never a refusal. Each build-specific part verifies itself.
- Mods are first-class: read content through the recorded mod stack, hard-code nothing from vanilla, and refuse anything unsupported by name.
- Game sites are `engine_sites::Rva` keys resolved only through the located image (`engine_sites::at`, `hook`, `which`), never as base + offset.

## Hit every surface

The most common defect here is a change that works on the tested path and is missing elsewhere. Before calling work done, walk this list and say which entries applied:

- **Format ends.** A recording-format change touches the collector, the recorder (the `recorder` crate the tray app and the CLI share), the replay reader and writer, the query layer, the viewer, the dashboard and the UI together, in one PR. Released recordings always open; their facts are never rewritten.
- **Entry points.** A stat reachable from one dashboard widget is usually also wanted in the map viewer, other widgets, the tray app and `battleplan-cli`. Fixing one is not fixing the feature.
- **Missing data.** Every reading has a "not recorded" state, never as zero, blank or a guess. Only a map visual may stand in, noted in debug output.
- **Mods and versions.** Check vanilla against a mod stack and different DLC sets. Every new read has a named refusal for the unsupported content it cannot handle.

## Building and verifying

- Build `--release` only for perf runs or non-UI binaries; ship via Actions. Before review run `python tools/cargo.py clippy --changed` (only changed crates).
- Use Boat only on request or with overflow enabled.
- CI runs suites. Merge on green `check` only. Just before pushing run `python tools/ci.py check` once. Checks go in `tools/ci.toml`.
- Test behaviour that can break: format readers and writers, recovery, parsing of game and mod files, and the logic a bug fix changed. Leave out what the types already guarantee and tests that mirror the implementation.
- Extend before you add: put the case in an existing test where one fits. Test at the lowest layer that fails on `main`, not again in a wrapper.
- A logic, data or format bug gets a failing test first, then the fix. A recording bug gets a `recorder-oracle-*` case that fails before the fix. A purely visual bug gets before/after captures and no test. Flaky tests are fixed, not retried.
- Check visual changes with `python tools/dev.py shot` (`--help`): fast `dev-app` rebuilds in seconds, headless PNGs; goldens stay the tests.
- A user-visible UI change gets one pass in the running app via `python tools/dev.py app` (`dev-app`, not `--release`), once after integrating. Subagents never open the window.
- One agent runs the game at a time. Load straight into a save (`-ContinueLastSave`), never through the main menu unless you need a new save.

## Code

- Design every part, new or changed, as the best solution from scratch, not a patch on what is there, as fast and efficient as it can be.
- Design for 1,500 countries. No caps we made up.
- A decision code cannot carry goes in the ADR for its subject in `docs/adr/`, not in a comment.

## Pull requests

- Never make a PR unless the developer asks for one. A task that says to land work counts as asking.
- One request is one complete PR. Never leave residuals unless actually blocked; then state what and why.
- Titles are plain language led by the area, as in the log: `Columnar writer: PATCH keeps list runs behind a changed count`. The body gives the problem in a sentence or two, then the fix, and ends with the model and harness that did the work.
- UI changes need before/after images, and motion or timing a short video. Upload them to the PR; never commit PR-only assets.
- Review every PR with the Astra Loop (GPT-6.3 Astra, xhigh, never on a priority tier) before merging. Verify findings against the source: fix real ones, explain dismissals, push back on scope creep.
- For each finding, describe how a user could encounter it and assess the likelihood with evidence. If the likelihood is low, classify it as a non-blocking nit regardless of impact.
- To babysit, call `watch_pull_request` and end your turn. Don't poll or sleep. Stop when checks and reviews are green on the latest commit.

## Documentation

- When a change makes existing doc text wrong, fix or delete that text. Plans, research notes and scratch files stay outside the worktree.
- Turn a recurring review finding into a check, a type or a test, not into text here.

## Reverse engineering

- `hoi4re` looks up decompiled game code and stores what we learn about it (`--help` lists commands). Only record names the code clearly supports, with the evidence.
