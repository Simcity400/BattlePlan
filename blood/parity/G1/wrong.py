"""The wrong values that the comparison has to find, one for each folder, each in a program of its own.

A row holds the folder, the file below blood/pkg, what stands there, what is put there instead, and what has to find it: a command of
compare.py, or the unit tests for the folder that no Rust answer reaches."""

WRONG = [
    ("json", "game/json/serde.blood", "if leave_out && Serde.is_empty<T>(x) { return }", "if leave_out { return }", "documents"),
    ("machine", "settings/machine/document.blood", "if failed.is_none() { disk = writing.clone() }", "if failed.is_none() { disk = newest.clone() }", "app"),
    ("paths", "settings/paths/path.blood", "    while at > 1 {\n        at -= 1\n        if name.byte(at) == '.'", "    while at > 0 {\n        at -= 1\n        if name.byte(at) == '.'", "pure"),
    ("look", "settings/look/theme.blood", "if theme.has(wanted) { wanted } else { wanted.other() }", "wanted", "pure"),
    ("widgets", "settings/widgets/defaults.blood", '(BARS_AND_TABLES, [.Toggle(true)]), (BARS_ONLY, [.Toggle(true)])', '(BARS_AND_TABLES, [.Toggle(true)]), (BARS_ONLY, [.Toggle(false)])', "app"),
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
    ("files", "settings/files/files.blood", '.len()]}.lock"', '.len()]}.lck"', "disk"),
    ("files-guard", "settings/files/files.blood", "            if judge(path) is .Some(why) {\n                remove_quietly(staged)\n                fail refused_with(why)\n            }\n", "", "test"),
]
