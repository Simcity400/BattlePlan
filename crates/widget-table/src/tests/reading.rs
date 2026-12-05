use widget_core::Shown;
use widget_core::testing::{Expected, KeptKit, Step, expected_facts_hold};

use super::*;

fn one(hour: i32, values: &[(&str, Value)], declared: Option<Reason>, reversed: bool) -> TableModel {
    let mut t = TableBuilder::new(hour);
    let who = t.who("c", "Country").id();
    let mut cols = [("v", "Value"), ("w", "Army")];
    if reversed {
        cols.reverse();
    }
    let ids: Vec<(&str, Col<kind::Figure>)> = cols
        .iter()
        .map(|(k, l)| {
            let c = t.figure(k, l, Format::Integer);
            let c = match (&declared, *k) {
                (Some(r), "w") => c.not_recorded(r.clone()),
                _ => c,
            };
            (*k, c.id())
        })
        .collect();
    if let Some((_, v)) = ids.iter().find(|(k, _)| *k == "v") {
        t.sort(*v, Direction::Descending).ranked();
    }
    for (row, value) in values {
        let mut r = t.row(row).who(who, Who::named(row));
        for (k, id) in &ids {
            r = r.value(*id, if *k == "v" { value.clone() } else { known(1) });
        }
    }
    t.build().unwrap().into_model()
}

fn shown_in(p: &widget_core::Panel<TableFamily>, row: &str, fact: &str) -> Option<Shown> {
    p.drawn().into_iter().find(|d| &*d.subject == row && d.fact == fact).map(|d| d.shown)
}

#[test]
fn independent_facts_hold_on_the_kept_and_the_rebuilt_panel() {
    let kit = Kit::new();
    let refused = super::refused::refused();
    let view = |l: &TableLayout| super::laid_out(l);
    let check = KeptKit::<TableFamily> {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Scoreboard".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "countries".into(), things: "rows".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 0.5, 1.0],
        layout: &view,
        targets: &|_| Vec::new(),
        acted: &|a: &TableState, b: &TableState| (a.sort != b.sort || a.open != b.open).then(|| "sorted or opened".to_owned()),
        refused: &refused,
        seed: 7,
    };
    let size = (700.0, 300.0);
    let step = |m: TableModel| Step { model: Some((widget_core::model::Valid::new(m).unwrap(), None)), revision: 0, size, pokes: Vec::new() };
    let partial = Value::partial(Fixed::integer(5), reason("Ports unread"), Bound::Partial);
    let read = one(1, &[("a", known(5)), ("b", known(3))], None, false);
    let became_partial = one(2, &[("a", partial), ("b", known(3))], None, false);
    let unread = one(2, &[("a", known(5)), ("b", Value::NotRecorded(reason("Fleet unread")))], None, false);
    let declared = || Some(reason("Army not read"));
    let is_partial = |p: &widget_core::Panel<TableFamily>| match shown_in(p, "a", "v") {
        Some(Shown::Exact) => Ok(()),
        other => Err(format!("a's value shown as {other:?}")),
    };
    let withheld = |p: &widget_core::Panel<TableFamily>| {
        let d = p.drawn();
        let dashed = d.iter().any(|x| x.fact == "rank" && x.shown == Shown::Withheld);
        let exact = d.iter().any(|x| x.fact == "rank" && x.shown == Shown::Exact);
        if dashed && !exact { Ok(()) } else { Err(format!("{d:?}")) }
    };
    let missing_after_reverse = |p: &widget_core::Panel<TableFamily>| match (shown_in(p, "a", "w"), shown_in(p, "b", "w")) {
        (Some(Shown::Missing), Some(Shown::Missing)) => Ok(()),
        other => Err(format!("the declared column is shown as {other:?}")),
    };
    let ranked = |p: &widget_core::Panel<TableFamily>| match (shown_in(p, "a", "rank"), shown_in(p, "b", "rank")) {
        (Some(Shown::Exact), Some(Shown::Exact)) => Ok(()),
        other => Err(format!("ranks shown as {other:?}")),
    };
    let facts = [
        Expected { name: "a reading that becomes partial is a plain number", steps: vec![step(read.clone()), step(became_partial)], holds: &is_partial },
        Expected { name: "an unread contender arriving withholds every rank", steps: vec![step(read.clone()), step(unread.clone())], holds: &withheld },
        Expected { name: "the contender read again ranks every row", steps: vec![step(unread), step(read)], holds: &ranked },
        Expected {
            name: "a column declared not recorded reports its cells missing after the columns reverse",
            steps: vec![step(one(1, &[("a", known(5)), ("b", known(3))], declared(), false)), step(one(2, &[("a", known(5)), ("b", known(3))], declared(), true))],
            holds: &missing_after_reverse,
        },
    ];
    assert_eq!(expected_facts_hold(&check, &facts), Ok(()));
}

#[test]
fn every_missing_state_the_reading_reports_changes_the_scene_and_a_partial_one_draws_plain() {
    let kit = Kit::new();
    let at = |v: Value| one(1, &[("a", v)], None, false);
    let exact = draw(&kit, &at(known(5)), None, &TableState::default(), body(700.0, 300.0));
    let five = Fixed::integer(5);
    let states = [
        (Value::partial(five, reason("Ports unread"), Bound::Partial), Shown::Exact),
        (Value::partial(five, reason("Ports unread"), Bound::AtLeast), Shown::Exact),
        (Value::NotRecorded(reason("Fleet unread")), Shown::Missing),
        (Value::Pending(reason("Fleet loading")), Shown::Missing),
        (Value::NotApplicable(reason("No fleet")), Shown::Withheld),
    ];
    for (value, want) in states {
        let m = at(value.clone());
        let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
        let got = TableFamily::drawn(&m, &d.layout).into_iter().find(|x| &*x.subject == "a" && x.fact == "v").map(|x| x.shown);
        assert_eq!(got, Some(want), "{value:?}");
        if matches!(value, Value::Partial { bound: Bound::AtLeast, .. }) {
            assert!(d.layout.order.unranked.is_some(), "{value:?} contends for its rank, so the rank is a dash and the figure stays plain");
        } else if want == Shown::Exact {
            assert_eq!(d.patch, exact.patch, "{value:?} is a plain number and draws what the exact 5 draws");
        } else {
            assert_ne!(d.patch, exact.patch, "{value:?} is reported as {want:?} but draws what the exact 5 draws");
        }
    }
    let mk = |text: TextValue, flags: Option<Reason>| {
        let mut t = TableBuilder::new(1);
        let who = t.who("c", "Country").id();
        let motto = t.text("t", "Motto").id();
        let allies = match flags {
            Some(r) => t.flags("f", "Allies").partial(r).id(),
            None => t.flags("f", "Allies").id(),
        };
        t.row("a").who(who, Who::named("A")).text(motto, text).flags(allies, vec![Who::named("B")]);
        t.build().unwrap().into_model()
    };
    let plain = draw(&kit, &mk(tv("Onward"), None), None, &TableState::default(), body(700.0, 300.0));
    let partial_text = mk(TextValue::Partial { text: Text::new("Onward").unwrap(), reason: reason("Text unread"), bound: Bound::Partial }, None);
    let partial_list = mk(tv("Onward"), Some(reason("Pacts unread")));
    for (m, fact) in [(partial_text, "t"), (partial_list, "f")] {
        let d = draw(&kit, &m, None, &TableState::default(), body(700.0, 300.0));
        let got = TableFamily::drawn(&m, &d.layout).into_iter().find(|x| &*x.subject == "a" && x.fact == fact).map(|x| x.shown);
        assert_eq!(got, Some(Shown::Exact), "{fact}");
        assert_eq!(d.patch, plain.patch, "{fact} is partial in the data and draws exactly what the plain one draws");
    }
}
