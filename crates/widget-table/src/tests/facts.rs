use widget_core::Shown;
use widget_core::tooltip::{TipRow, Tooltip};

use super::*;

fn reading(m: &TableModel, d: &Drawn) -> Vec<widget_core::Drawn> {
    TableFamily::drawn(m, &d.layout)
}

fn shown(m: &TableModel, d: &Drawn, row: &str, fact: &str) -> Option<Shown> {
    reading(m, d).into_iter().find(|x| &*x.subject == row && x.fact == fact).map(|x| x.shown)
}

fn tip(m: &TableModel, d: &Drawn, target: TableTarget) -> Tooltip {
    tooltip(m, &d.layout, &target).expect("a tooltip")
}

fn row_tip(m: &TableModel, d: &Drawn, row: &str) -> Tooltip {
    tip(m, d, TableTarget::Row(RowKey::from(row)))
}

fn placed<'a>(d: &'a Drawn, row: &str) -> &'a Placed {
    d.layout.placed(&RowKey::from(row)).expect("a placed row")
}

fn copy(m: &TableModel, row: &str, column: usize) -> String {
    exact_text(m, m.rows().position(&RowKey::from(row)).expect("a row"), column)
}

fn at_least(v: i128) -> Value {
    Value::partial(Fixed::integer(v), reason("2 days unread"), Bound::AtLeast)
}

fn rows_said(tip: &Tooltip) -> String {
    tip.rows.iter().map(|r| format!("{} = {:?}", r.label, r.value)).collect::<Vec<_>>().join("; ")
}

fn has_row(tip: &Tooltip, f: impl Fn(&TipRow) -> bool) -> bool {
    tip.rows.iter().any(f)
}

#[test]
fn a_withheld_name_is_withheld_on_every_surface() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").not_recorded(label("Names unread")).id();
    let v = t.figure("v", "Value", Format::Integer).id();
    t.sort(v, Direction::Descending);
    t.row("FRA").who(who, Who::named("France")).value(v, known(5));
    t.row("ZZZ").who(who, Who::named("Albania")).value(v, known(5));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let fra = placed(&d, "FRA");
    assert!(!fra.name.contains("France"), "the row's node says {}", fra.name);
    assert!(!d.scene.semantics().iter().any(|n| n.name.contains("France")), "no node names the withheld France");
    assert!(!row_tip(&m, &d, "FRA").title.contains("France"), "the tooltip title is not the withheld name");
    assert_eq!(sorted_names(&m, &TableState::default()), ["FRA", "ZZZ"], "ties break by key, not by withheld names");

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let other = t.who("o", "Ally").id();
    t.row("x").who(who, Who::named("First")).who(who, Who::named("Second")).who(other, Who::named("Ally"));
    t.row("y").who(other, Who::named("Ally")).who(who, Who::named("Named"));
    t.row("z").name(tv("Explicit")).who(who, Who::named("Cell")).who(other, Who::named("Ally"));
    let m = t.build().unwrap().into_model();
    let name = |k: &str| m.rows().info(m.rows().position(&RowKey::from(k)).unwrap()).name.clone();
    assert_eq!(name("x"), tv("Second"), "the final name cell names the row");
    assert_eq!(name("y"), tv("Named"), "the first name column names the row, whatever order the cells came in");
    assert_eq!(name("z"), tv("Explicit"), "a row name given outright is kept");
}

fn bounds() -> TableModel {
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let v = t.figure("v", "Value", Format::Integer).id();
    t.row("a").who(who, Who::named("A")).value(v, at_least(300));
    t.row("b").who(who, Who::named("B")).value(v, Value::partial(Fixed::new(19, 1).unwrap(), reason("Ports unread"), Bound::Partial));
    t.row("c").who(who, Who::named("C")).value(v, Value::partial(Fixed::new(-19, 1).unwrap(), reason("Ports unread"), Bound::AtLeast));
    t.build().unwrap().into_model()
}

#[test]
fn a_lower_bound_is_drawn_as_a_plain_number_and_its_hover_adds_no_digits() {
    let kit = Kit::new();
    let m = bounds();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    assert_eq!(shown(&m, &d, "a", "v"), Some(Shown::Exact));
    let focused = tip(&m, &d, TableTarget::Cell(RowKey::from("b"), "v".into()));
    assert!(has_row(&focused, |r| matches!(&r.value, TipValue::Partial { figure, .. } if figure == "1")), "a figure at the measure's precision adds no line of recorded digits on hover: {}", rows_said(&focused));
    let c = cell_of(placed(&d, "c"), 2);
    assert!(!c.printed.contains('\u{2265}'), "no bound mark: {}", c.printed);
}

#[test]
fn a_lower_bound_reads_as_a_plain_number_in_the_row_and_says_at_least_in_its_hover() {
    let kit = Kit::new();
    let m = bounds();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let a = cell_of(placed(&d, "a"), 2);
    assert_eq!(a.spoken, "300", "speech: {}", a.spoken);
    assert_eq!(copy(&m, "a", 2), "300");
    let t_a = row_tip(&m, &d, "a");
    let row = t_a.rows.iter().find(|r| r.label == "Value").expect("the value's row");
    assert_eq!(row.value, TipValue::Partial { figure: "At least 300".into(), reason: "2 days unread".into(), bound: Bound::AtLeast }, "the body and speech show the plain number, and the tooltip says what is known in words with the typed reason: {}", rows_said(&t_a));
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let date = t.date("d", "Date").id();
    t.row("r").who(who, Who::named("A")).date(date, at_least(60_759_360));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let when = widget_core::date::format_date_time(60_759_360);
    assert_eq!(cell_of(placed(&d, "r"), date.index()).spoken, when, "a lower-bound date speaks as a plain date");
    let t_r = row_tip(&m, &d, "r");
    assert!(has_row(&t_r, |r| r.value == TipValue::Partial { figure: when.clone(), reason: "2 days unread".into(), bound: Bound::Partial }), "{}", rows_said(&t_r));
}

#[test]
fn a_cell_the_row_shows_whole_is_listed_for_what_the_row_cannot_say_and_a_whole_exact_row_has_no_card() {
    let kit = Kit::new();
    let gap = "Part of this period was not recorded.";
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let a = t.figure("a", "Actions", Format::Integer).id();
    let b = t.figure("b", "Paused", Format::Integer).id();
    let c = t.figure("p", "Played", Format::Integer).id();
    let part = |v: i64, why: &str| Value::partial(Fixed::integer(i128::from(v)), reason(why), Bound::Partial);
    t.row("gap").who(who, Who::named("Gap")).value(a, part(171, gap)).value(b, part(4, gap)).value(c, known(9));
    t.row("own").who(who, Who::named("Own")).value(a, part(20, "Orders unread")).value(b, known(3)).value(c, known(9));
    t.row("exact").who(who, Who::named("Exact")).value(a, known(1)).value(b, known(2)).value(c, known(3));
    t.row("early").who(who, Who::named("Early")).value(a, Value::NotRecorded(label("Before recording"))).value(b, known(2)).value(c, known(3));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    let part_row = |label: &str, figure: &str, why: &str, column: &str| TipRow::new(label, TipValue::Partial { figure: figure.into(), reason: reason(why), bound: Bound::Partial }).about(crate::facts::column_fact(column));
    assert_eq!(row_tip(&m, &d, "gap").lines(), [part_row("Actions", "171", gap, "a"), part_row("Paused", "4", gap, "b")], "each figure known in part is listed on its own line, with no reason sentence under them");
    assert_eq!(row_tip(&m, &d, "own").lines(), [part_row("Actions", "20", "Orders unread", "a")]);
    let early = row_tip(&m, &d, "early");
    assert_eq!(early.lines(), [TipRow::new("Actions", TipValue::NotRecorded(label("Before recording"))).about(crate::facts::column_fact("a"))], "a value missing for a reason written as a short label is listed, to say it");
    assert!(!tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("exact"))).unwrap().adds(), "a row that shows every cell whole and exact has no card, only its action plate if it acts");
}

#[test]
fn each_operand_of_a_compound_cell_keeps_its_own_state() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let of = t.figure_as("of", "Of", Format::Integer, Kind::OutOf).id();
    t.scroll_when_narrow();
    t.row("a").who(who, Who::named("A")).figure(of, Figure::of(known(3)).out_of(at_least(20)));
    t.row("b").who(who, Who::named("B")).figure(of, Figure::of(Value::NotRecorded(reason("Losses unread"))).out_of(known(20)));
    t.row("c").who(who, Who::named("C")).figure(of, Figure::of(Value::NotApplicable(reason("Nothing delivered"))).out_of(Value::NotRecorded(reason("Contract unread"))));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(3000.0, 300.0));
    assert_eq!(shown(&m, &d, "a", "of of"), Some(Shown::Exact), "a lower-bound denominator is a plain number");
    assert!(!cell_of(placed(&d, "a"), of.index()).printed.contains('\u{2265}'), "with no bound mark: {}", cell_of(placed(&d, "a"), of.index()).printed);
    let b = cell_of(placed(&d, "b"), of.index());
    assert!(b.printed.contains("20") && b.spoken.contains("20"), "a missing numerator still draws and speaks its recorded denominator: {b:?}");
    assert_eq!((shown(&m, &d, "b", "of"), shown(&m, &d, "b", "of of")), (Some(Shown::Missing), Some(Shown::Exact)));
    let c = cell_of(placed(&d, "c"), of.index());
    assert_eq!(c.spoken, "None", "a fraction with no recorded whole is not spoken as one, and the part says its own state in its column's words: {c:?}");
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let of = t.figure_as("of", "Delivered", Format::Integer, Kind::OutOf).id();
    t.row("d").who(who, Who::named("D")).figure(of, Figure::of(Value::NotApplicable(reason("Nothing delivered"))).out_of(known(180)));
    let m = t.build().unwrap().into_model();
    for width in [90.0, 120.0, 160.0, 400.0] {
        let d = draw(&kit, &m, None, &TableState::default(), body(width, 200.0));
        let mut spans: Vec<(f32, f32)> = placed(&d, "d").all_marks().filter(|(tag, _)| usize::from(*tag) == of.index()).filter_map(|(_, m)| match m {
            Mark::Text { origin, text, .. } if !text.glyphs.is_empty() => Some((origin.x, origin.x + text.width)),
            _ => None,
        }).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0 + 0.5), "at {width}, a worded part never overprints the whole beside it: {spans:?}");
        let printed: Vec<String> = placed(&d, "d").all_marks().filter(|(tag, _)| usize::from(*tag) == of.index()).filter_map(|(_, m)| if let Mark::Text { text, .. } = m { Some(glyphs(text)) } else { None }).collect();
        assert!(printed.is_empty() || printed.iter().any(|t| t == "None"), "at {width}, the word stays when the whole cannot sit beside it: {printed:?}");
    }
}

#[test]
fn a_collection_keeps_its_own_state() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let flags = t.flags("f", "Allies").partial(reason("Pacts unread")).id();
    let empty = t.flags("e", "Enemies").partial(reason("Wars unread")).id();
    let icons = t.icons("i", "Traits").partial(reason("Traits unread")).id();
    let loading = t.icons("l", "Ideas").absent_as(Value::Pending(label("Ideas loading"))).id();
    let text = t.text("t", "Motto").partial(reason("Text unread")).id();
    t.scroll_when_narrow();
    let icon = Icon { art: Art::new("icon:brave", "B"), name: Text::new("Brave").unwrap(), count: None };
    t.row("r").who(who, Who::named("A")).flags(flags, vec![Who::named("X"), Who::named("Y")]).flags(empty, Vec::new()).icons(icons, vec![icon]).label(text, "Onward");
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(3000.0, 300.0));
    let p = placed(&d, "r");
    assert!(!cell_of(p, flags.index()).spoken.contains("Pacts unread"), "{}", cell_of(p, flags.index()).spoken);
    assert_eq!(shown(&m, &d, "r", "f"), Some(Shown::Exact));
    let none = cell_of(p, empty.index());
    assert!(none.spoken.contains("None") && !none.spoken.contains("Wars unread"), "an empty partial list says only None: {none:?}");
    assert!(!cell_of(p, icons.index()).spoken.contains("Traits unread"));
    let ideas = cell_of(p, loading.index());
    assert!(ideas.spoken.starts_with("Loading"), "pending icons are loading, not unrecorded: {}", ideas.spoken);
    assert!(copy(&m, "r", loading.index()).starts_with("Loading"));
    assert!(has_row(&row_tip(&m, &d, "r"), |r| r.label == "Ideas" && matches!(r.value, TipValue::Pending(_))));
    assert_eq!(shown(&m, &d, "r", "t"), Some(Shown::Exact));
    assert!(!marks_of(p, text.index()).iter().any(|k| matches!(k, Mark::Hatch { .. })), "a partial text draws no partial tab");
}

#[test]
fn a_figure_that_cannot_be_printed_keeps_its_state() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let s = t.figure("s", "Share", Format::Share).id();
    let date = t.date("d", "Date").id();
    t.row("r").who(who, Who::named("A")).value(s, Value::partial(Fixed::integer(2), reason("Some states unread"), Bound::Partial)).date(date, at_least(60_759_360));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    let p = placed(&d, "r");
    let share = cell_of(p, s.index());
    assert_ne!(share.spoken, "2", "a figure that cannot be printed is not an exact-looking 2");
    assert_eq!(share.spoken, "\u{2014}", "{}", share.spoken);
    assert!(!matches!(shown(&m, &d, "r", "s"), Some(Shown::Exact) | None));
    assert_eq!(shown(&m, &d, "r", "d"), Some(Shown::Exact), "a lower-bound date is a plain date");
    assert!(!cell_of(p, date.index()).spoken.starts_with("at least"), "{}", cell_of(p, date.index()).spoken);
}

#[test]
fn lists_notes_counts_and_signs_are_rendered_once() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let icons = t.icons("i", "Traits").id();
    let bare = t.icons("n", "Medals").id();
    let flags = t.flags("f", "Allies").id();
    let text = t.text("t", "Motto").id();
    let fleet = t.figure("v", "Fleet", Format::Integer).id();
    let swing = t.figure_as("s", "Swing", Format::Number(NumberFormat::new(0).signed()), Kind::Shaded).id();
    t.scroll_when_narrow();
    let brave = Icon { art: Art::new("icon:brave", "B"), name: Text::new("Brave").unwrap(), count: Some(2) };
    let calm = Icon { art: Art::new("icon:calm", "C"), name: Text::new("Calm").unwrap(), count: Some(0) };
    t.row("r")
        .who(who, Who::named("Arvenia").note("exiled"))
        .icons(icons, vec![brave, calm])
        .icons(bare, Vec::new())
        .flags(flags, vec![Who::new(TextValue::NotRecorded(reason("Ally unread"))), Who::named("B")])
        .text_note(text, tv("Onward"), "draft")
        .figure(fleet, Figure::of(Value::NotRecorded(label("Fleet unread"))).tips(vec![TipLine::value("Ships", known(3), Format::Integer).indent().divider(), TipLine::value("Docked", known(3), Format::Integer).indent()]))
        .value(swing, known(5));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(3000.0, 300.0));
    let p = placed(&d, "r");
    let tip = row_tip(&m, &d, "r");
    let said = rows_said(&tip);
    assert!(said.contains("Brave \u{d7}2"), "the tooltip keeps an icon's count: {said}");
    assert!(cell_of(p, icons.index()).spoken.contains("Calm \u{d7}0"), "a count of none is not one icon: {}", cell_of(p, icons.index()).spoken);
    assert_eq!(copy(&m, "r", bare.index()), "None", "an empty list copies as None");
    assert!(has_row(&tip, |r| r.value == TipValue::NotRecorded("Ally unread".into())), "a listed flag keeps its reason: {said}");
    for column in [who.index(), text.index()] {
        assert!(cell_of(p, column).spoken.contains(if column == who.index() { "exiled" } else { "draft" }), "a drawn note is spoken: {}", cell_of(p, column).spoken);
        assert!(copy(&m, "r", column).contains(if column == who.index() { "exiled" } else { "draft" }), "and copied: {}", copy(&m, "r", column));
    }
    assert!(has_row(&tip, |r| r.label == "Fleet" && r.value == TipValue::NotRecorded(label("Fleet unread"))), "a custom tip is appended to the figure it explains: {said}");
    let ships = tip.rows.iter().find(|r| r.label == "Ships").expect("the custom tip row");
    assert!(ships.indent && ships.divider && !ships.strong, "the tooltip carries a line's emphasis as data");
    assert!(["Ships", "Docked"].iter().all(|label| tip.lines().iter().any(|r| r.label == *label)), "two of a figure's own lines that hold the same number are two facts, both said: {said}");
    assert_eq!(cell_of(p, swing.index()).spoken, "+5", "a signed format is signed once");
}

#[test]
fn a_tip_line_that_restates_the_cards_subtitle_or_its_rows_note_is_said_once() {
    let kit = Kit::new();
    let nickname = "\u{201c}Jochen\u{201d}";
    let mut t = TableBuilder::new(1);
    let ace = t.who("ace", "Ace").id();
    let kills = t.figure("k", "Kills", Format::Integer).id();
    t.row("r").who(ace, Who::named("Marseille").note(nickname)).value(kills, known(158)).tips(vec![TipLine::text("Nickname", tv(nickname)).of_note("ace")]);
    let m = t.build().unwrap().into_model();
    for width in [3000.0, 160.0] {
        let d = draw(&kit, &m, None, &TableState::default(), body(width, 300.0));
        let tip = row_tip(&m, &d, "r");
        let said = tip.lines().iter().filter(|r| r.value.printed().0 == nickname).count();
        let whole = placed(&d, "r").outs.iter().any(|o| o.column == ace.index() && !o.partial);
        assert_eq!(said, usize::from(!whole), "at {width} px the card says the row's note once, and not at all where the row draws it whole: {}", rows_said(&tip));
    }

    let mut t = TableBuilder::new(1);
    let design = t.who("design", "Design").pinned().id();
    let cost = t.figure("c", "Cost", Format::Integer).id();
    let kind = "Carrier Fighter III With Drop Tanks";
    t.row("r").who(design, Who::named("Messerschmitt Bf 109 G-6 Gustav").sub(tv(kind))).value(cost, known(25)).tips(vec![TipLine::text("Equipment", tv(kind)).of_sub()]);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(140.0, 300.0));
    let tip = row_tip(&m, &d, "r");
    assert_eq!(tip.sub.as_deref(), Some(kind), "a cut name and subtitle give the subtitle on the card");
    assert!(!tip.lines().iter().any(|r| r.label == "Equipment"), "so a line restating the subtitle is left out: {}", rows_said(&tip));

    let media_at = |who: Who, tip: TipLine, width: f32| {
        let mut t = TableBuilder::new(1);
        let first = t.who("first", "Name").pinned().id();
        let cost = t.figure("c", "Cost", Format::Integer).id();
        t.media_rows();
        t.row("r").who(first, who).value(cost, known(25)).tips(vec![tip]);
        let m = t.build().unwrap().into_model();
        let d = draw(&kit, &m, None, &TableState::default(), body(width, 300.0));
        let out = placed(&d, "r").outs.iter().find(|o| o.column == first.index()).cloned().expect("the first cell");
        (!out.partial, out.sub_whole, row_tip(&m, &d, "r"))
    };
    let media = |who: Who, tip: TipLine| {
        let (whole, _, tip) = media_at(who, tip, 3000.0);
        (whole, tip)
    };
    let (whole, tip) = media(Who::named("Bf 109 G-6").sub(tv("Fighter III")), TipLine::text("Equipment", tv("Fighter III")).of_sub());
    assert!(whole && tip.sub.is_none(), "a wide media row draws the name and its subtitle whole, so the card has no subtitle");
    assert!(!tip.lines().iter().any(|r| r.label == "Equipment"), "and a line restating the subtitle the row draws is left out: {}", rows_said(&tip));
    let (whole, tip) = media(Who::named("Marseille").note(nickname), TipLine::text("Nickname", tv(nickname)).of_note("first"));
    assert!(whole, "a wide media row draws the name and its note whole");
    assert!(!tip.lines().iter().any(|r| r.value.printed().0 == nickname), "so the card does not say the note again: {}", rows_said(&tip));
    let (whole, tip) = media(Who::named("Bf 109 G-6").sub(tv("Fighter III")).note(nickname), TipLine::text("Nickname", tv(nickname)).of_note("first"));
    assert!(!whole, "a row that draws the subtitle leaves out its note, so it does not draw the name whole");
    assert_eq!(tip.lines().iter().filter(|r| r.value.printed().0 == nickname).count(), 1, "and the card says the note once: {}", rows_said(&tip));
    let (whole, sub_whole, tip) = media_at(Who::named("Messerschmitt Bf 109 G-6 Gustav mit Rüstsatz").sub(tv("Fighter III")), TipLine::text("Equipment", tv("Fighter III")).of_sub(), 260.0);
    assert!(!whole && sub_whole, "a long name clips while its shorter subtitle fits");
    assert!(tip.sub.is_none(), "so the card does not give the subtitle the row shows: {:?}", tip.sub);
    assert!(!tip.lines().iter().any(|r| r.label == "Equipment"), "nor a line restating it: {}", rows_said(&tip));
}

#[test]
fn a_pairs_two_sides_are_two_facts_on_its_card_even_at_the_same_number() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("b", "Battle").pinned().id();
    let place = t.text("p", "Province").id();
    let divisions = t.pair("dv", "Divisions", Format::Integer, ("Attacker", "Defender")).id();
    t.row("r").who(who, Who::named("Battle of Munster")).text(place, tv("Munster")).pair(divisions, known(1), known(1), Vec::new());
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(240.0, 300.0));
    let tip = row_tip(&m, &d, "r");
    let sides: Vec<TipRow> = tip.lines().into_iter().filter(|r| r.value.printed().0 == "1").collect();
    assert_eq!(sides.len(), 2, "a pair out of view lists both sides, though they hold the same number: {}", rows_said(&tip));
}

#[test]
fn a_card_reads_a_note_and_a_whole_in_plain_words_and_leaves_out_columns_never_recorded() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("w", "Air Wing").id();
    let men = t.figure_as("m", "Manpower", Format::Integer, Kind::OutOf).id();
    let short = t.figure_as("s", "Operatives", Format::Integer, Kind::OutOf).id();
    let cost = t.figure("c", "Cost", Format::Integer).id();
    let sent = t.figure_as("d", "Delivered", Format::Integer, Kind::OutOf).id();
    let read = t.figure_as("p", "Paid", Format::Integer, Kind::OutOf).id();
    let planes = "Ki-10 \u{b7} Ki-43 Hayabusa \u{b7} Ki-43 Hayabusa Kai B \u{b7} Ki-43 Hayabusa Kai C";
    for k in ["r", "q"] {
        t.row(k)
            .who(who, Who::named("51. Hikodan").note(planes))
            .figure(men, Figure::of(known(34_719)).out_of(known(40_644)))
            .figure(short, Figure::of(Value::NotRecorded(label("Agents unread"))).out_of(known(6)))
            .value(cost, Value::NotRecorded(label("Costs unread")))
            .figure(sent, Figure::of(Value::NotApplicable(label("No deliveries yet"))).out_of(known(738)))
            .figure(read, Figure::of(Value::partial(Fixed::integer(12), label("Some payments unread"), Bound::AtLeast)).out_of(known(40)));
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(160.0, 300.0));
    let tip = row_tip(&m, &d, "r");
    let said = rows_said(&tip);
    assert!(!tip.rows.iter().any(|r| r.label.contains("note") || r.label.contains("(of)")), "no line carries an internal label: {said}");
    let note = tip.rows.iter().find(|r| r.value == TipValue::Figure(planes.to_owned())).expect("the cut note is listed");
    assert!(note.label.is_empty() && note.indent, "a note continues its name's line: {said}");
    assert!(has_row(&tip, |r| r.label == "Manpower" && r.value == TipValue::Figure("34,719 of 40,644".to_owned())), "a part and its whole read as one line: {said}");
    assert!(has_row(&tip, |r| r.label == "Operatives" && matches!(r.value, TipValue::NotRecorded(_))), "a missing part keeps its own line: {said}");
    assert!(has_row(&tip, |r| r.label.is_empty() && r.indent && r.value == TipValue::Figure("of 6".to_owned())), "and its whole continues it: {said}");
    assert!(!has_row(&tip, |r| r.label == "Cost"), "a column no row recorded is left to the foot: {said}");
    assert!(has_row(&tip, |r| r.label == "Delivered" && r.value == TipValue::Text("No deliveries yet of 738".to_owned())), "a part that does not apply reads beside its label with its whole on one line: {said}");
    assert!(has_row(&tip, |r| r.label == "Paid" && matches!(&r.value, TipValue::Partial { figure, .. } if figure.ends_with("12 of 40"))), "a part known only in part keeps its whole on its line: {said}");
    assert!(!has_row(&tip, |r| r.label.is_empty() && matches!(&r.value, TipValue::Figure(f) | TipValue::Partial { figure: f, .. } if f == "of 738" || f == "of 40")), "no whole is stranded on a line of its own: {said}");
}

#[test]
fn sort_ranks_on_what_is_reported() {
    let kit = Kit::new();
    let mk = |x: Value| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").id();
        let v = t.figure("v", "Value", Format::Integer).id();
        t.sort(v, Direction::Descending).ranked();
        t.row("x").who(who, Who::named("X")).figure(v, Figure::of(x).sort(known(100)));
        t.row("y").who(who, Who::named("Y")).value(v, known(5));
        t.row("z").who(who, Who::named("Z")).value(v, known(3));
        t.build().unwrap().into_model()
    };
    let m = mk(Value::NotRecorded(reason("Fleet unread")));
    assert_eq!(sorted_names(&m, &TableState::default()), ["y", "z", "x"], "a figure that is not reported is not ranked on its hidden sort value");
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    assert!(d.layout.placed.iter().all(|p| p.rank == 0), "an unread contender withholds every rank");
    assert_eq!(shown(&m, &d, "y", "rank"), Some(Shown::Withheld));
    let t_y = row_tip(&m, &d, "y");
    assert!(has_row(&t_y, |r| r.label == "Rank" && matches!(r.value, TipValue::NotApplicable(_))), "{}", rows_said(&t_y));
    let m = mk(Value::NotApplicable(reason("No fleet")));
    let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
    let ranks: Vec<(&str, u32)> = d.layout.placed.iter().map(|p| (p.key.as_str(), p.rank)).collect();
    assert_eq!(ranks, [("y", 1), ("z", 2), ("x", 0)], "a value that does not apply is not a contender");

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let win = t.win_rate("w", "Won\u{2013}lost").id();
    t.row("r").who(who, Who::named("A")).win_rate(win, Value::partial(Fixed::integer(7), reason("Some battles unread"), Bound::Partial), known(1));
    let huge = Value::known(Fixed::integer(i128::MAX / 2 + 1));
    t.row("s").who(who, Who::named("B")).win_rate(win, huge.clone(), huge);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(1400.0, 300.0));
    assert!(!marks_of(placed(&d, "r"), win.index()).iter().any(|k| matches!(k, Mark::Fill { .. })), "a rate the model withholds draws no bar");
    assert_eq!((shown(&m, &d, "r", "w won"), shown(&m, &d, "r", "w rate")), (Some(Shown::Exact), Some(Shown::Missing)), "a partial count is a plain number, and the withheld rate is missing");
    let s = m.rows().position(&RowKey::from("s")).unwrap();
    let f = compose(&m, s, win.index(), None);
    let rate = f.item(Field::Rate).expect("the rate fact");
    assert!(matches!(rate.ratio(), Some(Value::NotApplicable(_))) && rate.fraction().is_none(), "the drawn rate is the model's, not one worked out again: {:?}", rate.ratio());
}

#[test]
fn a_bar_moves_only_between_two_usable_ends() {
    let kit = Kit::new();
    let mk = |hour: i32, a: Figure, b: i64, reveal: Option<i32>| {
        let mut t = TableBuilder::new(hour);
        let who = t.who("c", "Country").id();
        let v = t.figure("v", "Value", Format::Integer).bars().id();
        t.sort(v, Direction::Descending);
        let r = t.row("a").who(who, Who::named("A")).figure(v, a);
        if let Some(h) = reveal {
            r.reveal(h);
        }
        t.row("b").who(who, Who::named("B")).value(v, known(b));
        t.build().unwrap().into_model()
    };
    let fraction = |f: i128| Value::known(Fixed::new(f, 1).unwrap());
    let now = mk(1, Figure::of(known(5)).bar(Value::NotRecorded(reason("Scale unread"))), 10, None);
    let next = mk(2, Figure::of(known(5)).bar(fraction(8)), 10, None);
    let d = draw(&kit, &now, Some(&next), &TableState::default(), body(700.0, 300.0));
    let a = placed(&d, "a");
    let bar = marks_of(a, 2).into_iter().find_map(|k| if let Mark::Fill { rect, .. } = k { Some(*rect) } else { None });
    assert!(bar.is_none_or(|b| b.from == b.to), "a bar with no fraction now does not grow out of zero: {bar:?}");
    let now = mk(1, Figure::of(known(60)), 100, None);
    let next = mk(2, Figure::of(known(100)), 100, Some(5));
    let d = draw(&kit, &now, Some(&next), &TableState::default(), body(700.0, 300.0));
    let bar = behind_bar(placed(&d, "a"), 2);
    assert_eq!(bar.from, bar.to, "a row the next reading does not reveal holds its bar");
}

#[test]
fn what_is_only_painted_is_also_said() {
    let kit = Kit::new();
    let mk = |hour: i32, x: i64| {
        let mut t = TableBuilder::new(hour);
        let who = t.who("c", "Country").id();
        let v = t.figure("v", "Factories", Format::Integer).unit("per day").id();
        let parts = t
            .figure("p", "Balance", Format::Integer)
            .head(HeadGroup::Parts(vec![Part { label: "Short".into(), operator: None, missing: Some(reason("Shortages unread")) }, Part { label: "Over".into(), operator: None, missing: None }].into()))
            .id();
        let shade = t.figure_as("s", "Swing", Format::Integer, Kind::Shaded).id();
        t.sort(v, Direction::Descending).rank_markers().end_note("Counted at noon").end_why("The game counts factories once a day, at noon.");
        for (k, n) in [("x", x), ("y", 20), ("z", 30)] {
            t.row(k).who(who, Who::named(k)).value(v, known(n)).value(parts, known(1)).value(shade, if k == "x" { Value::Zero } else { known(4) });
        }
        t.build().unwrap().into_model()
    };
    let now = mk(1, 10);
    let next = mk(2, 40);
    let d = draw(&kit, &now, Some(&next), &TableState::default(), body(900.0, 400.0));
    let nodes = d.scene.semantics();
    let x = nodes.iter().find(|n| n.role == Role::Row && n.name == "x").expect("row x");
    assert!(x.value.as_ref().is_some_and(|v| v.spoken.contains("up 2")), "a rank arrow is said: {:?}", x.value);
    let head = nodes.iter().find(|n| n.role == Role::ColumnHeader && n.name.starts_with("Factories")).expect("the header");
    assert!(head.name.contains("per day"), "the header's unit is said: {}", head.name);
    let parts = nodes.iter().find(|n| n.role == Role::ColumnHeader && n.name.starts_with("Balance")).expect("the parts header");
    assert!(parts.value.as_ref().is_some_and(|v| v.spoken.starts_with("Short, Not recorded; Over") && !v.spoken.contains("Shortages unread")), "a header part that was not recorded is said as missing data, never by its reason: {:?}", parts.value);
    let scope = crate::layout::foot(&now, &TableState::default()).scope.map(|s| (s.text(), s.note));
    assert_eq!(scope, Some(("Counted at noon \u{b7} per day".to_owned(), Some("The game counts factories once a day, at noon.".to_owned()))), "the end note goes to the frame's foot, which speaks it, with the sorted column's unit, and its reason is the foot's note");
    let cx = kit.cx();
    let zero = marks_of(placed(&d, "x"), 4).into_iter().find_map(|k| if let Mark::Text { ink, text, .. } = k { glyphs(text).contains('0').then_some(*ink) } else { None }).expect("a drawn zero");
    assert_eq!(zero, cx.ink(cx.styles.table.tertiary_ink), "a recorded zero in a shaded column is drawn in the muted ink");
}

fn arb_text() -> impl Strategy<Value = TextValue> {
    prop_oneof![
        4 => "[A-Z][a-z]{1,8}".prop_map(|s| tv(&s)),
        1 => "[A-Z][a-z]{1,8}".prop_map(|s| TextValue::Partial { text: Text::new(s).unwrap(), reason: reason("Name partly read"), bound: Bound::Partial }),
        1 => Just(TextValue::NotRecorded(reason("Name unread"))),
        1 => Just(TextValue::NotApplicable(reason("No name"))),
        1 => Just(TextValue::Pending(reason("Name loading"))),
    ]
}

fn count(v: Value) -> Value {
    match v.measured() {
        Some(m) if m.is_negative() => match &v {
            Value::Partial { reason, bound, .. } => Value::partial(m.abs().unwrap_or(Fixed::ZERO), reason.clone(), *bound),
            _ => Value::known(m.abs().unwrap_or(Fixed::ZERO)),
        },
        _ => v,
    }
}

fn whole_hour(v: Value) -> Value {
    match v.measured() {
        Some(m) => {
            let h = Fixed::integer(60_759_360 + (m.trunc() % 1000).abs());
            match v {
                Value::Partial { reason, bound, .. } => Value::partial(h, reason, bound),
                _ => Value::known(h),
            }
        }
        None => v,
    }
}

#[derive(Clone, Debug)]
struct Every {
    values: Vec<Value>,
    texts: Vec<TextValue>,
    counts: Vec<Option<u32>>,
    lists: (u8, u8, bool, bool),
    absent: (Value, Value),
    notes: (bool, bool, bool),
    declared: bool,
}

fn arb_every() -> impl Strategy<Value = Every> {
    (
        prop::collection::vec(arb_value(), 24),
        prop::collection::vec(arb_text(), 6),
        prop::collection::vec(prop::option::of(0u32..4), 3),
        (0u8..5, 0u8..5, any::<bool>(), any::<bool>()),
        (arb_value(), arb_value()),
        (any::<bool>(), any::<bool>(), any::<bool>()),
        prop::bool::weighted(0.2),
    )
        .prop_map(|(values, texts, counts, lists, absent, notes, declared)| Every { values, texts, counts, lists, absent, notes, declared })
}

fn every_kind(e: &Every) -> TableModel {
    let v = |i: usize| e.values[i].clone();
    let mut t = TableBuilder::new(1);
    let who = t.who("who", "Who").id();
    let fig = t.figure("f", "Fleet", Format::Integer).bars().id();
    let of = t.figure_as("of", "Of", Format::Integer, Kind::OutOf).id();
    let track = t.figure_as("k", "Track", Format::Integer, Kind::Track).id();
    let share = t.figure_as("s", "Share", Format::WholePercent, Kind::Share).id();
    let two = t.figure_as("w2", "Swing", Format::Integer, Kind::TwoWay).id();
    let shade = t.figure_as("sh", "Shade", Format::Number(NumberFormat::new(0).signed()), Kind::Shaded).id();
    let skill = t.figure_as("sk", "Skill", Format::Integer, Kind::Skill).icon(Art::new("icon:skill", "S")).id();
    let text = t.text("t", "Motto").id();
    let flags = if e.declared { t.flags("fl", "Allies").partial(reason("Pacts unread")).id() } else { t.flags("fl", "Allies").id() };
    let icons = t.icons("ic", "Traits").id();
    let gone = t.flags("fa", "Enemies").absent_as(e.absent.0.clone()).id();
    let lost = t.icons("ia", "Ideas").absent_as(e.absent.1.clone()).id();
    let date = t.date("d", "Date").id();
    let rate = t.win_rate("wr", "Won\u{2013}lost").id();
    let status = t.status("st", "Status").id();
    let pair = t.pair("pr", "Battles", Format::Integer, ("Won", "Lost")).id();
    t.scroll_when_narrow();
    let mut figure = Figure::of(v(0)).out_of(v(1));
    if e.notes.0 {
        figure = figure.note("in port").prefix("Fleet").tips(vec![TipLine::value("Ships", v(2), Format::Integer).indent()]);
    }
    let mut person = Who::new(e.texts[0].clone()).art(Art::new("flag:who", "WHO"));
    if e.notes.1 {
        person = person.note("exiled");
    }
    let names = |n: u8, k: usize| (0..usize::from(n)).map(|i| Who::new(e.texts[(k + i) % e.texts.len()].clone())).collect::<Vec<_>>();
    let marks = |n: u8| (0..usize::from(n)).map(|i| Icon { art: Art::new(format!("icon:{i}"), "I"), name: Text::new(format!("Trait {i}")).unwrap(), count: e.counts[i % e.counts.len()] }).collect::<Vec<_>>();
    let r = t
        .row("r")
        .who(who, person)
        .figure(fig, Figure::of(v(3)))
        .figure(of, figure)
        .value(track, v(4))
        .value(share, v(5))
        .value(two, v(6))
        .value(shade, v(7))
        .value(skill, v(8))
        .flags(flags, names(e.lists.0, 1))
        .icons(icons, marks(e.lists.1))
        .date(date, whole_hour(v(9)))
        .win_rate(rate, count(v(10)), count(v(11)))
        .status(status, Status { word: e.texts[4].clone(), mark: StatusMark::Dot, tone: Tone::Positive })
        .pair(pair, v(21), v(22), Vec::new());
    let r = if e.notes.2 { r.text_note(text, e.texts[5].clone(), "draft") } else { r.text(text, e.texts[5].clone()) };
    let r = if e.lists.2 { r } else { r.flags(gone, names(e.lists.0, 2)) };
    if !e.lists.3 {
        r.icons(lost, marks(e.lists.1));
    }
    t.build().unwrap().into_model()
}

fn beside_its_part(row: &TipRow, f: &widget_core::Formatted) -> bool {
    let joined = match &row.value {
        TipValue::Partial { figure, .. } | TipValue::Text(figure) => figure,
        _ => return false,
    };
    f.reason.is_none() && joined.rsplit_once(" of ").is_some_and(|(_, whole)| whole == f.unabbreviated)
}

fn tip_says(row: &TipRow, f: &widget_core::Formatted) -> bool {
    use widget_core::Look;
    let whole_of = |printed: &str| printed.split_once(" of ").is_some_and(|(a, b)| a == f.unabbreviated || b == f.unabbreviated);
    let exact = |printed: &String| printed == &f.unabbreviated || printed.strip_prefix("of ") == Some(f.unabbreviated.as_str()) || whole_of(printed);
    match (&row.value, f.look) {
        (TipValue::Text(joined), Look::NotApplicable) => joined.split_once(" of ").is_some_and(|(part, _)| TipValue::of(f).said() == Some(part)),
        (TipValue::Figure(x), Look::Figure | Look::Zero) => f.reason.is_none() && exact(x),
        (TipValue::Partial { figure, reason, .. }, Look::Figure | Look::Zero) => {
            let figure = figure.strip_prefix("of ").unwrap_or(figure);
            let figure = if f.at_least { figure.strip_prefix(widget_core::format::AT_LEAST).map(str::trim_start).map(str::to_owned).unwrap_or_default() } else { figure.to_owned() };
            (exact(&figure) || figure == "None") && f.reason.as_ref() == Some(reason)
        }
        (TipValue::NotRecorded(r), Look::NotRecorded) | (TipValue::NotApplicable(r), Look::NotApplicable) | (TipValue::Pending(r), Look::Pending) => f.reason.as_ref() == Some(r),
        (TipValue::List(list), Look::Figure | Look::Zero) if f.reason.is_none() => list.more > 0 || list.items.iter().any(|(item, _)| *item == f.unabbreviated || *item == f.drawn),
        (TipValue::Text(list), Look::Figure | Look::Zero) if f.reason.is_none() => {
            let counted = list.rsplit_once(" +").is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            list.split(", ").any(|item| {
                let named = item.split(" +").next().unwrap_or(item);
                named == f.unabbreviated || named == f.drawn || named.split(" \u{d7}").next() == Some(f.drawn.as_str())
            }) || counted || (!f.exact.is_empty() && *list == f.exact)
        }
        _ => false,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn every_drawn_fact_is_spoken_and_copied_and_the_tooltip_gives_what_the_row_cannot_show(e in arb_every()) {
        let kit = Kit::new();
        let m = every_kind(&e);
        let d = draw(&kit, &m, None, &TableState::default(), body(6000.0, 300.0));
        let p = placed(&d, "r");
        let tip = tooltip(&m, &d.layout, &TableTarget::Row(RowKey::from("r"))).unwrap_or_else(|| Tooltip::new("", None, Vec::new(), d.layout.body));
        let read = reading(&m, &d);
        for c in 1..m.columns().len() {
            let key = m.columns()[c].key.clone();
            let out = p.outs.iter().find(|o| o.column == c);
            let drew = out.is_some_and(|o| o.marks.iter().any(|k| !k.is_shown()));
            let whole = out.is_some_and(|o| !o.partial);
            let decorative = m.look(c).kind.decorative();
            let spaced = format!("{key} ");
            let entries: Vec<_> = read.iter().filter(|x| &*x.subject == "r" && (x.fact == *key || x.fact.starts_with(&spaced))).collect();
            prop_assert!(!drew || decorative || !entries.is_empty(), "column {} draws but reports nothing it drew", key);
            let Some(cell) = p.cells().find(|x| x.column == c) else {
                prop_assert!(m.idle(c) || m.unheld(c).is_some(), "column {} is left out though it holds a reading that applies", key);
                let f = compose(&m, 0, c, None);
                for item in f.items() {
                    prop_assert!(read.iter().any(|x| &*x.subject == "r" && x.fact == item.field.name(&key) && x.shown == item.shown()), "{} is left out of the row but must still be read in its state", item.field.name(&key));
                }
                continue;
            };
            let f = compose(&m, 0, c, None);
            let speech = cell.spoken.clone();
            let copied = exact_text(&m, 0, c);
            for x in entries {
                if x.fact.strip_prefix(&spaced).is_some_and(|rest| rest.starts_with("art")) {
                    prop_assert!(!speech.contains("picture not available"), "{}: a missing picture is a placeholder, never a sentence: {}", x.fact, speech);
                    prop_assert!(tip.rows.iter().all(|r| r.label != "Picture"), "{}: nor a tooltip row: {}", x.fact, rows_said(&tip));
                    continue;
                }
                let item = f.items().into_iter().find(|i| i.field.name(&key) == x.fact);
                prop_assert!(item.is_some(), "{} is drawn but is not a fact of the cell", x.fact);
                let item = item.unwrap();
                let t = item.text();
                prop_assert_eq!(x.shown, item.shown(), "{} is drawn in another state than its fact", &x.fact);
                let unread_whole = item.field == Field::Of && t.look.is_missing();
                prop_assert!(unread_whole || speech.contains(&t.spoken), "{} ({:?}) is not spoken: {}", x.fact, t.spoken, speech);
                prop_assert!(copied.contains(&t.spoken), "{} ({:?}) is not copied: {}", x.fact, t.spoken, copied);
                if whole && t.reason.is_none() && !t.look.is_missing() {
                    prop_assert!(!tip.rows.iter().any(|r| r.label == item.label && tip_says(r, t)), "{} ({:?}) is shown whole and repeated in the tooltip: {}", x.fact, t.drawn, rows_said(&tip));
                    continue;
                }
                let listed = matches!(f.shape, crate::facts::Shape::List(ref l) if !l.items.is_empty() && l.items.iter().all(|i| tip.rows.iter().any(|r| tip_says(r, i.text()))));
                let shown_in_the_row = whole && matches!(TipValue::of(t), TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_)) && TipValue::of(t).short().is_none();
                let tipped = shown_in_the_row || tip.rows.iter().any(|r| tip_says(r, t) || (item.field == Field::Of && r.label == item.label && beside_its_part(r, t))) || (tip.title == t.drawn && x.shown == Shown::Exact) || (item.field == Field::Value && x.shown == Shown::Exact && listed);
                prop_assert!(tipped, "{} ({:?}) is not in the tooltip with its state: {}", x.fact, t, rows_said(&tip));
            }
        }
    }
}

struct Atlas {
    placeholder: bool,
}

impl widget_core::art::ArtAtlas for Atlas {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        handle.starts_with("flag:").then_some(scene_marks::ArtId(1))
    }

    fn placeholder(&self, _: scene_marks::ArtId) -> bool {
        self.placeholder
    }
}

#[test]
fn art_that_is_not_shown_is_a_placeholder_and_never_a_sentence() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let allies = t.flags("f", "Allies").id();
    let traits = t.icons("i", "Traits").id();
    t.scroll_when_narrow();
    let brave = Icon { art: Art::new("icon:brave", "BRV"), name: Text::new("Brave").unwrap(), count: None };
    t.row("GER").who(who, Who::named("German Reich").art(Art::new("flag:GER", "GER"))).flags(allies, vec![Who::named("Italy").art(Art::new("flag:ITA", "ITA"))]).icons(traits, vec![brave]);
    let m = t.build().unwrap().into_model();
    for (atlas, flags_shown) in [(Atlas { placeholder: false }, true), (Atlas { placeholder: true }, false)] {
        let cx = kit.cx().with_art(&atlas);
        let state = TableState::default();
        let layout = TableFamily::layout(&m, None, &state, body(1400.0, 300.0), &cx);
        let p = layout.placed(&RowKey::from("GER")).unwrap();
        let read = TableFamily::drawn(&m, &layout);
        let art = |fact: &str| read.iter().find(|x| &*x.subject == "GER" && x.fact == fact).map(|x| x.shown);
        let tip = tooltip(&m, &layout, &TableTarget::Row(RowKey::from("GER"))).unwrap();
        assert_eq!(art("i art 0"), Some(Shown::Missing), "an icon with no picture is shown as missing art");
        assert!(tip.rows.iter().all(|r| r.label != "Picture"), "the tooltip has no picture rows: {}", rows_said(&tip));
        assert!(p.cells().all(|c| !c.spoken.contains("picture not available")), "and speech no picture sentence");
        let flag = (art("c art 0"), art("f art 0"));
        if flags_shown {
            assert_eq!(flag, (None, None), "a flag the atlas holds is not missing");
        } else {
            assert_eq!(flag, (Some(Shown::Missing), Some(Shown::Missing)), "a placeholder flag is shown as missing art");
        }
    }
}

#[test]
fn a_deep_tree_cell_keeps_room_past_its_indent_and_shows_its_missing_state_with_area() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let v = t.figure("v", "Value", Format::Integer).width(Width::Slim).fixed().keep().id();
    let rest = t.text("n", "Note").grow().id();
    let ends = [("a", Value::NotRecorded(reason("Fleet unread"))), ("b", Value::Pending(reason("Fleet loading"))), ("c", Value::NotApplicable(reason("No fleet")))];
    for (chain, end) in &ends {
        for depth in 0..6 {
            let key = format!("{chain}{depth}");
            let r = t.row(&key).figure(v, Figure::of(if depth == 5 { end.clone() } else { known(1) })).label(rest, "Row");
            let r = if depth < 5 { r.open() } else { r };
            if depth > 0 {
                r.parent(&format!("{chain}{}", depth - 1));
            }
        }
    }
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(400.0, 900.0));
    for (chain, end) in &ends {
        let key = format!("{chain}5");
        let p = placed(&d, &key);
        let cell = cell_of(p, v.index()).rect;
        assert!(cell.width() > kit.cx().styles.table.tree_indent * 5.0 + kit.cx().styles.table.cell_pad_x * 2.0, "the column gives its deepest row room past the indent lanes: {cell:?}");
        let area = |r: Rect| r.width() > 0.0 && r.height() > 0.0;
        let inside = |r: Rect| r.x0 >= cell.x0 - 1e-3 && r.x1 <= cell.x1 + 1e-3 && r.y0 >= cell.y0 - 1e-3 && r.y1 <= cell.y1 + 1e-3;
        let marks = marks_of(p, v.index());
        let state = marks.iter().filter_map(|k| match k {
            Mark::Hatch { rect } => Some(*rect),
            Mark::Fill { rect, .. } => Some(rect.from),
            Mark::Text { origin, text, .. } => Some(Rect::new(origin.x, origin.y - text.ascent, origin.x + text.width, origin.y + text.descent)),
            _ => None,
        });
        let state: Vec<Rect> = state.collect();
        assert!(state.iter().all(|r| area(*r)), "{key}: a state mark is emitted at zero width: {state:?}");
        if matches!(end, Value::NotApplicable(_)) {
            assert!(state.is_empty(), "{key}: a child draws no None filler under a field its parent holds: {state:?}");
        } else {
            assert!(state.iter().any(|r| area(*r) && inside(*r)), "{key} ({end:?}): no mark with area inside its cell {cell:?}: {state:?}");
        }
        let shown = reading(&m, &d).into_iter().find(|x| *x.subject == *key && x.fact == "v").map(|x| x.shown);
        assert_eq!(shown, Some(Shown::of(formatted(end, &Format::Integer).look)), "{key}");
    }
}

#[test]
fn a_column_head_is_one_line_and_names_a_distinct_unit_on_hover_and_in_speech() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let fac = t.figure("f", "Factories", Format::Integer).unit("factories").id();
    let pp = t.figure("p", "PP cost", Format::Integer).unit("PP").id();
    let spent = t.figure("s", "Spent", Format::Integer).unit("PP").id();
    t.row("a").who(who, Who::named("Kandor")).value(fac, known(10)).value(pp, known(50)).value(spent, known(25));
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    let head = |key: &str| d.layout.heads.iter().find(|h| &*m.columns()[h.column].key == key).expect("header");
    assert_eq!(glyphs(&head("f").text), "Factories");
    assert_eq!(glyphs(&head("p").text), "PP cost");
    assert_eq!(glyphs(&head("s").text), "Spent (PP)", "a distinct unit is said on the head's one line where it fits");
    assert!(d.layout.heads.iter().all(|h| (h.rect.height() - kit.styles.table.column_head_height).abs() < 0.5), "every head is one line: no unit line under it");
    let tip = |key: &str| crate::tooltip(&m, &d.layout, &TableTarget::Head(key.into())).map(|t| t.title);
    assert_eq!(tip("s"), None, "a head that says its unit needs no hover");
    assert_eq!(tip("f"), None, "a unit the label already says needs no hover");
    let nodes = d.scene.semantics();
    let fac_node = nodes.iter().find(|n| n.role == Role::ColumnHeader && n.name.starts_with("Factories")).expect("factories header");
    assert_eq!(fac_node.name, "Factories");
    let spent_node = nodes.iter().find(|n| n.role == Role::ColumnHeader && n.name.starts_with("Spent")).expect("spent header");
    assert!(spent_node.name.contains("PP"), "distinct unit is kept in header semantics: {}", spent_node.name);

    let mut t = TableBuilder::new(1);
    let who = t.who("c", "Country").id();
    let cost = t.figure("k", "Cost", Format::Integer).unit("Industrial Capacity").id();
    t.sort(cost, Direction::Descending);
    t.row("a").who(who, Who::named("Kandor")).value(cost, known(10));
    let m = t.build().unwrap().into_model();
    let arrow = kit.styles.table.sort_arrow_width;
    for w in [900.0, 260.0, 200.0] {
        let d = draw(&kit, &m, None, &TableState::default(), body(w, 300.0));
        let head = d.layout.heads.iter().find(|h| h.column == cost.index()).expect("header");
        let (x0, x1) = (head.rect.x0, head.rect.x1);
        let glyph = (head.arrow_x - arrow / 2.0, head.arrow_x + arrow / 2.0);
        assert!(glyph.0 >= x0 - 0.5, "at {w} px the sort arrow {glyph:?} starts outside its column {x0}");
        assert!(head.x >= glyph.1 - 0.5 && head.x + head.text.width <= x1 + 0.5, "at {w} px {:?} at {} meets the sort arrow {glyph:?} or leaves its column ending {x1}", glyphs(&head.text), head.x);
    }
}

#[test]
fn empty_table_draws_sentence_and_hides_column_headers() {
    let kit = Kit::new();
    let mut t = TableBuilder::new(1);
    t.text("d", "Date").id();
    t.text("b", "Battle").id();
    t.empty("No land battles yet at this date.", None);
    let m = t.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == Role::Status && n.name == "No land battles yet at this date."), "empty table states why: {nodes:?}");
    assert!(!nodes.iter().any(|n| n.role == Role::ColumnHeader), "empty table does not draw empty column headers: {nodes:?}");

    let mut t = TableBuilder::new(1);
    t.text("d", "Date").id();
    t.unavailable("Kandor has no navy at this date.");
    let m = t.build().unwrap().into_model();
    assert!(matches!(m.body(), Some(widget_core::Body::NotApplicable { .. })));
    let d = draw(&kit, &m, None, &TableState::default(), body(900.0, 300.0));
    let said: Vec<String> = d.scene.semantics().into_iter().filter(|n| n.role == Role::Status).map(|n| n.name).collect();
    assert_eq!(said, [widget_core::body::NOTHING_SHOWN], "a table that does not apply says the family's empty sentence, never data missing");
}
