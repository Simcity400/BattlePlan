# Agent interface: the BattlePlan CLI and its MCP server

Status: spec for sign-off. Nothing here is built. On sign-off the decisions move to an ADR (`docs/adr/NNNN-agent-interface.md`) and this file is deleted.

Users' own AI agents (Claude, Codex and similar) get one documented command-line interface, `battleplan-cli`, with stable JSON output. A bundled MCP server exposes the same commands as tools. The interface covers reading data, rendering and exporting, driving the app (a visible window or fully headless), and recording.

## 0. Summary

- **One executable, one command set, one executor.** `battleplan-cli` (console twin of `battleplan.exe`) runs every command. `battleplan-cli mcp` is a thin MCP layer over it: one tool per command, the same arguments, the same JSON and the same code.
- **Seven groups:**
  - discovery (`schema`);
  - library and recordings;
  - data;
  - render and export;
  - sessions;
  - the app (`app …`);
  - recording (`record …`).
- **Warm headless sessions** are separate long-lived processes. The CLI starts one on first use, talks to it over a private pipe, and it exits after an idle timeout. The MCP server uses the same session processes; it has none of its own.
- **The visible window** is the session named `window`, reached through a control pipe next to today's single-instance hand-off pipe. While an agent drives it, an "Agent" chip with a Stop button shows.
- **Read-only by default.** Every command has one declared effect. Commands that write files, record, or change the visible window need `--confirm`, and their `--help` says to ask the user first.
- **Honest values.** Every value is either a bare recorded value or an object that names its state and reason. Nothing missing ever reads as zero or blank.
- **Token economy is a design rule.** Replies are compact JSON. Rows are positional, reasons are deduplicated, and lists are capped and paged. Screenshots come back as paths, and bulk data goes to files.

Decisions that need the user are in §14.

## 1. Principles

1. **One contract, two front ends.** The CLI parser and the MCP tool layer both build the same typed `Request`, and one executor answers it with the same `Envelope`. Nothing is implemented twice.
2. **Recorded facts only.** Values come from the recording with their recorded state. The interface never fills a gap, rounds a lower bound into a value, or reads facts from the installed game.
3. **Effects are declared, not discovered.** Each command declares exactly one effect class in its schema (`read`, `writes-file`, `drives-app`, `records`, `sessions`). Confirmation and MCP annotations follow from that class.
4. **The user's things stay the user's.** Nothing writes to the game install, the Paradox user folder (which holds the save games), a save game, or a recording's raw facts. Nothing writes to the user's settings or pages unless the user drives their own window.
5. **Small by default.** An agent pays for every byte it reads. Defaults return the least that answers the question, and every list says when it was cut and how to get the rest.
6. **Stable and additive.** `schemaVersion` changes only on a break. Within a version, things are only added, following the same rule as recording format 19 (ADR 1418 §3).

## 2. What exists today, checked against the code, and the gaps this spec closes

| # | Surface today (file) | Real behaviour | Gap closed by |
|---|---|---|---|
| 1 | All commands | No envelope and no `schemaVersion`. `data` prints its own JSON, `render`/`export-video` print a bare path, and the recorder prints `key=value` text (`replay_io::inspect`). | §4 envelope |
| 2 | Exit codes | `data`: 0, 1 (unreadable) and 2 (bad request). `render`/`export-video`/app: 2 on a parse error, 1 otherwise. Recorder: 0 or 1 only. Nothing separates "refused", "not running", "busy" or "timed out". | §4.4 |
| 3 | Errors | Prose on stderr. The only stable texts are the `data` refusal constants. | §4.4 error codes |
| 4 | Help | `USAGE` text only. `render --help` returns `Err(EXPORT_USAGE)`, so asking for help prints to stderr with a `battleplan render:` prefix and exits 2 (`args.rs` `parse_export`). | §4.7, §12 |
| 5 | `battleplan.exe` | Windows-subsystem program (`app-shell/src/main.rs`). PowerShell and cmd return before it finishes and don't see its exit code unless output is redirected. `console::attach` is a workaround. | §3.1 `battleplan-cli.exe` |
| 6 | Recording argument | Spelled three ways: positional (`data read RECORDING`, `battleplan RECORDING`), `--recording FILE` (render/export, app), and recorder `inspect <file>`. | §3.5: always the first positional |
| 7 | `--join` | `data`: `SEGMENT:PARENT` as history numbers. `render`/`export-video`: `CHILD=PARENT` as strings (`app_state::session::Joins`). | §3.5: one form, `CHILD:PARENT` |
| 8 | Hours | `data`: hour or game date. `render --hour`: a fractional hour, no date. App launch: whole hours, fractions refused (`NO_FRACTION`). `export-video --from-hour/--to-hour`: whole hours, no dates. | §3.5 `WHEN` |
| 9 | Output defaults | `data datasets` prints text and needs `--json`, while `data read` prints JSON. The `--json` catalogue dumps every column of every dataset at once. | JSON always; `data datasets` vs `data describe` |
| 10 | `data read` size | Every cell is an object (`{"value":…,"state":…}`) and column keys repeat on every row. There is no column or row selection, sort, paging or sampling. 1,500 rows over 100 hours is 150,000 row objects. | §4.2, §4.6 |
| 11 | `data read`, Nothing at an hour | `table_at` turns `Found::Nothing` into a failure, so a range read stops entirely when one hour holds nothing. A gap (`Found::Gap`) is kept as a missing note; Nothing is not. | §5.3: the reading is `notRecorded` and the range goes on |
| 12 | `data read --out` | `File::create` truncates an existing file without asking. The only path check is "not the recording". | §9: `data export --confirm`, create-only unless `--overwrite`, protected roots |
| 13 | Library and details | Nothing lists the library from the command line. Recording details exist only in recorder `inspect` (text, and the recorder CLI isn't installed). Nothing lists history numbers, though `data read --branch` takes one. | §5.2 |
| 14 | Headless driver | A one-shot script (`--headless --script`). Each run pays for the device, shell, content and recording open again. Results come only through files (`shot`, `snapshot`), and the only interactive primitives are `say`/`wait-input`. | §6 sessions |
| 15 | Headless profile | Without `--data`, headless uses the user's own data folder and takes its lock (`entry.rs` `hold_instance`). It fails with "in use" while the window is open; with the window closed, it reads and can write the user's settings and pages. | §6.3 isolation |
| 16 | Snapshot | A debug dump (memory, frame counters, meter, resources, documents, the full settings), not a contract. Chrome accessibility nodes and widget semantics are separate lists, nodes have no stable refs, and tooltip values are `format!("{:?}")`. | §5.6 `app state` / `app ui` |
| 17 | Hand-off to a running window | Only `Open(path)` and `Activate` (`instance.rs`). `--branch/--hour/--camera` are dropped when handing off (`entry.rs` `hand_off`). Nothing can read or drive a running window. | §7 |
| 18 | Tray app | No external control. Its only pipe is the installer's Close/Query (`app_update::control`). Start, stop and status exist only in the panel (`Act::Record`, `Act::Stop`). | §8 |
| 19 | Recorder CLI | Not installed (the installer ships `battleplan.exe`, `battleplan-recorder.exe` and `collector.dll`). `record` without `--out` writes into the user's library. Status lives in `active.json`/`status.json` with no command to read it. Running it beside the tray app loses the game claim (`GAME_CLAIMED`). | §8: agents record through the tray app |
| 20 | Render and export | Each call creates a GPU device and shell and opens the recording again. Progress isn't reported, and warnings go to stderr. `export-video` also makes GIF and WebP. | §5.4 `export`, `--session`, progress |
| 21 | Map | The camera moves only to raw `X,Z,HEIGHT`. Nothing finds a named province, state, country or unit. | §5.6 `app map --frame` |
| 22 | Visible agent | The app has no sign that something other than the user is driving it. | §7.4 |
| 23 | Discovery | Nothing machine-readable describes the commands. | §4.7 `schema` |

The export creator spec (`export-spec.md` §10) plans `--layout` and `--slot` for the same commands. They join `render`/`export` when that work lands, and they inherit everything here.

## 3. Shape

### 3.1 Executables

- **`battleplan-cli.exe`** is a console-subsystem build of the same `app-shell` entry: a second `[[bin]]` without `windows_subsystem = "windows"`. It runs subcommands only. Given no subcommand, or a recording path, it exits 2 and names `battleplan.exe` as the program that opens a window. A console process that owned a window would keep the agent's shell waiting until the user closed it.
- **`battleplan.exe`** keeps accepting the same subcommands, since the entry is shared. The documented interface is `battleplan-cli`.
- **Linux:** one `battleplan` binary, plus a `battleplan-cli` symlink so docs and setup snippets are the same on both platforms.
- **Hidden worker subcommands** (like today's encoder worker): `session-host`, which runs a session process (§6), and the existing MF encoder worker. They aren't in `schema`.

### 3.2 Processes

```
agent ── battleplan-cli <command> ─┬─ in-process ......... schema, library, recording, data, render, export,
   │                               │                       session start|list|stop
   │                               ├─ session pipe ──────▶ session process (headless app; warm readers, GPU, shell)
   │                               ├─ window pipe ───────▶ the user's open BattlePlan window
   │                               └─ tray pipe ─────────▶ battleplan-recorder.exe (record status|start|stop)
   └─ battleplan-cli mcp (stdio) ── the same executor, the same routes; no session state of its own
```

- In-process commands that read recordings keep the opened readers in a small cache in the executor (the last four `(path, modified time, branch, joins)` keys). It pays off in long-lived processes, meaning session processes and the MCP server. A one-shot CLI call opens cold, and `--session ID` sends a read to a warm session.
- The executor is one function: `execute(Request, Progress) -> Envelope`. The CLI calls it after parsing argv. The MCP server calls it after reading a tool call. A session process calls it for each request off its pipe.

### 3.3 Which session a command runs in

`--session SESSION` names where a command runs. `SESSION` is `window` or a session ID (`[a-z0-9-]{1,32}`; `default` and `window` are reserved).

| Command kind | `--session` given | `--session` left out |
|---|---|---|
| `app …` | that session | `window` if a BattlePlan window is open on the data folder (§3.4 `--data`), else `default`, started on first use |
| `data read`, `data export`, `render`, `export`, `recording info`, `recording branches` | runs inside that session (warm) | in-process |
| everything else | not accepted | in-process |

- Only `default` starts implicitly. A named session that isn't running is `session.unknown` (exit 4) with the running IDs listed, so a typo can't leave a stray process behind.
- A state-changing `app` command that resolves to `window` without `--confirm` is refused (exit 3, §9). The refusal says to ask the user, or to pass `--session default` for a headless session. A read (`app state`, `app ui`, `app shot`) needs no flag.

### 3.4 Arguments every command takes

| Argument | Meaning |
|---|---|
| `--help` | Text help for the command (exit 0). |
| `--help --json` | That command's schema entry (§4.7), the same as `schema COMMAND`. |
| `--pretty` | Indent the JSON. The default is one compact line. |
| `--data DIR` | The BattlePlan data folder treated as the user's. It decides which window `--session window` reaches, the source of `--from-profile`, which saved pages `render`/`export` targets name, and which library `library list` reads. Default: the user's own (`platform::Folders::from_env`). It is read, never written, except by driving that folder's own window. |
| `--progress` | Long commands (`export`, `data export`, large reads, `record start`) write progress as JSON lines to stderr: `{"progress":0.42,"done":1512,"of":3600,"what":"frames"}`. Off by default, since stderr also lands in the agent's context. |

The rest of stderr is for humans and is never needed. Every reply, including every error, goes to stdout as one envelope.

### 3.5 Grammar shared by every command

- **Recording.** Always the first positional argument where a command takes one, as an absolute path or one relative to the caller's folder. The client makes every path absolute before sending it to a session, the window or the tray app, so none of them ever sees a relative path.
- **`WHEN`.** A game hour (`12345`) or a game date `YEAR.MONTH.DAY[.HOUR]` in the form `data read` already uses (`1937.3.14.12`; a date without an hour is its first hour). `render` and `app shot`, which draw in-between map motion, also take a fractional hour `12345.5`. Every other command refuses a fraction by name (`NO_FRACTION`).
- **Histories.** `--branch N` takes a history number as `recording branches` lists it. `--join CHILD:PARENT` (repeatable) takes two history numbers. The default is the main history, as the app opens it.
- **Flags.** `--name value` or `--name=value`. A repeatable flag becomes an array. A switch present means `true`. In MCP every flag is a property named in camelCase (`--from-profile` → `fromProfile`), and positional arguments have names (`recording`, `dataset`).
- **UI targets (`TARGET`).** Used by `app hover`, `click`, `scroll`, `drag`, `ui --within` and `shot --target`:
  - `"Exact accessible name"`, optionally narrowed by `--role ROLE` and `--within "Ancestor name"`;
  - `ref:e12`, a ref from the last `app ui` reply (§5.6);
  - `at:X,Y`, a point in logical pixels of the session's frame;
  - `map:X,Z`, a map world point (the units `--camera` uses).
- **Widgets (`WIDGET`).** A placement number on the shown page (`3`), `PAGE/N` (the export target form), or an exact widget title.

## 4. The JSON contract

### 4.1 Envelope

```jsonc
// success
{"schemaVersion":1,"ok":true,"command":"data read","result":{…},"warnings":[{"code":"recording.refreshed","message":"…"}]}
// failure
{"schemaVersion":1,"ok":false,"command":"data read","error":{"code":"dataset.unknown","class":"usage","message":"No dataset is named world.contries.","hint":"Nearest: world.countries, world.counters.","details":{"nearest":["world.countries","world.counters"]}}}
```

- `warnings` is left out when empty. Read a missing `warnings` as `[]`.
- `session` (string) is present when the command ran in a session.
- `hint` says what to do next, in one sentence an agent can act on.

### 4.2 Values

A **cell** is one of:

| Form | Meaning |
|---|---|
| `12.5`, `"Spain"` | Recorded. A bare number or string, including colours (`"#rrggbbaa"`), art handles and keys. |
| `null` | Recorded as holding nothing (`Cell::Empty`, for example a blank optional name). It never means "missing". |
| `{"partial":12.5,"reason":0}` | A partial value (`Bound::Partial`): part of the whole is known. |
| `{"atLeast":40,"reason":1}` | A lower bound (`Bound::AtLeast`). |
| `{"notRecorded":2}` | Not recorded, with a reason. |
| `{"notApplicable":3}` | Doesn't apply here, with a reason. |
| `{"pending":4}` | Not read yet (still loading), with a reason. |

- The integers index the reply's `reasons` array, so a reason repeated on a thousand rows is written once.
- The set of states is closed within a schema version. A new state is a new major version (§4.5).
- Sorting (`--sort`) puts every non-recorded state after the recorded values, in the order above, and never as zero.

### 4.3 Hours, dates and units

- **Times are pairs.** Every time is `{"hour":12345,"date":"1937.3.14.12"}`. Positional rows carry the hour and add the date in a parallel field, as each schema shows.
- **The game's own date text.** Readings and the playhead also carry `"shownDate"`: the date as the app's top bar shows it, worded from the recording's localisation. When the recording lacks those keys it is `{"notRecorded":i}`, never an English guess.
- **Units.** Numbers are in the unit the game shows them in, at full precision. Each column carries `unit` (as `ColumnSpec.unit`) and `decimals` (how many places the game shows). `45%` is `45` with unit `%`, never `0.45`.
- **Dataset versions.** `version` is the dataset's own `Descriptor::version`, which evolves under dashboard-core's rules. It is separate from `schemaVersion`.

### 4.4 Errors and exit codes

| Exit | `class` | Meaning |
|---|---|---|
| 0 | — | Done, perhaps with warnings. A closed stdout (broken pipe) also exits 0, as `data` does today. |
| 1 | `failed` | Couldn't complete: an unreadable, older-format or newer-format recording, I/O, no usable GPU, the encoder failed. |
| 2 | `usage` | The request is malformed, or names something that doesn't exist: a dataset, parameter, hour, page, widget, UI name or ref. |
| 3 | `refused` | Refused for safety: `--confirm`, `--overwrite` or `--discard` missing; a protected path; the user pressed Stop. |
| 4 | `unavailable` | The target isn't there: no window, no such session, the tray app or game not running. |
| 5 | `busy` | The target is held: another agent leases the window, the user is using it, the session queue is full past `--wait`, another recorder holds the game. |
| 6 | `timeout` | A wait (`app wait`, `record start`) didn't finish in time. |

Error codes are `area.what` (for example `ui.ambiguous`, `path.protected`). Each command's schema lists its codes. A client that meets an unknown code acts on its `class`.

### 4.5 Versioning

- **`schemaVersion`** is a whole number, starting at 1.
- **Allowed within a version:** new commands, new optional arguments, new result fields, new error codes, new warnings, and new values of enums the schema marks **open** (widget body kinds, UI roles, history evidence). Clients ignore unknown fields and tolerate unknown open-enum values.
- **A new version is needed to:** remove or rename a command, argument or field; change a field's type, unit or meaning; make an optional argument required; add a cell state; add a value to an enum the schema marks **closed** (cell states, effect classes, error classes).
- **One version is served.** A client that pins `--schema-version 1` against a build serving 2 is refused by name (`schema.older`), the same way older recording formats are. There is no compatibility shim.
- **CI holds the rule.** `crates/app-agent/schema-v1.json` commits the generated schema, and a check in `tools/ci.toml` regenerates it and fails on any non-additive difference. This mirrors `schema-v19.json` for the recording format.

### 4.6 Keeping replies small

- **Caps.** Every list has a default cap and says when it was cut: `"truncated":true,"next":"<cursor>"`. Pass the cursor back as `--after CURSOR`. Caps:

  | List | Default `--limit` |
  |---|---|
  | data rows | 200 per reply |
  | `app ui` nodes | 150 |
  | library | 100 |
  | log occurrences | 200 |

  `--limit 0` lifts a cap.
- **Selection.** `--columns`, `--keys`, `--sort`, `--every` (data), `--fields` (`recording info`, `app state`), and `--within`/`--role`/`--match` (`app ui`).
- **Bulk goes to files.** `data export` writes the whole uncapped result to a file and replies with a summary.
- **Images go to files.** A screenshot replies with a path. `--inline` adds the PNG as base64, and the MCP layer turns that into an image block (§10.3).
- **Act and observe in one call.** Every state-changing `app` command takes `--state`, `--ui` and `--shot`, which add the compact state, the UI tree or a screenshot path to its reply. That saves a round trip.

### 4.7 Discovery: `schema` and `--help --json`

- **`battleplan-cli schema`** prints the whole contract:
  ```jsonc
  {"schemaVersion":1,"build":"0.43.0+abc123",
   "exitCodes":{"0":"done",…},"cellStates":[…],"effects":{"read":"…","writes-file":"…",…},
   "commands":[{"name":"data read","summary":"…","effect":"read","confirm":"never",
                "args":{/* JSON Schema 2020-12 object */},"positional":["recording","dataset"],
                "result":{/* JSON Schema */},"errors":[{"code":"dataset.unknown","class":"usage","meaning":"…"}],
                "example":["data","read","campaign.battleplan","world.countries","--hour","1939.9.1","--limit","10"]}],
   "$defs":{"Envelope":…,"Cell":…,"Time":…,"Error":…}}
  ```
- **`battleplan-cli schema COMMAND…`** (for example `schema data read app click`) prints only those entries. The whole document is large, so the top-level `--help` tells agents to ask per command.
- **`confirm`** is `never`, `always`, or `when …` in words: `"when --session is window"`, `"when an action flag is given and --session is window"`.
- **One source.** `--help`, `--help --json`, `schema` and the MCP tool list are all generated from one registry. Each command is defined once, with its typed argument struct (serde) and result struct (serde plus JSON Schema derived from the types), so they can't drift.

## 5. Commands

Each entry gives the arguments, the result (in the reply's `result`) in a compact TypeScript-like notation, the command's error codes, and its effect. `Time` = `{hour, date}`. `Cell` and `R` (a reason index) are as in §4.2. Every command can also fail with the generic codes `args.unknown`, `args.missing`, `args.invalid` (exit 2), `schema.older` (exit 1) and `internal` (exit 1).

### 5.1 Discovery

**`schema [COMMAND…]`**. Effect: read. Result: §4.7. Errors: `command.unknown` (2, with the nearest names).

### 5.2 Library and recordings

**`library list [--folder DIR] [--limit N] [--after CURSOR]`**. Effect: read.
- `--folder` defaults to the folder the app's library lists for `--data`.
- Reads only file names and headers, never facts.
```ts
{ folder: string,
  recordings: { path, name, id, bytes, modified /* ISO 8601 */, unread?: string /* why it can't be read */ }[],
  truncated: boolean, next?: string }
```
Errors: `library.noFolder` (4: no library folder is set and none is given), `library.unreadable` (1).

**`recording info RECORDING [--fields LIST] [--session ID]`**. Effect: read.
```ts
{ path, bytes, format: number /* 19… */, revision: number,
  campaign: { id: string, name: Cell },
  game: { build: string, recognised: boolean },          // an unrecognised build is a warning, never a refusal
  modStack: { name: string, remoteId: Cell, version: Cell }[] | {notRecorded: R},
  dlc: string[] | {notRecorded: R},
  sessions: { id: number, started: Cell, hours: number }[],
  span: { first: Time, last: Time }, branches: number, mainBranch: number,
  contentVerified: boolean, reasons: string[] }
```
Errors: `recording.notFound` (2), `recording.notARecording` (2), `recording.olderFormat` (1; names format 19 as the oldest that opens), `recording.newerFormat` (1), `recording.unreadable` (1). Warning: `recording.refreshed`, given when opening rebuilt stale derived forms (ADR 1418 §7; see §14 decision 5).

**`recording branches RECORDING [--join CHILD:PARENT]… [--session ID]`**. Effect: read.
```ts
{ main: number,
  branches: { number, start: Time, end: Time, recordedHours: number,
              parent: { number, at: Time, evidence: string /* open enum: recorded, chosen, … */ } | null,
              candidates: { number, at: Time, evidence: string }[],
              gaps: { first: Time, last: Time, kind: "gap"|"blind", reason: R }[] }[],
  reasons: string[] }
```
Errors: as `recording info`, plus `branch.unknown` (2).

### 5.3 Data

**`data datasets [--match TEXT] [--kind table|series|history|log]`**. Effect: read.
```ts
{ datasets: { name, title, kind, version, cadence: "hourly"|"daily", parameters: number }[] }
```

**`data describe DATASET`**. Effect: read. Gives the full descriptor (today's `descriptor_json`, one dataset at a time).
```ts
{ name, title, kind, version, cadence, content: boolean, key: string, missing: string,
  parameters: { name, default, choices: string[], meaning }[],
  columns: { key, label, kind: "text"|"value"|"paint"|"art", unit: string|null, decimals, family: boolean, indexed: boolean, meaning }[] }
```
Errors: `dataset.unknown` (2, with the nearest three names, as `nearest()` finds them today).

**`data read RECORDING DATASET (--hour WHEN | --from WHEN --to WHEN [--every HOURS]) [--param NAME=VALUE]… [--columns K,…] [--keys K,…] [--sort COLUMN [--desc]] [--limit N] [--after CURSOR] [--branch N] [--join CHILD:PARENT]… [--show-hidden] [--format json|csv] [--session ID]`**. Effect: read.

The read semantics are today's:
- A table or series is read at every hour asked.
- A log lists the occurrences born in the hours asked, as known at the last of them.
- A history lists its runs open at any hour asked, with the hours it wasn't recorded.

Tables and series:
```ts
{ recording, branch, dataset, instance, kind: "table"|"series", version, from: Time, to: Time,
  columns: { key, label, kind, unit, decimals }[],        // the selected columns, in row order after key and name
  reasons: string[],
  readings: ( { hour, date, shownDate: string|{notRecorded:R}, shows: number, quality: "exact"|"coarse"|"beyond",
                notes?: { missing?: Cell, refused?: Cell, unplaced?: Cell, breakdown?: Cell },
                rows: [key: string, name: Cell, ...cells: Cell[]][] }
            | { hour, date, notRecorded: R } )[],     // an hour that holds nothing: the range goes on (gap 11)
  truncated: boolean, next?: string }
```
Logs:
```ts
{ …header, asOf: Time,
  occurrences: { position, born: Time, id, amended: number|null, cells: Cell[], children: { hour, date, cells: Cell[] }[] }[],
  gaps: { first: Time, last: Time, kind: "gap"|"blind", reason: R }[],
  count: Cell /* atLeast when gaps fall in the hours asked */, truncated, next? }
```
Histories:
```ts
{ …header, asOf: Time,
  runs: [key, lane, id, start: number, end: number|null, heldBefore: number, unseen: number][],
  runDates: [startDate: string, endDate: string|null][],    // parallel to runs
  gaps: { first: Time, last: Time|null, kind: "gap"|"blind"|"varies", reason: R }[], count: number, truncated, next? }
```
- `--sort` takes a value column. Non-recorded values sort last, never as zero.
- `--keys` matches the row key: a country `TAG`, or `TAG#slot` where a tag is shared.
- `--every` samples a range and always includes `--to`.
- CSV keeps today's layout, with a `state` column naming the state and reason.

Errors:
- `dataset.unknown`, `param.unknown`, `param.choice` (2; each lists the dataset's parameters);
- `column.unknown`, `hour.outside` (2; names the history's span), `branch.unknown`, `join.invalid` (2);
- `recording.*` (as §5.2);
- `facts.notGiven` (1; a fact the recording was written without, as `not_given` names today);
- `session.*` (§5.5).

**`data export RECORDING DATASET … --out FILE --confirm [--overwrite]`**. Effect: writes-file.
- Takes the same reading arguments as `data read` but has no `--limit` or `--after`: the file holds the whole result.
- `--format` comes from the extension: `.json` or `.csv`.
```ts
{ path, bytes, readings: number, rows: number, format: "json"|"csv" }
```
Errors: as `data read`, plus `confirm.required`, `path.exists`, `path.protected`, `path.extension`, `path.isRecording` (3), and `write.failed` (1).

### 5.4 Render and export

The options are today's (`EXPORT_USAGE`), with the spellings of §3.5. The recording is positional, hours are `WHEN`, joins are `CHILD:PARENT`, and replacing a file takes `--overwrite`.

**`render RECORDING --target map|page:PAGE|widget:PAGE/N --hour WHEN --out FILE.png --confirm [--overwrite] [options] [--session ID]`**. Effect: writes-file.
- Options: `--size WxH` (up to 3840×2160), `--framing full|viewport`, `--date-stamp on|off`, `--follow-pinned`, `--preset view|16:9|9:16|1:1`, `--interface-scale auto|75|125|150|200`.
- Map options: `--camera X,Z,HEIGHT`, `--viewport WxH`, `--crop X,Y,W,H`.
- Pages come from `--data`'s saved pages, or from the session's pages when run with `--session`.
```ts
{ path, bytes, size: [w, h], at: Time, target: string, gpu: { adapter, backend, software: boolean } }
```

**`export RECORDING --target … --from WHEN --to WHEN --out FILE.mp4|.gif|.webp --confirm [--overwrite] [options] [--session ID]`**. Effect: writes-file. Replaces `export-video` (§14 decision 7).
- The extension picks the format. `.gif` and `.webp` make a loop (today's `--format gif|webp`), with `--seam end|pingpong`.
- Options as today:
  - `--fps`, `--speed HOURS_PER_SECOND`, `--linear`, `--cut-seconds S`;
  - `--quality standard|high|max`, `--audio`, `--size-limit MB`;
  - `--framing HOUR:X,Z,HEIGHT` (repeatable);
  - `--follow front|territory|unit:ID|unit:army:ID --country TAG`, `--follow-zoom FACTOR`;
  - the render options.
- With `--progress`, progress goes to stderr, and to MCP progress notifications (§10.3).
```ts
{ path, bytes, format: "mp4"|"gif"|"webp", frames, seconds, fps, size: [w, h], from: Time, to: Time,
  gpu: {…}, encoder: string | null }
```
Errors for both:
- `target.invalid`, `page.unknown`, `widget.unknown` (2);
- `size.refused`, `fps.invalid`, `options.conflict` (2; for example `--follow` with `--framing`);
- `hour.outside` (2);
- `confirm.required`, `path.*` (3);
- `gpu.unavailable`, `encoder.unavailable` (1; names the missing encoder, §6.7), `export.failed`, `export.cancelled` (1);
- `recording.*`.

### 5.5 Sessions

**`session start [ID] [--from-profile] [--size WxH] [--scale S] [--scheme light|dark] [--idle MINUTES] [--keep]`**. Effect: sessions.
- Starts a headless session process (§6) and waits until its app is ready.
- `ID` defaults to `default`.
- `--from-profile` copies `--data`'s settings, pages and notes into the session once; nothing is ever copied back.
- `--idle` defaults to 15 minutes, and `0` means never.
- `--keep` keeps the session folder after it stops.
```ts
{ id, pid, folder: string, out: string /* where its screenshots go */, size: [w, h], scale, idleMinutes,
  gpu: { adapter, backend, software: boolean }, build: string, started: string /* ISO 8601 */ }
```
Errors: `session.exists` (2; already running, its entry in `details`), `session.idInvalid` (2), `gpu.unavailable` (1; with the adapters seen, as `choose_adapter` words it today), `session.failedToStart` (1; with the session's log path).

**`session list [ID]`**. Effect: read.
```ts
{ sessions: { id, pid, state: "idle"|"busy"|"gone", recording: string|null, playhead: Time|null,
              idleSeconds, idleMinutes, build, log?: string /* gone sessions */ }[],
  window: { open: boolean, recording?: string, lease?: { agent: string, sinceSeconds: number } } }
```

**`session stop (ID… | --all) [--keep]`**. Effect: sessions.
- Asks each session to exit, waits up to 5 s, then ends that process by its handle, never by name.
- Deletes each session's folder unless it was started or stopped with `--keep`. `gone` sessions are only cleaned up.
```ts
{ stopped: string[], kept: string[] /* folders left */, cleaned: string[] }
```
Errors: `session.unknown` (4).

### 5.6 The app

Every `app` command takes `--session` (§3.3). The state-changing ones also take:
- `--confirm` (needed when the session is `window`);
- `--timeout S`, the settle and pictured wait, default 10 s;
- `--no-settle`;
- `--state`, `--ui` and `--shot`, to observe in the same call (§4.6).

A state-changing command replies with its own fields plus:
```ts
{ settled: boolean, pictured: boolean, waiting?: { widget: number, title: string }[] /* still loading at timeout */,
  state?: State, ui?: Ui, shot?: Shot }
```
Errors shared by every `app` command:
- `session.unknown`, `session.stale` (4; another build, `session stop` it), `session.busy` (5);
- `window.notOpen` (4), `window.otherAgent`, `window.userActive` (5), `window.stoppedByUser` (3), `confirm.required` (3);
- `gpu.lost` (1; the device was lost and couldn't be recreated).

**Opening and moving through time**

- **`app open RECORDING [--branch N] [--hour WHEN] [--camera X,Z,HEIGHT] [--join CHILD:PARENT]… [--launch]`**. Effect: drives-app.
  - `--launch`, with `--session window`, starts `battleplan.exe` when no window is open and waits for its control pipe.
  - Result: `{ recording: { path, name, branch, first: Time, last: Time }, playhead: Time }`.
  - Errors: `recording.*`, `branch.unknown`, `hour.outside`.
- **`app playback [--seek WHEN] [--step +N|-N] [--play | --pause] [--speed LEVEL | --hours-per-second R]`**. Effect: drives-app. With no action it reads.
  - Result: `{ playhead: Time & { shownDate }, playing: boolean, speed: { level: number|null, hoursPerSecond: number }, branch, span: { first: Time, last: Time } }`.
  - Errors: `app.noRecording` (2), `hour.outside`, `speed.invalid` (2).
  - **Time in a headless session stands still between commands.** `--play` starts playback, and `app wait --seconds S` lets S seconds of app time run. In the window, time is real.
- **`app show map | analytics | page:PAGE | settings[:SECTION]`**. Effect: drives-app.
  - Result: `{ location, page?: { id, title, widgets: { n, title, body, reason?: string }[] } }`.
  - Errors: `page.unknown`, `section.unknown` (2).

**Widgets and the map**

- **`app widget WIDGET [actions]`**. Effect: drives-app when an action is given, read otherwise.
  - Actions map onto today's events:
    - `--view VIEW`, `--option NAME=VALUE`…, `--countries LIST`, `--time MODE`, `--title TEXT | --no-title`, `--zoom N` (`FramesEvent::Set` with `Change`);
    - `--expand | --restore` (`Expand`);
    - `--menu settings|countries|time|view|measure|close` (`FramesEvent::Open/Close`);
    - `--drill ROWKEY` (opens that row's details, as a click does);
    - `--reset`, `--undo`.
  - With no action, it lists the widget's settings and their choices, which is how an agent finds valid values.
  - `--values` adds what the widget shows, as its semantic nodes say it: role, name, hour and spoken value.
  - Result: `{ page, n, title, view: { id, title }, body: string /* open enum */, reason?: string, expanded: boolean, menu: string|null, options: { name, value, choices: string[] }[], countries: {…}, time: { mode, choices }, zoom, values?: { role, name, hour, value }[] }`.
  - Errors: `widget.unknown`, `widget.ambiguous` (2; titles that match), `widget.option` (2; with the choices), `widget.rowUnknown` (2).
- **`app map [--move X,Z,HEIGHT | --frame front|territory|unit:ID|unit:army:ID|province:ID|state:ID [--country TAG]] [--zoom FACTOR]`**. Effect: drives-app when an action is given, read otherwise.
  - Framing uses the recording's map layout, units and control at the playhead (the same sources as export Follow).
  - Result: `{ open: boolean, camera: { x, z, height }, framed?: { thing: string, name: Cell } }`.
  - Errors: `map.notOpen` (2), `map.thingUnknown` (2), `map.thingNotAt` (1; not on the map at this hour, with the reason), `country.ambiguous` (2; a tag held by several slots, with the slots).

**Input**

Input is synthetic and goes into the app's event queue. It never moves the OS cursor or takes focus.

| Command | Effect | Result | Errors |
|---|---|---|---|
| `app hover TARGET [--role R] [--within NAME]` | drives-app | `{ target: Node, tooltip: { title, rows: { label, value: Cell }[] } \| null }` (tooltip values are typed cells; gap 16) | `ui.notFound` (2; with the nearest names), `ui.ambiguous` (2; with candidates), `ui.stale` (2; re-run `app ui`) |
| `app click TARGET [--button primary\|secondary] [--double] [--role R] [--within NAME]` | drives-app | `{ target: Node }`. Opens menus, presses buttons and follows links. | as hover, plus `ui.notActionable` (2; the node has no click action) |
| `app key COMBO…` (`ctrl+z`, `Escape`, `shift+Tab`) | drives-app | `{}` | `key.unknown` (2) |
| `app type TEXT` | drives-app | `{}` | `ui.noFocus` (2; nothing takes text) |
| `app scroll TARGET --by DY [--dx DX] [--unit point\|line\|page]` | drives-app | `{}` | as hover |
| `app drag TARGET (--to TARGET \| --by DX,DY)` | drives-app | `{}` | as hover |

**Waiting and sizing**

- **`app wait (--shown NAME | --gone NAME | --pictured | --seconds S) [--timeout S]`**. Effect: read. In a headless session, `--seconds` runs that much app time.
  - Result: `{ met: true, waitedSeconds }`.
  - Errors: `timeout` (6; with what was still missing).
- **`app resize WxH [--scale S]`**. Effect: drives-app. Headless only; the user owns the window's size.
  - Result: `{ size, scale }`.
  - Errors: `window.resizeRefused` (3).

**Reading the app**

- **`app state [--fields LIST] [--debug]`**. Effect: read. Gives the compact, stable state:
  ```ts
  type State = {
    session: string, kind: "headless"|"window",
    location: "map"|"analytics"|"settings", settingsSection: string|null,
    recording: { path, name, branch, first: Time, last: Time } | null,
    playhead: (Time & { shownDate: string }) | null, playing: boolean, speed: { level: number|null, hoursPerSecond: number },
    page: { id, title, widgets: { n, title, body: string, reason?: string }[] } | null,
    pages: { id, title }[], expanded: number | null, menu: { widget: number, menu: string } | null,
    details: { id: number, subject: string, title: string }[],
    map: { open: boolean, camera: { x, z, height } } | null,
    notices: { kind: string, text: string }[], dialog: { title: string, buttons: string[] } | null,
    loading: string[] /* what is still loading */, agent: { lease: boolean }
  }
  ```
  `--debug` writes today's full snapshot into the session's `out` folder and replies `{ path }`. That snapshot is unstable and outside the contract.
- **`app ui [--within TARGET] [--role ROLE] [--match TEXT] [--depth N] [--all] [--limit N] [--after CURSOR]`**. Effect: read.
  - Merges the chrome accessibility tree with the widgets' semantic nodes into one list, in reading order. Off-screen nodes are left out unless `--all` is given.
  - The map is one node (`role: "map"`) with its box. Target points in it as `map:X,Z`.
  ```ts
  type Ui = { generation: number, size: [w, h],
              nodes: { ref: string /* "e12" */, role: string /* open enum */, name: string, value?: string,
                       box: [x0, y0, x1, y1], depth: number, actions?: string[] /* "click", "focus", … */,
                       state?: string[] /* "focused", "pressed", "expanded", "disabled", "selected" */ }[],
              truncated: boolean, next?: string }
  ```
  - A ref is valid while `generation` is unchanged. Using it later is `ui.stale`, and the hint says to run `app ui` again.
- **`app shot [--widget WIDGET | --target TARGET | --region X,Y,W,H | --popout] [--max-edge PX] [--inline]`**. Effect: read.
  - Draws the app's own frame offscreen and writes a PNG into the session's `out` folder. It is never a screen capture, so it works with the window minimised or covered, and it can't pick up another program's pixels.
  - `--max-edge` downscales the saved picture. `--inline` adds the PNG as base64; it is meant for MCP, and from a shell the file is the way to look.
  ```ts
  type Shot = { path, size: [w, h], bytes, generation: number, png?: string /* base64, with --inline */ }
  ```
  - Errors: `ui.notFound`, `widget.unknown`, `region.invalid` (2), `popout.none` (2; `NO_POPOUT_TO_SHOOT`).

### 5.7 Recording

All three talk to the tray app (§8).

**`record status`**. Effect: read.
```ts
{ recorder: "running"|"notRunning",
  game: { running: boolean, build?: string, recognised?: boolean } | null,
  recording: { state: "attaching"|"recording"|"waiting"|"saving", campaign: string, name: Cell,
               first: Time|null, last: Time|null, spoolBytes: number|null /* the live size */, session: string } | null,
  waiting: { session, campaign, name: Cell, hours: number, spoolBytes: number|null }[],   // set-aside unsaved sessions
  settings: { recordEveryCampaign: boolean, autoSave: boolean, captureMode: "full"|"map", saveFolder: string } }
```
`recorder: "notRunning"` is a state, not an error (exit 0).

**`record start --confirm [--timeout S]`**. Effect: records.
- Starts the tray app if it isn't running (as `battleplan.exe` does at launch), then asks it to record the loaded campaign (`Recorder::record`).
- Waits until it is recording or refuses. `--timeout` defaults to 120 s, since attaching gathers content identity.
- Result: `record status`'s `recording`.
- Errors:
  - `confirm.required` (3);
  - `game.notRunning`, `game.noCampaign` (4);
  - `recorder.anotherRecorder` (5; `GAME_CLAIMED`);
  - `recorder.refused` (1; the tray app's own words, for example an unfinished session or the user folder unreadable: `controller::Trouble`);
  - `timeout` (6).
- An unrecognised game build comes back as a warning (`game.unrecognisedBuild`), never as a refusal.

**`record stop --confirm [--discard] [--timeout S]`**. Effect: records.
- Stops the current recording (`Recorder::stop`).
- Saving follows the tray app's own rules: auto-save, or set aside as waiting.
- `--discard` throws the unsaved recording away. It is destructive, so it needs its own flag on top of `--confirm`.
- Result: `{ saved?: string /* published recording path */, waiting?: string, discarded: boolean }`.
- Errors: `confirm.required` (3), `recorder.notRunning`, `recorder.notRecording` (4), `recorder.saveFailed` (1; the spool is kept, and the message names it).

## 6. Headless sessions

### 6.1 The session process

- **What it is.** `battleplan-cli session-host --id ID --folder DIR …` is spawned detached (no console, new process group) by `session start`, or by the first `app` command that resolves to `default`. It is today's headless driver made long-lived: the same `Shell::new`, offscreen target, `turn` loop, pop-out handling and device-loss recovery as `headless::run`.
- **The refactor.** `headless::run` splits into a `Driver`, which owns the shell, target, window and pop-out and offers `step(Action)` and `observe()`, plus two callers:
  - the script runner (`--headless --script`, unchanged for `tools/dev.py shot` and the tests);
  - the session server.
- **A request is a short list of today's script actions plus an observation.** For example:
  - `app click "Play"` = `A11yClick` + `Settle` + until-pictured + `Ui`;
  - `app playback --seek` = `App(Playback(Seek))` + `Settle` + until-pictured.
- **Fixture and fault steps** (`Action::fixture_step`) are never reachable from requests.
- **Idle costs nothing.** The frame thread blocks on its request channel, so an idle session draws no frames and uses no CPU.
- **Readiness.** The session reports ready once its device and shell exist (`gpu` in the `session start` reply). Recordings open on `app open`.

### 6.2 Wire protocol

- **Endpoint.** A pipe named `\\.\pipe\BattlePlan.<windows session>.<digest(user, agent folder, ID)>.agent`, created exactly like the hand-off pipe (`instance.rs`):
  - a DACL for the current user only;
  - `PIPE_REJECT_REMOTE_CLIENTS`;
  - the user SID and folder carried only as a digest.

  On Linux, a `0600` socket in a `0700` `XDG_RUNTIME_DIR`, with the same `owner_only` checks.
- **Frames.** Byte mode. Each frame is a `u32` little-endian length followed by UTF-8 JSON.
  - Request: `{"schemaVersion":1,"id":7,"command":"app playback","args":{"seek":"1937.3.14","play":true},"agent":"agent"}`.
  - Reply: the §4 envelope with the same `id`.
  - Progress frames (`{"id":7,"progress":…}`) may come before the reply.
- **Order.** Requests are served one at a time, in order. A client waits up to `--wait S` (default 30 s) for its turn, then gets `session.busy` (exit 5).
- **Control frames.** `ping`, `stop` and `cancel` (for the running command, such as an export through the session) go on a control lane that skips the queue.

### 6.3 Isolation

- **Agent folder.** BattlePlan's local data folder plus `agent` (`%LOCALAPPDATA%\BattlePlan\agent` on Windows), or `BATTLEPLAN_AGENT_DIR` when set:
  ```
  agent/
    cache/                 shared by all sessions: shader pipeline cache, content cache (the local root)
    sessions/<id>/
      session.json         id, pid, process start time, pipe, build, schemaVersion, started, idleMinutes, keep
      lock                 held by the live process (io::lock_profile), so a stale entry is told apart from a live one even after pid reuse
      data/                the session's own settings, pages, notes (the roaming root)
      out/                 screenshots and debug snapshots
      host.log             the session's stderr
  ```
- **Folders.** The session runs on `platform::Folders::under(sessions/<id>/data, agent/cache)`, so its config is its own and its caches are shared.
  - It starts from built-in defaults, or from a one-time copy with `--from-profile`.
  - It never opens the user's data folder for writing, and it never takes the user's profile lock. That makes a session work while the user's window is open, which fixes gap 15.
- **The game.** The session finds the game install and the Paradox user folder the way the app does (settings or detection). It reads art from them and never writes. A machine without the game gets named art placeholders, and every recorded fact still reads, because facts come from the recording.

### 6.4 Lifetime

- **Starts.** On `session start`, or the first `app` command that resolves to `default`.
- **Ends.** On `session stop`, after `--idle` minutes with no request (default 15), when the installer asks BattlePlan programs to close (ADR 0006; the session answers like the desktop app), when its device is lost and can't be recreated, or at log-off.
  - On a clean exit it deletes `sessions/<id>/` unless `--keep` is set.
  - A crash leaves the folder, and `session list` shows `state: "gone"` with the `host.log` path until `session stop` cleans it.
- **Another build.** `session.json` records the build. A client of another build gets `session.stale` (exit 4), except that it restarts an idle `default` session itself, with the warning `session.restarted`.
- **MCP.** The MCP server stops the sessions it started when its stdin closes (§10.4).

### 6.5 Several sessions

- **Separation.** Each session is its own process with its own folder and pipe. Folders are entered process-wide (`platform::enter`), so one process per session is the honest model. It also means a crash takes down one session only.
- **No count cap.** Graphics memory is the real limit. `session start` fails with `gpu.unavailable` when a device can't be made.
- **Shared caches.** The shader pipeline cache and the content cache must be safe to share between processes: writes go to a temporary file and are renamed into place, and readers tolerate a half-made entry by ignoring it. This is a build item (§13). If either cache can't be made safe, it moves under `sessions/<id>/` and the session pays the cold compile instead.

### 6.6 Settling and discovery

- **Settling.** A state-changing command ends with today's settle: turn, `shell.settle()`, turn. It then waits, up to `--timeout`, until the change is pictured: visible widgets have left their loading state, and an open map has drawn the playhead (the `until-pictured` measure). A timeout isn't an error. It replies `pictured: false` with what is still `waiting`.
- **How an agent finds things.**
  1. `app ui --match TEXT` or `--within NAME` finds what to click or hover, by the accessible names users and screen readers see.
  2. `app click "Name"` acts. A refused name replies with the nearest names, and an ambiguous one with the candidates and their refs.
  3. `app widget N` lists a widget's settings and their valid choices.
  4. `app map --frame` reaches named map things.
- **Accessible names are a contract.** Labels the UI uses are what agents type. The UI review checklist adds "renamed accessible label" as an agent-facing change. It isn't a schema break, but it goes in the release notes.

### 6.7 What a machine without a display needs

- **A graphics adapter.** DirectX 12 or Vulkan (the instance asks for `DX12 | VULKAN` on Windows), with compute shaders, BC texture compression, at least 19 sampled textures per stage (`MAP_SAMPLED_TEXTURES`), and the features `device_requirements` lists.
  - Headless needs no surface, so the "presents to the window" requirement doesn't apply (`presents` is true when there is no surface).
  - No monitor, desktop composition or signed-in console session is needed. A session works over Remote Desktop, in a disconnected session, and on CI runners. A service or session-0 runner gets the hardware adapter where its driver exposes it there, otherwise the software one.
- **Fallback.** When no hardware adapter qualifies, `choose_adapter` takes the CPU adapter: WARP on Windows (DirectX 12, part of Windows) or lavapipe on Linux (Mesa).
  - The reply carries `gpu.software: true` and the warning `gpu.software` with today's `SOFTWARE_RENDERER_NOTICE`.
  - Dashboards draw normally. Map frames are much slower; the build measures how much and states it in `--help`.
- **Overrides.** These are read as today through `with_env()` and `from_env()`: `WGPU_BACKEND=dx12|vulkan`, `WGPU_ADAPTER_NAME=<part of the name>`, `WGPU_POWER_PREF=low|high`.
- **Video.**
  - MP4 encodes through Media Foundation's H.264 encoder in the worker process, and AAC with `--audio`. Windows N editions need the Media Feature Pack; without it `export` fails with `encoder.unavailable`, naming the pack.
  - GIF and WebP need nothing extra.
  - Linux uses its export path as the Linux build supports it.
- **Nothing else.** No game install is needed for data (art falls back to named placeholders), and no network.

## 7. Driving the visible window

### 7.1 Control channel

- **A sibling pipe.** The window owner (`instance::Owner::serve`) opens `…<app>.<session>.<digest>.control` beside today's `.open` pipe. It uses the same digest of user and data folder, the same DACL and remote-client refusal, and the same Linux socket rules. The hand-off pipe stays tiny and unchanged for file managers and second launches.
- **The protocol** is the session protocol (§6.2). The window's frame loop takes requests off a queue at frame boundaries, exactly as it takes hand-offs (`Arrivals::take`), and runs them through the same `Driver` operations against the live shell. `app shot` draws an extra offscreen frame at the window's size (`turn_offscreen`), never a screen grab.
- **Hand-off fix (gap 17).** A second `battleplan.exe FILE --branch/--hour/--camera` hands its launch options over the control pipe as an `app open`, so they're no longer dropped.

### 7.2 When no window is open

- `--session window` gives `window.notOpen` (exit 4), and the hint names `--launch` and `--session default`.
- `app open … --session window --launch --confirm` starts `battleplan.exe` and waits up to 30 s for its control pipe.
- Leaving `--session` out falls back to the headless `default` session (§3.3).

### 7.3 Sharing the window with the user

- **One agent at a time.** The first state-changing command takes a lease for its agent name (`BATTLEPLAN_AGENT`, default `agent`). The lease lasts 60 s after that agent's last command. Another agent name gets `window.otherAgent` (exit 5) until it lapses. Reads take no lease.
- **The user always wins.**
  - The user's real input is never blocked, delayed or reordered.
  - Pointer and keyboard commands (`hover`, `click`, `key`, `type`, `scroll`, `drag`) are refused with `window.userActive` (exit 5) while the user has used the window in the last 2 s.
  - Semantic commands (`playback`, `show`, `widget`, `map`, `open`) apply between the user's frames, like the user's own clicks; the last change wins.
  - An agent's hover clears when the real pointer moves.
- **No grabbing.** The agent never raises, activates or resizes the window, and never moves the OS cursor.

### 7.4 The Agent indicator

- **While a lease is held,** the header shows a chip: "Agent · Stop", with the agent's name on hover. It appears with the first state-changing command and fades when the lease lapses. Reads show nothing.
- **Stop** ends the lease and refuses further state-changing agent commands for the rest of this run, with `window.stoppedByUser` (exit 3). The message tells the agent the user stopped it, and that it must not retry. Reads still work.
- The chip follows the chrome's own components and tokens. Its exact place and wording go through the usual mock review before the build.

## 8. Recording control

- **Agents record through the tray app** (`battleplan-recorder.exe`), the recorder the installer ships and that `battleplan.exe` starts by default (`recorder_launch::start_with_replay`). The command-line recorder isn't installed, and running it beside the tray app loses the game claim (gap 19).
- **Control pipe.** The tray app opens `\\.\pipe\BattlePlan.<windows session>.<digest(user)>.recorder` with the same DACL and remote refusal. It uses the §6.2 framing and handles three requests (`status`, `record`, `stop`). They map onto what the panel already does: `Recorder::record`, `Recorder::stop(discard, session)`, and the `Recordings` and `Unsaved` rows (state, hours, `spool_bytes`). The installer's `app_update::control` pipe stays separate.
- **The tray app's rules apply unchanged.**
  - Its settings decide: record every campaign, per-campaign choices, capture mode, save folder and auto-save.
  - One recorder per game.
  - An unrecognised game build is a warning.
  - The collector only reads game memory.

  The agent interface can't change the tray app's settings; they stay the user's, in the panel.
- **Save games.** Recording never touches the game, the game install, the Paradox folder or any save game. It reads game memory and writes only the spool and the published recording in the user's save folder.

## 9. Safety

| Effect | Commands | Needs | MCP annotations |
|---|---|---|---|
| `read` | `schema`, `library list`, `recording *`, `data datasets/describe/read`, `session list`, `app state/ui/shot/wait`, `app widget`/`app map`/`app playback` without an action, `record status` | nothing | `readOnlyHint: true` |
| `writes-file` | `render`, `export`, `data export` | `--confirm`; `--overwrite` to replace a file | `readOnlyHint: false, destructiveHint: true` (an overwrite is possible) |
| `drives-app` | the rest of `app *` | `--confirm` when the session is `window` | `readOnlyHint: false, destructiveHint: false` |
| `records` | `record start`, `record stop` | `--confirm`; `--discard` to throw a recording away | start: `destructiveHint: false`; stop: `destructiveHint: true` |
| `sessions` | `session start`, `session stop` | nothing (they touch only the agent folder and their own processes) | `readOnlyHint: false, destructiveHint: false` |

Every MCP tool also carries `openWorldHint: false` and `idempotentHint` where it holds.

- **`--confirm` is the user's yes.** Every `--help` for a command that can need it starts its second line with: "Effect: writes FILE. Needs --confirm: ask the user before adding it." A refusal names the effect: `{"code":"confirm.required","class":"refused","message":"This writes C:\\…\\x.mp4. Ask the user, then add --confirm.","details":{"effect":"writes-file"}}`.
- **Writes happen in two places only:** the agent folder (session folders, screenshots), or an `--out FILE` named with `--confirm`. Read-only commands write nothing anywhere, except BattlePlan's own caches, as `render` does today.
- **Path checks on `--out`**, done before any work starts:
  - absolute after resolving against the caller's folder;
  - the parent exists;
  - not a directory or device (`\\.\`, `CON`, `NUL`);
  - the extension matches the command (`.png`; `.mp4/.gif/.webp`; `.json/.csv`; `path.extension`);
  - create-only unless `--overwrite` (`path.exists`);
  - never a `.battleplan` file, and never the recording read (`path.isRecording`);
  - never inside a protected root (`path.protected`), with junctions and symlinks resolved on the parent:
    - the game install;
    - the Paradox user folder, which holds the save games;
    - the user's BattlePlan data folder (settings, pages, notes);
    - the agent folder's session state.

  These use the existing `publish::Protection` and `data_inside` checks, and every write goes through `publish::publish` (temporary file, then rename).
- **Recording files.** Raw facts are never written. Opening a stale recording refreshes its derived forms as ADR 1418 §7 does in the app (decision 5), and says so in a warning.
- **The visible window.** Driving it needs `--confirm`. The Agent chip shows while it happens, Stop ends it for the run, and the user's input always wins.
- **Pipes are private.** Every pipe is for the current user only, local only, scoped to the Windows session, and never names the user or a folder in clear.

## 10. The MCP server

### 10.1 How it ships

`battleplan-cli mcp [--groups LIST]` speaks MCP over stdio (JSON-RPC 2.0, newline-delimited). It implements the subset clients use:
- `initialize`, `ping`, `tools/list` and `tools/call`;
- `notifications/progress`, sent when the call carries a `progressToken`;
- `notifications/cancelled`, which cancels the running command, for example stopping an export through the export job's existing stop control.

This subset is a few hundred lines of synchronous serde code in the shared crate. It needs no async runtime on the app's threads and doesn't follow an SDK's churn (§13).

### 10.2 Tools: one per command

- **Names.** A tool is named by its command's words joined with `_`: `data_read`, `app_click`, `record_status`. Clients add their own namespace (`mcp__battleplan__data_read`), so there is no prefix.
- **The tools.** One per command in §5. `mcp` itself and the hidden workers aren't tools.
  - `schema`;
  - `library_list`, `recording_info`, `recording_branches`;
  - `data_datasets`, `data_describe`, `data_read`, `data_export`;
  - `render`, `export`;
  - `session_start`, `session_list`, `session_stop`;
  - `app_open`, `app_playback`, `app_show`, `app_widget`, `app_map`, `app_hover`, `app_click`, `app_key`, `app_type`, `app_scroll`, `app_drag`, `app_wait`, `app_resize`, `app_state`, `app_ui`, `app_shot`;
  - `record_status`, `record_start`, `record_stop`.

  That makes 33 tools.
- **Schemas.** `inputSchema` is the command's argument schema from the registry, with positional arguments as named properties. `confirm` is a boolean property on tools whose `confirm` isn't `never`.
- **Descriptions** are the command's first help line plus its effect line, with nothing more (§12).
- **`--groups library,data,export,session,app,record,schema`** limits the tools offered. A user who only wants data reads exposes `library,data,schema` and pays for 8 tool definitions instead of 33.
- **A budget test holds the size.** The whole `tools/list` reply must stay at or under 28 KB, about 7,000 tokens, and fails CI past that (§13).

### 10.3 Results

- **Text only.** A tool replies with one text content block holding the same compact envelope the CLI prints. `structuredContent` is deliberately not sent: clients that also pass it to the model would double every reply. That can be revisited if clients start deduplicating.
- **Errors.** A failed command replies with `isError: true` and its error envelope, so the agent sees the code and hint and can correct itself. JSON-RPC errors are only for protocol faults, such as an unknown tool or malformed JSON.
- **Images.** When a result carries `png` (`app_shot` with `inline: true`), the server moves it into an image content block and drops the base64 from the text. The model then sees a picture, at image token cost rather than base64 text cost. Without `inline`, the reply carries only the path.
- **Progress.** Progress goes to `notifications/progress` only when the client asked for it. It never goes into the result.

### 10.4 Sessions

The MCP server has no session state of its own. `app_*` tools route exactly like the CLI (§3.3): to the window, or to session processes, starting `default` on first use. Data and render tools run in-process, or in a session when given `session`.
- The server process lives as long as the agent's session, so its reader cache (§3.2) keeps repeated reads warm without a session.
- When stdin closes, it stops the sessions it started.

### 10.5 Resources and prompts

None. Every resource would repeat a command (`schema`, `data_datasets`), and duplicated surfaces drift. Clients that can't call tools aren't a target.

### 10.6 Setup

The installer puts `battleplan-cli.exe` in `%LOCALAPPDATA%\Programs\BattlePlan` and, per decision 6, on the user's `PATH`.

Claude Code:
```sh
claude mcp add --scope user battleplan -- battleplan-cli mcp
```
or in `.mcp.json`:
```json
{ "mcpServers": { "battleplan": { "command": "battleplan-cli", "args": ["mcp"] } } }
```

Codex (`~/.codex/config.toml`):
```toml
[mcp_servers.battleplan]
command = "battleplan-cli"
args = ["mcp"]
tool_timeout_sec = 600   # exports run for minutes
```

- Without `PATH`, use the full path (`%LOCALAPPDATA%\Programs\BattlePlan\battleplan-cli.exe`).
- Long exports also need the client's tool timeout raised: `MCP_TOOL_TIMEOUT` for Claude Code, `tool_timeout_sec` for Codex. The build checks both names against the clients' current docs.

## 11. Performance targets

These are p50 on a machine with a GPU, against a Spain-sized recording (about 1 GB, 65,000 hours). The build measures each one and writes it into the test plan; a target missed by more than 2× is a bug.

| Command | Path | Target |
|---|---|---|
| `schema`, `--help` | in-process | ≤ 50 ms |
| `library list` (200 recordings) | in-process | ≤ 500 ms |
| `recording info` / `branches` | in-process, cold | ≤ 300 ms, plus a one-time form refresh when stale (reported) |
| `data datasets` / `describe` | in-process | ≤ 100 ms |
| `data read`, one hour, one dataset | in-process, cold | ≤ 1.5 s |
| `data read` | session or MCP, warm | ≤ 150 ms, plus about 1 ms per 100 rows written |
| `data read`, 1,000 hours of a table | warm | ≤ 3 s |
| `session start` | cold | ≤ 5 s to ready on a GPU; ≤ 20 s on WARP |
| `app open` | session | the app's own open time; ≤ 3 s to pictured on a warm cache |
| `app playback --seek` | session | ≤ 500 ms to pictured; ≤ 1 s with the map open |
| `app click` / `hover` / `key` | session | ≤ 100 ms plus settle |
| `app state` / `app ui` | session | ≤ 20 ms / ≤ 50 ms |
| `app shot` (1500×950) | session | ≤ 200 ms |
| `render`, one picture | cold / `--session` | ≤ 6 s / ≤ 1 s |
| `export` | any | encoder-bound; progress every second |
| window commands | control pipe | ≤ 30 ms over the same command headless, plus the window's frame pacing |
| `record status` | tray pipe | ≤ 100 ms |
| MCP over the same command | stdio | ≤ 10 ms; nothing relaunches per call |

## 12. Help written for an agent reading it cold

- **Line 1** says what the command does, in plain words.
- **Line 2** says its effect: "Effect: read-only." / "Effect: writes FILE. Needs --confirm: ask the user before adding it." / "Effect: changes the app. Needs --confirm when --session is window: ask the user first."
- **Then** each argument, with its type, choices and default, on one line each; which command lists valid values (`data describe`, `app widget`, `app ui`, `recording branches`); what comes back, in one sentence; the exit codes that apply; and one runnable example.
- **The top-level `--help`** lists the groups, one line per command, the `--confirm` rule, the exit codes, the value forms, and "`schema COMMAND` gives one command's full contract".
- **MCP descriptions** are line 1 plus line 2 only, and argument descriptions are one line. The budget test (§10.2) keeps them short.

Example, `battleplan-cli data read --help`:

```
battleplan-cli data read RECORDING DATASET (--hour WHEN | --from WHEN --to WHEN [--every HOURS]) [options]
Reads one dataset from a recording, at one game hour or over a range, as JSON.
Effect: read-only.

  WHEN                 a game hour (12345) or game date YEAR.MONTH.DAY[.HOUR] (1937.3.14.12)
  --param NAME=VALUE   a dataset parameter; `data describe DATASET` lists them (repeatable)
  --columns K,K        only these columns; `data describe` lists keys (default: all)
  --keys K,K           only these rows, e.g. country tags (default: all)
  --sort COLUMN        order by a value column, highest last; --desc for highest first.
                       Values not recorded sort after every recorded value, never as zero.
  --limit N            at most N rows per reply (default 200; 0 = all). A cut reply has
                       "truncated": true and "next": pass it to --after for the next page.
  --every HOURS        in a range, one reading every HOURS hours (24 = daily)
  --branch N           a history from `recording branches`; --join CHILD:PARENT picks a parent
  --session ID         run in a warm session: faster when reading again and again
  --format json|csv    (default json)

A recorded value is a bare number or string. Anything else names why:
{"notRecorded":i} {"partial":v,"reason":i} {"atLeast":v,"reason":i} {"notApplicable":i} {"pending":i}
where i indexes "reasons". A missing value is never 0 or blank.
For the whole result in a file, use `data export`.

Exit: 0 done · 1 recording unreadable · 2 unknown dataset, parameter, column or hour · 4 session not running
Example: battleplan-cli data read spain.battleplan world.countries --hour 1939.9.1 --columns manpower --sort manpower --desc --limit 10
```

## 13. Build plan and tests

### 13.1 Crates

| Crate | Change |
|---|---|
| **new `app-agent`** | The contract, with no app dependencies: the command registry (names, effects, confirm rules, help text), typed request and result structs (serde, plus JSON Schema derived from them with `schemars`, a new MIT/Apache dependency checked by `deny.toml`), the envelope, the cell encoding, error codes and classes, the frame codec for pipes, the session registry client (`session.json`, lock, prune), and the MCP stdio layer (`tools/list` from the registry, `tools/call` into an executor callback). Testable without a GPU. |
| `app-base` (`args.rs`) | `USAGE`/`EXPORT_USAGE` and the hand parsers give way to registry-driven parsing. The export option validation stays and moves behind the typed `render`/`export` args. `WHEN`, `--join` and positional recording are unified (gaps 6–8). |
| `app-runtime` | `agent/` holds the executor (routing, reader cache, path checks) and the session host. `headless.rs` splits into `Driver` plus the script runner. `snapshot.rs` gains the stable `state` and `ui` views; the debug snapshot stays. `data.rs` gets the envelope, cell encoding, columns/keys/sort/limit/every, Nothing-as-`notRecorded` (gap 11) and `data export`. `instance.rs` gets the control pipe and the hand-off of launch options. `entry.rs` routes subcommands through the registry. |
| `app-shell` | The second `[[bin]]`, `battleplan-cli` (console subsystem). |
| `app-ui` (chrome) | The Agent chip and Stop. |
| `recorder-app` | `agent.rs` holds the control pipe and the status, record and stop requests over the existing `Recorder` and `Recordings` state. |
| `app-update` | Session processes answer the installer's close request (ADR 0006). |
| `shader-pipeline`, `dashboard-core` (content cache) | Cache writes made safe across processes (temporary file plus rename; tolerant readers), or the fallback in §6.5. |
| `packaging/windows` | `battleplan-cli.exe` is added to the installed file set and the disposable install check's exact list. `PATH` per decision 6. Uninstall removes `agent\`. |
| `packaging/linux` | The `battleplan-cli` symlink. |
| `tools/ci.toml` | The schema contract check (§4.5) and the MCP tool budget check. |
| docs | An ADR for the decisions on sign-off; this spec is deleted then. |

**Hit every surface:**
- **Format ends:** none; no recording format change.
- **Entry points:** the CLI, MCP, the window (control pipe and hand-off), the tray app (control pipe), and the recorder CLI (deliberately not an agent surface, §8).
- **Missing data:** the cell states (§4.2), Nothing at an hour (gap 11), and `shownDate` and identity fields as `notRecorded`.
- **Mods and versions:** data and framing read through the recorded mod stack. Unsupported content is refused by name (`facts.notGiven`, `map.thingNotAt`), and an unrecognised build is a warning.

### 13.2 Tests

Each test sits at the lowest layer that fails on `main`, extending existing tests where they fit.

- **Contract (`app-agent`):**
  - The generated schema equals `schema-v1.json`. The CI check refuses non-additive differences.
  - Every registry entry's `example` parses and validates against its argument schema.
  - Every effect class has the right confirm rule.
- **Cell encoding (extend `app-runtime/src/data_tests.rs`):**
  - Every `Cell` variant maps to its form.
  - Reasons are deduplicated.
  - A not-recorded value never sorts or prints as zero.
  - Nothing at one hour of a range gives a `notRecorded` reading, and the range continues (fails on `main`).
  - `--columns`, `--keys`, `--limit` and `--after` page exactly once through the rows.
- **Arguments (extend `args.rs` tests):**
  - `WHEN` accepts an hour or a date; a fraction only where allowed.
  - `--join CHILD:PARENT` works everywhere.
  - Flag names map onto MCP property names.
  - A missing `--confirm` exits 3.
  - Path checks: protected roots, a junction into the Paradox folder, the extension, `.battleplan`, an existing file without `--overwrite` (the last fails on `main` for `data read --out`).
- **Sessions (headless, on the CI adapter or WARP, against a dataset fixture recording):**
  - Start in a scratch `BATTLEPLAN_AGENT_DIR`.
  - `app open`, `playback --seek`, `ui`, `click` by name, `shot`, then `stop`, and the folder is gone.
  - A 1-minute idle timeout ends the session.
  - A killed session is reported `gone` and cleaned by `stop`.
  - Two sessions run at once with separate data folders and a shared cache.
  - A session of another build is refused as `session.stale`.
  - A session never opens the user's data folder.
- **Window control (extend `instance.rs` tests, at the protocol layer with no window):**
  - Frames round-trip over the control pipe.
  - A second agent name gets `busy`.
  - After Stop, state-changing requests are refused and reads still pass.
  - The hand-off carries branch, hour and camera (fails on `main`).
- **Recording control (`recorder-app` model tests):**
  - `record`/`stop` requests map to `Act::Record`/`Act::Stop`.
  - `--discard` is needed to discard.
  - Status comes from the `Unsaved` rows, including `spool_bytes`.
- **MCP smoke test:**
  - Spawn `battleplan-cli mcp` and `initialize`.
  - `tools/list` names every registry command once, with annotations and `confirm` where due, within the 28 KB budget.
  - `tools/call` `schema`, `data_datasets`, and `data_read` on the fixture return the same envelope as the CLI, byte for byte.
  - An unknown dataset gives `isError` with the error envelope.
  - `app_shot` with `inline` gives an image block.
  - Closing stdin stops the session it started.

A user-visible UI change gets one pass in the running app by the primary agent after integrating: the Agent chip appears, Stop works, and a hand-off with `--hour` arrives.

## 14. Decisions for the user

| # | Decision | Options | Recommendation |
|---|---|---|---|
| 1 | **Console program name** | (a) `battleplan-cli.exe`; (b) `battleplan.com` beside `battleplan.exe`, so typing `battleplan` in a shell runs the console twin (the `devenv.com` trick); (c) only `battleplan.exe` | **(a).** It is explicit and matches `battleplan-recorder-cli.exe`. With (b), MCP clients and process spawners that don't apply `PATHEXT` start the GUI exe instead. (c) leaves PowerShell returning early and dropping exit codes (gap 5). |
| 2 | **Confirmation flag** | (a) one `--confirm` for every state-changing command, with the effect named in help and refusals; (b) a flag per effect (`--write`, `--drive-window`, `--record`) | **(a).** One rule agents learn once, and the command line still names the effect (`render … --out x.png`, `app … --session window`, `record stop`). `--overwrite` and `--discard` stay separate, because each is a further, separate risk. |
| 3 | **MCP tool count** (you chose one per command) | 33 tools, about 7,000 tokens of definitions in every agent turn; `--groups` trims them | **Keep one per command**, ship `--groups`, and enforce the 28 KB budget in CI. The setup docs show `--groups library,data,schema` for read-only use. |
| 4 | **How agents record** | (a) through the tray app's new control pipe; (b) through the command-line recorder | **(a).** The tray app is the installed recorder that already runs beside the app. The CLI recorder isn't shipped, writes to the library by default, and loses the game claim when the tray app runs. |
| 5 | **Opening a recording whose derived forms are stale** | (a) refresh in place, as the app does (ADR 1418 §7), reported as a warning; (b) never write: rebuild into a temporary file on every cold open | **(a).** Raw facts are untouched, the rename is atomic, and it is what opening the file in the app does anyway. (b) costs seconds on every cold CLI read of that file until the app opens it. |
| 6 | **Put `battleplan-cli` on `PATH`** | (a) the installer adds its folder to the user's `PATH` (per user, no admin); (b) setup snippets use the full path | **(a).** Agents and docs can then say `battleplan-cli` everywhere. The uninstaller removes the entry. |
| 7 | **Spellings** | Rename `export-video` to `export` (the extension picks MP4, GIF or WebP) and refuse the old name with the new one; keep `--overwrite` (your brief said `--force`) | **Both.** `export-video` misnames GIF and WebP output. `--overwrite` already exists and says what it does; `--force` reads as "skip checks". |

## 15. Out of scope

- Changing the tray app's settings, the user's pages, or app settings through the interface, except by driving the user's own window, which owns them.
- A pointer ghost showing where the agent points in the window. The chip and Stop are the indicator; a ghost can follow if users ask for it.
- Background export jobs. Agents run long exports through their harness's background execution, or with a raised MCP tool timeout.
- Fixture, fault and measurement script steps. They stay internal to the script driver and `tools/dev.py`.
- A recording format change.
