"""Tests for tools/check-label-case.py: python tools/check_label_case_test.py"""

import importlib.util
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SPEC = importlib.util.spec_from_file_location("check_label_case", os.path.join(ROOT, "tools", "check-label-case.py"))
lc = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lc)

FIXTURE = """const LOOK: &str = "Army size";
const CHOICES: &[(&str, &str)] = &[("lines", "Lines over time"), ("race", "Race")];
pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: "Rank by", kind: OptionKind::Choice { choices: &[("men", "Fielded manpower"), ("ic", "IC")], default: "men" } };
pub const SHOWN: OptionSpec = OptionSpec { name: "shown", label: "Lines Shown", kind: OptionKind::Choice { choices: CHOICES, default: "lines" }.shown_when(When::on("x")) };
pub static VIEW: View = View { kind: "army-size", view: "race", title: LOOK, group: "army", label: "Share of the World", program: Program::Bars(race) };
pub const MEN: ColumnSpec = ColumnSpec::new("men", CellKind::Value, "the meaning is a sentence").label("Manpower").unit("people").decimals(2);
pub const PP: ColumnSpec = ColumnSpec::new("pp", CellKind::Value, "points").label("Resistance Speed").unit("pp per Day");
const PRESETS: &[StaticPreset] = &[StaticPreset { id: "a", kind: "k", view: "v", title: "Factories: By type", category: "Economy", choices: &[("values", "recorded")] }];
static ROWS: Choices = Choices { dataset: &D, key: "", label: "name", choose: "Choose a region", find: "Find a region", unset: Unset::Every };
pub const FLOW: OptionSpec = between(&[("in", "Imports in"), ("out", "Exports Out")]);
// label: "Not read"
#[cfg(test)]
mod tests {
    const T: OptionSpec = OptionSpec { name: "t", label: "test label", kind: OptionKind::Toggle { default: false } };
}
struct ColumnDef { key: &'static str, label: &'static str, hint: &'static str }
const COLUMNS: [ColumnDef; 2] = [ColumnDef { key: "men", label: "Fielded manpower", hint: "a sentence" }, ColumnDef { key: "ic", label: "Factories", hint: "a sentence" }];
const fn figure(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec { ColumnSpec::new(key, CellKind::Value, meaning).label(label) }
pub const WON: ColumnSpec = figure("won", "Battles won", "a sentence");
fn row(label: &str) -> Row { Row { label } }
const SAID: Row = row("Look around");
pub fn table() -> Table { Table::new(vec![Column::new("days", "Days until"), Column::new("next", "Election")]) }
fn card(b: &mut CardBuilder) { b.section("sec", "Research pool"); b.figure("fill", "Equipment fill", Format::Progress).unit("per day"); }
fn bars() -> BarsBuilder { BarsBuilder::butterfly(hour, "Taken from them", DEALT, Format::Integer) }
const DEALT: &str = "Dealt To Them";
fn log(t: &mut TableBuilder) { t.counted(total, "peace deal", "Peace Deals"); }
const GO: Named = Named::button("Go to Date"); const PICK: Entry = unset_entry("Follow the Player", Icon::Globe, true); const C: Calendar = Calendar { commit_label: "Go to Date", other: 1 };
fn foot(m: &mut Menu) { m.button_as(id, Kind::Primary, Size::Regular, None, "Add widget", true); m.button_as(id, Kind::Quiet, Size::Small, None, label, true); matched_line("measure:", names); }
fn shell(m: &mut Menu) { let e = EmptyState { icon: Icon::File, title: "No campaign open", detail: "a sentence", action: None, error: false, dashed: false }; let i = MenuItem::new("Use the shown country’s flag"); m.field(id, text, "Custom Speed", "Custom speed", None); let p = PickerConfig { search_label: "Find A Country", search_placeholder: "Search countries or tags", empty_message: "a sentence" }; }
"""


class Refusals(unittest.TestCase):
    def test_each_title_case_site_is_read_and_sentences_keys_comments_and_tests_are_not(self):
        found = [(line, site, label) for line, site, label, _ in lc.refusals(FIXTURE)]
        self.assertEqual(found, [
            (1, "View title", "Army size"),
            (2, "choice label", "Lines over time"),
            (3, "OptionSpec label", "Rank by"),
            (3, "choice label", "Fielded manpower"),
            (5, "View label", "Share of the World"),
            (6, "ColumnSpec unit", "people"),
            (7, "ColumnSpec unit", "pp per Day"),
            (8, "StaticPreset title", "Factories: By type"),
            (9, "Choices find", "Find a region"),
            (10, "choice label", "Imports in"),
            (17, "ColumnDef label", "Fielded manpower"),
            (19, "figure label", "Battles won"),
            (22, "new label", "Days until"),
            (23, "figure label", "Equipment fill"),
            (23, "section label", "Research pool"),
            (23, "unit label", "per day"),
            (24, "butterfly label", "Taken from them"),
            (26, "counted label", "peace deal"),
            (27, "button label", "Go to Date"),
            (27, "commit_label", "Go to Date"),
            (27, "unset_entry label", "Follow the Player"),
            (28, "button_as label", "Add widget"),
            (28, "matched_line label", "measure:"),
            (29, "EmptyState title", "No campaign open"),
            (29, "PickerConfig search_placeholder", "Search countries or tags"),
            (29, "field label", "Custom speed"),
            (29, "new label", "Use the shown country’s flag"),
        ])

    def test_the_call_sites_are_read_only_where_they_build_what_the_user_sees(self):
        empties = """fn f(b: &mut TableBuilder) { b.empty("No raids match these settings.", None); b.empty(EMPTY, None); b.empty(&why, None); }
const EMPTY: &str = "No Matching Raids";
const LOOK: TableLook = TableLook { who: "Seller", empty: "No contracts at this date." };"""
        found = [(site, label) for _, site, label, _ in lc.refusals(empties)]
        self.assertEqual(found, [("empty label", "No raids match these settings."), ("TableLook empty", "No contracts at this date.")], "a widget's empty state is a short Title Case label, never a sentence")
        words = """fn parts(o: &Options) -> Vec<PartSpec> { vec![PartSpec::new(MINE, "Ours and friends", paint), PartSpec::new(THEIRS, format!("{} and friends", name), paint)] }
const NO_WING: &str = "No wing";
fn wing(t: &Text) -> TextValue { if t.is_empty() { known_text(NO_WING) } else { known_text("Wing Of Five") } }
fn kind() -> TextValue { known_text("leader") }
fn why() -> TextValue { known_text("Grouped as this country's own war overview groups its wars.") }
const TYPE_PART: &str = "Kind type not recorded";
fn part() -> Part { Part::named(2, "~type", TYPE_PART, None) }
fn named(name: &str) -> Part { Part::named(3, "~any", name, None) }
fn removed() -> TextValue { template::known("Division removed") }
fn kind() -> TextValue { template::known("battle") }"""
        found = [(site, label) for _, site, label, _ in lc.refusals(words)]
        self.assertEqual(found, [("new label", "Ours and friends"), ("known_text label", "No wing"), ("named label", "Kind type not recorded"), ("known label", "Division removed")], "a part's name and a short word the app writes into a cell are labels; a cell's key or sentence is not")
        found = [label for _, _, label, _ in lc.refusals('fn f(w: &mut Writer) { w.section("facts", "facts"); }', calls=False)]
        self.assertEqual(found, [])
        self.assertTrue(lc.product(Path("crates/native-land/src/view.rs")))
        self.assertTrue(lc.product(Path("crates/app-shell/src/chrome.rs")))
        self.assertFalse(lc.product(Path("crates/replay/src/campaign/writer.rs")))

    def test_the_tray_apps_own_sinks_and_notice_titles_are_read_only_in_the_tray_app(self):
        text = """fn draw(d: &mut Draw, ui: &mut Ui, kit: &Kit) {
    kit::button(ui, kit, Kind::Quiet, "Open recordings folder", true);
    d.button(ui, Kind::Quiet, "Show in folder", true);
    kit::group(ui, kit, "This campaign");
    d.row(ui, "Next time it loads", |_, _| {});
    d.switch(ui, "Auto Record", Some("Records each campaign when it loads."), true);
    let failed = Notice::failed("Couldn’t open the recordings folder");
    let fine = Notice::of("Recording Couldn’t Open", &fault).reason("Not found.");
    kit::quiet(ui, kit, "A different mode starts a new recording file.");
}
"""
        self.assertTrue(lc.product(Path("crates/recorder-app/src/view.rs")))
        held = lc.CRATE[0]
        try:
            lc.CRATE[0] = "recorder-app"
            found = [(site, label) for _, site, label, _ in lc.refusals(text)]
            lc.CRATE[0] = "app-ui"
            elsewhere = [label for _, _, label, _ in lc.refusals(text)]
        finally:
            lc.CRATE[0] = held
        self.assertEqual(found, [
            ("button label", "Open recordings folder"),
            ("button label", "Show in folder"),
            ("group label", "This campaign"),
            ("row label", "Next time it loads"),
            ("failed label", "Couldn’t open the recordings folder"),
        ], "hints, reasons and consequences stay sentences")
        self.assertEqual(elsewhere, [], "another crate's methods of the same name take keys and are not read")

    def test_label_tables_and_tuple_fields_of_declared_structs_are_read_where_the_user_sees_them(self):
        text = """pub struct Item { pub switch: Switch, pub label: &'static str, pub parts: &'static [(Switch, &'static str)] }
pub const QUALITY: &[(Switch, &str)] = &[(Switch::FullResolution, "Full Map Resolution"), (Switch::HighGfxShaders, "High-quality Shaders")];
pub const GROUPS: &[(&str, &[Item])] = &[("Labels and Tooltips", &[Item { switch: Switch::Units, label: "3D units", parts: &[(Switch::PortCounters, "Ships in Port"), (Switch::Rails, "Rails")] }])];
pub const KEYS: &[(&str, u8)] = &[("Kept As Is", 1)];
const MESSAGE: &str = "a sentence stays a sentence";
"""
        found = [(label, word) for _, _, label, word in lc.refusals(text, tables_too=True)]
        self.assertEqual(found, [("High-quality Shaders", "quality"), ("Labels and Tooltips", "and"), ("3D units", "units"), ("Ships in Port", "in")])
        self.assertEqual(lc.refusals(text), [], "outside the crates of TABLES a tuple's text is as often a key, and is not read")

    def test_every_word_is_capitalised_small_words_too_and_known_units_pass(self):
        self.assertIsNone(lc.lowercase_word("Share Of The World"))
        self.assertIsNone(lc.lowercase_word("Find A Country"))
        self.assertIsNone(lc.lowercase_word("pp Per Day"))
        self.assertIsNone(lc.lowercase_word("eAPM"))
        self.assertIsNone(lc.lowercase_word("Day/Night Cycle (HP)"))
        self.assertIsNone(lc.lowercase_word("km/h"))
        self.assertIsNone(lc.lowercase_word("kn"))
        self.assertIsNone(lc.lowercase_word("Top Speed (km/h)"))
        self.assertEqual(lc.lowercase_word("km per Hour"), "km", "a known unit is the whole slashed unit, not its parts")
        self.assertEqual(lc.lowercase_word("Speed/h"), "h")
        self.assertEqual(lc.lowercase_word("Share of the World"), "of")
        self.assertEqual(lc.lowercase_word("Of the World"), "the")
        self.assertEqual(lc.lowercase_word("of the World"), "of")
        self.assertEqual(lc.lowercase_word("pp per Day"), "per")
        self.assertEqual(lc.lowercase_word("Taken by"), "by")
        self.assertEqual(lc.lowercase_word("Losses (ours)"), "(ours)")
        self.assertEqual(lc.lowercase_word("Kills/losses"), "losses")
        self.assertEqual(lc.lowercase_word("Lend-lease Agreements"), "lease")
        self.assertIsNone(lc.lowercase_word("Lend-Lease Agreements"))


class Scan(unittest.TestCase):
    def test_a_refusal_names_file_line_and_label_and_test_files_are_skipped(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "crates" / "native-demo" / "src"
            source.mkdir(parents=True)
            (source / "view.rs").write_text('\npub const A: OptionSpec = OptionSpec { name: "a", label: "Area fill", kind: K };\n', encoding="utf-8")
            (source / "view_tests.rs").write_text('const B: OptionSpec = OptionSpec { name: "b", label: "lower", kind: K };\n', encoding="utf-8")
            lines = [line for line in lc.scan(root) if "PENDING" not in line]
        self.assertEqual(lines, ["crates/native-demo/src/view.rs:2: OptionSpec label 'Area fill': 'fill' starts in lowercase; write it in Title Case"])

    def test_a_constant_another_file_defines_is_read_by_its_crate_path_or_by_a_name_only_one_file_defines(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "crates" / "app-shell" / "src"
            (source / "frame").mkdir(parents=True)
            (source / "header.rs").write_text('pub const FOLLOW: &str = "Follow the Player";\npub const TWICE: &str = "Go to date";\n', encoding="utf-8")
            (source / "other.rs").write_text('pub const TWICE: &str = "Go elsewhere";\n', encoding="utf-8")
            (source / "frame" / "mod.rs").write_text('pub const TWICE: &str = "Find a campaign";\n', encoding="utf-8")
            (source / "chrome.rs").write_text('fn entries() {\n    picker::unset_entry(crate::header::FOLLOW, Icon::Globe, true);\n    Named::button(TWICE);\n    Named::button(crate::frame::TWICE);\n    m.search(id, &mut text, crate::other::TWICE, "Search", "/");\n}\n', encoding="utf-8")
            lines = lc.scan(root)
        self.assertEqual(lines, [
            "crates/app-shell/src/chrome.rs:2: unset_entry label 'Follow the Player': 'the' starts in lowercase; write it in Title Case",
            "crates/app-shell/src/chrome.rs:4: button label 'Find a campaign': 'a' starts in lowercase; write it in Title Case",
            "crates/app-shell/src/chrome.rs:5: search label 'Go elsewhere': 'elsewhere' starts in lowercase; write it in Title Case",
        ])

    def test_a_pending_file_is_skipped_while_it_refuses_and_fails_once_it_does_not(self):
        name = "crates/native-demo/src/rebuilt.rs"
        with mock.patch.dict(lc.PENDING, {name: "rebuilt elsewhere"}), tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            path = root / name
            path.parent.mkdir(parents=True)
            path.write_text('const A: OptionSpec = OptionSpec { name: "a", label: "Area fill", kind: K };\n', encoding="utf-8")
            pending = [line for line in lc.scan(root) if line.startswith(name)]
            self.assertEqual(pending, [])
            path.write_text('const A: OptionSpec = OptionSpec { name: "a", label: "Area Fill", kind: K };\n', encoding="utf-8")
            pending = [line for line in lc.scan(root) if line.startswith(name)]
        self.assertEqual(pending, [f"{name}: listed in PENDING but every label is in Title Case; remove it from the list"])


class StatusNames(unittest.TestCase):
    STATUS = """fn plate(m: &mut Menu) {
    let a = Status::failed("Map couldn’t open");
    let b = Status::new(StatusTone::Busy, "Opening The Campaign").action("try again").quantity("2 chosen");
    let c = chrome_controls::status::failure("Export Failed", "retry", why);
    hud.show_pill("First person".into(), false, now);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "copy details"));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, "a sentence a label may hold"));
    feed.action("view");
}
"""

    def test_status_names_and_hud_pills_are_read_everywhere_and_actions_and_button_names_where_the_user_sees_them(self):
        found = lambda calls, tables: [(site, label) for _, site, label, _ in lc.refusals(self.STATUS, calls, tables)]
        self.assertEqual(found(False, False), [("failed label", "Map couldn’t open"), ("failure label", "retry"), ("show_pill label", "First person")])
        self.assertEqual(found(True, False), [("failed label", "Map couldn’t open"), ("failure label", "retry"), ("show_pill label", "First person"), ("labeled name", "copy details")])
        self.assertIn(("action label", "try again"), found(True, True))
        self.assertIn(("quantity label", "2 chosen"), found(True, True))
        self.assertNotIn(("action label", "view"), found(True, False), "elsewhere .action(...) takes keys")

    def test_the_leave_prompts_buttons_are_read_where_the_state_names_them_and_its_question_is_not(self):
        text = 'pub struct Prompt { pub title: &\'static str, pub discard: &\'static str, pub keep: &\'static str }\nfn ask() -> Prompt { Prompt { title: "Close without saving?", discard: "Discard and close", keep: "Keep exporting" } }\n'
        found = [(line, site, label) for line, site, label, _ in lc.refusals(text, False, False)]
        self.assertEqual(found, [(2, "Prompt discard", "Discard and close"), (2, "Prompt keep", "Keep exporting")])


if __name__ == "__main__":
    unittest.main()
