use std::sync::Arc;

use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue, Value, ValueKind};

use crate::bind::{Bind, BindError, Parts, project};
use crate::model::{Form, col};

fn known(v: i64) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::from(v))))
}

fn not_recorded(why: &str) -> Cell {
    Cell::Value(Value::NotRecorded(Reason::new(why).unwrap()))
}

fn name(n: &str) -> Cell {
    Cell::Text(TextValue::from_option(Some(n), Reason::new("no name").unwrap()))
}

fn army() -> Table {
    let mut t = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("battalions", "Battalions"),
        Column::new("part:infantry", "Infantry").paint(Paint::Series(0)),
        Column::new("part:armor", "Armor").paint(Paint::Series(1)),
    ]);
    let rows = [
        ("GER", "German Reich", known(200), known(150), known(50)),
        ("SOV", "Soviet Union", known(180), not_recorded("Part breakdown unavailable"), not_recorded("Part breakdown unavailable")),
        ("ITA", "Italy", not_recorded("Battalions not recorded at this hour"), not_recorded("x"), not_recorded("x")),
        ("FRA", "France", known(180), known(100), known(80)),
    ];
    for (key, n, total, a, b) in rows {
        t.push(RowKey::from(key), vec![name(n), Cell::Paint(Paint::Series(2)), Cell::Empty, total, a, b]).unwrap();
    }
    t
}

fn keys(model: &crate::model::BarsModel) -> Vec<&str> {
    model.rows.rows().iter().map(|r| r.key.as_str()).collect()
}

fn drawn(model: &crate::model::BarsModel) -> Vec<&str> {
    let t = &model.rows;
    crate::layout::drawn_rows(t, &crate::layout::Cols::of(t), model.spec.0.top, model.spec.0.followed.as_ref()).into_iter().map(|i| t.rows()[i].key.as_str()).collect()
}

fn kind(model: &crate::model::BarsModel, key: &str, column: &str) -> ValueKind {
    let row = model.rows.position(&RowKey::from(key)).unwrap();
    model.rows.cell(row, model.rows.column(column).unwrap()).value().unwrap().kind()
}

#[test]
fn bars_over_country_rows_carry_each_rows_tag_and_a_requested_absent_tag() {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("tag", "tag"), Column::new("battalions", "Battalions")]);
    t.push(RowKey::from("KRR#0"), vec![name("Korr"), Cell::Paint(Paint::Series(0)), Cell::Empty, name("KRR"), known(20)]).unwrap();
    t.push(RowKey::from("VXX#3"), vec![name("Vexx"), Cell::Paint(Paint::Series(1)), Cell::Empty, name("VXX#3"), known(10)]).unwrap();
    let mut bind = Bind::race("battalions");
    bind.only = Some(vec![RowKey::from("KRR"), RowKey::from("VXX"), RowKey::from("QRR")]);
    let model = project(&bind, &t, 1).unwrap();
    let country = |key: &str| {
        let row = model.rows.position(&RowKey::from(key)).unwrap();
        model.rows.cell(row, model.rows.column(col::COUNTRY).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
    };
    assert_eq!(country("KRR#0").as_deref(), Some("KRR"));
    assert_eq!(country("VXX#3").as_deref(), Some("VXX"), "a slot-qualified tag selects its bare tag");
    assert_eq!(country("QRR").as_deref(), Some("QRR"), "a requested country with no row still selects it");
    let plain = project(&Bind::race("battalions"), &army(), 1).unwrap();
    let c = plain.rows.column(col::COUNTRY).unwrap();
    assert!((0..plain.rows.len()).all(|i| matches!(plain.rows.cell(i, c), Cell::Empty)), "rows of a dataset without tags are not countries");
}

#[test]
fn a_race_orders_by_value_then_name_and_keeps_missing_rows_last_as_missing() {
    let mut bind = Bind::race("battalions");
    bind.ranks = true;
    let model = project(&bind, &army(), 300).unwrap();
    assert_eq!(model.hour, 300);
    assert_eq!(model.spec.0.form, Form::Race);
    assert_eq!(keys(&model), ["GER", "FRA", "SOV", "ITA"]);
    assert_eq!(kind(&model, "ITA", col::VALUE), ValueKind::NotRecorded);
    let rank = model.rows.column(col::RANK).unwrap();
    let ranks = |model: &crate::model::BarsModel| (0..model.rows.len()).map(|i| model.rows.cell(i, rank).int()).collect::<Vec<_>>();
    assert_eq!(ranks(&model), [None, None, None, None], "Italy's unread total could outrank anyone, so no rank is exact");
    assert!(model.spec.0.unranked.is_some());
    let read = project(&bind, &army_read(), 300).unwrap();
    assert_eq!(ranks(&read), [Some(1), Some(2), Some(2), Some(4)], "with every contender read, ties share a rank");
    let label = &model.rows.columns()[model.rows.column(col::VALUE).unwrap()].label;
    assert_eq!(&**label, "Battalions");
}

#[test]
fn top_keeps_the_leaders_and_a_followed_country_beyond_them() {
    let mut bind = Bind::race("battalions");
    bind.top = Some(2);
    assert_eq!(drawn(&project(&bind, &army(), 0).unwrap()), ["GER", "FRA"]);
    bind.followed = Some(RowKey::from("ITA"));
    let model = project(&bind, &army(), 0).unwrap();
    assert_eq!(drawn(&model), ["GER", "FRA", "ITA"]);
    assert_eq!(keys(&model).len(), army().len(), "the model holds every ranked row, so a page with room can draw more of them");
    assert_eq!(model.spec.0.top, Some(2), "and the Top a tile draws");
    assert_eq!(model.spec.0.counted, Some((2, u32::try_from(army().len()).unwrap())), "but it keeps the Top and how many rows it was cut from, for the foot");
    assert_eq!(model.spec.0.followed, Some(RowKey::from("ITA")));
    bind.followed = Some(RowKey::from("SOV"));
    bind.ranks = true;
    let model = project(&bind, &army(), 0).unwrap();
    assert_eq!(drawn(&model), ["GER", "FRA", "SOV"]);
    let rank = model.rows.column(col::RANK).unwrap();
    let sov = |model: &crate::model::BarsModel| model.rows.position(&RowKey::from("SOV")).unwrap();
    assert_eq!(model.rows.cell(sov(&model), rank).int(), None, "Italy is unread, so even the followed row's rank is withheld");
    let model = project(&bind, &army_read(), 0).unwrap();
    assert_eq!(model.rows.cell(sov(&model), rank).int(), Some(2), "a followed row beyond the top keeps its true rank");

    bind.followed = Some(RowKey::from("SPR"));
    bind.followed_who = Some(crate::model::Who::new(TextValue::from_option(Some("Nationalist Spain"), Reason::new("no name").unwrap()), Paint::Series(4)).art(widget_core::Art::new("flag:SPR", "Nationalist Spain")));
    let model = project(&bind, &army(), 0).unwrap();
    let spain = model.rows.position(&RowKey::from("SPR")).expect("the followed country with no row is still shown");
    assert_eq!(model.rows.cell(spain, model.rows.column(col::NAME).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Nationalist Spain"), "the followed row is named, never by its tag");
    assert!(model.rows.cell(spain, model.rows.column(col::ART).unwrap()).art().is_some(), "the followed row keeps its flag");
    assert_eq!(kind(&model, "SPR", col::VALUE), ValueKind::NotRecorded, "its figure is not recorded, never zero");
}

#[test]
fn a_top_is_not_filled_with_zeros_and_a_nameless_row_never_wins_a_tie() {
    let unnamed = Cell::Text(TextValue::NotRecorded(Reason::new("no localisation key names ZZD").unwrap()));
    let table = |rows: &[(&str, Cell, i64)]| {
        let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions")]);
        for (key, n, v) in rows {
            t.push(RowKey::from(*key), vec![n.clone(), Cell::Paint(Paint::Series(0)), Cell::Empty, known(*v)]).unwrap();
        }
        t
    };
    let first_hour = table(&[("ZZD#1", unnamed.clone(), 0), ("KQA#2", name("Korr"), 0), ("KQB#3", name("Vexx"), 0), ("KQC#4", name("Qarr"), 5)]);
    let mut bind = Bind { ranks: true, ..Bind::race("battalions") };
    assert_eq!(keys(&project(&bind, &first_hour, 1).unwrap()), ["KQC#4", "KQA#2", "KQB#3", "ZZD#1"], "every row is listed without a top, and the nameless one loses the tie at zero");
    bind.top = Some(3);
    assert_eq!(keys(&project(&bind, &first_hour, 1).unwrap()), ["KQC#4"], "with nothing below zero, a zero is none and holds no place in a top");
    let navies = table(&[("ZZD#1", name("Zedd"), 0), ("KQA#2", name("Korr"), 4), ("KQB#3", name("Vexx"), 0), ("KQC#4", name("Qarr"), 5)]);
    let one = Bind { top: Some(1), summed: true, ..bind.clone() };
    let m = project(&one, &navies, 1).unwrap();
    assert_eq!(m.spec.0.counted, Some((1, 2)), "a top counts the countries that hold any, never those at zero: Top 1 Of 2");
    bind.followed = Some(RowKey::from("KQB#3"));
    assert_eq!(keys(&project(&bind, &first_hour, 1).unwrap()), ["KQC#4", "KQB#3"], "a followed country at zero is still shown");
    bind.followed = None;
    let signed = table(&[("ZZD#1", unnamed, 0), ("KQA#2", name("Korr"), 0), ("KQB#3", name("Vexx"), -2), ("KQC#4", name("Qarr"), 5)]);
    assert_eq!(keys(&project(&bind, &signed, 1).unwrap()), ["KQC#4", "KQA#2", "ZZD#1"], "above a value below zero, zero is a place");

    let mut balance = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("received", "Received"), Column::new("sent", "Sent")]);
    for (key, n, received, sent) in [("KQA#2", "Korr", 0, 0), ("KQB#3", "Vexx", 0, 6), ("KQC#4", "Qarr", 4, 0)] {
        balance.push(RowKey::from(key), vec![name(n), Cell::Paint(Paint::Series(0)), Cell::Empty, known(received), known(sent)]).unwrap();
    }
    let paired = Bind { top: Some(3), ..Bind::paired("received", "sent") };
    assert_eq!(keys(&project(&paired, &balance, 1).unwrap()), ["KQC#4", "KQB#3"], "a pair keeps a country that only sent: zero on the ranked side is a fact while the other side holds a value");

    let at_least = |v: i64| Cell::Value(Value::partial(Fixed::integer(i128::from(v)), Reason::new("2 days unread").unwrap(), widget_core::Bound::AtLeast));
    let mut bounded = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("received", "Received"), Column::new("sent", "Sent")]);
    for (key, n, received, sent) in [("KQA#2", "Korr", 0, 0), ("KQB#3", "Vexx", 0, 2), ("KQC#4", "Qarr", 4, 0), ("KQD#5", "Abba", 0, 6)] {
        bounded.push(RowKey::from(key), vec![name(n), Cell::Paint(Paint::Series(0)), Cell::Empty, at_least(received), at_least(sent)]).unwrap();
    }
    assert_eq!(keys(&project(&paired, &bounded, 1).unwrap()), ["KQC#4", "KQD#5", "KQB#3"], "a lower bound of zero on both sides holds no place, and rows tied on the ranked side follow the other side before the name");
    let race = Bind { top: Some(3), ..Bind::race("received") };
    assert_eq!(keys(&project(&race, &bounded, 1).unwrap()), ["KQC#4"], "a race keeps no row known only to be at least zero");
    let followed = Bind { top: Some(3), followed: Some(RowKey::from("KQA#2")), ..Bind::race("received") };
    let empty = |t: &Table| {
        let m = project(&followed, t, 1).unwrap();
        (keys(&m).len(), m.spec.0.empty.clone().map(|e| (e.label().to_owned(), e.why().map(ToString::to_string))))
    };
    let received = |value: Cell| {
        let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("received", "Received")]);
        for (key, n) in [("KQA#2", "Korr"), ("KQB#3", "Vexx")] {
            t.push(RowKey::from(key), vec![name(n), Cell::Paint(Paint::Series(0)), Cell::Empty, value.clone()]).unwrap();
        }
        t
    };
    assert_eq!(empty(&received(known(0))), (0, Some(("No Country Above Zero".to_owned(), None))), "with no row holding a place, the followed one included, the top says so instead of a lone zero");
    assert_eq!(empty(&received(at_least(0))), (0, Some(("Nothing Seen".to_owned(), Some("2 days unread".to_owned())))), "a top of lower bounds of zero says what is known and why");
}

fn army_read() -> Table {
    let mut t = army();
    let (ita, total) = (t.position(&RowKey::from("ITA")).unwrap(), t.column("battalions").unwrap());
    t.set(ita, total, known(10));
    t
}

#[test]
fn chosen_countries_filter_the_rows_at_read_time_and_keep_each_requested_tag() {
    let mut bind = Bind::race("battalions");
    bind.only = Some(vec![RowKey::from("SOV"), RowKey::from("ITA"), RowKey::from("JAP")]);
    let model = project(&bind, &army(), 0).unwrap();
    assert_eq!(keys(&model), ["SOV", "ITA", "JAP"], "a requested country with no row at this hour stays, as not recorded");
    assert_eq!(kind(&model, "JAP", col::VALUE), ValueKind::NotRecorded);
    bind.only = Some(vec![RowKey::from("JAP")]);
    let alone = project(&bind, &army(), 0).unwrap();
    assert_eq!(keys(&alone), ["JAP"], "a selection with no reading is not an empty live picture");
    assert_eq!(kind(&alone, "JAP", col::VALUE), ValueKind::NotRecorded);
    let shares = Bind { only: Some(vec![RowKey::from("GER"), RowKey::from("JAP")]), ..Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))) };
    let mix = project(&shares, &army(), 0).unwrap();
    assert_eq!(keys(&mix), ["GER", "JAP"]);
    assert_eq!(kind(&mix, "JAP", col::WHOLE), ValueKind::NotRecorded);
}

#[test]
fn an_always_shown_country_beyond_the_top_is_laid_out_whatever_room_the_panel_has() {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("part:infantry", "Infantry"), Column::new("part:armor", "Armor"), Column::new("sent", "Sent")]);
    for n in 0..40i64 {
        let key = format!("C{n:02}");
        t.push(RowKey::from(key.as_str()), vec![name(&key), Cell::Paint(Paint::Series(0)), Cell::Empty, known(1000 - n * 10), known(600 - n * 6), known(400 - n * 4), known(n)]).unwrap();
    }
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
    let text = widget_core::testing::MonoMeasure { em: 0.55 };
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 0);
    let forms = [("Race", Bind { ranks: true, ..Bind::race("battalions") }), ("Mix", Bind::shares("battalions", Parts::Prefix(Arc::from("part:")))), ("Butterfly", Bind::paired("battalions", "sent"))];
    for (form, bind) in forms {
        let bind = Bind { top: Some(10), followed: Some(RowKey::from("C38")), ..bind };
        let model = project(&bind, &t, 0).unwrap();
        assert_eq!(drawn(&model).len(), 11, "{form}: the top ten and the followed country");
        if form == "Race" {
            let rank = model.rows.cell(model.rows.position(&RowKey::from("C38")).unwrap(), model.rows.column(col::RANK).unwrap()).int();
            assert_eq!(rank, Some(39), "the followed row keeps its true rank");
        }
        for height in (140..=420).step_by(5) {
            let body = scene_marks::Rect::new(0.0, 0.0, 480.0, height as f32);
            let at_top = <crate::Bars as widget_core::Family>::layout(&model, None, &crate::BarsState::default(), body, &cx);
            for scrolled in [0, 2] {
                let mut state = crate::BarsState::default();
                state.list.scroll = widget_core::list::Scroll::new(at_top.tops[scrolled].0);
                let layout = <crate::Bars as widget_core::Family>::layout(&model, None, &state, body, &cx);
                let shown: Vec<&str> = layout.visible.iter().map(|p| p.key.as_str()).collect();
                assert_eq!(shown.last(), Some(&"C38"), "{form} at {height} px, {scrolled} rows scrolled: the Always Show country is drawn last, below the rows in sight: {shown:?}");
                let spain = layout.placed(&RowKey::from("C38")).unwrap();
                let bottom = layout.visible.iter().map(|p| p.top + p.height).fold(0.0, f32::max);
                assert!(spain.top >= layout.scroll && spain.top + spain.height <= layout.scroll + layout.window + 0.01, "{form} at {height} px, {scrolled} rows scrolled: the followed row is wholly in the window");
                assert_eq!(spain.top + spain.height, bottom, "{form} at {height} px, {scrolled} rows scrolled: nothing is drawn over or under it");
            }
            let covered = model.rows.rows()[at_top.model_row(at_top.visible.len() - 1)].key.clone();
            let mut state = crate::BarsState::default();
            state.list.keyboard = true;
            state.list.focus = Some(crate::BarTarget::Row(covered.clone()));
            let focused = <crate::Bars as widget_core::Family>::layout(&model, None, &state, body, &cx);
            assert!(focused.placed(&covered).is_some(), "{form} at {height} px: the row the kept country covers shows while it has keyboard focus");
        }
    }
    let race = Bind { ranks: true, top: Some(10), followed: Some(RowKey::from("C38")), ..Bind::race("battalions") };
    let body = scene_marks::Rect::new(0.0, 0.0, 480.0, 420.0);
    let laid = |bind: &Bind| <crate::Bars as widget_core::Family>::layout(&project(bind, &t, 0).unwrap(), None, &crate::BarsState::default(), body, &cx);
    let banded = |layout: &crate::layout::BarsLayout| layout.visible.iter().filter(|p| p.selected.is_some()).map(|p| p.key.as_str().to_owned()).collect::<Vec<_>>();
    let shown = |layout: &crate::layout::BarsLayout| layout.visible.iter().map(|p| p.key.as_str().to_owned()).collect::<Vec<_>>();
    let lit = laid(&race);
    assert_eq!(banded(&lit), ["C38"], "the highlight bands the followed row");
    let plain_bind = Bind { emphasis: false, ..race.clone() };
    let quiet = laid(&plain_bind);
    assert!(banded(&quiet).is_empty(), "with the highlight off no row is banded");
    assert_eq!(shown(&quiet), shown(&lit), "the followed row stays kept in sight");
    let (model, plain) = (project(&race, &t, 0).unwrap(), project(&plain_bind, &t, 0).unwrap());
    assert!(model.spec.0.emphasis && !plain.spec.0.emphasis);
    let rank = |model: &crate::model::BarsModel| model.rows.position(&RowKey::from("C38")).and_then(|row| model.rows.cell(row, model.rows.column(col::RANK).unwrap()).int());
    assert_eq!((rank(&plain), rank(&model)), (Some(39), Some(39)), "and keeps its true rank");
    assert_eq!(value_at(&plain, "C38", col::VALUE), value_at(&model, "C38", col::VALUE), "and its value");
    assert!(!project(&Bind { cues: false, ..race }, &t, 0).unwrap().spec.0.cues, "Rank Changes off reaches the race's model");
}

#[test]
fn a_mix_splits_the_whole_into_its_recorded_parts_and_withholds_unsplit_rows() {
    let bind = Bind::shares("battalions", Parts::Prefix(Arc::from("part:")));
    let model = project(&bind, &army(), 300).unwrap();
    assert_eq!(model.spec.0.form, Form::Shares);
    assert_eq!(keys(&model), ["GER", "FRA", "SOV", "ITA"]);
    let parts: Vec<&str> = model.rows.columns().iter().filter(|c| c.key.starts_with(col::PART)).map(|c| &*c.label).collect();
    assert_eq!(parts, ["Infantry", "Armor"]);
    let ger = model.rows.position(&RowKey::from("GER")).unwrap();
    let infantry = model.rows.columns().iter().position(|c| c.key.starts_with(col::PART) && &*c.label == "Infantry").unwrap();
    assert_eq!(model.rows.cell(ger, infantry).value().and_then(Value::measured), Some(Fixed::integer(150)));
    let sov = model.rows.position(&RowKey::from("SOV")).unwrap();
    assert_eq!(model.rows.cell(sov, infantry).value().unwrap().kind(), ValueKind::NotRecorded);
    assert_eq!(kind(&model, "ITA", col::WHOLE), ValueKind::NotRecorded);
    assert!(model.spec.0.hatched.is_empty(), "no part is hatched unless the bind names it");

    let mut t = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("battalions", "Battalions"),
        Column::new("part:mil", "Military"),
        Column::new("part:mil.damaged", "Damaged Military"),
        Column::new("part:civ", "Civilian"),
    ]);
    t.push(RowKey::from("GER"), vec![name("German Reich"), Cell::Paint(Paint::Series(2)), Cell::Empty, known(100), known(50), known(20), known(30)]).unwrap();
    let bind = Bind { hatched: vec![Arc::from("part:mil.damaged")], ..Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))) };
    let model = project(&bind, &t, 300).unwrap();
    let parts: Vec<(&str, Option<Paint>)> = model.rows.columns().iter().filter(|c| c.key.starts_with(col::PART)).map(|c| (&*c.label, c.paint)).collect();
    assert_eq!(parts, [("Military", Some(Paint::Series(0))), ("Damaged Military", Some(Paint::Series(0))), ("Civilian", Some(Paint::Series(1)))], "a hatched part takes the colour of the part before it and the next part keeps its own");
    assert_eq!(&*model.spec.0.hatched, [Arc::from("part:part:mil.damaged")], "the bind's hatched column is the model's hatched part");
}

#[test]
fn a_hidden_part_leaves_each_bar_and_its_total_and_the_bars_rank_by_what_is_left() {
    let hidden = vec![Arc::from("part:part:infantry")];
    let bind = Bind { hidden: hidden.clone(), ..Bind::race_with_parts("battalions", Parts::Prefix(Arc::from("part:"))) };
    let model = project(&bind, &army(), 0).unwrap();
    assert_eq!(&keys(&model)[..2], ["FRA", "GER"], "France leads once infantry is hidden: 80 armor against 50");
    assert_eq!(value_at(&model, "GER", col::VALUE).measured(), Some(Fixed::integer(50)), "the total counts only what is drawn");
    assert_eq!(value_at(&model, "GER", "part:part:infantry"), &Value::Zero, "the hidden part keeps its column, drawn at nothing");
    assert_eq!(&*model.spec.0.hidden, &hidden[..], "the model names what is hidden, so its legend entry stays");
    let mix = project(&Bind { hidden, ..Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))) }, &army(), 0).unwrap();
    assert_eq!(value_at(&mix, "FRA", col::WHOLE).measured(), Some(Fixed::integer(80)), "a share bar's whole is what is left");

    let kept = i64::try_from(widget_models::bars::parts::SHOWN).unwrap();
    let many: Vec<i64> = (0..kept + 2).map(|i| (kept + 2 - i) * 10).collect();
    let mut columns = vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions")];
    columns.extend((0..many.len()).map(|i| Column::new(format!("part:p{i}").as_str(), format!("P{i}").as_str())));
    let mut t = Table::new(columns);
    let mut cells = vec![name("German Reich"), Cell::Paint(Paint::Series(2)), Cell::Empty, known(many.iter().sum())];
    cells.extend(many.iter().map(|&v| known(v)));
    t.push(RowKey::from("GER"), cells).unwrap();
    let other = Bind { hidden: vec![Arc::from(widget_core::legend_toggle::OTHER_ID)], ..Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))) };
    let model = project(&other, &t, 0).unwrap();
    let left: i64 = many.iter().take(usize::try_from(kept).unwrap()).sum();
    assert_eq!(value_at(&model, "GER", col::WHOLE).measured(), Some(Fixed::integer(left.try_into().unwrap())), "hiding Other takes every part folded into it out of the whole");
    assert_eq!(value_at(&model, "GER", format!("part:part:p{}", kept + 1).as_str()), &Value::Zero, "a folded part is drawn at nothing");
    assert_eq!(value_at(&model, "GER", "part:part:p0").measured(), Some(Fixed::integer(many[0].try_into().unwrap())), "a part kept in its own colour stays");

    let mut cells = vec![name("France"), Cell::Paint(Paint::Series(3)), Cell::Empty, known(300)];
    cells.extend((0..kept).map(|_| known(0)));
    cells.extend([known(150), known(150)]);
    t.push(RowKey::from("FRA"), cells).unwrap();
    for bind in [Bind { top: Some(1), ..other.clone() }, Bind { only: Some(vec![RowKey::from("GER")]), ..other.clone() }] {
        let model = project(&bind, &t, 0).unwrap();
        assert_eq!(value_at(&model, "GER", col::WHOLE).measured(), Some(Fixed::integer(i128::from(left))), "a country outside the chart cannot change which parts Other hides");
    }
    let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
    let styles = scene_style::FamilyStyles::at(scene_style::Scale::ONE);
    let text = widget_core::testing::MonoMeasure { em: 0.55 };
    let cx = widget_core::Ctx::new(&tokens, &styles, &text, 0);
    let legend = |hidden| {
        let bind = Bind { hidden, top: Some(1), ..other.clone() };
        let model = project(&bind, &t, 0).unwrap();
        let body = scene_marks::Rect::new(0.0, 0.0, 640.0, 300.0);
        let layout = <crate::Bars as widget_core::Family>::layout(&model, None, &crate::BarsState::default(), body, &cx);
        widget_core::legend_toggle::ids(&layout.legend.unwrap().1)
    };
    assert_eq!(legend(vec![Arc::from("part:part:p0")]), legend(Vec::new()), "a hidden part keeps its legend entry so it can be restored");
}

#[test]
fn a_missing_column_is_refused_by_name() {
    assert_eq!(project(&Bind::race("manpower"), &army(), 0).unwrap_err(), BindError::Column(Arc::from("manpower")));
}

fn value_at<'a>(model: &'a crate::model::BarsModel, key: &str, column: &str) -> &'a Value {
    let row = model.rows.position(&RowKey::from(key)).unwrap();
    model.rows.cell(row, model.rows.column(column).unwrap()).value().unwrap()
}

#[test]
fn item_r3_13_an_unqualified_selection_of_a_shared_tag_is_refused_by_name() {
    let mut t = army();
    for (key, total) in [("AAA#3", 40), ("AAA#7", 60), ("BBB#2", 30)] {
        t.push(RowKey::from(key), vec![name(key), Cell::Paint(Paint::Series(2)), Cell::Empty, known(total), known(total), known(0)]).unwrap();
    }
    let bind = Bind { only: Some(vec![RowKey::from("AAA"), RowKey::from("BBB")]), ..Bind::race("battalions") };
    let model = project(&bind, &t, 0).unwrap();
    assert_eq!(keys(&model), ["BBB#2", "AAA"], "a tag with one holder resolves to it; a tag with two is not silently given either");
    let refused = value_at(&model, "AAA", col::VALUE);
    assert_eq!(refused.kind(), ValueKind::NotApplicable);
    let why = refused.reason().unwrap().as_str().to_owned();
    assert!(why.contains("AAA#3") && why.contains("AAA#7"), "the refusal names the holders: {why}");
}

#[test]
fn item_r3_14_the_followed_country_is_part_of_the_requested_set() {
    let mut bind = Bind::race("battalions");
    bind.followed = Some(RowKey::from("JAP"));
    let all = project(&bind, &army(), 0).unwrap();
    assert_eq!(kind(&all, "JAP", col::VALUE), ValueKind::NotRecorded, "an always-shown country with no row is shown as not recorded");
    bind.top = Some(2);
    assert_eq!(drawn(&project(&bind, &army(), 0).unwrap()), ["GER", "FRA", "JAP"]);
    let chosen = Bind { only: Some(vec![RowKey::from("GER")]), followed: Some(RowKey::from("SOV")), ..Bind::race("battalions") };
    let model = project(&chosen, &army(), 0).unwrap();
    assert_eq!(keys(&model), ["GER", "SOV"], "a followed country outside the chosen ones stays");
    assert_eq!(kind(&model, "SOV", col::VALUE), ValueKind::Known);
}

#[test]
fn item_r3_15_a_negative_total_keeps_its_number_and_its_partial_reason() {
    let mut t = army();
    let (ger, fra) = (t.position(&RowKey::from("GER")).unwrap(), t.position(&RowKey::from("FRA")).unwrap());
    let total = t.column("battalions").unwrap();
    t.set(ger, total, known(-2));
    t.set(fra, total, Cell::Value(Value::partial(Fixed::integer(-2), Reason::new("two divisions were unreadable").unwrap(), widget_core::Bound::Partial)));
    for bind in [Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))), Bind::stacked("battalions", "part:")] {
        let model = project(&bind, &t, 0).unwrap();
        for key in ["GER", "FRA"] {
            let row = model.rows.position(&RowKey::from(key)).unwrap();
            assert_eq!(value_at(&model, key, col::WHOLE).measured(), Some(Fixed::integer(-2)), "{key}: the signed total is the whole, as a value");
            let parts: Vec<usize> = model.rows.columns().iter().enumerate().filter(|(_, c)| c.key.starts_with(col::PART)).map(|(i, _)| i).collect();
            assert!(parts.iter().all(|&p| model.rows.cell(row, p).value().unwrap().kind() == ValueKind::NotApplicable), "{key}: only the breakdown is withheld");
        }
        let why = value_at(&model, "FRA", col::WHOLE).reason().unwrap().as_str().to_owned();
        assert!(why.contains("two divisions were unreadable"), "the partial total keeps its reason: {why}");
        assert_eq!(keys(&model).last(), Some(&"ITA"), "rows order by their signed totals");
    }
}

#[test]
fn item_r3_16_placeholder_rows_take_part_in_the_ordering() {
    let mut t = army();
    t.push(RowKey::from("ZZZ"), vec![name("Zeta"), Cell::Paint(Paint::Series(2)), Cell::Empty, not_recorded("Battalions not recorded at this hour"), not_recorded("x"), not_recorded("x")]).unwrap();
    let bind = Bind { only: Some(vec![RowKey::from("ZZZ"), RowKey::from("AAA")]), ..Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))) };
    assert_eq!(keys(&project(&bind, &t, 0).unwrap()), ["AAA", "ZZZ"], "two equally missing rows order by display name, then key");
}

fn contenders() -> Table {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions")]);
    t.push(RowKey::from("AAA"), vec![name("Alpha"), Cell::Paint(Paint::Series(1)), Cell::Empty, known(10)]).unwrap();
    t.push(RowKey::from("BBB"), vec![name("Beta"), Cell::Paint(Paint::Series(2)), Cell::Empty, not_recorded("Battalions not recorded at this hour")]).unwrap();
    t
}

#[test]
fn an_unread_contender_withholds_the_rank_it_could_change() {
    let bind = Bind { ranks: true, top: Some(1), ..Bind::race("battalions") };
    let model = project(&bind, &contenders(), 0).unwrap();
    assert_eq!(drawn(&model), ["AAA"], "the known contender is shown");
    let rank = model.rows.column(col::RANK).unwrap();
    assert_eq!(model.rows.cell(0, rank).int(), None, "no exact rank while BBB could outrank it");
    let why = model.spec.0.unranked.as_deref().expect("the ranking is withheld by name");
    assert!(why.contains("1 contender") && why.contains("not recorded"), "{why}");
    assert_eq!(value_at(&model, "AAA", col::VALUE).measured(), Some(Fixed::integer(10)), "the known value stays");
    let full = project(&Bind { ranks: true, ..Bind::race("battalions") }, &army(), 0).unwrap();
    assert!(full.spec.0.unranked.is_some(), "Italy's unread total withholds the army ranking too");
    let mut known_all = contenders();
    known_all.set(1, 3, known(4));
    let ranked = project(&bind, &known_all, 0).unwrap();
    assert_eq!((ranked.rows.cell(0, rank).int(), ranked.spec.0.unranked.clone()), (Some(1), None), "with every contender read, the rank is exact");
}

#[test]
fn a_population_level_refusal_withholds_the_ranking_by_its_own_reason() {
    use crate::bind::{Population, project_population};
    let mut known_all = contenders();
    known_all.set(1, 3, known(4));
    let bind = Bind { ranks: true, top: Some(1), ..Bind::race("battalions") };
    let refused = Population { refused: Some(Reason::new("The population of armies was not read at this hour.").unwrap()), ..Population::default() };
    let model = project_population(&bind, &known_all, &refused, 0).unwrap();
    assert_eq!(model.spec.0.unranked.as_deref(), Some("The population of armies was not read at this hour."));
    let unplaced = Population { unplaced: 3, ..Population::default() };
    let model = project_population(&bind, &known_all, &unplaced, 0).unwrap();
    assert!(model.spec.0.unranked.as_deref().is_some_and(|w| w.contains('3')), "{:?}", model.spec.0.unranked);
}

#[test]
fn a_declared_breakdown_with_no_part_columns_is_a_missing_breakdown() {
    use crate::bind::{Population, project_population};
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions")]);
    t.push(RowKey::from("GER"), vec![name("German Reich"), Cell::Paint(Paint::Series(1)), Cell::Empty, known(12)]).unwrap();
    let model = project(&Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))), &t, 0).unwrap();
    assert!(model.spec.0.unsplit.is_some(), "no part columns: the breakdown is missing, by name");
    assert_eq!(value_at(&model, "GER", col::WHOLE).measured(), Some(Fixed::integer(12)), "the whole stays");
    let refused = Population { breakdown: Some(Reason::new("The composition table is unavailable at this hour.").unwrap()), ..Population::default() };
    let model = project_population(&Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))), &army(), &refused, 0).unwrap();
    assert_eq!(model.spec.0.unsplit.as_deref(), Some("The composition table is unavailable at this hour."), "a breakdown-level refusal arrives as data");
    let partless = Population { breakdown: Some(Reason::new("Fielded manpower is recorded per division, not per unit group.").unwrap()), ..Population::default() };
    let model = project_population(&Bind::race_with_parts("battalions", Parts::Prefix(Arc::from("part:"))), &t, &partless, 0).unwrap();
    assert_eq!(model.spec.0.unsplit.as_deref(), Some("Fielded manpower is recorded per division, not per unit group."), "a split race of a measure without parts says why by name");
}

fn fronts() -> Table {
    let mut t = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("taken", "Taken"),
        Column::new("dealt", "Dealt"),
        Column::new("received", "Received"),
        Column::new("requested", "Requested"),
        Column::new("net", "Net"),
        Column::new("in", "Imported"),
        Column::new("out", "Exported"),
        Column::new("vs.name", "Opponent"),
        Column::new("vs.value", "Their losses"),
    ]);
    let rows = [
        ("KQA", "Ardmoor", [known(40), known(70), known(5), known(8), known(-3), known(2), known(5), name("Bellwick"), known(70)]),
        ("KQB", "Bellwick", [known(90), not_recorded("Losses dealt were not recorded"), known(9), not_recorded("Requests were not read"), known(4), known(6), known(2), name("Ardmoor"), known(40)]),
    ];
    for (key, n, cells) in rows {
        let mut row = vec![name(n), Cell::Paint(Paint::Series(2)), Cell::Empty];
        row.extend(cells);
        t.push(RowKey::from(key), row).unwrap();
    }
    t
}

fn cell<'m>(model: &'m crate::model::BarsModel, key: &str, column: &str) -> &'m Cell {
    let row = model.rows.position(&RowKey::from(key)).unwrap();
    model.rows.cell(row, model.rows.column(column).unwrap())
}

#[test]
fn paired_need_net_and_opponent_measures_bind_two_figures_of_each_row_and_keep_a_missing_one_missing() {
    let paired = project(&Bind::paired("taken", "dealt"), &fronts(), 7).unwrap();
    assert_eq!((paired.spec.0.form, keys(&paired)), (Form::Paired, vec!["KQB", "KQA"]), "a butterfly of two columns, ordered by the left one");
    assert_eq!(kind(&paired, "KQB", col::RIGHT), ValueKind::NotRecorded, "a side not recorded stays missing, never zero");
    let stacked = project(&Bind::stacked_pair("taken", "dealt"), &fronts(), 7).unwrap();
    assert_eq!(stacked.spec.0.form, Form::StackedPair);
    for side in [col::LEFT, col::RIGHT] {
        let header = &stacked.rows.columns()[stacked.rows.column(side).unwrap()].label;
        let want = if &**header == "Taken" { 40 } else { 70 };
        assert_eq!(cell(&stacked, "KQA", side).value().cloned(), Some(Value::known(Fixed::integer(want))), "each side's value sits under its own header ({header})");
    }
    assert_eq!(stacked.spec.0.right_header.as_deref(), Some("Taken"), "the top series is the first named");
    let need = project(&Bind::need("received", "requested"), &fronts(), 7).unwrap();
    assert_eq!((need.spec.0.form, cell(&need, "KQA", col::TARGET).value().cloned()), (Form::Race, Some(Value::known(Fixed::integer(8)))), "a race whose bars carry the need beside them");
    assert_eq!(kind(&need, "KQB", col::TARGET), ValueKind::NotRecorded);
    let net = project(&Bind::net("net", "in", "out"), &fronts(), 7).unwrap();
    assert_eq!((net.spec.0.form, keys(&net)), (Form::Net, vec!["KQB", "KQA"]), "a signed race of the net figure");
    assert_eq!((cell(&net, "KQA", col::IN).value().cloned(), cell(&net, "KQA", col::OUT).value().cloned()), (Some(Value::known(Fixed::integer(2))), Some(Value::known(Fixed::integer(5)))), "with its two flows as the readout");
    let opponents = project(&Bind::opponents("taken", "vs."), &fronts(), 7).unwrap();
    assert_eq!(opponents.spec.0.form, Form::Split);
    assert_eq!((cell(&opponents, "KQA", col::OPP_NAME).text().and_then(TextValue::text).map(|t| t.as_str().to_owned()), cell(&opponents, "KQA", col::OPP_VALUE).value().cloned()), (Some("Bellwick".to_owned()), Some(Value::known(Fixed::integer(70)))), "each row faces its opponent's figure");
    assert!(matches!(project(&Bind::opponents("taken", "them."), &fronts(), 7), Err(BindError::Column(c)) if &*c == "them.value"), "an opponent column the table lacks is refused by name");
}

#[test]
fn bind_detail_populates_the_action_column_for_every_row() {
    let bind = Bind { detail: Some(Arc::from("army:size")), ..Bind::race("battalions") };
    let model = project(&bind, &army(), 5).unwrap();
    for key in ["GER", "SOV", "ITA"] {
        assert_eq!(cell(&model, key, col::ACTION).text().and_then(TextValue::text).map(|t| t.as_str()), Some("army:size"));
    }
    let shares = project(&Bind { detail: Some(Arc::from("army:size")), ..Bind::shares("battalions", Parts::Prefix(Arc::from("part:"))) }, &army(), 5).unwrap();
    assert_eq!(cell(&shares, "GER", col::ACTION).text().and_then(TextValue::text).map(|t| t.as_str()), Some("army:size"));
}

#[test]
fn bound_bars_carry_the_datasets_fact_columns_into_each_rows_hover() {
    let mut t = army();
    let mut columns = t.columns().to_vec();
    columns.push(Column::new("names", "Operatives"));
    columns.push(Column::new("strength", "Strength"));
    let mut with = Table::new(columns);
    for (i, row) in t.rows().iter().enumerate() {
        let mut cells = row.cells.to_vec();
        cells.push(if i == 0 { name("Hans, Greta") } else { Cell::Empty });
        cells.push(if i == 0 { known(1500) } else { not_recorded("unread") });
        with.push(row.key.clone(), cells).unwrap();
    }
    t = with;
    let mut bind = Bind::race("battalions");
    bind.facts = vec![Arc::from("names"), Arc::from("strength")];
    let model = project(&bind, &t, 1).unwrap();
    let at = |key: &str, column: &str| {
        let row = model.rows.position(&RowKey::from(key)).unwrap();
        let c = model.rows.columns().iter().position(|c| &*c.key == column).unwrap();
        model.rows.cell(row, c).clone()
    };
    let labels: Vec<&str> = model.rows.columns().iter().filter(|c| c.key.starts_with(col::FACT)).map(|c| &*c.label).collect();
    assert_eq!(labels, ["Operatives", "Strength"], "each fact column keeps the dataset's label");
    assert_eq!(at("GER", "fact:0"), name("Hans, Greta"));
    assert_eq!(at("GER", "fact:1"), known(1500));
    assert_eq!(at("SOV", "fact:0"), Cell::Empty, "a row with no fact holds nothing for it");
    assert!(matches!(at("SOV", "fact:1"), Cell::Value(Value::NotRecorded(_))), "an unread fact stays unread");
    assert_eq!(model.spec.0.info, None, "a bound view without an information line gives none");
    bind.info = Some(Arc::from("Counted when the game lists a sinking."));
    assert_eq!(project(&bind, &t, 1).unwrap().spec.0.info.as_deref(), Some("Counted when the game lists a sinking."), "a bound view hands its information line to the family");
    bind.facts = vec![Arc::from("nowhere")];
    assert!(matches!(project(&bind, &t, 1), Err(BindError::Column(c)) if &*c == "nowhere"), "a fact column the table lacks is refused by name");
}
