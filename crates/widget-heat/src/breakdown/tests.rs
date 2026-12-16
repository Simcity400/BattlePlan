use widget_core::Resolve;
use scene_marks::Fades;
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Codec, Model, Paint, RowKey, Valid};
use widget_core::testing::MonoMeasure;
use widget_core::value::{Bound, Reason};
use widget_core::{Clock, Ctx, Fixed, Format, FrameContent, Mods, Nav, Panel, TextValue, Value};

use crate::breakdown::layout::{BreakdownState, Size};
use crate::breakdown::level::{self, Colour, Memory, Piece, Room, Rules, Step, Tree};
use crate::breakdown::{Breakdown, BreakdownBuilder, BreakdownModel, Detail, DetailCell, DetailColumn, DetailTable, Form, Pair, Who, child_key};

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        widget_frame::install();
        Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

fn plain(name: &str) -> Who {
    Who::plain(name)
}

fn country(name: &str, rgb: u32) -> Who {
    Who::new(TextValue::Known(widget_core::Text::new(name).unwrap()), Paint::Recorded(scene_marks::Color(rgb)))
}

fn spending(hour: i32, land: i64, heavy: i64, air: i64) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(hour, Form::Parts, "Used", Format::Integer);
    b.title("Military Factory Spending").unit("IC").whole(known(land + air)).basis("all");
    b.part("land", plain("Land"), known(land)).title("Land Spending");
    b.child("land", "heavy", plain("Heavy Tank"), known(heavy)).title("Heavy Tank Spending");
    b.child(&child_key("land", "heavy"), "new", plain("New Production"), known(heavy - 100)).title("Heavy Tank New Production");
    b.child(&child_key("land", "heavy"), "conv", plain("Conversions"), known(100)).title("Heavy Tank Conversions");
    b.child("land", "medium", plain("Medium Tank"), known(land - heavy)).title("Medium Tank Spending");
    b.part("air", plain("Air"), known(air)).title("Air Spending");
    b.child("air", "fighter", plain("Fighter"), known(air / 2)).title("Fighter Spending");
    b.child("air", "bomber", plain("Bomber"), known(air - air / 2)).title("Bomber Spending");
    b.build().unwrap()
}

fn light() -> Tokens {
    Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE)
}

fn rules(tokens: &Tokens) -> Rules {
    Rules::of(&FamilyStyles::at(Scale::ONE).breakdown, tokens)
}

fn level_in(m: &BreakdownModel, path: &[Step], opened: &[RowKey], sub_rows: usize) -> level::Level {
    let tokens = light();
    let tree = Tree::of(&m.rows);
    level::level(m, &tree, path, &Memory { colours: &[], opened }, &Room { sub_rows, small: true, rules: rules(&tokens), tokens: &tokens })
}

fn level_of(m: &BreakdownModel, path: &[Step], opened: &[RowKey]) -> level::Level {
    level_in(m, path, opened, 12)
}

fn panel(kit: &Kit, model: Valid<BreakdownModel>, size: (f32, f32)) -> Panel<Breakdown> {
    let cx = kit.cx();
    let mut p = Panel::<Breakdown>::new(FrameContent { title: "Military Factory Spending".into(), ..FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, size);
    p.set_body(widget_core::Body::Picture);
    p.set_model(model, None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    p
}

fn click(p: &mut Panel<Breakdown>, kit: &Kit, piece: &Piece) {
    let cx = kit.cx();
    let at = p.layout().unwrap().anchor(piece).centre();
    let body = p.body_rect().unwrap();
    let at = scene_marks::Point::new(at.x, at.y.max(body.y0));
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let _ = p.release(&cx, at, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
}

fn row(k: &str) -> Piece {
    Piece::Row(RowKey::from(k))
}

fn path_said(p: &Panel<Breakdown>) -> Option<String> {
    let below_header = p.body_rect().map_or(0.0, |b| b.y0);
    p.semantics().into_iter().filter(|n| n.bounds.y0 >= below_header).filter_map(|n| n.value.map(|v| v.printed)).find(|v| v.contains('\u{203a}'))
}

#[test]
fn a_part_at_two_thirds_opens_in_its_place_and_closes_only_below_sixty_two_percent() {
    let open = level_of(&spending(10, 700, 400, 300), &[], &[]);
    assert!(open.parts[0].open, "Land at 70% shows its parts in its place");
    let land: Vec<String> = open.parts[0].own.iter().map(|o| o.name.clone()).collect();
    assert_eq!(land, ["Heavy Tank", "Medium Tank"]);
    assert_eq!(open.opened, [RowKey::from("land")]);
    let between = spending(10, 640, 400, 360);
    assert!(level_of(&between, &[], &[RowKey::from("land")]).parts[0].open, "at 64% a part already open stays open");
    assert!(!level_of(&between, &[], &[]).parts[0].open, "at 64% a closed part stays closed");
    assert!(!level_of(&spending(10, 610, 400, 390), &[], &[RowKey::from("land")]).parts[0].open, "below 62% it closes");
}

#[test]
fn an_open_parts_own_parts_take_lightness_steps_of_its_colour_never_a_siblings_hue() {
    let tokens = light();
    let colours = rules(&tokens).colours;
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.whole(known(1000));
    b.part("big", plain("Big"), known(900));
    for i in 0..colours + 2 {
        b.child("big", &format!("k{i}"), plain(&format!("Kid {i}")), known(100 - i64::try_from(i).unwrap()));
    }
    b.part("small", plain("Small"), known(100));
    let m = b.build().unwrap();
    let l = level_in(&m, &[], &[], colours * 3);
    let big = &l.parts[0];
    assert!(big.open, "Big at 90% opens across the level");
    let steps = level::shades(big.colour, rules(&tokens), &tokens).len();
    let rows: Vec<&level::Shown> = big.own.iter().filter(|o| matches!(o.piece, Piece::Row(_))).collect();
    assert!(rows.len() > steps, "more parts than steps are named: {} of {steps}", rows.len());
    for (n, o) in rows.iter().enumerate() {
        assert_eq!(o.colour, big.colour, "{} is drawn in Big's own hue, never a sibling's", o.name);
        assert_eq!(o.shade.map(|s| usize::from(s.step)), Some(n % steps), "{} takes a step of Big's colour", o.name);
    }
    assert!(rows.windows(2).all(|w| w[0].shade != w[1].shade), "neighbours never share a step");
}

#[test]
fn fewer_own_parts_than_steps_spread_across_the_steps_the_nearest_first() {
    assert_eq!(level::spread(1, 4), [0]);
    assert_eq!(level::spread(2, 4), [0, 3], "two parts take the nearest step and the farthest");
    assert_eq!(level::spread(3, 4), [0, 2, 3]);
    assert_eq!(level::spread(4, 4), [0, 1, 2, 3]);
    assert_eq!(level::spread(6, 4), [0, 1, 2, 3, 0, 1], "past the steps they take the steps again");
    assert!(level::spread(3, 0).is_empty(), "a colour without steps shades nothing");
    let tokens = light();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.whole(known(1000));
    b.part("screen", plain("Screen Ships"), known(150));
    b.child("screen", "churruca", plain("Churruca Class"), known(98));
    b.child("screen", "jupiter", plain("Jupiter Class"), known(52));
    b.part("convoy", plain("Convoy"), known(680));
    b.part("capital", plain("Capital Ships"), known(170));
    let l = level_of(&b.build().unwrap(), &[], &[]);
    let screen = l.parts.iter().find(|p| p.name == "Screen Ships").unwrap();
    let steps = level::shades(screen.colour, rules(&tokens), &tokens).len();
    assert!(screen.listed, "a small level lists the parts of each part");
    let picked: Vec<Option<u8>> = screen.own.iter().map(|o| o.shade.map(|s| s.step)).collect();
    assert_eq!(picked, [Some(0), u8::try_from(steps - 1).ok()], "two classes sit as far apart as the steps allow");
}

#[test]
fn a_part_appearing_mid_playback_takes_a_colour_no_open_part_is_showing() {
    let model = |new: bool| {
        let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
        b.whole(known(1000));
        b.part("big", plain("Big"), known(900));
        for i in 0..9 {
            b.child("big", &format!("k{i}"), plain(&format!("Kid {i}")), known(100 - i));
        }
        b.part("small", plain("Small"), known(if new { 50 } else { 100 }));
        if new {
            b.part("new", plain("New"), known(50));
        }
        b.build().unwrap()
    };
    let before = model(false);
    let tree = Tree::of(&before.rows);
    let tokens = light();
    let room = Room { sub_rows: 12, small: true, rules: rules(&tokens), tokens: &tokens };
    let first = level::level(&before, &tree, &[], &Memory { colours: &[], opened: &[] }, &room);
    let after = model(true);
    let tree = Tree::of(&after.rows);
    let next = level::level(&after, &tree, &[], &Memory { colours: &first.assigned, opened: &first.opened }, &room);
    let colours = |l: &level::Level| -> Vec<(Piece, Colour)> { l.parts.iter().chain(l.parts.iter().flat_map(|p| &p.own)).filter(|s| matches!(s.piece, Piece::Row(_))).map(|s| (s.piece.clone(), s.colour)).collect() };
    let was = colours(&first);
    let now = colours(&next);
    let new = now.iter().find(|(p, _)| *p == row("new")).map(|(_, c)| *c).unwrap();
    assert!(!now.iter().any(|(p, c)| *p != row("new") && *c == new), "the new part's colour is shown nowhere else: {now:?}");
    for (piece, colour) in now.iter().filter(|(p, _)| *p != row("new")) {
        assert_eq!(was.iter().find(|(p, _)| p == piece).map(|(_, c)| c), Some(colour), "{piece:?} keeps its colour");
    }
}

#[test]
fn a_level_of_more_parts_than_colours_shows_the_largest_and_other_drills_into_its_members() {
    let colours = rules(&light()).colours;
    let count = u32::try_from(colours).unwrap() + 5;
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Taken", Format::Integer);
    b.whole(known(100_000));
    for i in 0..count {
        b.part(&format!("c{i}"), country(&format!("Country {i}"), 0xff00_0000 + i), known(100 + i64::from(i) * 10)).country(&format!("C{i:02}"));
    }
    let m = b.build().unwrap();
    let l = level_of(&m, &[], &[]);
    let names: Vec<&str> = l.parts.iter().map(|p| p.name.as_str()).collect();
    let largest: Vec<String> = (5..count).rev().map(|i| format!("Country {i}")).collect();
    assert_eq!(names[..colours], largest, "countries rank by size, as many as the ramp has colours apart");
    assert_eq!(names[colours], "Other (5)");
    assert_eq!(names.last(), Some(&"Not Accounted For"), "the whole beyond the recorded parts is its own hatched part");
    let other = l.parts[colours].piece.clone();
    let Piece::Other { parent, from } = other else { panic!("other") };
    let inside = level_of(&m, &[Step::Other { parent, from }], &[]);
    assert_eq!(inside.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Country 4", "Country 3", "Country 2", "Country 1", "Country 0"]);
}

#[test]
fn parts_rank_largest_first_at_every_level_and_rest_of_the_world_is_always_last() {
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Controlled", Format::Integer);
    b.whole(known(60));
    b.part("rest", plain("Rest Of The World"), known(30)).rest();
    b.part("a", plain("Alpha"), known(10));
    b.part("b", plain("Beta"), known(20));
    let m = b.build().unwrap();
    let l = level_of(&m, &[], &[]);
    assert_eq!(l.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Beta", "Alpha", "Rest Of The World"]);
    assert_eq!(l.parts[2].colour, Colour::Other);
    let short = level_in(&m, &[], &[], 2);
    assert_eq!(short.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Beta", "Alpha", "Rest Of The World"], "the order never depends on the room");

    let mut b = BreakdownBuilder::new(1, Form::Parts, "Controlled", Format::Integer);
    b.whole(known(100));
    for (k, name, v) in [("a", "Alpha", 10), ("b", "Beta", 30), ("g", "Gamma", 40), ("d", "Delta", 20)] {
        b.part(k, plain(name), known(v));
    }
    let m = b.build().unwrap();
    let tokens = light();
    let tree = Tree::of(&m.rows);
    let named = |named: usize| -> Vec<String> {
        let room = Room { sub_rows: 12, small: true, rules: Rules { named, ..rules(&tokens) }, tokens: &tokens };
        level::level(&m, &tree, &[], &Memory { colours: &[], opened: &[] }, &room).parts.iter().map(|p| p.name.clone()).collect()
    };
    assert_eq!(named(usize::MAX), ["Gamma", "Beta", "Delta", "Alpha"]);
    assert_eq!(named(2), ["Gamma", "Beta", "Other (2)"], "a form that can name fewer parts names the largest");
}

#[test]
fn a_level_holding_one_part_opens_by_itself_and_names_it() {
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Taken", Format::Integer);
    b.whole(known(30));
    b.part("unassigned", plain("Not Assigned To A War"), known(30));
    b.child("unassigned", "sov", plain("Soviet Union"), known(20));
    b.child("unassigned", "usa", plain("United States"), known(10));
    let l = level_of(&b.build().unwrap(), &[], &[]);
    assert_eq!(l.parts.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Soviet Union", "United States"]);
    assert_eq!(l.skipped.len(), 1, "the skipped part is named in the foot");
}

#[test]
fn siblings_that_share_a_name_are_told_apart_by_their_qualifiers_and_keep_the_full_name() {
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Taken", Format::Integer);
    b.whole(known(60));
    b.part("w1", plain("Spanish Civil War"), known(30)).qualify(&["1936", "Spanish Republic"]);
    b.part("w2", plain("Spanish Civil War"), known(20)).qualify(&["1937", "Council Of Aragon"]);
    b.part("w3", plain("Spanish Civil War"), known(10)).qualify(&["1937", "Catalonia"]);
    b.part("w4", plain("Winter War"), known(0)).qualify(&["1939", "Finland"]);
    let l = level_of(&b.build().unwrap(), &[], &[]);
    let names: Vec<&str> = l.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["Spanish Civil War \u{b7} 1936", "Spanish Civil War \u{b7} 1937 \u{b7} Council Of Aragon", "Spanish Civil War \u{b7} 1937 \u{b7} Catalonia", "Winter War"]);
    assert_eq!(l.parts[0].full, "Spanish Civil War \u{b7} 1936 \u{b7} Spanish Republic", "the hover names it in full");
}

#[test]
fn the_whole_beyond_recorded_parts_is_not_accounted_for_only_when_every_part_is_read() {
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.whole(known(100));
    b.part("a", plain("A"), known(60));
    b.part("b", plain("B"), known(30));
    let l = level_of(&b.build().unwrap(), &[], &[]);
    assert_eq!(l.parts.last().map(|p| (&p.piece, p.amount)), Some((&Piece::Unaccounted(None), Some(10.0))));
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.whole(known(100));
    b.part("a", plain("A"), known(60));
    b.part("b", plain("B"), Value::NotRecorded(reason("B was not read.")));
    let l = level_of(&b.build().unwrap(), &[], &[]);
    assert!(l.parts.iter().all(|p| !matches!(p.piece, Piece::Unaccounted(_))), "an unread part may hold the rest, so nothing is called unaccounted");
    assert!(l.parts[1].missing() && l.parts[1].amount.is_none(), "the unread part has no segment");
}

#[test]
fn a_click_drills_in_escape_and_the_back_button_step_out_and_the_header_names_the_level() {
    let kit = Kit::new();
    let mut p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    click(&mut p, &kit, &row("land"));
    assert_eq!(p.state().path, [Step::Row(RowKey::from("land"))]);
    let d = p.drill().expect("drilled");
    assert_eq!((d.title("x"), d.back("Military Factory Spending"), d.path("Military Factory Spending")), ("Land Spending".to_owned(), "Back To Military Factory Spending".to_owned(), "Military Factory Spending \u{203a} Land".to_owned()));
    let heavy = Piece::Row(RowKey::from(child_key("land", "heavy").as_str()));
    click(&mut p, &kit, &heavy);
    assert_eq!(p.drill().unwrap().title("x"), "Heavy Tank Spending");
    assert_eq!(p.drill().unwrap().back("x"), "Back To Land Spending");
    let cx = kit.cx();
    let _ = p.key(&cx, Nav::Escape, Mods::default(), 0);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().path.len(), 1, "Escape steps back one level");
    let back = p.semantics().into_iter().find(|n| n.name == "Back To Military Factory Spending").expect("the back button sits in the icon slot");
    let _ = p.activate(&cx, back.key);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.state().path.is_empty() && p.drill().is_none());
}

#[test]
fn a_group_whose_only_part_holds_all_of_it_is_one_row_naming_both_that_opens_that_parts_detail() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.title("Dockyard Spending").whole(known(100));
    b.part("cap", plain("Capital Ships"), known(50));
    b.child("cap", "cru", plain("Cruiser"), known(50));
    let cruiser = child_key("cap", "cru");
    b.child(&cruiser, "new", plain("New Ships"), known(50)).title("Cruiser New Ships");
    b.part("scr", plain("Screen Ships"), known(30));
    b.child("scr", "lh", plain("Light Hull"), known(20));
    b.part("oth", plain("Other Ships"), known(15));
    b.child("oth", "con", plain("Convoy"), known(15));
    b.child(&child_key("oth", "con"), "new", plain("New Ships"), known(10));
    b.child(&child_key("oth", "con"), "rep", plain("Repairs"), known(5));
    b.part("sub", plain("Submarines"), known(5));
    b.child("sub", "sub", plain("Submarine"), known(5));
    b.detail(Some(&child_key(&cruiser, "new")), Detail::Pair(Pair { left: "New".into(), right: "Repairs".into(), taken: known(40), dealt: known(10) }));
    let m = b.build().unwrap();
    let l = level_of(&m, &[], &[]);
    let rows: Vec<(&str, Vec<&str>)> = l.parts.iter().map(|p| (p.name.as_str(), p.own.iter().map(|o| o.name.as_str()).collect())).collect();
    assert_eq!(rows, [
        ("Capital Ships \u{b7} Cruiser \u{b7} New Ships", vec![]),
        ("Screen Ships", vec!["Light Hull"]),
        ("Other Ships \u{b7} Convoy", vec!["New Ships", "Repairs"]),
        ("Submarines \u{b7} Submarine", vec![]),
    ], "a lone part holding the whole of its group folds into the group's row, down a chain of them; one holding less stays listed");
    let tree = Tree::of(&m.rows);
    let drills = |k: &str| level::drills(&m, &tree, m.rows.position(&RowKey::from(k)).unwrap());
    assert!(drills("cap") && drills("oth"), "a folded row opens what the end of its chain opens");
    assert!(!drills("sub"), "a row whose lone part opens nothing opens nothing");
    let mut p = panel(&kit, m, (640.0, 320.0));
    click(&mut p, &kit, &row("cap"));
    assert_eq!(p.drill().unwrap().title("x"), "Cruiser New Ships", "one click opens the detail at the end of the chain");
    let cx = kit.cx();
    let _ = p.key(&cx, Nav::Escape, Mods::default(), 0);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.state().path.is_empty() && p.drill().is_none(), "Escape returns to the top in one step");

    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.title("Dockyard Spending").whole(known(100));
    b.part("cap", plain("Capital Ships"), known(85));
    b.child("cap", "bb", plain("Battleship"), known(50));
    b.child("cap", "bc", plain("Battlecruiser"), known(35));
    b.part("oth", plain("Other Ships"), known(15));
    b.child("oth", "con", plain("Convoy"), known(15));
    let (convoy, new) = (child_key("oth", "con"), child_key(&child_key("oth", "con"), "new"));
    b.child(&convoy, "new", plain("New Ships"), known(10)).title("Convoy New Ships");
    b.child(&convoy, "rep", plain("Repairs"), known(5));
    b.detail(Some(&new), Detail::Pair(Pair { left: "New".into(), right: "Repairs".into(), taken: known(10), dealt: known(5) }));
    let mut p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    click(&mut p, &kit, &Piece::Row(RowKey::from(new.as_str())));
    assert_eq!((p.state().path.clone(), p.drill().map(|d| d.title("x"))), (vec![Step::Row(RowKey::from("oth")), Step::Row(RowKey::from(new.as_str()))], Some("Convoy New Ships".to_owned())), "a part listed under a folded row drills past the folded part into its own detail");
}

#[test]
fn a_part_without_parts_is_not_clickable() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.whole(known(10));
    b.part("a", plain("A"), known(6));
    b.part("b", plain("B"), known(4));
    let mut p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    click(&mut p, &kit, &row("a"));
    assert!(p.state().path.is_empty());
}

#[test]
fn a_drill_survives_new_readings_while_its_parts_exist_and_steps_back_to_the_deepest_that_does() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    click(&mut p, &kit, &row("land"));
    click(&mut p, &kit, &Piece::Row(RowKey::from(child_key("land", "heavy").as_str())));
    assert_eq!(p.state().path.len(), 2);
    p.set_model(spending(11, 520, 320, 510), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().path.len(), 2, "a new hour keeps the drill");
    let mut b = BreakdownBuilder::new(12, Form::Parts, "Used", Format::Integer);
    b.whole(known(900)).basis("all");
    b.part("land", plain("Land"), known(500)).title("Land Spending");
    b.child("land", "medium", plain("Medium Tank"), known(300));
    b.child("land", "light", plain("Light Tank"), known(200));
    b.part("air", plain("Air"), known(400));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().path, [Step::Row(RowKey::from("land"))], "Heavy Tank is gone, so the widget steps back to Land");
}

#[test]
fn changing_the_hierarchy_returns_to_the_top_level() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    click(&mut p, &kit, &row("land"));
    let mut again = (*spending(11, 500, 300, 500)).clone();
    again.spec.0.hierarchy = "cause".into();
    p.set_model(Valid::new(again).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.state().path.is_empty(), "a Split By change resets the drill");
}

#[test]
fn colours_stay_with_their_parts_for_the_session_and_are_dealt_again_after_a_jump() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |hour: i32, first: &str| {
        let mut b = BreakdownBuilder::new(hour, Form::Parts, "Used", Format::Integer);
        b.whole(known(30));
        let (x, y) = if first == "a" { ("a", "b") } else { ("b", "a") };
        b.part(x, plain(&x.to_uppercase()), known(15));
        b.part(y, plain(&y.to_uppercase()), known(15));
        b.build().unwrap()
    };
    let mut p = panel(&kit, model(10, "a"), (640.0, 320.0));
    let colour = |p: &Panel<Breakdown>, k: &str| p.layout().unwrap().level.parts.iter().find(|s| s.piece == row(k)).map(|s| s.colour);
    let a = colour(&p, "a");
    p.set_model(model(11, "b"), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(colour(&p, "a"), a, "a part keeps its colour when the order changes");
    p.set_model(model(500, "b"), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(colour(&p, "b"), Some(Colour::Slot(widget_core::series::slot_named("b"))), "after a jump over 96 hours colours are dealt again, each from its part's name");
    let beside = |others: &[&str]| {
        let mut b = BreakdownBuilder::new(10, Form::Parts, "Spent", Format::Integer);
        b.whole(known(100));
        b.part("screen_ships", plain("Screen Ships"), known(40));
        for (n, other) in others.iter().enumerate() {
            b.part(other, plain(other), known(30 - 5 * i64::try_from(n).unwrap()));
        }
        let p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
        colour(&p, "screen_ships")
    };
    assert_eq!(beside(&["capital_ships", "other_ships"]), beside(&["capital_ships"]), "a part keeps its colour whatever parts sit beside it, so one category reads alike for every country (DC35)");
    assert_eq!(beside(&["other_ships"]), Some(Colour::Slot(widget_core::series::slot_named("screen_ships"))));
}

#[test]
fn the_list_drops_figures_before_names_as_the_widget_narrows() {
    let kit = Kit::new();
    let texts = |w: f32| {
        let p = panel(&kit, spending(10, 500, 300, 500), (w, 300.0));
        let l = p.layout().unwrap();
        let size = l.size;
        let row = &l.list.as_ref().unwrap().rows[0];
        let has = |k: &'static str| row.marks.iter().any(|m| matches!(m, crate::breakdown::Mark::Text { key, .. } if *key == crate::breakdown::layout::key(k, &row.piece)));
        (size, has("name"), has("amount"), has("share"))
    };
    assert_eq!(texts(600.0), (Size::Wide, true, true, true));
    assert_eq!(texts(360.0), (Size::Medium, true, true, true));
    assert_eq!(texts(260.0), (Size::Compressed, true, true, true), "a compressed list keeps every row's share, never one row's alone");
    assert_eq!(texts(200.0), (Size::Tiny, true, false, true));
    let mut b = BreakdownBuilder::new(1, Form::Ring, "Spent", Format::Integer);
    b.whole(known(100));
    b.part("a", plain("Harbour Pontoon Ships"), known(55));
    b.part("b", plain("Lighthouse Tenders"), known(45));
    let long = b.build().unwrap();
    for w in (200..=320).step_by(10).map(|w| w as f32) {
        let p = panel(&kit, long.clone(), (w, 150.0));
        let l = p.layout().unwrap();
        for row in &l.list.as_ref().unwrap().rows {
            let name = crate::breakdown::layout::key("name", &row.piece);
            let said: Vec<String> = row.marks.iter().filter_map(|m| match m {
                crate::breakdown::Mark::Text { key, text, .. } if *key == name => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
                _ => None,
            }).collect();
            for s in said.iter().filter(|s| !s.is_empty()) {
                let whole = ["Harbour Pontoon Ships", "Lighthouse Tenders"].iter().any(|n| *n == s || s.strip_suffix('\u{2026}').is_some_and(|cut| n.starts_with(cut) && n[cut.len()..].starts_with(' ')));
                assert!(whole, "at {w} px a part's name is cut inside a word: {s:?}");
            }
        }
    }
}

#[test]
fn a_row_keyed_by_its_swatch_draws_no_category_picture_and_a_country_keeps_its_flag() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(10, Form::Parts, "Used", Format::Integer);
    b.title("Military Factory Spending").unit("IC").whole(known(900)).basis("all");
    b.part("land", plain("Marsh Pike Kit").art(widget_core::Art::new("equipment:land", "MPK")), known(500));
    b.part("esp", plain("Velmora Commune").art(widget_core::Art::new("flag:VLM", "VLM")), known(400)).country("VLM");
    let model = b.build().unwrap();
    for w in [600.0, 360.0, 260.0, 200.0] {
        let p = panel(&kit, model.clone(), (w, 300.0));
        let l = p.layout().unwrap();
        let art = |k: &str| l.list.as_ref().unwrap().rows.iter().find(|r| r.piece == row(k)).unwrap().marks.iter().any(|m| matches!(m, crate::breakdown::Mark::Art { .. }));
        assert!(!art("land"), "at {w} the category is keyed by its swatch, so its picture adds nothing");
        assert!(art("esp"), "at {w} a country keeps its flag");
        let tip = crate::breakdown::tooltip(&model, l, &row("land"));
        assert!(tip.is_some_and(|t| t.art.is_some()), "the hover card heads the category with the picture the list dropped");
    }
}

#[test]
fn a_part_list_names_its_flags_whole_or_shows_them_all_alone() {
    let kit = Kit::new();
    let flag = |tag: &str| widget_core::Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut b = BreakdownBuilder::new(10, Form::Parts, "Used", Format::Integer);
    b.title("Casualties").unit("Casualties").whole(known(900));
    b.part("ita", plain("Vessin").art(flag("ITA")), known(500)).country("ITA");
    b.part("boh", plain("Grand Duchy of the Western Marches and Isles").art(flag("BOH")), known(400)).country("BOH");
    let model = b.build().unwrap();
    let (mut named, mut bare) = (0, 0);
    for w in [1400.0, 900.0, 600.0, 420.0, 330.0, 260.0] {
        let p = panel(&kit, model.clone(), (w, 300.0));
        let l = p.layout().unwrap();
        let name = |k: &str| -> String {
            l.list.as_ref().unwrap().rows.iter().find(|r| r.piece == row(k)).unwrap().marks.iter().filter_map(|m| match m {
                crate::breakdown::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
                _ => None,
            }).filter(|t| t.chars().any(char::is_alphabetic)).collect()
        };
        let (ita, boh) = (name("ita"), name("boh"));
        let long = "Grand Duchy of the Western Marches and Isles";
        assert_eq!(ita.is_empty(), boh.is_empty(), "at {w} one part is named and another shows its flag alone: {ita:?} {boh:?}");
        if ita.is_empty() {
            bare += 1;
        } else {
            assert!(ita == "Vessin" && widget_core::testing::beside_flag(&boh, long), "at {w} names beside flags are whole or cut after a word: {ita:?} {boh:?}");
            named += 1;
        }
    }
    assert!(named > 0, "a wide list names its flags: {named} named, {bare} alone");
}

#[test]
fn the_foot_holds_the_total_and_a_lower_bound_is_its_figure_and_a_plus() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Lost", Format::Integer);
    b.title("Equipment Losses").unit("IC").whole(Value::partial(Fixed::integer(1_882_135), reason("3,286 lost units have no recorded production cost; the total counts only priced units."), Bound::AtLeast));
    b.part("land", plain("Land"), known(1_634_084));
    b.part("air", plain("Air"), known(100_402));
    b.part("naval", plain("Naval"), known(147_649));
    let mut p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    let said: Vec<String> = p.semantics().into_iter().filter(|n| n.name == "Total").map(|n| n.value.map(|v| v.printed).unwrap_or_default()).collect();
    assert_eq!(said, ["Total 1,882,135+ IC"], "the bound is its figure and a plus, with no words about what is missing");
    let cx = kit.cx();
    let at = p.semantics().into_iter().find(|n| n.name == "Total").map(|n| n.bounds.centre()).expect("the foot names its total");
    let _ = p.pointer_move(&cx, at);
    p.rebuild(&cx, Fades::NONE);
    let tip = p.tooltip().expect("the frame's total has a hover");
    assert!(tip.rows.iter().all(|r| !r.label.contains("production cost")), "{tip:?}");
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Spent", Format::Integer);
    let spent = |n: i64| Value::partial(Fixed::integer(i128::from(n)), reason("Power spend payments are not available at this hour"), Bound::AtLeast);
    b.title("Political Power Spending").unit("PP").whole(spent(1_300));
    b.part("costs", plain("Daily Costs"), spent(1_000));
    b.part("laws", plain("Laws"), spent(300));
    let p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    let dots = p.layout().unwrap().list.as_ref().map_or(0, |list| list.rows.iter().flat_map(|r| &r.marks).filter(|m| matches!(m, crate::breakdown::layout::Mark::Fill { .. })).count());
    assert_eq!(dots, 2, "a lower bound's row draws only its part's swatch, no mark beside its figure");

    let mut b = BreakdownBuilder::new(1, Form::Parts, "Taken", Format::Integer);
    b.title("Casualties").unit("Casualties").whole(known(1_390_517));
    b.part("war", plain("Spanish Civil War"), known(1_390_517));
    let model = b.build().unwrap();
    let feet = |w: f32| -> Vec<String> {
        let p = panel(&kit, model.clone(), (w, 320.0));
        p.semantics().into_iter().filter(|n| n.name == "Total").map(|n| n.value.map(|v| v.printed).unwrap_or_default()).collect()
    };
    assert_eq!(feet(640.0), ["Total 1,390,517 Casualties"], "the foot says the unit, never the verb");
    assert_eq!(feet(200.0), ["Total 1,390,517 Casualties"], "a tiny widget still says Total, and its speech keeps the exact figure it shortens on screen");
}

#[test]
fn a_design_shows_units_beside_its_figure_and_its_average_cost_on_hover() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Lost", Format::Integer);
    b.unit("IC").count_label("Units Lost").per_unit("Average Production Cost").whole(known(289_332));
    b.part("v4", plain("v4 Ausf. D"), known(289_332)).count(known(14_616));
    b.part("old", plain("Pre-War Stock"), Value::NotRecorded(reason("No production of this design is recorded, so it has no production cost."))).count(known(40));
    let p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    let tip = crate::breakdown::tooltip(p.model().unwrap(), p.layout().unwrap(), &row("v4")).unwrap();
    let rows: Vec<(String, widget_core::TipValue)> = tip.rows.iter().map(|r| (r.label.clone(), r.value.clone())).collect();
    assert!(rows.contains(&("Units Lost".to_owned(), widget_core::TipValue::Figure("14,616".into()))), "{rows:?}");
    assert!(rows.contains(&("Average Production Cost".to_owned(), widget_core::TipValue::Figure("19.8 IC".into()))), "{rows:?}");
    let tip = crate::breakdown::tooltip(p.model().unwrap(), p.layout().unwrap(), &row("old")).unwrap();
    assert!(!tip.lines().iter().any(|r| r.label == "Average Production Cost"), "an average with no cost leaves its row out");
    assert!(tip.lines().len() <= tip.rows.len(), "no reason sentence is added under the figure");
}

#[test]
fn a_part_whose_split_is_not_recorded_says_so_on_its_card_rather_than_repeating_its_figure() {
    let kit = Kit::new();
    let why = "This recording holds no split of these factories by line";
    let make = |detail: bool| {
        let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
        b.unit("Factory-Days").whole(known(203_302));
        b.part("build", plain("Construction"), known(122_412));
        b.child("build", "unsplit", Who::unpainted(TextValue::NotRecorded(reason(why))), known(122_412));
        b.part("trade", plain("Trade Imports"), known(80_890));
        if detail {
            b.detail(Some("build"), Detail::Pair(Pair { left: "New".into(), right: "Repairs".into(), taken: known(100_000), dealt: known(22_412) }));
        }
        b.build().unwrap()
    };
    for (detail, size) in [(false, (640.0, 320.0)), (false, (1600.0, 900.0)), (true, (640.0, 320.0)), (true, (1600.0, 900.0))] {
        let p = panel(&kit, make(detail), size);
        let tip = crate::breakdown::tooltip(p.model().unwrap(), p.layout().unwrap(), &row("build")).unwrap();
        let said: Vec<(String, widget_core::TipValue)> = tip.rows.iter().map(|r| (r.label.clone(), r.value.clone())).collect();
        assert!(said.contains(&("Breakdown".to_owned(), widget_core::TipValue::NotRecorded)), "{size:?}, detail {detail}: the card says the part's breakdown is not recorded, with why: {said:?}");
        assert!(!tip.lines().iter().any(|r| r.value == widget_core::TipValue::Figure("122,412".into())), "{size:?}, detail {detail}: and repeats no figure its row shows: {:?}", tip.lines());
        let build = p.layout().unwrap().level.parts.iter().find(|s| s.row.is_some_and(|i| p.model().unwrap().rows.rows()[i].key.as_str() == "build")).cloned().expect("Construction");
        assert!(!build.open && build.own.is_empty(), "{size:?}, detail {detail}: a part whose one part is its whole opens on nothing that would repeat its amount and share: {:?}", build.own.iter().map(|o| &o.name).collect::<Vec<_>>());
    }
}

#[test]
fn a_card_leaves_out_the_share_its_row_draws_and_keeps_a_share_over_another_whole() {
    let kit = Kit::new();
    let p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    let l = p.layout().unwrap();
    let heavy = child_key("land", "heavy");
    let drawn: Vec<String> = l.list.as_ref().unwrap().rows.iter().find(|r| r.piece == row(&heavy)).expect("a small level lists its parts' parts").marks.iter().filter_map(|m| match m {
        crate::breakdown::Mark::Text { text, .. } => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
        _ => None,
    }).collect();
    assert!(drawn.iter().any(|t| t == "30%"), "the row draws its share of the whole: {drawn:?}");
    let tip = crate::breakdown::tooltip(p.model().unwrap(), l, &row(&heavy)).unwrap();
    let said: Vec<(String, String)> = tip.lines().iter().map(|r| (r.label.clone(), r.value.printed().0)).collect();
    assert!(!said.iter().any(|(label, _)| label == crate::breakdown::facts::SHARE_OF_TOTAL), "the card does not repeat the share of the whole its row draws: {said:?}");
    assert!(said.contains(&("Share Of Land".to_owned(), "60%".to_owned())), "and keeps its share of its parent, which no row draws: {said:?}");

    let mut b = BreakdownBuilder::new(10, Form::Parts, "Lost", Format::Integer);
    b.title("Equipment Losses").unit("Units").whole(known(1000));
    b.part("all", plain("All Branches"), known(1000));
    b.child("all", "armor", plain("Armored"), known(800));
    b.child(&child_key("all", "armor"), "heavy", plain("Heavy"), known(600));
    b.child(&child_key("all", "armor"), "light", plain("Light"), known(200));
    b.child("all", "infantry", plain("Infantry"), known(200));
    let p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    let l = p.layout().unwrap();
    assert!(!l.level.skipped.is_empty(), "a lone top part is skipped, so the level's whole is that part");
    let light = child_key(&child_key("all", "armor"), "light");
    let tip = crate::breakdown::tooltip(p.model().unwrap(), l, &row(&light)).unwrap();
    let said: Vec<(String, String)> = tip.lines().iter().map(|r| (r.label.clone(), r.value.printed().0)).collect();
    assert!(!said.iter().any(|(label, _)| label == crate::breakdown::facts::SHARE_OF_TOTAL), "a level whose whole is the total draws the share of the total: {said:?}");
    assert!(said.contains(&("Share Of Armored".to_owned(), "25%".to_owned())), "{said:?}");
}

#[test]
fn every_view_draws_the_same_parts_and_a_ring_names_them_beside_the_dial() {
    let kit = Kit::new();
    for form in [Form::Parts, Form::Ring, Form::Mosaic] {
        let mut m = (*spending(10, 500, 300, 500)).clone();
        m.spec.0.form = form;
        let p = panel(&kit, Valid::new(m).unwrap(), (640.0, 320.0));
        let l = p.layout().unwrap();
        assert!(l.anchors.contains_key(&row("land")) && l.anchors.contains_key(&row("air")), "{form:?} draws every part");
        if form == Form::Ring {
            let names: Vec<String> = l.list.as_ref().unwrap().rows.iter().filter_map(|r| r.marks.iter().find_map(|m| match m { crate::breakdown::Mark::Said { name, .. } => Some(name.clone()), _ => None })).collect();
            assert_eq!(names, ["Land", "Heavy Tank", "Medium Tank", "Air", "Fighter", "Bomber"], "the ring's list names its parts, and a small level lists their parts too");
            assert!(l.dial.is_some());
        }
    }
    let mut m = (*spending(10, 500, 300, 500)).clone();
    m.spec.0.form = Form::Parts;
    let p = panel(&kit, Valid::new(m).unwrap(), (1680.0, 900.0));
    let l = p.layout().unwrap();
    let bar = l.anchors.values().fold(None::<scene_marks::Rect>, |acc, r| Some(acc.map_or(*r, |a| a.union(r))));
    let (bar, list) = (bar.expect("the bar draws its parts"), l.list.as_ref().expect("the parts list").rect);
    assert!((bar.x0 - list.x0).abs() <= 1.0 && (bar.x1 - list.x1).abs() <= 1.0, "a parts bar and its list share one width: {bar:?} over {list:?}");
    let body = l.body;
    assert!((list.x0 - body.x0).abs() <= 1.0 && list.width() <= kit.styles.breakdown.list_max_width + 0.5, "and start at the frame's left edge, no wider than a reading width: {list:?} in {body:?}");
}

#[test]
fn a_ring_label_stays_inside_the_dial_and_over_every_sector() {
    let kit = Kit::new();
    let mut checked = 0;
    for size in [(340.0, 170.0), (380.0, 175.0), (420.0, 190.0), (640.0, 320.0)] {
        let mut m = (*spending(10, 640, 300, 360)).clone();
        m.spec.0.form = Form::Ring;
        m.spec.0.labels = true;
        let p = panel(&kit, Valid::new(m).unwrap(), size);
        let l = p.layout().unwrap();
        let Some(dial) = l.dial else { continue };
        let (centre, edge) = (dial.centre(), dial.width() / 2.0);
        let last_sector = l.picture.iter().rposition(|m| matches!(m, crate::breakdown::Mark::Sector { .. })).unwrap_or(0);
        for (at, m) in l.picture.iter().enumerate() {
            let crate::breakdown::Mark::Text { key, text, origin, .. } = m else { continue };
            if ![row("land"), row("air")].iter().any(|p| *key == crate::breakdown::layout::key("arc label", p)) {
                continue;
            }
            checked += 1;
            assert!(at > last_sector, "at {size:?} a label is drawn over every sector, never under the outer ring");
            let corners = [(origin.x, origin.y - text.ascent), (origin.x + text.width, origin.y - text.ascent), (origin.x, origin.y + text.descent), (origin.x + text.width, origin.y + text.descent)];
            assert!(corners.iter().all(|(x, y)| (x - centre.x).hypot(y - centre.y) <= edge + 1.0), "at {size:?} a label stays inside the dial: {corners:?} beyond {edge} of {centre:?}");
        }
    }
    assert!(checked > 0, "some size draws its labels");
}

#[test]
fn a_mosaic_lays_the_largest_part_top_left_whatever_the_recordings_order() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(1, Form::Mosaic, "Used", Format::Integer);
    b.whole(known(100));
    b.part("small", plain("Small"), known(10));
    b.part("big", plain("Big"), known(60));
    b.part("mid", plain("Mid"), known(30));
    let p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    let a = &p.layout().unwrap().anchors;
    let (big, mid, small) = (a[&row("big")], a[&row("mid")], a[&row("small")]);
    assert!(big.x0 <= mid.x0 && big.y0 <= mid.y0 && big.x0 <= small.x0 && big.y0 <= small.y0, "{big:?} {mid:?} {small:?}");
}

#[test]
fn a_mosaic_legend_hides_a_part_or_other_from_the_tiles_and_the_foot_and_more_opens_it_to_every_entry() {
    use widget_core::legend_toggle::{MORE_ID, OTHER_ID};
    let kit = Kit::new();
    let colours = i64::try_from(widget_core::series::SeriesColours::room(&kit.tokens)).unwrap();
    let held = |i: i64| if i < colours { 100 - 2 * i } else { 4 };
    let whole: i64 = (0..20).map(held).sum();
    let model = |hidden: &[&str]| {
        let mut b = BreakdownBuilder::new(1, Form::Mosaic, "Used", Format::Integer);
        b.unit("IC").whole(known(whole));
        for i in 0..20i64 {
            b.part(&format!("p{i:02}"), plain(&format!("Part Number {i}")), known(held(i)));
        }
        b.hidden(&hidden.iter().map(|h| std::sync::Arc::from(*h)).collect::<Vec<_>>());
        b.build().unwrap()
    };
    let foot = |p: &Panel<Breakdown>| p.semantics().into_iter().filter(|n| n.name == "Total").map(|n| n.value.map(|v| v.printed).unwrap_or_default()).collect::<Vec<_>>();
    let toggles = |p: &Panel<Breakdown>| p.layout().unwrap().picture.iter().filter_map(|m| match m { crate::breakdown::Mark::Toggle { name, hidden, .. } => Some((name.clone(), *hidden)), _ => None }).collect::<Vec<_>>();
    let all = panel(&kit, model(&[]), (640.0, 320.0));
    let grouped = |n: i64| {
        let digits = n.to_string();
        let mut out = String::new();
        for (k, ch) in digits.chars().enumerate() {
            if k > 0 && (digits.len() - k) % 3 == 0 {
                out.push(',');
            }
            out.push(ch);
        }
        out
    };
    assert_eq!(foot(&all), [format!("Total {} IC", grouped(whole))]);
    let other: i64 = all.layout().unwrap().level.parts.iter().filter(|s| matches!(s.piece, Piece::Other { .. })).filter_map(|s| s.value.measured()).map(|f| i64::try_from(f.approx_f64() as i128).unwrap()).sum();
    assert!(other > 0, "twenty parts fold their smallest into Other");
    let p = panel(&kit, model(&["p00"]), (640.0, 320.0));
    assert_eq!(foot(&p), [format!("Total {} IC", grouped(whole - 100))], "a hidden part leaves the total");
    assert!(!p.layout().unwrap().anchors.get(&row("p00")).is_some_and(|r| r.width() > 0.0 && r.height() > 0.0), "and its tile");
    let p = panel(&kit, model(&[OTHER_ID]), (640.0, 320.0));
    assert_eq!(foot(&p), [format!("Total {} IC", grouped(whole - other))], "hiding Other takes what it folds out of the total");
    assert!(toggles(&p).iter().any(|(_, hidden)| *hidden), "and Other stays in the legend, dimmed");

    let mut p = panel(&kit, model(&[]), (360.0, 320.0));
    let shut = toggles(&p);
    let (more, _) = shut.last().cloned().unwrap();
    let (label, said) = more.split_once(": ").expect("+N More says what it hides");
    assert!(label.starts_with('+') && label.ends_with(crate::breakdown::facts::MORE), "a full legend folds behind +N More: {more}");
    let tip = crate::breakdown::tooltip(p.model().unwrap(), p.layout().unwrap(), &Piece::Legend(RowKey(std::sync::Arc::from(MORE_ID)))).expect("hovering +N More names what it hides");
    assert_eq!((tip.title.as_str(), tip.rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>().join(", ")), (label, said.to_owned()), "the hover and the spoken name list the same keys");
    assert!(!said.contains("Part Number 0"), "the largest part is never folded away: {said}");
    let more_at = |p: &Panel<Breakdown>| p.layout().unwrap().picture.iter().find_map(|m| match m { crate::breakdown::Mark::Area { piece: Piece::Legend(k), rect } if k.as_str() == MORE_ID => Some(rect.centre()), _ => None }).expect("More is a target");
    let press = |p: &mut Panel<Breakdown>| {
        let (cx, at) = (kit.cx(), more_at(p));
        let _ = p.press(&cx, at, widget_core::Button::Primary);
        let _ = p.release(&cx, at, widget_core::Button::Primary);
        p.rebuild(&cx, Fades::NONE);
    };
    press(&mut p);
    assert!(p.state().legend_open, "More opens the legend");
    let open = toggles(&p);
    assert!(open.len() > shut.len() && open.last().is_some_and(|(n, _)| n == crate::breakdown::facts::FEWER), "every entry is listed, each a toggle, and Fewer folds it: {open:?}");
    press(&mut p);
    assert!(!p.state().legend_open, "Fewer folds it back");
}

#[test]
fn a_part_with_a_detail_drills_into_its_table_or_its_two_way_row() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Taken", Format::Integer);
    b.whole(known(30));
    b.part("sov", plain("Soviet Union"), known(20)).title("Soviet Union Casualties");
    b.part("usa", plain("United States"), known(10));
    b.detail(Some("sov"), Detail::Pair(Pair { left: "Taken From".into(), right: "Dealt To".into(), taken: known(20), dealt: known(35) }));
    b.detail(None, Detail::Table(DetailTable { title: "Lines Running Now".into(), columns: vec![DetailColumn { head: "Production Now".into(), end: false, unit: None }, DetailColumn { head: "Factories".into(), end: true, unit: None }], rows: vec![vec![DetailCell::Text(TextValue::Known(widget_core::Text::new("v4").unwrap())), DetailCell::Of(known(150), known(150))]], note: None, roomy: true }));
    let m = b.build().unwrap();
    assert_eq!(BreakdownModel::from_bytes(&m.to_bytes()).unwrap(), *m, "details round-trip");
    let mut p = panel(&kit, m, (640.0, 320.0));
    click(&mut p, &kit, &row("sov"));
    assert_eq!(p.drill().unwrap().title("x"), "Soviet Union Casualties");
    assert!(p.layout().unwrap().picture.iter().any(|m| matches!(m, crate::breakdown::Mark::Text { key, .. } if *key == scene_marks::Key::of(("breakdown", "pair", "ratio")))));
}

#[test]
fn a_delta_round_trips_and_rebuilds_the_next_reading() {
    let a = spending(10, 500, 300, 500);
    let b = spending(11, 520, 320, 510);
    let d = a.diff(&b);
    let back = crate::breakdown::BreakdownDelta::from_bytes(&d.to_bytes()).unwrap();
    let mut c = (*a).clone();
    c.change(&back).unwrap();
    assert_eq!(c, *b);
}

#[test]
fn reduced_motion_leaves_nothing_moving_after_a_drill_and_a_new_reading() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    let reduced = Clock { dt: 0.016, fraction: 0.0, interval: 1.0, playing: true, reduced: true, reset: false };
    click(&mut p, &kit, &row("land"));
    p.pose(&cx, &reduced);
    p.set_model(spending(11, 900, 300, 100), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &reduced);
    assert!(p.scene().is_settled(), "every change is instant under reduced motion");
    let _ = BreakdownState::default();
}

#[test]
fn an_export_keeps_the_foots_path_and_total_only_when_asked() {
    let kit = Kit::new();
    let mut p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    click(&mut p, &kit, &row("land"));
    let said = |withheld: &[&str]| {
        let cx = kit.cx().withholding(withheld);
        let state = p.state().clone();
        let mut q = Panel::<Breakdown>::new(FrameContent { title: "Military Factory Spending".into(), ..FrameContent::default() }, widget_core::body::Subject { subject: "s".into(), things: "parts".into(), loading_label: None, pinned: false }, (640.0, 320.0));
        q.set_body(widget_core::Body::Picture);
        q.set_state(state);
        q.set_model(spending(10, 500, 300, 500), None);
        q.rebuild(&cx, Fades::NONE);
        (q.semantics().iter().any(|n| n.name == "Total"), path_said(&q).is_some_and(|p| p.starts_with("Military Factory Spending \u{203a}")))
    };
    assert_eq!(said(&[]), (true, true), "the app shows the path and the total");
    assert_eq!(said(&[widget_core::frame::FOOT_PATH]), (true, false), "an export leaves the path out by default");
    assert_eq!(said(&[widget_core::frame::FOOT_PATH, widget_core::frame::FOOT_TOTAL]), (false, false));
}

#[test]
fn each_earlier_crumb_in_the_foot_steps_back_to_its_level() {
    let kit = Kit::new();
    let mut p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    click(&mut p, &kit, &row("land"));
    click(&mut p, &kit, &Piece::Row(RowKey::from(child_key("land", "heavy").as_str())));
    let crumbs = |p: &Panel<Breakdown>| -> Vec<(String, scene_marks::Point)> {
        let below_header = p.body_rect().unwrap().y0;
        p.semantics().into_iter().filter(|n| n.name.starts_with(widget_core::frame::BACK_TO) && n.bounds.y0 >= below_header).map(|n| (n.name, n.bounds.centre())).collect()
    };
    let names: Vec<String> = crumbs(&p).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["Back To Military Factory Spending", "Back To Land"], "the widget title and Land are crumbs; the level shown is not");
    let at = |p: &Panel<Breakdown>, name: &str| crumbs(p).into_iter().find(|(n, _)| n == name).map(|(_, at)| at).unwrap();
    let cx = kit.cx();
    let land = at(&p, "Back To Land");
    let _ = p.press(&cx, land, widget_core::Button::Primary);
    let _ = p.release(&cx, land, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().path, [Step::Row(RowKey::from("land"))], "Land steps back to Land's level");
    let top = at(&p, "Back To Military Factory Spending");
    let _ = p.press(&cx, top, widget_core::Button::Primary);
    let _ = p.release(&cx, top, widget_core::Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.state().path.is_empty(), "the widget title steps back to the top");
}

#[test]
fn a_widget_rooted_at_a_drilled_part_starts_there_never_steps_above_it_and_says_when_the_part_is_gone() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut source = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    click(&mut source, &kit, &row("land"));
    click(&mut source, &kit, &Piece::Row(RowKey::from(child_key("land", "heavy").as_str())));
    let (root, title) = source.drilled_root().expect("a drilled widget can become its own widget");
    assert_eq!(title, "Heavy Tank Spending");
    assert_eq!(root.iter().filter(|step| step.starts_with("n:")).map(String::as_str).collect::<Vec<_>>(), ["n:Land", "n:Heavy Tank"], "each level's name rides along, as the breadcrumb shows them, for the title and an honest message; the keys are ids");
    let mut p = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    p.set_root(&root);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().level.parts.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["New Production", "Conversions"], "the widget opens at its root");
    assert!(p.drill().is_none(), "no back button at its own root");
    let total: Vec<String> = p.semantics().into_iter().filter(|n| n.name == "Total").map(|n| n.value.map(|v| v.printed).unwrap_or_default()).collect();
    assert_eq!(total, ["Total 300 IC"], "the foot totals the part shown, not the whole it was drilled from");
    let _ = p.key(&cx, Nav::Escape, Mods::default(), 0);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().path.len(), 2, "Escape never steps above the root");
    let mut b = BreakdownBuilder::new(11, Form::Parts, "Used", Format::Integer);
    b.whole(known(500));
    b.part("land", plain("Land"), known(500));
    b.child("land", "medium", plain("Medium Tank"), known(300));
    b.child("land", "light", plain("Light Tank"), known(200));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().unwrap().missing_root.as_deref(), Some("Heavy Tank Is Not In This Recording"), "never the parent shown silently");
    assert!(p.semantics().iter().any(|n| n.name.contains("Heavy Tank Is Not In This Recording")));
}

#[test]
fn an_export_draws_the_drill_it_was_opened_with_and_holds_it_through_every_reading() {
    let kit = Kit::new();
    let mut source = panel(&kit, spending(10, 500, 300, 500), (640.0, 320.0));
    click(&mut source, &kit, &row("land"));
    click(&mut source, &kit, &Piece::Row(RowKey::from(child_key("land", "heavy").as_str())));
    let (drill, _) = source.drilled_root().expect("drilled");
    let shown = |withheld: &[&str], model: Valid<BreakdownModel>| {
        let cx = kit.cx().withholding(withheld);
        let content = FrameContent { title: "Military Factory Spending".into(), exported: Some(widget_core::Exported { title: true, country: true }), ..FrameContent::default() };
        let mut q = Panel::<Breakdown>::new(content, widget_core::body::Subject { subject: "s".into(), things: "parts".into(), loading_label: None, pinned: false }, (640.0, 320.0));
        q.set_body(widget_core::Body::Picture);
        q.hold_drill(&drill);
        q.set_model(spending(10, 500, 300, 500), None);
        q.rebuild(&cx, Fades::NONE);
        q.set_model(model, None);
        q.rebuild(&cx, Fades::NONE);
        let foot_path = path_said(&q).is_some_and(|p| p.starts_with("Military Factory Spending \u{203a} Land \u{203a} Heavy Tank"));
        let total = q.semantics().into_iter().find(|n| n.name == "Total").and_then(|n| n.value).map(|v| v.printed);
        (q.drill().map(|d| d.title("Military Factory Spending")), foot_path, total, q.state().path.len())
    };
    let (title, path, total, _) = shown(&[], spending(11, 500, 300, 500));
    assert_eq!((title.as_deref(), path, total.as_deref()), (Some("Heavy Tank Spending"), true, Some("Total 300 IC")), "the exported widget shows the drilled level, its title, its path and its total");
    let (title, path, total, _) = shown(&[widget_core::frame::FOOT_PATH, widget_core::frame::FOOT_TOTAL], spending(11, 500, 300, 500));
    assert_eq!((title.as_deref(), path, total), (Some("Heavy Tank Spending"), false, None), "the Header toggles leave the path and total out");
    let mut b = BreakdownBuilder::new(12, Form::Parts, "Used", Format::Integer);
    b.title("Military Factory Spending").unit("IC").whole(known(900)).basis("all");
    b.part("land", plain("Land"), known(500)).title("Land Spending");
    b.child("land", "medium", plain("Medium Tank"), known(300));
    b.child("land", "light", plain("Light Tank"), known(200));
    b.part("air", plain("Air"), known(400));
    let (title, _, _, depth) = shown(&[], b.build().unwrap());
    assert_eq!((title.as_deref(), depth), (Some("Land Spending"), 2), "a reading without the drilled part shows the deepest level that has it, and the drill is held for the readings that do");
}

#[test]
fn a_level_never_shows_more_colours_than_the_ramp_holds_apart_nor_repeats_one() {
    let tokens = light();
    let colours = rules(&tokens).colours;
    let parts = |big: bool| {
        let mut b = BreakdownBuilder::new(1, Form::Parts, "Lost", Format::Integer);
        let n = i64::try_from(colours).unwrap() + 1;
        b.whole(known(100 * n * (n + 1) / 2));
        for i in 0..n {
            b.part(&format!("p{i}"), plain(&format!("Part {i}")), known(100 * (i + 1)));
        }
        if big {
            b.part("big", plain("Big"), known(0));
            for i in 0..8 {
                b.child("big", &format!("k{i}"), plain(&format!("Kid {i}")), known(10 * (i + 1)));
            }
        }
        b.build().unwrap()
    };
    let largest: Vec<String> = (1..=colours).rev().map(|i| format!("Part {i}")).collect();
    let l = level_of(&parts(true), &[], &[]);
    let names: Vec<&str> = l.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names[..colours], largest, "two parts more than colours: the largest by size");
    assert_eq!(names[colours..], ["Other (2)"], "and Other");
    let l = level_of(&parts(false), &[], &[]);
    let names: Vec<&str> = l.parts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names[..colours], largest, "one part more than colours ranks by size");
    assert_eq!((names[colours], l.parts[colours].colour), ("Part 0", Colour::Other), "and the last keeps its name in Other's ink, for Other never stands for one part and no colour repeats");
    let slots: Vec<usize> = l.parts.iter().filter_map(|p| match p.colour {
        Colour::Slot(s) => Some(usize::from(s)),
        _ => None,
    }).collect();
    assert_eq!(slots.len(), colours, "{:?}", l.parts.iter().map(|p| p.colour).collect::<Vec<_>>());
    for (n, &a) in slots.iter().enumerate() {
        assert!(slots[n + 1..].iter().all(|&b| tokens.series.apart(a, b)), "no shown colour looks like another: {slots:?}");
    }
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Lost", Format::Integer);
    b.whole(known(1_000));
    b.part("a", plain("A"), known(400));
    for i in 0..8 {
        b.child("a", &format!("k{i}"), plain(&format!("Kid {i}")), known(10 * (i + 1)));
    }
    b.part("b", plain("B"), known(600));
    let l = level_of(&b.build().unwrap(), &[], &[]);
    let a = l.parts.iter().find(|p| p.name == "A").unwrap();
    let own = &a.own;
    let n = level::shades(a.colour, rules(&tokens), &tokens).len();
    let steps: Vec<usize> = own.iter().filter_map(|o| o.shade.map(|s| usize::from(s.step))).collect();
    assert_eq!(steps, (0..own.len()).map(|k| k % n).collect::<Vec<_>>(), "a part's own parts take its colour's steps in turn, as many distinct as it has apart");
    assert!(n < 7, "fewer steps than kids, so some fold: {n}");
    assert!(matches!(own.last().map(|o| &o.piece), Some(Piece::Other { .. })), "the rest go into Other");
}

#[test]
fn a_part_whose_name_is_missing_is_a_dash_with_no_reason() {
    let kit = Kit::new();
    let why = "The war's name was not recorded at this hour";
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Taken", Format::Integer);
    b.title("Casualties").whole(known(30));
    b.part("w1", Who::plain("Winter War"), known(20));
    b.part("w2", Who::unpainted(TextValue::NotRecorded(reason(why))), known(10));
    let mut p = panel(&kit, b.build().unwrap(), (640.0, 320.0));
    p.rebuild(&kit.cx(), Fades::NONE);
    let names: Vec<String> = p.semantics().into_iter().map(|n| n.name).collect();
    assert!(names.iter().any(|n| n == widget_core::missing::BLANK_VALUE) && !names.iter().any(|n| n.contains("Not Recorded")), "{names:?}");
    let l = p.layout().unwrap();
    let tip = crate::breakdown::tooltip(p.model().unwrap(), l, &row("w2")).expect("a hover");
    assert_eq!(tip.title.as_str(), widget_core::missing::BLANK_VALUE);
    assert!(tip.rows.iter().all(|r| !r.label.contains(why)), "the hover gives no reason");
    let winter = crate::breakdown::tooltip(p.model().unwrap(), l, &row("w1")).expect("a hover");
    let said = l.list.as_ref().unwrap().rows.iter().find(|r| r.piece == row("w1")).and_then(|r| r.marks.iter().find_map(|m| match m {
        crate::breakdown::Mark::Said { value, .. } => Some(value.clone()),
        _ => None,
    })).expect("the row says its figures");
    let lines: Vec<String> = winter.lines().iter().map(|r| r.value.printed().0).collect();
    assert!(said.split(' ').all(|figure| !lines.contains(&figure.to_owned())), "a part's card never repeats the amount and share its row prints: {said} in {lines:?}");
    assert!(winter.title_seen, "nor its name");
}

#[test]
fn a_category_takes_the_colour_every_view_gives_its_slot_and_no_two_shown_parts_look_alike() {
    let named = |name: &str, slot: u8| Who::new(TextValue::Known(widget_core::Text::new(name).unwrap()), Paint::Series(slot));
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Spent", Format::Integer);
    b.whole(known(4_000));
    for (key, slot, amount) in [("daily", 7, 1_600), ("decisions", 2, 800), ("advisors", 1, 550), ("laws", 0, 450), ("upkeep", 8, 260), ("focus", 5, 200), ("ideas", 0, 100), ("setup", 6, 40)] {
        b.part(key, named(key, slot), known(amount));
    }
    let m = b.build().unwrap();
    for mode in [Mode::Dark, Mode::Light] {
        let tokens = Tokens::resolve(Theme::built_in(mode), Scale::ONE);
        let tree = Tree::of(&m.rows);
        let l = level::level(&m, &tree, &[], &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 12, small: true, rules: rules(&tokens), tokens: &tokens });
        let colour = |k: &str| l.parts.iter().find(|p| p.piece == row(k)).map(|p| p.colour);
        assert_eq!(colour("daily"), Some(Colour::Slot(7)), "{mode:?}: slot 7 is slot 7's colour, as the table of the same data draws it");
        assert_eq!((colour("decisions"), colour("ideas")), (Some(Colour::Slot(2)), Some(Colour::Slot(0))), "{mode:?}: each keeps its own slot's colour");
        assert!(colour("laws").is_some_and(|c| c != Colour::Slot(0)), "{mode:?}: a second category the data gives slot 0 takes another colour");
        let narrow = level::level(&m, &tree, &[], &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 12, small: true, rules: Rules { named: 4, ..rules(&tokens) }, tokens: &tokens });
        let narrowed = |k: &str| narrow.parts.iter().find(|p| p.piece == row(k)).map(|p| p.colour);
        assert_eq!((narrowed("laws"), narrowed("decisions")), (colour("laws"), colour("decisions")), "{mode:?}: a part keeps its colour when a smaller size folds the part it stepped away from into Other");
        let slots: Vec<usize> = l.parts.iter().filter_map(|p| match p.colour {
            Colour::Slot(s) => Some(usize::from(s)),
            _ => None,
        }).collect();
        assert_eq!(slots.len(), m.rows.len(), "{mode:?}: every part shown in a colour of its own: {:?}", l.parts.iter().map(|p| (&p.name, p.colour)).collect::<Vec<_>>());
        for (n, &a) in slots.iter().enumerate() {
            for &b in &slots[n + 1..] {
                assert!(tokens.series.apart(a, b), "{mode:?}: slots {a} and {b} look alike in one widget");
            }
        }
    }
}

#[test]
fn a_ring_or_mosaic_names_only_the_parts_it_can_show_whole_at_its_size() {
    let kit = Kit::new();
    let cx = kit.cx();
    let names: Vec<String> = (0..20).map(|e| format!("Land{e:02}")).collect();
    let colours = widget_core::series::SeriesColours::room(&kit.tokens);
    let model = |form: Form, steep: bool| {
        let mut b = BreakdownBuilder::new(1, form, "Held", Format::Integer);
        b.title("Territory").unit("States");
        let held = |e: usize| if steep { 1i64 << (19 - e) } else if e < colours { 100 - 2 * i64::try_from(e).unwrap() } else { 4 };
        b.whole(known((0..names.len()).map(held).sum()));
        for (e, name) in names.iter().enumerate() {
            b.part(&format!("p{e}"), Who::new(TextValue::Known(widget_core::Text::new(name.as_str()).unwrap()), Paint::Series(u8::try_from(e).unwrap())), known(held(e)));
        }
        b.build().unwrap()
    };
    let texts = |l: &crate::breakdown::BreakdownLayout| -> Vec<String> {
        let marks = l.picture.iter().chain(l.list.iter().flat_map(|a| a.rows.iter().flat_map(|r| &r.marks)));
        marks.filter_map(|m| if let crate::breakdown::layout::Mark::Text { text, .. } = m { Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()) } else { None }).collect()
    };
    for form in [Form::Ring, Form::Mosaic] {
        let (even, steep) = (model(form, false), model(form, true));
        let laid_from = |m: &Valid<BreakdownModel>, w: f32, h: f32| crate::breakdown::layout::layout(m, None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, w, h), &cx);
        let laid = |w: f32, h: f32| laid_from(&steep, w, h);
        let named = |l: &crate::breakdown::BreakdownLayout| l.level.parts.iter().filter(|s| matches!(s.piece, Piece::Row(_))).map(|s| s.name.clone()).collect::<Vec<_>>();
        let wide = laid_from(&even, 1180.0, 620.0);
        assert_eq!(named(&wide).len(), colours, "{form:?}: a wide tile names as many parts as the ramp holds apart");
        let expanded = crate::breakdown::layout::layout(&even, None, &BreakdownState { every: true, ..BreakdownState::default() }, scene_marks::Rect::new(0.0, 0.0, 1180.0, 620.0), &cx);
        assert!(named(&expanded).len() > colours, "{form:?}: expanded, parts past the ramp are named in the room rather than lumped into Other: {:?}", named(&expanded));
        let greys: Vec<_> = expanded.level.parts.iter().filter(|s| s.colour == crate::breakdown::level::Colour::Other && matches!(s.piece, Piece::Row(_))).map(|s| s.shade).collect();
        assert!(greys.iter().all(Option::is_some) && greys.windows(2).all(|w| w[0] != w[1]), "{form:?}: each part past the ramp takes its own step of grey: {greys:?}");
        for (w, h) in [(390.0, 220.0), (260.0, 150.0)] {
            let tile = laid(w, h);
            let shown = named(&tile);
            assert!(!shown.is_empty(), "{form:?} at {w}: names at least one part");
            if let Some(list) = &tile.list {
                assert!(list.extent <= list.rect.height() + 0.5, "{form:?} at {w}: the list shows every row it names without scrolling ({} > {})", list.extent, list.rect.height());
            }
            let drawn = texts(&tile);
            for name in &shown {
                let stem: String = name.chars().take(3).collect();
                assert!(drawn.iter().any(|t| t.starts_with(&stem)), "{form:?} at {w}: {name} is named but carries no label: {drawn:?}");
            }
        }
        assert!(named(&laid(260.0, 150.0)).len() < colours, "{form:?}: the smallest tile names fewer parts than the ramp holds apart");
    }
}

#[test]
fn rows_that_never_fold_into_other_do_not_keep_a_cramped_breakdown_asking_for_room() {
    let kit = Kit::new();
    let cx = kit.cx();
    for form in [Form::Ring, Form::Mosaic, Form::Parts] {
        let mut b = BreakdownBuilder::new(1, form, "Held", Format::Integer);
        b.title("Reserve").unit("Men").whole(known(100));
        b.part("a", plain("Infantry"), known(40));
        b.part("b", plain("Cavalry"), known(20));
        for (k, name) in ["Garrison", "Police", "Militia", "Guards", "Reserve"].iter().enumerate() {
            b.part(&format!("rest{k}"), plain(name), known(8)).rest();
        }
        let m = b.build().unwrap();
        let l = crate::breakdown::layout::layout(&m, None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, 120.0, 60.0), &cx);
        assert!(!l.level.parts.is_empty(), "{form:?}: a breakdown too small for its rest rows still lays out");
    }
}

fn named_rows(l: &level::Level) -> Vec<String> {
    l.parts.iter().flat_map(|p| std::iter::once(p).chain(p.own.iter().filter(|_| p.listed || p.open))).filter(|s| !matches!(s.piece, Piece::Unaccounted(_))).map(|s| s.name.clone()).collect()
}

#[test]
fn a_lone_part_whose_last_child_runs_past_the_room_keeps_its_name_and_other_never_stands_for_one_part() {
    let kit = Kit::new();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Lost", Format::Integer);
    b.title("Casualties Breakdown").unit("Casualties").whole(known(21_544));
    let wars = [("Arvenian War", &[("Belmar", 6641), ("Cordia", 4203), ("Falkmark", 1881)][..]), ("Belmar Crisis", &[("Galdor", 4650)][..]), ("Cordia Liberation", &[("Hesperine", 3056), ("Ilvany", 1113)][..])];
    for (i, (war, kids)) in wars.iter().enumerate() {
        let key = format!("war:{i}");
        b.part(&key, plain(war), known(kids.iter().map(|k| k.1).sum()));
        for (j, (name, v)) in kids.iter().enumerate() {
            b.child(&key, &format!("slot:{j}"), Who::new(TextValue::Known(widget_core::Text::new(*name).unwrap()), Paint::Series(u8::try_from(i * 3 + j).unwrap())), known(*v)).country("TAG");
        }
    }
    let m = b.build().unwrap();
    for height in (300..=360).step_by(4) {
        let p = panel(&kit, m.clone(), (560.0, height as f32));
        let base = crate::breakdown::layout::layout(&m, None, &BreakdownState::default(), p.layout().unwrap().body, &kit.cx());
        assert!(base.level.parts.iter().all(|s| !matches!(s.piece, Piece::Other { .. })), "at {height}: a lone war whose last country runs past the room keeps its name: {:?}", named_rows(&base.level));
    }
    let tokens = light();
    let tree = Tree::of(&m.rows);
    let two = level::level(&m, &tree, &[], &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 12, small: true, rules: Rules { named: 2, ..rules(&tokens) }, tokens: &tokens });
    assert_eq!(two.parts.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Arvenian War", "Belmar Crisis \u{b7} Galdor", "Cordia Liberation"], "Other never stands for a single part");
}

#[test]
fn a_mosaic_folds_no_named_part_because_a_part_held_by_no_country_is_too_small_for_its_name() {
    let kit = Kit::new();
    let territory = |unheld: bool| {
        let mut b = BreakdownBuilder::new(1, Form::Mosaic, "Controlled", Format::Integer);
        b.title("Territory").unit("States").whole(known(113));
        for (k, (name, v)) in [("Arvenia", Some(20)), ("Belmar", None), ("Cordia", Some(14)), ("Dravia", Some(15)), ("Estrel", Some(22)), ("Falkmark", Some(15)), ("Galdor", Some(13))].into_iter().enumerate() {
            let value = v.map_or_else(|| Value::NotRecorded(reason("Belmar was not read at this hour.")), known);
            b.part(&format!("slot:{k}"), Who::new(TextValue::Known(widget_core::Text::new(name).unwrap()), Paint::Series(u8::try_from(k).unwrap())), value).country("TAG");
        }
        if unheld {
            b.part("~unheld", plain("Held By No Country"), known(4)).rest();
        }
        b.build().unwrap()
    };
    let named = |m: &Valid<BreakdownModel>| {
        let p = panel(&kit, m.clone(), (560.0, 300.0));
        p.layout().unwrap().level.parts.iter().filter(|s| matches!(s.piece, Piece::Row(_) | Piece::Other { .. }) && s.name != "Held By No Country").map(|s| s.name.clone()).collect::<Vec<_>>()
    };
    let without = named(&territory(false));
    assert!(without.iter().all(|n| !n.starts_with("Other")), "every holder is named: {without:?}");
    assert_eq!(named(&territory(true)), without, "the part held by no country changes nothing about which named parts fold");
}

fn spent_on(form: Form) -> Valid<BreakdownModel> {
    let mut b = BreakdownBuilder::new(1, form, "Spent", Format::Integer);
    b.title("Spending").unit("PP").whole(known(4_099));
    b.part("daily", plain("Daily Costs"), known(1_618));
    for (k, (name, v)) in [("Decisions Taken", 600), ("Advisors Hired", 450), ("Laws Changed", 400), ("Focus Upkeep", 300), ("Ideas Adopted", 250), ("Generals Hired", 200), ("Missions Started", 150), ("Projects Begun", 81), ("Setup Costs", 50)].into_iter().enumerate() {
        b.part(&format!("p{k}"), plain(name), known(v));
    }
    b.build().unwrap()
}

#[test]
fn a_scroll_shows_newly_visible_parts_in_place_without_a_rank_animation() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, spent_on(Form::Parts), (360.0, 212.0));
    let list = p.layout().unwrap().list.as_ref().unwrap();
    assert!(list.extent > list.rect.height());
    let at = list.rect.centre();
    p.wheel(&cx, at, scene_marks::Point::new(0.0, list.whole), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock { reset: false, dt: 0.016, ..Clock::still(0.0) });
    let list = p.layout().unwrap().list.as_ref().unwrap();
    assert!(list.scroll > 0.0);
    for row in &list.rows {
        let y = p.scene().transform(row.slot).unwrap().translate.y;
        assert!((y - (list.rect.y0 + row.top - list.scroll)).abs() < 1.0, "revealed part at {} slid in from {y}", row.top);
    }
    assert!(p.scene().painted_bounds(scene_marks::Key::of(("breakdown", "rail")).child("thumb")).is_some());
}

#[test]
fn other_never_outweighs_the_smallest_part_named_beside_it_and_a_form_that_cannot_name_enough_lists_every_part() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut fell = Vec::new();
    for form in [Form::Mosaic, Form::Ring, Form::Parts] {
        let m = spent_on(form);
        for (w, h) in [(1180.0, 620.0), (520.0, 240.0), (390.0, 220.0), (260.0, 150.0)] {
            let l = crate::breakdown::layout::layout(&m, None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, w, h), &cx);
            let named: Vec<f64> = l.level.parts.iter().filter(|s| matches!(s.piece, Piece::Row(_))).filter_map(|s| s.amount).collect();
            let smallest = named.iter().copied().fold(f64::INFINITY, f64::min);
            if let Some(other) = l.level.parts.iter().find(|s| matches!(s.piece, Piece::Other { .. })) {
                assert!(other.amount.is_some_and(|a| a <= smallest), "{form:?} at {w}x{h}: {} holds more than the smallest named part ({smallest}): {:?}", other.name, named_rows(&l.level));
            }
            if l.form != form {
                assert_eq!((l.form, named.len()), (Form::Parts, 10), "{form:?} at {w}x{h}: a form that cannot name enough parts falls back to the list of every part");
            }
            let mut drawn = <crate::breakdown::Breakdown as widget_core::Family>::drawn_view(&m, &l).expect("a breakdown says the form it draws");
            assert_eq!(drawn.view, Some(l.form.view()), "{form:?} at {w}x{h}: the chip says the form drawn");
            drawn.refused.extend(<crate::breakdown::Breakdown as widget_core::Family>::other_views_refused(&m, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, w, h), &cx));
            for other in [Form::Ring, Form::Mosaic] {
                let falls = other == l.form || crate::breakdown::layout::layout(&spent_on(other), None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, w, h), &cx).form != other;
                assert_eq!(drawn.refused(other.view()).is_some(), falls && other != l.form, "{form:?} at {w}x{h}: {other:?} is offered only where it can be drawn");
            }
            fell.push((form, w, l.form != form));
        }
    }
    assert!(fell.iter().any(|&(form, _, fell)| form == Form::Ring && fell), "a ring falls back somewhere here: {fell:?}");
    assert!(fell.iter().any(|&(form, _, fell)| form == Form::Ring && !fell), "and is drawn again where its parts allow, from the same saved choice: {fell:?}");
}

#[test]
fn a_relayout_checks_only_the_chosen_form_and_the_other_forms_are_checked_only_while_the_view_menu_is_open() {
    let kit = Kit::new();
    let cx = kit.cx();
    let checked = || crate::breakdown::layout::CHECKED.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let _ = checked();
    let m = spent_on(Form::Ring);
    let _ = crate::breakdown::layout::layout(&m, None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, 520.0, 240.0), &cx);
    assert_eq!(checked(), [Form::Ring], "a layout checks its chosen form once and no other");
    let views = widget_core::ViewSwitch { label: "Spending view".into(), choices: vec!["Parts".into(), "Ring".into(), "Mosaic".into()], ids: vec!["parts", "ring", "mosaic"], current: 1, icon: widget_core::Icon::Sunburst };
    let mut p = Panel::<Breakdown>::new(FrameContent { title: "Spending".into(), views: Some(views), ..FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, (560.0, 280.0));
    p.set_body(widget_core::Body::Picture);
    p.set_model(spent_on(Form::Ring), None);
    p.rebuild(&cx, Fades::NONE);
    let shut = checked();
    assert!(!shut.is_empty() && shut.iter().all(|f| *f == Form::Ring), "with the menu shut only the chosen form is checked: {shut:?}");
    p.set_offering(true);
    p.rebuild(&cx, Fades::NONE);
    let open = checked();
    assert_eq!(open.iter().filter(|f| **f == Form::Mosaic).count(), 1, "opening the menu checks each other form once: {open:?}");
    assert!(!open.contains(&Form::Parts), "the part list is never refused, so it is never checked");
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(checked(), [], "while the menu stays open and nothing changes nothing is checked again");
    p.set_model(spent_on(Form::Ring), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(checked().iter().filter(|f| **f == Form::Mosaic).count(), 1, "a new model while the menu is open checks the other forms again");
    p.set_offering(false);
    p.rebuild(&cx, Fades::NONE);
    assert!(checked().iter().all(|f| *f == Form::Ring), "and shutting the menu stops it");
}

#[test]
fn a_breakdowns_view_chip_says_the_form_it_draws_while_the_saved_choice_stays() {
    let kit = Kit::new();
    let cx = kit.cx();
    let views = widget_core::ViewSwitch { label: "Spending view".into(), choices: vec!["Parts".into(), "Ring".into(), "Mosaic".into()], ids: vec!["parts", "ring", "mosaic"], current: 1, icon: widget_core::Icon::Sunburst };
    let mut said = Vec::new();
    for (w, h) in [(1180.0, 660.0), (640.0, 300.0), (560.0, 280.0), (480.0, 260.0)] {
        let mut p = Panel::<Breakdown>::new(FrameContent { title: "Spending".into(), views: Some(views.clone()), ..FrameContent::default() }, widget_core::body::Subject { subject: "spending".into(), things: "parts".into(), loading_label: None, pinned: false }, (w, h));
        p.set_body(widget_core::Body::Picture);
        p.set_model(spent_on(Form::Ring), None);
        p.rebuild(&cx, Fades::NONE);
        let drawn = p.layout().unwrap().form;
        let chip = p.semantics().into_iter().find_map(|n| n.name.strip_prefix("Spending view: ").map(str::to_owned));
        assert_eq!(p.frame().views.as_ref().map(|v| v.current), Some(1), "at {w}x{h}: the saved choice stays Ring");
        if let Some(chip) = chip {
            assert_eq!(chip, ["Parts", "Ring", "Mosaic"][usize::from(drawn != Form::Parts) + usize::from(drawn == Form::Mosaic)], "at {w}x{h}: the chip names the form drawn");
            said.push((chip, drawn));
        }
    }
    assert!(said.iter().any(|(_, drawn)| *drawn == Form::Parts) && said.iter().any(|(_, drawn)| *drawn == Form::Ring), "the chip is seen over a ring and over a ring that fell back: {said:?}");
}

#[test]
fn a_ring_of_one_part_is_one_whole_band_in_its_colour_naming_the_part_whole_in_its_centre() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BreakdownBuilder::new(1, Form::Ring, "Taken", Format::Integer);
    b.title("Casualties").unit("Casualties").whole(known(92_493));
    b.part("a", plain("Northern Winter Campaign"), known(92_306));
    b.part("b", plain("Spring Campaign"), known(187));
    let m = b.build().unwrap();
    for (w, h) in [(560.0, 300.0), (390.0, 220.0)] {
        let l = crate::breakdown::layout::layout(&m, None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, w, h), &cx);
        let sectors: Vec<_> = l.picture.iter().filter_map(|m| match m {
            crate::breakdown::Mark::Sector { angles, colour, .. } => Some((*angles, *colour)),
            _ => None,
        }).collect();
        let tile = l.list.as_ref().and_then(|list| list.rows.first()).and_then(|row| row.marks.iter().find_map(|m| match m {
            crate::breakdown::Mark::Fill { colour, .. } => Some(*colour),
            _ => None,
        }));
        assert_eq!(sectors.len(), 1, "at {w}x{h}: the ring is one band, not a near-full circle and a hair: {sectors:?}");
        let ((a0, a1), colour) = sectors[0];
        assert!((a1 - a0 - std::f32::consts::TAU).abs() < 1e-4, "at {w}x{h}: the band goes all the way round: {a0}..{a1}");
        assert_eq!(Some(colour), tile, "at {w}x{h}: the band is drawn in the part's colour, as its key in the list");
        let line = |key: scene_marks::Key| l.picture.iter().find_map(|m| match m {
            crate::breakdown::Mark::Text { key: k, text, .. } if k.0 == key.0 => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
            _ => None,
        });
        let share = line(scene_marks::Key::of(("breakdown", "hole", "share")));
        let name: Vec<String> = [("breakdown", "hole", "name"), ("breakdown", "hole", "name 2")].into_iter().filter_map(|k| line(scene_marks::Key::of(k))).collect();
        assert!(share.is_some_and(|t| t.contains(">99%")), "at {w}x{h}: the centre gives the part's share");
        if w > 500.0 {
            assert_eq!(name, ["Northern Winter", "Campaign"], "at {w}x{h}: the centre names the part whole, on a second line where one is too short");
        } else {
            assert_eq!(name, ["Northern", "Winter\u{2026}"], "at {w}x{h}: a centre too small for the whole name keeps the whole words two lines hold");
        }
        assert!(l.list.as_ref().is_some_and(|list| list.rows.len() == 2), "at {w}x{h}: the list still names both parts");
    }
}

#[test]
fn a_parts_own_parts_take_lightness_steps_of_its_colour_that_stay_apart_and_clear_the_mark_floor() {
    let mut b = BreakdownBuilder::new(1, Form::Mosaic, "Used", Format::Integer);
    b.whole(known(1_000));
    b.part("a", Who::new(TextValue::Known(widget_core::Text::new("Guns").unwrap()), Paint::Series(0)), known(400));
    for i in 0..8 {
        b.child("a", &format!("k{i}"), plain(&format!("Kid {i}")), known(10 * (8 - i)));
    }
    b.part("b", Who::new(TextValue::Known(widget_core::Text::new("Tanks").unwrap()), Paint::Series(1)), known(600));
    let m = b.build().unwrap();
    for mode in [Mode::Dark, Mode::Light] {
        let kit = Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), ..Kit::new() };
        let cx = kit.cx();
        let tree = Tree::of(&m.rows);
        let l = level::level(&m, &tree, &[], &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 12, small: true, rules: rules(&kit.tokens), tokens: &kit.tokens });
        let own = &l.parts.iter().find(|p| p.name == "Guns").unwrap().own;
        let steps = level::shades(Colour::Slot(0), rules(&kit.tokens), &kit.tokens).len();
        let shaded: Vec<scene_style::Srgb8> = own.iter().take(steps).filter(|o| o.shade.is_some()).map(|o| {
            let c = crate::breakdown::layout::colour_of(o, &cx);
            scene_style::Srgb8::new(c.r(), c.g(), c.b())
        }).collect();
        assert!(shaded.len() >= 3, "{mode:?}: a part shows at least three of its own parts in its colour: {}", shaded.len());
        let parent = crate::breakdown::layout::colour_of(l.parts.iter().find(|p| p.name == "Guns").unwrap(), &cx);
        let parent = scene_style::Srgb8::new(parent.r(), parent.g(), parent.b());
        assert!(scene_style::delta_e(shaded[0], parent, scene_style::Vision::Normal) >= 6.0 - 0.01, "{mode:?}: the first shade {} stands apart from its part's own {}, the entry above it", shaded[0].to_hex(), parent.to_hex());
        for (n, a) in shaded.iter().enumerate() {
            assert!(kit.tokens.marks.contrast(*a) >= scene_style::mark_floor() - 0.01, "{mode:?}: shade {n} {} clears the mark floor", a.to_hex());
            for b in &shaded[n + 1..] {
                assert!(scene_style::delta_e(*a, *b, scene_style::Vision::Normal) >= 6.0 - 0.01, "{mode:?}: shades {} and {} look alike", a.to_hex(), b.to_hex());
            }
        }
        assert!(own.iter().enumerate().all(|(n, o)| o.shade.is_some_and(|s| usize::from(s.step) == n % steps)), "{mode:?}: the parts past the steps take its steps again, never Other's grey, so every one reads as its own");
        for (whole, guns) in [(1_000, 400), (1_000, 900)] {
            let mut b = BreakdownBuilder::new(1, Form::Mosaic, "Used", Format::Integer);
            b.whole(known(whole));
            b.part("a", Who::new(TextValue::Known(widget_core::Text::new("Guns").unwrap()), Paint::Series(0)), known(guns));
            let kids = [guns * 30 / 100, guns * 20 / 100, guns * 12 / 100, guns * 8 / 100, guns * 6 / 100, guns * 5 / 100, guns * 5 / 100, guns * 4 / 100, guns * 4 / 100, guns * 3 / 100, guns * 3 / 100];
            for (i, v) in kids.into_iter().enumerate() {
                b.child("a", &format!("k{i}"), plain(&format!("Kid {i}")), known(v));
            }
            b.part("b", Who::new(TextValue::Known(widget_core::Text::new("Tanks").unwrap()), Paint::Series(1)), known(whole - guns));
            let m = b.build().unwrap();
            let tree = Tree::of(&m.rows);
            let l = level::level(&m, &tree, &[], &Memory { colours: &[], opened: &[] }, &Room { sub_rows: 12, small: true, rules: rules(&kit.tokens), tokens: &kit.tokens });
            let guns_part = l.parts.iter().find(|p| p.name == "Guns").unwrap();
            assert_eq!(guns_part.open, guns > 600, "{mode:?}: the rule is held both in a part opened across the level and in one shaded inside its tile");
            let own = &guns_part.own;
            let smallest = own.iter().filter(|o| matches!(o.piece, Piece::Row(_))).filter_map(|o| o.amount).fold(f64::INFINITY, f64::min);
            let other = own.iter().find(|o| matches!(o.piece, Piece::Other { .. })).and_then(|o| o.amount);
            assert!(other.is_none_or(|o| o <= smallest), "{mode:?} Guns at {guns} of {whole}: its own Other ({other:?}) holds more than the smallest own part named beside it ({smallest})");
            assert!(own.iter().filter(|o| matches!(o.piece, Piece::Row(_))).count() >= 3, "{mode:?} Guns at {guns} of {whole}: its own parts are still drawn");
        }
    }
}

#[test]
fn a_label_on_a_dimmed_mark_is_drawn_whole_in_an_ink_that_reads_on_the_fill_actually_drawn() {
    for mode in [Mode::Light, Mode::Dark] {
        let kit = Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), ..Kit::new() };
        let cx = kit.cx();
        let ground = cx.ink(scene_style::ColourRole::GlassPanelFlat);
        for form in [Form::Parts, Form::Ring, Form::Mosaic] {
            let mut b = BreakdownBuilder::new(1, form, "Held", Format::Integer);
            b.title("Territory").unit("States").whole(known(1_000));
            for (k, v) in [400, 300, 200, 100].into_iter().enumerate() {
                b.part(&format!("p{k}"), Who::new(TextValue::Known(widget_core::Text::new(["Arvenia", "Belmar", "Cordia", "Dravia"][k]).unwrap()), Paint::Series(u8::try_from(k).unwrap())), known(v));
            }
            let mut m = (*b.build().unwrap()).clone();
            m.spec.0.labels = true;
            let m = Valid::new(m).unwrap();
            let mut state = BreakdownState::default();
            state.list.hover = Some(row("p3"));
            let l = crate::breakdown::layout::layout(&m, None, &state, scene_marks::Rect::new(0.0, 0.0, 640.0, 320.0), &cx);
            let fills: Vec<(scene_marks::Rect, scene_marks::Color)> = l.picture.iter().filter_map(|m| match m {
                crate::breakdown::Mark::Fill { rect, colour, .. } if colour.a() < u8::MAX => Some((*rect, *colour)),
                _ => None,
            }).collect();
            let mut checked = 0;
            for m in &l.picture {
                let crate::breakdown::Mark::Text { key, ink, origin, .. } = m else { continue };
                let dimmed_label = (0..3).any(|k| [*key == crate::breakdown::layout::key("segment label", &row(&format!("p{k}"))), *key == crate::breakdown::layout::key("arc label", &row(&format!("p{k}"))), *key == crate::breakdown::layout::key("tile name", &row(&format!("p{k}")))].contains(&true));
                if !dimmed_label {
                    continue;
                }
                checked += 1;
                let whole = crate::breakdown::layout::on_fill(scene_marks::Color::rgba(0, 0, 0, u8::MAX), &cx).a().min(crate::breakdown::layout::on_fill(scene_marks::Color::rgba(255, 255, 255, u8::MAX), &cx).a());
                assert!(ink.a() >= whole, "{mode:?} {form:?}: the label is not faded with its mark ({} < {whole})", ink.a());
                let over = |top: scene_marks::Color, under: scene_marks::Color| widget_core::ctx::mix(under, scene_marks::Color::rgba(top.r(), top.g(), top.b(), u8::MAX), f32::from(top.a()) / 255.0);
                let at = |r: &scene_marks::Rect| r.contains(*origin) || r.contains(scene_marks::Point::new(origin.x + 1.0, origin.y - 1.0));
                let beneath = l.picture.iter().filter_map(|m| match m {
                    crate::breakdown::Mark::Fill { rect, colour, .. } if colour.a() == u8::MAX && at(rect) => Some(*colour),
                    _ => None,
                }).next_back().unwrap_or(ground);
                if let Some((_, fill)) = fills.iter().find(|(r, _)| at(r)) {
                    let drawn = over(*fill, beneath);
                    let s = |c: scene_marks::Color| scene_style::Srgb8::new(c.r(), c.g(), c.b());
                    let ratio = scene_style::contrast_ratio(s(over(*ink, drawn)), s(drawn));
                    assert!(ratio >= 4.5, "{mode:?} {form:?}: a label over a dimmed mark reads at {ratio:.2}:1");
                }
            }
            assert!(checked > 0 || form == Form::Ring, "{mode:?} {form:?}: some labels sit on dimmed marks");
        }
    }
}

#[test]
fn the_bar_and_list_span_the_body_from_its_left_edge_and_a_rows_figures_end_at_the_bars_end() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Held", Format::Integer);
    b.title("Territory").unit("States").whole(known(100));
    b.part("a", plain("Arvenia"), known(60));
    b.part("b", plain("Belmar"), known(40));
    let m = b.build().unwrap();
    for w in [700.0, 1180.0] {
        let l = crate::breakdown::layout::layout(&m, None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, w, 400.0), &cx);
        let bar = crate::breakdown::bar_rect(&l).unwrap();
        assert_eq!((bar.x0, bar.x1), (0.0, w.min(cx.styles.breakdown.list_max_width)), "at {w}: the bar spans the body from its left edge up to a reading width, never a narrow column in the middle");
        let list = l.list.as_ref().unwrap();
        assert_eq!((list.rect.x0, list.rect.x1), (bar.x0, bar.x1), "at {w}: the list spans the bar");
        for r in &list.rows {
            let end = |kind: &'static str| r.marks.iter().find_map(|m| match m {
                crate::breakdown::Mark::Text { key, origin, text, .. } if *key == crate::breakdown::layout::key(kind, &r.piece) => Some(origin.x + text.width),
                _ => None,
            });
            assert!((end("share").unwrap() - bar.x1).abs() <= 1.0, "at {w}: the share ends at the bar's end");
        }
    }
}

#[test]
fn a_compact_amount_column_keeps_one_form_and_full_figures_when_they_are_no_wider() {
    let kit = Kit::new();
    let cx = kit.cx();
    let amounts = |parts: &[(&str, i64)]| -> Vec<String> {
        let mut b = BreakdownBuilder::new(1, Form::Parts, "Spent", Format::Integer);
        b.whole(known(parts.iter().map(|(_, v)| v).sum()));
        for (k, v) in parts {
            b.part(k, plain(&format!("A Rather Long Spending Category Called {k}")), known(*v));
        }
        let l = crate::breakdown::layout::layout(&b.build().unwrap(), None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, 250.0, 300.0), &cx);
        l.list.as_ref().unwrap().rows.iter().filter_map(|r| r.marks.iter().find_map(|m| match m {
            crate::breakdown::Mark::Text { key, text, .. } if *key == crate::breakdown::layout::key("amount", &r.piece) => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        })).collect()
    };
    assert_eq!(amounts(&[("a", 1961), ("b", 840), ("c", 720)]), ["1,961", "840", "720"], "a full figure as narrow as its short form stays full");
    let wide = amounts(&[("a", 194_632), ("b", 2_733), ("c", 762)]);
    assert!(wide.iter().all(|a| !a.contains(',')), "when a full figure is wider, the column shortens every figure, never one alone: {wide:?}");
}

#[test]
fn a_row_that_breaks_down_shows_its_cue_at_rest_and_its_figures_end_before_it() {
    let kit = Kit::new();
    let cx = kit.cx();
    for w in [700.0, 260.0] {
        let l = crate::breakdown::layout::layout(&spending(10, 500, 300, 500), None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, w, 300.0), &cx);
        let list = l.list.as_ref().unwrap();
        let cue = |r: &crate::breakdown::layout::ListRow| r.marks.iter().find_map(|m| match m {
            crate::breakdown::Mark::Text { key, origin, .. } if *key == crate::breakdown::layout::key("drill", &r.piece) => Some(origin.x),
            _ => None,
        });
        let land = list.rows.iter().find(|r| r.piece == row("land")).unwrap();
        let at = cue(land).unwrap_or_else(|| panic!("at {w}: Land breaks down, so it shows the cue with nothing hovered"));
        let share_end = land.marks.iter().find_map(|m| match m {
            crate::breakdown::Mark::Text { key, origin, text, .. } if *key == crate::breakdown::layout::key("share", &land.piece) => Some(origin.x + text.width),
            _ => None,
        });
        assert!(share_end.is_some_and(|e| e <= at), "at {w}: the share ends before the cue");
        let heavy = list.rows.iter().find(|r| r.piece == row(&child_key("land", "heavy")));
        assert!(heavy.is_none_or(|r| cue(r).is_some()), "at {w}: Heavy Tank breaks down further");
        let medium = list.rows.iter().find(|r| r.piece == row(&child_key("land", "medium")));
        assert!(medium.is_none_or(|r| cue(r).is_none()), "at {w}: a part without parts shows no cue");
    }
}

#[test]
fn the_largest_part_leads_and_when_its_open_parts_fill_the_room_the_other_parts_stay_one_row_each() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BreakdownBuilder::new(1, Form::Parts, "Used", Format::Integer);
    b.title("Military Factory Spending").unit("IC").whole(known(1_000));
    b.part("inf", plain("Rifle & Light Cannon Supplies"), known(260));
    for (i, v) in [86, 75, 29, 25, 22, 16, 7].into_iter().enumerate() {
        b.child("inf", &format!("i{i}"), plain(&format!("Infantry Kind {i}")), known(v));
    }
    b.part("arm", plain("Armored Vehicles"), known(740));
    for (i, v) in [710, 20, 5, 3, 2].into_iter().enumerate() {
        b.child("arm", &format!("a{i}"), plain(&format!("Armour Kind {i}")), known(v));
    }
    let m = b.build().unwrap();
    let l = crate::breakdown::layout::layout(&m, None, &BreakdownState::default(), scene_marks::Rect::new(0.0, 0.0, 800.0, 260.0), &cx);
    let pieces: Vec<&Piece> = l.entries.iter().map(|e| &e.piece).collect();
    assert_eq!(pieces.first(), Some(&&row("arm")), "the 74% group leads the list");
    let arm = l.level.parts.iter().find(|p| p.piece == row("arm")).unwrap();
    assert!(arm.open, "it opens across the level");
    assert!(arm.own.iter().all(|o| o.colour == arm.colour || o.colour == Colour::Other), "its parts are steps of its colour, so the bar shows the group, not a new hue");
    assert!(!pieces.iter().any(|p| matches!(p, Piece::Row(k) if k.as_str().starts_with(&child_key("inf", "")))), "the other group stays one row while its parts would run past the room: {pieces:?}");
    let every = crate::breakdown::layout::layout(&m, None, &BreakdownState { every: true, ..BreakdownState::default() }, scene_marks::Rect::new(0.0, 0.0, 800.0, 260.0), &cx);
    assert!(every.entries.iter().any(|e| e.piece == row(&child_key("inf", "i0"))), "an expanded widget opens every group");
}

#[test]
fn every_fill_a_family_writes_on_in_every_theme_dimmed_or_not_takes_a_label_ink_that_clears_the_text_floor() {
    use scene_style::{BuiltInTheme, ColourRole, RampKind};
    let s = |c: scene_marks::Color| scene_style::Srgb8::new(c.r(), c.g(), c.b());
    for built_in in BuiltInTheme::all() {
        for mode in [Mode::Dark, Mode::Light] {
            let theme = Theme::overridden(built_in.half(mode).inputs, &built_in.overrides(mode)).expect("a built-in theme derives");
            let kit = Kit { tokens: Tokens::resolve(&theme, Scale::ONE), ..Kit::new() };
            let cx = kit.cx();
            let rules = Rules::of(&cx.styles.breakdown, &kit.tokens);
            let mut fills: Vec<(String, scene_marks::Color)> = Vec::new();
            for slot in 0..u8::try_from(scene_style::SERIES_SLOTS).unwrap() {
                fills.push((format!("slot {slot}"), Paint::Series(slot).resolve(&kit.tokens)));
                fills.extend(level::shades(Colour::Slot(slot), rules, &kit.tokens).into_iter().enumerate().map(|(step, c)| (format!("slot {slot} step {step}"), c)));
            }
            for kind in [RampKind::Sequential, RampKind::Diverging] {
                fills.extend(kit.tokens.ramp(kind).steps().iter().enumerate().map(|(i, &c)| (format!("{kind:?} stop {i}"), c.into())));
            }
            for role in [ColourRole::StateGood, ColourRole::StateCaution, ColourRole::StateBad] {
                fills.push((role.name().to_owned(), cx.ink(role)));
            }
            fills.push(("other".to_owned(), crate::breakdown::layout::resolve(Colour::Other, &cx)));
            for (name, fill) in fills {
                for dim in [false, true] {
                    let drawn = crate::breakdown::layout::drawn_over(fill, dim, crate::breakdown::layout::ground(&cx), &cx);
                    let ink = crate::breakdown::layout::ink_on(fill, dim, &cx);
                    let ratio = scene_style::contrast_ratio(s(widget_core::ctx::over(ink, drawn)), s(drawn));
                    assert!(ratio >= scene_style::text_floor(), "{} {mode:?} {name} dimmed {dim}: its label reads at {ratio:.2}:1", built_in.id);
                }
            }
        }
    }
}

#[test]
fn hovering_a_ring_sector_keeps_its_unlifted_inner_band_hittable_so_hover_never_flickers() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BreakdownBuilder::new(1, Form::Ring, "Spent", Format::Integer);
    b.whole(known(100));
    b.part("a", Who::new(TextValue::Known(widget_core::Text::new("Decisions").unwrap()), Paint::Series(0)), known(60));
    b.part("b", Who::new(TextValue::Known(widget_core::Text::new("Advisors").unwrap()), Paint::Series(1)), known(40));
    let model = b.build().unwrap();
    let mut p = panel(&kit, model, (480.0, 280.0));

    let (centre, (r0, r1), (a0, a1)) = p
        .layout()
        .unwrap()
        .picture
        .iter()
        .find_map(|m| match *m {
            crate::breakdown::layout::Mark::Sector { centre, radii, angles, .. } => Some((centre, radii, angles)),
            _ => None,
        })
        .expect("resting ring emits sectors");
    let mid_angle = f32::midpoint(a0, a1);
    let inner_edge_radius = r0 + cx.styles.breakdown.ring_lift * 0.25;
    assert!(inner_edge_radius < r1, "test point lies inside the resting sector's inner lift band");
    let pointer = scene_marks::Point::new(centre.x + inner_edge_radius * mid_angle.cos(), centre.y + inner_edge_radius * mid_angle.sin());

    let _ = p.pointer_move(&cx, pointer);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(1.0));
    let first = p.state().list.hover.clone();
    assert!(first.is_some(), "pointer on inner edge band hovers the sector");

    for _ in 0..4 {
        let _ = p.pointer_move(&cx, pointer);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &Clock::still(1.0));
        assert_eq!(p.state().list.hover, first, "lifting the sector must not pull the hit target out from under the pointer");
    }
}
