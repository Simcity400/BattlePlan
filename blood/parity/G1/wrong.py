"""The wrong values that the comparison has to find, one for each folder, each in a program of its own.

A row holds the folder, the file below blood/pkg, what stands there, what is put there instead, and what has to find it: a command of
compare.py (`tables` stands for `--tables`), or the unit tests for the folder that no Rust answer reaches."""

WRONG = [
    ("json", "game/json/serde.blood", "if leave_out && Serde.is_empty<T>(x) { return }", "if leave_out { return }", "documents"),
    ("machine", "settings/machine/document.blood", "if failed.is_none() { disk = writing.clone() }", "if failed.is_none() { disk = newest.clone() }", "app"),
    ("paths", "settings/paths/path.blood", "    while at > 1 {\n        at -= 1\n        if name.byte(at) == '.'", "    while at > 0 {\n        at -= 1\n        if name.byte(at) == '.'", "pure"),
    ("look", "settings/look/theme.blood", "if theme.has(wanted) { wanted } else { wanted.other() }", "wanted", "pure"),
    ("widgets", "settings/widgets/defaults.blood", '"bars-and-tables" | "bars-only" => fitting(kind, .Toggle(true))', '"bars-and-tables" | "bars-only" => fitting(kind, .Toggle(token == "bars-and-tables"))', "app"),
    ("keys", "settings/keys/actions.blood", "pub const MOST_CHORDS: u64 = 2", "pub const MOST_CHORDS: u64 = 3", "pure"),
    ("pages", "settings/pages/grid.blood", "for cell in [right, below]", "for cell in [below, right]", "pure"),
    ("campaigns", "settings/campaigns/header.blood", "return if asked != shown { header.look_up(shown) } else { [] }", "return []", "app"),
    ("play", "settings/play/playback.blood", "const DWELL_SECONDS: f64 = 0.15", "const DWELL_SECONDS: f64 = 0.25", "app"),
    ("choices", "settings/choices/settings.blood", 'check_within(limit, 1, 1000, "The map frame rate limit")?', 'check_within(limit, 0, 1000, "The map frame rate limit")?', "pure"),
    ("listed", "settings/choices/listed.blood", "std.num.min(at.to_u64(), choices.len() - 1)", "at.to_u64() % choices.len()", "listed"),
    ("map", "settings/map/map.blood", "if observed.sequence < previous.sequence { fail .Stale }", "if observed.sequence <= previous.sequence { fail .Stale }", "app"),
    ("export", "settings/export/board.blood", "priv const SNAP_SHARE: f32 = 0.014f32", "priv const SNAP_SHARE: f32 = 0.015f32", "pure"),
    ("library", "settings/library/library.blood", "if searching && settled && shown.len()", "if searching && shown.len()", "pure"),
    ("details", "settings/details/details.blood", "if details.windows[i].fit is .Popup { at = i }", "if details.windows[i].fit is .Popup { at = 0 }", "app"),
    ("app", "settings/app/route.blood", "else if app.location is .Analytics { .Dashboard } else { .Chrome }", "else { .Chrome }", "app"),
    ("files", "settings/files/files.blood", '.with_ending("lock")', '.with_ending("lck")', "disk"),
    ("files-guard", "settings/files/files.blood", "            if judge(path) is .Some(why) {\n                remove_quietly(staged)\n                fail refused_with(why)\n            }\n", "", "test"),
    ("saved-hash", "settings/pages/saved_defaults.blood", "7d16b7f32f4d4c43", "7d16b7f32f4d4c44", "tables"),
    ("saved-hash-later", "settings/pages/saved_defaults.blood", "c08525b3ee4841eb", "c08525b3ee4841ec", "documents"),
    ("version-0", "settings/pages/upgrade.blood", '("wars", "gantt", (0, 10, 8, 10))', '("wars", "gantt", (0, 10, 8, 11))', "documents"),
    ("version-1", "settings/pages/upgrade.blood", '("territory", "faction-strength", 11, 11, 6)', '("territory", "faction-strength", 11, 12, 6)', "documents"),
    ("anchors", "settings/campaigns/recording.blood", 'fn write_key(x: Role, mut out: str) { out.push("\\"${x.number}\\"") }', 'fn write_key(x: Role, mut out: str) { out.push("\\"r${x.number}\\"") }', "documents"),
    ("second-layout", "settings/pages/layout.blood", "    at ?? 0\n}\npub fn Page.layout", "    if at.is_some() { 0 } else { 0 }\n}\npub fn Page.layout", "documents"),
    ("anchored-hour", "settings/pages/compare.blood", "offset = game.number.fit_i32(at - compare.base)", "offset = game.number.fit_i32(at)", "app"),
    ("known-late", "settings/pages/known.blood", "known.placement.id == placement.id && known.placement.is_set_like(placement)", "known.placement.id == placement.id", "app"),
    ("known-player", "settings/pages/known.blood", "country: known.country.value(header, player), follow", "country: known.country.value(.Player, player), follow", "app"),
    ("beyond-64-bits", "game/json/value.blood", "if !is_long || text.len()", "if is_long || text.len()", "events"),
]
