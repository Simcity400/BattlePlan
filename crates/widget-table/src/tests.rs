

use proptest::prelude::*;
use scene_marks::{Fades, Point, Rect, Role, Scene, Tween};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Codec, Model, Paint, RowKey};
use widget_core::testing::MonoMeasure;
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Direction, Reason};
use widget_core::{Art, Button, Clock, Ctx, Family, Fixed, Format, Input, Intent, Mods, Nav, NumberFormat, Out, Picture, Pose, Target, Text, TextValue, Value};

use crate::*;

mod facts;
mod reading;
mod refused;

mod counting {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    }

    fn count() {
        let _ = ALLOCATIONS.try_with(|c| c.set(c.get() + 1));
    }

    pub fn take() -> usize {
        ALLOCATIONS.with(|c| c.replace(0))
    }

    struct Counting;

    // SAFETY: every call is forwarded unchanged to the system allocator; the wrapper only counts, on the calling thread.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            count();
            // SAFETY: the caller's contract for `alloc` is passed through to the system allocator.
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            count();
            // SAFETY: the caller's contract for `alloc_zeroed` is passed through to the system allocator.
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            count();
            // SAFETY: `ptr` came from this allocator, which hands out the system allocator's blocks.
            unsafe { System.realloc(ptr, layout, new_size) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: `ptr` came from this allocator, which hands out the system allocator's blocks.
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;
}

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        Self::at(Scale::ONE)
    }

    fn shared() -> &'static Self {
        static KIT: std::sync::OnceLock<Kit> = std::sync::OnceLock::new();
        KIT.get_or_init(Self::new)
    }

    fn at(scale: Scale) -> Self {
        widget_frame::install();
        Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), scale), styles: FamilyStyles::at(scale), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

struct Drawn {
    layout: TableLayout,
    scene: Scene,
    picture: Picture<TableTarget>,
    patch: scene_marks::Patch,
}

fn draw(kit: &Kit, model: &TableModel, next: Option<&TableModel>, state: &TableState, body: Rect) -> Drawn {
    let cx = kit.cx();
    let layout = TableFamily::layout(model, next, state, body, &cx);
    let mut out = Out::new();
    TableFamily::marks(model, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let patch = scene.patch();
    Drawn { layout, scene, picture, patch }
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

fn label(r: &str) -> Reason {
    Reason::label(r).unwrap()
}

fn glyphs(t: &scene_marks::ShapedText) -> String {
    t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

fn texts(p: &Placed) -> Vec<String> {
    p.all_marks().filter_map(|(_, m)| if let Mark::Text { text, .. } = m { Some(glyphs(text)) } else { None }).collect()
}

fn body(w: f32, h: f32) -> Rect {
    Rect::new(0.0, 0.0, w, h)
}

fn scoreboard(hour: i32, rows: &[(&str, &str, Value, Value)]) -> TableModel {
    let mut t = TableBuilder::new(hour);
    let country = t.who("country", "Country").pinned().widest(&["United Kingdom"]).id();
    let factories = t.figure("factories", "Factories", Format::Integer).bars().id();
    let divisions = t.figure("divisions", "Divisions", Format::Integer).absent(reason("Army not recorded")).id();
    t.sort(factories, Direction::Descending).ranked().title("Scoreboard");
    for (i, (tag, name, f, d)) in rows.iter().enumerate() {
        let who = Who::named(name).paint(Paint::Series(i as u8)).art(Art::new(format!("flag:{tag}"), *tag));
        t.row(tag).who(country, who).value(factories, f.clone()).value(divisions, d.clone()).country(tag);
    }
    t.build().unwrap().into_model()
}

fn event_feed(hour: i32, events: &[(&str, i32, &str, &str, bool)]) -> TableModel {
    let mut t = TableBuilder::log(hour, Some(256));
    let date = t.date("date", "Date").id();
    let kind = t.mark("kind", "").id();
    let country = t.who("country", "Country").id();
    let event = t.text("event", "Event").width(Width::Wide).id();
    let open = t.action("open", "").id();
    for (key, at, tag, title, live) in events {
        let r = t.row(key).at(date, *at).mark(kind, MarkCell::Glyph(Glyph::Place)).who(country, Who::named(tag)).label(event, title).detail("event", "Event", key);
        let r = if *live { r.live() } else { r };
        r.action(open, "View");
    }
    t.build().unwrap().into_model()
}

fn sorted_names(model: &TableModel, state: &TableState) -> Vec<String> {
    sorted_keys(model, state).iter().map(|k| k.as_str().to_owned()).collect()
}

fn five() -> TableModel {
    five_at(10)
}

fn five_at(hour: i32) -> TableModel {
    scoreboard(
        hour,
        &[
            ("GER", "German Reich", known(293), known(120)),
            ("USA", "United States", Value::partial(Fixed::integer(300), reason("1 state unread"), Bound::Partial), known(80)),
            ("LUX", "Luxembourg", Value::Zero, known(1)),
            ("TIB", "Tibet", Value::NotRecorded(reason("Country unread")), known(4)),
            ("FRA", "France", known(293), Value::NotApplicable(reason("No army"))),
        ],
    )
}

#[test]
fn sorting_puts_missing_last_breaks_ties_by_name_and_shares_ranks() {
    let kit = Kit::new();
    let m = five();
    let state = TableState::default();
    assert_eq!(sorted_names(&m, &state), ["USA", "FRA", "GER", "LUX", "TIB"]);
    let d = draw(&kit, &m, None, &state, body(700.0, 400.0));
    assert!(d.layout.placed.iter().all(|p| p.rank == 0), "Tibet's unread factories withhold every rank");
    let read = scoreboard(10, &[("GER", "German Reich", known(293), known(120)), ("USA", "United States", Value::partial(Fixed::integer(300), reason("1 state unread"), Bound::Partial), known(80)), ("LUX", "Luxembourg", Value::Zero, known(1)), ("TIB", "Tibet", Value::NotApplicable(reason("No industry")), known(4)), ("FRA", "France", known(293), Value::NotApplicable(reason("No army")))]);
    let d = draw(&kit, &read, None, &state, body(700.0, 400.0));
    let ranks: Vec<(String, u32)> = d.layout.placed.iter().map(|p| (p.key.as_str().to_owned(), p.rank)).collect();
    assert_eq!(ranks, [("USA".into(), 1), ("FRA".into(), 2), ("GER".into(), 2), ("LUX".into(), 4), ("TIB".into(), 0)], "with every contender read, ties share a rank");
    let said: Vec<String> = (0..4).map(|line| crate::layout::ranked(&d.layout.order, line)).collect();
    assert_eq!(said, ["1", "=2", "=2", "4"], "a tied rank reads =2 in the row, as on the card");
    let up = TableState { sort: Some(("factories".into(), Direction::Ascending)), ..TableState::default() };
    assert_eq!(sorted_names(&m, &up), ["LUX", "FRA", "GER", "USA", "TIB"], "ascending keeps missing last too");
}

#[test]
fn a_missing_value_prints_its_state_and_never_a_digit() {
    let kit = Kit::new();
    let m = five();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let reading = TableFamily::drawn(&m, &d.layout);
    let shown = |row: &str, fact: &str| reading.iter().find(|x| &*x.subject == row && x.fact == fact).map(|x| x.shown);
    assert_eq!(shown("TIB", "factories"), Some(widget_core::Shown::Missing), "an unread figure is shown as missing");
    let tib = d.layout.placed(&RowKey::from("TIB")).unwrap();
    assert!(!cell_of(tib, 2).printed.chars().any(|c| c.is_ascii_digit()), "and prints no digit");
    assert_eq!(shown("LUX", "factories"), Some(widget_core::Shown::Exact));
    let lux = d.layout.placed(&RowKey::from("LUX")).unwrap();
    assert_eq!(cell_of(lux, 2).printed, "0", "zero prints as 0");
    let fra = d.layout.placed(&RowKey::from("FRA")).unwrap();
    let cell = fra.cells().find(|c| c.column == 3).unwrap();
    assert_eq!((cell.printed.as_str(), cell.spoken.as_str()), ("", ""), "an inapplicable figure is blank, never None or a dash");
    assert_eq!(cell_of(tib, 2).printed, "", "a missing figure is blank");
    let usa = d.layout.placed(&RowKey::from("USA")).unwrap();
    let cell = usa.cells().find(|c| c.column == 2).unwrap();
    assert_eq!((cell.printed.as_str(), cell.spoken.as_str()), ("300", "300"), "a partial figure is a plain number");
}

#[test]
fn a_row_without_a_cell_is_refused_unless_the_column_says_why() {
    let mut t = TableBuilder::new(1);
    let a = t.figure("a", "A", Format::Integer).id();
    let _b = t.figure("b", "B", Format::Integer).id();
    t.row("x").value(a, known(1));
    assert_eq!(t.build().unwrap_err(), BuildError::MissingCell { row: RowKey::from("x"), column: "b".into() });
    let mut t = TableBuilder::new(1);
    let a = t.figure("a", "A", Format::Integer).id();
    t.row("x").value(a, known(1));
    t.row("x").value(a, known(2));
    assert_eq!(t.build().unwrap_err(), BuildError::DuplicateKey(RowKey::from("x")));
    let mut t = TableBuilder::new(1);
    let n = t.text("n", "Name").id();
    t.row("x").label(n, "  ");
    assert!(matches!(t.build(), Err(BuildError::BlankText { .. })));
    let mut t = TableBuilder::new(1);
    let n = t.text("n", "Name").id();
    t.row("x").label(n, "X").parent("ghost");
    assert!(matches!(t.build(), Err(BuildError::Invalid(Invalid::UnknownParent { .. }))));
    let mut t = TableBuilder::new(1);
    let n = t.text("n", "Name").id();
    t.row("a").label(n, "A").parent("b");
    t.row("b").label(n, "B").parent("a");
    assert!(matches!(t.build(), Err(BuildError::Invalid(Invalid::Cycle(_)))));
}

#[test]
fn integers_beyond_two_to_the_fifty_third_sort_exactly() {
    let big = Fixed::integer(1i128 << 60);
    let one_more = Fixed::integer((1i128 << 60) + 1);
    let m = scoreboard(1, &[("A", "A", Value::known(big), known(1)), ("B", "B", Value::known(one_more), known(1))]);
    assert_eq!(sorted_names(&m, &TableState::default()), ["B", "A"]);
}

#[test]
fn a_header_click_sorts_text_ascending_numbers_descending_and_flips_on_a_second_click() {
    let kit = Kit::new();
    let m = five();
    let cx = kit.cx();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let click = |state: &TableState, l: &TableLayout, target: TableTarget| {
        let at = Point::new(1.0, 1.0);
        let (s, _) = TableFamily::reduce(&m, l, state, &Input::Press { at, over: Some(widget_core::Hit { target: target.clone(), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
        TableFamily::reduce(&m, l, &s, &Input::Release { at, over: Some(widget_core::Hit { target: target, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx).0
    };
    let shaft = |d: &Drawn, tag: &str, column: usize| d.scene.painted_bounds(scene_marks::Key::of(("table", tag, 0usize, column)).child("arrow-shaft")).is_some();
    assert_eq!([1, 2, 3].map(|c| shaft(&d, "head", c) || shaft(&d, "head cue", c)), [false, true, false], "at rest only the sorted head shows an arrow");
    let mut hovered = TableState::default();
    hovered.list.hover = Some(TableTarget::Head("country".into()));
    let over = draw(&kit, &m, None, &hovered, body(700.0, 400.0));
    assert_eq!([1, 3].map(|c| shaft(&over, "head cue", c)), [true, false], "a sortable head shows its arrow on hover");
    let words = |l: &TableLayout| l.heads.iter().map(|h| (h.x, h.x + h.text.width)).collect::<Vec<_>>();
    assert_eq!(words(&over.layout), words(&d.layout), "hovering moves no head's words");
    let s = click(&TableState::default(), &d.layout, TableTarget::Head("country".into()));
    assert_eq!(s.sort, Some(("country".into(), Direction::Ascending)));
    assert_eq!(sorted_names(&m, &s), ["FRA", "GER", "LUX", "TIB", "USA"]);
    let by_name = draw(&kit, &m, None, &s, body(700.0, 400.0));
    let head = |l: &TableLayout, column: usize| l.heads.iter().find(|h| h.column == column).cloned().expect("head drawn");
    let (rest, sorted) = (head(&d.layout, 1), head(&by_name.layout, 1));
    assert_eq!((sorted.x, sorted.arrow_x > sorted.x + sorted.text.width), (rest.x, true), "a start-aligned head keeps its words where they were and its arrow trails them");
    let by_divisions = draw(&kit, &m, None, &TableState { sort: Some(("divisions".into(), Direction::Descending)), ..TableState::default() }, body(700.0, 400.0));
    assert!(head(&by_divisions.layout, 3).arrow_x < head(&by_divisions.layout, 3).x, "an end-aligned head's arrow leads its words, on the column's open side");
    let s = click(&s, &d.layout, TableTarget::Head("country".into()));
    assert_eq!(s.sort, Some(("country".into(), Direction::Descending)));
    let s = click(&s, &d.layout, TableTarget::Head("divisions".into()));
    assert_eq!(s.sort, Some(("divisions".into(), Direction::Descending)));
    assert_eq!(sorted_names(&m, &s).last().map(String::as_str), Some("FRA"), "not applicable sorts last");
}

#[test]
fn a_column_with_a_sort_key_sorts_by_the_key_and_shows_its_text() {
    let kit = Kit::new();
    let build = |sorted: bool| {
        let mut t = TableBuilder::new(1);
        let name = t.who("name", "Country").pinned().id();
        let key = t.figure("level-key", "Level key", Format::Integer).hidden().keep().id();
        let level = t.text("level", "Level");
        let level = if sorted { level.sort_by(key) } else { level }.id();
        t.sort(level, Direction::Descending);
        for (k, shown, by) in [("A", "0.3", known(30)), ("B", "0.25", known(25)), ("C", "1.05", known(105)), ("D", "0.5", Value::NotRecorded(reason("Level unread")))] {
            t.row(k).who(name, Who::named(k)).label(level, shown).value(key, by);
        }
        t.build().unwrap().into_model()
    };
    let as_text = build(false);
    assert_eq!(sorted_names(&as_text, &TableState::default()), ["C", "B", "D", "A"], "without a key the shown text sorts as text, so 0.25 passes 0.3");
    let m = build(true);
    assert_eq!(sorted_names(&m, &TableState::default()), ["C", "A", "B", "D"], "the key sorts, and an unread key sorts last");
    let up = TableState { sort: Some(("level".into(), Direction::Ascending)), ..TableState::default() };
    assert_eq!(sorted_names(&m, &up), ["B", "A", "C", "D"]);
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    assert!(d.layout.fit.cols.iter().all(|c| c.column != 2), "the key column is never drawn");
    assert!(d.layout.placed.iter().all(|p| p.rank == 0), "an unread key withholds every rank");
    assert!(!tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("B"))).unwrap().adds(), "nor listed in a row's tooltip: a row that shows every column whole has no card, only its action plate if it acts");
    let mut t = TableBuilder::new(1);
    let a = t.figure("a", "A", Format::Integer).id();
    let b = t.text("b", "B").sort_by(a).id();
    let c = t.text("c", "C").sort_by(b).id();
    t.row("x").value(a, known(1)).label(b, "x").label(c, "y");
    assert_eq!(t.build().unwrap_err(), BuildError::Invalid(Invalid::Sort), "a key that is itself sorted by another column is refused");
}

#[test]
fn a_missing_picture_is_a_placeholder_that_says_nothing_about_why() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("name", "Operative").pinned().id();
    t.row("a").who(name, Who::named("Ash Vole").art(Art::missing("Portrait", "No single character is linked")));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(500.0, 200.0));
    assert!(d.picture.wants.art.is_empty(), "a missing picture is never asked for");
    let row = d.layout.placed(&RowKey::from("a")).unwrap();
    assert!(row.cells().all(|c| !c.spoken.contains("picture not available")), "{:?}", row.cells().map(|c| c.spoken.clone()).collect::<Vec<_>>());
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("a")));
    assert!(tip.as_ref().is_none_or(|tip| tip.rows.iter().all(|r| r.label != "Picture")), "{tip:?}");
}

#[test]
fn a_narrow_table_hides_the_least_important_columns_first_and_scroll_mode_keeps_them() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("name", "Country").pinned().id();
    let cols: Vec<_> = (0..6).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).priority(i as u16 + 1).id()).collect();
    t.sort(cols[0], Direction::Descending);
    let mut r = t.row("A").who(name, Who::named("Arvenia"));
    for c in &cols {
        r = r.value(*c, known(1));
    }
    let m = t.build().unwrap().into_model();
    let narrow = draw(&kit, &m, None, &TableState::default(), body(420.0, 200.0));
    let shown: Vec<usize> = narrow.layout.fit.cols.iter().map(|c| c.column).collect();
    assert!(shown.contains(&1) && shown.contains(&2), "pinned and sorted columns stay: {shown:?}");
    assert!(!narrow.layout.fit.hidden.is_empty());
    let mut hidden = narrow.layout.fit.hidden.clone();
    hidden.sort_unstable();
    assert_eq!(*hidden.last().unwrap(), 7, "the lowest priority hides first");
    let cx = kit.cx();
    let natural: f32 = (1..m.columns().len()).map(|c| crate::fit::natural(&m, c, Some(2), &cx)).sum::<f32>() + crate::fit::rank_width(&m, &crate::choices::Choices::default(), &cx).0;
    let room = natural + natural;
    let wide = draw(&kit, &m, None, &TableState::default(), body(room, 200.0));
    assert!(wide.layout.fit.hidden.is_empty());
    let total: f32 = wide.layout.fit.rank_w + wide.layout.fit.cols.iter().map(|c| c.width).sum::<f32>();
    assert!(total <= room + 1e-3, "the columns never take more than the room: {total} of {room}");
    let tip = tooltip(&m, &narrow.layout, &TableTarget::Row(RowKey::from("A"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Column 5"), "a hidden column's value stays in the tooltip");

    let more = narrow.layout.more.as_ref().expect("a table hiding columns says so at the head row's end");
    assert_eq!(more.count, narrow.layout.fit.hidden.len());
    let last = narrow.layout.heads.iter().map(|h| h.rect.x1).fold(0.0, f32::max);
    assert!(more.rect.x0 >= last && more.rect.x1 <= 420.0, "after the last head and inside the frame: {:?} after {last}", more.rect);
    assert!(wide.layout.more.is_none(), "a table showing every chosen column has no such control");
    assert_eq!(TableFamily::stops(&m, &narrow.layout).into_iter().map(|(t, _)| t).collect::<Vec<_>>(), [TableTarget::Columns], "it is a keyboard stop");
    let cx = kit.cx();
    let hit = Some(widget_core::Hit { target: TableTarget::Columns, rect: more.rect, local: Point::default() });
    let (s, _) = TableFamily::reduce(&m, &narrow.layout, &TableState::default(), &Input::Press { at: more.rect.centre(), over: hit.clone(), button: Button::Primary }, &cx);
    let (_, intents) = TableFamily::reduce(&m, &narrow.layout, &s, &Input::Release { at: more.rect.centre(), over: hit, button: Button::Primary }, &cx);
    assert_eq!(intents, [Intent::ChooseColumns], "and opens the widget's settings at its columns");
    assert_eq!(widget_core::tooltip::Click::of(&intents[0]).map(widget_core::tooltip::Click::words), Some("Choose Columns"), "which its hover names as its click");
    let tip = tooltip(&m, &narrow.layout, &TableTarget::Columns).unwrap();
    let words = crate::layout::columns_label(more.count);
    assert_eq!(tip.title, words, "its hover says it holds columns");
    assert_eq!(glyphs(&more.text), if more.terse { format!("+{}", more.count) } else { words }, "and so does the chip where the words fit");
    let named: Vec<&str> = tip.rows.iter().map(|r| r.label.as_str()).collect();
    let hidden: Vec<&str> = narrow.layout.fit.hidden.iter().map(|&c| &*m.columns()[c].label).collect();
    assert_eq!(named.len(), hidden.len(), "its hover names every hidden column: {named:?}");
    assert!(hidden.iter().all(|h| named.contains(h)), "{named:?} against {hidden:?}");
    let chooser = crate::menu_laid(&m, &TableState::default(), Some(&narrow.layout));
    let cramped: Vec<&str> = chooser.columns.iter().filter(|c| c.cramped).map(|c| &*c.label).collect();
    assert_eq!(cramped.len(), hidden.len(), "the chooser marks the same columns as hidden for room: {cramped:?}");
    assert!(chooser.columns.iter().filter(|c| c.cramped).all(|c| c.shown), "a column the reader turned off is not one the room hid");
    let waiting = chooser.columns.iter().find(|c| c.cramped).unwrap().key.clone();
    let kept = TableState { choices: std::sync::Arc::new(chooser.kept(&waiting)), ..TableState::default() };
    let again = draw(&kit, &m, None, &kept, body(420.0, 200.0));
    let at = m.column(&waiting).unwrap();
    assert!(again.layout.fit.cols.iter().any(|c| c.column == at), "a column the reader switches on while it waits for room is kept");
    assert_eq!(again.layout.fit.hidden.len(), narrow.layout.fit.hidden.len(), "and the next column that may hide makes the room");

    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Name").priority(99).id();
    let cols: Vec<_> = (0..6).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).priority(i as u16 + 1).id()).collect();
    t.sort(cols[2], Direction::Descending);
    let mut r = t.row("A").label(name, "Arvenia");
    for c in &cols {
        r = r.value(*c, known(1));
    }
    let loose = t.build().unwrap().into_model();
    let narrow = draw(&kit, &loose, None, &TableState::default(), body(260.0, 200.0));
    let shown: Vec<usize> = narrow.layout.fit.cols.iter().map(|c| c.column).collect();
    assert!(!narrow.layout.fit.hidden.is_empty(), "{shown:?}");
    assert!(shown.contains(&1) && shown.contains(&4), "the identity column and the sorted column are never the ones hidden, even when unpinned and least important: {shown:?}");
}

fn sides(country: bool) -> TableModel {
    let mut t = TableBuilder::new(1);
    let name = t.who("country", "Country").pinned().priority(0).id();
    let labels = ["Participation", "Equipment", "Territory", "Air", "Naval", "Casualties", "Bombing", "Convoys", "Lend-Lease Out", "Lend-Lease In"];
    let cols: Vec<_> = labels.iter().enumerate().map(|(i, l)| t.figure_as(&format!("m{i}"), l, Format::Share, Kind::Share).priority(i as u16 + 1).id()).collect();
    t.sort(cols[0], Direction::Descending);
    let left = t.pane("left", TextValue::Known(Text::new("Littoral Harbour Council of Vessin").unwrap()), None);
    let right = t.pane("right", TextValue::Known(Text::new("Nationalist Spain").unwrap()), None);
    for (key, tag, named, pane) in [("ARA", "ARA", "Littoral Harbour Council of Vessin", left), ("SPA", "SPA", "Nationalist Spain", right), ("ITA", "ITA", "Kingdom of Italy", right)] {
        let mut r = t.row(key).pane(pane).who(name, Who::named(named).art(Art::new(format!("flag:{tag}"), tag)));
        for c in &cols {
            r = r.value(*c, Value::known(Fixed::new(5_000, 4).unwrap()));
        }
        if country {
            r.country(tag);
        }
    }
    let mut r = t.row("total").pane(right).total().who(name, Who::named("Share of the war"));
    for c in &cols {
        r = r.value(*c, Value::NotApplicable(reason("Already a share")));
    }
    t.build().unwrap().into_model()
}

#[test]
fn the_hidden_columns_control_never_shares_pixels_with_a_head_in_any_pane_or_scale() {
    let tagged = sides(true);
    let untagged = sides(false);
    let read = scoreboard(1, &[("GER", "German Reich", known(293), known(120)), ("FRA", "France", known(180), known(90)), ("LUX", "Luxembourg", known(3), known(1))]);
    let mut worded = 0;
    for scale in [1.0f32, 1.5, 1.75] {
        let kit = Kit::at(Scale::new(scale).unwrap());
        for (m, w) in [(&tagged, 380.0), (&tagged, 400.0), (&tagged, 540.0), (&tagged, 600.0), (&untagged, 380.0), (&untagged, 600.0), (&read, 170.0), (&five(), 170.0), (&five(), 190.0), (&five(), 220.0), (&five(), 250.0), (&five(), 300.0), (&five(), 360.0)] {
            let w = w * scale;
            let d = draw(&kit, m, None, &TableState::default(), body(w, 300.0));
            let l = &d.layout;
            let Some(more) = l.more.as_ref() else { continue };
            if !more.terse {
                assert_eq!(glyphs(&more.text), crate::layout::columns_label(more.count), "at {scale}x and {w} px the worded chip says it holds columns");
                worded += 1;
            }
            if l.max_scroll_x > 0.0 {
                assert!(more.terse, "at {scale}x and {w} px the shown columns overflow beside \"{}\" while the chip could go terse", more.text_label());
            }
            let meets = |a: Rect| a.x0 < more.rect.x1 && more.rect.x0 < a.x1 && a.y0 < more.rect.y1 && more.rect.y0 < a.y1;
            let arrow = kit.styles.table.sort_arrow_width;
            let h = l.head.unwrap();
            for (i, head) in l.heads.iter().enumerate() {
                let pane = &l.panes[i / l.fit.cols.len()];
                let (start, end) = if head.sorted.is_some() { (head.x.min(head.arrow_x - arrow / 2.0), (head.x + head.text.width).max(head.arrow_x + arrow / 2.0)) } else { (head.x, head.x + head.text.width) };
                let drawn = Rect::new(start.max(pane.x), h.y0, end.min(pane.x + l.fit.room), h.y1);
                assert!(drawn.x1 <= drawn.x0 || !meets(drawn), "at {scale}x and {w} px head {i} drawn over {drawn:?} meets the chip at {:?}", more.rect);
            }
            let titled = l.panes.iter().filter_map(|p| p.title.as_ref().map(|t| (p, t))).collect::<Vec<_>>();
            for (p, (text, _, _)) in titled {
                let x = p.x + kit.styles.table.flag_w + kit.styles.table.flag_gap;
                let drawn = Rect::new(x, more.rect.y0, x + text.width, more.rect.y1);
                assert!(!meets(drawn), "at {scale}x and {w} px pane {} title drawn over {drawn:?} meets the chip at {:?}", p.index, more.rect);
            }
            for n in d.scene.semantics().iter().filter(|n| matches!(n.role, Role::ColumnHeader | Role::Label)) {
                assert!(!meets(n.bounds), "at {scale}x and {w} px the box {:?} of {:?} for assistive technology meets the chip at {:?}", n.bounds, n.name, more.rect);
            }
            if l.fit.rank_folded {
                let first = l.placed.iter().find(|p| p.kind == PlacedKind::Row && !p.ghost).expect("a row");
                let tip = tooltip(m, l, &TableTarget::Row(first.key.clone())).expect("a row whose rank folded has a card");
                assert!(tip.rows.iter().any(|r| r.label == "Rank"), "at {scale}x and {w} px a folded rank, or why it is withheld, is not on the row's card: {:?}", tip.rows);
            }
            if m.rows.info(0).country.is_some() {
                assert_eq!(l.max_scroll_x, 0.0, "at {scale}x and {w} px a table of countries scrolls while its rank or names can still give way");
            }
            if let Some(total) = l.placed(&RowKey::from("total")) {
                assert!(texts(total).iter().any(|t| t.starts_with("Share")), "at {scale}x and {w} px the total row loses its label: {:?}", texts(total));
            }
            if m.rows.len() == 4 && m.rows.info(0).country.is_some() {
                let sorted = l.heads.iter().find(|h| h.sorted.is_some()).unwrap();
                assert_eq!(glyphs(&sorted.text), "Participation", "at {scale}x and {w} px the sorted heading is cut while the names can still fold to their flags");
                assert_eq!(l.max_scroll_x, 0.0, "at {scale}x and {w} px the shown columns scroll while the names can still fold");
            }
        }
    }
    assert!(worded > 0, "some case words the chip");
}

#[test]
fn two_panes_sit_side_by_side_only_with_their_headings_whole_and_otherwise_stack() {
    let model = sides(true);
    for scale in [1.0f32, 1.5] {
        let kit = Kit::at(Scale::new(scale).unwrap());
        let (mut beside, mut stacked) = (false, false);
        for w in (200..=700).step_by(10).map(|w| w as f32 * scale) {
            let d = draw(&kit, &model, None, &TableState::default(), body(w, 160.0 * scale));
            let l = &d.layout;
            let [a, b] = l.panes.as_slice() else { panic!("two panes") };
            assert_eq!(l.max_scroll_x, 0.0, "at {scale}x and {w} px the columns scroll sideways");
            for head in &l.heads {
                let label = &*model.columns()[head.column].label;
                let col = l.fit.cols.iter().find(|c| c.column == head.column).unwrap();
                if col.names || model.look(head.column).kind != Kind::Who {
                    assert_eq!(glyphs(&head.text), label, "at {scale}x and {w} px a heading is cut");
                }
            }
            let titles: Vec<String> = d.scene.semantics().iter().filter(|n| n.role == Role::Label).map(|n| n.name.clone()).collect();
            if l.stacked {
                stacked = true;
                assert_eq!((a.x, b.x, a.width), (0.0, 0.0, w), "at {scale}x and {w} px stacked panes take the whole width");
                assert!(b.geo.lead >= a.geo.extent() + kit.styles.table.pane_title_height, "at {scale}x and {w} px the second pane starts below the first and its title");
                assert_eq!(l.heads.len(), l.fit.cols.len(), "at {scale}x and {w} px stacked panes share one row of headings");
                assert!(l.extent > l.viewport, "at {scale}x and {w} px the stacked panes are taller than the body, so it scrolls");
                assert!(titles.iter().any(|t| t == "Littoral Harbour Council of Vessin"), "at {scale}x and {w} px the first pane's title is drawn: {titles:?}");
                assert!(!beside, "at {scale}x and {w} px panes stack though a narrower body held them side by side");
                let mut down = TableState::default();
                down.list.scroll = widget_core::Scroll::new(1_000_000.0);
                let end = draw(&kit, &model, None, &down, body(w, 160.0 * scale));
                let titles: Vec<String> = end.scene.semantics().iter().filter(|n| n.role == Role::Label).map(|n| n.name.clone()).collect();
                assert!(titles.iter().any(|t| t == "Nationalist Spain"), "at {scale}x and {w} px scrolled to the end, the second pane's title is drawn: {titles:?}");
                assert!(end.layout.placed(&RowKey::from("ITA")).is_some(), "at {scale}x and {w} px the second pane's rows are reached by scrolling");
            } else {
                beside = true;
                assert!(b.x >= a.x + a.width, "at {scale}x and {w} px the panes sit side by side");
                assert_eq!(titles.len(), 2, "at {scale}x and {w} px both pane titles are drawn: {titles:?}");
            }
        }
        assert!(beside && stacked, "at {scale}x the panes both stack and sit side by side somewhere between 200 and 700");
        let opened = TableState { choices: std::sync::Arc::new(Choices { opened: true, ..Choices::default() }), ..TableState::default() };
        let wide = draw(&kit, &model, None, &TableState::default(), body(1600.0 * scale, 800.0 * scale)).layout;
        let open = draw(&kit, &model, None, &opened, body(1600.0 * scale, 800.0 * scale)).layout;
        assert!(!wide.stacked && open.stacked, "at {scale}x an expanded table stacks its panes even where they fit side by side, so its sides grow down a tall plate rather than holding it to their combined width");
        assert!(open.natural.width.is_some_and(|w| w * 1.5 < wide.natural.width.unwrap_or(0.0)), "and its natural width is one pane's: {:?} against {:?}", open.natural.width, wide.natural.width);
    }
}

#[test]
fn a_column_of_words_narrows_no_further_than_its_heading_while_names_can_fold() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let country = t.who("country", "Country").pinned().id();
    let level = t.text("level", "Counter-Intelligence").id();
    let more: Vec<_> = ["Operatives", "Upgrades", "Agency"].into_iter().enumerate().map(|(i, label)| t.figure(&format!("f{i}"), label, Format::Integer).id()).collect();
    t.sort(level, Direction::Descending);
    for (k, n, v) in [("MAR", "Duchy of Marrowfen", "0.05"), ("VES", "Littoral Harbour Council of Vessin", "0.02")] {
        let mut r = t.row(k).who(country, Who::named(n).art(Art::new(format!("{}{k}", widget_core::art::FLAG_PREFIX), k))).label(level, v);
        for f in &more {
            r = r.value(*f, known(3));
        }
        r.country(k);
    }
    let m = t.build().unwrap().into_model();
    for w in (240..=320).step_by(10).map(|w| w as f32) {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout;
        let head = l.heads.iter().find(|h| h.column == level.index()).unwrap();
        let said = glyphs(&head.text);
        assert!(said == "Counter-Intelligence" || said == "Counter-Intelligence".split('-').next().map(|w| format!("{w}\u{2026}")).unwrap() || said == "Counter-Intelligence\u{2026}", "at {w} px the sorted column of words lost its heading: {said:?}");
        assert_eq!(l.max_scroll_x, 0.0, "at {w} px the columns scroll sideways");
    }
}

#[test]
fn a_status_cell_keeps_its_figure_and_gives_up_words_first() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let status = t.text("status", "Completed").id();
    t.row("A").text_note(status, TextValue::Known(Text::new("Researching").unwrap()), "43.9%");
    let model = t.build().unwrap().into_model();
    let said = |w: f32| texts(draw(&kit, &model, None, &TableState::default(), body(w, 200.0)).layout.placed(&RowKey::from("A")).unwrap());
    let roomy = said(400.0);
    assert!(roomy.contains(&"Researching".to_owned()) && roomy.iter().any(|t| t.ends_with("\u{b7} 43.9%")), "with room the word and its figure both show: {roomy:?}");
    for w in [70.0, 100.0, 120.0] {
        let tight = said(w);
        assert!(tight.iter().any(|t| t.ends_with("43.9%")), "the figure stays whole at {w}: {tight:?}");
        assert!(!tight.iter().any(|t| t.ends_with('\u{2026}')), "a word is dropped whole, never cut, before the figure gives way at {w}: {tight:?}");
    }
}

#[test]
fn a_figure_column_trims_each_amount_and_compacts_every_row_together() {
    let kit = Kit::new();
    let amount = |x: f64| Value::known(Fixed::from_f64(x).unwrap());
    let build = || {
        let mut t = TableBuilder::new(1);
        let name = t.who("giver", "Giver").pinned().id();
        let balance = t.figure("balance", "Balance", Format::Amount).id();
        t.sort(balance, Direction::Descending);
        for (key, x) in [("A", 24_659.6), ("B", 16_984.14), ("C", 8_000.0), ("D", 0.0)] {
            t.row(key).who(name, Who::named("United Kingdom")).value(balance, amount(x));
        }
        t.build().unwrap().into_model()
    };
    let model = build();
    let shown = |l: &TableLayout, key: &str| texts(l.placed(&RowKey::from(key)).unwrap()).into_iter().filter(|t| t.chars().any(|c| c.is_ascii_digit())).collect::<Vec<_>>();
    let roomy = draw(&kit, &model, None, &TableState::default(), body(600.0, 300.0)).layout;
    assert_eq!([shown(&roomy, "A"), shown(&roomy, "B"), shown(&roomy, "C"), shown(&roomy, "D")], [vec!["24,659.60".to_owned()], vec!["16,984.14".to_owned()], vec!["8,000.00".to_owned()], vec!["0.00".to_owned()]], "a roomy column shows every amount at one count of decimals");
    let tip = tooltip(&model, &roomy, &TableTarget::Row(RowKey::from("A")));
    assert!(tip.is_none_or(|tip| tip.rows.iter().all(|r| r.label != "Balance")), "a large figure is shown whole, so the row's card does not repeat it");
    let cx = kit.cx();
    let at_rest = crate::fit::natural(&model, 2, Some(2), &cx);
    let name = crate::fit::natural(&model, 1, Some(2), &cx);
    let narrow = draw(&kit, &model, None, &TableState::default(), body(name + at_rest * 0.6, 300.0)).layout;
    let compact = [shown(&narrow, "A"), shown(&narrow, "B"), shown(&narrow, "C")];
    assert_eq!(compact, [vec!["24.65K".to_owned()], vec!["16.98K".to_owned()], vec!["8.00K".to_owned()]], "a column too narrow for its whole figures compacts every row at one count of decimals");

    let mut t = TableBuilder::new(1);
    let name = t.who("type", "Equipment").pinned().id();
    let held = t.figure("held", "In Divisions", Format::Integer).unit("Items").id();
    let needed = t.figure("needed", "Needed", Format::Integer).unit("Items").id();
    t.sort(held, Direction::Descending);
    for (key, h, n) in [("inf", 96_031, 96_200), ("sup", 2_073, 2_080), ("art", 2_177, 2_184), ("aa", 128, 140)] {
        t.row(key).who(name, Who::named("Support Equipment")).value(held, known(h)).value(needed, known(n));
    }
    let stock = t.build().unwrap().into_model();
    for width in [220.0, 260.0, 320.0, 600.0] {
        let l = draw(&kit, &stock, None, &TableState::default(), body(width, 300.0)).layout;
        let pair = |key: &str| shown(&l, key);
        let sup = pair("sup");
        if sup.len() == 2 {
            assert_ne!(sup[0], sup[1], "at {width} px have and need never print alike while they differ: {sup:?}");
            let decimals = |t: &str| t.split_once('.').map_or(0, |(_, f)| f.chars().take_while(char::is_ascii_digit).count());
            assert_eq!(decimals(&sup[0]), decimals(&sup[1]), "at {width} px compared columns share one form: {sup:?}");
        }
        assert!(pair("aa").iter().all(|t| !t.contains('K')), "at {width} px a figure under a thousand stays whole: {:?}", pair("aa"));
    }

    let mut t = TableBuilder::new(1);
    let name = t.who("battle", "Battle").pinned().id();
    let ic = t.pair("ic", "IC Lost", Format::Decimal1, ("Attacker", "Defender")).id();
    for (key, a, d) in [("uk", 17.0, 23.3), ("it", 370.3, 1_237.0)] {
        t.row(key).who(name, Who::named("Battle Of Tobruk")).pair(ic, amount(a), amount(d), Vec::new());
    }
    let battles = t.build().unwrap().into_model();
    let roomy = draw(&kit, &battles, None, &TableState::default(), body(600.0, 300.0)).layout;
    assert_eq!([shown(&roomy, "uk"), shown(&roomy, "it")], [vec!["17.0".to_owned(), "23.3".to_owned()], vec!["370.3".to_owned(), "1,237.0".to_owned()]], "a pair's two sides read at the column's one count of decimals (17 opposite 23.3)");

    let mut t = TableBuilder::new(1);
    let stat = t.who("stat", "Stat").pinned().id();
    let designs = [t.figure("a", "Light Tank I", Format::Amount).id(), t.figure("b", "Light Tank II", Format::Amount).id()];
    let own = Format::Number(NumberFormat::new(2));
    for (key, values) in [("speed", [4.0, 4.0]), ("cost", [0.55, 0.5])] {
        let mut row = t.row(key).who(stat, Who::named("Max Speed"));
        for (column, x) in designs.iter().zip(values) {
            row = row.figure(*column, widget_models::table::Figure::of(amount(x)).formatted(own.clone()));
        }
    }
    let sheet = t.build().unwrap().into_model();
    let roomy = draw(&kit, &sheet, None, &TableState::default(), body(600.0, 300.0)).layout;
    assert_eq!([shown(&roomy, "speed"), shown(&roomy, "cost")], [vec!["4".to_owned(), "4".to_owned()], vec!["0.55".to_owned(), "0.50".to_owned()]], "figures that carry their row's own format read as one set across the row, never by the column of other stats beside them (4.00 beside 4.0)");

    let mut t = TableBuilder::new(1);
    let name = t.who("giver", "Giver").pinned().id();
    let delivered = t.figure("delivered", "Delivered", Format::Number(NumberFormat::new(5))).id();
    t.sort(delivered, Direction::Descending);
    for (key, x) in [("A", 8_343_333.2), ("B", 99.559_02), ("C", 20.0)] {
        t.row(key).who(name, Who::named("United Kingdom")).value(delivered, amount(x));
    }
    let fuel = t.build().unwrap().into_model();
    let decimals = |text: &str| text.split_once('.').map_or(0, |(_, f)| f.chars().take_while(char::is_ascii_digit).count());
    for width in [260.0, 300.0, 340.0, 600.0] {
        let l = draw(&kit, &fuel, None, &TableState::default(), body(width, 300.0)).layout;
        let shown: Vec<String> = ["A", "B", "C"].iter().flat_map(|k| shown(&l, k)).collect();
        assert!(shown.iter().all(|t| decimals(t) <= 2), "at {width} px no figure exceeds two decimals: {shown:?}");
        if width == 600.0 {
            assert_eq!(shown, ["8,343,333.20", "99.55", "20.00"], "every figure shows the column's decimals where they fit");
        }
    }
}

#[test]
fn a_narrow_table_compacts_its_least_important_figures_before_it_hides_a_column() {
    let kit = Kit::new();
    let build = |value: i64| {
        let mut t = TableBuilder::new(1);
        let name = t.who("item", "Equipment").pinned().id();
        let cols: Vec<_> = (0..4).map(|i| t.figure(&format!("v{i}"), &format!("V{i}"), Format::Integer).priority(i + 1).id()).collect();
        t.sort(cols[0], Direction::Descending);
        let mut r = t.row("A").who(name, Who::named("Light Tank"));
        for c in &cols {
            r = r.value(*c, known(value));
        }
        t.build().unwrap().into_model()
    };
    let large = build(9_999_999);
    let cx = kit.cx();
    let at_rest: f32 = (1..large.columns().len()).map(|c| crate::fit::natural(&large, c, Some(2), &cx)).sum();
    let crowded = draw(&kit, &large, None, &TableState::default(), body(at_rest * 0.9, 200.0));
    assert!(crowded.layout.fit.hidden.is_empty(), "compact figures make room before any column gives way: {:?}", crowded.layout.fit.hidden);
    let said = texts(crowded.layout.placed(&RowKey::from("A")).unwrap());
    assert!(said.contains(&"9.99M".to_owned()), "the least important figures turn compact: {said:?}");
    assert!(said.contains(&"9,999,999".to_owned()), "the sorted figure stays exact while the others make room: {said:?}");
    let tip = tooltip(&large, &crowded.layout, &TableTarget::Row(RowKey::from("A"))).unwrap();
    let compacted = crowded.layout.placed(&RowKey::from("A")).unwrap().cells().filter(|c| c.printed == "9.99M").count();
    let listed: Vec<&str> = tip.rows.iter().map(|r| r.label.as_str()).filter(|l| l.starts_with('V')).collect();
    assert!(listed.len() == compacted && compacted > 0, "the hover lists only the figures its row compacts: {listed:?}");
    assert!(tip.rows.iter().filter(|r| r.label.starts_with('V')).all(|r| matches!(&r.value, TipValue::Figure(f) if f == "9,999,999")), "the hover gives a compacted or folded figure in full, never in the row's short form: {:?}", tip.rows);
    assert!(!listed.contains(&"V0"), "the hover never lists a figure the row shows whole: {listed:?}");
    let mut t = TableBuilder::new(1);
    let name = t.who("item", "Equipment").pinned().id();
    let cols: Vec<_> = (0..4).map(|i| t.figure(&format!("v{i}"), &format!("V{i}"), Format::Integer).priority(i + 1).id()).collect();
    t.sort(cols[0], Direction::Descending);
    for i in 0..40 {
        let mut r = t.row(&format!("r{i}")).who(name, Who::named("Light Tank")).value(cols[0], known(1_000 - i));
        for c in &cols[1..] {
            r = r.value(*c, known(if i < 30 { 1 } else { 9_999_999 }));
        }
    }
    let long = t.build().unwrap().into_model();
    let widths = |l: &TableLayout| l.fit.cols.iter().map(|c| (c.column, c.x, c.width)).collect::<Vec<_>>();
    let top = draw(&kit, &long, None, &TableState::default(), body(at_rest * 0.9, 200.0)).layout;
    assert!(top.fit.cols.iter().any(|c| c.compact), "the long table compacts too");
    let mut bottom = TableState::default();
    bottom.list.scroll = widget_core::Scroll::new(1_000_000.0);
    let bottom = draw(&kit, &long, None, &bottom, body(at_rest * 0.9, 200.0)).layout;
    assert!(bottom.scroll > 0.0);
    assert_eq!(widths(&top), widths(&bottom), "compact figures far down the table give the column its room before they scroll into view");

    let tight = draw(&kit, &large, None, &TableState::default(), body(at_rest * 0.45, 200.0));
    assert!(!tight.layout.fit.hidden.is_empty(), "when compact figures are not enough, a column gives way");
    let said = texts(tight.layout.placed(&RowKey::from("A")).unwrap());
    assert!(!said.contains(&"9,999,999".to_owned()), "and a table narrow enough to hide a column keeps its figures compact: {said:?}");

    let mut t = TableBuilder::new(1);
    let giver = t.who("giver", "Giver").pinned().id();
    let delivered = t.figure("delivered", "Delivered", Format::Integer).id();
    let notes: Vec<_> = (0..3).map(|i| t.text(&format!("n{i}"), &format!("Note {i}")).id()).collect();
    t.sort(delivered, Direction::Descending);
    let mut r = t.row("A").who(giver, Who::named("United States")).value(delivered, known(8_343_333));
    for n in &notes {
        r = r.label(*n, "A long note that takes its room");
    }
    let agreements = t.build().unwrap().into_model();
    let narrow = draw(&kit, &agreements, None, &TableState::default(), body(340.0, 200.0));
    let said = texts(narrow.layout.placed(&RowKey::from("A")).unwrap());
    assert!(!narrow.layout.fit.hidden.is_empty() && said.contains(&"8,343,333".to_owned()), "once columns give way and leave the figure its room, it prints whole again: {said:?}");
}

#[test]
fn column_widths_do_not_move_while_values_change() {
    let kit = Kit::new();
    let a = five();
    let b = scoreboard(11, &[("GER", "German Reich", known(9_999_999), known(1)), ("USA", "United States", known(1), known(1))]);
    let la = draw(&kit, &a, None, &TableState::default(), body(700.0, 400.0)).layout;
    let lb = draw(&kit, &b, None, &TableState::default(), body(700.0, 400.0)).layout;
    let w = |l: &TableLayout| l.fit.cols.iter().map(|c| (c.column, c.x, c.width)).collect::<Vec<_>>();
    assert_eq!(w(&la), w(&lb));
}

fn tree() -> TableModel {
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Template").id();
    let n = t.figure("n", "Divisions", Format::Integer).id();
    t.sort(n, Direction::Descending);
    t.row("inf").label(name, "Infantry").value(n, known(40));
    t.row("inf/a").label(name, "Infantry 1936").value(n, known(30)).parent("inf");
    t.row("inf/b").label(name, "Infantry 1939").value(n, known(10)).parent("inf");
    t.row("arm").label(name, "Armour").value(n, known(12)).open();
    t.row("arm/a").label(name, "Panzer").value(n, known(12)).parent("arm");
    t.row("mar").label(name, "Marines").value(n, known(3));
    t.build().unwrap().into_model()
}

#[test]
fn a_tree_aligns_its_rows_indents_children_past_their_parents_name_and_counts_what_its_groups_hold() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("d", "Division").id();
    let training = t.figure("t", "Training", Format::Integer).id();
    let men = t.figure("m", "Manpower", Format::Integer).id();
    let na = || Value::NotApplicable(reason("A group trains nothing itself"));
    t.row("order").who(who, Who::named("Copy of División").art(Art::new("unit:inf", "I"))).value(training, na()).value(men, known(17_200)).open();
    for k in ["order/a", "order/b"] {
        t.row(k).who(who, Who::named(k)).value(training, known(1)).value(men, known(8_600)).parent("order");
    }
    t.row("old").who(who, Who::named("Obsolete")).value(training, na()).value(men, na()).open();
    for k in ["old/a", "old/b"] {
        t.row(k).who(who, Who::named(k)).value(training, known(1)).value(men, known(1)).parent("old");
    }
    t.row("lone").who(who, Who::named("Lone")).value(training, known(1)).value(men, known(1));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let start = |k: &str| marks_of(placed_row(&d, k), who.index()).into_iter().filter_map(|m| match m {
        Mark::Text { origin, .. } => Some(origin.x),
        Mark::Art { rect, .. } => Some(rect.x0),
        _ => None,
    }).fold(f32::MAX, f32::min);
    let name = |k: &str| marks_of(placed_row(&d, k), who.index()).into_iter().find_map(|m| if let Mark::Text { origin, .. } = m { Some(origin.x) } else { None }).unwrap();
    assert!(!texts(placed_row(&d, "old")).iter().any(|t| t == "None"), "a group heading draws no cell that does not apply to it: {:?}", texts(placed_row(&d, "old")));
    assert_eq!(start("lone"), start("order"), "a row with no children keeps the chevron's slot, so it lines up with its expandable siblings");
    assert!(name("order/a") > name("order"), "a child starts right of its parent's name, past the parent's picture: {} vs {}", name("order/a"), name("order"));
    assert_eq!(name("old/a") - name("old"), name("order/a") - name("order"), "by the same step under every parent");
    let foot = TableFamily::foot(&m, &TableState::default(), &kit.cx()).scope.unwrap().text();
    assert!(foot.starts_with("4 Rows"), "the foot counts the order, the two rows the Obsolete heading holds and the lone row, not the heading: {foot}");
}

#[test]
fn opening_a_tree_row_keeps_the_columns_it_was_fitted_with() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Contract").id();
    let cols: Vec<_> = (0..4).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).priority(i as u16 + 1).id()).collect();
    for (key, label, parent) in [("p", "Steel", None), ("p/a", "A delivery request with a much longer name", Some("p")), ("q", "Oil", None)] {
        let mut r = t.row(key).label(name, label);
        for c in &cols {
            r = r.value(*c, known(12_345));
        }
        if let Some(parent) = parent {
            r.parent(parent);
        }
    }
    let m = t.build().unwrap().into_model();
    let open = TableState { open: std::sync::Arc::new([(RowKey::from("p"), true)].into_iter().collect()), ..TableState::default() };
    for w in [260.0, 340.0, 420.0] {
        let fitted = |state: &TableState| {
            let d = draw(&kit, &m, None, state, body(w, 300.0));
            (d.layout.fit.cols.iter().map(|c| (c.column, c.width)).collect::<Vec<_>>(), d.layout.fit.hidden.clone())
        };
        assert_eq!(fitted(&TableState::default()), fitted(&open), "at {w} px opening a row leaves every column where it was");
    }
}

#[test]
fn a_tree_column_keeps_room_for_each_level_of_the_rows_it_is_fitted_with() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Template").pinned().id();
    let n = t.figure("n", "Divisions", Format::Integer).id();
    t.sort(n, Direction::Descending);
    t.row("a").label(name, "Mountaineers").value(n, known(3));
    t.row("a/b").label(name, "Mountaineers").value(n, known(2)).parent("a");
    t.row("a/b/c").label(name, "Mountaineers").value(n, known(1)).parent("a/b");
    let m = t.build().unwrap().into_model();
    let width = |placed: &[usize]| crate::fit::fit(&m, (1.0, (0.0, 0.0)), Some(2), (placed, placed), (&crate::choices::Choices::default(), &crate::fit::Held::new()), &cx).cols.iter().find(|c| c.column == 1).unwrap().width;
    let lane = cx.styles.table.tree_indent;
    assert_eq!(width(&[0, 1, 2]) - width(&[0]), lane + lane, "each level among the rows fitted holds a lane, and levels outside them hold none");
}

#[test]
fn tree_rows_follow_their_parent_open_by_toggle_and_keep_product_order() {
    let kit = Kit::new();
    let m = tree();
    let state = TableState::default();
    assert_eq!(sorted_names(&m, &state), ["inf", "arm", "arm/a", "mar"]);
    let d = draw(&kit, &m, None, &state, body(600.0, 400.0));
    let arm = d.layout.placed(&RowKey::from("arm/a")).unwrap();
    assert_eq!(arm.level, 2);
    let cx = kit.cx();
    let toggle = TableTarget::Toggle(RowKey::from("inf"));
    let press = Input::Press { at: Point::new(1.0, 1.0), over: Some(widget_core::Hit { target: toggle.clone(), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary };
    let (s, _) = TableFamily::reduce(&m, &d.layout, &state, &press, &cx);
    let (s, _) = TableFamily::reduce(&m, &d.layout, &s, &Input::Release { at: Point::new(1.0, 1.0), over: Some(widget_core::Hit { target: toggle, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
    assert_eq!(sorted_names(&m, &s), ["inf", "inf/a", "inf/b", "arm", "arm/a", "mar"]);
    let d2 = draw(&kit, &m, None, &s, body(600.0, 400.0));
    let nodes = d2.scene.semantics();
    let inf = nodes.iter().find(|n| n.role == Role::Row && n.name.contains("Infantry") && !n.name.contains('1')).unwrap();
    assert!(inf.value.as_ref().unwrap().spoken.contains("expanded"));
    let child = nodes.iter().find(|n| n.role == Role::Row && n.name.contains("Infantry 1936")).unwrap();
    assert!(child.value.as_ref().unwrap().spoken.contains("level 2"));
    let table = nodes.iter().find(|n| n.role == Role::Table).unwrap();
    assert_eq!(table.grid, Some(scene_marks::Grid::Table { rows: 6, columns: 2, tree: true }), "an expandable table is a tree grid that counts every row");
    assert_eq!(inf.grid, Some(scene_marks::Grid::Row { index: 0, level: Some(1), expanded: Some(true) }), "an open parent says its level and that it is expanded");
    assert_eq!(child.grid, Some(scene_marks::Grid::Row { index: 1, level: Some(2), expanded: None }), "a leaf child says its level and has no expanded state");
    let marines = nodes.iter().find(|n| n.role == Role::Row && n.name.contains("Marines")).unwrap();
    assert_eq!(marines.grid, Some(scene_marks::Grid::Row { index: 5, level: None, expanded: None }), "a row outside the tree is a plain row with its position");
    let mut s = s;
    s.list.focus = Some(TableTarget::Row(RowKey::from("inf/a")));
    let (s, _) = TableFamily::reduce(&m, &d2.layout, &s, &Input::Key { nav: Nav::Left, mods: Mods::default(), time_ms: 0 }, &cx);
    assert_eq!(s.list.focus, Some(TableTarget::Row(RowKey::from("inf"))), "left on a child focuses its parent");
    let (s, _) = TableFamily::reduce(&m, &d2.layout, &s, &Input::Key { nav: Nav::Left, mods: Mods::default(), time_ms: 0 }, &cx);
    assert_eq!(sorted_names(&m, &s), ["inf", "arm", "arm/a", "mar"], "left on an open parent closes it");
}

#[test]
fn groups_order_by_their_declared_order_then_label_with_a_header_line_each() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").id();
    let score = t.figure("s", "Score", Format::Integer).id();
    t.sort(score, Direction::Descending);
    let axis = t.group("axis", TextValue::Known(Text::new("Axis").unwrap()), 1);
    let allies = t.group("allies", TextValue::Known(Text::new("Allies").unwrap()), 0);
    t.row("GER").who(name, Who::named("German Reich")).value(score, known(10)).group(axis);
    t.row("ITA").who(name, Who::named("Italy")).value(score, known(20)).group(axis);
    t.row("ENG").who(name, Who::named("United Kingdom")).value(score, known(5)).group(allies);
    t.row("SWE").who(name, Who::named("Sweden")).value(score, known(50));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(600.0, 400.0));
    let order: Vec<LineId> = d.layout.placed.iter().map(|p| p.id.clone()).collect();
    let group = |g: Option<&str>| LineId::Group { pane: 0, group: g.map(Into::into) };
    let row = |k: &str| LineId::Row(RowKey::from(k));
    assert_eq!(order, [group(Some("allies")), row("ENG"), group(Some("axis")), row("ITA"), row("GER"), group(None), row("SWE")]);
    assert_eq!(d.layout.placed[2].name, "Axis, 2 rows", "the group head says its label and counts its members");
}

#[test]
fn a_reading_that_does_not_apply_says_its_columns_word_and_a_column_holding_nothing_is_hidden_or_folded_into_the_foot() {
    let kit = Kit::new();
    let unheld = "This recording does not hold division designer stats";
    let mut t = TableBuilder::new(1);
    let name = t.who("name", "Deal").pinned().id();
    let terms = t.figure("terms", "Terms", Format::Integer).inapplicable("No Terms").id();
    let cooldown = t.figure("cooldown", "Cooldown", Format::Integer).id();
    let stats = t.figure("soft", "Soft Attack", Format::Integer).id();
    let width = t.figure("width", "Width", Format::Integer).id();
    let target = t.figure("target", "Target", Format::Integer).inapplicable("").id();
    let logo = t.mark("logo", "Company").id();
    let rank = t.mark("rank", "Priority").inapplicable("Default").id();
    t.row("all").who(name, Who::named("Every Deal")).value(terms, Value::NotApplicable(reason("A group has no terms"))).value(cooldown, Value::NotApplicable(reason("A group has no cooldown"))).value(stats, Value::NotApplicable(reason("A group has no stats"))).value(width, Value::NotApplicable(reason("A group has no width"))).value(target, Value::NotApplicable(reason("No target"))).branch();
    for (key, deal, term) in [("a", "White Peace", Value::NotApplicable(reason("A white peace has no terms"))), ("b", "Conference", known(3))] {
        let r = t.row(key).who(name, Who::named(deal)).value(terms, term).value(cooldown, Value::NotApplicable(reason("Not on cooldown"))).value(stats, Value::NotRecorded(reason(unheld))).value(width, known(5)).value(target, Value::NotApplicable(reason("No target"))).blank(rank).parent("all");
        if key == "a" { r.mark(logo, MarkCell::Art(Art::new("logo:a", "A"))) } else { r.blank(logo) };
    }
    t.row("sum").who(name, Who::named("Every Deal Summed")).value(terms, Value::NotApplicable(reason("A summary has no terms"))).value(cooldown, Value::NotApplicable(reason("A summary has no cooldown"))).value(stats, Value::NotRecorded(reason(unheld))).value(width, known(7)).value(target, Value::NotApplicable(reason("No target"))).blank(logo).blank(rank).total();
    t.row("a1").who(name, Who::named("Ceded State")).value(terms, known(1)).value(cooldown, Value::NotApplicable(reason("Not on cooldown"))).value(stats, Value::NotRecorded(reason(unheld))).value(width, known(2)).value(target, Value::NotApplicable(reason("No target"))).blank(logo).blank(rank).parent("a");
    let m = t.build().unwrap().into_model();
    let state = TableState { open: std::sync::Arc::new([(RowKey::from("all"), true)].into_iter().collect()), ..TableState::default() };
    let d = draw(&kit, &m, None, &state, body(700.0, 300.0));
    let column = |label: &str| m.columns().iter().position(|c| &*c.label == label).unwrap();
    let white = d.layout.placed(&RowKey::from("a")).unwrap();
    let cell = cell_of(white, column("Terms"));
    assert_eq!((cell.printed.as_str(), cell.spoken.as_str()), ("", ""), "a reading that does not apply is blank, never an app word, on a parent row that holds readings of its own too");
    assert!(d.layout.placed.iter().flat_map(texts).all(|t| t != "\u{2014}"), "and no cell draws the dash of a reading not recorded");
    let tip = tooltip(&m, &d.layout, &TableTarget::Cell(RowKey::from("a"), std::sync::Arc::from("terms"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Terms" && matches!(&r.value, TipValue::NotApplicable)) && tip.rows.iter().all(|r| !r.value.printed().0.contains("white peace")), "its hover says the column's word, never the reason: {tip:?}");
    let conference = d.layout.placed(&RowKey::from("b")).unwrap();
    assert_eq!(cell_of(conference, column("Company")).spoken, "", "a mark column's cell with no mark is blank");
    assert_eq!(cell_of(conference, column("Priority")).spoken, "Default", "and a mark column that names its word says it, and is not hidden though no row has a mark");
    let group = d.layout.placed(&RowKey::from("all")).unwrap();
    assert!(texts(group).iter().all(|t| t != "No Terms" && t != "\u{2014}"), "a group heading draws no cell that does not apply to it: {:?}", texts(group));
    let summed = d.layout.placed(&RowKey::from("sum")).unwrap();
    assert!(texts(summed).iter().all(|t| t != "No Terms" && t != "None"), "a total row, the table's own heading, draws no cell that does not apply to it either: {:?}", texts(summed));
    let laid: Vec<usize> = d.layout.fit.cols.iter().map(|c| c.column).collect();
    assert!(!laid.contains(&column("Cooldown")) && d.layout.fit.idle.contains(&column("Cooldown")), "a column nothing applies to leaves quietly: {laid:?}");
    assert!(d.layout.more.is_none() && d.layout.fit.hidden.is_empty(), "and no +N counts it as waiting for room");
    let chooser = crate::menu_laid(&m, &state, Some(&d.layout));
    assert!(chooser.columns.iter().all(|c| !c.cramped), "and is not hidden for want of room");
    assert!(chooser.columns.iter().any(|c| &*c.label == "Soft Attack" && c.unrecorded), "Widget Settings says once that a column holding nothing is not recorded");
    assert!(!laid.contains(&column("Soft Attack")) && !d.layout.fit.hidden.contains(&column("Soft Attack")), "a column the recording holds for no row is not drawn as dashes");
    let foot = TableFamily::foot(&m, &state, &kit.cx()).scope.unwrap();
    assert!(!foot.text().contains("Not Recorded") && !foot.text().contains(unheld), "the foot never says a column is missing: {foot:?}");
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("b"))).expect("a row with hidden columns has a card");
    assert!(!tip.rows.iter().any(|r| r.label == "Soft Attack"), "a row's hover leaves a folded column to Widget Settings, which already says it: {:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Cooldown" && matches!(&r.value, TipValue::NotApplicable) && !r.value.printed().0.contains(" is ")), "and a hidden column's that does not apply: {:?}", tip.rows);
    assert!(!tip.rows.iter().any(|r| r.label == "Target"), "a column whose word for not applying is empty says nothing on hover either, folded or not: {:?}", tip.rows);
    let reading = TableFamily::drawn(&m, &d.layout);
    let said = |fact: &str| reading.iter().find(|x| &*x.subject == "b" && x.fact == fact).map(|x| x.shown);
    assert_eq!((said("soft"), said("cooldown")), (Some(widget_core::Shown::Missing), Some(widget_core::Shown::Withheld)), "and the host's reading still reports each cell in its state");
}

#[test]
fn a_log_shows_newest_first_suppresses_repeated_dates_and_interleaves_recording_gaps() {
    let kit = Kit::new();
    let day = cells::hours_per_day();
    let base = 60_759_360;
    let events = [("e1", base, "GER", "War declared", false), ("e2", base + 2, "ITA", "Joins", false), ("e3", base + day * 3, "FRA", "Falls", false), ("e4", base + day * 3 + 1, "GER", "Live", true)];
    let mut m = event_feed(base + day * 4, &events);
    let mut spec = m.spec().clone();
    spec.gaps = vec![model::Gap { first: base + day, last: base + day + 5, kind: widget_core::model::Darkness::Gap, reason: reason("Collector stopped") }].into();
    m.spec.0 = spec;
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 600.0));
    let order: Vec<LineId> = d.layout.placed.iter().map(|p| p.id.clone()).collect();
    let row = |k: &str| LineId::Row(RowKey::from(k));
    assert_eq!(order, [row("e4"), row("e3"), LineId::Gap { pane: 0, first: base + day }, row("e2"), row("e1")]);
    let date = |k: &str| d.layout.placed(&RowKey::from(k)).unwrap().cells().find(|c| c.column == 1).cloned().unwrap();
    let reading = TableFamily::drawn(&m, &d.layout);
    let drew_date = |k: &str| reading.iter().any(|x| &*x.subject == k && x.fact == "date");
    assert!(drew_date("e2") && drew_date("e1"), "a repeated day is printed again, in quieter ink, so no date cell is blank");
    assert_eq!(date("e1").printed, widget_core::date::format_day(base), "the cell prints the day");
    assert_eq!(date("e1").spoken, widget_core::date::format_date_time(base), "and speaks the day and hour");
    let gap = &d.layout.placed[2];
    assert!(gap.name.starts_with(&format!("{} \u{b7} ", widget_core::body::STATE_NOT_RECORDED)) && !gap.name.contains("Collector stopped"), "a genuine gap says Not Recorded and its span, never why: {}", gap.name);
    let tip = tooltip(&m, &d.layout, &TableTarget::Gap { pane: 0, first: base + day }).unwrap();
    assert_eq!(tip.title.as_str(), widget_core::body::STATE_NOT_RECORDED);
    let e4 = d.layout.placed(&RowKey::from("e4")).unwrap();
    assert!(e4.height > d.layout.panes[0].geo.base, "the live block ends with a gap");

    let mut b = TableBuilder::log(base + day * 4, None);
    b.gap(base + day * 2, base + day * 2, widget_core::model::Darkness::Blind, reason("Division events were read in part at this hour"));
    b.gap(base + day * 3, base + day * 3, widget_core::model::Darkness::Load, reason("A save was loaded"));
    assert!(b.build().unwrap().spec().gaps.is_empty(), "an hour read in part and a save load are no gap and draw no marker");
}

#[test]
fn a_bounded_log_tail_appends_and_changes_state_with_a_small_delta() {
    let base = 60_759_360;
    let mk = |n: usize, changed: bool| {
        let events: Vec<(String, i32, &str, String, bool)> = (0..n).map(|i| (format!("e{i}"), base + i as i32, "GER", if changed && i == 3 { "Ended".to_owned() } else { format!("Event {i}") }, false)).collect();
        let refs: Vec<(&str, i32, &str, &str, bool)> = events.iter().map(|(k, h, t, e, l)| (k.as_str(), *h, *t, e.as_str(), *l)).collect();
        event_feed(base + n as i32, &refs)
    };
    let a = mk(40, false);
    let b = mk(41, true);
    let d = a.diff(&b);
    let bytes = d.to_bytes();
    assert!(bytes.len() < 400, "{} bytes", bytes.len());
    let mut c = a;
    c.change(&TableModelDelta::from_bytes(&bytes).unwrap()).unwrap();
    assert_eq!(c, b);
}

#[test]
fn panes_lay_out_side_by_side_with_their_own_totals_and_titles() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").id();
    let score = t.figure("s", "Contribution", Format::Integer).bars().id();
    t.sort(score, Direction::Descending);
    let left = t.pane("allies", TextValue::Known(Text::new("Allies").unwrap()), None);
    let right = t.pane("axis", TextValue::Known(Text::new("Axis").unwrap()), Some(Art::new("flag:GER", "GER")));
    t.row("ENG").who(name, Who::named("United Kingdom")).value(score, known(5)).pane(left);
    t.row("FRA").who(name, Who::named("France")).value(score, known(9)).pane(left);
    t.row("ally-total").who(name, Who::named("Allies")).value(score, known(14)).pane(left).total();
    t.row("GER").who(name, Who::named("German Reich")).value(score, known(12)).pane(right);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(800.0, 400.0));
    assert_eq!(d.layout.panes.len(), 2);
    assert!(d.layout.panes[1].x > d.layout.panes[0].x + d.layout.panes[0].width);
    let in_left: Vec<&str> = d.layout.placed.iter().filter(|p| p.pane == 0).map(|p| p.key.as_str()).collect();
    assert_eq!(in_left, ["ally-total", "FRA", "ENG"]);
    let total = d.layout.placed(&RowKey::from("ally-total")).unwrap();
    assert_eq!(total.rank, 0);
    assert!(d.scene.semantics().iter().any(|n| n.role == Role::Label && n.name == "Axis"));
}

#[test]
fn flags_and_art_ask_for_themselves_and_draw_the_named_placeholder() {
    let kit = Kit::new();
    let m = five();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    assert!(d.picture.wants.art.iter().any(|(a, _)| &**a == "flag:GER"));
}

#[test]
fn hit_testing_returns_the_cell_and_the_header_under_the_point() {
    let kit = Kit::new();
    let m = five();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let p = &d.layout.placed[0];
    let col = d.layout.fit.cols.iter().find(|c| c.column == 2).unwrap();
    let at = Point::new(col.x + f32::midpoint(col.width, 0.0), d.layout.rows_top + p.top + f32::midpoint(p.height, 0.0));
    assert_eq!(d.scene.hit(at).and_then(|k| d.picture.target(k)), Some(Target::Body(TableTarget::Cell(p.key.clone(), "factories".into()))));
    let h = d.layout.head.unwrap();
    let at = Point::new(col.x + f32::midpoint(col.width, 0.0), f32::midpoint(h.y0, h.y1));
    assert_eq!(d.scene.hit(at).and_then(|k| d.picture.target(k)), Some(Target::Body(TableTarget::Head("factories".into()))));
}

#[test]
fn a_rows_click_opens_its_details_its_chevron_its_children_and_its_plus_compares() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Template").id();
    let width = t.figure("width", "Width", Format::Integer).id();
    t.row("a").label(name, "Infantry Division").value(width, known(20)).detail("template", "Division Designer", "a").collect("compare", "templates").branch();
    t.row("a1").label(name, "Older Infantry Division").value(width, known(18)).parent("a");
    let m = t.build().unwrap().into_model();
    let state = TableState::default();
    let d = draw(&kit, &m, None, &state, body(600.0, 300.0));
    let p = d.layout.placed(&RowKey::from("a")).unwrap();
    let on_screen = |r: Rect| Point::new(r.centre().x, d.layout.rows_top + p.top - d.layout.scroll + r.centre().y);
    let click = |r: Rect| {
        let at = on_screen(r);
        let target = match d.scene.hit(at).and_then(|k| d.picture.target(k)) {
            Some(Target::Body(t)) => t,
            other => panic!("no table target under {at:?}: {other:?}"),
        };
        let hit = || Some(widget_core::Hit { target: target.clone(), rect: Rect::default(), local: Point::default() });
        let (s, _) = TableFamily::reduce(&m, &d.layout, &state, &Input::Press { at, over: hit(), button: Button::Primary }, &cx);
        let (s, intents) = TableFamily::reduce(&m, &d.layout, &s, &Input::Release { at, over: hit(), button: Button::Primary }, &cx);
        (s, intents)
    };
    let area = |target: TableTarget| p.areas.iter().find(|(t, _)| *t == target).map(|(_, r)| *r);
    let band = area(TableTarget::Row(RowKey::from("a"))).expect("the row is a target");
    let (s, intents) = click(Rect::new(band.x1 - 12.0, band.y0, band.x1 - 4.0, band.y1));
    assert_eq!(intents, vec![Intent::OpenDetail(widget_core::family::Open::new("template", "a"))], "a click on the row opens its details, never its children");
    assert!(s.open.is_empty(), "and leaves the children as they were");
    let toggle = |input: fn(Point, Option<widget_core::Hit<TableTarget>>) -> Input<TableTarget>, s: &TableState| {
        let hit = Some(widget_core::Hit { target: TableTarget::Toggle(RowKey::from("a")), rect: Rect::default(), local: Point::default() });
        TableFamily::reduce(&m, &d.layout, s, &input(Point::new(1.0, 1.0), hit), &cx)
    };
    let (s, _) = toggle(|at, over| Input::Press { at, over, button: Button::Primary }, &state);
    let (s, intents) = toggle(|at, over| Input::Release { at, over, button: Button::Primary }, &s);
    assert!(intents.is_empty() && !s.open.is_empty(), "the chevron opens or closes the children and opens nothing else");
    let (rect, _) = p.collect.expect("the row offers to compare");
    let (s, intents) = click(rect);
    assert_eq!(intents, vec![Intent::Collect { into: "compare".into(), option: "templates".into(), key: "a".into() }], "the plus adds the row to the comparison, never opens the designer");
    assert!(s.open.is_empty());
}

#[test]
fn the_mirror_is_a_real_table_with_headers_rows_and_cells_that_speak_their_hour() {
    let kit = Kit::new();
    let m = five();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let nodes = d.scene.semantics();
    assert_eq!(nodes.iter().filter(|n| n.role == Role::Table).count(), 1);
    let heads: Vec<&str> = nodes.iter().filter(|n| n.role == Role::ColumnHeader).map(|n| n.name.as_str()).collect();
    assert_eq!(heads, ["Country", "Factories", "Divisions"]);
    let sorted = nodes.iter().find(|n| n.role == Role::ColumnHeader && n.name == "Factories").unwrap();
    assert_eq!(sorted.value.as_ref().unwrap().spoken, "sorted descending");
    let table = nodes.iter().find(|n| n.role == Role::Table).unwrap();
    assert!(table.value.is_none(), "Tibet's unread factories withhold the ranks without a sentence about it");
    let ger = nodes.iter().find(|n| n.role == Role::Row && n.name == "German Reich").unwrap();
    assert_eq!(ger.value.as_ref().unwrap().spoken, "");
    let cells: Vec<_> = nodes.iter().filter(|n| n.role == Role::Cell && n.bounds.y0 >= ger.bounds.y0 - 1e-3 && n.bounds.y1 <= ger.bounds.y1 + 1e-3).collect();
    assert_eq!(cells.len(), 3);
    assert!(cells.iter().all(|c| c.hour == Some(10)));
    assert!(cells.iter().any(|c| c.value.as_ref().unwrap().printed == "293"));
}

#[test]
fn a_table_foot_never_says_a_figure_is_partial_or_missing() {
    let kit = Kit::new();
    let gaps = "Losses in hours the recording missed are not counted";
    let bound = |v: i64| Value::partial(Fixed::integer(i128::from(v)), reason(gaps), Bound::AtLeast);
    let unread = "This country's losses were not recorded at this hour";
    let dash = || Value::NotRecorded(reason(unread));
    for (sov, ger) in [(known(1), known(2)), (known(1), bound(2)), (known(1), dash()), (dash(), dash()), (bound(1), dash())] {
        let mut m = scoreboard(1, &[("SOV", "Soviet Union", known(30), sov), ("GER", "German Reich", known(20), ger)]);
        m.spec.0.top = None;
        let d = draw(&kit, &m, None, &TableState::default(), body(500.0, 300.0));
        let foot = TableFamily::in_view(&m, &TableState::default(), &d.layout).unwrap_or_else(|| TableFamily::foot(&m, &TableState::default(), &kit.cx()));
        let said = foot.scope.map(|s| s.text()).unwrap_or_default();
        assert!(!said.contains("Not Recorded") && !said.contains(gaps) && !said.contains(unread), "{said}");
    }
}

#[test]
fn the_tooltip_and_the_mirror_share_one_date_presenter() {
    let kit = Kit::new();
    let base = 60_759_360;
    let m = event_feed(base + 5, &[("e1", base + 3, "GER", "War", false)]);
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let mut t = TableBuilder::log(base + 5, Some(256));
    let event = t.text("event", "Event").width(Width::Wide).id();
    t.row("e1").label(event, "War");
    t.feed(crate::model::Feed::Day);
    let feed = t.build().unwrap().into_model();
    let wide = draw(&kit, &feed, None, &TableState::default(), body(3000.0, 300.0));
    assert_eq!(wide.layout.natural.width, Some(kit.styles.card.row_max_width), "a feed's width is its reading width, so a frame far wider centres it with its header");
    let p = d.layout.placed(&RowKey::from("e1")).unwrap();
    let printed = p.cells().find(|c| c.column == 1).unwrap().spoken.clone();
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("e1"))).expect("a log row's card gives the hour its date stands for");
    assert_eq!(tip.hour, Some(base + 3), "a log row's tooltip names its own hour");
    assert!(widget_core::date::format_date_time(base + 3).starts_with(&printed), "the card's heading and the row print the day alike: {printed}");
    assert!(tip.rows.iter().all(|r| r.value != TipValue::Figure(printed.clone())), "the date the row shows whole is not repeated: {:?}", tip.rows);
}

#[test]
fn a_feed_row_that_opens_shows_the_cue_and_every_rows_hour_keeps_one_edge() {
    let kit = Kit::new();
    let base = 60_759_360;
    let mut t = TableBuilder::log(base + 5, Some(256));
    let event = t.text("event", "Event").width(Width::Wide).id();
    t.row("open").label(event, "War").hour(base + 3).detail("event", "Event", "open");
    t.row("plain").label(event, "Peace").hour(base + 2);
    t.feed(crate::model::Feed::Day);
    let feed = t.build().unwrap().into_model();
    let d = draw(&kit, &feed, None, &TableState::default(), body(kit.styles.card.row_max_width, 300.0));
    let texts_of = |key: &str| d.layout.placed(&RowKey::from(key)).unwrap().all_marks().filter_map(|(_, m)| if let Mark::Text { origin, text, .. } = m { Some((glyphs(text), origin.x + text.width)) } else { None }).collect::<Vec<_>>();
    let cued = |key: &str| texts_of(key).iter().any(|(t, _)| t == widget_core::paint::DRILL_CUE);
    assert_eq!((cued("open"), cued("plain")), (true, false), "only the row whose click opens its event shows the cue");
    let edge = |key: &str| texts_of(key).iter().filter(|(t, _)| t != widget_core::paint::DRILL_CUE).map(|(_, x)| *x).fold(f32::MIN, f32::max);
    assert!((edge("open") - edge("plain")).abs() < 0.5, "both rows' hours end at one edge, the cue's slot kept on every row: {} against {}", edge("open"), edge("plain"));
}

#[test]
fn a_narrow_table_shows_a_countrys_name_whole_or_its_flag_alone_and_keeps_its_figures_in_view() {
    let kit = Kit::new();
    let names = ["Federation of Northern Coastal Provinces", "Grand Duchy of the Western Marches", "Kingdom of the Upper Valleys"];
    let rows = [("SOV", names[0], known(30_000_000), known(1)), ("GER", names[1], known(20_000_000), known(2)), ("YUG", names[2], known(10_000_000), known(3))];
    let m = scoreboard(1, &rows);
    let unplaced: Vec<String> = (0..20).map(|i| format!("R{i:02}")).collect();
    let mut every = rows.to_vec();
    every.extend(unplaced.iter().map(|tag| (tag.as_str(), "Reichskommissariatsverwaltungsgebiet Ost", known(1), known(1))));
    let topped = scoreboard(1, &every);
    let top = TableState { top: Some(3), ..TableState::default() };
    let (mut alone, mut flags) = (0, 0);
    for w in [420.0, 300.0, 240.0, 200.0] {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 220.0));
        let country = d.layout.fit.cols.iter().find(|c| c.column == 1).unwrap();
        let factories = d.layout.fit.cols.iter().find(|c| c.column == 2).unwrap();
        assert!(factories.x + factories.width <= w + 0.5, "at {w} px the sorted figures run past the edge ({} + {}) while the names keep their room", factories.x, factories.width);
        flags += usize::from(!country.names);
        for p in &d.layout.placed {
            let named: Vec<String> = texts(p).into_iter().filter(|t| t.chars().any(char::is_lowercase)).collect();
            if !country.names {
                assert!(named.is_empty(), "at {w} px a flag-only row still draws a name: {named:?}");
                continue;
            }
            alone += usize::from(named.is_empty());
            for t in named {
                assert!(names.iter().any(|n| widget_core::testing::beside_flag(&t, n)), "at {w} px a country's name {t:?} is whole or cut after a word that tells it apart: a row whose prefix does not fit shows its flag alone");
            }
        }
        let t = draw(&kit, &topped, None, &top, body(w, 220.0));
        let named = t.layout.fit.cols.iter().find(|c| c.column == 1).unwrap().names;
        let factories = t.layout.fit.cols.iter().find(|c| c.column == 2).unwrap();
        assert_eq!(named, country.names, "at {w} px rows outside the top 3 change whether names are shown");
        assert_eq!(t.layout.fit.hidden, d.layout.fit.hidden, "at {w} px a long name in a row outside the top 3 hides a column the shown rows have room for");
        assert!(factories.x + factories.width <= w + 0.5, "at {w} px a long first word in a row outside the top 3 pushes the figures past the edge");
    }
    let short = [("FRA", "France", known(30), known(1)), ("ITA", "Italy", known(20), known(2)), ("SPA", "Spain", known(10), known(3))];
    let mut every = short.to_vec();
    every.extend(unplaced.iter().map(|tag| (tag.as_str(), "Reichskommissariatsverwaltungsgebiet Ost", known(1), known(1))));
    for w in [260.0, 300.0, 340.0] {
        let shown = draw(&kit, &scoreboard(1, &short), None, &TableState::default(), body(w, 220.0)).layout;
        let topped = draw(&kit, &scoreboard(1, &every), None, &top, body(w, 220.0)).layout;
        assert_eq!(topped.fit.hidden, shown.fit.hidden, "at {w} px a long name in a row outside the top 3 hides a column the shown rows leave room for");
    }
    let mut t = TableBuilder::new(1);
    let country = t.who("country", "Country").pinned().id();
    let agency = t.text("agency", "Agency").id();
    let level = t.figure("level-key", "Level key", Format::Integer).hidden().keep().id();
    let defence = t.text("defence", "Counter Intelligence").sort_by(level).id();
    let other = t.figure("other", "Operatives", Format::Integer).id();
    t.sort(defence, Direction::Descending);
    for (key, name, said) in [("USA", "United States", "6.88"), ("SPA", "Nationalist Spain", "0.05")] {
        t.row(key).who(country, Who::named(name)).label(agency, "Office of Strategic Services").label(defence, said).value(level, known(1)).value(other, known(3));
    }
    let agencies = t.build().unwrap().into_model();
    for w in [420.0, 520.0, 640.0] {
        let l = draw(&kit, &agencies, None, &TableState::default(), body(w, 220.0)).layout;
        let head = l.heads.iter().find(|h| h.column == defence.index()).expect("the sorted column is shown");
        assert_eq!(glyphs(&head.text), "Counter Intelligence", "at {w} px a sorted column folds to its short figures and loses its heading");
    }
    let mut t = TableBuilder::new(1);
    let seller = t.who("seller", "Seller").pinned().id();
    let equipment = t.text("equipment", "Equipment").keep().id();
    let amount = t.figure("amount", "On Market", Format::Integer).id();
    t.sort(amount, Direction::Descending);
    t.row("FRA").who(seller, Who::named("Associated Republic of the Lanterns")).label(equipment, "Basic Infantry Equipment").value(amount, known(27_800));
    let market = t.build().unwrap().into_model();
    for w in [380.0, 420.0, 460.0] {
        let l = draw(&kit, &market, None, &TableState::default(), body(w, 220.0)).layout;
        let head = l.heads.iter().find(|h| h.column == amount.index()).unwrap();
        assert_eq!(glyphs(&head.text), "On Market", "at {w} px the sorted heading is cut while the names beside it can still fold to a whole word");
    }
    let _ = alone;
    assert!(flags > 0, "some width is too narrow for any whole name, so the whole column shows its flags alone");
}

#[test]
fn a_pending_name_reads_as_loading_in_print_speech_and_tooltip() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").id();
    let v = t.figure("v", "Value", Format::Integer).id();
    t.sort(v, Direction::Descending);
    t.row("X").who(name, Who::new(TextValue::Pending(label("Identity loading")))).value(v, known(3));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(500.0, 200.0));
    let p = &d.layout.placed[0];
    assert!(texts(p).iter().any(|t| t.starts_with('\u{2026}')), "{:?}", texts(p));
    assert_eq!(p.name, "Loading");
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("X")));
    assert!(tip.is_none_or(|tip| tip.rows.iter().all(|r| !r.value.printed().0.contains("Identity loading"))), "the card never gives the loading reason");
}

#[test]
fn activating_rows_navigates_and_ctrl_c_copies_the_exact_value() {
    let kit = Kit::new();
    let cx = kit.cx();
    let base = 60_759_360;
    let m = event_feed(base + 5, &[("e1", base + 3, "GER", "War", false)]);
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let state = TableState::default();
    let at = Point::new(1.0, 1.0);
    let target = TableTarget::Cell(RowKey::from("e1"), "open".into());
    let (s, _) = TableFamily::reduce(&m, &d.layout, &state, &Input::Press { at, over: Some(widget_core::Hit { target: target.clone(), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
    let (s, intents) = TableFamily::reduce(&m, &d.layout, &s, &Input::Release { at, over: Some(widget_core::Hit { target: target.clone(), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
    assert_eq!(intents, vec![Intent::OpenDetail(widget_core::family::Open::new("event", "e1"))]);
    let withheld = ["event"];
    let held_back = cx.withholding(&withheld);
    let (pressed, _) = TableFamily::reduce(&m, &d.layout, &state, &Input::Press { at, over: Some(widget_core::Hit { target: target.clone(), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &held_back);
    let (_, offered) = TableFamily::reduce(&m, &d.layout, &pressed, &Input::Release { at, over: Some(widget_core::Hit { target, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &held_back);
    assert!(offered.is_empty(), "a dated log row without a popup is informational: {offered:?}");
    let s = TableState { cell: Some("event".into()), ..s };
    let (_, intents) = TableFamily::reduce(&m, &d.layout, &s, &Input::Key { nav: Nav::Char('c'), mods: Mods { ctrl: true, ..Mods::default() }, time_ms: 0 }, &cx);
    assert_eq!(intents, vec![Intent::Copy { text: "War".into() }]);
    let s5 = five();
    let d5 = draw(&kit, &s5, None, &TableState::default(), body(700.0, 300.0));
    let mut st = TableState { cell: Some("factories".into()), ..TableState::default() };
    st.list.focus = Some(TableTarget::Row(RowKey::from("USA")));
    let (_, intents) = TableFamily::reduce(&s5, &d5.layout, &st, &Input::Key { nav: Nav::Activate, mods: Mods::default(), time_ms: 0 }, &cx);
    assert!(intents.is_empty(), "activating a country row without a drill leaves the campaign alone: {intents:?}");
    let (_, intents) = TableFamily::reduce(&s5, &d5.layout, &st, &Input::Key { nav: Nav::Char('c'), mods: Mods { ctrl: true, ..Mods::default() }, time_ms: 0 }, &cx);
    assert_eq!(intents, vec![Intent::Copy { text: "300".into() }]);
}

#[test]
fn keyboard_moves_between_cells_and_rows() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = five();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let key = |s: &TableState, nav: Nav| TableFamily::reduce(&m, &d.layout, s, &Input::Key { nav, mods: Mods::default(), time_ms: 0 }, &cx).0;
    let s = key(&TableState::default(), Nav::Down);
    assert_eq!(s.list.focus, Some(TableTarget::Row(RowKey::from("USA"))));
    let s = key(&s, Nav::Right);
    assert_eq!(s.cell, Some("country".into()));
    let s = key(&s, Nav::Right);
    assert_eq!(s.cell, Some("factories".into()));
    let s = key(&s, Nav::Down);
    assert_eq!((s.list.focus.clone(), s.cell.clone()), (Some(TableTarget::Row(RowKey::from("FRA"))), Some("factories".into())));
    let s = key(&s, Nav::End);
    assert_eq!(s.list.focus, Some(TableTarget::Row(RowKey::from("TIB"))));
}

fn big(n: usize, hour: i32, bump: Option<(usize, i64)>) -> TableModel {
    let mut t = TableBuilder::new(hour);
    let name = t.who("c", "Country").pinned().id();
    let cols: Vec<_> = (0..5).map(|k| t.figure(&format!("v{k}"), &format!("Value {k}"), Format::Integer).bars().id()).collect();
    t.sort(cols[0], Direction::Descending).ranked();
    for i in 0..n {
        let mut r = t.row(&format!("C{i:04}")).who(name, Who::named(&format!("Country {i}")).paint(Paint::Series((i % 20) as u8)).art(Art::new(format!("flag:{}", i % 20), "XX")));
        for (k, c) in cols.iter().enumerate() {
            let mut v = ((n - i) * 7 + k * 3) as i64;
            if let Some((row, to)) = bump
                && row == i
                && k == 0
            {
                v = to;
            }
            r = r.value(*c, known(v));
        }
    }
    t.build().unwrap().into_model()
}

#[test]
fn fifteen_hundred_rows_place_and_speak_only_the_visible_window() {
    let kit = Kit::new();
    let m = big(1500, 1, None);
    let mut state = TableState::default();
    state.list.scroll = widget_core::Scroll::new(20_000.0);
    let d = draw(&kit, &m, None, &state, body(800.0, 500.0));
    assert!(d.layout.placed.len() < 40, "{}", d.layout.placed.len());
    let rows = d.scene.semantics().into_iter().filter(|n| n.role == Role::Row).count();
    assert_eq!(rows, d.layout.placed.iter().filter(|p| !p.ghost).count());
    assert!(d.layout.placed[0].line > 0);
    assert_eq!(widget_core::Rows::len(&d.layout.rows(&m)), 1500);
    let nodes = d.scene.semantics();
    let table = nodes.iter().find(|n| n.role == Role::Table).unwrap();
    assert_eq!(table.grid, Some(scene_marks::Grid::Table { rows: 1500, columns: 6, tree: false }), "the table counts every row, not only the placed window");
    for p in d.layout.placed.iter().filter(|p| !p.ghost) {
        let row = nodes.iter().find(|n| n.role == Role::Row && n.name == p.name).unwrap();
        assert_eq!(row.grid, Some(scene_marks::Grid::Row { index: p.line as u32, level: None, expanded: None }), "{} says its place among all rows", p.name);
    }
}

#[test]
fn a_cut_ranked_table_keeps_its_scope_and_followed_row_while_scrolling() {
    let kit = Kit::new();
    let build = |top: Option<u32>| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").pinned().id();
        let s = t.figure("s", "Score", Format::Integer).id();
        t.sort(s, Direction::Descending).ranked().follow("r0039");
        if let Some(top) = top {
            t.top(top);
        }
        for i in 0..1500usize {
            let k = format!("r{i:04}");
            t.row(&k).who(who, Who::named(&format!("Country {i}")).art(Art::new(format!("flag:{k}"), &*k))).value(s, known((1500 - i) as i64)).country(&k);
        }
        t.build().unwrap().into_model()
    };
    let st = &kit.styles.table;
    let three = st.column_head_height + 3.0 * crate::layout::row_height(&build(None), &Choices::default(), st);
    let seen = |m: &TableModel, d: &Drawn, s: &TableState| {
        TableFamily::in_view(m, s, &d.layout).unwrap_or_else(|| TableFamily::foot(m, s, &kit.cx())).scope.map(|s| s.text())
    };
    let state = TableState::default();

    let top = build(Some(10));
    assert_eq!(seen(&top, &draw(&kit, &top, None, &state, body(500.0, 800.0)), &state).as_deref(), Some("Top 10 Of 1,500 Countries"), "a table showing every row it holds keeps its foot as it is");
    let short = draw(&kit, &top, None, &state, body(500.0, three));
    assert_eq!(seen(&top, &short, &state).as_deref(), Some("Top 2 Of 1,500 Countries"), "a Top the tile cannot hold draws the rows that fit whole and its foot counts them");
    assert_eq!(TableFamily::drawn_view(&top, &short.layout).and_then(|d| d.shown), Some(2), "and its chip says the count drawn");
    assert!(short.layout.extent <= short.layout.viewport + 0.5, "so nothing scrolls: {} in {}", short.layout.extent, short.layout.viewport);
    assert!(short.layout.placed.iter().any(|p| p.key.as_str() == "r0039" && !p.ghost), "the followed row keeps its place");

    let all = build(None);
    let first = draw(&kit, &all, None, &state, body(500.0, three));
    assert_eq!(seen(&all, &first, &state).as_deref(), Some("1,500 Countries"));
    assert!(first.layout.placed.len() < 20, "fifteen hundred rows place only the window: {}", first.layout.placed.len());
    let mut end = TableState::default();
    end.list.scroll = widget_core::Scroll::new(1_000_000.0);
    let last = draw(&kit, &all, None, &end, body(500.0, three));
    assert_eq!(seen(&all, &last, &end).as_deref(), Some("1,500 Countries"));
    assert!(last.layout.placed.iter().any(|p| p.key.as_str() == "r0039" && !p.ghost));

    let cx = kit.cx();
    let shown_in = |m: TableModel, size: (f32, f32)| {
        let mut p = table_panel();
        p.resize(size);
        p.set_model(widget_core::model::Valid::new(m).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.patch();
        p
    };
    let words = |p: &widget_core::Panel<TableFamily>| p.semantics().into_iter().map(|n| n.name).find(|n| n.contains("Countries"));
    let roomy = shown_in(build(Some(10)), (1600.0, 860.0));
    let l = roomy.layout().unwrap();
    assert!(l.extent <= l.viewport, "the effective top and the followed row all fit: {}", l.extent);
    let grown = l.top.unwrap();
    assert!(grown > 10);
    assert_eq!(words(&roomy), Some(format!("Top {grown} Of 1,500 Countries")));
    let mut cut = shown_in(build(None), (1600.0, 860.0));
    let l = cut.layout().unwrap();
    assert_eq!(words(&cut).as_deref(), Some("1,500 Countries"));
    let (track, thumb) = widget_core::list::rail(Rect::new(l.body.x0, l.rows_top, l.body.x1, l.rows_top + l.viewport), (l.scroll, l.whole, l.extent), &cx.styles.frame).expect("a cut list shows its rail");
    assert!((track.height() - l.whole).abs() < 0.5 && thumb.height() < track.height(), "the rail shows the visible window");

    let with_footer = cut.picture_rect().unwrap().height();
    cut.set_frame(widget_core::FrameContent { title: "Ranking".into(), ..Default::default() });
    cut.set_footers(false);
    cut.rebuild(&cx, Fades::NONE);
    cut.patch();
    assert_eq!(cut.picture_rect(), cut.body_rect());
    assert!(cut.picture_rect().unwrap().height() > with_footer);
    let scope = cut.semantics().into_iter().find(|n| n.name == "1,500 Countries").expect("the title still exposes the count");
    cut.pointer_move(&cx, scope.bounds.centre());
    assert_eq!(cut.tooltip().and_then(|tip| tip.sub).as_deref(), Some("1,500 Countries"));
    cut.set_footers(true);
    cut.rebuild(&cx, Fades::NONE);
    assert_eq!(cut.picture_rect().unwrap().height(), with_footer);
}

#[test]
fn a_followed_row_held_at_an_edge_stays_put_while_the_rows_scroll_and_never_covers_its_neighbour() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |followed: &str| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").pinned().id();
        let s = t.figure("s", "Score", Format::Integer).id();
        t.sort(s, Direction::Descending).ranked().follow(followed);
        for i in 0..30usize {
            let k = format!("r{i:02}");
            t.row(&k).who(who, Who::named(&format!("Country {i}"))).value(s, known((100 - i) as i64)).country(&k).tip_note("Held since 1936");
        }
        widget_core::model::Valid::new(t.build().unwrap().into_model()).unwrap()
    };
    let frame = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: false, reduced: false, reset: false };
    for (followed, at_top) in [("r25", false), ("r01", true)] {
        let key = scene_marks::Key::of(("table", "line", &LineId::Row(RowKey::from(followed))));
        for height in (300..=330).step_by(3) {
            let mut p = table_panel();
            p.resize((500.0, height as f32));
            p.set_model(model(followed), None);
            p.rebuild(&cx, Fades::NONE);
            p.pose(&cx, &Clock::still(0.0));
            let l = p.layout().unwrap();
            let at = Point::new(l.body.x0 + 20.0, l.rows_top + f32::midpoint(l.viewport, 0.0));
            p.pointer_move(&cx, at);
            assert!(p.tooltip().is_some(), "the row under the pointer has its card");
            let _ = p.wheel(&cx, at, Point::new(0.0, 0.0), widget_core::Step::Notches(3));
            let mut held_frames = 0;
            for step in 0..90 {
                p.pose(&cx, &frame);
                p.rebuild(&cx, Fades::NONE);
                p.pose(&cx, &Clock { dt: 0.0, ..frame });
                let l = p.layout().unwrap();
                let Some(kept) = l.placed.iter().find(|x| x.key.as_str() == followed && !x.ghost) else { continue };
                held_frames += usize::from(kept.held);
                let posed = p.scene().transform(key).unwrap().translate.y;
                let held = l.rows_top + kept.top - l.scroll;
                assert!((posed - held).abs() < 1.0, "{followed} at {height} px, frame {step}: the followed row is drawn where it is held, not carried by the scroll: drawn {posed}, held {held}");
                if !p.state().list.scroll.is_resting() {
                    assert!(p.tooltip().is_none(), "{followed} at {height} px, frame {step}: no card flicks through the rows sliding under the pointer");
                    continue;
                }
                assert!(p.tooltip().is_some(), "{followed} at {height} px, frame {step}: once the rows rest, the row under the pointer has its card");
                let hovered = p.state().list.hover.as_ref().and_then(TableTarget::row).map(RowKey::as_str);
                assert!(hovered.is_some_and(|k| k != followed), "{followed} at {height} px: the other rows still show beside the held one: {hovered:?}");
                let others = l.placed.iter().filter(|x| !x.ghost && x.key.as_str() != followed);
                if at_top {
                    let below = others.filter(|x| x.top > kept.top).min_by(|a, b| a.top.total_cmp(&b.top)).unwrap();
                    assert!(kept.top + kept.height <= below.top + 0.5, "{followed} at {height} px, frame {step}: the followed row ends at {} and {} starts at {}", kept.top + kept.height, below.key.as_str(), below.top);
                } else {
                    let above = others.filter(|x| x.top < kept.top).max_by(|a, b| a.top.total_cmp(&b.top)).unwrap();
                    assert!(above.top + above.height <= kept.top + 0.5, "{followed} at {height} px, frame {step}: {} ends at {} and the followed row starts at {}", above.key.as_str(), above.top + above.height, kept.top);
                }
                assert!(kept.top >= l.scroll - 0.5 && kept.top + kept.height <= l.scroll + l.viewport + 0.5, "{followed} at {height} px, frame {step}: the followed row is whole inside the rows");
            }
            assert!(held_frames > 0, "{followed} at {height} px: the scroll takes the followed row to an edge, where it is held");
        }
    }
}

#[test]
fn rows_a_scroll_reveals_are_simply_there_and_a_new_reading_still_fades_in() {
    let kit = Kit::new();
    let cx = kit.cx();
    let fades = Fades { enter: 0.25, exit: 0.25 };
    let mut p = table_panel();
    p.resize((500.0, 300.0));
    p.set_model(widget_core::model::Valid::new(big(60, 1, None)).unwrap(), None);
    p.rebuild(&cx, fades);
    p.pose(&cx, &Clock::still(0.0));
    p.pose(&cx, &Clock { dt: 1.0, ..Clock::still(0.0) });
    assert!(p.scene().is_settled(), "the first drawing has settled");
    let l = p.layout().unwrap();
    let _ = p.wheel(&cx, Point::new(l.body.x0 + 20.0, l.rows_top + 10.0), Point::new(0.0, 200.0), widget_core::Step::Free);
    p.rebuild(&cx, fades);
    p.pose(&cx, &Clock { dt: 0.0, ..Clock::still(0.0) });
    assert!(p.scene().is_settled(), "the rows the scroll brought into view are drawn at once, not faded in");
    p.set_model(widget_core::model::Valid::new(big(60, 1, Some((59, 353)))).unwrap(), None);
    p.rebuild(&cx, fades);
    p.pose(&cx, &Clock { dt: 0.0, ..Clock::still(0.0) });
    assert!(!p.scene().is_settled(), "a row a new reading brings into view still fades in");
}

#[test]
fn a_table_in_a_page_keeps_its_columns_at_their_content_and_a_top_n_shows_the_rows_the_page_holds() {
    let kit = Kit::new();
    let cx = kit.cx();
    let laid = |m: TableModel, size: (f32, f32)| {
        let mut p = table_panel();
        p.resize(size);
        p.set_model(widget_core::model::Valid::new(m).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.patch();
        p
    };

    let mut t = TableBuilder::new(1);
    let stretch = t.who("stretch", "Stretch").pinned().id();
    let figures: Vec<_> = ["Recorded", "Playing", "Paused", "Pauses", "Speed Changes"].iter().enumerate().map(|(k, label)| t.figure(&format!("v{k}"), label, Format::Integer).id()).collect();
    let mut row = t.row("s").who(stretch, Who::named("16 Oct 1940"));
    for &c in &figures {
        row = row.value(c, known(9));
    }
    let one = t.build().unwrap().into_model();
    let page = laid(one.clone(), (1600.0, 860.0));
    let l = page.layout().unwrap();
    assert!(l.fit.content <= l.fit.natural + 1.0 && l.fit.content < 0.8 * l.body.width(), "its columns keep their content's width and the spare room stays after them: {} of {}", l.fit.content, l.body.width());
    let tile = laid(one, (560.0, 280.0));
    let l = tile.layout().unwrap();
    assert!((l.fit.content - l.body.width()).abs() < 2.0, "a tile still spreads its spare room over its figures: {} of {}", l.fit.content, l.body.width());

    let noted = |n: u32, note: Option<&str>| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").pinned().id();
        let s = t.figure("s", "Score", Format::Integer).id();
        t.sort(s, Direction::Descending).ranked().top(n);
        if let Some(note) = note {
            t.end_note(note);
        }
        for i in 0..40usize {
            let k = format!("r{i:02}");
            t.row(&k).who(who, Who::named(&format!("Country {i}")).art(Art::new(format!("flag:{k}"), &*k))).value(s, known((40 - i) as i64)).country(&k);
        }
        t.build().unwrap().into_model()
    };
    let top = |n: u32| noted(n, None);
    let shown = |p: &widget_core::Panel<TableFamily>| p.layout().unwrap().placed.iter().filter(|q| !q.ghost && q.kind == crate::layout::PlacedKind::Row).count();
    let said = |p: &widget_core::Panel<TableFamily>| p.foot().scope.as_ref().map(widget_core::frame::Scope::text);
    let tile = laid(top(3), (560.0, 280.0));
    assert_eq!(shown(&tile), 3, "a tile shows the player's three");
    assert_eq!(said(&tile).as_deref(), Some("Top 3 Of 40 Countries"), "and its foot says the player's Top 3");
    let page = laid(top(3), (1600.0, 860.0));
    let l = page.layout().unwrap();
    let n = shown(&page);
    assert!(n > 3 && n < 40 && l.extent <= l.viewport + 0.5, "a page shows as many of the forty as it holds, whole and without scrolling: {n}, {} in {}", l.extent, l.viewport);
    assert_eq!(said(&page).as_deref(), Some(format!("Top {n} Of 40 Countries").as_str()), "the foot says how many the page shows");
    let taller = laid(top(3), (1600.0, 1200.0));
    assert!(shown(&taller) > n, "a taller page shows more: {} after {n}", shown(&taller));
    let ranked = laid(noted(3, Some("Ranked By Score")), (1600.0, 860.0));
    assert_eq!(said(&ranked).as_deref(), Some(format!("Top {n} Of 40 Countries \u{b7} Ranked By Score").as_str()), "a foot that is a note says how many the page shows before it");
    let tile = laid(noted(3, Some("Ranked By Score")), (560.0, 280.0));
    assert_eq!(said(&tile).as_deref(), Some("Ranked By Score"), "and in a tile it is the note alone, as before");
    let mut t = TableBuilder::new(1);
    let stat = t.who("stat", "Stat").pinned().id();
    let subject = || crate::model::Subject { art: None, flag: Some(Art::new("flag:AAA", "AAA")), sub: Some("Invented Republic of Elsewhere".into()), short: Some("AAA".into()), mark: None };
    let designs: Vec<_> = ["Invented Carbine Mk2", "Invented Carbine Mk1"].iter().enumerate().map(|(k, name)| t.figure(&format!("d{k}"), name, Format::Integer).subject(subject()).id()).collect();
    for k in 0..3 {
        let mut row = t.row(&format!("s{k}")).who(stat, Who::named(&format!("Stat {k}")));
        for &d in &designs {
            row = row.value(d, known(1));
        }
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(1600.0, 860.0));
    for &c in &designs {
        let col = d.layout.fit.cols.iter().find(|col| col.column == c.index()).expect("each design shows");
        let want = crate::fit::subject_want(&m, c.index(), &cx);
        assert!(col.width + 0.5 >= want, "a table in a page makes room for a heading's name and country whole: {} < {want}", col.width);
    }
    assert!(d.layout.fit.content < 0.8 * 1600.0, "and keeps the rest after its columns: {}", d.layout.fit.content);
    let wanted: f32 = designs.iter().map(|c| crate::fit::subject_want(&m, c.index(), &cx)).sum();
    assert!(d.layout.natural.width.is_some_and(|w| w + 0.5 >= wanted), "its natural width holds every heading whole, so a plate that lays it at that width cuts none: {:?} < {wanted}", d.layout.natural.width);

}

#[test]
fn a_top_n_chip_says_the_count_the_table_draws_and_the_players_choice_stays_saved() {
    let kit = Kit::new();
    let cx = kit.cx();
    let ranked = {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").pinned().id();
        let s = t.figure("s", "Score", Format::Integer).id();
        t.sort(s, Direction::Descending).ranked().top(3);
        for i in 0..40usize {
            let k = format!("r{i:02}");
            t.row(&k).who(who, Who::named(&format!("Country {i}"))).value(s, known((40 - i) as i64)).country(&k);
        }
        t.build().unwrap().into_model()
    };
    let chip = |size: (f32, f32)| {
        let mut p = table_panel();
        p.set_frame(widget_core::FrameContent { title: "Ranking".into(), country: Some(widget_core::CountryChip { label: "Top 3".into(), art: None, count: Some(3), shown: None, pinned: false }), ..widget_core::FrameContent::default() });
        p.resize(size);
        p.set_model(widget_core::model::Valid::new(ranked.clone()).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.patch();
        let drawn = p.layout().unwrap().placed.iter().filter(|q| !q.ghost && q.kind == crate::layout::PlacedKind::Row).count();
        let value = p.semantics().into_iter().find_map(|n| n.value.filter(|v| v.printed.starts_with("Top ")));
        (drawn, p.frame().country.clone(), value)
    };
    let (drawn, saved, value) = chip((1600.0, 860.0));
    assert!(drawn > 3, "a page draws more than the player's three: {drawn}");
    let value = value.expect("the chip says its count");
    assert_eq!(value.printed, format!("Top {drawn}"), "the chip says the count the table draws");
    assert_eq!(value.spoken, format!("Top {drawn} \u{b7} {}", widget_core::frame::shown_more(3, u32::try_from(drawn).unwrap())), "its hover and a screen reader say which is the choice and why more are shown");
    assert_eq!(saved.and_then(|c| c.count), Some(3), "the player's choice stays saved, so the table returns to it when the room shrinks");
    let (drawn, _, value) = chip((560.0, 280.0));
    assert_eq!((drawn, value.map(|v| (v.printed, v.spoken))), (3, Some(("Top 3".to_owned(), "Top 3".to_owned()))), "a tile draws the choice and its chip says only that");
}

#[test]
fn a_table_whose_rows_leave_its_page_empty_lends_that_room_to_no_other_view_and_a_short_tree_lies_in_a_column() {
    let kit = Kit::new();
    let cx = kit.cx();
    let laid = |m: TableModel| {
        let mut p = table_panel();
        p.resize((1600.0, 860.0));
        p.set_model(widget_core::model::Valid::new(m).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.patch();
        p
    };
    let p = laid(scoreboard(1, &[("AAA", "Arvenia", known(3), known(4))]));
    use widget_core::natural::{Plate, Reserve, Room};
    let room = Room { details: None, ..Room::of((1600.0, 860.0), kit.styles.frame.body_pad_top, &kit.styles) };
    assert!(!matches!(p.plate(room), Some(Plate::Pane(..))), "one row in a page lends the room it leaves to no other view: {:?}", p.plate(room));

    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Spent On").id();
    let spent = t.figure("spent", "Spent", Format::Integer).id();
    t.row("decisions").label(name, "Decisions").value(spent, known(840)).branch();
    t.row("decisions/war").label(name, "The Inevitable Civil War").value(spent, known(360)).parent("decisions");
    t.row("laws").label(name, "Laws").value(spent, known(447)).branch();
    t.row("laws/army").label(name, "Army Law").value(spent, known(447)).parent("laws");
    let mut tree = table_panel();
    tree.set_model(widget_core::model::Valid::new(t.build().unwrap().into_model()).unwrap(), None);
    tree.rebuild(&cx, Fades::NONE);
    tree.patch();
    tree.resize((1600.0, 860.0));
    tree.rebuild(&cx, Fades::NONE);
    tree.patch();
    let Some(plate @ Plate::Column(_)) = tree.plate(room) else { panic!("a short tree lies in a column: {:?}", tree.plate(room)) };
    tree.set_plate(Some(plate));
    tree.rebuild(&cx, Fades::NONE);
    tree.rebuild(&cx, Fades::NONE);
    let l = tree.layout().unwrap();
    let shown: Vec<&str> = l.placed.iter().filter(|q| !q.ghost && q.kind == crate::layout::PlacedKind::Row).map(|q| q.key.as_str()).collect();
    assert_eq!(shown, ["decisions", "decisions/war", "laws", "laws/army"], "expanded in its centred column, a tree whose every row fits opens every group, the one whose child only repeats it included: {:?}", l.body);

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").pinned().id();
    let score = t.figure("s", "Score", Format::Integer).id();
    t.sort(score, Direction::Descending).ranked().top(10);
    for i in 0..30usize {
        let value = if i < 17 { known((40 - i) as i64) } else { Value::Zero };
        t.row(&format!("r{i:02}")).who(who, Who::named(&format!("Country {i}"))).value(score, value);
    }
    let every = laid(t.build().unwrap().into_model());
    let l = every.layout().unwrap();
    assert_eq!(l.placed.iter().filter(|q| !q.ghost && q.kind == crate::layout::PlacedKind::Row).count(), 17, "a page shows every ranked row it holds, past the player's Top 10, and none at nothing");
    assert!(TableFamily::natural(every.model().unwrap(), l, every.state()).is_some_and(|n| !n.grows), "and once every row shows it grows no further, so an expanded column's foot sits right under them");
    assert_eq!(l.top, Some(17), "and its Top says the rows it draws, never the rows at nothing it does not rank");

    let full = laid(big(40, 1, None));
    assert!(!matches!(full.plate(room), Some(Plate::Pane(Reserve::Below(_), _))), "a table its rows fill lends no room under them, only the width its few columns leave: {:?}", full.plate(room));
}

#[test]
fn a_band_of_stats_not_recorded_names_whole_stats_and_counts_the_rest() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let stat = t.who("stat", "Stat").pinned().id();
    let a = t.figure("a", "Invented Carbine Mk2", Format::Integer).id();
    let b = t.figure("b", "Invented Carbine Mk1", Format::Integer).id();
    let names = ["HP", "Supply Use", "Max Speed", "Max Range", "Organization", "Soft Attack", "Hard Attack", "Piercing"];
    t.row("seen").who(stat, Who::named("Reliability")).value(a, known(90)).value(b, known(90));
    t.row("rest").who(stat, Who::named("8 Stats")).band(names.iter().copied()).value(a, Value::NotRecorded(reason("Not recorded here"))).value(b, Value::NotRecorded(reason("Not recorded here")));
    let m = t.build().unwrap().into_model();
    for width in [360.0, 520.0, 2000.0] {
        let d = draw(&kit, &m, None, &TableState::default(), body(width, 200.0));
        let row = d.layout.placed.iter().find(|p| p.key.as_str() == "rest").expect("the band row shows");
        let said = row.scrolled.iter().find_map(|(_, mark)| if let Mark::Text { text, .. } = mark { Some(glyphs(text)) } else { None }).expect("the band says something");
        let shown: Vec<&str> = said.split(" \u{b7} ").collect();
        assert_eq!(shown[0], widget_core::missing::BLANK_VALUE, "{width}: {said}");
        let listed = &shown[1..];
        let (named, more) = match listed.last() {
            Some(last) if last.ends_with(" More") => (&listed[..listed.len() - 1], Some(*last)),
            _ => (listed, None),
        };
        assert!(named.iter().all(|n| names.contains(n)), "{width}: every stat it names is whole: {said}");
        if said == widget_core::missing::BLANK_VALUE {
            continue;
        }
        assert_eq!(more.map(String::from), (named.len() < names.len()).then(|| format!("{} More", names.len() - named.len())), "{width}: the stats it leaves out are counted, or the band too narrow for a count says Not recorded alone: {said}");
    }
}

#[test]
fn a_paged_logs_rows_count_and_place_the_rows_it_does_not_hold() {
    let kit = Kit::new();
    let mut t = TableBuilder::log(200, None);
    let date = t.date("date", "Date").id();
    let event = t.text("event", "Event").id();
    for i in 0..10 {
        t.row(&format!("e{i}")).at(date, 100 + i).label(event, &format!("e{i}"));
    }
    t.paged(100, 200);
    let m = t.build().unwrap().into_model();
    let mut state = TableState::default();
    state.list.scroll = widget_core::Scroll::new(1_000_000.0);
    let d = draw(&kit, &m, None, &state, body(800.0, 400.0));
    let nodes = d.scene.semantics();
    let table = nodes.iter().find(|n| n.role == Role::Table).unwrap();
    assert_eq!(table.grid, Some(scene_marks::Grid::Table { rows: 310, columns: 2, tree: false }), "the hundred newer and two hundred older rows the window does not hold are counted");
    let indexes: Vec<u32> = nodes
        .iter()
        .filter_map(|n| match n.grid {
            Some(scene_marks::Grid::Row { index, .. }) => Some(index),
            _ => None,
        })
        .collect();
    assert!(!indexes.is_empty() && indexes.iter().all(|i| (100..110).contains(i)), "a held row's place counts the newer rows above it: {indexes:?}");
}

#[test]
fn a_top_n_cut_keeps_one_row_past_the_edge_unseen_so_entering_rows_glide_in() {
    let kit = Kit::new();
    let m = big(30, 1, None);
    let state = TableState { top: Some(5), ..TableState::default() };
    let d = draw(&kit, &m, None, &state, body(800.0, 500.0));
    let real: Vec<_> = d.layout.placed.iter().filter(|p| !p.ghost).collect();
    assert_eq!(real.len(), 5);
    assert_eq!(d.layout.placed.iter().filter(|p| p.ghost).count(), 1);
    assert_eq!(d.scene.semantics().iter().filter(|n| n.role == Role::Row).count(), 5);
}


#[test]
fn a_one_cell_change_patches_a_few_hundred_bytes() {
    let kit = Kit::new();
    let cx = kit.cx();
    let a = big(28, 1, None);
    let b = big(28, 1, Some((10, 130)));
    let state = TableState::default();
    let mut scene = Scene::new();
    let mut step = |m: &TableModel| {
        let l = TableFamily::layout(m, None, &state, body(900.0, 1200.0), &cx);
        let mut out = Out::new();
        TableFamily::marks(m, &l, &state, &cx, &mut out);
        scene.reconcile(out.finish().0, Fades::NONE);
        scene.patch().bytes()
    };
    step(&a);
    assert_eq!(step(&a), 0);
    let bytes = step(&b);
    assert!(bytes <= 512, "one changed value that moves no row patched {bytes} bytes");
}

#[test]
fn the_model_round_trips_through_its_codec() {
    let m = five();
    assert_eq!(TableModel::from_bytes(&m.to_bytes()).unwrap(), m);
    let l = event_feed(5, &[("e1", 3, "GER", "War", true)]);
    assert_eq!(TableModel::from_bytes(&l.to_bytes()).unwrap(), l);
    assert!(m.diff(&m).is_empty());
    assert!(m.diff(&m).to_bytes().len() <= 4);
    let mut t = TableBuilder::new(1);
    let who = t.who("w", "Who").id();
    t.row("r").who(who, Who::named("Arvenia")).tips(vec![TipLine::text("Value", tv("a")).of_column("w"), TipLine::text("Note", tv("b")).of_note("w"), TipLine::text("Sub", tv("c")).of_sub(), TipLine::text("Own", tv("d"))]);
    let said = t.build().unwrap().into_model();
    assert_eq!(TableModel::from_bytes(&said.to_bytes()).unwrap(), said, "a tip line keeps what it restates through the codec");
}

#[test]
fn a_paged_log_scrolls_over_the_rows_it_does_not_hold_and_says_which_row_is_at_the_top() {
    let kit = Kit::new();
    let held: Vec<(String, i32)> = (0..10).map(|i| (format!("e{i}"), 100 + i)).collect();
    let mut t = TableBuilder::log(200, None);
    let date = t.date("date", "Date").id();
    let event = t.text("event", "Event").id();
    for (key, at) in &held {
        t.row(key).at(date, *at).label(event, key);
    }
    t.paged(100, 200);
    let m = t.build().unwrap().into_model();
    assert_eq!(TableModel::from_bytes(&m.to_bytes()).unwrap(), m, "the window's place travels with the model");
    let top = draw(&kit, &m, None, &TableState::default(), body(800.0, 400.0));
    let base = top.layout.panes[0].geo.base;
    assert!(top.layout.extent >= 310.0 * base, "the scroll extent holds every row of the log, held or not: {} for rows of {base}", top.layout.extent);
    assert!(top.layout.placed.iter().all(|p| p.top >= 100.0 * base), "the newer rows above the window are not held, so every held row sits below them: {:?}", top.layout.placed.iter().map(|p| p.top).collect::<Vec<_>>());
    let mut state = TableState::default();
    state.list.scroll = widget_core::Scroll::new(100.0 * base);
    let at = draw(&kit, &m, None, &state, body(800.0, 400.0));
    assert!(at.layout.placed.iter().any(|p| (100.0 * base..100.0 * base + at.layout.viewport).contains(&p.top)), "scrolled past the hundred newer rows, the held rows are in view");
    let settled = <TableFamily as widget_core::Family>::settle(&m, &at.layout, &state);
    assert_eq!(settled.seen, Some(100), "the table says which row of the log is at the top, so its window can be asked for");
    let unpaged = <TableFamily as widget_core::Family>::settle(&event_feed(5, &[("e1", 3, "GER", "War", true)]), &at.layout, &state);
    assert_eq!(unpaged.seen, None, "a table that holds its whole log asks for nothing");
}

#[test]
fn a_date_in_the_tree_column_keeps_room_beside_its_chevron_and_is_never_cut() {
    let kit = Kit::new();
    let at = widget_core::date::engine_hour(widget_core::date::GameDate { year: 2000, month: 7, day: 3, hour: 9 }).unwrap();
    let whole = widget_core::date::format_day(at);
    let mut t = TableBuilder::log(at, None);
    let date = t.date("date", "Date").id();
    let kind = t.text("kind", "Kind").id();
    let countries = t.flags("countries", "Countries").id();
    let event = t.who("event", "Event").id();
    t.row("e1").at(date, at - 24).label(kind, "Decision removed").flags(countries, vec![Who::named("ITA")]).who(event, Who::named("Decision")).open();
    t.row("e1/0").parent("e1").at(date, at).label(kind, "Option chosen").flags(countries, vec![Who::named("ITA")]).who(event, Who::named("Option"));
    t.row("e1/1").parent("e1").at(date, at - 24).label(kind, "Option offered").flags(countries, vec![Who::named("ITA")]).who(event, Who::named("Offer"));
    t.row("e2").at(date, at - 48).label(kind, "Decision selected").flags(countries, vec![Who::named("ITA")]).who(event, Who::named("Decision"));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(410.0, 400.0));
    let day = |hours: i32| vec![widget_core::date::format_day(at - hours)];
    for (key, day) in [("e1", day(24)), ("e1/0", vec![whole]), ("e1/1", Vec::new()), ("e2", day(48))] {
        let row = d.layout.placed(&RowKey::from(key)).unwrap();
        let drawn: Vec<String> = marks_of(row, 1).into_iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(glyphs(text)) } else { None }).collect();
        assert_eq!(drawn, day, "row {key} draws its whole date beside the tree's chevron lanes, and a child on its event's day dittoes it");
    }
}

#[test]
fn every_cell_kind_draws_and_speaks() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("who", "Who").id();
    let out_of = t.figure_as("of", "Of", Format::Integer, Kind::OutOf).id();
    let track = t.figure_as("track", "Track", Format::Integer, Kind::Track).id();
    let share = t.figure_as("share", "Share", Format::WholePercent, Kind::Share).id();
    let two = t.figure_as("two", "Two-way", Format::Integer, Kind::TwoWay).id();
    let shade = t.figure_as("shade", "Shaded", Format::Integer, Kind::Shaded).id();
    let skill = t.figure_as("skill", "Skill", Format::Integer, Kind::Skill).icon(Art::new("icon:skill", "S")).id();
    let flags = t.flags("flags", "Flags").id();
    let icons = t.icons("icons", "Traits").id();
    let win = t.win_rate("win", "Won–lost").id();
    let status = t.status("status", "Status").id();
    let pair = t.pair("pair", "Battles", Format::Integer, ("Won", "Lost")).id();
    let mark = t.mark("mark", "").id();
    let act = t.action("act", "").id();
    t.scroll_when_narrow().sort(track, Direction::Descending);
    t.row("r")
        .who(who, Who::named("Arvenia"))
        .figure(out_of, Figure::of(known(3)).out_of(known(20)))
        .figure(track, Figure::of(known(40)).bar(Value::known(Fixed::new(4, 1).unwrap())))
        .figure(share, Figure::of(Value::known(Fixed::new(25, 0).unwrap())).bar(Value::known(Fixed::new(25, 2).unwrap())))
        .value(two, known(-7))
        .value(shade, known(3))
        .value(skill, known(4))
        .flags(flags, vec![Who::named("A").art(Art::new("flag:A", "A")), Who::named("B")])
        .icons(icons, vec![Icon { art: Art::new("icon:t", "T"), name: Text::new("Brave").unwrap(), count: Some(2) }])
        .win_rate(win, known(5), known(2))
        .status(status, Status { word: TextValue::Known(Text::new("Running").unwrap()), mark: StatusMark::Dot, tone: Tone::Positive })
        .pair(pair, known(3), known(1), vec![Segment { share: Fixed::new(75, 2).unwrap(), paint: Paint::Series(1), hatched: false }, Segment { share: Fixed::new(25, 2).unwrap(), paint: Paint::Series(2), hatched: false }])
        .mark(mark, MarkCell::Glyph(Glyph::Helmet))
        .action(act, "Open");
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(3000.0, 200.0));
    let p = &d.layout.placed[0];
    let spoken: Vec<(usize, String)> = p.cells().map(|c| (c.column, c.spoken.clone())).collect();
    assert_eq!(p.cells().count(), m.columns().len() - 1, "{spoken:?}");
    let s = |c: usize| p.cells().find(|x| x.column == c).unwrap().printed.clone();
    assert_eq!(s(out_of.index()), "3/20");
    assert_eq!(s(two.index()), "\u{2212}7");
    assert_eq!(s(shade.index()), "+3");
    assert_eq!(s(win.index()), "71%", "a win rate reads as the share of decided battles won, not the counts again");
    assert_eq!(s(pair.index()), "Won 3, Lost 1");
    let narrow = draw(&kit, &m, None, &TableState::default(), body(600.0, 200.0));
    assert!(narrow.layout.max_scroll_x > 0.0, "scroll mode keeps every column");
    assert!(narrow.layout.fit.hidden.is_empty());
}

#[test]
fn a_progress_column_fills_a_track_from_the_left_and_a_signed_column_diverges_from_a_drawn_zero() {
    let kit = Kit::new();
    let cx = kit.cx();
    let st = &cx.styles.table;
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Division").id();
    let training = t.figure("training", "Training", Format::Progress).bars().id();
    let net = t.figure_as("net", "Net", Format::Integer, Kind::TwoWay).id();
    t.sort(net, Direction::Descending);
    t.row("full").label(name, "Full").value(training, Value::known(Fixed::integer(100))).value(net, known(4));
    t.row("most").label(name, "Most").value(training, Value::known(Fixed::integer(81))).value(net, known(-2));
    t.row("some").label(name, "Some").value(training, Value::known(Fixed::integer(17))).value(net, known(1));
    t.row("dated").label(name, "Dated").figure(training, Figure::of(known(9000)).formatted(Format::Date)).value(net, known(0));
    t.row("even").label(name, "Even").figure(training, Figure::of(known(75)).formatted(Format::RecordedPercent(1))).value(net, known(0));
    t.row("tenths").label(name, "Tenths").figure(training, Figure::of(Value::known(Fixed::new(288, 1).unwrap())).formatted(Format::RecordedPercent(1))).value(net, known(0));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let printed = |key: &str| cell_of(d.layout.placed(&RowKey::from(key)).unwrap(), training.index()).printed.clone();
    assert_eq!((printed("even"), printed("tenths")), ("75.0%".to_owned(), "28.8%".to_owned()), "cells given one format of their own share its decimals down their column, as a meter's rows do, so 75% never sits over 28.8%");
    let fills = |key: &str, column: usize| {
        let p = d.layout.placed(&RowKey::from(key)).unwrap();
        p.outs.iter().find(|o| o.column == column).unwrap().marks.iter().filter_map(|m| match m {
            Mark::Fill { rect, colour, is_bar, .. } => Some((rect.to, *colour, *is_bar)),
            _ => None,
        }).collect::<Vec<_>>()
    };
    let (full, most) = (fills("full", training.index()), fills("most", training.index()));
    let ground = cx.ink(st.track_ground);
    let track = |f: &[(Rect, scene_marks::Color, bool)]| f.iter().find(|(_, c, bar)| *c == ground && !bar).map(|(r, ..)| *r).expect("a track ground");
    let filled = |f: &[(Rect, scene_marks::Color, bool)]| f.iter().find(|(_, _, bar)| *bar).map(|(r, ..)| *r).expect("a track fill");
    assert_eq!(track(&full).x0, filled(&full).x0, "the fill starts at the track's left end");
    assert!((filled(&full).width() - track(&full).width()).abs() < 0.5, "100% fills the whole track");
    assert!((filled(&most).width() / track(&most).width() - 0.81).abs() < 0.02, "81% fills 81% of its track, whatever the other rows hold");
    let some = fills("some", training.index());
    assert!((filled(&some).width() / track(&some).width() - 0.17).abs() < 0.02, "a progress value is in points, as it prints: 17 fills 17% of the track, never the whole of it");
    assert_eq!(fills("dated", training.index()), [], "a cell given its own date format is a day, not a share, so it draws no track");
    assert_eq!(track(&full), Rect::new(track(&most).x0, track(&full).y0, track(&most).x1, track(&full).y1), "every row's track has one length");
    let opened = TableState { choices: std::sync::Arc::new(Choices { opened: true, ..Choices::default() }), ..TableState::default() };
    let open = draw(&kit, &m, None, &opened, body(1600.0, 600.0));
    let p = open.layout.placed(&RowKey::from("full")).unwrap();
    let open_track = p.outs.iter().find(|o| o.column == training.index()).unwrap().marks.iter().find_map(|m| match m {
        Mark::Fill { rect, colour, is_bar: false, .. } if *colour == ground => Some(rect.to),
        _ => None,
    }).expect("an expanded track ground");
    let open_tracks: Vec<Rect> = ["full", "most", "some"].iter().map(|key| open.layout.placed(&RowKey::from(*key)).unwrap().outs.iter().find(|o| o.column == training.index()).unwrap().marks.iter().find_map(|m| match m {
        Mark::Fill { rect, colour, is_bar: false, .. } if *colour == ground => Some(rect.to),
        _ => None,
    }).unwrap()).collect();
    assert!(open_tracks.iter().all(|r| (r.width() - open_tracks[0].width()).abs() < 0.5), "expanded, every row's track keeps one length whatever its figure prints: {open_tracks:?}");
    assert!(open_track.width() > 2.0 * track(&full).width() && (open_track.height() - st.track_open_height).abs() < 0.5, "expanded, a progress track takes its column's room at the open thickness, not the tile's short hairline: {open_track:?} against {:?}", track(&full));
    let rule = |key: &str| {
        let p = d.layout.placed(&RowKey::from(key)).unwrap();
        p.outs.iter().find(|o| o.column == net.index()).unwrap().marks.iter().find_map(|m| match m {
            Mark::Rule { rect, .. } => Some(*rect),
            _ => None,
        })
    };
    let zero = rule("full").expect("a zero line");
    assert_eq!(zero.height(), d.layout.placed(&RowKey::from("full")).unwrap().height, "the zero runs the row's full height, so rows draw one line");
    let (gain, loss) = (fills("full", net.index())[0], fills("most", net.index())[0]);
    assert!(gain.0.x0 >= zero.x0 && loss.0.x1 <= zero.x1, "a gain grows right of zero and a loss left of it");
    assert_eq!((gain.1, loss.1), (cx.ink(st.positive_mark), cx.ink(st.negative_mark)), "and each takes its signed tone");
}

#[test]
fn at_its_least_width_a_table_wraps_a_long_name_and_hides_kept_columns_last_before_it_scrolls() {
    let kit = Kit::new();
    let base = 60_759_360;
    let mut t = TableBuilder::log(base + 100, None);
    let date = t.date("date", "Date").id();
    let battle = t.who("battle", "Battle").id();
    let province = t.text("province", "Province").id();
    let result = t.status("result", "Result").keep().id();
    let attackers = t.figure("attackers", "Attacker Losses", Format::Integer).keep().id();
    for (i, (name, word)) in [("17th Battle of Cataluña", "Won"), ("16th Battle of Cataluña", "Defender Won"), ("Battle of Madrid", "Lost")].iter().enumerate() {
        let status = Status { word: TextValue::Known(Text::new(*word).unwrap()), mark: StatusMark::Fill, tone: Tone::Plain };
        t.row(&format!("b{i}")).at(date, base + i as i32 * 24).who(battle, Who::named(name)).label(province, ["Barcelona", "Lleida", "Madrid"][i]).status(result, status).value(attackers, known(12_400)).detail("land-battle", "Land Battle", &format!("b{i}"));
    }
    let m = t.build().unwrap().into_model();
    let narrow = draw(&kit, &m, None, &TableState::default(), body(300.0, 300.0));
    let l = &narrow.layout;
    assert_eq!(l.max_scroll_x, 0.0, "nothing scrolls sideways at 300 pt");
    let hidden = |c: usize| l.fit.hidden.iter().position(|&h| h == c);
    assert!(hidden(province.index()).is_some() && hidden(attackers.index()).is_some(), "a column that may hide hides first, then a kept one: {:?}", l.fit);
    assert!(hidden(province.index()) < hidden(attackers.index()), "the kept column is the last to give way: {:?}", l.fit.hidden);
    assert!(hidden(result.index()).is_none(), "the column that says what happened stays while the log's name, which has no picture to leave room for, can still give way to its first word: {:?}", l.fit);
    let mut one = 0;
    for w in (300..=600).step_by(10).map(|w| w as f32) {
        let fit = draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout.fit;
        let gone = |c: usize| fit.hidden.contains(&c);
        assert!(!gone(result.index()) || gone(province.index()), "at {w} px a column that may hide never shows in the room a hidden kept column left: {:?}", fit.hidden);
        if gone(result.index()) != gone(attackers.index()) {
            one += 1;
            assert!(gone(attackers.index()), "at {w} px where one kept column fits, it is the result, not a figure: {:?}", fit.hidden);
        }
    }
    assert!(one > 0, "some width holds the result but not the losses");
    assert!(l.fit.cols.iter().any(|c| c.column == battle.index()), "the log's name never hides");
    let figured = (300..=600).step_by(10).map(|w| draw(&kit, &m, None, &TableState::default(), body(w as f32, 300.0))).find(|d| d.layout.fit.cols.iter().any(|c| c.column == attackers.index()) && !d.layout.fit.hidden.is_empty()).expect("a width that shows the losses and hides something");
    let row = figured.layout.placed(&RowKey::from("b0")).unwrap();
    assert_eq!(row.height, kit.styles.table.media_row_height.get(TableState::default().choices.density(&m)), "a long name beside figures gives the rows a second line");
    let said: Vec<String> = row.outs.iter().find(|o| o.column == battle.index()).map(|o| o.marks.iter().filter_map(|mk| match mk { crate::layout::Mark::Text { text, .. } => Some(glyphs(text)), _ => None }).collect()).unwrap_or_default();
    assert!(said.first().is_some_and(|first| first.starts_with("17th")), "a name too long even for two lines keeps at least its first word: {said:?}");
    let tip = tooltip(&m, l, &TableTarget::Row(RowKey::from("b0"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Attacker Losses"), "the card gives the folded column");
    let wide = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    assert!(wide.layout.fit.hidden.is_empty(), "with room every column keeps its own cell");
}

#[test]
fn a_long_family_shows_its_first_children_and_a_row_that_shows_all_then_fewer() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Contract").id();
    let width = t.figure("width", "Units", Format::Integer).id();
    t.row("c").label(name, "Contract").value(width, known(4)).branch().open();
    for n in 1..=4 {
        t.row(&format!("c/{n}")).label(name, &format!("Delivery {n}")).value(width, known(1)).parent("c");
    }
    t.row("c/all").label(name, "Show All 4 Events").value(width, Value::NotApplicable(reason("A fold row holds no figure"))).parent("c").shows_more(2);
    t.row("c/fewer").label(name, "Show Fewer Events").value(width, Value::NotApplicable(reason("A fold row holds no figure"))).parent("c").shows_fewer();
    let m = t.build().unwrap().into_model();
    let shown = |d: &Drawn| d.layout.placed.iter().filter(|p| !p.ghost && p.kind == crate::layout::PlacedKind::Row).map(|p| p.key.as_str().to_owned()).collect::<Vec<_>>();
    let click = |state: &TableState, d: &Drawn, key: &str| {
        let target = TableTarget::Row(RowKey::from(key));
        let hit = || Some(widget_core::Hit { target: target.clone(), rect: Rect::default(), local: Point::default() });
        let at = Point::default();
        let (s, _) = TableFamily::reduce(&m, &d.layout, state, &Input::Press { at, over: hit(), button: Button::Primary }, &cx);
        TableFamily::reduce(&m, &d.layout, &s, &Input::Release { at, over: hit(), button: Button::Primary }, &cx).0
    };
    let tile = body(500.0, 400.0);
    let state = TableState::default();
    let folded = draw(&kit, &m, None, &state, tile);
    assert_eq!(shown(&folded), ["c", "c/1", "c/2", "c/all"], "a long family shows its first children, then the row that shows the rest");
    let all = click(&state, &folded, "c/all");
    let unfolded = draw(&kit, &m, None, &all, tile);
    assert_eq!(shown(&unfolded), ["c", "c/1", "c/2", "c/3", "c/4", "c/fewer"], "showing all lists every child and ends with the row that shows fewer");
    let page = body(1600.0, 900.0);
    assert_eq!(shown(&draw(&kit, &m, None, &all, page)), shown(&unfolded), "an expanded page keeps the family as the viewer unfolded it");
    let fewer = click(&all, &unfolded, "c/fewer");
    assert_eq!(shown(&draw(&kit, &m, None, &fewer, tile)), shown(&folded), "showing fewer folds it back");
}

#[test]
fn an_expanded_table_opens_every_group_for_display_and_its_chevrons_still_close_them() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Template").id();
    let width = t.figure("width", "Width", Format::Integer).id();
    t.row("a").label(name, "Infantry").value(width, known(20)).branch();
    t.row("a1").label(name, "Older Infantry").value(width, known(18)).parent("a");
    let m = t.build().unwrap().into_model();
    let rows = |d: &Drawn| d.layout.placed.iter().filter(|p| !p.ghost && p.kind == crate::layout::PlacedKind::Row).count();
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Spent On").id();
    let spent = t.figure("spent", "Spent", Format::Integer).id();
    t.row("b").label(name, "Advisors").value(spent, known(5)).branch();
    t.row("b1").text(name, TextValue::NotRecorded(reason("The recording holds no name for this item."))).value(spent, known(5)).parent("b");
    let blank = t.build().unwrap().into_model();
    let open = TableState { choices: std::sync::Arc::new(Choices { opened: true, ..Choices::default() }), ..TableState::default() };
    assert_eq!(rows(&draw(&kit, &blank, None, &open, body(1600.0, 900.0))), 1, "expanded, a group whose only child would draw nothing, its name unrecorded and its figure its parent's, stays shut rather than opening onto an empty band");
    let state = TableState::default();
    let tile = draw(&kit, &m, None, &state, body(400.0, 200.0));
    assert_eq!(rows(&tile), 1, "a tile keeps the group as the view left it");
    let page = body(1600.0, 900.0);
    let expanded = draw(&kit, &m, None, &state, page);
    assert_eq!(rows(&expanded), 2, "expanded, every group opens");
    assert_eq!(expanded.layout.placed(&RowKey::from("a")).unwrap().open, Some(true), "and its chevron says so");
    let previous = widget_core::family::Previous { model: &m, next: None, state: &state, body: body(400.0, 200.0), layout: tile.layout };
    let grown = TableFamily::relayout(&m, None, &state, page, &cx, previous);
    let placed = grown.placed.iter().filter(|p| !p.ghost && p.kind == crate::layout::PlacedKind::Row).count();
    assert_eq!(placed, 2, "a tile that grows into a page opens every group too, its children laid in, not only a fresh layout");
    let toggle = TableTarget::Toggle(RowKey::from("a"));
    let hit = || Some(widget_core::Hit { target: toggle.clone(), rect: Rect::default(), local: Point::default() });
    let at = Point::default();
    let (s, _) = TableFamily::reduce(&m, &expanded.layout, &state, &Input::Press { at, over: hit(), button: Button::Primary }, &cx);
    let (s, _) = TableFamily::reduce(&m, &expanded.layout, &s, &Input::Release { at, over: hit(), button: Button::Primary }, &cx);
    assert_eq!(rows(&draw(&kit, &m, None, &s, page)), 1, "its chevron still closes it");

    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Equipment").id();
    let width = t.figure("width", "Needed", Format::Integer).id();
    let held = t.figure("held", "In Divisions", Format::Integer).id();
    t.row("g").label(name, "Infantry Equipment").value(width, known(20)).value(held, known(9)).branch();
    t.row("g1").label(name, "Infantry Equipment I").value(width, known(20)).value(held, known(9)).parent("g");
    let same = t.build().unwrap().into_model();
    assert_eq!(rows(&draw(&kit, &same, None, &state, page)), 1, "a group whose children only repeat its facts stays shut on a page");
    let opened = TableState { choices: std::sync::Arc::new(Choices { opened: true, ..Choices::default() }), ..TableState::default() };
    assert_eq!(rows(&draw(&kit, &same, None, &opened, body(700.0, 200.0))), 2, "expanded, every group opens when the whole table fits, even in a pane shorter than a page");
    assert_eq!(rows(&draw(&kit, &same, None, &opened, body(700.0, 40.0))), 1, "and keeps it shut when its rows would not all fit");
    let pane = draw(&kit, &same, None, &opened, body(700.0, 200.0));
    let toggle = TableTarget::Toggle(RowKey::from("g"));
    let over = || Some(widget_core::Hit { target: toggle.clone(), rect: Rect::default(), local: Point::default() });
    let (s, _) = TableFamily::reduce(&same, &pane.layout, &opened, &Input::Press { at, over: over(), button: Button::Primary }, &cx);
    let (s, _) = TableFamily::reduce(&same, &pane.layout, &s, &Input::Release { at, over: over(), button: Button::Primary }, &cx);
    assert_eq!(rows(&draw(&kit, &same, None, &s, body(700.0, 200.0))), 1, "one click on its chevron closes a group the pane opened");
    let st = &kit.styles.table;
    let exact = st.column_head_height + st.row_height.get(scene_style::Density::Normal) + st.child_row_height;
    assert_eq!(rows(&draw(&kit, &same, None, &opened, body(700.0, exact))), 2, "the fit counts the head the table draws and the child's own row height, so a pane exactly that tall opens the group");
    assert_eq!(rows(&draw(&kit, &same, None, &opened, body(700.0, exact - 1.0))), 1, "and a pane a point short keeps it shut");
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Equipment").id();
    let width = t.figure("width", "Needed", Format::Integer).id();
    let held = t.figure("held", "In Divisions", Format::Integer).id();
    let since = t.figure("since", "Since", Format::Integer).id();
    let last = t.figure("last", "Last", Format::Integer).id();
    t.row("g").label(name, "Infantry Equipment").value(width, known(20)).value(held, known(9)).value(since, known(1936)).value(last, known(1941)).branch();
    t.row("g1").label(name, "Infantry Equipment I").value(width, Value::NotApplicable(reason("Needed is counted per type"))).value(held, known(6)).value(since, known(1936)).value(last, known(1941)).parent("g");
    t.row("g2").label(name, "Infantry Equipment II").value(width, Value::NotApplicable(reason("Needed is counted per type"))).value(held, known(3)).value(since, known(1936)).value(last, known(1939)).parent("g");
    let variants = t.build().unwrap().into_model();
    let d = draw(&kit, &variants, None, &state, page);
    assert_eq!(rows(&d), 3, "children that add a fact open their group");
    let cell = |key: &str, column: usize| d.layout.placed(&RowKey::from(key)).unwrap().outs.iter().find(|o| o.column == column).map(|o| o.marks.iter().filter(|m| !m.is_shown()).count());
    assert_eq!((cell("g1", width.index()), cell("g2", width.index())), (Some(0), Some(0)), "a child draws no None filler under a field its parent holds");
    assert_eq!((cell("g1", since.index()), cell("g2", since.index())), (Some(0), Some(0)), "nor a fact every child shares with its parent");
    assert!(cell("g1", last.index()).is_some_and(|marks| marks > 0), "but keeps one that tells it from its siblings, even where it equals its parent's");
    assert!(cell("g1", held.index()).is_some_and(|marks| marks > 0), "and draws the facts it adds");
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Equipment").id();
    let held = t.figure("held", "In Divisions", Format::Integer).id();
    t.row("g").label(name, "Truck").value(held, known(9)).branch();
    t.row("g1").label(name, "Truck").value(held, known(6)).parent("g");
    t.row("g2").label(name, "Truck").value(held, known(3)).parent("g");
    let named = t.build().unwrap().into_model();
    let d = draw(&kit, &named, None, &state, page);
    let cell = |key: &str, column: usize| d.layout.placed(&RowKey::from(key)).unwrap().outs.iter().find(|o| o.column == column).map(|o| o.marks.iter().filter(|m| !m.is_shown()).count());
    assert!(["g1", "g2"].iter().all(|key| cell(key, name.index()).is_some_and(|marks| marks > 0)), "a child named as its parent still draws its name, so no row is blank");

    let mut t = TableBuilder::log(60_759_360, None);
    let date = t.date("date", "Date").id();
    let name = t.text("decision", "Decision").id();
    let status = t.text("status", "Status").id();
    let cost = t.figure("cost", "Cost", Format::Integer).id();
    t.row("d").at(date, 60_759_300).label(name, "Trade ball bearings").label(status, "Taken").value(cost, Value::NotApplicable(reason("A decision taken for free has no cost"))).branch();
    t.row("d/1").at(date, 60_759_304).label(name, "Cancellation effect").label(status, "Cancellation effect").value(cost, Value::NotApplicable(reason("An effect has no cost"))).parent("d");
    t.row("d/2").at(date, 60_759_900).label(name, "Duration changed").label(status, "Changed").value(cost, known(40)).parent("d");
    let log = t.build().unwrap().into_model();
    let d = draw(&kit, &log, None, &TableState { open: std::sync::Arc::new([(RowKey::from("d"), true)].into_iter().collect()), ..TableState::default() }, page);
    let drawn = |key: &str, column: usize| d.layout.placed(&RowKey::from(key)).unwrap().outs.iter().find(|o| o.column == column).map(|o| o.marks.iter().filter(|m| !m.is_shown()).count());
    assert_eq!(drawn("d/1", date.index()), Some(0), "a log's child repeats no day it shares with its event, whatever the hour, though the date leads the row");
    assert_eq!(drawn("d/1", status.index()), Some(0), "nor a word its own name already says");
    assert!(drawn("d/1", name.index()).is_some_and(|marks| marks > 0), "and keeps its name");
    assert!(drawn("d/2", date.index()).is_some_and(|marks| marks > 0), "a later child keeps the day that tells it apart, while the one on its event's day dittoes it");
    assert_eq!(drawn("d/1", cost.index()), Some(0), "and a child's figure that does not apply draws no None filler");

    let mut t = TableBuilder::new(10);
    let name = t.text("name", "Spent On").id();
    let spent = t.figure("spent", "Spent", Format::Integer).id();
    t.row("daily").label(name, "Daily Costs").value(spent, known(40));
    t.row("daily/later").label(name, "Later Cost").value(spent, known(5)).parent("daily").reveal(20);
    t.row("laws").label(name, "Laws").value(spent, known(30));
    t.row("laws/army").label(name, "Army Law").value(spent, known(30)).parent("laws").reveal(5);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &state, page);
    assert_eq!(d.layout.placed(&RowKey::from("daily")).unwrap().open, None, "a group none of whose children draw at this hour has no arrow, open or shut");
    assert_eq!(d.layout.placed(&RowKey::from("laws")).unwrap().open, Some(false), "a group whose only child repeats it keeps a shut arrow that still opens it");
}

#[test]
fn a_column_holding_one_value_on_every_row_is_not_drawn_and_its_fact_is_said_once_in_the_foot() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Government").id();
    let host = t.text("host", "Host").id();
    let crews = t.figure("crews", "Air Crews", Format::Integer).id();
    let legitimacy = t.figure("legitimacy", "Legitimacy", Format::Integer).id();
    let state = t.status("state", "State").keep().id();
    for (i, (government, legitimate)) in [("Poland", 40), ("Norway", 55), ("Netherlands", 61)].into_iter().enumerate() {
        let done = Status { word: TextValue::Known(Text::new("Completed").unwrap()), mark: StatusMark::Fill, tone: Tone::Plain };
        t.row(&format!("g{i}")).label(name, government).label(host, "United Kingdom").value(crews, Value::Zero).value(legitimacy, known(legitimate)).status(state, done);
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(1200.0, 400.0));
    let drawn: Vec<usize> = d.layout.fit.cols.iter().map(|c| c.column).collect();
    assert!(!drawn.contains(&host.index()) && !drawn.contains(&crews.index()) && drawn.contains(&legitimacy.index()), "a column holding one value on every row is not drawn: {drawn:?}");
    assert!(d.layout.fit.hidden.is_empty(), "nor counted as waiting for room");
    let said = crate::layout::foot(&m, &TableState::default()).scope.map(|s| s.text()).unwrap_or_default();
    assert!(said.contains("\u{b7} Host United Kingdom"), "the foot says the value once: {said}");
    assert!(said.contains("\u{b7} Air Crews 0"), "a column of zeros is said once too, never dropped silently: {said}");
    assert!(said.contains("\u{b7} State Completed") && !drawn.contains(&state.index()), "a column the view keeps folds too when every row holds one value: {said}");
    let expanded = TableState { choices: std::sync::Arc::new(crate::choices::Choices { opened: true, ..crate::choices::Choices::default() }), ..TableState::default() };
    let wide: Vec<usize> = draw(&kit, &m, None, &expanded, body(1200.0, 400.0)).layout.fit.cols.iter().map(|c| c.column).collect();
    assert!(wide.contains(&host.index()) && wide.contains(&crews.index()), "expanded, with the room to hold them, a run of one value shows as the columns it is: {wide:?}");
    let said = crate::layout::foot(&m, &expanded).scope.map(|s| s.text()).unwrap_or_default();
    assert!(!said.contains("Host United Kingdom"), "and the foot no longer repeats it: {said}");
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Government").id();
    let host = t.text("host", "Host").id();
    t.row("g0").label(name, "Poland").label(host, "United Kingdom");
    let one = t.build().unwrap().into_model();
    assert!(draw(&kit, &one, None, &TableState::default(), body(1200.0, 400.0)).layout.fit.cols.iter().any(|c| c.column == host.index()), "one row is no run of one value");
}

#[test]
fn a_column_that_applies_to_no_row_leaves_quietly_and_is_not_counted_as_hidden_for_room() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let port = t.text("port", "Port").id();
    let waiting = t.figure("waiting", "Ships Waiting", Format::Integer).id();
    let strength = t.figure("strength", "Strength", Format::Progress).id();
    t.sort(waiting, Direction::Descending);
    for (i, name) in ["Alicante", "Almería", "Barcelona"].iter().enumerate() {
        t.row(&format!("p{i}")).label(port, name).value(waiting, Value::Zero).value(strength, Value::NotApplicable(reason("No ship is under repair")));
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(1200.0, 400.0));
    assert!(d.layout.fit.cols.iter().all(|c| c.column != strength.index()), "the empty column draws no cells");
    assert!(d.layout.fit.hidden.is_empty() && d.layout.more.is_none(), "and with room to spare no +N says a column waits for room: {:?}", d.layout.fit.hidden);
}

#[test]
fn each_lifecycle_state_draws_its_own_shape_whatever_its_tone() {
    let kit = Kit::new();
    let marks = [StatusMark::Outline, StatusMark::Half, StatusMark::Fill, StatusMark::Cross, StatusMark::Dash, StatusMark::Won, StatusMark::Lost];
    let mut t = TableBuilder::new(1);
    let status = t.status("status", "Status").id();
    for (i, &mark) in marks.iter().enumerate() {
        t.row(&format!("r{i}")).status(status, Status { word: TextValue::Known(Text::new(format!("State {i}")).unwrap()), mark, tone: Tone::Positive });
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(400.0, 400.0));
    let shape = |key: &str| {
        let p = d.layout.placed(&RowKey::from(key)).unwrap();
        let out = p.outs.iter().find(|o| o.column == status.index()).unwrap();
        out.marks.iter().filter(|m| !m.is_text() && !m.is_shown()).map(|m| match m {
            Mark::Fill { rect, radius, .. } => format!("fill {}x{} r{}", rect.to.width(), rect.to.height(), radius),
            Mark::Ring { .. } => "ring".to_owned(),
            Mark::Sector { angles, .. } => format!("sector {:.2}..{:.2}", angles.0, angles.1),
            Mark::Line { from, to, .. } => format!("line {:.1},{:.1} {:.1},{:.1}", to.x - from.x, to.y - from.y, 0.0, 0.0),
            other => format!("{other:?}"),
        }).collect::<Vec<_>>()
    };
    let shapes: Vec<Vec<String>> = (0..marks.len()).map(|i| shape(&format!("r{i}"))).collect();
    for i in 0..marks.len() {
        assert!(!shapes[i].is_empty(), "{:?} draws a mark", marks[i]);
        for j in 0..i {
            assert_ne!(shapes[i], shapes[j], "{:?} and {:?} must not look alike", marks[i], marks[j]);
        }
    }
}

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => (-5_000_000i64..5_000_000).prop_map(known),
        1 => Just(Value::Zero),
        1 => Just(Value::NotRecorded(Reason::new("Not recorded here").unwrap())),
        1 => Just(Value::NotApplicable(Reason::new("No navy").unwrap())),
        1 => Just(Value::Pending(Reason::new("Reading").unwrap())),
        1 => (0i64..1000).prop_map(|v| Value::partial(Fixed::integer(i128::from(v)), Reason::new("2 days unread").unwrap(), Bound::AtLeast)),
        1 => (0i64..1000, 0u8..3).prop_map(|(v, s)| Value::partial(Fixed::new(i128::from(v), s).unwrap(), Reason::new("partial").unwrap(), Bound::Partial)),
    ]
}

#[derive(Clone, Debug)]
struct Spec {
    rows: Vec<(Value, Value, String, Option<usize>, bool)>,
    grouped: bool,
    ranked: bool,
    density: u8,
    descending: bool,
}

fn arb_spec(max: usize) -> impl Strategy<Value = Spec> {
    (prop::collection::vec((arb_value(), arb_value(), "[A-Za-zÀ-ÿ ]{0,18}", prop::option::of(0usize..6), any::<bool>()), 0..max), any::<bool>(), any::<bool>(), 0u8..3, any::<bool>())
        .prop_map(|(rows, grouped, ranked, density, descending)| Spec { rows, grouped, ranked, density, descending })
}

fn model_of(s: &Spec) -> TableModel {
    let mut t = TableBuilder::new(7);
    let name = t.who("c", "Country").pinned().id();
    let a = t.figure("a", "Alpha", Format::Integer).bars().id();
    let b = t.figure("b", "Beta", Format::Number(NumberFormat::new(1))).id();
    t.sort(a, if s.descending { Direction::Descending } else { Direction::Ascending });
    if s.ranked {
        t.ranked();
    }
    t.density([scene_style::Density::Compact, scene_style::Density::Normal, scene_style::Density::Comfortable][usize::from(s.density)]);
    let groups: Vec<GroupId> = if s.grouped { (0..3).map(|g| t.group(&format!("g{g}"), TextValue::Known(Text::new(format!("Group {g}")).unwrap()), g)).collect() } else { Vec::new() };
    let keys: Vec<String> = (0..s.rows.len()).map(|i| format!("R{i}")).collect();
    for (i, (va, vb, nm, parent, art)) in s.rows.iter().enumerate() {
        let who = if nm.trim().is_empty() { Who::new(TextValue::NotRecorded(reason("Name unread"))) } else { Who::named(nm) };
        let who = if *art { who.art(Art::new(format!("flag:{i}"), "XX")) } else { who };
        let mut r = t.row(&keys[i]).who(name, who.paint(Paint::Series((i % 20) as u8))).value(a, va.clone()).value(b, vb.clone());
        if let Some(p) = parent.filter(|&p| p < i) {
            r = r.parent(&keys[p]);
        }
        if let Some(g) = groups.get(i % 3).filter(|_| i % 4 == 1) {
            r.group(*g);
        }
    }
    t.build().unwrap().into_model()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn any_model_at_any_size_lays_out_and_draws_the_same_bytes(s in arb_spec(60), w in 1.0f32..1800.0, h in 1.0f32..1200.0, scroll in 0.0f32..4000.0) {
        let kit = Kit::shared();
        let m = model_of(&s);
        let mut state = TableState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        let a = draw(kit, &m, None, &state, body(w, h));
        let b = draw(kit, &model_of(&s), None, &state, body(w, h));
        prop_assert_eq!(&a.patch, &b.patch);
    }

    #[test]
    fn a_missing_value_is_never_drawn_as_a_figure(s in arb_spec(40)) {
        let kit = Kit::shared();
        let m = model_of(&s);
        let d = draw(kit, &m, None, &TableState::default(), body(900.0, 3000.0));
        let reading = TableFamily::drawn(&m, &d.layout);
        for p in d.layout.placed.iter().filter(|p| p.kind == PlacedKind::Row) {
            let row = m.rows.position(&p.key).unwrap();
            for c in [2usize, 3] {
                let v = m.rows.cell(row, c).value().unwrap();
                if m.heading(row) && !m.rows.cell(row, c).applies() {
                    prop_assert!(p.cells().find(|x| x.column == c).is_none_or(|x| x.printed.is_empty()), "a group heading draws no cell that does not apply to it");
                    continue;
                }
                if v.measured().is_none() {
                    let Some(cell) = p.cells().find(|x| x.column == c) else {
                        prop_assert!(m.idle(c) || m.constant(c).is_some() || m.unheld(c).is_some(), "column {} is left out though it holds a reading", c);
                        continue;
                    };
                    prop_assert!(!cell.printed.chars().any(|ch| ch.is_ascii_digit()), "{:?} printed {:?}", v, cell.printed);
                    let key = &m.columns()[c].key;
                    let shown = reading.iter().find(|x| x.subject == p.key.0 && x.fact == **key).map(|x| x.shown);
                    prop_assert!(matches!(shown, Some(widget_core::Shown::Missing | widget_core::Shown::Withheld)), "column {} is reported as {:?} for {:?}", c, shown, v);
                }
            }
        }
    }

    #[test]
    fn sorting_is_a_total_stable_order_with_missing_last(s in arb_spec(60)) {
        let m = model_of(&s);
        let state = TableState::default();
        let keys = sorted_keys(&m, &state);
        let again = sorted_keys(&model_of(&s), &state);
        prop_assert_eq!(&keys, &again);
        let dir = if s.descending { Direction::Descending } else { Direction::Ascending };
        let ordered = order::fresh(&m, None, &std::collections::BTreeMap::new());
        let roots: Vec<usize> = ordered.lines.iter().filter(|l| l.is_row() && l.level == 1).map(|l| l.row as usize).collect();
        let groups: Vec<Option<u16>> = roots.iter().map(|&r| m.rows.info(r).group).collect();
        for w in roots.windows(2).zip(groups.windows(2)) {
            let ((x, y), (gx, gy)) = ((w.0[0], w.0[1]), (w.1[0], w.1[1]));
            if gx != gy {
                continue;
            }
            let (vx, vy) = (m.rows.cell(x, 2).value().unwrap(), m.rows.cell(y, 2).value().unwrap());
            prop_assert!(vx.compare(vy, dir) != std::cmp::Ordering::Greater, "{:?} before {:?}", vx, vy);
            if vx.measured().is_none() {
                prop_assert!(vy.measured().is_none(), "a missing value sorted above a measured one");
            }
        }
    }

    #[test]
    fn the_visible_window_is_the_right_slice_for_any_scroll(n in 0usize..400, scroll in 0.0f32..20_000.0, h in 60.0f32..900.0) {
        let kit = Kit::shared();
        let m = big(n.max(1), 1, None);
        let mut state = TableState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        let d = draw(kit, &m, None, &state, body(800.0, h));
        let keys = sorted_keys(&m, &state);
        let l = &d.layout;
        let lines: Vec<usize> = l.placed.iter().map(|p| p.line).collect();
        for w in lines.windows(2) {
            prop_assert_eq!(w[1], w[0] + 1);
        }
        for p in &l.placed {
            prop_assert_eq!(&p.key, &keys[p.line]);
        }
        let first = lines.first().copied().unwrap_or(0);
        let last = lines.last().copied().unwrap_or(0);
        let geo = &l.panes[0].geo;
        for i in 0..keys.len() {
            let top = geo.top(i) - l.scroll;
            let visible = top + geo.height(i) > 0.0 && top < l.viewport;
            if visible {
                prop_assert!(i >= first && i <= last, "line {} visible but not placed ({}..={})", i, first, last);
            }
        }
    }

    #[test]
    fn every_visible_row_has_one_row_node_whose_cells_speak_their_printed_values(s in arb_spec(40)) {
        let kit = Kit::shared();
        let m = model_of(&s);
        let d = draw(kit, &m, None, &TableState::default(), body(900.0, 4000.0));
        let nodes = d.scene.semantics();
        for p in d.layout.placed.iter().filter(|p| p.kind == PlacedKind::Row) {
            let rows: Vec<_> = nodes.iter().filter(|n| n.role == Role::Row && (n.bounds.y0 - (d.layout.rows_top + p.top - d.layout.scroll)).abs() < 0.5 && n.name == p.name).collect();
            prop_assert_eq!(rows.len(), 1, "row {:?}", p.key);
            let row = m.rows.position(&p.key).unwrap();
            for c in [2usize, 3] {
                let f = compose(&m, row, c, None);
                let Some(cell) = p.cells().find(|x| x.column == c) else {
                    prop_assert!(m.idle(c) || m.constant(c).is_some() || m.unheld(c).is_some(), "column {} is left out though it holds a reading", c);
                    continue;
                };
                let Some(value) = f.item(Field::Value).map(|i| i.text().clone()) else {
                    prop_assert!(m.heading(row) && !m.rows.cell(row, c).applies(), "only a group heading's cell that does not apply holds no fact");
                    continue;
                };
                let value = &value;
                let format = &m.columns()[c].format;
                let measured = f.item(Field::Value).and_then(|i| i.value().cloned()).and_then(|v| v.measured());
                let in_form = d.layout.fit.cols.iter().find(|col| col.column == c).zip(measured).and_then(|(col, v)| widget_core::format::format_shared(v, format, &col.form).ok());
                let shorter = measured.map(|v| widget_core::format::shorter_forms(v, format)).unwrap_or_default();
                prop_assert!(cell.printed == value.drawn || in_form.as_ref() == Some(&cell.printed) || shorter.contains(&cell.printed), "column {} printed {:?}, neither its figure {:?} in the column's form {:?} nor a shorter form", c, cell.printed, value.drawn, in_form);
                prop_assert_eq!(&cell.spoken, &f.speech());
            }
        }
    }

    #[test]
    fn hit_testing_returns_the_cell_under_the_point(s in arb_spec(30), fx in 0.02f32..0.98) {
        let kit = Kit::shared();
        let m = model_of(&s);
        let w = 900.0;
        let d = draw(kit, &m, None, &TableState::default(), body(w, 2000.0));
        let x = w * fx;
        let col = d.layout.fit.cols.iter().find(|c| x >= c.x && x < c.x + c.width);
        for p in d.layout.placed.iter().filter(|p| p.kind == PlacedKind::Row && !p.ghost) {
            let y = d.layout.rows_top + p.top - d.layout.scroll + f32::midpoint(p.height, 0.0);
            if y >= d.layout.rows_top + d.layout.viewport {
                continue;
            }
            let got = d.scene.hit(Point::new(x, y)).and_then(|k| d.picture.target(k));
            match (col, got) {
                (Some(c), Some(Target::Body(TableTarget::Cell(k, gc)))) => {
                    prop_assert_eq!(&k, &p.key);
                    prop_assert_eq!(m.column(&gc), Some(c.column));
                }
                (_, Some(Target::Body(TableTarget::Toggle(k) | TableTarget::Row(k)))) => prop_assert_eq!(&k, &p.key),
                (_, other) => prop_assert!(false, "nothing hit at {:?}: {:?}", p.key, other),
            }
        }
    }

    #[test]
    fn a_one_cell_change_patches_a_small_bounded_number_of_bytes(n in 2usize..60, at in 0usize..60, v in 1i64..900) {
        let kit = Kit::shared();
        let cx = kit.cx();
        let at = at % n;
        let a = big(n, 1, None);
        let b = big(n, 1, Some((at, v)));
        let state = TableState::default();
        let size = body(900.0, 1400.0);
        let mut scene = Scene::new();
        let mut c = a.clone();
        let mut step = |m: &TableModel| {
            let l = TableFamily::layout(m, None, &state, size, &cx);
            let mut out = Out::new();
            TableFamily::marks(m, &l, &state, &cx, &mut out);
            scene.reconcile(out.finish().0, Fades::NONE);
            (scene.patch().bytes(), scene.record_count(), l)
        };
        step(&c);
        let (unchanged, _, laid_before) = step(&c);
        prop_assert_eq!(unchanged, 0);
        let before = sorted_keys(&c, &state);
        let max_before = order::scales(&c, &[2], None)[0].max;
        let was = c.clone();
        c.change(&a.diff(&b)).unwrap();
        let (bytes, records, laid_after) = step(&c);
        let after = sorted_keys(&c, &state);
        let moved = before.iter().zip(&after).filter(|(x, y)| x != y).count();
        let rescaled = if order::scales(&c, &[2], None)[0].max == max_before { 0 } else { n };
        let digits = |m: &TableModel| m.rows.cell(at, 2).value().and_then(Value::measured).map(|f| f.to_string().len());
        let shifted = if digits(&a) == digits(&b) { 0 } else { records * 4 };
        let cost = |m: &TableModel, l: &TableLayout, keep: &dyn Fn(&RowKey) -> bool| {
            let mut out = Out::new();
            TableFamily::marks(m, l, &state, &cx, &mut out);
            let all = out.finish().0;
            let mut rest = l.clone();
            rest.placed.retain(|p| keep(&p.key));
            let mut out = Out::new();
            TableFamily::marks(m, &rest, &state, &cx, &mut out);
            let kept = out.finish().0;
            let (records, marks) = (all.record_count() - kept.record_count(), all.mark_count() - kept.mark_count());
            let rows = l.placed.len() - rest.placed.len();
            (records, records + records / 4 + 2 * marks + 2 * rows)
        };
        let (entered_records, entered_order) = cost(&c, &laid_after, &|k| laid_before.placed.iter().any(|q| &q.key == k));
        let (_, left_order) = cost(&was, &laid_before, &|k| laid_after.placed.iter().any(|q| &q.key == k));
        let entering = entered_records * 64 + (entered_order + left_order) * 4;
        let passed: Vec<&RowKey> = before.iter().zip(&after).filter(|(x, y)| x != y).map(|(_, y)| y).collect();
        let (_, passed_order) = cost(&c, &laid_after, &|k| !passed.contains(&k));
        let repainted = passed_order * 4;
        let bound = 1024 + moved * 320 + rescaled * 64 + shifted + entering + repainted;
        prop_assert!(bytes <= bound, "one changed value patched {} bytes; {} rows moved, {} bars rescaled, {} bytes for rows entering and leaving the placed window, {} bytes for the paint order of rows that changed place", bytes, moved, rescaled, entering, repainted);
        prop_assert_eq!(after, sorted_keys(&b, &state));
    }

    #[test]
    fn a_model_delta_takes_any_table_to_any_other(a in arb_spec(30), b in arb_spec(30)) {
        let (ma, mb) = (model_of(&a), model_of(&b));
        let d = ma.diff(&mb);
        let back = TableModelDelta::from_bytes(&d.to_bytes()).unwrap();
        prop_assert_eq!(&back, &d);
        let mut c = ma;
        c.change(&back).unwrap();
        prop_assert_eq!(&c, &mb);
        prop_assert_eq!(sorted_keys(&c, &TableState::default()), sorted_keys(&mb, &TableState::default()));
        prop_assert_eq!(TableModel::from_bytes(&mb.to_bytes()).unwrap(), mb);
    }
}

fn arb_choices() -> impl Strategy<Value = Choices> {
    (0usize..6, prop::collection::vec(any::<bool>(), 3), prop::collection::vec(prop::option::of(40u16..=1000), 3), prop::option::of(any::<bool>()), 0usize..4, 0usize..4, prop::option::of(any::<bool>())).prop_map(
        |(arrangement, hide, widths, names, density, bars, rank)| {
            let keys = ["c", "a", "b"];
            let orders = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
            let order: Vec<std::sync::Arc<str>> = orders[arrangement].iter().map(|&k| std::sync::Arc::from(keys[k])).collect();
            let columns = keys
                .iter()
                .enumerate()
                .map(|(k, key)| (std::sync::Arc::from(*key), ColumnChoice { shown: hide[k].then_some(false), names: if k == 0 { names } else { None }, width: widths[k] }))
                .collect();
            Choices {
                density: [Some(scene_style::Density::Compact), Some(scene_style::Density::Normal), Some(scene_style::Density::Comfortable), None][density],
                bars: [Some(BarsMode::Off), Some(BarsMode::Sorted), Some(BarsMode::All), None][bars],
                rank,
                order: order.into(),
                columns: std::sync::Arc::new(columns),
                inherited: widget_models::table::Inherited::default(),
                opened: false,
            }
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn a_widgets_choices_never_change_a_cells_value_and_never_clip_a_figure(s in arb_spec(30), choices in arb_choices()) {
        let kit = Kit::shared();
        let m = model_of(&s);
        let plain = draw(kit, &m, None, &TableState::default(), body(3000.0, 4000.0));
        let state = TableState { choices: std::sync::Arc::new(choices.clone()), ..TableState::default() };
        let chosen = draw(kit, &m, None, &state, body(3000.0, 4000.0));
        let shown: Vec<usize> = chosen.layout.fit.cols.iter().map(|c| c.column).collect();
        prop_assert_eq!(&shown, &crate::fit::kept(&m, &choices).0, "the columns shown are the chosen ones in the chosen order, less those holding nothing that applies or nothing recorded");
        prop_assert!(!shown.is_empty(), "the first column can never be hidden");
        for p in chosen.layout.placed.iter().filter(|p| p.kind == PlacedKind::Row) {
            let q = plain.layout.placed(&p.key).unwrap();
            for cell in p.cells() {
                let before = cell_of(q, cell.column);
                prop_assert_eq!(&cell.spoken, &before.spoken, "column {} of {:?} spoke another value", cell.column, p.key);
            }
            for c in [2usize, 3].into_iter().filter(|c| shown.contains(c)) {
                for mark in marks_of(p, c) {
                    if let Mark::Text { text, .. } = mark {
                        prop_assert!(!text.truncated, "a figure in column {} of {:?} was cut at width {:?}", c, p.key, chosen.layout.fit.cols.iter().find(|x| x.column == c).map(|x| x.width));
                    }
                }
            }
        }
    }
}

#[test]
fn row_height_bars_and_rank_follow_the_widgets_choices() {
    let kit = Kit::new();
    let st = &kit.styles.table;
    let m = big(60, 1, None);
    let with = |choices: Choices| draw(&kit, &m, None, &TableState { choices: std::sync::Arc::new(choices), ..TableState::default() }, body(900.0, 600.0)).layout;
    let plain = with(Choices::default());
    let chosen = |layout: &TableLayout, density| layout.panes[0].geo.base <= st.row_height.get(density) && layout.panes[0].geo.base > st.row_height.get(density) - st.row_height.get(scene_style::Density::Normal) + st.row_height.get(scene_style::Density::Compact);
    assert!(chosen(&plain, scene_style::Density::Normal), "a list that scrolls keeps its density's row height, less only the whole pixels it gives up to tile");
    let bars: Vec<usize> = plain.fit.cols.iter().filter(|c| c.bars).map(|c| c.column).collect();
    assert!(plain.fit.rank_w > 0.0 && !plain.fit.markers, "the view's own defaults: ranked, rank changes off");
    assert_eq!(bars, [2], "by default only the sorted column draws its bars");
    let comfortable = with(Choices { density: Some(scene_style::Density::Comfortable), ..Choices::default() });
    assert!(chosen(&comfortable, scene_style::Density::Comfortable) && comfortable.panes[0].geo.base > plain.panes[0].geo.base);
    assert_eq!(comfortable.density, scene_style::Density::Comfortable);
    let quiet = with(Choices { bars: Some(BarsMode::Off), rank: Some(false), ..Choices::default() });
    assert!(quiet.fit.cols.iter().all(|c| !c.bars), "bars off draws no bar under any figure");
    assert!(quiet.fit.rank_w > 0.0 && !quiet.fit.markers, "a ranked table keeps its rank without its changes");
    let every = with(Choices { bars: Some(BarsMode::All), ..Choices::default() });
    assert!(every.fit.cols.iter().filter(|c| c.bars).count() > 1, "every column with bars draws them");
    let changes = with(Choices { rank: Some(true), ..Choices::default() });
    assert!(changes.fit.markers, "rank changes on shows the rank triangles");
    let unranked = tree();
    let ranked = draw(&kit, &unranked, None, &TableState { choices: std::sync::Arc::new(Choices { rank: Some(true), ..Choices::default() }), ..TableState::default() }, body(600.0, 400.0)).layout;
    assert_eq!(ranked.fit.rank_w, 0.0, "a table the view leaves unranked is never ranked by the rank changes switch");
    let global = widget_models::table::Inherited { density: Some(scene_style::Density::Compact), bars: Some(BarsMode::Off), rank: Some(true) };
    let follows = with(Choices { inherited: global, ..Choices::default() });
    assert_eq!(follows.density, scene_style::Density::Compact, "a table with no choice of its own draws Settings › Widgets");
    assert!(follows.fit.cols.iter().all(|c| !c.bars) && follows.fit.markers, "the global bars and rank changes reach it");
    let own = with(Choices { inherited: global, density: Some(scene_style::Density::Comfortable), bars: Some(BarsMode::All), rank: Some(false), ..Choices::default() });
    assert_eq!(own.density, scene_style::Density::Comfortable, "the widget's own choice wins over the global");
    assert!(own.fit.cols.iter().filter(|c| c.bars).count() > 1 && !own.fit.markers);
}

#[test]
fn dragging_a_headers_edge_sets_its_columns_width_and_a_figure_column_never_narrows_past_its_figures() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = big(6, 1, None);
    let state = TableState::default();
    let d = draw(&kit, &m, None, &state, body(1200.0, 400.0));
    let col = d.layout.fit.cols.iter().find(|c| c.column == 2).unwrap().clone();
    let fitted = col.width - col.lead - col.trail;
    let edge = TableTarget::Edge(m.columns()[2].key.clone());
    let head = d.layout.heads.iter().find(|h| h.column == 2).unwrap().rect;
    let over = d.scene.hit(Point::new(head.x1, f32::midpoint(head.y0, head.y1))).and_then(|k| d.picture.target(k));
    assert_eq!(over, Some(Target::Body(edge.clone())), "the header's right edge is a drag target");
    let hit = |at: f32| Some(widget_core::Hit { target: edge.clone(), rect: Rect::default(), local: Point::new(at, 0.0) });
    let (s, intents) = TableFamily::reduce(&m, &d.layout, &state, &Input::Press { at: Point::new(500.0, 10.0), over: hit(500.0), button: Button::Primary }, &cx);
    assert!(intents.is_empty() && s.resizing.is_some(), "the press starts a resize");
    let (released, _) = TableFamily::reduce(&m, &d.layout, &s, &Input::Release { at: Point::new(540.0, 10.0), over: None, button: Button::Primary }, &cx);
    assert_eq!(released.choices.column("v0").width, Some((fitted + 40.0).round() as u16), "a quick drag uses the release position even if the last move was coalesced");
    let (left, _) = TableFamily::reduce(&m, &d.layout, &s, &Input::Leave, &cx);
    let (returned, _) = TableFamily::reduce(&m, &d.layout, &left, &Input::Move { at: Point::new(600.0, 10.0), over: None }, &cx);
    assert_eq!(returned.choices, state.choices, "a lost pointer cannot resize the column on re-entry");
    let (s, _) = TableFamily::reduce(&m, &d.layout, &s, &Input::Move { at: Point::new(560.0, 10.0), over: None }, &cx);
    assert_eq!(s.choices.column("v0").width, Some((fitted + 60.0).round() as u16), "the width follows the pointer");
    for input in [Input::Focus { on: false }, Input::Leave, Input::Release { at: Point::new(500.0, 10.0), over: hit(500.0), button: Button::Primary }] {
        let (cancelled, _) = TableFamily::reduce(&m, &d.layout, &s, &input, &cx);
        assert!(cancelled.resizing.is_none() && cancelled.choices == state.choices, "abandoning a drag or returning to its starting point restores automatic sizing");
    }
    let (s, _) = TableFamily::reduce(&m, &d.layout, &s, &Input::Release { at: Point::new(560.0, 10.0), over: None, button: Button::Primary }, &cx);
    assert!(s.resizing.is_none());
    let wide = draw(&kit, &m, None, &s, body(1200.0, 400.0));
    let after = wide.layout.fit.cols.iter().find(|c| c.column == 2).unwrap();
    assert_eq!(after.width - after.lead - after.trail, (fitted + 60.0).round(), "the column is drawn at its set width and does not grow with spare room");
    let (s, _) = TableFamily::reduce(&m, &wide.layout, &s, &Input::Press { at: Point::new(500.0, 10.0), over: hit(500.0), button: Button::Primary }, &cx);
    let (s, _) = TableFamily::reduce(&m, &wide.layout, &s, &Input::Move { at: Point::new(-2000.0, 10.0), over: None }, &cx);
    assert_eq!(s.choices.column("v0").width, Some(kit.styles.table.column_min_width as u16), "a drag stops at the narrowest width a column may be set to");
    let narrow = draw(&kit, &m, None, &s, body(1200.0, 400.0));
    let squeezed = narrow.layout.fit.cols.iter().find(|c| c.column == 2).unwrap();
    assert!(squeezed.width - squeezed.lead - squeezed.trail >= crate::fit::natural(&m, 2, Some(2), &cx), "a figure column is never set narrower than its widest figure");
    assert_eq!(s.choices.fitted(), Choices::default(), "fit all columns forgets every set width");

    let last = d.layout.heads.last().unwrap();
    let key = m.columns()[last.column].key.clone();
    let choices = Choices::default().with_column(&key, |column| column.width = Some(180));
    let manual = TableState { choices: choices.into(), ..TableState::default() };
    let fitted = draw(&kit, &m, None, &manual, body(420.0, 400.0));
    assert!(fitted.layout.heads.iter().any(|h| h.column == last.column), "an explicitly widened column stays accessible when the automatic columns give way");
}

#[test]
fn names_beside_a_flag_follow_the_columns_choice_and_the_spoken_name_never_changes() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let side = t.flags("side", "Side").id();
    let n = t.figure("n", "Battles", Format::Integer).id();
    t.row("ITA").who(who, Who::named("Italy").art(Art::new("flag:ITA", "ITA"))).flags(side, vec![Who::named("Germany").art(Art::new("flag:GER", "GER"))]).value(n, known(3)).country("ITA");
    let m = t.build().unwrap().into_model();
    let texts_in = |state: &TableState, column: usize| -> Vec<String> {
        let d = draw(&kit, &m, None, state, body(900.0, 300.0));
        let p = d.layout.placed(&RowKey::from("ITA")).unwrap();
        marks_of(p, column).into_iter().filter_map(|mk| if let Mark::Text { text, .. } = mk { Some(glyphs(text)) } else { None }).collect()
    };
    let plain = TableState::default();
    assert_eq!(texts_in(&plain, who.index()), ["Italy"], "a country column names its country by default");
    assert_eq!(texts_in(&plain, side.index()), ["Germany"], "a column of one flag a row names its country beside it by default, as a country column does");
    let menu = crate::menu_of(&m, &plain);
    assert_eq!(menu.columns.iter().map(|c| (c.key.to_string(), c.names)).collect::<Vec<_>>(), [("country".to_owned(), Some(true)), ("side".to_owned(), Some(true)), ("n".to_owned(), None)], "names are offered for the country column and flag columns only");
    let swapped = TableState { choices: std::sync::Arc::new(Choices::default().named_as(&m.columns()[who.index()].key, false).named_as(&m.columns()[side.index()].key, false)), ..TableState::default() };
    assert!(texts_in(&swapped, who.index()).is_empty(), "flag only, by the player's choice");
    assert!(texts_in(&swapped, side.index()).is_empty(), "and the flag column likewise");
    let d = draw(&kit, &m, None, &swapped, body(900.0, 300.0));
    let p = d.layout.placed(&RowKey::from("ITA")).unwrap();
    assert_eq!(cell_of(p, who.index()).printed, "Italy", "a flag shown alone still speaks its country");
    let first = crate::menu_of(&m, &plain);
    let moved = first.moved("n", -1);
    assert_eq!(moved.order.iter().map(|k| k.to_string()).collect::<Vec<_>>(), ["country", "n", "side"]);
    let back = crate::menu_of(&m, &TableState { choices: std::sync::Arc::new(moved), ..TableState::default() }).moved("n", 1);
    assert!(back.order.is_empty(), "moving a column back to the view's order stores no order");
    assert!(!crate::menu_of(&m, &TableState { choices: std::sync::Arc::new(back), ..TableState::default() }).order_changed);
    assert_eq!(first.placed("n", 0).order.iter().map(|k| k.to_string()).collect::<Vec<_>>(), ["country", "n", "side"], "a column dragged to the top stays below the columns that are always shown");
    let mut t = TableBuilder::new(1);
    let deal = t.text("deal", "Deal").id();
    let sides = t.flags("sides", "Sides").id();
    t.row("d0").label(deal, "Peace").flags(sides, vec![Who::named("Germany").art(Art::new("flag:GER", "GER")), Who::named("Poland").art(Art::new("flag:POL", "POL"))]);
    let pair = t.build().unwrap().into_model();
    let named = |state: &TableState| {
        let d = draw(&kit, &pair, None, state, body(1200.0, 300.0));
        marks_of(d.layout.placed(&RowKey::from("d0")).unwrap(), sides.index()).into_iter().filter_map(|mk| if let Mark::Text { text, .. } = mk { Some(glyphs(text)) } else { None }).collect::<Vec<_>>()
    };
    let opened = TableState { choices: std::sync::Arc::new(Choices { opened: true, ..Choices::default() }), ..TableState::default() };
    assert!(named(&opened).iter().any(|s| s.contains("Germany")), "expanded with room, flags of several countries are named beside them: {:?} (a tile draws {:?})", named(&opened), named(&TableState::default()));
}

#[test]
fn an_optional_column_starts_hidden_and_shows_when_switched_on() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let total = t.figure("total", "Total Score", Format::Integer).short("Score").id();
    let air = t.figure("air", "Air", Format::Integer).optional().id();
    t.row("ITA").who(who, Who::named("Italy")).value(total, known(30)).value(air, known(4));
    let m = t.build().unwrap().into_model();
    let plain = TableState::default();
    let menu = crate::menu_of(&m, &plain);
    assert_eq!(menu.columns.iter().map(|c| (c.key.to_string(), c.shown, c.locked)).collect::<Vec<_>>(), [("country".to_owned(), true, true), ("total".to_owned(), true, false), ("air".to_owned(), false, false)], "the recording's optional column is listed, off");
    let shown = |state: &TableState| draw(&kit, &m, None, state, body(900.0, 300.0)).layout.fit.cols.iter().map(|c| c.column).collect::<Vec<_>>();
    assert_eq!(shown(&plain), [who.index(), total.index()]);
    let on = TableState { choices: std::sync::Arc::new(menu.shown(&m.columns()[air.index()].key, true)), ..TableState::default() };
    assert_eq!(shown(&on), [who.index(), total.index(), air.index()], "switched on, it is drawn");
    let off = crate::menu_of(&m, &on).shown(&m.columns()[air.index()].key, false);
    assert_eq!(off.column(&m.columns()[air.index()].key).shown, Some(false), "switched back off, the choice is kept, so an expanded table leaves it off too");
    let expanded = |choices: Choices| TableState { choices: std::sync::Arc::new(Choices { opened: true, ..choices }), ..TableState::default() };
    assert_eq!(shown(&expanded(Choices::default())), [who.index(), total.index(), air.index()], "expanded, an optional column nobody switched off is drawn, since the widget holds it");
    assert_eq!(shown(&expanded(off)), [who.index(), total.index()], "and one the reader switched off stays off");
    assert!(!expanded(Choices::default()).saved().choices.opened, "being expanded is never saved with the table's choices");
}

#[test]
fn an_expanded_table_hides_optional_columns_for_room_before_it_scrolls() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let total = t.figure("total", "Total Score", Format::Integer).id();
    let extra: Vec<_> = (0..6).map(|i| t.figure(&format!("extra{i}"), &format!("Optional Measure {i}"), Format::Integer).optional().id()).collect();
    let mut row = t.row("ITA");
    row = row.who(who, Who::named("Italy")).value(total, known(30));
    for &e in &extra {
        row = row.value(e, known(123_456));
    }
    let m = t.build().unwrap().into_model();
    let opened = TableState { choices: std::sync::Arc::new(Choices { opened: true, ..Choices::default() }), ..TableState::default() };
    for width in [320.0, 600.0, 900.0] {
        let drawn = draw(&kit, &m, None, &opened, body(width, 600.0));
        let fit = &drawn.layout.fit;
        assert!(fit.content <= fit.room + 1.0, "at {width} the optional columns hide for room rather than scroll: content {} room {} hidden {:?}", fit.content, fit.room, fit.hidden);
    }
}

fn copy_of(m: &TableModel, l: &TableLayout, state: &TableState, kit: &Kit) -> Vec<Intent> {
    let ctrl_c = Input::Key { nav: Nav::Char('c'), mods: Mods { ctrl: true, ..Mods::default() }, time_ms: 0 };
    TableFamily::reduce(m, l, state, &ctrl_c, &kit.cx()).1
}

fn cell_of<'a>(p: &'a Placed, column: usize) -> &'a Spoken {
    p.cells().find(|c| c.column == column).unwrap()
}

fn marks_of(p: &Placed, column: usize) -> Vec<&Mark> {
    p.all_marks().filter(|(tag, _)| usize::from(*tag) == column).map(|(_, m)| m).collect()
}

#[test]
fn a_rows_buttons_show_on_hover_in_room_kept_at_rest_and_a_row_whose_click_acts_shows_the_cue() {
    let kit = Kit::new();
    for log in [false, true] {
        let mut t = TableBuilder::new(1);
        let date = log.then(|| t.date("d", "Date").id());
        let (text, who) = if log { (Some(t.text("t", "Battle").id()), None) } else { (None, Some(t.who("t", "Template").id())) };
        let n = t.figure("n", "Fielded", Format::Integer).id();
        for (key, title) in [("a", "Brigada de Montaña de Infantería"), ("b", "Army HQ"), ("c", "Cavalry")] {
            let r = t.row(key).value(n, known(3));
            let r = match date { Some(d) => r.date(d, known(60_759_360)), None => r };
            let r = match (text, who) {
                (Some(c), _) => r.label(c, title),
                (_, Some(c)) => r.who(c, Who::named(title)),
                _ => r,
            };
            match key {
                "a" => {
                    r.detail("template", "Division Designer", "a").collect("compare", "templates");
                }
                "c" => {
                    r.detail("template", "Division Designer", "c");
                }
                _ => {}
            }
        }
        let name = text.map_or_else(|| who.map_or(0, |c| c.index()), |c| c.index());
        let m = t.build().unwrap().into_model();
        let at_rest = draw(&kit, &m, None, &TableState::default(), body(480.0, 200.0));
        let mut hovered = TableState::default();
        hovered.list.hover = Some(TableTarget::Row(RowKey::from("a")));
        let hot = draw(&kit, &m, None, &hovered, body(480.0, 200.0));
        let words = |d: &Drawn| marks_of(placed_row(d, "a"), name).into_iter().filter_map(|m| if let Mark::Text { origin, text, .. } = m { Some((origin.x, glyphs(text))) } else { None }).collect::<Vec<_>>();
        assert_eq!(words(&at_rest), words(&hot), "log {log}: the name keeps its place and words when the row is hovered");
        let icons = |d: &Drawn, key: &str| placed_row(d, key).all_marks().filter_map(|(_, m)| if let Mark::Icon { rect, .. } = m { Some(rect.x0) } else { None }).collect::<Vec<_>>();
        assert!(icons(&at_rest, "a").is_empty(), "log {log}: a row's buttons wait for hover or focus");
        assert_eq!(icons(&hot, "a").len(), 1, "log {log}: and its compare button shows then");
        assert!(icons(&hot, "a").iter().all(|&x| words(&hot).iter().all(|(x0, _)| *x0 < x)), "log {log}: after the name, in room the name kept at rest");
        let cued = |d: &Drawn, key: &str| texts(placed_row(d, key)).iter().any(|t| t == widget_core::paint::DRILL_CUE);
        assert_eq!((cued(&at_rest, "a"), cued(&at_rest, "b"), cued(&at_rest, "c")), (true, false, true), "log {log}: a row whose click opens its details shows the cue at rest, and one whose click does nothing shows none");
        let mut over_c = TableState::default();
        over_c.list.hover = Some(TableTarget::Row(RowKey::from("c")));
        assert!(icons(&draw(&kit, &m, None, &over_c, body(480.0, 200.0)), "c").is_empty(), "log {log}: a row's click opens its details, with no button for it");
        assert!(!placed_row(&at_rest, "b").all_marks().any(|(_, m)| matches!(m, Mark::Icon { .. })), "log {log}: a row without actions draws none");
    }
}

#[test]
fn a_rows_cue_sits_in_its_name_columns_action_room_and_costs_no_more_than_a_button() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let who = t.who("t", "Template").id();
    let n = t.figure("n", "Fielded", Format::Integer).id();
    t.row("both").who(who, Who::named("Brigada de Infantería")).value(n, known(3)).detail("template", "Division Designer", "both").collect("compare", "templates");
    t.row("opens").who(who, Who::named("Armored-Division")).value(n, known(2)).detail("template", "Division Designer", "opens");
    t.row("compares").who(who, Who::named("Army HQ")).value(n, known(1)).collect("compare", "templates");
    t.row("plain").who(who, Who::named("Cavalry")).value(n, known(0));
    let m = t.build().unwrap().into_model();
    let room = |key: &str| crate::layout::actions_width(&m, m.rows.position(&RowKey::from(key)).unwrap(), &cx);
    let (button, cue) = (crate::layout::action_width(&cx), widget_core::paint::drill_cue_width(&cx));
    assert_eq!(room("both"), button.max(cue), "a row that opens and compares keeps its compare button's room, and its cue rests inside it");
    assert!(room("opens") == cue && cue < button, "a row whose click is its only action keeps only the cue's room, less than a button: {cue} against {button}");
    assert_eq!((room("compares"), room("plain")), (button, 0.0));
    let d = draw(&kit, &m, None, &TableState::default(), body(480.0, 220.0));
    assert!((d.layout.fit.room - d.layout.panes[0].width).abs() < 0.5, "with a name column to hold it, the row end keeps no room for the cue");
    let cued = |key: &str| texts(placed_row(&d, key)).iter().any(|t| t == widget_core::paint::DRILL_CUE);
    assert_eq!(["both", "opens", "compares", "plain"].map(cued), [true, true, false, false]);
}

#[test]
fn a_kept_status_keeps_its_word_beside_its_mark_at_every_width() {
    let kit = Kit::new();
    let mut t = TableBuilder::log(100, None);
    let date = t.date("d", "Date").id();
    let battle = t.text("b", "Battle").width(Width::Wide).id();
    let result = t.status("r", "Result").keep().widest(&["Won", "Lost"]).id();
    let others: Vec<_> = ["Province", "Attackers", "Defenders", "Attacker Lost", "Defender Lost", "Days"].iter().enumerate().map(|(i, label)| t.figure(&format!("f{i}"), label, Format::Integer).id()).collect();
    for (key, name) in [("a", "17th Battle of Cataluña"), ("b", "16th Battle of Cataluña"), ("c", "15th Battle of Cataluña")] {
        let mut r = t.row(key).date(date, known(60_759_360)).label(battle, name).status(result, Status { word: TextValue::Known(Text::new("Won").unwrap()), mark: StatusMark::Won, tone: Tone::Positive }).detail("battle", "Land Battle", key);
        for &c in &others {
            r = r.value(c, known(3));
        }
    }
    let m = t.build().unwrap().into_model();
    for w in (220..=520).step_by(20).map(|w| w as f32) {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 220.0));
        let row = placed_row(&d, "a");
        let shown = d.layout.fit.cols.iter().any(|c| c.column == result.index());
        if shown {
            let said = marks_of(row, result.index()).into_iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(glyphs(text)) } else { None }).collect::<Vec<_>>().join(" ");
            assert!(said.contains("Won"), "at {w} px the result keeps its word beside its mark: {said:?}");
        } else {
            let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("a"))).unwrap();
            assert!(tip.rows.iter().any(|r| r.label == "Result"), "at {w} px a hidden result is in the hover card: {:?}", tip.rows);
        }
    }

    let mut t = TableBuilder::log(60_823_986, None);
    let date = t.date("d", "Date").keep().id();
    let unit = t.who("u", "Unit").keep().id();
    let event = t.status("e", "Result").keep().id();
    let places: Vec<_> = ["Province", "Front", "Army"].iter().enumerate().map(|(i, label)| t.text(&format!("p{i}"), label).id()).collect();
    let rows = [("a", "62a Columna de Arvenia Sur", "Defender Won"), ("b", "Comandancia General de Borvia", "Attacker Won"), ("c", "1a Columna de Jinetes", "Lost")];
    for (k, (key, name, word)) in rows.iter().enumerate() {
        let mut r = t.row(key).hour(60_823_000 - k as i32 * 400).at(date, 60_823_000 - k as i32 * 400).who(unit, Who::named(name).art(Art::new("unit:inf", "INF"))).status(event, Status { word: TextValue::Known(Text::new(*word).unwrap()), mark: StatusMark::Fill, tone: Tone::Plain });
        for (i, &p) in places.iter().enumerate() {
            r = r.label(p, &format!("{name} {i}"));
        }
    }
    let m = t.build().unwrap().into_model();
    for w in [272.0, 300.0, 340.0] {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 220.0));
        assert!(d.layout.fit.cols.iter().any(|c| c.column == event.index()), "at {w} px a log keeps what happened, the last thing its rows give up: {:?}", d.layout.fit);
        assert!(d.layout.fit.content <= d.layout.fit.room + 0.5, "at {w} px the kept columns fit without scrolling");
        for (key, name, word) in rows {
            let texts = |column: usize| marks_of(placed_row(&d, key), column).into_iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(glyphs(text)) } else { None }).collect::<Vec<_>>().join(" ");
            assert_eq!(texts(event.index()), word, "at {w} px row {key} says what happened in whole words, never a first word cut short");
            let named = texts(unit.index());
            assert!(named.is_empty() || name.starts_with(named.trim_end_matches('\u{2026}')), "at {w} px row {key} names its unit by its opening words or leaves it to its picture, never a word from its middle: {named:?}");
        }
    }
}

#[test]
fn a_log_s_disclosure_lane_takes_no_date_column_width_and_its_child_indent_only_an_open_row_s() {
    let kit = Kit::new();
    let cx = kit.cx();
    let log = |branches: bool| {
        let mut t = TableBuilder::log(60_823_986, None);
        let date = t.date("d", "Date").keep().id();
        let name = t.who("n", "Decision").keep().id();
        let state = t.status("s", "Status").keep().id();
        let word = |w: &str| Status { word: TextValue::Known(Text::new(w).unwrap()), mark: StatusMark::Fill, tone: Tone::Plain };
        for k in 0..3 {
            let at = 60_823_000 - k * 400;
            let r = t.row(&format!("d{k}")).hour(at).at(date, at).who(name, Who::named(&format!("Trade ball bearings {k}"))).status(state, word("Taken"));
            if branches {
                r.branch();
                t.row(&format!("d{k}/0")).parent(&format!("d{k}")).hour(at).at(date, at + 30).who(name, Who::named("Duration changed")).status(state, word("Changed"));
            }
        }
        (t.build().unwrap().into_model(), date.index(), name.index())
    };
    let widths = |m: &TableModel, shown: &[usize]| {
        let placed: Vec<usize> = (0..m.len()).collect();
        let fit = crate::fit::fit(m, (1.0, (0.0, 0.0)), None, (&placed, shown), (&crate::choices::Choices::default(), &crate::fit::Held::new()), &cx);
        move |column: usize| fit.cols.iter().find(|c| c.column == column).map(|c| c.width).unwrap()
    };
    let (plain, _, _) = log(false);
    let (m, date, name) = log(true);
    let parents: Vec<usize> = (0..m.len()).filter(|&r| m.rows.info(r).parent.is_none()).collect();
    let every: Vec<usize> = (0..m.len()).collect();
    let (closed, open) = (widths(&m, &parents), widths(&m, &every));
    let flat = widths(&plain, &(0..plain.len()).collect::<Vec<_>>());
    assert_eq!((closed(date), open(date)), (flat(date), flat(date)), "a log's disclosure and its children's indent take no width from its date column");
    let lane = kit.styles.table.tree_indent;
    assert!((open(name) - closed(name) - lane).abs() < 0.5, "the name column holds the disclosure, and one more lane only while a row is open: {} closed, {} open", closed(name), open(name));
}

#[test]
fn at_compact_width_a_row_s_buttons_take_no_room_at_rest_and_cover_no_name_on_hover() {
    let kit = Kit::new();
    let mut t = TableBuilder::log(100, None);
    let date = t.date("d", "Date").keep().id();
    let battle = t.text("b", "Battle").keep().id();
    let result = t.status("r", "Result").keep().id();
    for (k, (key, name, word)) in [("a", "17th Battle of Cataluña", "Won"), ("b", "16th Battle of Aragón", "Lost")].into_iter().enumerate() {
        t.row(key).date(date, known(60_759_360 - k as i64 * 24)).label(battle, name).status(result, Status { word: TextValue::Known(Text::new(word).unwrap()), mark: StatusMark::Won, tone: Tone::Positive }).detail("battle", "Land Battle", key).collect("compare", "battles").branch();
        t.row(&format!("{key}/0")).parent(key).date(date, known(60_759_400)).label(battle, "Reinforced").status(result, Status { word: TextValue::Known(Text::new("Changed").unwrap()), mark: StatusMark::Dot, tone: Tone::Plain });
    }
    let m = t.build().unwrap().into_model();
    let mut hovered = TableState::default();
    hovered.list.hover = Some(TableTarget::Row(RowKey::from("a")));
    let compact = draw(&kit, &m, None, &hovered, body(300.0, 200.0));
    assert!(compact.layout.fit.buttons_over, "below the compact width the buttons keep no room at rest: {} {:?}", kit.styles.frame.compact_width, compact.layout.fit.cols.iter().map(|c| (c.column, c.width)).collect::<Vec<_>>());
    let (button, _) = placed_row(&compact, "a").collect.expect("the hovered row shows its compare button");
    let name_end = marks_of(placed_row(&compact, "a"), battle.index()).into_iter().filter_map(|m| if let Mark::Text { origin, text, .. } = m { Some(origin.x + text.width) } else { None }).fold(0.0, f32::max);
    assert!(name_end <= button.x0 + 0.5, "on hover the name ends before the button, which covers no word of it: {name_end} against {button:?}");
    assert!(!draw(&kit, &m, None, &hovered, body(600.0, 200.0)).layout.fit.buttons_over, "from the compact width up the buttons keep their room");
}

fn placed_row<'a>(d: &'a Drawn, key: &str) -> &'a Placed {
    d.layout.placed(&RowKey::from(key)).unwrap()
}

#[test]
fn win_rate_sorts_and_ranks_by_the_exact_rate_and_withholds_it_for_incomplete_results() {
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Commander").id();
    let rate = t.win_rate("rate", "Win rate").id();
    t.sort(rate, Direction::Descending).ranked();
    t.row("busy").who(name, Who::named("Busy")).win_rate(rate, known(9), known(9));
    t.row("once").who(name, Who::named("Once")).win_rate(rate, known(1), Value::Zero);
    t.row("open").who(name, Who::named("Open")).win_rate(rate, known(5), Value::NotRecorded(reason("Losses unread")));
    t.row("part").who(name, Who::named("Part")).win_rate(rate, Value::partial(Fixed::integer(7), reason("Some battles unread"), Bound::Partial), known(1));
    t.row("idle").who(name, Who::named("Idle")).win_rate(rate, Value::Zero, Value::Zero);
    let m = t.build().unwrap().into_model();
    assert_eq!(sorted_names(&m, &TableState::default()), ["once", "busy", "idle", "open", "part"]);
    let d = draw(&Kit::new(), &m, None, &TableState::default(), body(700.0, 400.0));
    assert!(d.layout.placed.iter().all(|p| p.rank == 0), "a rate with unrecorded or partial results is an unread contender, so no row is ranked");
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Commander").id();
    let rate = t.win_rate("rate", "Win rate").id();
    t.sort(rate, Direction::Descending).ranked();
    t.row("busy").who(name, Who::named("Busy")).win_rate(rate, known(9), known(9));
    t.row("once").who(name, Who::named("Once")).win_rate(rate, known(1), Value::Zero);
    t.row("idle").who(name, Who::named("Idle")).win_rate(rate, Value::Zero, Value::Zero);
    let read = t.build().unwrap();
    let d = draw(&Kit::new(), &read, None, &TableState::default(), body(700.0, 400.0));
    let ranks: Vec<(&str, u32)> = d.layout.placed.iter().map(|p| (p.key.as_str(), p.rank)).collect();
    assert_eq!(ranks, [("once", 1), ("busy", 2), ("idle", 0)], "a rate with no decided battles does not apply and earns no rank");
    let printed = |key: &str| d.layout.placed.iter().find(|p| p.key.as_str() == key).and_then(|p| p.cells().find(|c| c.column == rate.index())).map(|c| c.printed.clone());
    assert_eq!((printed("busy").as_deref(), printed("idle").as_deref()), (Some("50%"), Some("")), "the cell reads as the rate, and a commander with no decided battles leaves it empty");
    let up = TableState { sort: Some(("rate".into(), Direction::Ascending)), ..TableState::default() };
    assert_eq!(sorted_names(&m, &up), ["busy", "once", "idle", "open", "part"], "missing rates stay last ascending too");
}

#[test]
fn copy_carries_every_component_of_each_figure_without_a_qualification() {
    let kit = Kit::new();
    let s5 = five();
    let d5 = draw(&kit, &s5, None, &TableState::default(), body(700.0, 300.0));
    let mut st = TableState { cell: Some("factories".into()), ..TableState::default() };
    st.list.focus = Some(TableTarget::Row(RowKey::from("USA")));
    assert_eq!(copy_of(&s5, &d5.layout, &st, &kit), vec![Intent::Copy { text: "300".into() }]);
    let mut t = TableBuilder::new(1);
    let who = t.who("who", "Who").id();
    let of = t.figure_as("of", "Of", Format::Integer, Kind::OutOf).id();
    let icons = t.icons("icons", "Traits").id();
    let pair = t.pair("pair", "Battles", Format::Integer, ("Won", "Lost")).id();
    t.row("r")
        .who(who, Who::named("Arvenia"))
        .figure(of, Figure::of(known(3)).out_of(Value::partial(Fixed::integer(20), reason("2 days unread"), Bound::AtLeast)))
        .icons(icons, vec![Icon { art: Art::new("icon:t", "T"), name: Text::new("Brave").unwrap(), count: Some(2) }])
        .pair(pair, known(3), Value::NotRecorded(reason("Losses unread")), Vec::new());
    let m = t.build().unwrap().into_model();
    assert_eq!(exact_text(&m, 0, of.index()), "3 / 20 or more");
    assert_eq!(exact_text(&m, 0, icons.index()), "Brave \u{d7}2");
    assert_eq!(exact_text(&m, 0, pair.index()), "3", "a pair with its second side missing is its first side alone");
}

#[test]
fn a_column_declaration_and_its_cells_read_the_same_everywhere() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").id();
    let army = t.figure("army", "Army", Format::Integer).not_recorded(reason("Army not read")).id();
    let navy = t.figure("navy", "Navy", Format::Integer).partial(reason("Fleets in port unread")).id();
    t.sort(navy, Direction::Descending);
    t.row("A").who(name, Who::named("Arvenia")).value(army, known(42)).value(navy, known(7));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    let p = &d.layout.placed[0];
    let reading = TableFamily::drawn(&m, &d.layout);
    let shown = |fact: &str| reading.iter().find(|x| &*x.subject == "A" && x.fact == fact).map(|x| x.shown);
    assert!(p.cells().all(|c| c.column != army.index()) && !texts(p).iter().any(|t| t.contains("42")), "a column declared not recorded never draws a supplied figure, nor a column of dashes");
    assert_eq!(shown("army"), Some(widget_core::Shown::Missing), "and the reading still shows it as missing");
    assert_eq!(exact_text(&m, 0, army.index()), widget_core::missing::BLANK_VALUE);
    let foot = TableFamily::foot(&m, &TableState::default(), &kit.cx()).scope.unwrap();
    assert_eq!(foot.text(), "1 Row", "the foot says nothing about the missing column");
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("A"))).expect("a row with a missing value has a card");
    assert!(!tip.rows.iter().any(|r| r.label == "Army"), "the card never repeats the dash its row draws, nor gives its reason: {:?}", tip.rows);
    assert_eq!(cell_of(p, navy.index()).spoken, "7");
    assert_eq!(exact_text(&m, 0, navy.index()), "7");
    assert_eq!(shown("navy"), Some(widget_core::Shown::Exact), "a partial column's figures are plain numbers");
    assert!(tip.rows.iter().any(|r| r.label == "Navy" && r.value == TipValue::Figure("7".into())), "a partial figure is its plain number in the hover: {:?}", tip.rows);
    assert!(!reading.iter().any(|x| x.fact.starts_with("head")), "a column header carries no qualification mark");
}

#[test]
fn compound_cells_keep_the_state_of_every_figure() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("who", "Who").id();
    let pair = t.pair("pair", "Battles", Format::Integer, ("Won", "Lost")).id();
    t.scroll_when_narrow();
    t.row("r")
        .who(who, Who::named("Arvenia"))
        .pair(pair, Value::partial(Fixed::integer(3), reason("2 days unread"), Bound::AtLeast), known(1), Vec::new());
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(3000.0, 200.0));
    let reading = TableFamily::drawn(&m, &d.layout);
    let shown = |fact: &str| reading.iter().find(|x| &*x.subject == "r" && x.fact == fact).map(|x| x.shown);
    assert_eq!(shown("pair a"), Some(widget_core::Shown::Exact), "a lower-bound operand in a pair is a plain number");
    let _ = pair;
}

#[test]
fn an_absent_flags_cell_is_a_dash_and_only_decorative_cells_may_be_blank() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("who", "Who").id();
    let allies = t.flags("allies", "Allies").absent(reason("Alliances unread")).id();
    t.row("r").who(who, Who::named("Arvenia"));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 200.0));
    let foot = TableFamily::foot(&m, &TableState::default(), &kit.cx()).scope.unwrap();
    assert_eq!(foot.text(), "1 Row", "a list the recording holds for no row is not said in the foot");
    assert!(TableFamily::drawn(&m, &d.layout).iter().any(|x| &*x.subject == "r" && x.fact == "allies" && x.shown == widget_core::Shown::Missing), "and is shown as missing");
    assert_eq!(exact_text(&m, 0, allies.index()), widget_core::missing::BLANK_VALUE);
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("r"))).expect("a row with a missing list has a card");
    assert!(!tip.rows.iter().any(|r| r.label == "Allies"), "the card never repeats the dash its row draws: {:?}", tip.rows);
    let mut t = TableBuilder::new(1);
    let who = t.who("who", "Who").id();
    let v = t.figure("v", "Value", Format::Integer).id();
    t.row("r").who(who, Who::named("Arvenia")).blank(v);
    assert_eq!(t.build().unwrap_err(), BuildError::BlankReading { row: RowKey::from("r"), column: "v".into() });
}

#[test]
fn a_recorded_zero_in_a_shaded_column_is_drawn() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("who", "Who").id();
    let shade = t.figure_as("shade", "Shaded", Format::Integer, Kind::Shaded).id();
    t.row("a").who(who, Who::named("A")).value(shade, Value::Zero);
    t.row("b").who(who, Who::named("B")).value(shade, known(4));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 200.0));
    let a = d.layout.placed(&RowKey::from("a")).unwrap();
    assert_eq!(cell_of(a, shade.index()).printed, "0");
    assert!(TableFamily::drawn(&m, &d.layout).iter().any(|x| &*x.subject == "a" && x.fact == "shade" && x.shown == widget_core::Shown::Exact), "the zero is drawn as an exact figure");
}

fn two_rows(hour: i32, a: Value, b: Value) -> TableModel {
    let mut t = TableBuilder::new(hour);
    let who = t.who("who", "Who").id();
    let v = t.figure("v", "Value", Format::Integer).bars().id();
    t.sort(v, Direction::Descending);
    t.row("a").who(who, Who::named("A")).value(v, a);
    t.row("b").who(who, Who::named("B")).value(v, b);
    t.build().unwrap().into_model()
}

fn behind_bar(p: &Placed, column: usize) -> Tween<Rect> {
    marks_of(p, column).into_iter().find_map(|m| if let Mark::Fill { rect, .. } = m { Some(*rect) } else { None }).expect("a behind bar")
}

#[test]
fn a_name_too_long_for_its_column_takes_a_second_line_rather_than_being_cut() {
    let kit = Kit::new();
    let cx = kit.cx();
    let long = "Cuarta División de Guarnición de Madrid";
    let mut t = TableBuilder::new(1);
    let who = t.who("d", "Division").id();
    let n = t.figure("n", "N", Format::Integer).widest(&["9"]).fixed().id();
    t.row("a").who(who, Who::named(long)).value(n, known(1));
    t.row("b").who(who, Who::named("46a División").note("Brigada de Infantería")).value(n, known(2));
    t.row("c").who(who, Who::named("Short")).value(n, known(3));
    let m = t.build().unwrap().into_model();
    let lines = |d: &Drawn, k: &str| {
        let mut l: Vec<(f32, String)> = marks_of(placed_row(d, k), who.index()).into_iter().filter_map(|m| if let Mark::Text { origin, text, .. } = m { Some((origin.y, glyphs(text))) } else { None }).collect();
        l.sort_by(|a, b| a.0.total_cmp(&b.0));
        l.into_iter().map(|(_, t)| t).collect::<Vec<_>>()
    };
    let d = draw(&kit, &m, None, &TableState::default(), body(240.0, 400.0));
    assert_eq!(lines(&d, "a").join(" "), long, "the long name reads whole over two lines, never cut on one");
    assert_eq!(lines(&d, "b"), ["46a División", "Brigada de Infantería"], "a name that fits keeps its line and its note takes the second");
    assert_eq!(lines(&d, "c"), ["Short"], "a short name stays one line, centred in the taller row");
    let name_h = cx.ty(cx.styles.table.name_font).line_height;
    assert!(d.layout.placed.iter().all(|p| p.height >= name_h + name_h), "the table takes rows tall enough for two lines");
    let wide = draw(&kit, &m, None, &TableState::default(), body(900.0, 400.0));
    assert!(wide.layout.placed.iter().all(|p| p.height < name_h + name_h) && lines(&wide, "a") == [long], "with room for every name on one line the rows stay one line tall");

    let mut t = TableBuilder::new(1);
    let named = t.who("d", "Battle").id();
    let losses = t.pair("c", "Casualties", Format::Integer, ("Attacker", "Defender")).keep().id();
    t.row("a").who(named, Who::named(long)).pair(losses, known(1_378), known(277), Vec::new());
    t.row("c").who(named, Who::named("Short")).pair(losses, known(3), known(4), Vec::new());
    let paired = t.build().unwrap().into_model();
    let d = draw(&kit, &paired, None, &TableState::default(), body(300.0, 400.0));
    assert_eq!(lines(&d, "a").join(" "), long, "beside figures too, a long name takes a second line rather than being cut");

    let narrow_ones = Ctx::new(&kit.tokens, &kit.styles, &NarrowOnes, 0);
    let base = 60_759_360;
    let mut t = TableBuilder::log(base + 100, None);
    let date = t.date("date", "Date").id();
    let named = t.text("n", "Battle").id();
    let losses = t.pair("c", "Casualties", Format::Integer, ("Attacker", "Defender")).keep().id();
    let names: Vec<String> = (110..130).chain([208]).map(|n: i32| format!("{n}{} Battle of Madrid", match n % 10 { 1 => "st", 2 => "nd", 3 => "rd", _ => "th" })).collect();
    for (i, name) in names.iter().enumerate() {
        t.row(&format!("e{i}")).at(date, base + i as i32).hour(base + i as i32).label(named, name).pair(losses, known(3), known(504), Vec::new());
    }
    let log = t.build().unwrap().into_model();
    for width in [700.0, 1200.0] {
        let l = TableFamily::layout(&log, None, &TableState::default(), body(width, 800.0), &narrow_ones);
        for (i, name) in names.iter().enumerate() {
            let drawn: Vec<(f32, String, bool)> = l.placed(&RowKey::from(format!("e{i}").as_str())).unwrap().all_marks().filter(|(tag, _)| usize::from(*tag) == named.index()).filter_map(|(_, m)| if let Mark::Text { origin, text, .. } = m { Some((origin.y, glyphs(text), text.truncated)) } else { None }).collect();
            assert!(drawn.iter().all(|(_, _, cut)| !cut) && drawn.iter().map(|(_, t, _)| t.as_str()).collect::<Vec<_>>().join(" ") == *name, "at {width} pt, a name as long in bytes as the names measured but wider in print reads whole: {drawn:?}");
        }
    }
}

#[test]
fn a_figure_column_keeps_its_compact_form_until_its_full_form_fits_with_a_digit_to_spare() {
    let kit = Kit::new();
    let cx = kit.cx();
    let at = |hour: i32, v: i64| {
        let mut t = TableBuilder::new(hour);
        let who = t.who("w", "W").id();
        let n = t.figure("n", "N", Format::Integer).widest(&["9,999"]).fixed().id();
        t.row("a").who(who, Who::named("A")).value(n, known(v));
        t.build().unwrap().into_model()
    };
    let (small, large, back) = (at(1, 9_990), at(2, 10_400), at(3, 9_980));
    let area = body(160.0, 200.0);
    let drawn = |l: &TableLayout| texts(l.placed(&RowKey::from("a")).unwrap()).into_iter().find(|t| t.chars().any(|c| c.is_ascii_digit())).unwrap();
    let frame = |m: &TableModel, state: &TableState| {
        let l = TableFamily::layout(m, None, state, area, &cx);
        let settled = TableFamily::settle(m, &l, state);
        (drawn(&l), settled)
    };
    let (first, state) = frame(&small, &TableState::default());
    assert_eq!(first, "9,990", "the case starts with the full form fitting");
    let (grown, state) = frame(&large, &state);
    assert!(grown.ends_with('K'), "a reading too wide for the full form takes the compact one: {grown}");
    assert_eq!(frame(&back, &TableState::default()).0, "9,980", "a table meeting the smaller reading afresh fits it whole");
    let (shrunk, _) = frame(&back, &state);
    assert!(shrunk.ends_with('K'), "but the next frame keeps the compact form while the full one fits with no digit to spare: {shrunk}");
}

#[test]
fn a_behind_bar_for_a_tiny_reading_keeps_a_least_length() {
    let kit = Kit::new();
    let d = draw(&kit, &two_rows(1, known(1), known(100_000)), None, &TableState::default(), body(700.0, 200.0));
    let bar = behind_bar(d.layout.placed(&RowKey::from("a")).unwrap(), 2);
    let least = kit.styles.table.behind_bar_min_width;
    assert!(least > 0.0 && bar.from.width() >= least && bar.to.width() >= least, "a non-zero reading never draws a sliver too thin to see: {bar:?}");
    let ends: Vec<f32> = ["a", "b"].iter().map(|k| behind_bar(d.layout.placed(&RowKey::from(*k)).unwrap(), 2).to.x1).collect();
    assert_eq!(ends[0], ends[1], "every band ends at one edge");
    for key in ["a", "b"] {
        let p = d.layout.placed(&RowKey::from(key)).unwrap();
        let out = p.outs.iter().find(|o| o.column == 2).unwrap();
        let figure = out.marks.iter().find_map(|m| if let Mark::Text { origin, .. } = m { Some(origin.x) } else { None }).unwrap();
        assert!(ends[0] < figure, "a band never runs under a digit, so a figure reads on one ground: {} past {figure}", ends[0]);
    }
}

#[test]
fn bars_hold_when_either_end_takes_its_scale_from_incomplete_data() {
    let kit = Kit::new();
    let now = two_rows(1, known(60), known(100));
    let next = two_rows(2, known(60), Value::NotRecorded(reason("Unread")));
    let d = draw(&kit, &now, Some(&next), &TableState::default(), body(700.0, 200.0));
    let bar = behind_bar(d.layout.placed(&RowKey::from("a")).unwrap(), 2);
    assert_eq!(bar.from, bar.to, "the unchanged 60 does not glide toward a maximum taken from incomplete data");
    let complete = two_rows(2, known(60), known(120));
    let d = draw(&kit, &now, Some(&complete), &TableState::default(), body(700.0, 200.0));
    let bar = behind_bar(d.layout.placed(&RowKey::from("a")).unwrap(), 2);
    assert!(bar.from.width() > bar.to.width(), "a complete scale still glides");
    let inapplicable = two_rows(2, known(60), Value::NotApplicable(reason("No navy")));
    let d = draw(&kit, &now, Some(&inapplicable), &TableState::default(), body(700.0, 200.0));
    let bar = behind_bar(d.layout.placed(&RowKey::from("a")).unwrap(), 2);
    assert!(bar.from.width() < bar.to.width(), "a reading that does not apply leaves the scale complete, as the old table proved it");
}

#[test]
fn rows_not_yet_revealed_and_their_children_neither_show_nor_count() {
    let kit = Kit::new();
    let build = |hour: i32, with_hidden: bool| {
        let mut t = TableBuilder::new(hour);
        let name = t.text("n", "Name").id();
        let v = t.figure("v", "Value", Format::Integer).bars().id();
        t.sort(v, Direction::Descending).ranked();
        if with_hidden {
            t.row("P").label(name, "Parent").value(v, known(1000)).reveal(20).open();
            t.row("C").label(name, "Child").value(v, known(5)).parent("P");
        }
        t.row("Y").label(name, "Shown").value(v, known(10));
        t.build().unwrap().into_model()
    };
    let early = build(10, true);
    assert_eq!(sorted_names(&early, &TableState::default()), ["Y"], "a child of an unrevealed parent is not promoted to a root");
    let d = draw(&kit, &early, None, &TableState::default(), body(700.0, 300.0));
    let alone = draw(&kit, &build(10, false), None, &TableState::default(), body(700.0, 300.0));
    let y = |d: &Drawn| behind_bar(d.layout.placed(&RowKey::from("Y")).unwrap(), 2);
    assert_eq!(y(&d), y(&alone), "an unrevealed reading does not set the maximum");
    assert_eq!(d.layout.placed(&RowKey::from("Y")).unwrap().rank, 1);
    let late = build(20, true);
    assert_eq!(sorted_names(&late, &TableState::default()), ["P", "C", "Y"], "the parent and child appear at the reveal hour");
}

#[test]
fn the_next_reading_is_matched_by_column_key_and_kind() {
    let kit = Kit::new();
    let mk = |hour: i32, cols: &[(&str, i64)]| {
        let mut t = TableBuilder::new(hour);
        let who = t.who("who", "Who").id();
        let ids: Vec<_> = cols.iter().map(|(k, _)| t.figure(k, k, Format::Integer).bars().id()).collect();
        t.sort(ids[0], Direction::Descending);
        let mut r = t.row("x").who(who, Who::named("X"));
        for (id, (_, v)) in ids.iter().zip(cols) {
            r = r.value(*id, known(*v));
        }
        let mut r = t.row("z").who(who, Who::named("Z"));
        for id in &ids {
            r = r.value(*id, known(100));
        }
        let _ = r;
        t.build().unwrap().into_model()
    };
    let every = TableState { choices: std::sync::Arc::new(Choices { bars: Some(BarsMode::All), ..Choices::default() }), ..TableState::default() };
    let now = mk(1, &[("a", 50), ("b", 100)]);
    let lacking = mk(2, &[("b", 100)]);
    let d = draw(&kit, &now, Some(&lacking), &every, body(700.0, 300.0));
    let bar = behind_bar(d.layout.placed(&RowKey::from("x")).unwrap(), 2);
    assert_eq!(bar.from, bar.to, "a column the next reading lacks holds its mark");
    let lacking_b = mk(2, &[("a", 50)]);
    let d = draw(&kit, &now, Some(&lacking_b), &every, body(700.0, 300.0));
    let bar = behind_bar(d.layout.placed(&RowKey::from("x")).unwrap(), 3);
    assert_eq!(bar.from, bar.to, "a column past the end of the next reading holds its mark");
    let reordered = mk(2, &[("b", 10), ("a", 100)]);
    let d = draw(&kit, &now, Some(&reordered), &every, body(700.0, 300.0));
    let bar = behind_bar(d.layout.placed(&RowKey::from("x")).unwrap(), 2);
    let full = behind_bar(d.layout.placed(&RowKey::from("z")).unwrap(), 2);
    assert_eq!(bar.to.width(), full.from.width(), "the bar glides to the next reading of the same column");
}

#[test]
fn keyboard_focus_follows_the_column_key_and_acts_only_on_what_is_navigable() {
    let kit = Kit::new();
    let mk = |cols: &[&str]| {
        let mut t = TableBuilder::new(1);
        let who = t.who("who", "Who").id();
        let ids: Vec<_> = cols.iter().map(|k| t.figure(k, k, Format::Integer).id()).collect();
        t.ranked().top(2);
        for (i, name) in ["x", "y", "z"].iter().enumerate() {
            let mut r = t.row(name).who(who, Who::named(name));
            for (k, id) in ids.iter().enumerate() {
                r = r.value(*id, known(((k + 1) * 10 + i) as i64));
            }
        }
        t.build().unwrap().into_model()
    };
    let wide = mk(&["a", "b"]);
    let mut st = TableState { cell: Some("b".into()), ..TableState::default() };
    st.list.focus = Some(TableTarget::Row(RowKey::from("x")));
    let narrow = mk(&["a"]);
    let l = draw(&kit, &narrow, None, &st, body(700.0, 300.0)).layout;
    assert_eq!(copy_of(&narrow, &l, &st, &kit), vec![Intent::Copy { text: "x\t10".into() }], "a focused column the model lost falls back to the row");
    let reordered = mk(&["b", "a"]);
    let l = draw(&kit, &reordered, None, &st, body(700.0, 300.0)).layout;
    assert_eq!(copy_of(&reordered, &l, &st, &kit), vec![Intent::Copy { text: "10".into() }], "the focused column is found by its key");
    let l = draw(&kit, &wide, None, &st, body(700.0, 300.0)).layout;
    let mut gone = st;
    gone.list.focus = Some(TableTarget::Row(RowKey::from("z")));
    assert!(copy_of(&wide, &l, &gone, &kit).is_empty(), "a row cut by top-N is not copied");
    let enter = Input::Key { nav: Nav::Activate, mods: Mods::default(), time_ms: 0 };
    assert!(TableFamily::reduce(&wide, &l, &gone, &enter, &kit.cx()).1.is_empty(), "nor activated");
}

#[test]
fn a_grouped_table_with_a_recording_gap_says_so_above_its_groups() {
    let kit = Kit::new();
    let mut t = TableBuilder::log(100, None);
    let name = t.text("n", "Event").id();
    let g = t.group("war", TextValue::Known(Text::new("War").unwrap()), 0);
    t.row("e1").label(name, "First").hour(90).group(g);
    t.row("e2").label(name, "Second").hour(95);
    t.gap(91, 93, widget_core::model::Darkness::Gap, reason("Collector stopped"));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(600.0, 400.0));
    assert!(!d.layout.placed.iter().any(|p| p.kind == PlacedKind::Gap), "groups are not one time order, so no gap line goes among them");
    assert!(d.layout.notice.as_ref().is_some_and(|n| n.2.starts_with(&format!("{} \u{b7} ", widget_core::body::STATE_NOT_RECORDED)) && !n.2.contains("Collector stopped")), "the table marks the gap with its dates and no reason");
    assert!(d.layout.placed.iter().any(|p| p.kind == PlacedKind::Group));
}

#[test]
fn the_mirror_lists_rows_and_group_headers_in_layout_order() {
    let kit = Kit::new();
    let d = draw(&kit, &five(), None, &TableState::default(), body(700.0, 400.0));
    let rows: Vec<String> = d.scene.semantics().into_iter().filter(|n| n.role == Role::Row).map(|n| n.name).collect();
    assert_eq!(rows, ["United States", "France", "German Reich", "Luxembourg", "Tibet"]);
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").id();
    let score = t.figure("s", "Score", Format::Integer).id();
    t.sort(score, Direction::Descending);
    let axis = t.group("axis", TextValue::Known(Text::new("Axis").unwrap()), 0);
    t.row("GER").who(name, Who::named("German Reich")).value(score, known(10)).group(axis);
    t.row("ITA").who(name, Who::named("Italy")).value(score, known(20)).group(axis);
    let d = draw(&kit, &t.build().unwrap().into_model(), None, &TableState::default(), body(600.0, 400.0));
    let lines: Vec<(Role, String)> = d.scene.semantics().into_iter().filter(|n| matches!(n.role, Role::Row | Role::Group)).map(|n| (n.role, n.name)).collect();
    assert_eq!(lines, [(Role::Group, "Axis, 2 rows".to_owned()), (Role::Row, "Italy".to_owned()), (Role::Row, "German Reich".to_owned())]);
}

#[test]
fn a_users_expand_choice_survives_the_producer_changing_its_default() {
    let kit = Kit::new();
    let cx = kit.cx();
    let closed = tree();
    let d = draw(&kit, &closed, None, &TableState::default(), body(600.0, 400.0));
    let toggle = TableTarget::Toggle(RowKey::from("inf"));
    let at = Point::new(1.0, 1.0);
    let (s, _) = TableFamily::reduce(&closed, &d.layout, &TableState::default(), &Input::Press { at, over: Some(widget_core::Hit { target: toggle.clone(), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
    let (s, _) = TableFamily::reduce(&closed, &d.layout, &s, &Input::Release { at, over: Some(widget_core::Hit { target: toggle, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
    assert_eq!(sorted_names(&closed, &s), ["inf", "inf/a", "inf/b", "arm", "arm/a", "mar"]);
    let mut t = TableBuilder::new(2);
    let name = t.text("name", "Template").id();
    let n = t.figure("n", "Divisions", Format::Integer).id();
    t.sort(n, Direction::Descending);
    t.row("inf").label(name, "Infantry").value(n, known(40)).open();
    t.row("inf/a").label(name, "Infantry 1936").value(n, known(30)).parent("inf");
    t.row("inf/b").label(name, "Infantry 1939").value(n, known(10)).parent("inf");
    t.row("arm").label(name, "Armour").value(n, known(12)).open();
    t.row("arm/a").label(name, "Panzer").value(n, known(12)).parent("arm");
    t.row("mar").label(name, "Marines").value(n, known(3));
    let opened = t.build().unwrap().into_model();
    assert_eq!(sorted_names(&opened, &s), ["inf", "inf/a", "inf/b", "arm", "arm/a", "mar"], "the producer opening a row the user opened keeps it open");
}

#[test]
fn a_keyed_table_without_an_initial_sort_sorts_on_a_header_click() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").id();
    let v = t.figure("v", "Value", Format::Integer).id();
    let defined = t.figure("d", "Factories", Format::Integer).id();
    t.row("a").who(name, Who::named("A")).value(v, known(1)).value(defined, known(2));
    t.row("b").who(name, Who::named("B")).value(v, known(5)).value(defined, known(3));
    let m = t.build().unwrap().into_model();
    assert_eq!(sorted_names(&m, &TableState::default()), ["a", "b"], "insertion order until the first click");
    let d = draw(&kit, &m, None, &TableState::default(), body(600.0, 300.0));
    assert!(tooltip(&m, &d.layout, &TableTarget::Head("c".into())).is_none() && tooltip(&m, &d.layout, &TableTarget::Head("v".into())).is_none(), "a head shown whole with no definition has no tooltip repeating it");
    assert!(tooltip(&m, &d.layout, &TableTarget::Head("d".into())).is_none(), "a head shown whole has no definition to explain");
    let head = d.layout.heads.iter().find(|h| h.column == v.index()).unwrap();
    assert!(head.sortable);
    let target = TableTarget::Head("v".into());
    let at = Point::new(1.0, 1.0);
    let (s, _) = TableFamily::reduce(&m, &d.layout, &TableState::default(), &Input::Press { at, over: Some(widget_core::Hit { target: target.clone(), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
    let (s, _) = TableFamily::reduce(&m, &d.layout, &s, &Input::Release { at, over: Some(widget_core::Hit { target: target, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: Button::Primary }, &cx);
    assert_eq!(sorted_names(&m, &s), ["b", "a"]);
}

#[test]
fn clipped_cells_do_not_take_clicks() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").pinned().id();
    let cols: Vec<_> = (0..8).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).id()).collect();
    t.sort(cols[0], Direction::Descending).scroll_when_narrow();
    for r in 0..30 {
        let mut row = t.row(&format!("R{r:02}")).who(name, Who::named(&format!("Row {r}")));
        for c in &cols {
            row = row.value(*c, known(i64::from(r)));
        }
    }
    let m = t.build().unwrap().into_model();
    let mut state = TableState::default();
    state.list.scroll = widget_core::Scroll::new(40.0);
    let d = draw(&kit, &m, None, &state, body(500.0, 400.0));
    let h = d.layout.head.unwrap();
    let col = d.layout.fit.cols.iter().find(|c| c.column == cols[0].index()).unwrap();
    let at = Point::new(col.x + f32::midpoint(col.width, 0.0), f32::midpoint(h.y0, h.y1));
    assert_eq!(d.scene.hit(at).and_then(|k| d.picture.target(k)), Some(Target::Body(TableTarget::Head("c0".into()))), "an overscan row behind the header does not take its click");
    state.list.scroll = widget_core::Scroll::new(0.0);
    state.scroll_x = f32::midpoint(col.width, 0.0);
    let clipped = draw(&kit, &m, None, &state, body(500.0, 400.0));
    assert!(tooltip(&m, &clipped.layout, &TableTarget::Head("c0".into())).is_some(), "a heading partly under the pinned column needs its full name on hover");
    state.scroll_x = 300.0;
    let d = draw(&kit, &m, None, &state, body(500.0, 400.0));
    let pinned = &d.layout.fit.cols[0];
    let p = &d.layout.placed[0];
    let at = Point::new(pinned.x + f32::midpoint(pinned.width, 0.0), d.layout.rows_top + p.top + f32::midpoint(p.height, 0.0));
    assert_eq!(d.scene.hit(at).and_then(|k| d.picture.target(k)), Some(Target::Body(TableTarget::Cell(p.key.clone(), "c".into()))), "a cell scrolled under the pinned column does not intercept it");
}

#[test]
fn the_builder_refuses_a_zero_tail_and_a_figure_column_of_another_kind() {
    let mut t = TableBuilder::log(1, Some(0));
    let n = t.text("n", "Event").id();
    t.row("e").label(n, "One");
    assert_eq!(t.build().unwrap_err(), BuildError::ZeroTail);
    let mut t = TableBuilder::new(1);
    let _ = t.figure_as("x", "X", Format::Integer, Kind::Text);
    assert_eq!(t.build().unwrap_err(), BuildError::NotAFigure { column: "x".into(), kind: Kind::Text });
}

#[test]
fn a_stored_sort_and_pointer_name_their_column_by_key_across_a_reorder() {
    let kit = Kit::new();
    let mk = |order: &[&str]| {
        let mut t = TableBuilder::new(1);
        let who = t.who("who", "Who").id();
        let ids: Vec<_> = order.iter().map(|k| (*k, t.figure(k, k, Format::Integer).id())).collect();
        for (name, a, b) in [("x", 1, 30), ("y", 2, 20), ("z", 3, 10)] {
            let mut r = t.row(name).who(who, Who::named(name));
            for (k, id) in &ids {
                r = r.value(*id, known(if *k == "a" { a } else { b }));
            }
        }
        t.build().unwrap().into_model()
    };
    let mut state = TableState { sort: Some(("a".into(), Direction::Descending)), ..TableState::default() };
    state.list.hover = Some(TableTarget::Cell(RowKey::from("x"), "a".into()));
    for m in [mk(&["a", "b"]), mk(&["b", "a"])] {
        assert_eq!(sorted_names(&m, &state), ["z", "y", "x"], "the sort follows column a wherever it sits");
        let d = draw(&kit, &m, None, &state, body(700.0, 300.0));
        let x = d.layout.placed(&RowKey::from("x")).unwrap();
        assert!(x.all_marks().all(|(_, mk)| !matches!(mk, Mark::Ring { .. } | Mark::Focus { .. })), "the pointed cell is not ringed: the row's hover band marks it");
        let target = TableFamily::pointed(&m, &state, &d.layout).expect("the pointer names a cell");
        assert_eq!(target, TableTarget::Cell(RowKey::from("x"), "a".into()), "the pointer names column a");
    }
}

fn rows_delta(rows: StoreDelta) -> TableModelDelta {
    TableModelDelta { rows: Some(rows), ..TableModelDelta::default() }
}

#[test]
fn every_way_in_holds_the_tables_invariants() {
    let base = 60_759_360;
    let log = event_feed(base + 5, &[("e1", base + 3, "GER", "War", false)]);
    let blank_info = rows_delta(StoreDelta::Tail(widget_core::model::LogDelta { cells: vec![(RowKey::from("e1"), 0, TableCell::Blank)], ..Default::default() }));
    let mut m = widget_core::model::Valid::new(log.clone()).unwrap();
    assert!(m.apply(&blank_info).is_err(), "a delta that blanks a row's information is refused");
    assert_eq!(*m, log, "and changes nothing");
    assert_eq!(m.refusal(&blank_info), Some(Invalid::Info { row: RowKey::from("e1") }));
    let mut spec = log.spec().clone();
    spec.looks = spec.looks[..2].into();
    let short = TableModelDelta { spec: Some(spec), ..TableModelDelta::default() };
    assert!(m.apply(&short).is_err(), "a spec that drops column declarations is refused");
    assert_eq!(m.refusal(&short), Some(Invalid::Columns));
    let s5 = five();
    let mut spec = s5.spec().clone();
    let mut looks = spec.looks.to_vec();
    looks[2].missing = Some(reason("Factories not read"));
    spec.looks = looks.into();
    let withheld = TableModelDelta { spec: Some(spec), ..TableModelDelta::default() };
    let mut m5 = widget_core::model::Valid::new(s5.clone()).unwrap();
    assert!(m5.apply(&withheld).is_err(), "declaring a column withheld while its cells still hold figures is refused");
    assert!(matches!(m5.refusal(&withheld), Some(Invalid::Undeclared { .. })));
    let mut blank = s5;
    if let Store::Keyed(t) = &mut blank.rows {
        t.set(0, 2, TableCell::Blank);
    }
    assert!(widget_core::model::Valid::<TableModel>::read(&blank.to_bytes()).is_err(), "decode refuses a blank reading in a numeric column");
}

#[test]
fn a_log_refuses_a_tail_that_orphans_a_resident_child() {
    let build = |tail: Option<u32>| {
        let mut t = TableBuilder::log(10, tail);
        let n = t.text("n", "Event").id();
        t.row("P").label(n, "Parent").reveal(20).open();
        t.row("C").label(n, "Child").parent("P");
        t.build()
    };
    assert!(build(Some(1)).is_err(), "a tail of one that would evict the parent is refused");
    assert!(matches!(build(Some(1)), Err(BuildError::Invalid(Invalid::UnknownParent { .. }))));
    let m = build(None).unwrap();
    let drop_parent = rows_delta(StoreDelta::Tail(widget_core::model::LogDelta { dropped: 1, ..Default::default() }));
    let mut c = m.clone();
    assert!(c.apply(&drop_parent).is_err(), "a front drop that leaves the child without its parent is refused");
    assert_eq!(c, m);
    assert!(matches!(m.refusal(&drop_parent), Some(Invalid::UnknownParent { .. })));
}

#[test]
fn totals_take_no_part_in_a_tree() {
    let mut t = TableBuilder::new(1);
    let n = t.text("n", "Name").id();
    t.row("p").label(n, "Parent").open().total();
    t.row("c").label(n, "Child").parent("p");
    assert!(matches!(t.build(), Err(BuildError::Invalid(Invalid::TotalInTree(_)))));
    let m = tree();
    let row = m.rows.position(&RowKey::from("arm")).unwrap();
    let mut info = m.rows.info(row).clone();
    info.total = true;
    let to_total = rows_delta(StoreDelta::Keyed(widget_core::model::TableDelta { cells: vec![(RowKey::from("arm"), 0, TableCell::Info(Box::new(info)))], ..Default::default() }));
    let mut c = widget_core::model::Valid::new(m.clone()).unwrap();
    assert!(c.apply(&to_total).is_err(), "turning an open parent into a total is refused");
    assert_eq!(*c, m, "and changes nothing");
    assert_eq!(m.refusal(&to_total), Some(Invalid::TotalInTree(RowKey::from("arm"))));
}

#[test]
fn a_column_handle_from_another_table_is_refused() {
    let mut a = TableBuilder::new(1);
    let _ = a.text("t1", "T1").id();
    let _ = a.text("t2", "T2").id();
    let far = a.figure("f", "F", Format::Integer).id();
    let mut b = TableBuilder::new(1);
    let _ = b.figure("v", "V", Format::Integer).id();
    b.row("r").value(far, known(1));
    assert!(matches!(b.build(), Err(BuildError::ForeignColumn { .. })), "a handle past this table's columns");
    let mut a = TableBuilder::new(1);
    let fig = a.figure("f", "F", Format::Integer).id();
    let mut b = TableBuilder::new(1);
    let _ = b.text("t", "T").id();
    b.row("r").value(fig, known(1));
    assert!(matches!(b.build(), Err(BuildError::ForeignColumn { .. })), "a handle that lands on a text column");
}

#[test]
fn counts_dates_depth_and_signed_magnitudes_are_whole() {
    let mut t = TableBuilder::new(1);
    let w = t.win_rate("w", "Win rate").id();
    t.row("r").win_rate(w, Value::known(Fixed::integer(-3)), known(1));
    assert!(matches!(t.build(), Err(BuildError::Invalid(Invalid::NegativeCount { .. }))), "a negative battle count");
    let mut t = TableBuilder::new(1);
    let d = t.date("d", "Date").id();
    t.row("r").date(d, Value::known(Fixed::new(10005, 1).unwrap()));
    assert!(matches!(t.build(), Err(BuildError::Invalid(Invalid::Date { .. }))), "a date between two hours");
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Who").id();
    let s = t.figure_as("s", "Swing", Format::Integer, Kind::Shaded).id();
    t.row("a").who(who, Who::named("A")).value(s, Value::known(Fixed::new(i128::MIN, 0).unwrap()));
    t.row("b").who(who, Who::named("B")).value(s, known(1));
    let m = t.build().unwrap().into_model();
    let max = order::scales(&m, &[2], None)[0].max.unwrap();
    assert!(max > 1e30, "the largest magnitude, not the largest positive, sets a signed scale: {max}");
    let mut t = TableBuilder::new(1);
    let n = t.text("n", "Name").id();
    let deep = 300;
    for i in 0..deep {
        let r = t.row(&format!("r{i}")).label(n, &format!("Row {i}")).open();
        if i > 0 {
            r.parent(&format!("r{}", i - 1));
        }
    }
    let m = t.build().unwrap().into_model();
    let o = order::fresh(&m, None, &std::collections::BTreeMap::new());
    assert_eq!(o.lines.last().map(|l| l.level), Some(deep), "every level of a deep tree is told apart");
}

fn table_panel() -> widget_core::Panel<TableFamily> {
    let subject = widget_core::body::Subject { subject: "rows".into(), things: "rows".into(), loading_label: None, pinned: false };
    widget_frame::install();
    let mut p = widget_core::Panel::new(widget_core::FrameContent::default(), subject, (700.0, 400.0));
    p.set_body(widget_core::Body::Picture);
    p
}

#[test]
fn rows_of_an_unranked_table_that_print_the_same_figure_keep_their_order_while_playing() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |hour: i32, a: i128, b: i128| {
        let mut t = TableBuilder::new(hour);
        let name = t.who("name", "Country").pinned().id();
        let v = t.figure("v", "Value", Format::Integer).id();
        t.sort(v, Direction::Descending);
        t.row("A").who(name, Who::named("Alpha")).value(v, Value::known(Fixed::new(a, 1).unwrap()));
        t.row("B").who(name, Who::named("Beta")).value(v, Value::known(Fixed::new(b, 1).unwrap()));
        widget_core::model::Valid::new(t.build().unwrap().into_model()).unwrap()
    };
    let playing = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    let mut p = table_panel();
    let mut show = |hour: i32, a: i128, b: i128, clock: &Clock| {
        p.set_model(model(hour, a, b), None);
        p.rebuild(&cx, Fades::NONE);
        for _ in 0..90 {
            p.pose(&cx, clock);
        }
        let y = |name: &str| p.semantics().into_iter().find(|n| n.role == Role::Row && n.name == name).map_or(f32::NAN, |n| n.bounds.y0);
        if y("Alpha") < y("Beta") { "Alpha" } else { "Beta" }
    };
    assert_eq!(show(10, 412, 410, &Clock::still(0.0)), "Alpha");
    assert_eq!(show(11, 410, 412, &playing), "Alpha", "both still print 41, so the rows keep the order they had");
    assert_eq!(show(12, 400, 412, &playing), "Beta", "once the figures part, the rows take their places");
}

#[test]
fn a_row_passing_behind_another_while_playing_fades_to_the_pass_opacity_and_returns_whole() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |hour: i32, a: i64, b: i64| {
        let mut t = TableBuilder::new(hour);
        let name = t.who("name", "Country").pinned().id();
        let v = t.figure("v", "Value", Format::Integer).id();
        t.sort(v, Direction::Descending).ranked();
        t.row("A").who(name, Who::named("Alpha")).value(v, known(a));
        t.row("B").who(name, Who::named("Beta")).value(v, known(b));
        widget_core::model::Valid::new(t.build().unwrap().into_model()).unwrap()
    };
    let playing = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    let mut p = table_panel();
    p.set_model(model(10, 20, 10), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p.set_model(model(11, 10, 20), None);
    p.rebuild(&cx, Fades::NONE);
    let slot = |p: &widget_core::Panel<TableFamily>, key: &str| p.layout().unwrap().placed.iter().find(|q| q.key == RowKey::from(key)).map(|q| scene_marks::Key::of(("table", "line", &q.id))).unwrap();
    let (a, b) = (slot(&p, "A"), slot(&p, "B"));
    let mut faded = 1.0_f32;
    for _ in 0..120 {
        p.pose(&cx, &playing);
        let opacity = |key| p.scene().transform(key).map_or(1.0, |t| t.opacity);
        assert_eq!(opacity(b), 1.0, "the row taking the better place passes in front at full ink");
        faded = faded.min(opacity(a));
    }
    let pass = kit.styles.ranked_row.pass_text_opacity;
    assert!(faded < 1.0 && (faded - pass).abs() < 0.2, "the row passing behind fades towards rankedRow.passTextOpacity ({pass}) mid-pass: {faded}");
    assert_eq!(p.scene().transform(a).map(|t| t.opacity), Some(1.0), "and is whole again once the pass ends");
}

fn line_keys(l: &TableLayout) -> Vec<String> {
    l.order.lines.iter().map(|x| x.key.as_str().to_owned()).collect()
}

#[test]
fn a_quiet_hour_retimes_a_plain_table_with_no_rebuild_and_its_tree_and_tooltip_read_as_a_full_rebuild() {
    let kit = Kit::new();
    let cx = kit.cx();
    let shown = |m: TableModel| {
        let mut p = table_panel();
        p.set_model(widget_core::model::Valid::new(m).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.patch();
        p
    };
    let mut kept = shown(five_at(10));
    assert!(kept.retime(34, None), "a plain table moves only its hour");
    assert!(!kept.needs_rebuild(&cx), "a retimed panel has nothing to rebuild");
    assert!(kept.patch().is_empty(), "a retimed panel patches nothing");
    assert_eq!(kept.model().map(|m| m.hour()), Some(34));
    let mut direct = shown(five_at(34));
    assert_eq!(kept.semantics(), direct.semantics(), "the tree reads the stamped hour as a full rebuild at that hour does");
    assert!(kept.semantics().iter().filter(|n| n.role == Role::Cell).all(|c| c.hour == Some(34)));
    let row = kept.semantics().into_iter().find(|n| n.role == Role::Row && n.name == "German Reich").unwrap().bounds.centre();
    kept.pointer_move(&cx, row);
    direct.pointer_move(&cx, row);
    let card = |p: &widget_core::Panel<TableFamily>| {
        let (m, l) = (p.model().unwrap(), p.layout().unwrap());
        let target = <TableFamily as Family>::pointed(m, p.state(), l).expect("the pointed row");
        <TableFamily as Family>::tooltip(m, l, &target, None).expect("the row's card")
    };
    let tip = card(&kept);
    assert_eq!(tip, card(&direct));
    assert_eq!(tip.hour, Some(34));
    assert!(!kept.retime(58, Some(59)), "a lookahead the panel does not hold is a change");
    let gapped = |last: i32| {
        let mut t = TableBuilder::log(100, None);
        let n = t.text("n", "Event").id();
        t.row("e").label(n, "Plain").hour(97);
        t.gap(90, last, widget_core::model::Darkness::Gap, reason("Collector stopped"));
        shown(t.build().unwrap().into_model())
    };
    assert!(gapped(92).retime(124, None), "a gap that closed before both hours does not move with the hour");
    let mut open = gapped(110);
    assert!(!open.retime(124, None), "an open gap's span runs to the hour, so the hour is a change");
    assert_eq!(open.model().map(|m| m.hour()), Some(100), "a refused retime leaves the model as it was");
}

#[test]
fn a_log_does_not_reuse_the_order_of_a_keyed_table_with_an_equal_spec() {
    let kit = Kit::new();
    let cx = kit.cx();
    let make = |log: bool| {
        let mut t = if log { TableBuilder::log(5, None) } else { TableBuilder::new(5) };
        if !log {
            t.by_date(true).product_order().bars(BarsMode::Off);
        }
        let n = t.text("n", "Event").id();
        t.row("A").label(n, "First");
        t.row("B").label(n, "Second");
        t.build().unwrap().into_model()
    };
    let (keyed, log) = (make(false), make(true));
    assert_eq!(keyed.spec(), log.spec(), "the two specs are equal");
    let mut kept = table_panel();
    kept.set_model(widget_core::model::Valid::new(keyed).unwrap(), None);
    kept.rebuild(&cx, Fades::NONE);
    kept.set_model(widget_core::model::Valid::new(log.clone()).unwrap(), None);
    kept.rebuild(&cx, Fades::NONE);
    let mut fresh = table_panel();
    fresh.set_model(widget_core::model::Valid::new(log).unwrap(), None);
    fresh.rebuild(&cx, Fades::NONE);
    assert_eq!(line_keys(kept.layout().unwrap()), line_keys(fresh.layout().unwrap()), "a log shows its newest row first");
}

#[test]
fn rows_keyed_like_gaps_or_groups_are_their_own_lines() {
    let kit = Kit::new();
    let mut t = TableBuilder::log(100, None);
    let n = t.text("n", "Event").id();
    let g = t.group("g", TextValue::Known(Text::new("Group").unwrap()), 0);
    t.row("gap:0").label(n, "Looks like a gap").hour(95).group(g);
    t.row("group:g").label(n, "Looks like a group").hour(96).group(g);
    t.row("e").label(n, "Plain").hour(97);
    t.gap(90, 92, widget_core::model::Darkness::Gap, reason("Collector stopped"));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 600.0));
    let lines = d.scene.semantics().into_iter().filter(|n| matches!(n.role, Role::Row | Role::Group | Role::Status)).count();
    assert_eq!(lines, d.layout.placed.len() + usize::from(d.layout.notice.is_some()), "every line draws and speaks once");
}

#[test]
fn ranks_move_only_between_comparable_sorts_and_a_withheld_column_never_sorts() {
    let kit = Kit::new();
    let mk = |cols: &[&str], hour: i32| {
        let mut t = TableBuilder::new(hour);
        let who = t.who("c", "Country").id();
        let ids: Vec<_> = cols.iter().map(|k| t.figure(k, k, Format::Integer).id()).collect();
        t.sort(ids[0], Direction::Descending).rank_markers();
        for (i, name) in ["x", "y", "z"].iter().enumerate() {
            let mut r = t.row(name).who(who, Who::named(name));
            for (k, id) in cols.iter().zip(&ids) {
                r = r.value(*id, known(if *k == "factories" { (i as i64 + 1) * 10 } else { 30 - i as i64 * 10 }));
            }
        }
        t.build().unwrap().into_model()
    };
    let now = mk(&["factories", "divisions"], 1);
    let next = mk(&["divisions"], 2);
    let d = draw(&kit, &now, Some(&next), &TableState::default(), body(700.0, 300.0));
    assert!(d.layout.placed.iter().all(|p| p.cx.as_ref().is_some_and(|c| c.next_rank.is_none())), "no rank movement between factories and divisions");
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let v = t.figure("v", "Value", Format::Integer).not_recorded(reason("Not read")).id();
    t.sort(v, Direction::Descending);
    t.row("a").who(who, Who::named("A"));
    t.row("b").who(who, Who::named("B"));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    assert_eq!(d.layout.sort, None, "a column whose header is disabled is not the effective sort either");
}

#[test]
fn a_hovered_header_and_a_focused_cell_have_their_own_tooltips() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = table_panel();
    p.set_model(widget_core::model::Valid::new(five()).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let head = p.layout().unwrap().heads.iter().find(|h| h.column == 3).unwrap().rect;
    p.pointer_move(&cx, head.centre());
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.tooltip().map(|t| t.title), None, "a header shown whole with no definition has no tooltip repeating it");
    p.pointer_leave(&cx);
    p.key(&cx, Nav::Down, Mods::default(), 0);
    p.key(&cx, Nav::Right, Mods::default(), 1);
    p.key(&cx, Nav::Right, Mods::default(), 2);
    p.rebuild(&cx, Fades::NONE);
    let tip = p.tooltip().expect("the focused cell's figure is partial, and its card gives the reason");
    assert!(tip.rows.iter().any(|r| r.strong && r.tone == widget_core::Tone::Default), "the focused cell's line is marked strong, not in a good-news tone: {:?}", tip.rows);
}

#[test]
fn a_store_refuses_a_delta_of_the_other_kind() {
    let keyed = five();
    let log = event_feed(5, &[("e1", 3, "GER", "War", false)]);
    let mut k = keyed.rows.clone();
    let tail = log.rows.diff(&event_feed(6, &[("e1", 3, "GER", "War", false), ("e2", 4, "ITA", "Joins", false)]).rows);
    assert!(matches!(tail, StoreDelta::Tail(_)));
    assert!(k.change(&tail).is_err(), "a keyed store refuses a tail delta");
    let keyed_delta = keyed.rows.diff(&five().rows);
    let mut l = log.rows;
    assert!(l.change(&keyed_delta).is_err(), "a tail refuses a keyed delta");
}

#[derive(Clone, Debug)]
struct KRow {
    id: usize,
    a: Value,
    b: Value,
    t: Value,
    name: String,
    parent: Option<usize>,
    group: Option<u8>,
    total: bool,
    reveal: Option<i32>,
    open: bool,
    hour: Option<i32>,
    alias: u8,
    pane: u8,
    bar: Option<i128>,
}

#[derive(Clone, Debug)]
struct KSpec {
    rows: Vec<KRow>,
    hour: i32,
    gaps: Vec<(i32, i32)>,
    sorted: Option<bool>,
    grouped: bool,
    ranks: u8,
    top: Option<u32>,
    shape: u8,
    paned: bool,
    followed: Option<usize>,
    track_b: bool,
    cols: Vec<char>,
}

const K_HOUR: i32 = 1000;
const K_TAIL: u32 = 6;
const K_COLUMNS: [char; 7] = ['a', 'b', 't', 'x', 'o', 'p', 'n'];

fn kkey(r: &KRow) -> String {
    match r.alias {
        1 => format!("gap:{}", r.id),
        2 => format!("group:g{}", r.id),
        _ => format!("R{}", r.id),
    }
}

fn arb_krow() -> impl Strategy<Value = KRow> {
    (
        (arb_value(), arb_value(), arb_value(), "[A-Za-z ]{0,12}", prop::option::weighted(0.15, 0usize..24), prop::option::of(0u8..4)),
        (prop::bool::weighted(0.05), prop::option::of(0i32..60), prop::bool::weighted(0.3), prop::option::of(-30i32..40)),
        (prop_oneof![6 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)], 0u8..2, prop::option::weighted(0.15, 0i128..=100)),
    )
        .prop_map(|((a, b, t, name, parent, group), (total, reveal, open, hour), (alias, pane, bar))| KRow {
            id: 0,
            a,
            b,
            t,
            name,
            parent,
            group,
            total,
            reveal: reveal.map(|r| K_HOUR + r),
            open,
            hour: hour.map(|h| K_HOUR + h),
            alias,
            pane,
            bar,
        })
}

fn arb_kspec() -> impl Strategy<Value = KSpec> {
    (
        (
            prop::collection::vec(arb_krow(), 0..24),
            prop_oneof![2 => Just(Vec::new()), 1 => prop::collection::vec((0i32..40, 0i32..30), 1..3)],
            prop::option::weighted(0.8, any::<bool>()),
            prop::bool::weighted(0.3),
            0u8..3,
            prop::option::of(1u32..12),
        ),
        (
            prop_oneof![4 => Just(0u8), 1 => Just(1u8), 1 => Just(3u8), 1 => Just(4u8), 1 => Just(5u8)],
            prop::bool::weighted(0.25),
            prop::option::weighted(0.3, 0usize..24),
            prop::bool::weighted(0.2),
            prop::bool::weighted(0.3),
        ),
    )
        .prop_map(|((mut rows, gaps, sorted, grouped, ranks, top), (shape, paned, followed, track_b, more))| {
            for (i, r) in rows.iter_mut().enumerate() {
                r.id = i;
            }
            let gaps = gaps.into_iter().map(|(s, l)| (K_HOUR + s, K_HOUR + s + l)).collect();
            let cols = if more { K_COLUMNS.to_vec() } else { vec!['a', 'b', 't'] };
            KSpec { rows, hour: K_HOUR, gaps, sorted, grouped, ranks, top, shape, paned, followed, track_b, cols }
        })
}

fn kept_model(s: &KSpec) -> TableModel {
    let mut t = match s.shape {
        1 => TableBuilder::log(s.hour, None),
        4 => TableBuilder::log(s.hour, Some(K_TAIL)),
        _ => TableBuilder::new(s.hour),
    };
    match s.shape {
        3 => {
            t.scroll_when_narrow();
        }
        5 => {
            t.by_date(true).product_order();
        }
        _ => {}
    }
    let panes: Vec<PaneId> = if s.paned { (0..2).map(|p| t.pane(&format!("p{p}"), TextValue::Known(Text::new(format!("Side {p}")).unwrap()), None)).collect() } else { Vec::new() };
    let name = t.who("c", "Country").pinned().widest(&["United Kingdom"]).id();
    enum KCol {
        Figure(Col<kind::Figure>),
        Pair(Col<kind::Pair>),
    }
    let cols: Vec<(char, KCol)> = s
        .cols
        .iter()
        .map(|&c| {
            let id = match c {
                'a' => KCol::Figure(t.figure("a", "Alpha", Format::Integer).bars().id()),
                'b' if s.track_b => KCol::Figure(t.figure_as("b", "Beta", Format::Integer, Kind::Track).id()),
                'b' => KCol::Figure(t.figure("b", "Beta", Format::Number(NumberFormat::new(1))).id()),
                't' => KCol::Figure(t.figure_as("t", "Track", Format::Integer, Kind::Track).id()),
                'o' => KCol::Figure(t.figure_as("o", "Of", Format::Integer, Kind::OutOf).partial(reason("One state unread")).id()),
                'p' => KCol::Pair(t.pair("p", "Won and lost", Format::Integer, ("Won", "Lost")).id()),
                'n' => KCol::Figure(t.figure("n", "Unread", Format::Integer).not_recorded(reason("Not read yet")).id()),
                _ => KCol::Figure(t.figure("x", "Extra", Format::Integer).bars().id()),
            };
            (c, id)
        })
        .collect();
    if let (Some(descending), Some((_, KCol::Figure(a)))) = (s.sorted, cols.iter().find(|(c, _)| *c == 'a')) {
        t.sort(*a, if descending { Direction::Descending } else { Direction::Ascending });
    }
    match s.ranks {
        1 => {
            t.ranked();
        }
        2 => {
            t.rank_markers();
        }
        _ => {}
    }
    if let Some(n) = s.top {
        t.top(n);
    }
    if let Some(r) = s.followed.and_then(|f| s.rows.iter().find(|r| r.id == f)) {
        t.follow(&kkey(r));
    }
    let mut starts = std::collections::HashSet::new();
    for &(first, last) in &s.gaps {
        if starts.insert(first) {
            t.gap(first, last, widget_core::model::Darkness::Gap, reason("Collector stopped"));
        }
    }
    let groups: Vec<GroupId> = if s.grouped { (0..3).map(|g| t.group(&format!("g{g}"), TextValue::Known(Text::new(format!("Group {g}")).unwrap()), g)).collect() } else { Vec::new() };
    for (i, r) in s.rows.iter().enumerate() {
        let who = if r.name.trim().is_empty() { Who::new(TextValue::NotRecorded(reason("Name unread"))) } else { Who::named(&r.name) };
        let mut m = t.row(&kkey(r)).who(name, who.paint(Paint::Series((r.id % 20) as u8)));
        for (c, id) in &cols {
            m = match (c, id) {
                ('a', KCol::Figure(id)) => match r.bar {
                    Some(k) => m.figure(*id, Figure::of(r.a.clone()).bar(Value::known(Fixed::new(k, 2).unwrap()))),
                    None => m.value(*id, r.a.clone()),
                },
                ('o', KCol::Figure(id)) => m.figure(*id, Figure::of(r.a.clone()).out_of(r.b.clone())),
                ('p', KCol::Pair(id)) => m.pair(*id, r.a.clone(), r.t.clone(), Vec::new()),
                ('b', KCol::Figure(id)) => m.value(*id, r.b.clone()),
                (_, KCol::Figure(id)) => m.value(*id, if *c == 't' { r.t.clone() } else { r.a.clone() }),
                (_, KCol::Pair(id)) => m.pair(*id, r.a.clone(), r.b.clone(), Vec::new()),
            };
        }
        let kept = if s.shape == 4 { s.rows.len().saturating_sub(K_TAIL as usize) } else { 0 };
        if let Some(p) = r.parent.and_then(|p| s.rows[kept.min(i)..i].iter().find(|q| q.id == p && !q.total)).filter(|_| !r.total) {
            m = m.parent(&kkey(p));
        }
        if let Some(g) = r.group.and_then(|g| groups.get(usize::from(g))) {
            m = m.group(*g);
        }
        if r.total {
            m = m.total();
        }
        if let Some(h) = r.reveal {
            m = m.reveal(h);
        }
        if r.open {
            m = m.open();
        }
        if let Some(p) = panes.get(usize::from(r.pane)) {
            m = m.pane(*p);
        }
        if let Some(h) = r.hour {
            m.hour(h);
        }
    }
    t.build().unwrap().into_model()
}

#[derive(Clone, Debug)]
enum KStep {
    Cells(Vec<(usize, Value)>),
    Beta(usize, Value),
    Track(usize, Value),
    Add(usize, Value),
    Append(u8),
    Remove(usize),
    Total(usize),
    Name(usize, String),
    Hour(i32),
    HourCells(i32, usize, Value),
    Gap(i32, i32),
    Open(usize),
    Regroup(usize, Option<u8>),
    Repane(usize),
    Follow(Option<usize>),
    Bar(usize, Option<i128>),
    Shape(u8),
    Flip,
    Rekind,
    Grow,
    Shrink,
    Reverse,
    DropColumn,
    AddColumn,
    Theme,
    Resize(f32, f32),
    Nothing,
}

#[derive(Clone, Debug)]
enum KPoke {
    Click(f32, f32),
    Move(f32, f32),
    Leave,
    Wheel(f32, f32),
    Key(u8),
}

fn arb_ksteps() -> impl Strategy<Value = Vec<(KStep, Vec<KPoke>)>> {
    let step = prop_oneof![
        4 => prop::collection::vec((any::<usize>(), arb_value()), 1..5).prop_map(KStep::Cells),
        2 => (any::<usize>(), arb_value()).prop_map(|(i, v)| KStep::Beta(i, v)),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| KStep::Track(i, v)),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| KStep::Add(i, v)),
        1 => (1u8..4).prop_map(KStep::Append),
        1 => any::<usize>().prop_map(KStep::Remove),
        1 => any::<usize>().prop_map(KStep::Total),
        1 => (any::<usize>(), "[A-Za-z ]{0,12}").prop_map(|(i, n)| KStep::Name(i, n)),
        2 => prop_oneof![3 => 1i32..30, 1 => -30i32..0].prop_map(KStep::Hour),
        2 => (1i32..30, any::<usize>(), arb_value()).prop_map(|(h, i, v)| KStep::HourCells(h, i, v)),
        1 => (0i32..20, 0i32..20).prop_map(|(s, l)| KStep::Gap(s, l)),
        1 => any::<usize>().prop_map(KStep::Open),
        1 => (any::<usize>(), prop::option::of(0u8..4)).prop_map(|(i, g)| KStep::Regroup(i, g)),
        1 => any::<usize>().prop_map(KStep::Repane),
        1 => prop::option::of(any::<usize>()).prop_map(KStep::Follow),
        1 => (any::<usize>(), prop::option::of(0i128..=100)).prop_map(|(i, b)| KStep::Bar(i, b)),
        1 => prop_oneof![Just(0u8), Just(1u8), Just(4u8), Just(5u8)].prop_map(KStep::Shape),
        2 => Just(KStep::Flip),
        1 => Just(KStep::Rekind),
        2 => Just(KStep::Grow),
        2 => Just(KStep::Shrink),
        1 => Just(KStep::Reverse),
        1 => Just(KStep::DropColumn),
        1 => Just(KStep::AddColumn),
        1 => Just(KStep::Theme),
        1 => (280.0f32..900.0, 120.0f32..640.0).prop_map(|(w, h)| KStep::Resize(w, h)),
        2 => Just(KStep::Nothing),
    ];
    let poke = prop_oneof![
        2 => (0.0f32..1.0, prop_oneof![1 => 0.0f32..0.25, 1 => 0.0f32..1.0]).prop_map(|(x, y)| KPoke::Click(x, y)),
        2 => (0.0f32..1.0, 0.0f32..1.0).prop_map(|(x, y)| KPoke::Move(x, y)),
        1 => Just(KPoke::Leave),
        1 => (-300.0f32..300.0, -300.0f32..300.0).prop_map(|(x, y)| KPoke::Wheel(x, y)),
        1 => (prop_oneof![Just(-1.0e6f32), Just(0.0f32), Just(1.0e6f32)], prop_oneof![Just(-1.0e6f32), Just(1.0e6f32)]).prop_map(|(x, y)| KPoke::Wheel(x, y)),
        3 => (0u8..10).prop_map(KPoke::Key),
    ];
    prop::collection::vec((step, prop::collection::vec(poke, 0..3).prop_map(|p| if p.len() == 2 { Vec::new() } else { p })), 1..12)
}

fn fresh_row(id: usize, v: Value, hour: i32) -> KRow {
    KRow { id, a: v.clone(), b: v.clone(), t: v, name: format!("Fresh {id}"), parent: None, group: None, total: false, reveal: None, open: false, hour: Some(hour), alias: 0, pane: (id % 2) as u8, bar: None }
}

fn kept_edit(s: &KSpec, step: &KStep, fresh: usize) -> KSpec {
    let mut s = s.clone();
    let n = s.rows.len();
    match step.clone() {
        KStep::Cells(list) if n > 0 => {
            for (i, v) in list {
                s.rows[i % n].a = v;
            }
        }
        KStep::Beta(i, v) if n > 0 => s.rows[i % n].b = v,
        KStep::Track(i, v) if n > 0 => s.rows[i % n].t = v,
        KStep::Add(i, v) => {
            let mut row = fresh_row(fresh, v, s.hour);
            row.hour = None;
            s.rows.insert(i % (n + 1), row);
        }
        KStep::Append(k) => {
            for j in 0..usize::from(k) {
                s.rows.push(fresh_row(fresh * 100 + j, known(j as i64), s.hour));
            }
        }
        KStep::Remove(i) if n > 0 => {
            s.rows.remove(i % n);
        }
        KStep::Total(i) if n > 0 => s.rows[i % n].total = !s.rows[i % n].total,
        KStep::Name(i, name) if n > 0 => s.rows[i % n].name = name,
        KStep::Hour(h) => s.hour += h,
        KStep::HourCells(h, i, v) => {
            s.hour += h;
            if n > 0 {
                s.rows[i % n].a = v;
            }
        }
        KStep::Gap(start, len) => s.gaps.push((s.hour + start, s.hour + start + len)),
        KStep::Open(i) if n > 0 => s.rows[i % n].open = !s.rows[i % n].open,
        KStep::Regroup(i, g) if n > 0 => s.rows[i % n].group = g,
        KStep::Repane(i) if n > 0 => s.rows[i % n].pane ^= 1,
        KStep::Follow(f) => s.followed = f.filter(|_| n > 0).map(|i| s.rows[i % n].id),
        KStep::Bar(i, b) if n > 0 => s.rows[i % n].bar = b,
        KStep::Shape(shape) => s.shape = shape,
        KStep::Flip => s.shape = if s.shape == 5 { 1 } else { 5 },
        KStep::Rekind => s.track_b = !s.track_b,
        KStep::Grow => {
            for j in 0..20 {
                s.rows.push(fresh_row(fresh * 100 + j, known(j as i64 * 7 % 23), s.hour - j as i32));
            }
        }
        KStep::Shrink => s.rows.truncate(3),
        KStep::Reverse => s.cols.reverse(),
        KStep::DropColumn => {
            s.cols.pop();
        }
        KStep::AddColumn => {
            if let Some(c) = K_COLUMNS.into_iter().find(|c| !s.cols.contains(c)) {
                s.cols.push(c);
            }
        }
        _ => {}
    }
    s
}

fn kept_steps(spec: KSpec, changes: &[(KStep, Vec<KPoke>)], with_next: bool, size: (f32, f32)) -> Vec<widget_core::testing::Step<TableModel>> {
    use widget_core::testing::{Poke, Step};
    let mut plan = vec![(spec, 0u64, size, true, Vec::new())];
    for (k, (step, pokes)) in changes.iter().enumerate() {
        let (s, mut revision, mut size, _, _) = plan.last().cloned().expect("a step");
        let mut gives = true;
        match step {
            KStep::Theme => {
                revision += 1;
                gives = false;
            }
            KStep::Resize(w, h) => {
                size = (*w, *h);
                gives = false;
            }
            KStep::Shrink => size.1 = size.1.min(150.0),
            _ => {}
        }
        let mut pokes = pokes.clone();
        match step {
            KStep::Grow => pokes.push(KPoke::Wheel(0.0, 1.0e6)),
            KStep::Shrink => pokes.insert(0, KPoke::Wheel(0.0, -10.0)),
            _ => {}
        }
        plan.push((kept_edit(&s, step, 1000 + k), revision, size, gives, pokes));
    }
    let navs = [Nav::Down, Nav::Up, Nav::End, Nav::Home, Nav::PageDown, Nav::Right, Nav::Left, Nav::Escape, Nav::Escape, Nav::Activate, Nav::PageUp];
    let mut steps = Vec::with_capacity(plan.len());
    for k in 0..plan.len() {
        let (s, revision, size, gives, pokes) = &plan[k];
        let model = gives.then(|| kept_model(s));
        let next = model.as_ref().filter(|_| with_next).and_then(|_| plan.get(k + 1).map(|p| kept_model(&p.0)));
        let pokes = pokes
            .iter()
            .map(|p| match p {
                KPoke::Click(x, y) => Poke::Click(Point::new(size.0 * x, size.1 * y)),
                KPoke::Move(x, y) => Poke::Move(Point::new(size.0 * x, size.1 * y)),
                KPoke::Leave => Poke::Leave,
                KPoke::Wheel(x, y) => Poke::Wheel(Point::new(*x, *y)),
                KPoke::Key(n) => Poke::Key(navs[usize::from(*n) % navs.len()]),
            })
            .collect();
        steps.push(Step { model: model.map(|m| (widget_core::model::Valid::new(m).unwrap(), next.map(|n| widget_core::model::Valid::new(n).unwrap()))), revision: *revision, size: *size, pokes });
    }
    steps
}

fn laid_out(l: &TableLayout) -> String {
    let mut out = vec![
        format!("lines {:?}", l.order.lines.iter().map(|x| (&x.key, x.kind, x.row, x.level, x.rank, x.pane)).collect::<Vec<_>>()),
        format!("fit {:?} panes {:?} heads {:?}", l.fit, l.panes, l.heads),
        format!("frame {:?}", (l.rows_top, l.viewport, l.extent, l.scroll, l.scroll_x, l.sort, &l.nav, l.hour)),
        format!("scales {:?} {:?}", l.scales, l.next_scales),
    ];
    for p in &l.placed {
        out.push(format!("{:?} {:?}", (p.line, p.pane, p.kind, &p.key, p.row, p.top, p.height), (p.ghost, &p.name, p.rank, p.level, p.open, p.hour)));
        out.push(format!("{:?} {:?} {:?}", p.marks, p.scrolled, p.areas));
        for o in &p.outs {
            out.push(format!("{:?}", (o.column, o.pinned, &o.marks, &o.areas, &o.spoken)));
        }
    }
    out.join("\n")
}

fn shown_truly(m: &TableModel, s: &TableState, l: &TableLayout) -> Result<(), String> {
    let o = &l.order;
    let visible = m.spec().gaps.iter().filter(|g| g.first <= m.hour).count();
    for (p, r) in o.panes.iter().enumerate() {
        let lines = &o.lines[r.start as usize..r.end as usize];
        let gaps = lines.iter().filter(|x| matches!(x.kind, LineKind::Gap(..))).count();
        let want = if o.unplaced.is_empty() { visible } else { 0 };
        if gaps != want {
            return Err(format!("pane {p} places {gaps} gap lines of {visible} visible gaps, {} said by the table", o.unplaced.len()));
        }
        let gaps: Vec<&LineId> = lines.iter().filter(|x| matches!(x.kind, LineKind::Gap(..))).map(|x| &x.id).collect();
        if gaps.iter().any(|id| !matches!(id, LineId::Gap { pane, .. } if usize::from(*pane) == p)) {
            return Err(format!("pane {p} holds a gap of another pane: {gaps:?}"));
        }
    }
    if !o.unplaced.is_empty() && o.unplaced.len() != visible {
        return Err(format!("the table says {} of {visible} visible gaps", o.unplaced.len()));
    }
    let rows = l.rows(m);
    for (i, &(pane, line)) in l.nav.iter().enumerate() {
        if matches!(o.lines[line].kind, LineKind::Group(_)) && !l.nav.get(i + 1).is_some_and(|&(q, next)| q == pane && o.lines[next].is_row()) {
            return Err(format!("a group header without a kept member: {:?}", o.lines[line].id));
        }
        if widget_core::Rows::position(&rows, &l.target(i)) != Some(i) {
            return Err(format!("line {:?} is not found at its place {i} in the navigation", o.lines[line].id));
        }
    }
    let Some(n) = s.top.or(m.spec().top) else { return Ok(()) };
    let followed = m.spec().followed.as_ref().and_then(|k| m.rows.position(k)).and_then(|r| o.line_of(r));
    let nothing_ranked = l.panes.iter().any(|p| p.nothing.is_some());
    if let Some(f) = followed
        && !nothing_ranked
        && !l.nav.iter().any(|&(_, x)| x == f)
    {
        return Err(format!("the followed row {:?} is not kept under top {n}", o.lines[f].id));
    }
    let laid = l.top.unwrap_or(n);
    if laid != n && l.extent > l.viewport + 0.5 && (laid > n || laid > 1) {
        return Err(format!("top {n} is laid as top {laid}, which a page may only grow, and a tile only cut, to the rows it holds whole: {} in {}", l.extent, l.viewport));
    }
    for pane in &l.panes {
        let roots = l.nav.iter().filter(|&&(p, x)| p == pane.index && o.lines[x].is_row() && o.lines[x].level == 1 && !m.rows.info(o.lines[x].row as usize).total).count();
        let extra = usize::from(followed.is_some_and(|f| pane.lines.contains(&f)));
        if roots > laid as usize + extra {
            return Err(format!("pane {} keeps {roots} rows under top {laid}", pane.index));
        }
    }
    Ok(())
}

fn oracles(kit: &Kit, steps: &[widget_core::testing::Step<TableModel>]) -> Result<(), String> {
    use widget_core::testing::Poke;
    let first = steps.first().map_or((0.0, 0.0), |s| s.size);
    let subject = widget_core::body::Subject { subject: "countries".into(), things: "rows".into(), loading_label: None, pinned: false };
    let mut p = widget_core::Panel::<TableFamily>::new(widget_core::FrameContent::default(), subject, first);
    p.set_body(widget_core::Body::Picture);
    for (k, step) in steps.iter().enumerate() {
        let cx = Ctx { revision: step.revision, ..kit.cx() };
        p.resize(step.size);
        if let Some((m, n)) = &step.model {
            p.set_model(m.clone(), n.clone());
        }
        p.rebuild(&cx, Fades::NONE);
        for (i, poke) in step.pokes.iter().enumerate() {
            let before = p.layout().zip(p.model()).map(|(l, m)| (l.scroll, widget_core::list::track(&l.rows(m)).end(), l.scroll_x, l.max_scroll_x, l.fit.clone()));
            match poke {
                Poke::Key(nav) => {
                    p.key(&cx, *nav, Mods::default(), (k + i) as u64);
                }
                Poke::Move(at) => {
                    p.pointer_move(&cx, *at);
                }
                Poke::Leave => {
                    p.pointer_leave(&cx);
                }
                Poke::Wheel(d) | Poke::WheelAt(_, d) => {
                    p.wheel(&cx, Point::new(0.0, 0.0), *d, widget_core::Step::Free);
                }
                Poke::Click(at) => {
                    p.press(&cx, *at, Button::Primary);
                    p.release(&cx, *at, Button::Primary);
                }
                Poke::Press(at) => {
                    p.press(&cx, *at, Button::Primary);
                }
                Poke::Release(at) => {
                    p.release(&cx, *at, Button::Primary);
                }
            }
            p.rebuild(&cx, Fades::NONE);
            if let (Poke::Wheel(d), Some((scroll, room, scroll_x, room_x, fit)), Some(l)) = (poke, before, p.layout()) {
                if l.fit != fit {
                    return Err(format!("step {k}: a wheel changed the columns from {:?} to {:?}", fit.cols, l.fit.cols));
                }
                let want = (scroll + d.y).clamp(0.0, room);
                if l.scroll != want {
                    return Err(format!("step {k}: a wheel of {} from the shown {scroll} reached {} not {want}", d.y, l.scroll));
                }
                let want = if d.x == 0.0 { scroll_x } else { (scroll_x + d.x).clamp(0.0, room_x) };
                if l.scroll_x != want {
                    return Err(format!("step {k}: a wheel of {} across from the shown {scroll_x} reached {} not {want}", d.x, l.scroll_x));
                }
            }
        }
        if let (Some(m), Some(l)) = (p.model(), p.layout()) {
            shown_truly(m, p.state(), l).map_err(|e| format!("step {k}: {e}"))?;
        }
    }
    Ok(())
}

fn fitted(layout: &Option<String>) -> Option<&str> {
    layout.as_deref()?.lines().find(|l| l.starts_with("fit "))
}

fn shared_refused() -> &'static [widget_core::testing::Refused<TableModel>] {
    static REFUSED: std::sync::OnceLock<Vec<widget_core::testing::Refused<TableModel>>> = std::sync::OnceLock::new();
    REFUSED.get_or_init(refused::refused)
}

fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(default)
}

fn kept_case(spec: KSpec, changes: &[(KStep, Vec<KPoke>)], with_next: bool, size: (f32, f32), seed: u64) -> Result<(), TestCaseError> {
    let kit = Kit::shared();
    let view = |l: &TableLayout| laid_out(l);
    let check = widget_core::testing::KeptKit::<TableFamily> {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Scoreboard".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "countries".into(), things: "rows".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 0.5, 1.0],
        layout: &view,
        targets: &|_| Vec::new(),
        acted: &|a: &TableState, b: &TableState| (a.sort != b.sort || a.open != b.open).then(|| format!("sort {:?} became {:?}, or a row opened or closed", a.sort, b.sort)),
        refused: shared_refused(),
        seed,
    };
    let mut track_b = spec.track_b;
    let steps = kept_steps(spec, changes, with_next, size);
    let stats = widget_core::testing::kept_matches_full(&check, &steps);
    prop_assert!(stats.is_ok(), "{}", stats.as_ref().unwrap_err());
    let stats = stats.unwrap();
    let truth = oracles(kit, &steps);
    prop_assert!(truth.is_ok(), "{}", truth.unwrap_err());
    let mut clicked = false;
    for (k, report) in stats.iter().enumerate().skip(1) {
        let (change, _) = &changes[k - 1];
        let r = &report.stats;
        clicked |= report.input.iter().any(|p| matches!(p, widget_core::testing::Poke::Click(..) | widget_core::testing::Poke::Press(..) | widget_core::testing::Poke::Release(..)));
        track_b ^= matches!(change, KStep::Rekind);
        if !with_next && !clicked && !report.cleared && report.input.is_empty() && steps[k].model.is_some() && steps[k].size == steps[k - 1].size && steps[k].revision == steps[k - 1].revision {
            match change {
                KStep::Nothing => {
                    prop_assert!(r.groups > 1, "step {}: the table draws in groups", k);
                    prop_assert_eq!(r.groups_kept, r.groups, "step {}: an unchanged step keeps every group", k);
                }
                KStep::Beta(i, _) if !track_b && fitted(&report.layouts.0) == fitted(&report.layouts.1) => {
                    let foot = usize::from(report.feet.0 != report.feet.1);
                    let kids = steps[k].model.as_ref().filter(|(m, _)| m.len() > 0).map_or(0, |(m, _)| {
                        let key = m.rows.key(i % m.len());
                        (0..m.len()).filter(|&row| m.rows.info(row).parent.as_ref() == Some(key)).count()
                    });
                    prop_assert!(r.groups - r.groups_kept <= 2 * (1 + kids) + foot, "step {}: one changed cell that keeps the columns' fit redraws at most its row's paint and nodes, its children's where they repeat it, and the foot only when the foot's words change (a dash or a part read in part appearing or going): {} of {} groups drawn, foot changed {}", k, r.groups - r.groups_kept, r.groups, foot == 1);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(48), max_shrink_time: 60_000, ..ProptestConfig::default() })]

    #[test]
    fn kept_rows_and_groups_draw_the_same_table_as_a_full_rebuild(spec in arb_kspec(), changes in arb_ksteps(), with_next in any::<bool>(), w in 280.0f32..900.0, h in 120.0f32..640.0, seed in any::<u64>()) {
        kept_case(spec, &changes, with_next, (w, h), seed)?;
    }
}

#[test]
fn a_kept_table_refits_its_columns_to_the_rows_it_draws_after_a_reorder() {
    let spec = KSpec {
        rows: vec![
            KRow { id: 0, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 1, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 2, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 3, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 4, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 5, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 6, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 7, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 8, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 9, a: known(-1010), b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 10, a: Value::Zero, b: Value::Zero, t: known(12), name: " ".into(), parent: Some(23), group: None, total: false, reveal: None, open: false, hour: Some(1034), alias: 0, pane: 0, bar: None },
            KRow { id: 11, a: Value::partial(Fixed::new(821, 0).unwrap(), reason("2 days unread"), Bound::AtLeast), b: Value::partial(Fixed::new(45, 1).unwrap(), reason("partial"), Bound::Partial), t: Value::NotApplicable(reason("No navy")), name: "lT icw".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: Some(973), alias: 0, pane: 1, bar: Some(14) },
            KRow { id: 12, a: Value::partial(Fixed::new(21, 1).unwrap(), reason("partial"), Bound::Partial), b: Value::partial(Fixed::new(828, 2).unwrap(), reason("partial"), Bound::Partial), t: Value::partial(Fixed::new(553, 0).unwrap(), reason("2 days unread"), Bound::AtLeast), name: "n i".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 13, a: Value::partial(Fixed::new(566, 1).unwrap(), reason("partial"), Bound::Partial), b: Value::partial(Fixed::new(525, 1).unwrap(), reason("partial"), Bound::Partial), t: Value::partial(Fixed::new(914, 1).unwrap(), reason("partial"), Bound::Partial), name: " p ".into(), parent: None, group: Some(2), total: false, reveal: None, open: true, hour: None, alias: 2, pane: 1, bar: None },
            KRow { id: 14, a: Value::Zero, b: known(4006232), t: Value::partial(Fixed::new(792, 1).unwrap(), reason("partial"), Bound::Partial), name: "".into(), parent: None, group: Some(0), total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
        ],
        hour: 1000, gaps: vec![], sorted: Some(true), grouped: true, ranks: 0, top: None, shape: 4, paned: false, followed: Some(5), track_b: false, cols: vec!['a', 'b', 't', 'x', 'o', 'p', 'n'],
    };
    let changes = vec![
        (KStep::Flip, vec![KPoke::Click(0.44788724, 0.05642294)]),
        (KStep::Rekind, vec![]),
        (KStep::AddColumn, vec![]),
        (KStep::Theme, vec![]),
        (KStep::Name(9085282835428494241, "N Y Ic".into()), vec![]),
        (KStep::DropColumn, vec![]),
        (KStep::Add(3708004820672576468, Value::NotRecorded(reason("Not recorded here"))), vec![KPoke::Wheel(-24.358492, 110.69249)]),
        (KStep::Reverse, vec![KPoke::Leave]),
        (KStep::Flip, vec![]),
    ];
    kept_case(spec, &changes, false, (802.83936, 208.8229), 5566942444673794403).unwrap();
}

#[test]
fn a_kept_row_redraws_when_the_rows_around_it_deal_its_series_colour_again() {
    let spec = KSpec{rows: vec![KRow { id:0,a:Value::known(Fixed::new(1534, 0).unwrap()),b:Value::NotApplicable(reason("No navy")),t:Value::Zero,name:"QL Rv ".into(),parent:None,group:Some(0),total:false,reveal:None,open:true,hour:Some(997),alias:0,pane:1,bar:None},KRow { id:1,a:Value::partial(Fixed::new(544, 0).unwrap(), reason("2 days unread"), Bound::AtLeast),b:Value::Zero,t:Value::known(Fixed::new(3975111, 0).unwrap()),name:"Ae bp".into(),parent:None,group:Some(0),total:false,reveal:None,open:true,hour:None,alias:2,pane:0,bar:None},KRow { id:2,a:Value::Pending(reason("Reading")),b:Value::NotRecorded(reason("Not recorded here")),t:Value::NotRecorded(reason("Not recorded here")),name:"".into(),parent:None,group:None,total:false,reveal:None,open:false,hour:None,alias:2,pane:0,bar:Some(93)},KRow { id:3,a:Value::Zero,b:Value::Pending(reason("Reading")),t:Value::known(Fixed::new(-3172506, 0).unwrap()),name:"Mk".into(),parent:None,group:None,total:false,reveal:None,open:true,hour:None,alias:0,pane:1,bar:None},KRow { id:4,a:Value::known(Fixed::new(852234, 0).unwrap()),b:Value::partial(Fixed::new(48, 0).unwrap(), reason("2 days unread"), Bound::AtLeast),t:Value::known(Fixed::new(4831046, 0).unwrap()),name:" UMkbErc H ".into(),parent:None,group:Some(0),total:false,reveal:None,open:false,hour:Some(999),alias:2,pane:0,bar:None},KRow { id:5,a:Value::known(Fixed::new(-167905, 0).unwrap()),b:Value::known(Fixed::new(2492093, 0).unwrap()),t:Value::Zero,name:"L".into(),parent:None,group:Some(2),total:false,reveal:None,open:false,hour:None,alias:0,pane:0,bar:None},KRow { id:6,a:Value::known(Fixed::new(4802735, 0).unwrap()),b:Value::known(Fixed::new(1514809, 0).unwrap()),t:Value::known(Fixed::new(-2888395, 0).unwrap()),name:"L".into(),parent:None,group:None,total:true,reveal:None,open:true,hour:None,alias:2,pane:1,bar:None},KRow { id:7,a:Value::NotRecorded(reason("Not recorded here")),b:Value::Pending(reason("Reading")),t:Value::Pending(reason("Reading")),name:"Y".into(),parent:None,group:Some(0),total:false,reveal:None,open:false,hour:Some(1004),alias:0,pane:0,bar:None},KRow { id:8,a:Value::known(Fixed::new(-2897295, 0).unwrap()),b:Value::Pending(reason("Reading")),t:Value::NotRecorded(reason("Not recorded here")),name:"ro boh".into(),parent:None,group:None,total:false,reveal:None,open:false,hour:Some(1019),alias:0,pane:1,bar:None},KRow { id:9,a:Value::NotApplicable(reason("No navy")),b:Value::NotRecorded(reason("Not recorded here")),t:Value::NotApplicable(reason("No navy")),name:"EA  Urr".into(),parent:None,group:Some(0),total:false,reveal:None,open:true,hour:Some(1029),alias:0,pane:1,bar:None}],hour:1000,gaps:vec![],sorted:Some(true),grouped:false,ranks:2,top:None,shape:5,paned:false,followed:Some(15),track_b:false,cols: vec!['a','b','t']};
    let changes = vec![(KStep::Repane(7620394650296442511),vec![]),(KStep::Cells(vec![(14813099472188926526,Value::known(Fixed::new(931271, 0).unwrap())),(11623309434492659946,Value::known(Fixed::new(4907592, 0).unwrap())),(10909802960351409371,Value::Zero)]),vec![KPoke::Click(0.57357234,0.038483936)]),(KStep::Grow,vec![KPoke::Move(0.47815675,0.46146244)]),(KStep::Remove(11697893730090305784),vec![KPoke::Wheel(94.397934,83.55243)]),(KStep::Repane(13497449590381001141),vec![]),(KStep::Open(1894385491903200993),vec![KPoke::Key(8)]),(KStep::HourCells(7,10094088586409081227,Value::known(Fixed::new(4096109, 0).unwrap())),vec![]),(KStep::Shrink,vec![KPoke::Wheel(-1000000.0,1000000.0)]),(KStep::Hour(29),vec![])];
    kept_case(spec, &changes, true, (607.02264, 464.66095), 16514947177382116531).unwrap();
}

#[test]
fn a_free_wheel_on_a_log_lands_exactly_where_it_was_sent() {
    let spec = KSpec {
        rows: vec![KRow { id: 0, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: Some(0), total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None }],
        hour: 1000, gaps: vec![], sorted: None, grouped: true, ranks: 0, top: None, shape: 0, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't'],
    };
    let changes = vec![(KStep::Flip, vec![]), (KStep::Repane(0), vec![KPoke::Wheel(0.0, 3.325_694_8)])];
    kept_case(spec, &changes, false, (280.0, 120.0), 0).unwrap();
}

#[test]
fn a_value_change_on_an_empty_table_keeps_it_as_a_rebuild_draws_it() {
    let spec = KSpec { rows: vec![], hour: 1000, gaps: vec![], sorted: None, grouped: false, ranks: 0, top: None, shape: 0, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't'] };
    let changes = vec![(KStep::Beta(0, Value::Zero), vec![])];
    kept_case(spec, &changes, false, (280.0, 120.0), 7648340289436317900).unwrap();
}

#[test]
fn a_top_one_table_grown_in_a_wide_frame_keeps_only_the_rows_it_lays_whole() {
    let spec = KSpec { rows: vec![], hour: 1000, gaps: vec![], sorted: None, grouped: false, ranks: 0, top: Some(1), shape: 0, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't'] };
    let changes = vec![(KStep::Reverse, vec![]), (KStep::Grow, vec![])];
    kept_case(spec, &changes, false, (849.62366, 366.13016), 1).unwrap();
}

#[test]
fn an_unchanged_step_after_a_wheel_past_the_end_rebuilds_nothing() {
    let spec = KSpec { rows: vec![], hour: 1000, gaps: vec![], sorted: None, grouped: false, ranks: 0, top: None, shape: 4, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't'] };
    let changes = vec![
        (KStep::Grow, vec![]),
        (KStep::Cells(vec![(0, Value::Zero)]), vec![]),
        (KStep::Add(0, Value::Zero), vec![]),
        (KStep::Grow, vec![KPoke::Leave]),
        (KStep::Grow, vec![KPoke::Key(0)]),
        (KStep::Flip, vec![KPoke::Wheel(0.0, 1.0e6)]),
    ];
    kept_case(spec, &changes, false, (866.4529, 300.5839), 12653678487387617808).unwrap();
}

#[test]
fn a_wheel_up_and_across_keeps_the_room_across_it_started_with() {
    let spec = KSpec {
        rows: vec![
            KRow { id: 0, a: Value::NotRecorded(reason("Not recorded here")), b: Value::Zero, t: Value::Zero, name: " Aaaaa ".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None },
            KRow { id: 1, a: Value::Zero, b: known(9), t: Value::Pending(reason("Reading")), name: "sOpLQRv A  ".into(), parent: None, group: Some(0), total: false, reveal: Some(1026), open: true, hour: None, alias: 0, pane: 0, bar: Some(81) },
        ],
        hour: 1000, gaps: vec![(1034, 1051)], sorted: Some(false), grouped: false, ranks: 2, top: None, shape: 1, paned: true, followed: None, track_b: false, cols: vec!['a', 'b', 't'],
    };
    let changes = vec![
        (KStep::DropColumn, vec![]),
        (KStep::Shrink, vec![]),
        (KStep::Grow, vec![]),
        (KStep::Open(9149656959236422994), vec![]),
        (KStep::Flip, vec![]),
        (KStep::Bar(663781062603774271, Some(96)), vec![KPoke::Wheel(234.46721, -48.73456)]),
        (KStep::Shrink, vec![]),
        (KStep::Cells(vec![(6079832187406724583, Value::Pending(reason("Reading"))), (10211230855957508786, known(3942020)), (16030336884009234365, known(-2028511)), (16906008223622274527, Value::Pending(reason("Reading")))]), vec![]),
        (KStep::Nothing, vec![]),
        (KStep::Theme, vec![KPoke::Move(0.98441464, 0.41076398)]),
        (KStep::Cells(vec![(11139898082206205811, known(-4022337)), (13943264565825833629, known(-3959142)), (5748078260612775999, Value::NotApplicable(reason("No navy"))), (9135975685519298063, known(-2420030))]), vec![KPoke::Key(3)]),
    ];
    kept_case(spec, &changes, true, (306.58963, 438.46863), 6353418026581028934).unwrap();
}

#[test]
fn a_rest_after_a_wheel_to_the_end_leaves_nothing_to_rebuild() {
    let spec = KSpec { rows: vec![], hour: 1000, gaps: vec![], sorted: Some(false), grouped: false, ranks: 1, top: Some(8), shape: 5, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't', 'x', 'o', 'p', 'n'] };
    let changes = vec![
        (KStep::Cells(vec![(758, Value::Pending(reason("Reading")))]), vec![]),
        (KStep::Name(4416187345313248568, "LTzvZdVa".into()), vec![]),
        (KStep::Grow, vec![KPoke::Move(0.2487701, 0.72619164)]),
        (KStep::Remove(9409280095849169429), vec![]),
        (KStep::Track(14211353024129662335, Value::NotRecorded(reason("Not recorded here"))), vec![]),
        (KStep::Track(7094344093897789662, Value::NotApplicable(reason("No navy"))), vec![]),
        (KStep::Grow, vec![KPoke::Wheel(0.0, 1.0e6)]),
    ];
    kept_case(spec, &changes, false, (547.77527, 354.05402), 8461020793577417696).unwrap();
}

#[test]
fn rows_tile_on_whole_pixels_at_a_fractional_scale() {
    let kit = Kit::at(Scale::new(1.25).unwrap());
    let names: Vec<(String, String)> = (0..12).map(|i| (format!("T{i:02}"), format!("Country {i}"))).collect();
    let rows: Vec<_> = names.iter().enumerate().map(|(i, (tag, name))| (tag.as_str(), name.as_str(), known(100 - i as i64), known(1))).collect();
    let d = draw(&kit, &scoreboard(10, &rows), None, &TableState::default(), body(900.0, 900.0));
    let mut slots: Vec<(f32, f32)> = d.layout.placed.iter().filter(|p| !p.ghost).map(|p| (d.scene.transform(scene_marks::Key::of(("table", "line", &p.id))).expect("a placed row has a slot").translate.y, p.height)).collect();
    slots.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(slots.len(), 12);
    for pair in slots.windows(2) {
        assert_eq!(pair[0].0 + pair[0].1, pair[1].0, "a row placed on a whole pixel ends where the next begins, so a pointer on the seam picks one row: {slots:?}");
    }
}

fn tv(s: &str) -> TextValue {
    TextValue::Known(Text::new(s).unwrap())
}

fn nav_targets(l: &TableLayout) -> Vec<TableTarget> {
    (0..l.nav.len()).map(|i| l.target(i)).collect()
}

fn press(p: &mut widget_core::Panel<TableFamily>, cx: &Ctx<'_>, nav: Nav, times: usize) {
    for k in 0..times {
        p.key(cx, nav, Mods::default(), k as u64);
        p.pose(cx, &widget_core::Clock { reduced: true, ..widget_core::Clock::still(0.0) });
        p.rebuild(cx, Fades::NONE);
    }
}

#[test]
fn a_group_header_counts_its_own_members_and_speaks_its_label_plain() {
    let kit = Kit::new();
    let mut t = TableBuilder::log(100, None);
    let n = t.text("n", "Event").id();
    let g = t.group("war", TextValue::Partial { text: Text::new("War").unwrap(), reason: reason("Fronts unread"), bound: Bound::Partial }, 0);
    t.row("e1").label(n, "First").hour(97).group(g);
    t.row("e2").label(n, "Second").hour(95).group(g);
    t.gap(98, 99, widget_core::model::Darkness::Gap, reason("Collector stopped"));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let head = d.layout.placed.iter().find(|p| p.kind == PlacedKind::Group).unwrap();
    assert!(head.name.ends_with(", 2 rows"), "a gap after the header is not a member's end: {}", head.name);
    assert_eq!(head.name, "War, 2 rows", "a partial label is said plain, never by its reason");

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let s = t.figure("s", "Score", Format::Integer).id();
    t.sort(s, Direction::Descending);
    let (a, b) = (t.pane("a", tv("A"), None), t.pane("b", tv("B"), None));
    let g = t.group("g", tv("Group"), 0);
    t.row("x").who(who, Who::named("X")).value(s, known(3)).pane(a).group(g);
    t.row("t").who(who, Who::named("Total")).value(s, known(3)).pane(b).total();
    t.row("y").who(who, Who::named("Y")).value(s, known(2)).pane(b);
    t.row("z").who(who, Who::named("Z")).value(s, known(1)).pane(b);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 400.0));
    let head = d.layout.placed.iter().find(|p| p.kind == PlacedKind::Group).unwrap();
    assert_eq!(head.name, "Group, 1 row", "the last group of pane one does not count pane two");

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let (a, b) = (t.pane("a", tv("A"), None), t.pane("b", tv("B"), None));
    let g = t.group("g", tv("Group"), 0);
    t.row("x").who(who, Who::named("X")).pane(a).group(g);
    t.row("w").who(who, Who::named("W")).pane(b).group(g);
    t.row("y").who(who, Who::named("Y")).pane(b);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 400.0));
    let heads: Vec<(usize, String)> = d.layout.placed.iter().filter(|p| p.kind == PlacedKind::Group).map(|p| (p.pane, p.name.clone())).collect();
    assert_eq!(heads, [(0, "Group, 1 row".to_owned()), (1, "Group, 1 row".to_owned()), (1, "Other, 1 row".to_owned())], "a group in two panes heads each");
    assert_eq!(d.scene.semantics().into_iter().filter(|n| n.role == Role::Group).count(), 3);
}

#[test]
fn top_n_keeps_the_followed_row_at_its_true_rank_and_headers_only_for_kept_members() {
    let kit = Kit::new();
    let followed = |emphasis: bool| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").id();
        let s = t.figure("s", "Score", Format::Integer).id();
        t.sort(s, Direction::Descending).ranked().top(2).follow("d").emphasis(emphasis);
        for (k, v) in [("a", 6), ("b", 5), ("c", 4), ("d", 3), ("e", 2)] {
            t.row(k).who(who, Who::named(k)).value(s, known(v));
        }
        t.build().unwrap().into_model()
    };
    let m = followed(true);
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let highlighted = |d: &Drawn| d.layout.placed.iter().filter(|p| p.selected.is_some() && !p.ghost).map(|p| p.key.as_str().to_owned()).collect::<Vec<_>>();
    assert_eq!(highlighted(&d), ["d"], "the followed row is banded");
    let plain = followed(false);
    let quiet = draw(&kit, &plain, None, &TableState::default(), body(700.0, 400.0));
    assert!(highlighted(&quiet).is_empty(), "with the highlight off no row is banded and no accent edge is drawn");
    assert_eq!(nav_targets(&quiet.layout), nav_targets(&d.layout), "the followed row keeps its pin");
    let rank_of = |d: &Drawn| d.layout.order.position(&LineId::Row(RowKey::from("d"))).map(|line| d.layout.order.lines[line].rank);
    assert_eq!(rank_of(&quiet), rank_of(&d), "and its true rank");
    let rebuilt = draw(&kit, &m, Some(&plain), &TableState::default(), body(700.0, 400.0));
    assert!(highlighted(&rebuilt).len() <= 1, "turning the highlight off lays out as a change of the same rows");
    let row = |k: &str| TableTarget::Row(RowKey::from(k));
    let o = &d.layout.order;
    assert_eq!(nav_targets(&d.layout), [row("a"), row("b"), row("d")], "the followed row is kept");
    let d_line = o.position(&LineId::Row(RowKey::from("d"))).unwrap();
    assert_eq!(o.lines[d_line].rank, 4, "at its true rank");
    assert_eq!(d.layout.panes[0].ghost.map(|g| o.lines[g].key.as_str()), Some("c"), "the next row waits unseen below");
    let rows: Vec<String> = d.scene.semantics().into_iter().filter(|n| n.role == Role::Row).map(|n| n.name).collect();
    assert_eq!(rows, ["a", "b", "d"]);

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let s = t.figure("s", "Score", Format::Integer).id();
    t.sort(s, Direction::Descending).ranked().top(10).follow("r38");
    for n in 0..40i64 {
        let k = format!("r{n:02}");
        t.row(&k).who(who, Who::named(&k)).value(s, known(1000 - n));
    }
    let m = t.build().unwrap().into_model();
    for height in (120..=480).step_by(5) {
        let at_top = draw(&kit, &m, None, &TableState::default(), body(700.0, height as f32)).layout;
        for scrolled in [0, 2] {
            let mut state = TableState::default();
            state.list.scroll = widget_core::list::Scroll::new(at_top.span(scrolled).0);
            let l = draw(&kit, &m, None, &state, body(700.0, height as f32)).layout;
            let in_sight: Vec<&str> = l.placed.iter().filter(|p| !p.ghost && p.kind == PlacedKind::Row && p.top + p.height > l.scroll && p.top < l.scroll + l.whole).map(|p| p.key.as_str()).collect();
            assert_eq!(in_sight.last(), Some(&"r38"), "at {height} px, {scrolled} rows scrolled: the Always Show row is drawn below the rows in sight: {in_sight:?}");
            let kept = l.placed(&RowKey::from("r38")).unwrap();
            assert!(kept.top >= l.scroll && kept.top + kept.height <= l.scroll + l.whole + 0.01, "at {height} px, {scrolled} rows scrolled: the followed row is wholly in the window");
            assert_eq!(l.placed.iter().filter(|p| p.key.as_str() == "r38").count(), 1, "at {height} px: drawn once");
        }
    }

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let s = t.figure("s", "Score", Format::Integer).id();
    t.sort(s, Direction::Descending).ranked().top(2);
    let (one, two) = (t.group("one", tv("One"), 0), t.group("two", tv("Two"), 1));
    for (k, v, g) in [("a", 6, one), ("b", 5, two), ("c", 4, one), ("d", 3, two)] {
        t.row(k).who(who, Who::named(k)).value(s, known(v)).group(g);
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let one = TableTarget::Group { pane: 0, group: Some("one".into()) };
    assert_eq!(nav_targets(&d.layout), [one, row("a"), row("c")], "a group with no kept member has no header");
}

#[test]
fn a_top_n_keeps_the_rows_its_measure_ranks_first_when_sorted_by_a_column_that_is_no_figure_and_a_figure_sort_ranks_by_that_figure() {
    let kit = Kit::new();
    let table = |follow: Option<&str>| {
        let mut t = TableBuilder::new(1);
        let who = t.who("country", "Country").id();
        let planes = t.figure("planes", "Aircraft", Format::Integer).id();
        let ships = t.figure("ships", "Ships", Format::Integer).id();
        t.sort(planes, Direction::Descending).ranked().top(3);
        if let Some(tag) = follow {
            t.follow(tag);
        }
        for (k, name, p, s) in [("AAR", "Aarland", 1, 9), ("BEX", "Bexmoor", 7, 1), ("CUL", "Culvia", 3, 5), ("DOR", "Dorrin", 9, 2), ("ELM", "Elmar", 5, 7), ("FEN", "Fennik", 2, 8)] {
            t.row(k).who(who, Who::named(name)).value(planes, known(p)).value(ships, known(s));
        }
        t.build().unwrap().into_model()
    };
    let row = |k: &str| TableTarget::Row(RowKey::from(k));
    let sorted = |column: &str, direction: Direction| TableState { sort: Some((std::sync::Arc::from(column), direction)), ..TableState::default() };
    let m = table(None);
    let shown = |state: &TableState| nav_targets(&draw(&kit, &m, None, state, body(700.0, 400.0)).layout);
    assert_eq!(shown(&TableState::default()), [row("DOR"), row("BEX"), row("ELM")], "the top three by aircraft, most first");
    assert_eq!(shown(&sorted("country", Direction::Ascending)), [row("BEX"), row("DOR"), row("ELM")], "sorted by country the same three stay, in country order");
    assert_eq!(shown(&sorted("country", Direction::Descending)), [row("ELM"), row("DOR"), row("BEX")]);
    assert_eq!(shown(&sorted("ships", Direction::Descending)), [row("AAR"), row("FEN"), row("ELM")], "a sort by another figure ranks by that figure, as the old scoreboard did");
    assert_eq!(shown(&sorted("planes", Direction::Ascending)), [row("AAR"), row("FEN"), row("CUL")], "and a figure sorted lowest first keeps the lowest three");
    let d = draw(&kit, &m, None, &sorted("country", Direction::Ascending), body(700.0, 400.0));
    assert_eq!(d.layout.panes[0].ghost.map(|g| d.layout.order.lines[g].key.as_str()), Some("CUL"), "the row waiting unseen is the measure's next, not the next name");
    let followed = table(Some("AAR"));
    assert_eq!(nav_targets(&draw(&kit, &followed, None, &sorted("country", Direction::Ascending), body(700.0, 400.0)).layout), [row("AAR"), row("BEX"), row("DOR"), row("ELM")], "the followed row joins the top three in its place by country");
}

#[test]
fn a_top_n_keeps_no_zero_while_nothing_is_below_zero_and_a_nameless_row_never_wins_a_tie() {
    let kit = Kit::new();
    let table = |rows: &[(&str, Option<&str>, i64)], top: Option<u32>| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").id();
        let s = t.figure("s", "Score", Format::Integer).id();
        t.sort(s, Direction::Descending).ranked();
        if let Some(n) = top {
            t.top(n);
        }
        for &(k, name, v) in rows {
            let named = match name {
                Some(name) => Who::named(name),
                None => Who::new(TextValue::NotRecorded(Reason::new("no localisation key names ZZD").unwrap())),
            };
            t.row(k).who(who, named).value(s, known(v));
        }
        t.build().unwrap().into_model()
    };
    let shown = |m: &TableModel| nav_targets(&draw(&kit, m, None, &TableState::default(), body(700.0, 400.0)).layout);
    let row = |k: &str| TableTarget::Row(RowKey::from(k));
    let first_hour = [("zzd", None, 0), ("kqa", Some("Korr"), 0), ("kqb", Some("Vexx"), 0), ("kqc", Some("Qarr"), 5)];
    assert_eq!(shown(&table(&first_hour, None)), [row("kqc"), row("kqa"), row("kqb"), row("zzd")], "every row is listed without a top, and the nameless one loses the tie at zero");
    assert_eq!(shown(&table(&first_hour, Some(3))), [row("kqc")], "with nothing below zero, a zero is none and holds no place in a top");
    let signed = [("zzd", None, 0), ("kqa", Some("Korr"), 0), ("kqb", Some("Vexx"), -2), ("kqc", Some("Qarr"), 5)];
    assert_eq!(shown(&table(&signed, Some(3))), [row("kqc"), row("kqa"), row("zzd")], "above a value below zero, zero is a place");
    let followed = |value: Value| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").id();
        let s = t.figure("s", "Score", Format::Integer).id();
        t.sort(s, Direction::Descending).ranked().top(3).follow("kqa");
        for (k, name) in [("kqa", "Korr"), ("kqb", "Vexx")] {
            t.row(k).who(who, Who::named(name)).value(s, value.clone());
        }
        let d = draw(&kit, &t.build().unwrap().into_model(), None, &TableState::default(), body(700.0, 400.0));
        let said: Vec<String> = d.scene.semantics().into_iter().filter(|n| n.role == Role::Status).map(|n| n.name).collect();
        (nav_targets(&d.layout).len(), said)
    };
    let (rows, said) = followed(Value::Zero);
    assert_eq!(rows, 0, "with no row holding a place, the followed one included, the top lists no lone zero");
    assert!(said.iter().any(|s| s.starts_with("No Country Above Zero")), "and says why: {said:?}");
    let (rows, said) = followed(Value::partial(Fixed::ZERO, Reason::new("Scores in hours the recording missed are not counted").unwrap(), widget_core::Bound::AtLeast));
    assert_eq!(rows, 0);
    assert!(said.iter().any(|s| s.starts_with("No Country Above Zero")) && !said.iter().any(|s| s.contains("Scores in hours the recording missed are not counted")), "a top of lower bounds of zero says the same, and never why: {said:?}");
}

#[test]
fn the_wheel_starts_from_the_scroll_the_layout_shows() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = table_panel();
    p.set_model(widget_core::model::Valid::new(big(1500, 1, None)).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.wheel(&cx, Point::new(100.0, 200.0), Point::new(0.0, 1.0e7), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(widget_core::model::Valid::new(big(60, 1, None)).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let shown = p.layout().unwrap().scroll;
    assert!(shown > 0.0);
    p.wheel(&cx, Point::new(100.0, 200.0), Point::new(0.0, -10.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().scroll, shown - 10.0, "the first wheel up moves the list");

    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").pinned().id();
    let cols: Vec<_> = (0..24).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).id()).collect();
    t.sort(cols[0], Direction::Descending).scroll_when_narrow();
    let mut r = t.row("A").who(name, Who::named("Arvenia"));
    for c in &cols {
        r = r.value(*c, known(1));
    }
    let mut p = table_panel();
    p.resize((400.0, 300.0));
    p.set_model(t.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.wheel(&cx, Point::new(100.0, 100.0), Point::new(1.0e7, 0.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    p.resize((700.0, 300.0));
    p.rebuild(&cx, Fades::NONE);
    let shown = p.layout().unwrap().scroll_x;
    assert!(shown > 0.0);
    p.wheel(&cx, Point::new(100.0, 100.0), Point::new(-10.0, 0.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().scroll_x, shown - 10.0, "the first wheel left moves the columns");
}

#[test]
fn table_scrolling_is_independent_of_rebuilds_between_wheel_events() {
    let kit = Kit::new();
    let cx = kit.cx();
    let scrolled = |between: bool| {
        let mut p = table_panel();
        p.set_model(widget_core::model::Valid::new(big(1500, 1, None)).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.wheel(&cx, Point::new(100.0, 200.0), Point::new(0.0, 20.0), widget_core::Step::Free);
        if between {
            p.rebuild(&cx, Fades::NONE);
        }
        p.wheel(&cx, Point::new(100.0, 200.0), Point::new(0.0, 20.0), widget_core::Step::Free);
        p.rebuild(&cx, Fades::NONE);
        p.layout().unwrap().scroll
    };
    assert_eq!((scrolled(false), scrolled(true)), (40.0, 40.0), "two wheel events scroll the same whether or not a rebuild ran between them");

    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").pinned().id();
    let cols: Vec<_> = (0..24).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).id()).collect();
    t.sort(cols[0], Direction::Descending).scroll_when_narrow();
    let mut r = t.row("A").who(name, Who::named("Arvenia"));
    for c in &cols {
        r = r.value(*c, known(1));
    }
    let wide = t.build().unwrap();
    let across = |between: bool| {
        let mut p = table_panel();
        p.resize((400.0, 300.0));
        p.set_model(wide.clone(), None);
        p.rebuild(&cx, Fades::NONE);
        p.wheel(&cx, Point::new(100.0, 100.0), Point::new(20.0, 0.0), widget_core::Step::Free);
        if between {
            p.rebuild(&cx, Fades::NONE);
        }
        p.wheel(&cx, Point::new(100.0, 100.0), Point::new(20.0, 0.0), widget_core::Step::Free);
        p.rebuild(&cx, Fades::NONE);
        p.layout().unwrap().scroll_x
    };
    assert_eq!((across(false), across(true)), (40.0, 40.0), "and so do two sideways wheel events");
}

#[test]
fn the_focused_table_cell_emphasises_its_figure() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = table_panel();
    p.set_model(widget_core::model::Valid::new(five()).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    press(&mut p, &cx, Nav::Down, 1);
    press(&mut p, &cx, Nav::Home, 1);
    press(&mut p, &cx, Nav::Right, 2);
    let focused = p.tooltip().unwrap();
    assert!(focused.rows.iter().any(|r| r.strong && r.tone == widget_core::Tone::Default), "the focused cell's figure is emphasised, not toned as good news: {:?}", focused.rows);
}

fn dated(hour: i32, rows: &[(&str, i32, i64)], panes: bool) -> TableModel {
    let mut t = TableBuilder::new(hour);
    t.by_date(true);
    let date = t.date("date", "Date").id();
    let s = t.figure("s", "Score", Format::Integer).id();
    let ps = if panes { vec![t.pane("a", tv("A"), None), t.pane("b", tv("B"), None)] } else { Vec::new() };
    t.sort(date, Direction::Descending);
    for (i, (k, h, v)) in rows.iter().enumerate() {
        let r = t.row(k).at(date, *h).hour(*h).value(s, known(*v));
        if let Some(p) = ps.get(i % 2) {
            r.pane(*p);
        }
    }
    t.gap(rows[0].1 + 1, rows[0].1 + 5, widget_core::model::Darkness::Gap, reason("Collector stopped"));
    t.build().unwrap().into_model()
}

#[test]
fn gaps_stay_in_chronological_views_and_otherwise_become_a_table_notice() {
    let kit = Kit::new();
    let day = cells::hours_per_day();
    let base = 60_759_360;
    let rows = [("e1", base, 1), ("e2", base + day, 3), ("e3", base + day * 2, 2)];
    let m = dated(base + day * 3, &rows, false);
    let kinds = |d: &Drawn| d.layout.order.lines.iter().map(|l| if matches!(l.kind, LineKind::Gap(..)) { "gap".to_owned() } else { l.key.as_str().to_owned() }).collect::<Vec<_>>();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    assert_eq!(kinds(&d), ["e3", "e2", "gap", "e1"], "sorted newest first by date");
    let up = TableState { sort: Some(("date".into(), Direction::Ascending)), ..TableState::default() };
    let d = draw(&kit, &m, None, &up, body(700.0, 400.0));
    assert_eq!(kinds(&d), ["e1", "gap", "e2", "e3"], "and oldest first");
    assert!(d.layout.order.unplaced.is_empty() && d.layout.notice.is_none());
    let by_score = TableState { sort: Some(("s".into(), Direction::Descending)), ..TableState::default() };
    let d = draw(&kit, &m, None, &by_score, body(700.0, 400.0));
    assert_eq!(kinds(&d), ["e2", "e3", "e1"], "a gap is not placed among rows that are not in time order");
    assert_eq!(d.layout.order.unplaced, [0], "the missing span is said once for the table");
    assert!(d.scene.semantics().iter().any(|n| n.role == Role::Status && n.name.starts_with(&format!("{} \u{b7} ", widget_core::body::STATE_NOT_RECORDED))), "and spoken");

    let m = dated(base + day * 3, &[("e1", base, 1), ("e2", base, 3), ("e3", base + day * 2, 2), ("e4", base + day * 2, 2)], true);
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 400.0));
    let gaps: Vec<&LineId> = d.layout.order.lines.iter().filter(|l| matches!(l.kind, LineKind::Gap(..))).map(|l| &l.id).collect();
    let first = rows[0].1 + 1;
    assert_eq!(gaps, [&LineId::Gap { pane: 0, first }, &LineId::Gap { pane: 1, first }], "each pane keeps the gap in its own time order");
    assert!(d.layout.order.unplaced.is_empty());

    let mut t = TableBuilder::log(100, None);
    t.text("n", "Event");
    t.gap(150, 160, widget_core::model::Darkness::Gap, reason("Collector stopped"));
    assert!(matches!(t.build().unwrap().into_model().body(), Some(widget_core::Body::Empty { .. })), "a gap still to come is not shown at this hour");
}

#[test]
fn keyboard_focus_is_revealed_pages_within_its_pane_and_marks_every_line() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").pinned().id();
    let cols: Vec<_> = (0..12).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).id()).collect();
    t.sort(cols[0], Direction::Descending).scroll_when_narrow();
    let mut r = t.row("A").who(name, Who::named("Arvenia"));
    for c in &cols {
        r = r.value(*c, known(1));
    }
    let model = t.build().unwrap();
    let content: f32 = (1..model.columns().len()).map(|c| crate::fit::natural(&model, c, Some(2), &cx)).sum();
    let mut p = table_panel();
    p.resize((f32::midpoint(content, 0.0), 300.0));
    p.set_model(model, None);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.layout().unwrap().max_scroll_x > 0.0, "the case needs columns wider than the pane");
    press(&mut p, &cx, Nav::Down, 1);
    press(&mut p, &cx, Nav::Right, 13);
    let l = p.layout().unwrap();
    let pane = &l.panes[0];
    let last = l.fit.cols.last().unwrap();
    assert!(last.x + last.width - l.scroll_x <= pane.width + 0.5, "the focused last column is scrolled into view: {} {}", last.x + last.width - l.scroll_x, pane.width);
    p.wheel(&cx, Point::new(100.0, 100.0), Point::new(1.0e7, 0.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    press(&mut p, &cx, Nav::Left, 12);
    let l = p.layout().unwrap();
    let first = &l.fit.cols[1];
    assert!(first.x - l.scroll_x >= l.fit.pinned_w - 0.5, "a column focused behind the pinned region comes out from under it");

    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Template").id();
    let n = t.figure("n", "Divisions", Format::Integer).id();
    t.sort(n, Direction::Descending);
    t.row("p").label(name, "Parent").value(n, known(100)).open();
    for i in 0..40 {
        t.row(&format!("p/{i:02}")).label(name, &format!("Child {i}")).value(n, known(40 - i)).parent("p");
    }
    let mut p = table_panel();
    p.set_model(t.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    press(&mut p, &cx, Nav::End, 1);
    assert!(p.layout().unwrap().scroll > 0.0);
    press(&mut p, &cx, Nav::Left, 1);
    assert_eq!(p.state().list.focus, Some(TableTarget::Row(RowKey::from("p"))));
    let l = p.layout().unwrap();
    let rows = l.rows(p.model().unwrap());
    let (top, h) = widget_core::Rows::span(&rows, widget_core::Rows::position(&rows, &TableTarget::Row(RowKey::from("p"))).unwrap());
    assert!(top >= l.scroll && top + h <= l.scroll + l.viewport, "the parent is scrolled into view");

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let s = t.figure("s", "Score", Format::Integer).id();
    t.sort(s, Direction::Descending);
    let (a, b) = (t.pane("a", tv("A"), None), t.pane("b", tv("B"), None));
    for i in 0..30 {
        t.row(&format!("a{i:02}")).who(who, Who::named(&format!("A {i}"))).value(s, known(100 - i)).pane(a);
        t.row(&format!("b{i:02}")).who(who, Who::named(&format!("B {i}"))).value(s, known(100 - i)).pane(b);
    }
    let mut p = table_panel();
    p.set_model(t.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    press(&mut p, &cx, Nav::Down, 27);
    press(&mut p, &cx, Nav::PageDown, 1);
    assert_eq!(p.state().list.focus, Some(TableTarget::Row(RowKey::from("a29"))), "a page stops at the end of its pane");

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let g = t.group("g", tv("Group"), 0);
    t.row("x").who(who, Who::named("X")).group(g);
    let mut p = table_panel();
    p.set_model(t.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    press(&mut p, &cx, Nav::Home, 1);
    let l = p.layout().unwrap();
    let head = l.placed.iter().find(|q| q.kind == PlacedKind::Group).unwrap();
    assert!(head.marks.iter().any(|(_, m)| matches!(m, Mark::Focus { .. })), "a focused group header shows its focus");
}

#[test]
fn a_frozen_prefix_stays_in_its_own_pane_and_leaves_a_scrolling_region() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("c", "Country").pinned().widest(&["The Very Long Name Of A Country That Cannot Fit"]).id();
    let cols: Vec<_> = (0..4).map(|i| t.figure(&format!("c{i}"), &format!("Column {i}"), Format::Integer).id()).collect();
    t.sort(cols[0], Direction::Descending).scroll_when_narrow();
    let (a, b) = (t.pane("a", tv("A"), None), t.pane("b", tv("B"), None));
    for (k, pane) in [("a0", a), ("a1", a), ("a2", a), ("b0", b)] {
        let mut r = t.row(k).who(name, Who::named(k)).pane(pane);
        for c in &cols {
            r = r.value(*c, known(1));
        }
    }
    let m = t.build().unwrap().into_model();
    let cx = kit.cx();
    let long = crate::fit::natural(&m, 1, Some(2), &cx);
    let pane = long - cx.styles.table.slim_width;
    let d = draw(&kit, &m, None, &TableState::default(), body(pane + pane + cx.styles.table.pane_gutter, 300.0));
    let l = &d.layout;
    assert!(long > l.panes[0].width, "the case needs a frozen prefix wider than its pane: {long} in {}", l.panes[0].width);
    assert!(l.fit.pinned_w < l.panes[0].width, "a scrolling region is left: {} of {}", l.fit.pinned_w, l.panes[0].width);
    let a2 = l.placed(&RowKey::from("a2")).unwrap();
    let at = Point::new(l.panes[1].x + 4.0, l.rows_top + a2.top + f32::midpoint(a2.height, 0.0));
    assert_eq!(d.scene.hit(at).and_then(|k| d.picture.target(k)), None, "pane one takes no clicks in pane two");
}

#[test]
fn a_log_names_every_rows_day_quietly_after_the_first_in_the_label_type() {
    let kit = Kit::new();
    let cx = kit.cx();
    let base = 60_759_360;
    let mut t = TableBuilder::log(base + 10, None);
    t.by_date(true);
    let date = t.date("date", "Date").id();
    let n = t.text("n", "Battle").id();
    t.row("e1").at(date, base + 2).hour(base + 2).label(n, "16th Battle of Cataluña");
    t.row("e2").at(date, base + 1).hour(base + 1).label(n, "15th Battle of Cataluña");
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(600.0, 300.0));
    let day = |k: &str| marks_of(placed_row(&d, k), date.index()).into_iter().find_map(|m| if let Mark::Text { text, ink, .. } = m { Some((glyphs(text), text.width, *ink)) } else { None });
    let mut rows: Vec<&Placed> = d.layout.placed.iter().filter(|p| p.row.is_some()).collect();
    rows.sort_by(|a, b| a.top.total_cmp(&b.top));
    let keys: Vec<&str> = rows.iter().map(|p| p.key.as_str()).collect();
    let first = day(keys[0]).expect("the day's first row names it");
    let second = day(keys[1]).expect("a later row of the same day still names it, so no date cell is blank");
    assert_eq!(first.0, second.0);
    assert_ne!(first.2, second.2, "the repeat is drawn in quieter ink");
    assert_eq!(first.1, cx.text.width(&first.0, &cx.ty(scene_style::TypeRole::Label)), "a date is set in the regular label type, lighter than the row's name");
}

struct NarrowOnes;

impl scene_marks::TextMeasure for NarrowOnes {
    fn shape(&self, text: &str, style: &scene_style::TypeStyle, max_width: Option<f32>) -> scene_marks::ShapedText {
        let advance = |c: char| style.size * if c == '1' { 0.3 } else { 0.55 };
        let mut glyphs = Vec::new();
        let mut width = 0.0;
        for c in text.chars() {
            if max_width.is_some_and(|m| width + advance(c) > m) {
                return scene_marks::ShapedText { glyphs, width, truncated: true, ..scene_marks::ShapedText::default() };
            }
            glyphs.push(scene_marks::PlacedGlyph { id: scene_marks::GlyphId(u32::from(c)), x: width.round() as i32, y: 0 });
            width += advance(c);
        }
        scene_marks::ShapedText { glyphs, width, ascent: style.size * 0.55, descent: style.size * 0.3, ..scene_marks::ShapedText::default() }
    }
}

#[test]
fn a_date_column_is_as_wide_as_its_widest_date_in_digits_of_any_width() {
    let kit = Kit::new();
    let cx = Ctx::new(&kit.tokens, &kit.styles, &NarrowOnes, 0);
    let hour = |day: u8| (60_759_360..=i32::MAX).step_by(24).find(|&h| widget_core::date::clock(h).is_some_and(|d| d.day == day && d.month == 12)).unwrap();
    let mut t = TableBuilder::new(hour(31));
    let n = t.text("n", "Technology").id();
    let started = t.date("s", "Started").id();
    t.row("a").label(n, "Improved Engine").at(started, hour(31));
    t.row("b").label(n, "Advanced Armor Protection").at(started, hour(25));
    let m = t.build().unwrap().into_model();
    let l = TableFamily::layout(&m, None, &TableState::default(), body(1800.0, 300.0), &cx);
    let drawn = |k: &str| l.placed(&RowKey::from(k)).unwrap().all_marks().filter(|(tag, _)| usize::from(*tag) == started.index()).find_map(|(_, m)| if let Mark::Text { text, .. } = m { Some((glyphs(text), text.truncated)) } else { None });
    let (day, cut) = drawn("b").expect("the date is drawn");
    assert!(!cut && day.ends_with(&widget_core::date::format_day(hour(25))[2..]), "a date whose digits are wider than the sampled one's is not cut: {day}");
}

#[test]
fn dates_and_day_ends_are_judged_within_the_pane() {
    let kit = Kit::new();
    let base = 60_759_360;
    let mut t = TableBuilder::log(base + 10, None);
    let date = t.date("date", "Date").id();
    let n = t.text("n", "Event").id();
    let (a, b) = (t.pane("a", tv("A"), None), t.pane("b", tv("B"), None));
    t.row("e1").at(date, base).hour(base).label(n, "One").pane(a);
    t.row("e2").at(date, base + 1).hour(base + 1).label(n, "Two").pane(b);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 400.0));
    let row = |k: &str| d.layout.placed(&RowKey::from(k)).unwrap().cx.clone().unwrap();
    assert!(row("e1").new_day && row("e2").new_day, "pane two starts its own day");
    assert!(row("e1").rule && row("e2").rule, "each pane ends its own day");
}

#[test]
fn presentation_a_strong_figure_is_drawn_as_a_totals_is_and_a_tooltip_line_keeps_its_emphasis() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let s = t.figure("s", "Score", Format::Integer).id();
    t.row("plain").who(who, Who::named("Plain")).value(s, known(5));
    t.row("strong").who(who, Who::named("Strong")).figure(s, Figure::of(known(5)).strong()).tips(vec![
        TipLine::text("Side", tv("Allies")).divider(),
        TipLine::value("Ships", known(3), Format::Integer).indent().strong(),
    ]);
    t.row("total").who(who, Who::named("Total")).value(s, known(5)).total();
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 400.0));
    let drawn = |k: &str| marks_of(d.layout.placed(&RowKey::from(k)).unwrap(), s.index()).into_iter().cloned().collect::<Vec<_>>();
    assert_ne!(kit.cx().ty(scene_style::TypeRole::FigureStrong), kit.cx().ty(kit.cx().styles.table.figure_font), "this presentation case needs a total set unlike a plain figure");
    assert_eq!(drawn("strong"), drawn("total"), "a strong figure is drawn as a total's is");
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("strong"))).unwrap();
    let side = tip.rows.iter().find(|r| r.label == "Side").unwrap();
    let ships = tip.rows.iter().find(|r| r.label == "Ships").unwrap();
    assert!(side.divider && !side.indent && !side.strong);
    assert!(ships.indent && ships.strong && !ships.divider);
}

#[test]
fn reusing_placed_lines_from_a_disjoint_window_costs_linear_probes() {
    let kit = Kit::new();
    let m = big(400, 1, None);
    let d = draw(&kit, &m, None, &TableState::default(), body(800.0, 20_000.0));
    let n = d.layout.placed.len();
    assert!(n > 300, "{n}");
    let mut pool = crate::layout::Pool::new(d.layout.placed.clone());
    for i in 0..n {
        assert!(pool.take(0, &LineId::Row(RowKey::new(format!("Z{i}")))).is_none());
    }
    for p in d.layout.placed.iter().rev() {
        assert!(pool.take(p.pane, &p.id).is_some(), "{:?}", p.id);
    }
    assert!(pool.probes <= 4 * n, "{} probes for {n} lines", pool.probes);
    let mut pool = crate::layout::Pool::new(d.layout.placed.clone());
    for p in &d.layout.placed {
        assert!(pool.take(p.pane, &p.id).is_some());
    }
    assert_eq!(pool.probes, n, "a window that did not move is one probe a line");
}


#[test]
fn a_table_tooltip_follows_its_gliding_row() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mk = |x: i64, y: i64| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").id();
        let v = t.figure("v", "Value", Format::Integer).id();
        t.sort(v, Direction::Descending);
        t.row("x").who(who, Who::named("X")).value(v, known(x)).tip_note("Held since 1936");
        t.row("y").who(who, Who::named("Y")).value(v, known(y)).tip_note("Held since 1936");
        widget_core::model::Valid::new(t.build().unwrap().into_model()).unwrap()
    };
    let mut p = table_panel();
    p.set_model(mk(30, 10), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p.set_model(mk(10, 30), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock { dt: 1.0 / 60.0, fraction: 0.5, interval: 1.0, playing: true, reduced: false, reset: false });
    let l = p.layout().unwrap();
    let y = l.placed(&RowKey::from("y")).unwrap();
    let settled = l.rows_top + y.top - l.scroll;
    let posed = p.scene().transform(scene_marks::Key::of(("table", "line", &LineId::Row(RowKey::from("y"))))).unwrap().translate.y;
    assert!(posed > settled + 1.0, "Y is still gliding up into first place: settled {settled}, drawn {posed}");
    let at = Point::new(l.body.x0 + 4.0, posed + f32::midpoint(y.height, 0.0));
    let height = y.height;
    let body = l.body;
    p.pointer_move(&cx, at);
    assert_eq!(p.state().list.hover.as_ref().and_then(TableTarget::row), Some(&RowKey::from("y")), "the row drawn under the pointer is Y");
    let tip = p.tooltip().expect("Y's tooltip");
    assert_eq!(tip.anchor, Rect::new(body.x0, posed, body.x1, posed + height), "the tooltip points at Y's line where it is drawn");
}

#[test]
fn moving_within_a_visible_target_has_bounded_work_and_no_allocations() {
    let kit = Kit::new();
    let cx = kit.cx();
    let cost = |n: usize| {
        let mut p = table_panel();
        p.set_model(widget_core::model::Valid::new(big(n, 1, None)).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.key(&cx, Nav::End, Mods::default(), 0);
        p.pose(&cx, &Clock { reduced: true, ..Clock::still(0.0) });
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &Clock::still(0.0));
        let l = p.layout().unwrap();
        let last = l.placed.iter().filter(|x| !x.ghost).max_by_key(|x| x.line).unwrap();
        let key = last.key.clone();
        assert_eq!(key, RowKey::from(format!("C{:04}", n - 1).as_str()), "scrolled to the last row");
        let cell = last.cells().last().unwrap().rect;
        let y = l.rows_top + last.top - l.scroll + f32::midpoint(last.height, 0.0);
        let (a, b) = (Point::new(cell.x0 + 2.0, y), Point::new(cell.x0 + 4.0, y));
        p.pointer_move(&cx, a);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &Clock::still(0.0));
        let hovered = p.state().list.hover.clone();
        assert!(matches!(&hovered, Some(TableTarget::Cell(k, _)) if *k == key), "the last cell is hovered: {hovered:?}");
        crate::work::take(&crate::work::VISITS);
        counting::take();
        let intents = p.pointer_move(&cx, b);
        let allocations = counting::take();
        let visits = crate::work::take(&crate::work::VISITS);
        assert!(intents.is_empty());
        assert_eq!(p.state().list.hover, hovered, "the second move stays in the same cell");
        (allocations, visits)
    };
    let (small_allocations, small) = cost(15);
    let (allocations, visits) = cost(1500);
    assert_eq!((small_allocations, allocations), (0, 0), "a move within the hovered cell allocates nothing");
    assert_eq!(visits, small, "a move in a 1,500-row table examines no more than in a 15-row table");
    assert!(visits <= 12, "each of the six target checks of a move costs one pane: {visits}");
}

#[test]
fn secondary_click_opens_widget_settings_even_on_dated_rows() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(200);
    let who = t.who("who", "Place").id();
    t.row("dated").who(who, Who::named("Front A")).hour(144);
    t.row("undated").who(who, Who::named("Front B"));
    let model = widget_core::model::Valid::new(t.build().unwrap().into_model()).unwrap();
    let mut p = table_panel();
    p.set_model(model, None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let l = p.layout().unwrap();
    let dated = l.placed(&RowKey::from("dated")).unwrap();
    let undated = l.placed(&RowKey::from("undated")).unwrap();
    let dated_pt = Point::new(l.body.x0 + 8.0, l.rows_top + dated.top - l.scroll + f32::midpoint(dated.height, 0.0));
    let undated_pt = Point::new(l.body.x0 + 8.0, l.rows_top + undated.top - l.scroll + f32::midpoint(undated.height, 0.0));

    for point in [dated_pt, undated_pt] {
        let _ = p.pointer_move(&cx, point);
        let mut intents = p.press(&cx, point, Button::Secondary);
        intents.extend(p.release(&cx, point, Button::Secondary));
        assert_eq!(intents, [Intent::Control(widget_core::FrameControl::Menu)]);
    }
}

#[test]
fn name_column_reclaims_slack_from_short_text_and_date_columns_and_ellipsizes_overflow() {
    let kit = Kit::new();
    let long_name = "M1A2 Abrams System Enhancement Package Version Two";
    let mut t = TableBuilder::new(60_759_360);
    let design = t.text("design", "Design").grow().pinned().id();
    let state = t.text("state", "State").id();
    let date = t.date("date", "Date").id();
    t.row("r1").label(design, long_name).label(state, "Current").at(date, 60_759_360);
    let m = t.build().unwrap().into_model();

    let d = draw(&kit, &m, None, &TableState::default(), body(560.0, 200.0));
    let design_w = d.layout.fit.cols.iter().find(|c| c.column == design.index()).unwrap().width;
    let state_w = d.layout.fit.cols.iter().find(|c| c.column == state.index()).unwrap().width;
    let date_w = d.layout.fit.cols.iter().find(|c| c.column == date.index()).unwrap().width;
    assert!(state_w < kit.styles.table.text_min_width, "short text column should not hoard text_min_width: {state_w}");
    assert!(date_w < kit.styles.table.date_width, "short date column should yield slack: {date_w}");
    assert!(design_w > state_w + date_w, "name column should take spare width: design={design_w}, state={state_w}, date={date_w}");

    let tight = draw(&kit, &m, None, &TableState::default(), body(240.0, 200.0));
    let row = tight.layout.placed(&RowKey::from("r1")).unwrap();
    let cell_out = row.outs.iter().find(|o| o.column == design.index()).unwrap();
    let lines: Vec<String> = cell_out
        .marks
        .iter()
        .filter_map(|mk| match mk {
            crate::layout::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        })
        .collect();
    let drawn = lines.join(" ");
    assert_eq!(lines.len(), 2, "a narrow design cell gives its name a second line: {lines:?}");
    assert!(drawn.ends_with('\u{2026}') || drawn == long_name, "and ends the second with an ellipsis where it is cut: {drawn:?}");
    assert!(drawn.matches('\u{2026}').count() <= 1);
    assert!(long_name.starts_with(drawn.trim_end_matches('\u{2026}')), "drawn prefix matches start: {drawn:?}");
    let cell_node = tight
        .scene
        .semantics()
        .into_iter()
        .find(|n| n.role == Role::Cell && n.name == "Design")
        .expect("accessible Design cell");
    assert_eq!(cell_node.value.as_ref().map(|v| v.printed.as_str()), Some(long_name));
    let tip = crate::family::tooltip(&m, &tight.layout, &TableTarget::Row(RowKey::from("r1"))).unwrap();
    assert_eq!(tip.title, long_name, "the pinned name column titles its row's tooltip in full");

    let under = "Mechanized Equipment Of The Second Pattern";
    let mut t = TableBuilder::new(60_759_360);
    let equipment = t.who("equipment", "Equipment").grow().pinned().id();
    let count = t.text("count", "Count").id();
    let mut named = crate::model::Who::named("CHEAP F");
    named.sub = Some(widget_core::TextValue::from_option(Some(under), widget_core::Reason::new("No sub.").unwrap()));
    t.row("r1").who(equipment, named).label(count, "1");
    let m = t.build().unwrap().into_model();
    let laid = draw(&kit, &m, None, &TableState::default(), body(900.0, 200.0));
    let cx = widget_core::Ctx::new(&kit.tokens, &kit.styles, &kit.text, 0);
    let under_w = cx.text.width(under, &cx.ty(kit.styles.table.sub_font));
    assert!(laid.layout.fit.natural >= under_w + kit.styles.table.media_art_w.min(kit.styles.table.flag_w), "a name's second line counts toward the table's natural width: {} < {under_w}", laid.layout.fit.natural);
}

#[test]
fn a_country_too_long_for_its_cell_shows_its_flag_alone_and_keeps_its_full_accessible_name() {
    let kit = Kit::new();
    let long = "Democratic Republic of the Very Long Federation Name";
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let score = t.figure("score", "Score", Format::Integer).keep().id();
    let extra = t.figure("extra", "Extra", Format::Integer).keep().id();
    t.row("ITA").who(who, Who::named("Italy").art(Art::new("flag:ITA", "ITA"))).value(score, known(10)).value(extra, known(1)).country("ITA");
    t.row("DRC").who(who, Who::named(long).art(Art::new("flag:DRC", "DRC"))).value(score, known(20)).value(extra, known(2)).country("DRC");
    t.row("gun").who(who, Who::named("Infantry Equipment").art(Art::new("icon:gun", "Infantry Equipment"))).value(score, known(5)).value(extra, known(3)).country("ITA");
    let m = t.build().unwrap().into_model();

    let d = draw(&kit, &m, None, &TableState::default(), body(240.0, 200.0));
    let drawn_of = |key: &str| -> Option<String> {
        let row = d.layout.placed(&RowKey::from(key)).unwrap();
        let out = row.outs.iter().find(|o| o.column == who.index()).unwrap();
        let mut lines: Vec<(f32, String)> = out.marks.iter().filter_map(|mk| match mk {
            crate::layout::Mark::Text { origin, text, .. } => Some((origin.y, text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect())),
            _ => None,
        }).collect();
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        (!lines.is_empty()).then(|| lines.into_iter().map(|(_, line)| line).collect::<Vec<_>>().join(" "))
    };
    assert_eq!(drawn_of("ITA").as_deref(), Some("Italy"), "a country whose name fits keeps it whole");
    assert!(drawn_of("DRC").is_none_or(|t| t != "DRC" && widget_core::testing::beside_flag(&t, long)), "one too long is cut after a word that tells it apart, read over the lines its row has, or shows its flag alone, never a tag: {:?}", drawn_of("DRC"));
    assert!(drawn_of("gun").is_some_and(|g| g.starts_with("Infan") && g != "ITA"), "a row that belongs to a country but names something else keeps its own label, shortened: {:?}", drawn_of("gun"));
    let row_node = d.scene.semantics().into_iter().find(|n| n.role == Role::Row && n.name == long).expect("full country name is accessible row name");
    assert_eq!(row_node.name, long);
    let tip = crate::family::tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("DRC"))).unwrap();
    assert_eq!(tip.title, long);
    for w in [120.0, 140.0, 160.0, 180.0, 200.0] {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 200.0));
        let col = d.layout.fit.cols.iter().find(|c| c.column == who.index()).unwrap();
        let drawn = |key: &str| d.layout.placed(&RowKey::from(key)).unwrap().outs.iter().find(|o| o.column == who.index()).unwrap().marks.iter().any(|mk| matches!(mk, crate::layout::Mark::Text { .. }));
        if !col.names {
            assert!(!drawn("ITA") && !drawn("DRC"), "at {w} px a column where no name fits whole shows every flag alone");
            assert!(d.scene.semantics().into_iter().any(|n| n.role == Role::Row && n.name == "Italy"), "and each flag still names its country to a screen reader");
            assert_eq!(crate::family::tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("ITA"))).unwrap().title, "Italy", "and on hover");
        }
    }
    let wide = draw(&kit, &m, None, &TableState::default(), body(900.0, 200.0));
    let named = |key: &str| wide.layout.placed(&RowKey::from(key)).unwrap().outs.iter().find(|o| o.column == who.index()).unwrap().marks.iter().any(|mk| matches!(mk, crate::layout::Mark::Text { .. }));
    assert!(named("ITA") && named("DRC"), "a column with room for every name shows them all");
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let score = t.figure("score", "Score", Format::Integer).keep().id();
    t.row("GDW").who(who, Who::named("Grand Duchy of the Western Marches").art(Art::new("flag:GDW", "GDW"))).value(score, known(10)).country("GDW");
    t.row("DRC").who(who, Who::named(long).art(Art::new("flag:DRC", "DRC"))).value(score, known(20)).country("DRC");
    let countries = t.build().unwrap().into_model();
    for (cx, w, why) in [(kit.cx(), 120.0, "too narrow for any name"), (kit.cx().naming(false), 900.0, "with country names off")] {
        let l = TableFamily::layout(&countries, None, &TableState::default(), body(w, 200.0), &cx);
        let col = l.fit.cols.iter().find(|c| c.column == who.index()).unwrap();
        assert!(!col.names && col.width <= crate::fit::flags_alone(&countries, who.index(), None, 0.0, &cx) + 0.5, "{why}, a country column of flags alone keeps no empty room for names: {}", col.width);
    }
}

#[test]
fn a_country_column_takes_back_the_room_hidden_columns_leave_before_its_names_give_way_to_flags() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let figures: Vec<_> = (0..6).map(|k| t.figure(&format!("f{k}"), &format!("Counter-Intelligence {k}"), Format::Number(NumberFormat::new(2))).id()).collect();
    t.sort(figures[0], Direction::Descending);
    for (tag, name) in [("GER", "German Reich"), ("SPR", "Nationalist Spain"), ("ITA", "Italy")] {
        let mut r = t.row(tag).who(who, Who::named(name).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag))).country(tag);
        for (k, f) in figures.iter().enumerate() {
            r = r.value(*f, known(674 - k as i64));
        }
    }
    let m = t.build().unwrap().into_model();
    for w in [340.0, 420.0, 520.0] {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 220.0)).layout;
        let col = l.fit.cols.iter().find(|c| c.column == who.index()).unwrap();
        assert!(!l.fit.hidden.is_empty(), "at {w} px some figures hide");
        assert!(col.names, "at {w} px the room the hidden columns left gives the countries their whole names, rather than flags beside empty room: {:?}", l.fit.cols.iter().map(|c| (c.column, c.width)).collect::<Vec<_>>());
    }
}

struct FamilyMeasure {
    inner: MonoMeasure,
    seen: std::cell::RefCell<std::collections::BTreeSet<String>>,
}

impl scene_marks::TextMeasure for FamilyMeasure {
    fn shape(&self, text: &str, style: &scene_style::TypeStyle, max_width: Option<f32>) -> scene_marks::ShapedText {
        self.seen.borrow_mut().insert(format!("{:?}", style.family));
        self.inner.shape(text, style, max_width)
    }
}

#[test]
fn a_table_measures_and_draws_every_string_in_the_tables_family() {
    let kit = Kit::new();
    let text = FamilyMeasure { inner: MonoMeasure { em: 0.55 }, seen: Default::default() };
    let cx = Ctx::new(&kit.tokens, &kit.styles, &text, 0);
    let model = scoreboard(10, &[("GER", "German Reich", known(293), known(120)), ("FRA", "France", known(12), Value::NotApplicable(reason("No army")))]);
    let state = TableState::default();
    let layout = TableFamily::layout(&model, None, &state, body(480.0, 240.0), &cx);
    let mut out = Out::new();
    TableFamily::marks(&model, &layout, &state, &cx, &mut out);
    let seen: Vec<String> = text.seen.borrow().iter().cloned().collect();
    assert_eq!(seen, ["Tables"], "the table's names, figures, heads and notes all ask for the tables font");
    assert_eq!(cx.ty(scene_style::TypeRole::Body).family, scene_style::TypeFamily::Interface, "outside the table the context keeps its own family");
}

#[test]
fn a_feed_scrolled_down_holds_still_when_newer_rows_arrive_and_offers_them_on_a_pill() {
    let kit = Kit::new();
    let feed = |newest: i32| {
        let mut t = TableBuilder::log(newest, None);
        let name = t.text("n", "Event").id();
        for hour in 0..=newest {
            t.row(&format!("e{hour}")).label(name, &format!("Event {hour}")).hour(hour);
        }
        t.build().unwrap().into_model()
    };
    let before = feed(40);
    let mut state = TableState::default();
    state.list.scroll = widget_core::Scroll::new(200.0);
    let unaligned = draw(&kit, &before, None, &state, body(600.0, 300.0)).layout;
    let state = TableFamily::settle(&before, &unaligned, &state);
    let first = draw(&kit, &before, None, &state, body(600.0, 300.0)).layout;
    assert!(first.fresh.is_none(), "nothing new yet");
    let settled = TableFamily::settle(&before, &first, &state);
    let top = |l: &TableLayout, key: &str| l.placed(&RowKey::from(key)).map(|p| p.top - l.scroll);
    let anchor = settled.anchor.as_ref().expect("a scrolled feed remembers the row at its top").key.clone();
    let after = feed(42);
    let second = draw(&kit, &after, None, &settled, body(600.0, 300.0)).layout;
    assert_eq!(top(&second, anchor.as_str()), top(&first, anchor.as_str()), "the rows on screen hold still");
    assert!(second.scroll > first.scroll && top(&first, anchor.as_str()).is_some(), "the list grew above the view");
    assert!(second.fresh.is_some(), "a New Events pill offers the newer rows");
    let cx = kit.cx();
    let mut p = table_panel();
    p.set_model(widget_core::model::Valid::new(before).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.wheel(&cx, Point::new(100.0, 200.0), Point::new(0.0, 200.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(widget_core::model::Valid::new(after.clone()).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let (pill, ..) = p.layout().unwrap().fresh.clone().expect("the panel offers the pill too");
    let spoken = p.semantics().into_iter().find(|n| n.name == crate::layout::FRESH).expect("the pill is named");
    assert_eq!(spoken.bounds, pill, "the pill is drawn where its layout puts it, not moved with a row");
    assert!(matches!(p.pick(pill.centre()).map(|h| h.target), Some(widget_core::Target::Body(TableTarget::Fresh))), "and a press there reaches it");
    let mut back = TableFamily::settle(&after, &second, &settled);
    back.list.scroll = widget_core::Scroll::new(0.0);
    let at_top = draw(&kit, &after, None, &back, body(600.0, 300.0)).layout;
    assert!(at_top.fresh.is_none(), "at the top there is nothing to offer");
}

#[test]
fn a_categorys_dot_is_its_slots_colour_and_no_two_rows_show_colours_alike() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let item = t.who("item", "Spent On").id();
    let spent = t.figure("spent", "Spent", Format::Integer).id();
    let rows = [("daily", 7, 1_600), ("decisions", 2, 800), ("advisors", 1, 550), ("laws", 0, 450), ("upkeep", 8, 260), ("ideas", 0, 100)];
    for (key, slot, amount) in rows {
        t.row(key).who(item, Who::named(key).paint(Paint::Series(slot))).value(spent, known(amount));
    }
    let m = t.build().unwrap();
    let d = draw(&kit, &m, None, &TableState::default(), body(640.0, 400.0));
    let dot = |key: &str| {
        let p = d.layout.placed(&RowKey::from(key)).unwrap();
        marks_of(p, item.index()).into_iter().find_map(|k| if let Mark::Fill { colour, .. } = k { Some(*colour) } else { None }).expect("a dot")
    };
    let slot = |s: usize| scene_marks::Color::from(kit.tokens.series.slot(s).unwrap());
    assert_eq!(dot("daily"), slot(7), "slot 7 is slot 7's colour, as the breakdown of the same data draws it");
    assert_eq!((dot("decisions"), dot("ideas")), (slot(2), slot(0)));
    let drawn: Vec<usize> = rows.iter().map(|(k, ..)| (0..kit.tokens.series.len()).find(|&s| slot(s) == dot(k)).expect("a ramp colour")).collect();
    for (n, &a) in drawn.iter().enumerate() {
        assert!(drawn[n + 1..].iter().all(|&b| kit.tokens.series.apart(a, b)), "two rows of one table show colours alike: {drawn:?}");
    }
}


#[test]
fn a_pictures_column_gives_way_before_a_sorted_heading_is_clipped() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let art = t.icons("art", "Artwork").pinned().unsortable().fixed().id();
    let item = t.who("item", "Spent On").pinned().id();
    let spent = t.figure("spent", "Spent", Format::Integer).unit("PP").bars().id();
    let share = t.figure_as("share", "Share", Format::Share, Kind::Share).id();
    t.sort(spent, Direction::Descending);
    let icon = |n: &str| vec![crate::model::Icon { art: Art::new(format!("icon:{n}"), n), name: Text::new(n).unwrap(), count: None }];
    for (k, n, v, parent) in [("daily", "Daily Costs", 1618, None), ("dec", "Decisions", 800, None), ("d1", "Eliminate the Opposition", 300, Some("dec"))] {
        let r = t.row(k).icons(art, icon(n)).who(item, Who::named(n).paint(Paint::Series(1))).value(spent, known(v)).value(share, Value::known(Fixed::new(3900, 4).unwrap()));
        if let Some(p) = parent {
            r.parent(p);
        }
    }
    let m = t.build().unwrap().into_model();
    for w in [280.0, 240.0, 220.0] {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout;
        assert_eq!(l.max_scroll_x, 0.0, "at {w} px the table scrolls while its pictures could give way");
        let head = l.heads.iter().find(|h| h.column == spent.index()).unwrap();
        assert_eq!(glyphs(&head.text), "Spent", "at {w} px the sorted heading is cut");
        assert!(l.fit.cols.iter().any(|c| c.column == item.index()), "at {w} px the names are kept");
    }
}

#[test]
fn a_unit_shows_in_its_head_or_in_the_row_card_at_every_width() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let name = t.who("template", "Template").pinned().id();
    let days = t.figure("training", "Training Time", Format::Integer).unit("Days").id();
    for (k, n, d) in [("a", "Infantry Division", 120), ("b", "Brigada de Infanter\u{ed}a Motorizada", 180)] {
        t.row(k).who(name, Who::named(n)).value(days, known(d));
    }
    let m = t.build().unwrap().into_model();
    let mut dropped = false;
    for w in (120..=600).step_by(20).map(|w| w as f32) {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout;
        let Some(head) = l.heads.iter().find(|h| h.column == days.index()) else { continue };
        if glyphs(&head.text).contains("Days") {
            continue;
        }
        dropped = true;
        let card = tooltip(&m, &l, &TableTarget::Row(RowKey::from("a"))).expect("a row card");
        assert!(card.rows.iter().any(|r| matches!(&r.value, TipValue::Figure(f) if f == "120 Days")), "at {w} px the head drops its unit, so the row's card gives it: {:?}", card.rows);
    }
    assert!(dropped, "somewhere the head is too narrow for its unit");
}

#[test]
fn a_picture_in_a_name_cell_gives_way_before_a_sorted_heading_is_clipped_and_a_flag_never_does() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let item = t.who("item", "Equipment").pinned().width(crate::model::Width::Cut).id();
    let lines = t.figure_as("lines", "Factories", Format::Integer, Kind::OutOf).id();
    let made = t.figure("made", "Produced", Format::Integer).unit("Units").priority(1).id();
    t.sort(lines, Direction::Descending).media_rows();
    for (k, n, sub, of) in [("a", "Brennwagen Mk 4", "Basic Heavy Tank", 53), ("b", "Feldkanone Model 1", "Support Equipment", 12), ("c", "Sturmgewehr Type 2", "Infantry Equipment", 30)] {
        t.row(k).who(item, Who::named(n).sub(TextValue::Known(Text::new(sub).unwrap())).art(Art::new(format!("equipment/1/{k}"), k))).figure(lines, crate::model::Figure { of: Some(known(of)), ..crate::model::Figure::of(known(of - 8)) }).value(made, known(400));
    }
    let m = t.build().unwrap().into_model();
    let mut folded = false;
    for w in (180..=320).step_by(10).map(|w| w as f32) {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 300.0));
        let l = &d.layout;
        let head = l.heads.iter().find(|h| h.column == lines.index()).unwrap();
        let col = l.fit.cols.iter().find(|c| c.column == item.index()).unwrap();
        if l.max_scroll_x > 0.0 || glyphs(&head.text) != "Factories" {
            assert!(!col.pictures, "at {w} px the sorted heading is cut while the pictures beside the names could give way");
            continue;
        }
        let arts = l.placed(&RowKey::from("a")).unwrap().all_marks().filter(|(_, m)| matches!(m, Mark::Art { .. })).count();
        assert_eq!(arts, usize::from(col.pictures), "at {w} px the row draws its picture exactly when the column keeps them");
        folded |= !col.pictures;
    }
    assert!(folded, "somewhere between 180 and 320 px the pictures give way and the heading stays whole");
    let card = |w: f32| {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 300.0));
        let cut = d.layout.placed(&RowKey::from("b")).unwrap().outs.iter().any(|o| o.column == item.index() && o.partial);
        (cut, tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("b"))).and_then(|tip| tip.sub))
    };
    assert_eq!(card(180.0), (true, Some("Support Equipment".to_owned())), "a second line the row cuts reads whole on its card");
    assert_eq!(card(700.0), (false, None), "and one the row shows whole is not repeated");
    let mut t = TableBuilder::new(1);
    let giver = t.who("giver", "Giver").pinned().id();
    let sent = t.figure("sent", "Lend-Lease Sent", Format::Integer).id();
    t.sort(sent, Direction::Descending);
    for (k, n) in [("ARA", "Littoral Harbour Council of Vessin"), ("MAR", "Duchy of Marrowfen")] {
        t.row(k).who(giver, Who::named(n).art(Art::new(format!("{}{k}", widget_core::art::FLAG_PREFIX), k))).value(sent, known(24_000));
    }
    let flags = t.build().unwrap().into_model();
    for w in [160.0, 200.0, 240.0, 300.0] {
        let l = draw(&kit, &flags, None, &TableState::default(), body(w, 300.0)).layout;
        assert!(l.fit.cols.iter().all(|c| c.pictures), "at {w} px a column of flags keeps them");
    }
    let mut t = TableBuilder::new(1);
    let item = t.who("item", "Equipment").pinned().id();
    let made = t.figure("made", "Produced", Format::Integer).priority(3).id();
    let left = t.figure_as("balance", "Balance", Format::Integer, Kind::TwoWay).unit("Units").priority(1).keep().id();
    t.sort(item, Direction::Ascending);
    for (k, n, v) in [("a", "Close Air Support", 3), ("b", "Convoy", 678), ("c", "Motorized Equipment", -12)] {
        t.row(k).who(item, Who::named(n).art(Art::new(format!("equipment/1/{k}"), k))).value(made, known(4)).value(left, known(v));
    }
    let sorted_by_name = t.build().unwrap().into_model();
    for w in (200..=320).step_by(10).map(|w| w as f32) {
        let l = draw(&kit, &sorted_by_name, None, &TableState::default(), body(w, 300.0)).layout;
        let head = l.heads.iter().find(|h| h.column == item.index()).unwrap();
        assert_eq!(glyphs(&head.text), "Equipment", "at {w} px folding the pictures took the sorted name column below its own heading");
    }
}

#[test]
fn a_log_keeps_what_each_row_is_beside_its_date() {
    let kit = Kit::new();
    let mut t = TableBuilder::log(1000, Some(64));
    let date = t.date("date", "Date").id();
    let battle = t.who("battle", "Battle").id();
    let province = t.text("province", "Province").id();
    let lost = t.figure("lost", "Losses", Format::Integer).id();
    for (k, at, name) in [("a", 900, "17th Battle of Cataluña"), ("b", 880, "16th Battle of Cataluña")] {
        t.row(k).at(date, at).who(battle, Who::named(name)).label(province, "Lleida").value(lost, known(1200));
    }
    let m = t.build().unwrap().into_model();
    for w in [400.0, 300.0, 240.0, 200.0] {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout;
        assert!(l.fit.cols.iter().any(|c| c.column == battle.index()), "at {w} px the log shows its dates without what happened: {:?}", l.fit.cols.iter().map(|c| c.column).collect::<Vec<_>>());
    }
    let mut t = TableBuilder::log(1000, Some(64));
    let date = t.date("date", "Date").id();
    let unit = t.who("unit", "Division").id();
    let place = t.text("place", "Place").id();
    for (k, at, name) in [("a", 900, "60ya 'Vessinskaya' Gornostrelkovaya Diviziya"), ("b", 880, "Marrowfen Lancers")] {
        t.row(k).at(date, at).who(unit, Who::named(name)).label(place, "Vessin");
    }
    let m = t.build().unwrap().into_model();
    for w in (240..=300).step_by(10).map(|w| w as f32) {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout;
        assert_eq!(l.max_scroll_x, 0.0, "at {w} px the log scrolls sideways while its names can still shorten to their first word");
    }
}

#[test]
fn a_name_cut_for_room_drops_its_note_first() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let division = t.who("division", "Division").pinned().id();
    let medals = t.figure("medals", "Medals", Format::Integer).id();
    t.sort(medals, Direction::Descending);
    t.row("a").who(division, Who::named("6. Kavallerie-Division").note(".REAL")).value(medals, known(2));
    t.row("b").who(division, Who::named("Vessin").note("No ships waiting")).value(medals, known(1));
    let m = t.build().unwrap().into_model();
    for w in [420.0, 260.0, 200.0, 160.0, 150.0, 140.0, 130.0] {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 200.0)).layout;
        let noted = texts(l.placed(&RowKey::from("b")).unwrap());
        assert!(noted.iter().all(|t| !t.contains("No") || t.ends_with("No ships waiting")), "at {w} px a note is cut instead of drawn whole or left out: {noted:?}");
        let drawn = texts(l.placed(&RowKey::from("a")).unwrap());
        let name = drawn.iter().find(|t| t.starts_with('6'));
        if name.is_some_and(|n| n.ends_with('\u{2026}')) {
            assert!(!drawn.iter().any(|t| t.contains("REAL")), "at {w} px the name is cut but its note is drawn: {drawn:?}");
        }
    }
}

#[test]
fn a_pair_of_countries_in_a_led_column_reads_as_one_line_with_both_flags() {
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut t = TableBuilder::new(1);
    let ship = t.text("ship", "Ship").id();
    let pair = t.flags("pair", "Sunk By \u{2192} Owner").led().id();
    let crowd = t.flags("crowd", "Countries").id();
    t.row("s").label(ship, "RSmg Serpente").flags(pair, vec![Who::named("United Kingdom").art(flag("ENG")), Who::named("Greater Italy").art(flag("ITA"))]).flags(crowd, vec![Who::named("United Kingdom").art(flag("ENG")), Who::named("Greater Italy").art(flag("ITA"))]);
    let m = t.build().unwrap().into_model();
    let row = crate::family::pair_row(&crate::facts::compose(&m, 0, pair.index(), None), m.look(pair.index()).led).expect("a two-country cell in a column its first flag leads is a pair");
    assert_eq!(row.value.printed().0, "United Kingdom \u{2192} Greater Italy");
    assert!(row.label.is_empty(), "the pair is its own line, with no label to push it onto a second one: {:?}", row.label);
    assert_eq!((row.art.map(|a| a.short.to_string()), row.pair_art.map(|a| a.short.to_string())), (Some("ENG".to_owned()), Some("ITA".to_owned())), "with each country's flag");
    assert!(crate::family::pair_row(&crate::facts::compose(&m, 0, crowd.index(), None), m.look(crowd.index()).led).is_none(), "a list in a plain flags column stays a list, whatever its head says");

    let mut t = TableBuilder::new(1);
    let giver = t.who("giver", "Giver").id();
    let receiver = t.who("receiver", "Receiver").keep().id();
    let delivered = t.figure("delivered", "Delivered", Format::Integer).id();
    t.row("l").who(giver, Who::named("United States").art(flag("USA"))).who(receiver, Who::named("United Kingdom").art(flag("ENG"))).value(delivered, known(22_227_332));
    let m = t.build().unwrap().into_model();
    let d = draw(&Kit::new(), &m, None, &TableState::default(), body(900.0, 300.0));
    let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("l"))).unwrap();
    assert_eq!(tip.title, "United States \u{2192} United Kingdom", "a country beside its partner country is one pair in the heading");
    assert_eq!((tip.art.as_ref().map(|a| a.short.to_string()), tip.pair_art.as_ref().map(|a| a.short.to_string())), (Some("USA".to_owned()), Some("ENG".to_owned())));
    assert!(!tip.title_seen && tip.lines().iter().all(|r| r.label != "Receiver"), "and the partner is not said again below it: {:?}", tip.lines());
}

#[test]
fn every_feed_row_leads_with_its_own_date_in_one_column() {
    let kit = Kit::new();
    let cx = kit.cx();
    let st = &kit.styles.table;
    let hour = 60_759_360;
    let earlier = hour - 24 * 400;
    let mut t = TableBuilder::log(hour, None);
    t.feed(widget_models::table::Feed::Day);
    let title = t.who(widget_models::table::feed::TITLE, "Event").id();
    t.row("a").hour(hour).who(title, Who::named("Fall Gelb"));
    t.row("b").hour(hour).who(title, Who::named("Weserubung"));
    t.row("c").hour(earlier).who(title, Who::named("Anschluss"));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let lead = |key: &str| {
        let p = d.layout.placed(&RowKey::from(key)).unwrap();
        let first = p.all_marks().filter_map(|(_, m)| if let Mark::Text { origin, text, ink } = m { Some((glyphs(text), origin.x, *ink)) } else { None }).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
        (first, p.height)
    };
    let ((a, ah), (b, bh), (c, ch)) = (lead("a"), lead("b"), lead("c"));
    assert_eq!((a.0.as_str(), b.0.as_str(), c.0.as_str()), (widget_core::date::format_day(hour).as_str(), widget_core::date::format_day(hour).as_str(), widget_core::date::format_day(earlier).as_str()), "every row prints its own whole date, the year included, not only a day's first row");
    assert!((a.1 - b.1).abs() < 0.5 && (a.1 - c.1).abs() < 0.5, "the dates share one left edge, as a Date column does");
    assert!((ah - bh).abs() < 0.5 && (ah - ch).abs() < 0.5, "no row carries a year heading or a day gap above it: {ah} {bh} {ch}");
    let (loud, quiet) = (cx.ink(st.secondary_ink), cx.ink(st.tertiary_ink));
    let mut same_day = [a.2, b.2];
    same_day.sort_by_key(|c| c.0);
    let mut want = [loud, quiet];
    want.sort_by_key(|c| c.0);
    assert_eq!(same_day, want, "of two rows on one day, the first prints its date and the one under it repeats it quieter, as in a log's Date column");
    assert_eq!(c.2, loud, "a new day reads at full date ink");
}

#[test]
fn a_feed_card_leaves_out_the_title_answer_and_hour_its_row_draws_whole() {
    let kit = Kit::new();
    let hour = 60_759_360;
    let mut t = TableBuilder::log(hour, None);
    t.feed(widget_models::table::Feed::Day);
    let title = t.who(widget_models::table::feed::TITLE, "Event").id();
    let actor = t.who(widget_models::table::feed::ACTOR, "Country").id();
    let chosen = t.text(widget_models::table::feed::CHOSEN, "Chosen").id();
    t.row("strike").hour(hour).who(title, Who::named("The Fleet Council Calls for a Southern Push")).who(actor, Who::named("Imperial Japan")).label(chosen, "Ready the fleet without any delay now!");
    let m = t.build().unwrap().into_model();
    let wide = draw(&kit, &m, None, &TableState::default(), body(1100.0, 300.0));
    let tip = tooltip(&m, &wide.layout, &TableTarget::Row(RowKey::from("strike"))).unwrap();
    assert!(tip.title_seen, "the row shows the event's title whole");
    assert!(tip.lines().iter().all(|row| row.label != "Chosen"), "nor repeats the answer the row shows whole: {:?}", tip.lines());
    assert_eq!(tip.heading().2, None, "nor the hour the row prints beside it");
    assert_eq!(tip.heading().1.as_deref(), Some("Imperial Japan"), "while the actor the row shows only as a flag is named");
    let narrow = draw(&kit, &m, None, &TableState::default(), body(330.0, 300.0));
    let tip = tooltip(&m, &narrow.layout, &TableTarget::Row(RowKey::from("strike"))).unwrap();
    assert!(tip.lines().iter().any(|row| row.label == "Chosen"), "a row too narrow for the answer leaves it to the card: {:?}", tip.lines());
}

#[test]
fn a_feed_flag_stands_without_its_country_name_so_a_failed_one_carries_its_tag() {
    let kit = Kit::new();
    let failed = |tag: &str| Who::named(tag).art(Art::missing(tag, widget_core::flag::NOT_RECORDED));
    let hour = 60_759_360;
    for look in [widget_models::table::Feed::Day, widget_models::table::Feed::Cards] {
        let mut t = TableBuilder::log(hour, None);
        t.feed(look);
        let title = t.who(widget_models::table::feed::TITLE, "Event").id();
        let actor = t.who(widget_models::table::feed::ACTOR, "Country").id();
        t.text(widget_models::table::feed::CHOSEN, "Chosen").absent_as(Value::NotApplicable(reason("No option for a war")));
        let targets = t.flags(widget_models::table::feed::TARGETS, "Countries").id();
        let kind = t.text(widget_models::table::feed::KIND, "Kind").id();
        let missing = "The country in this title is unknown";
        let name = TextValue::Partial { text: Text::new("War Declared").unwrap(), reason: reason(missing), bound: Bound::Partial };
        t.row("war").hour(hour).who(title, Who::new(name)).who(actor, failed("GER")).flags(targets, vec![failed("POL")]).label(kind, "War Declared");
        let m = t.build().unwrap().into_model();
        let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
        assert!(TableFamily::in_view(&m, &TableState::default(), &d.layout).is_none_or(|foot| foot.scope.as_ref().is_none_or(|s| !s.text().contains("Not Recorded"))), "a partial title is local to one event");
        let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("war"))).unwrap();
        assert_eq!(tip.hour, Some(hour));
        assert!(tip.rows.iter().all(|row| row.value != TipValue::Text(missing.to_owned())), "the hover never says why the title is partial");
        assert!(tip.rows.iter().all(|row| row.label != "Chosen"), "events without a choice have no response");
        let flags: Vec<bool> = d.layout.placed.iter().flat_map(|p| &p.marks).filter_map(|(_, mk)| if let crate::layout::Mark::Art { art, alone, .. } = mk { (art.short.as_ref() != "War Declared").then_some(*alone) } else { None }).collect();
        assert!(!flags.is_empty() && flags.iter().all(|a| *a), "{look:?}: a feed's flags stand without their country's name, so each failed one carries its tag: {flags:?}");
        let mut panel = table_panel();
        panel.set_model(widget_core::model::Valid::new(m).unwrap(), None);
        panel.rebuild(&kit.cx(), Fades::NONE);
        let event = panel.semantics().into_iter().find(|node| node.role == Role::Row).unwrap();
        let hit = panel.pick(event.bounds.centre()).map(|hit| hit.target);
        assert_eq!(hit, Some(widget_core::Target::Body(TableTarget::Row(RowKey::from("war")))), "{look:?}: the accessible row targets its event");
    }
    let mut t = TableBuilder::log(hour, None);
    t.feed(widget_models::table::Feed::Day);
    let title = t.who(widget_models::table::feed::TITLE, "Event").id();
    let actor = t.who(widget_models::table::feed::ACTOR, "Country").id();
    let targets = t.flags(widget_models::table::feed::TARGETS, "Countries").id();
    let kind = t.text(widget_models::table::feed::KIND, "Kind").id();
    t.row("peace").hour(hour).who(title, Who::named("Peace: Tannu Tuva And 12 Countries")).who(actor, failed("TAN")).flags(targets, (0..12).map(|k| failed(&format!("C{k:02}"))).collect()).label(kind, "War Declared");
    let m = t.build().unwrap().into_model();
    let arts = |w: f32| draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout.placed.iter().flat_map(|p| &p.marks).filter(|(_, mk)| matches!(mk, crate::layout::Mark::Art { .. })).count();
    assert_eq!(arts(1800.0), 13, "a wide feed draws every country a peace names while the row has the room, rather than folding them to +N");
    assert!(arts(560.0) < 13, "a narrower one folds the rest into +N");
}


#[test]
fn a_name_column_is_as_wide_as_its_widest_name_however_many_rows_repeat_a_longer_spelling() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let building = t.who("building", "Building").id();
    let count = t.figure("count", "Count", Format::Integer).id();
    let art = Art::new("sprite:0/GFX_zq_strip", "zq");
    for i in 0..200 {
        t.row(&format!("f{i}")).who(building, Who::named("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}").art(art.clone())).value(count, known(i));
    }
    t.row("n").who(building, Who::named("Zeqq Dockyard").art(art)).value(count, known(1));
    let m = t.build().unwrap().into_model();
    let st = &kit.styles.table;
    let l = draw(&kit, &m, None, &TableState::default(), body(1400.0, 300.0)).layout;
    let col = l.fit.cols.iter().find(|x| x.column == building.index()).unwrap();
    let name = cx.ty(st.name_font);
    let widest = cx.text.width("Zeqq Dockyard", &name).max(cx.text.width("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}", &name)) + st.flag_w + st.flag_gap;
    assert!(col.width - col.lead - col.trail + 0.5 >= widest + st.cell_pad_x + st.cell_pad_x, "the column is {} wide for {widest} of name: each distinct name is measured once, so two hundred repeats of one spelling cannot crowd out another", col.width);
}

#[test]
fn a_sparse_table_sizes_its_columns_to_their_content_and_leaves_the_spare_room_after_them() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut t = TableBuilder::new(1);
    let stretch = t.text("stretch", "Stretch").id();
    let recorded = t.figure("recorded", "Recorded", Format::Integer).id();
    let playing = t.figure("playing", "Playing", Format::Integer).id();
    t.row("a").label(stretch, "16 Oct 1940 \u{b7} 06:00").value(recorded, known(912)).value(playing, known(826));
    let m = t.build().unwrap().into_model();
    let st = &kit.styles.table;
    for w in [900.0, 1400.0] {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 300.0)).layout;
        let col = |c: usize| l.fit.cols.iter().find(|x| x.column == c).unwrap();
        let name = col(stretch.index());
        let words = cx.text.width("16 Oct 1940 \u{b7} 06:00", &cx.ty(st.name_font)).max(cx.text.width("Stretch", &cx.ty(st.head_font)));
        assert!(name.width - name.lead - name.trail <= (words + st.cell_pad_x + st.cell_pad_x).ceil() + 1.0, "at {w} px the stretch column is {} wide for {words} of words, so its figures sit far from it", name.width);
        let last = col(playing.index());
        assert!(last.x + last.width < w - 100.0, "at {w} px the spare room sits after the figures, not between them and the name: the group ends at {}", last.x + last.width);
    }
    let mut t = TableBuilder::new(1);
    let name = t.text("name", "Name").id();
    let factories = t.figure("factories", "Factories", Format::Integer).bars().id();
    t.sort(factories, Direction::Descending);
    t.row("a").label(name, "Vessin").value(factories, known(912));
    t.row("b").label(name, "Korrland").value(factories, known(300));
    let barred = t.build().unwrap().into_model();
    let expanded = TableState { choices: std::sync::Arc::new(Choices { opened: true, ..Choices::default() }), ..TableState::default() };
    let l = draw(&kit, &barred, None, &expanded, body(1400.0, 300.0)).layout;
    let col = |c: usize| l.fit.cols.iter().find(|x| x.column == c).unwrap();
    let bar = col(factories.index());
    assert!(bar.x + bar.width > 1400.0 - 2.0 && bar.reach.is_infinite(), "expanded, the spare room goes to the bar column, whose bar may take all of it, so the bars read big beside their names: ends at {}", bar.x + bar.width);
    let row = l.placed(&RowKey::from("a")).unwrap();
    let marks = marks_of(row, factories.index());
    let (bar, figure) = (marks.iter().find_map(|m| if let Mark::Fill { rect, is_bar: true, .. } = m { Some(rect.from) } else { None }).expect("a bar"), marks.iter().find_map(|m| if let Mark::Text { origin, .. } = m { Some(origin.x) } else { None }).expect("a figure"));
    let name = col(name.index());
    assert!(bar.x0 < name.x + name.width + kit.styles.table.cell_pad_x + kit.styles.table.cell_pad_x && figure >= bar.x1 && figure - bar.x1 < 3.0 * kit.styles.table.bar_gap, "the bar starts by the name and its figure sits just past its tip, never over it: bar {bar:?}, figure at {figure}");
    let mut t = TableBuilder::new(2);
    let later_name = t.text("name", "Name").id();
    let later_factories = t.figure("factories", "Factories", Format::Integer).bars().id();
    t.sort(later_factories, Direction::Descending);
    t.row("a").label(later_name, "Vessin").value(later_factories, known(912));
    t.row("b").label(later_name, "Korrland").value(later_factories, known(600));
    let later = t.build().unwrap().into_model();
    let moving = draw(&kit, &barred, Some(&later), &expanded, body(1400.0, 300.0)).layout;
    let marks = marks_of(moving.placed(&RowKey::from("b")).unwrap(), factories.index());
    let tip = marks.iter().find_map(|m| if let Mark::Fill { rect, is_bar: true, .. } = m { Some(rect.to.x1 - rect.from.x1) } else { None }).expect("a bar");
    let slid = marks.iter().find_map(|m| if let Mark::Sliding { origin, .. } = m { Some(origin.to.x - origin.from.x) } else { None });
    assert!(tip > 1.0 && slid.is_some_and(|s| (s - tip).abs() <= 1.0), "a figure at its bar's tip eases with the tip, never left behind as the bar grows under it: tip moves {tip}, figure {slid:?}");
    let mut t = TableBuilder::new(1);
    let stat = t.text("stat", "Stat").id();
    let base = t.figure("base", "Baseline", Format::Integer).bars().unsortable().tone(Tone::Warning).id();
    let other = t.figure("other", "Other", Format::Integer).bars().unsortable().id();
    t.bars(widget_models::table::BarsMode::All);
    t.row("training").label(stat, "Training Time").figure(base, Figure::of(known(90)).bar(Value::known(Fixed::new(5, 1).unwrap()))).figure(other, Figure::of(known(180)).bar(Value::known(Fixed::from(1))).toned_note("+90", Tone::Negative));
    let compared = t.build().unwrap().into_model();
    let laid = draw(&kit, &compared, None, &expanded, body(1400.0, 300.0)).layout;
    let length = |c: usize| marks_of(laid.placed(&RowKey::from("training")).unwrap(), c).iter().find_map(|m| if let Mark::Fill { rect, is_bar: true, .. } = m { Some(rect.from.width()) } else { None }).expect("a bar");
    let (half, whole) = (length(base.index()), length(other.index()));
    assert!((whole - 2.0 * half).abs() <= 2.0, "compared columns share one bar scale, so 180 draws twice as long as 90 although only one carries a delta: {half} and {whole}");
    let resting = draw(&kit, &compared, None, &TableState::default(), body(420.0, 300.0)).layout;
    let at_rest = |c: usize| marks_of(resting.placed(&RowKey::from("training")).unwrap(), c).iter().find_map(|m| if let Mark::Fill { rect, is_bar: true, .. } = m { Some(rect.from.width()) } else { None }).expect("a bar");
    let (half, whole) = (at_rest(base.index()), at_rest(other.index()));
    assert!((whole - 2.0 * half).abs() <= 2.0, "in a tile too, every column that draws bars gets one track length, however wide its figures and head, so neither column's bars are stubs beside the other's: {half} and {whole}");
    let colour = |c: usize| marks_of(laid.placed(&RowKey::from("training")).unwrap(), c).iter().find_map(|m| if let Mark::Fill { colour, is_bar: true, .. } = m { Some(*colour) } else { None }).expect("a bar");
    let cx = kit.cx();
    assert_eq!((colour(base.index()), colour(other.index())), (cx.ink(kit.styles.table.warning_mark), cx.ink(kit.styles.table.accent_mark)), "a column's tone colours its bars, a warning column in yellow, and a plain one keeps the accent");
    assert!(l.natural.stretches && l.natural.width.is_some(), "and the table takes the plate's whole width while still saying how wide its words are, so it never grows them past it");
}

#[test]
fn a_country_column_with_room_names_every_country_it_shows_whatever_a_top_n_leaves_out() {
    let kit = Kit::new();
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let score = t.figure("score", "Score", Format::Integer).id();
    t.sort(score, Direction::Descending).ranked();
    for (i, (tag, name)) in [("VES", "Vessin"), ("KOR", "Korrland"), ("LUN", "Lunmark"), ("GDW", "Grand Duchy of the Western Marches, the Upper Valleys and the Northern Coastal Isles")].iter().enumerate() {
        t.row(tag).who(who, Who::named(name).art(flag(tag))).value(score, known(100 - i as i64 * 10)).country(tag);
    }
    let m = t.build().unwrap().into_model();
    let top = TableState { top: Some(3), ..TableState::default() };
    let d = draw(&kit, &m, None, &top, body(560.0, 300.0));
    let named = |key: &str| d.layout.placed(&RowKey::from(key)).map(|row| texts(row)).unwrap_or_default();
    for (tag, name) in [("VES", "Vessin"), ("KOR", "Korrland"), ("LUN", "Lunmark")] {
        assert!(named(tag).iter().any(|t| t == name), "{name} is named beside its flag although only a country the Top 3 leaves out is long: {:?}", named(tag));
    }
}

#[test]
fn a_country_column_takes_its_name_room_before_a_figure_bar_grows() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").id();
    let term = t.figure("term", "Term Served", Format::Integer).id();
    let days = t.figure("days", "Days", Format::Integer).bars().id();
    let next = t.date("next", "Election").keep().id();
    t.sort(days, Direction::Ascending);
    let names = ["Colombia", "Uruguay", "Brazil", "Norway", "United States", "United Kingdom", "Commonwealth of Australia", "Kingdom of Sweden"];
    for (i, name) in names.iter().enumerate() {
        let tag = format!("T{i:02}");
        t.row(&tag).who(who, Who::named(name).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), &*tag))).value(term, known(i as i64)).value(days, known(16 + 30 * i as i64)).at(next, 60_759_360 + 24 * i as i32).country(&tag);
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(300.0, 260.0));
    let col = d.layout.fit.cols.iter().find(|c| c.column == who.index()).unwrap();
    let row = d.layout.placed(&RowKey::from("T00")).unwrap();
    let said: Vec<String> = row.outs.iter().filter(|o| o.column == who.index()).flat_map(|o| o.marks.iter().filter_map(|mk| match mk {
        crate::layout::Mark::Text { text, .. } => Some(glyphs(text)),
        _ => None,
    })).collect();
    assert!(said.iter().any(|t| t == "Colombia"), "a short country name fits once the bar gives the name its room first: {said:?} in {:?} beside {:?}", col.width, d.layout.fit.cols.iter().map(|c| (c.column, c.width)).collect::<Vec<_>>());
}

#[test]
fn a_heading_row_runs_its_label_on_past_its_column_rather_than_cutting_a_head_that_fits() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").id();
    let share = t.figure("share", "Participation", Format::Integer).absent_as(Value::NotApplicable(reason("A heading holds no share"))).id();
    t.row("h").who(who, Who::named("Share of the war")).open();
    t.row("h/a").parent("h").who(who, Who::named("Vessin")).value(share, known(100));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(260.0, 200.0));
    let row = d.layout.placed(&RowKey::from("h")).unwrap();
    let said: Vec<String> = row.outs.iter().flat_map(|o| o.marks.iter().filter_map(|mk| match mk {
        crate::layout::Mark::Text { text, .. } => Some(glyphs(text)),
        _ => None,
    })).collect();
    assert!(said.iter().any(|t| t == "Share of the war"), "a heading with the row's room is never cut: {said:?}");
}

#[test]
fn a_cut_name_keeps_the_words_that_tell_it_apart_from_the_names_beside_it() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let item = t.who("item", "Equipment").id();
    let amount = t.figure("amount", "Delivered", Format::Integer).keep().id();
    let notes: Vec<_> = (0..3).map(|k| t.text(&format!("note{k}"), &format!("Note {k}")).id()).collect();
    for (i, name) in ["GRI Sten MkII Variant III", "GRI Sten MkII Variant V", "GRI Sten MkII Variant II", "GRI Sten MkII Variant I"].into_iter().enumerate() {
        let mut r = t.row(&format!("r{i}")).who(item, Who::named(name)).value(amount, known(1000 + i as i64));
        for &n in &notes {
            r = r.label(n, "Lend-Lease");
        }
    }
    let m = t.build().unwrap().into_model();
    for w in (300..=640).step_by(20).map(|w| w as f32) {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 240.0));
        let said: Vec<String> = (0..4).map(|i| {
            let row = d.layout.placed(&RowKey::from(format!("r{i}").as_str())).unwrap();
            row.outs.iter().filter(|o| o.column == item.index()).flat_map(|o| o.marks.iter().filter_map(|mk| match mk {
                crate::layout::Mark::Text { text, .. } => Some(glyphs(text)),
                _ => None,
            })).collect::<Vec<_>>().join(" ")
        }).collect();
        let mut distinct = said.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), said.len(), "at {w} px every cut name still tells its row apart: {said:?}");
    }
}

#[test]
fn a_figure_prints_whole_once_hidden_columns_leave_it_the_room() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let giver = t.who("giver", "Giver").id();
    let delivered = t.figure("delivered", "Delivered", Format::Integer).id();
    t.sort(delivered, Direction::Descending);
    let notes: Vec<_> = (0..4).map(|k| t.text(&format!("note{k}"), &format!("Note {k}")).id()).collect();
    for (i, (name, v)) in [("United States", 14_236_666i64), ("Soviet Union", 3_977_822)].into_iter().enumerate() {
        let mut r = t.row(&format!("r{i}")).who(giver, Who::named(name)).value(delivered, known(v));
        for &n in &notes {
            r = r.label(n, "Lend-Lease Agreement");
        }
    }
    let m = t.build().unwrap().into_model();
    for w in (300..=700).step_by(20).map(|w| w as f32) {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 200.0));
        let row = d.layout.placed(&RowKey::from("r0")).unwrap();
        let printed: Vec<String> = row.outs.iter().filter(|o| o.column == delivered.index()).flat_map(|o| o.marks.iter().filter_map(|mk| match mk {
            crate::layout::Mark::Text { text, .. } => Some(glyphs(text)),
            _ => None,
        })).collect();
        let whole = kit.cx().text.width("14,236,666", &kit.cx().ty(kit.styles.table.figure_font));
        let col = d.layout.fit.cols.iter().find(|c| c.column == delivered.index()).unwrap();
        if col.width - col.lead - col.trail - 2.0 * kit.styles.table.cell_pad_x >= whole + 1.0 && !d.layout.fit.hidden.is_empty() {
            assert!(printed.iter().any(|t| t == "14,236,666"), "at {w} px a figure with room prints whole: {printed:?}");
        }
        assert!(printed.iter().all(|t| !t.ends_with('M')) || d.layout.fit.cols.iter().all(|c| c.column != notes[0].index()) && d.layout.fit.hidden.len() == notes.len(), "at {w} px a figure is shortened only once every column that may hide has: {printed:?} {:?}", d.layout.fit.hidden);
    }
}

#[test]
fn a_column_of_one_flag_a_row_names_each_country_whose_prefix_fits_row_by_row() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let date = t.text("battle", "Battle").id();
    let side = t.flags("defender", "Defender").id();
    let score = t.figure("lost", "Lost", Format::Integer).keep().id();
    let flag = |tag: &str, name: &str| Who::named(name).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag));
    t.row("a").label(date, "Teruel").flags(side, vec![flag("RDC", "Provisional Council of North Arvenia")]).value(score, known(10));
    t.row("b").label(date, "Belchite").flags(side, vec![flag("KRR", "Korrlandmarchesvalleyunion")]).value(score, known(20));
    let m = t.build().unwrap().into_model();
    let named = |l: &TableLayout, key: &str| -> Vec<String> {
        let row = l.placed(&RowKey::from(key)).unwrap();
        row.outs.iter().find(|o| o.column == side.index()).unwrap().marks.iter().filter_map(|mk| match mk {
            crate::layout::Mark::Text { text, .. } => Some(glyphs(text)),
            _ => None,
        }).collect()
    };
    let mut cut = 0;
    for w in (240..=900).step_by(20).map(|w| w as f32) {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 200.0)).layout;
        let (a, b) = (named(&l, "a"), named(&l, "b"));
        assert!(a.iter().all(|t| widget_core::testing::beside_flag(t, "Provisional Council of North Arvenia")), "at {w} px a name beside its flag is whole or cut after a word: {a:?}");
        if a.iter().any(|t| t.ends_with('\u{2026}')) && b.is_empty() {
            cut += 1;
        }
    }
    assert!(cut > 0, "some width names the country whose prefix fits while the one whose single long word does not fit shows its flag alone");
}

#[test]
fn pane_titles_beside_their_flags_show_whole_together_or_leave_the_flags_alone() {
    let kit = Kit::new();
    let flag = |tag: &str| Some(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag));
    let long = "Korrland of the Upper Valleys";
    let mut t = TableBuilder::new(1);
    let name = t.who("country", "Country").pinned().id();
    let score = t.figure("score", "Score", Format::Integer).id();
    let left = t.pane("left", TextValue::Known(Text::new("Vessin").unwrap()), flag("VES"));
    let right = t.pane("right", TextValue::Known(Text::new(long).unwrap()), flag("GDW"));
    for (key, pane) in [("VES", left), ("GDW", right)] {
        t.row(key).pane(pane).who(name, Who::named("Marrowfen")).value(score, known(3));
    }
    let m = t.build().unwrap().into_model();
    let (mut named, mut bare) = (0, 0);
    for w in [1600.0, 900.0, 600.0, 420.0, 300.0, 220.0] {
        let l = draw(&kit, &m, None, &TableState::default(), body(w, 260.0)).layout;
        let titles: Vec<String> = l.panes.iter().filter_map(|p| p.title.as_ref()).map(|(t, ..)| glyphs(t)).collect();
        assert!(titles.iter().all(|t| t.is_empty() || t == "Vessin" || widget_core::testing::beside_flag(t, long)), "at {w} px a pane title beside its flag is whole or cut after a word: {titles:?}");
        assert!(titles.iter().all(String::is_empty) || titles.iter().all(|t| !t.is_empty()), "at {w} px the titles show together or leave their flags alone together: {titles:?}");
        if titles.iter().all(String::is_empty) { bare += 1 } else { named += 1 }
    }
    assert!(named > 0, "a wide table names its panes: {named} named, {bare} alone");
}

#[test]
fn a_flag_column_never_prints_a_countrys_tag_in_place_of_its_name() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("division", "Division").pinned().id();
    let country = t.flags("country", "Country").id();
    let n = t.figure("n", "Medals", Format::Integer).id();
    t.row("a").who(who, Who::named("1st Vessin Lancers")).flags(country, vec![Who::named("VES").art(Art::new(format!("{}VES", widget_core::art::FLAG_PREFIX), "VES"))]).value(n, known(2));
    t.row("b").who(who, Who::named("2nd Korrland Rifles")).flags(country, vec![Who::named("Korrland").art(Art::new(format!("{}KOR", widget_core::art::FLAG_PREFIX), "KOR"))]).value(n, known(1));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    let said = |k: &str| marks_of(d.layout.placed(&RowKey::from(k)).unwrap(), country.index()).into_iter().filter_map(|mk| if let Mark::Text { text, .. } = mk { Some(glyphs(text)) } else { None }).collect::<Vec<_>>();
    assert!(said("a").is_empty(), "a flag whose only words are its tag stands alone: {:?}", said("a"));
    assert_eq!(said("b"), ["Korrland"], "a flag whose country's name is held is named");
}

#[test]
fn a_ranked_foot_names_the_sort_it_shows() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").pinned().id();
    let s = t.figure("s", "Score", Format::Integer).id();
    t.sort(s, Direction::Descending).ranked().top(3);
    for i in 0..40usize {
        let k = format!("r{i:02}");
        t.row(&k).who(who, Who::named(&format!("Country {i}"))).value(s, known((40 - i) as i64)).country(&k);
    }
    let m = t.build().unwrap().into_model();
    let said = |state: &TableState| TableFamily::foot(&m, state, &kit.cx()).scope.map(|s| s.text());
    assert_eq!(said(&TableState::default()).as_deref(), Some("Top 3 Of 40 Rows"));
    let lowest = TableState { sort: Some(("s".into(), Direction::Ascending)), ..TableState::default() };
    assert_eq!(said(&lowest).as_deref(), Some("Lowest 3 Of 40 Rows"), "the smallest lead, so the foot never says Top (DC39)");
    let named = TableState { sort: Some(("c".into(), Direction::Ascending)), ..TableState::default() };
    assert_eq!(said(&named).as_deref(), Some("Top 3 Of 40 Rows"), "a sort by name keeps the measure's Top");
    let every = TableState { top: Some(40), ..lowest };
    assert_eq!(said(&every).as_deref(), Some("40 Rows"), "a whole list sorted ascending names no Top or Lowest, only its count");
}

#[test]
fn a_cell_turning_not_recorded_in_a_paned_top_one_table_redraws_no_more_than_a_rebuild_needs() {
    let nr = |w: &str| Value::NotRecorded(reason(w));
    let partial = |units: i128, why: &str, bound: Bound| Value::partial(Fixed::new(units, 0).unwrap(), reason(why), bound);
    let row = |id: usize, a: Value, b: Value, t: Value, name: &str, group: Option<u8>, reveal: Option<i32>, open: bool, parent: Option<usize>, hour: Option<i32>, alias: u8, pane: u8, bar: Option<i128>| KRow { id, a, b, t, name: name.into(), parent, group, total: false, reveal, open, hour, alias, pane, bar };
    let spec = KSpec {
        rows: vec![
            row(0, Value::Zero, Value::Zero, Value::Zero, "", None, Some(1001), false, None, None, 0, 0, None),
            row(1, Value::Zero, Value::Pending(reason("Reading")), Value::NotApplicable(reason("No navy")), "", None, None, false, None, None, 0, 0, None),
            row(2, Value::Zero, known(4), nr("Not recorded here"), "h", Some(2), Some(1055), true, None, None, 0, 0, Some(51)),
            row(3, known(4_083_081), partial(307, "partial", Bound::Partial), known(-2_043_830), "", None, None, true, None, None, 0, 1, Some(44)),
            row(4, known(-2_329_216), partial(504, "2 days unread", Bound::AtLeast), known(1_755_289), "", Some(3), Some(1020), false, None, None, 0, 1, None),
            row(5, Value::Zero, known(-3_107_590), known(-1_189_570), "R HZAWDYB", Some(2), Some(1045), false, None, None, 0, 1, None),
            row(6, known(4_398_691), Value::Zero, Value::NotApplicable(reason("No navy")), "ZCo Fx JXmn", Some(3), Some(1038), false, Some(7), Some(1007), 1, 0, None),
        ],
        hour: 1000, gaps: vec![], sorted: None, grouped: false, ranks: 1, top: Some(1), shape: 0, paned: true, followed: None, track_b: false, cols: vec!['a', 'b', 't', 'x', 'o', 'p', 'n'],
    };
    let changes = vec![
        (KStep::Beta(4_831_266_448_766_526_455, nr("Not recorded here")), vec![]),
        (KStep::Total(12_513_226_235_177_850_012), vec![]),
        (KStep::Cells(vec![(14_667_399_203_203_892_050, Value::partial(Fixed::new(254, 0).unwrap(), reason("partial"), Bound::Partial))]), vec![KPoke::Wheel(0.0, 1_000_000.0)]),
        (KStep::Append(1), vec![]),
        (KStep::Track(3_748_569_362_654_293_418, Value::Zero), vec![]),
        (KStep::Add(13_673_188_469_047_324_469, Value::Pending(reason("Reading"))), vec![]),
        (KStep::Bar(12_714_797_841_675_235_835, Some(73)), vec![KPoke::Wheel(-47.653_435, 288.363_37)]),
        (KStep::Nothing, vec![]),
        (KStep::Regroup(3_489_559_251_077_331_504, None), vec![]),
        (KStep::Repane(16_707_375_695_447_363_034), vec![]),
        (KStep::Resize(620.962, 463.4967), vec![]),
    ];
    kept_case(spec, &changes, false, (669.702_76, 172.301_77), 1_617_629_089_054_075_340).unwrap();
}

#[test]
fn a_followed_row_is_not_pinned_when_its_top_ranks_nothing_and_the_body_says_so() {
    let spec = KSpec {
        rows: vec![KRow { id: 0, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None }],
        hour: 1000, gaps: vec![], sorted: Some(false), grouped: false, ranks: 0, top: Some(1), shape: 0, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't'],
    };
    let changes = vec![(KStep::Follow(Some(26_234_086_024_942_898)), vec![KPoke::Click(0.638_475_1, 0.129_245_92)]), (KStep::Follow(Some(16_874_147_734_159_375_315)), vec![])];
    kept_case(spec, &changes, false, (605.0253, 432.42404), 5_979_439_201_652_882_412).unwrap();
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("country", "Country").pinned().id();
    let b = t.figure("b", "B", Format::Integer).id();
    t.sort(b, Direction::Descending).top(1).follow("R0");
    t.row("R0").who(who, Who::named("Vessin")).value(b, Value::Zero);
    let m = t.build().unwrap().into_model();
    let l = draw(&kit, &m, None, &TableState::default(), body(605.0, 432.0)).layout;
    assert!(l.panes.iter().any(|p| p.nothing.is_some()) && l.nav.is_empty(), "a top that every row ranks zero in says nothing is ranked rather than pinning the followed row");
}

#[test]
fn a_held_followed_row_redraws_its_rank_gap_when_it_turns_to_the_other_side() {
    let zero = |id| KRow { id, a: Value::Zero, b: Value::Zero, t: Value::Zero, name: "".into(), parent: None, group: None, total: false, reveal: None, open: false, hour: None, alias: 0, pane: 0, bar: None };
    let spec = KSpec { rows: vec![zero(0), zero(1), zero(2)], hour: 1000, gaps: vec![], sorted: None, grouped: false, ranks: 0, top: None, shape: 0, paned: true, followed: None, track_b: false, cols: vec!['a', 'b', 't'] };
    let changes = vec![
        (KStep::Shrink, vec![]),
        (KStep::Total(256289241643587876), vec![]),
        (KStep::Cells(vec![(0, Value::Zero)]), vec![]),
        (KStep::Nothing, vec![]),
        (KStep::Follow(Some(1388317519109886944)), vec![KPoke::Move(0.5397032, 0.13049757)]),
        (KStep::Append(1), vec![]),
        (KStep::Nothing, vec![]),
    ];
    kept_case(spec, &changes, false, (589.1954, 578.841), 9904021107527737253).unwrap();
}

#[test]
fn a_reversed_sort_redraws_a_cut_top_s_foot() {
    let row = |id, a, b, t, name: &str, group, total, open, hour, pane| KRow { id, a, b, t, name: name.into(), parent: None, group, total, reveal: None, open, hour, alias: 0, pane, bar: None };
    let spec = KSpec {
        rows: vec![
            row(0, Value::NotRecorded(reason("Not recorded here")), Value::Zero, Value::Zero, "    aa", Some(0), false, false, None, 0),
            row(1, Value::Zero, known(1000000), Value::Zero, "", None, false, false, None, 0),
            row(2, Value::Zero, Value::Zero, known(1000000), "", None, false, true, None, 0),
            row(3, Value::Zero, Value::Zero, Value::Zero, "", None, false, false, None, 0),
            row(4, Value::Zero, Value::Zero, Value::Zero, "", None, false, false, None, 0),
            row(5, Value::Zero, Value::Zero, Value::Zero, "GgrLkz  ", None, false, false, Some(1013), 1),
            row(6, known(-3820967), Value::partial(Fixed::new(465, 0).unwrap(), reason("2 days unread"), Bound::AtLeast), Value::partial(Fixed::new(48, 0).unwrap(), reason("partial"), Bound::Partial), " ", None, true, false, None, 1),
        ],
        hour: 1000, gaps: vec![], sorted: Some(true), grouped: true, ranks: 1, top: Some(4), shape: 0, paned: false, followed: Some(18), track_b: true, cols: vec!['a', 'b', 't'],
    };
    let changes = vec![
        (KStep::AddColumn, vec![]),
        (KStep::Remove(13389036676983106991), vec![]),
        (KStep::Cells(vec![(5743135877785207989, Value::partial(Fixed::new(195, 0).unwrap(), reason("2 days unread"), Bound::AtLeast)), (9793169301820370163, known(70503))]), vec![KPoke::Wheel(1000000.0, 1000000.0)]),
        (KStep::Theme, vec![]),
        (KStep::Cells(vec![(5466947982194926705, known(2575677)), (5724445252686990338, Value::NotApplicable(reason("No navy"))), (5791684907767065765, Value::partial(Fixed::new(444, 1).unwrap(), reason("partial"), Bound::Partial))]), vec![]),
        (KStep::Resize(545.6498, 164.83041), vec![]),
        (KStep::HourCells(22, 3843233071069978943, Value::NotRecorded(reason("Not recorded here"))), vec![]),
        (KStep::Nothing, vec![]),
        (KStep::Shrink, vec![]),
    ];
    kept_case(spec, &changes, false, (839.2993, 156.12569), 1410228771112153699).unwrap();
}

#[test]
fn a_branch_row_that_stops_being_a_heading_draws_its_inapplicable_cells() {
    let row = |id, a, b, t, reveal, open| KRow { id, a, b, t, name: "".into(), parent: None, group: None, total: false, reveal, open, hour: None, alias: 0, pane: 0, bar: None };
    let z = || Value::Zero;
    let na = || Value::NotApplicable(reason("No navy"));
    let spec = KSpec {
        rows: vec![
            row(0, z(), z(), z(), Some(1001), false),
            row(1, z(), z(), z(), None, false),
            row(2, Value::Pending(reason("Reading")), z(), z(), None, false),
            row(3, na(), na(), na(), None, true),
            row(4, z(), z(), z(), Some(1001), false),
            row(5, z(), z(), z(), Some(1001), false),
            row(6, z(), z(), z(), Some(1001), false),
            row(7, z(), z(), z(), Some(1001), false),
            row(8, z(), z(), z(), None, false),
            row(9, z(), z(), z(), None, false),
            row(10, known(-10000), known(-1), known(1), None, false),
        ],
        hour: 1000, gaps: vec![], sorted: Some(false), grouped: false, ranks: 0, top: None, shape: 0, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't'],
    };
    let changes = vec![(KStep::Cells(vec![(3140171397006379453, Value::Zero)]), vec![])];
    kept_case(spec, &changes, false, (280.0, 317.46362), 5929776292009197785).unwrap();
}

#[test]
fn a_parent_s_change_redraws_the_children_that_repeated_it() {
    let row = |id, a, b, parent, open| KRow { id, a, b, t: Value::Zero, name: format!("Row {id}"), parent, group: None, total: false, reveal: None, open, hour: None, alias: 0, pane: 0, bar: None };
    let spec = KSpec {
        rows: vec![row(0, known(9), known(5), None, true), row(1, known(4), known(5), Some(0), false), row(2, known(3), known(5), Some(0), false), row(3, known(1), known(2), None, false)],
        hour: 1000, gaps: vec![], sorted: None, grouped: false, ranks: 0, top: None, shape: 0, paned: false, followed: None, track_b: false, cols: vec!['a', 'b', 't'],
    };
    let changes = vec![(KStep::Beta(0, known(6)), vec![]), (KStep::Beta(0, known(5)), vec![])];
    kept_case(spec, &changes, false, (700.0, 400.0), 1).unwrap();
}
