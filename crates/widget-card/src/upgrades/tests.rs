use std::sync::Arc;

use widget_core::{Bound, Fixed, Reason, TextValue, Value};
use widget_models::upgrades::{Branch, Held, Lead, Tree, Upgrade, Work};

use super::{State, latest, state};

fn reason(text: &str) -> Reason {
    Reason::new(text).unwrap()
}

fn hour(n: i128) -> Value {
    Value::known(Fixed::integer(n))
}

fn upgrade(key: &str, levels: u32, held: Held, work: Option<Work>) -> Upgrade {
    Upgrade { key: Arc::from(key), name: TextValue::NotRecorded(reason("unnamed")), art: None, levels, held, work }
}

fn work(level: i128) -> Work {
    Work { level: hour(level), done: hour(6), cost: hour(22), left: hour(16), started: hour(100), unit: Arc::from("Days") }
}

#[test]
fn a_medallion_is_held_quiet_waking_or_missing_by_its_levels_its_work_and_the_agency() {
    let held = Held::Levels(vec![hour(10)]);
    let none = Held::Levels(Vec::new());
    assert_eq!(state(&upgrade("a", 2, held.clone(), None), true), State::Held);
    assert_eq!(state(&upgrade("a", 2, held, Some(work(2))), true), State::Held, "a later level in progress keeps the medallion lit");
    assert_eq!(state(&upgrade("a", 2, none.clone(), Some(work(1))), true), State::Waking, "a first level in progress half-wakes it");
    assert_eq!(state(&upgrade("a", 2, none.clone(), None), true), State::Quiet);
    assert_eq!(state(&upgrade("a", 2, none, Some(work(1))), false), State::Quiet, "an agency not created shows nothing taken or worked on");
    assert_eq!(state(&upgrade("a", 2, Held::NotRecorded(reason("levels not read")), None), true), State::Missing);
}

#[test]
fn the_latest_upgrade_is_the_level_reached_last_and_an_upper_bound_counts_at_its_bound() {
    let late = Value::partial(Fixed::integer(300), reason("seen late"), Bound::Partial);
    let branch = |key: &str, upgrades| Branch { key: Arc::from(key), name: TextValue::NotRecorded(reason("unnamed")), upgrades };
    let tree = Tree {
        lead: Lead { flag: None, name: TextValue::NotRecorded(reason("unnamed")), sub: TextValue::NotRecorded(reason("unnamed")), status: None, figures: Vec::new(), work: None },
        branches: Ok(vec![
            branch("intel", vec![upgrade("a", 3, Held::Levels(vec![hour(10), hour(200)]), None), upgrade("b", 1, Held::NotRecorded(reason("not read")), None)]),
            branch("ops", vec![upgrade("c", 1, Held::Levels(vec![late]), None), upgrade("d", 1, Held::Levels(Vec::new()), Some(work(1)))]),
        ]),
    };
    let at = latest(&tree).expect("a level was reached");
    assert_eq!((at.branch, at.upgrade, at.level), (1, 0, 0));
}

#[test]
fn each_upgrade_can_be_pointed_at_even_when_a_branch_outgrows_one_line() {
    use scene_marks::Rect;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
    use widget_core::model::Spec;
    use widget_core::testing::MonoMeasure;
    use widget_core::{Ctx, Family};
    use widget_models::upgrades::UpgradesModel;

    let styles = FamilyStyles::at(Scale::ONE);
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let measure = MonoMeasure { em: 0.55 };
    let cx = Ctx::new(&tokens, &styles, &measure, 0);
    let name = TextValue::NotRecorded(reason("unnamed"));
    let tree = Tree {
        lead: Lead { flag: None, name: name.clone(), sub: name.clone(), status: None, figures: Vec::new(), work: None },
        branches: Ok(vec![Branch {
            key: "intel".into(),
            name,
            upgrades: (0..12).map(|i| upgrade(&format!("u{i}"), 1, Held::Levels(Vec::new()), None)).collect(),
        }]),
    };
    let model = UpgradesModel { hour: 0, tree: Spec(tree) };
    for width in [200.0, 330.0, 600.0, 1500.0] {
        let layout = super::Upgrades::layout(&model, None, &Default::default(), Rect::from_size(0.0, 0.0, width, 400.0), &cx);
        let row = &layout.rows[0];
        assert_eq!(row.slots.len(), 12);
        let right = row.tally.map_or(width, |t| t.x0);
        for slot in &row.slots {
            assert!(slot.hit.x0 >= row.label.x1 && slot.hit.x1 <= right, "{width} wide: {:?} beside the branch label and before the tally at {right}", slot.hit);
            assert!(slot.hit.y1 <= layout.extent);
        }
        for pair in row.slots.windows(2) {
            let (a, b) = (pair[0].hit, pair[1].hit);
            assert!(a.x1 <= b.x0 || a.y1 <= b.y0, "one hover target per upgrade");
        }
    }
}

#[test]
fn the_agency_card_and_its_dock_repeat_nothing_the_lead_prints_whole() {
    use scene_marks::Rect;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
    use widget_core::model::Cell;
    use widget_core::testing::MonoMeasure;
    use widget_core::{Ctx, Family, Format, Text};
    use widget_models::upgrades::{Figure, UpgradesModel};

    use super::{Upgrades, UpgradesTarget, tooltip};

    let styles = FamilyStyles::at(Scale::ONE);
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let measure = MonoMeasure { em: 0.55 };
    let cx = Ctx::new(&tokens, &styles, &measure, 0);
    let known = |s: &str| TextValue::Known(Text::new(s).unwrap());
    let model = |name: &str| {
        let figures = vec![
            Figure { label: Arc::from("Counter Intelligence"), value: Cell::Value(Value::known(Fixed::new(650, 2).unwrap())), of: None, format: Format::Amount, compact: false },
            Figure { label: Arc::from("Operatives"), value: Cell::Value(hour(4)), of: Some(Cell::Value(hour(4))), format: Format::Integer, compact: true },
        ];
        let branch = Branch { key: Arc::from("intel"), name: known("Intelligence"), upgrades: vec![Upgrade { key: Arc::from("air"), name: known("Air Force Department"), art: None, levels: 1, held: Held::Levels(vec![hour(1000)]), work: None }] };
        let lead = Lead { flag: None, name: known(name), sub: known("United Kingdom"), status: None, figures, work: Some(reason("the upgrade in progress was not read")) };
        UpgradesModel { hour: 2000, tree: widget_core::model::Spec(Tree { lead, branches: Ok(vec![branch]) }) }
    };
    let short = model("MI6");
    let wide: (f32, Option<&str>, Vec<&str>) = (1300.0, None, Vec::new());
    let standard = (400.0, None, vec!["Upgrade In Progress"]);
    let compact = (300.0, Some("United Kingdom"), vec!["Counter Intelligence", "Upgrade In Progress"]);
    for (width, sub, adds) in [wide, standard, compact] {
        let layout = Upgrades::layout(&short, None, &Default::default(), Rect::from_size(0.0, 0.0, width, 400.0), &cx);
        let card = tooltip(&short, &layout, &UpgradesTarget::Lead).expect("the lead has a card");
        let lines: Vec<String> = card.lines().into_iter().map(|r| r.label).collect();
        assert!(card.title_seen && card.sub.as_deref() == sub && lines == adds, "{width} wide: the card says only what the lead leaves out, {sub:?} and {adds:?}: {card:?}");
        if sub.is_none() && adds.is_empty() {
            assert_ne!(Upgrades::resting(&short, &layout, &Default::default()), Some(UpgradesTarget::Lead), "{width} wide: a card that adds nothing is never docked");
        }
    }
    let long = model(&"Secret Intelligence Service ".repeat(4));
    let layout = Upgrades::layout(&long, None, &Default::default(), Rect::from_size(0.0, 0.0, 400.0, 400.0), &cx);
    let card = tooltip(&long, &layout, &UpgradesTarget::Lead).unwrap();
    assert!(card.adds() && !card.title_seen, "a name the lead cuts is said whole on its card: {card:?}");
}
