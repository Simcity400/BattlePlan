use scene_marks::{Fades, Point, Rect, Role, Scene, Tween};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

use widget_core::body::{Action, Body, Failure, Refusal, Retry, Span, Subject};
use widget_core::family::{Button, Family, Hit, Input, Intent, Mods, Nav, Rest};
use widget_core::frame::{self, CountryChip, FrameContent, FrameControl, TimeChip, ViewSwitch};
use widget_core::list::{ListEvent, ListRules, ListState, Rows};
use widget_core::out::{Axis, AxisKey, Moving, Out, Target};
use widget_core::panel::Panel;
use widget_core::pose::{Clock, Pose};
use widget_core::testing::MonoMeasure;
use widget_core::tooltip::Tooltip;
use widget_core::fact::{Drawn, Shown};
use widget_core::model::Valid;
use widget_core::{Art, Ctx, states};

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

fn hit<T>(target: T, at: Point) -> Option<Hit<T>> {
    Some(Hit { target, rect: Rect::default(), local: at })
}

fn kit() -> Kit {
    Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
}

fn content() -> FrameContent {
    FrameContent {
        title: "Army size".into(),
        icon: Some(Art::new("icon:army", "A")),
        icon_ink: None,
        summary: Some("Ranked by divisions".into()),
        country: Some(CountryChip { label: "Arvenia".into(), art: Some(Art::new("flag:ARV", "ARV")), count: None, shown: None, pinned: false }),
        views: Some(ViewSwitch { icon: widget_core::Icon::ChartBars, label: "Army size view".into(), choices: vec!["Race".into(), "Mix".into()], ids: Vec::new(), current: 0 }),
        time: Some(TimeChip::Live { playing: true }),
        editing: false,
        expand_key: None,
        expand_note: None,
        short: None,
        measure: None,
        busy: false,
        window: None,
        back: None,
        exported: None,
        expand: None,
        counted: None,
        campaign: None,
        pane: false,
    }
}

fn subject() -> Subject {
    Subject { subject: "naval losses".into(), things: "battles".into(), loading_label: None, pinned: true }
}

fn glyphs(t: &scene_marks::ShapedText) -> String {
    t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

fn folds_in_order(l: &frame::FrameLayout, w: i32) {
    let folded = |c: FrameControl| l.folded.contains(&c);
    assert!(!folded(FrameControl::Time) || w < 230 || (folded(FrameControl::ViewMenu) || l.controls.iter().all(|p| p.control != FrameControl::ViewMenu)) && l.icon.is_none(), "at {w} px the view and the widget icon go before the time: {:?}", l.folded);
    assert!(!folded(FrameControl::Country) || folded(FrameControl::Time), "at {w} px the time folds before the country: {:?}", l.folded);
    assert!(!folded(FrameControl::Measure) || folded(FrameControl::Country), "at {w} px the measure folds last: {:?}", l.folded);
}

#[test]
fn the_header_folds_its_chips_in_one_order_before_its_title_gives_way() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let c = FrameContent { measure: Some("Divisions".into()), expand: Some(widget_core::Expand::Expand), ..content() };
    let mut stages = Vec::new();
    let mut folded = 0;
    for w in (120..=900).rev().step_by(20) {
        let l = frame::layout(&c, w as f32, 300.0, true, &cx);
        stages.push(l.stage);
        let menu = l.controls.iter().find(|p| p.control == FrameControl::Menu).unwrap();
        assert!(menu.rect.x1 <= w as f32);
        for p in &l.controls {
            assert!(p.hit.width() >= k.styles.frame.hit_target - 1e-3, "{:?} hit {:?}", p.control, p.hit);
        }
        assert_eq!(l.summary.is_some(), l.stage == 0, "at {w} px only the widest stage keeps the summary");
        assert!(l.folded.len() >= folded, "at {w} px nothing comes back as the header narrows: {:?}", l.folded);
        folded = l.folded.len();
        folds_in_order(&l, w);
        let (_, title) = l.title.as_ref().expect("a title");
        assert!(!title.truncated || l.folded.contains(&FrameControl::Measure), "at {w} px the title is cut only once every chip has folded: {:?}", l.folded);
    }
    let mut sorted = stages.clone();
    sorted.sort_unstable();
    assert_eq!(stages, sorted, "stages only grow as the width falls");
    assert_eq!(stages.first(), Some(&0));
    let wide = frame::layout(&c, 900.0, 300.0, true, &cx);
    assert!(wide.folded.is_empty() && wide.measure.is_some(), "with room every chip shows: {:?}", wide.folded);
    let tiny = frame::layout(&c, 200.0, 300.0, true, &cx);
    assert!(tiny.folded.contains(&FrameControl::Time) && tiny.folded.contains(&FrameControl::Expand), "below 230 px the time and Expand fold into the gear: {:?}", tiny.folded);
    let tight = frame::layout(&c, 300.0, 300.0, true, &cx);
    assert!(tight.controls.iter().any(|p| p.control == FrameControl::Expand), "from 230 px Expand stays");
    assert_eq!(tight.controls.last().unwrap().rect.x1, 300.0 - k.styles.frame.tight_pad_right, "a compact header tightens its right padding");
}

#[test]
fn a_long_title_keeps_its_words_and_falls_back_to_its_short_title_before_it_is_cut() {
    crate::install();
    let k = kit();
    let f = &k.styles.frame;
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let top = CountryChip { label: "Top 10".into(), art: Some(widget_core::Icon::Globe.art()), count: Some(10), shown: None, pinned: false };
    let whole = "Political Power Spending Breakdown";
    let short = "PP Spending Breakdown";
    for country in [content().country, Some(top.clone())] {
        let c = FrameContent { title: whole.into(), short: Some(short.into()), country: country.clone(), measure: Some("Political Power".into()), expand: Some(widget_core::Expand::Expand), ..content() };
        let bare = FrameContent { country: None, views: None, time: None, measure: None, icon: None, short: None, ..c.clone() };
        let mut was_short = false;
        for w in (f.fold_time_width as i32..=1000).rev().step_by(10) {
            let l = frame::layout(&c, w as f32, 300.0, true, &cx);
            folds_in_order(&l, w);
            assert!(l.controls.iter().any(|p| p.control == FrameControl::Expand), "at {w} px Expand stays");
            let (_, title) = l.title.as_ref().expect("a title");
            let text = glyphs(title);
            let alone = frame::layout(&bare, w as f32, 300.0, true, &cx);
            let fits_alone = !alone.title.as_ref().expect("a title").1.truncated;
            if text == whole {
                assert!(!title.truncated, "at {w} px the whole title shows whole");
            } else if text == short {
                assert!(!fits_alone, "at {w} px the short title shows only where the whole one cannot fit even with every chip folded");
                assert!(title.truncated, "at {w} px the short title names the whole one on hover and to speech");
                was_short = true;
            } else {
                let kept = text.strip_suffix('\u{2026}').unwrap_or_else(|| panic!("at {w} px a cut title ends in an ellipsis: {text:?}"));
                assert!(kept.is_empty() || short.strip_prefix(kept).is_some_and(|rest| rest.starts_with(' ')), "at {w} px only the short title is cut, after a whole word: {kept:?}");
                assert!(l.folded.contains(&FrameControl::Measure), "at {w} px a title is cut only once every chip has folded");
            }
            assert!(!was_short || text != whole, "at {w} px the whole title does not come back as the header narrows");
            if let Some(chip) = l.controls.iter().find(|p| p.control == FrameControl::Country)
                && country.as_ref() == Some(&top)
            {
                assert_eq!(chip.label.as_deref(), Some("10"), "at {w} px the Top chip is its globe and count");
            }
            if let Some(time) = l.controls.iter().find(|p| p.control == FrameControl::Time) {
                assert!(matches!(&time.look, frame::Look::Chip { text: None, mark: Some(_), .. }), "at {w} px the live chip is its clock and dot alone");
            }
        }
        assert!(was_short, "a title too long for the narrowest header shows its short title there");
    }
}

#[test]
fn a_pane_is_headed_by_its_title_alone_and_sits_on_its_widgets_plate() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let draw = |c: &FrameContent| {
        let l = frame::layout(c, 900.0, 300.0, true, &cx);
        let mut out: Out<()> = Out::new();
        frame::marks(c, &l, None, true, false, &cx, &mut out);
        let (build, _) = out.finish();
        let mut scene = Scene::new();
        scene.reconcile(build, Fades::NONE);
        (l, scene)
    };
    let widget = FrameContent { expand: Some(widget_core::Expand::Expand), ..content() };
    let (l, scene) = draw(&widget);
    assert!(!l.controls.is_empty() && scene.painted_bounds(scene_marks::Key::of(("frame", "glass"))).is_some(), "a widget has its controls and its plate");
    let pane = FrameContent { pane: true, ..widget };
    let (l, scene) = draw(&pane);
    assert!(l.title.is_some(), "a pane is headed by its title");
    assert!(l.controls.is_empty() && l.grip.is_none(), "and carries no control of its own: {:?}", l.controls.iter().map(|p| p.control).collect::<Vec<_>>());
    assert!(scene.semantics().iter().all(|n| n.role != Role::Button), "nothing in it is a button");
    assert_eq!(scene.painted_bounds(scene_marks::Key::of(("frame", "glass"))), None, "it draws no plate of its own, so it sits on its widget's");
}

#[test]
fn a_widget_that_starts_or_stops_reading_keeps_its_header_layout() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let boxes = |l: &frame::FrameLayout| (l.stage, l.title.as_ref().map(|(x, t)| (*x, t.width)), l.icon, l.controls.iter().map(|p| (p.control, p.rect)).collect::<Vec<_>>(), l.folded.clone());
    for time in [TimeChip::Live { playing: true }, TimeChip::Pinned { hour: Some(24 * 365 * 4) }, TimeChip::Campaign] {
        for w in (160..=900).step_by(10) {
            let resting = FrameContent { time: Some(time), ..content() };
            let reading = FrameContent { busy: true, ..resting.clone() };
            let (at_rest, busy) = (frame::layout(&resting, w as f32, 300.0, true, &cx), frame::layout(&reading, w as f32, 300.0, true, &cx));
            assert_eq!(boxes(&busy), boxes(&at_rest), "at {w} px a {time:?} chip that spins while reading moves nothing in the header");
        }
    }
}

#[test]
fn the_expand_button_sits_just_left_of_the_gear_clear_of_every_chip_down_to_230_px_then_folds_into_the_gear_with_view_and_time() {
    use widget_core::Expand;
    crate::install();
    let k = kit();
    let f = &k.styles.frame;
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let map = FrameContent { title: "Campaign Map".into(), icon: Some(Art::new("icon:map", "M")), expand: Some(Expand::Expand), ..FrameContent::default() };
    let long = FrameContent { title: "Military Production Spending".into(), measure: Some("Fielded Manpower".into()), expand: Some(Expand::Restore), ..content() };
    for c in [FrameContent { expand: Some(Expand::Expand), ..content() }, long, map] {
        let named = format!("{} {}", c.expand.unwrap().label(), c.title);
        for w in (120..=1000).rev().step_by(5) {
            let l = frame::layout(&c, w as f32, 300.0, true, &cx);
            let at = l.controls.iter().position(|p| p.control == FrameControl::Expand);
            if (w as f32) < f.fold_time_width {
                assert!(at.is_none(), "below 230 px the header has no Expand button: {w} px");
                assert!(l.folded.contains(&FrameControl::Expand), "the gear offers it with the folded controls: {w} px {:?}", l.folded);
                continue;
            }
            assert!(!l.folded.contains(&FrameControl::Expand), "at {w} px Expand stays in the header: {:?}", l.folded);
            let at = at.unwrap_or_else(|| panic!("at {w} px the header keeps its Expand button"));
            let (button, gear) = (&l.controls[at], &l.controls[at + 1]);
            assert_eq!(gear.control, FrameControl::Menu, "at {w} px Expand is the last control before the gear");
            assert_eq!((button.rect.width(), button.rect.height(), button.rect.y0), (gear.rect.width(), gear.rect.height(), gear.rect.y0), "it is the gear's own size and line");
            assert!([f.control_gap, f.tight_control_gap].contains(&(gear.rect.x0 - button.rect.x1)), "at {w} px it keeps the control gap to the gear");
            assert!(button.hit.width() >= f.hit_target - 1e-3);
            assert_eq!(button.name, named);
            let clear = |r: &Rect| r.x1 <= button.rect.x0 || r.x0 >= button.rect.x1;
            for p in l.controls.iter().filter(|p| p.control != FrameControl::Expand) {
                assert!(clear(&p.rect), "at {w} px {:?} {:?} meets the Expand button {:?}", p.control, p.rect, button.rect);
            }
            assert!(l.measure.as_ref().is_none_or(|p| clear(&p.rect)), "at {w} px the measure meets the Expand button");
            let (x, title) = l.title.as_ref().expect("a title");
            assert!(x + title.width <= button.rect.x0, "at {w} px the title ends before the Expand button");
        }
    }
    for exempt in [FrameContent { editing: true, expand: Some(Expand::Expand), ..content() }, FrameContent { expand: None, ..content() }] {
        for w in [900.0, 200.0] {
            let l = frame::layout(&exempt, w, 300.0, true, &cx);
            assert!(!l.controls.iter().any(|p| p.control == FrameControl::Expand) && !l.folded.contains(&FrameControl::Expand), "edit mode and a frame offered no expansion lay no Expand button anywhere: {w} px");
        }
    }
}

#[test]
fn the_header_keeps_its_title_whole_and_names_its_measure_until_every_other_chip_has_folded() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let c = FrameContent { title: "Military Production Spending".into(), measure: Some("Fielded Manpower".into()), ..content() };
    let mut seen = Vec::new();
    for w in (120..=1000).rev().step_by(10) {
        let l = frame::layout(&c, w as f32, 300.0, true, &cx);
        let measure = l.measure.as_ref().map(|p| matches!(&p.look, frame::Look::Chip { text: Some(_), .. }));
        let view = l.controls.iter().find(|p| p.control == FrameControl::ViewMenu).map(|p| matches!(&p.look, frame::Look::Chip { text: Some(_), .. }));
        let (_, title) = l.title.as_ref().expect("a title");
        if let Some(frame::Look::Chip { text: Some(t), .. }) = l.measure.as_ref().map(|p| &p.look) {
            assert!(!t.truncated, "at {w} px the measure is named in full or folded into the gear, never cut");
        }
        assert_ne!(measure, Some(false), "at {w} px the measure is never a second icon beside the gear: it is named or it is in the gear");
        if title.truncated {
            assert!(l.icon.is_none() && measure.is_none(), "at {w} px the title is cut only once the icon and every chip have gone");
        }
        if measure.is_none() {
            assert!(view.is_none() && !l.controls.iter().any(|p| matches!(p.control, FrameControl::Country | FrameControl::Time)), "at {w} px the measure folds last: {:?}", l.folded);
        }
        assert_eq!(l.folded.contains(&FrameControl::Measure), measure.is_none(), "at {w} px the gear offers the measure exactly when the header folded it");
        assert_eq!(l.folded.contains(&FrameControl::ViewMenu), view.is_none(), "at {w} px and the view likewise");
        seen.push((measure, view));
    }
    for want in [(Some(true), Some(true)), (Some(true), Some(false)), (Some(true), None), (None, None)] {
        assert!(seen.contains(&want), "the header passes through {want:?} as it narrows: {seen:?}");
    }
    let compact = frame::layout(&FrameContent { title: "Army Size".into(), measure: Some("Fielded Manpower".into()), ..content() }, 340.0, 300.0, true, &cx);
    assert!(compact.measure.is_some() && !compact.folded.contains(&FrameControl::Measure), "at 340 px the measure keeps its name while other chips fold: {:?}", compact.folded);
    assert!(!compact.title.as_ref().is_some_and(|(_, t)| t.truncated), "and its title whole");
}

#[test]
fn a_live_time_chip_with_no_room_for_its_words_is_a_clock_with_the_live_dot_never_a_bare_dot() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let c = FrameContent { title: "Casualties Between Countries".into(), time: Some(TimeChip::Live { playing: true }), ..content() };
    let mut folded = 0;
    for w in (200..=1000).rev().step_by(20) {
        let l = frame::layout(&c, w as f32, 300.0, true, &cx);
        let Some(p) = l.controls.iter().find(|p| p.control == FrameControl::Time) else { continue };
        let frame::Look::Chip { text, mark, .. } = &p.look else { panic!("the time chip is a chip") };
        if text.is_none() {
            folded += 1;
            let r = mark.expect("a folded time chip keeps a mark");
            assert!(r.width() > k.styles.frame.time_icon_size && r.height() == k.styles.frame.time_icon_size, "at {w} px the folded live chip is a clock beside its dot, not a {}-point dot alone", r.width());
            let mut out: Out<()> = Out::new();
            frame::marks(&c, &l, None, false, true, &cx, &mut out);
            let (build, _) = out.finish();
            let mut scene = Scene::new();
            scene.reconcile(build, Fades::NONE);
            let key = scene_marks::Key::of(("frame", FrameControl::Time));
            assert!(scene.painted_bounds(key.child("dot")).is_some(), "at {w} px the live dot is drawn");
            let clock = (0..4_usize).any(|i| scene.painted_bounds(key.child("mark").child(i)).is_some() || (0..4_usize).any(|j| scene.painted_bounds(key.child("mark").child(i).child(j)).is_some()));
            assert!(clock, "at {w} px the clock is drawn with the live dot as its state");
        }
    }
    assert!(folded > 0, "some width folds the live chip's words away");
}

#[test]
fn the_view_switch_is_one_chip_naming_the_current_view_for_any_number_of_views_and_absent_for_one() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let with = |choices: &[&str]| FrameContent { views: Some(ViewSwitch { icon: widget_core::Icon::ChartLine, label: "Army size view".into(), choices: choices.iter().map(|c| (*c).to_owned()).collect(), ids: Vec::new(), current: 1 }), country: None, ..content() };
    let views = |c: &FrameContent, width: f32| frame::layout(c, width, 300.0, true, &cx).controls.into_iter().filter(|p| matches!(p.control, FrameControl::ViewMenu)).collect::<Vec<_>>();
    for choices in [&["Race", "Lines"][..], &["Race", "Lines", "Mix"], &["Race", "Lines", "Mix", "Table"]] {
        for width in [900.0, 420.0, 380.0] {
            let placed = views(&with(choices), width);
            assert_eq!(placed.len(), 1, "{} views at {width} px are one chip", choices.len());
            assert!(matches!(&placed[0].look, frame::Look::Chip { chevron: true, .. }), "the chip opens the view menu: {:?}", placed[0]);
            assert_eq!(placed[0].name, "Army size view: Lines", "the chip is named for the switch and the current view");
            let narrow = width < k.styles.frame.compact_width;
            assert_eq!(
                matches!(&placed[0].look, frame::Look::Chip { text: None, glyph: Some((_, widget_core::Icon::ChartLine)), .. }),
                narrow,
                "below the compact width the chip is the view's icon alone, above it the view's name: {width} px {:?}",
                placed[0].look
            );
        }
    }
    assert!(views(&with(&["Race"]), 900.0).is_empty(), "a single view draws no switch");
}

#[test]
fn below_the_compact_width_every_header_chip_is_an_icon() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let held = FrameContent { time: Some(TimeChip::Held { hour: 24 * 365 * 4 }), ..content() };
    let absent = FrameContent { country: Some(CountryChip { label: "Arvenia · Not at this date".into(), art: None, count: None, shown: None, pinned: false }), time: Some(TimeChip::Reading { hour: 24 * 365 * 4, spinner: false }), ..content() };
    for c in [content(), held, absent] {
        let wide = frame::layout(&c, 900.0, 300.0, true, &cx);
        assert!(wide.controls.iter().any(|p| matches!(&p.look, frame::Look::Chip { text: Some(_), .. })), "wide, the chips are named");
        let l = frame::layout(&c, 380.0, 300.0, true, &cx);
        for p in l.controls.iter().filter(|p| p.control != FrameControl::Menu) {
            assert!(matches!(&p.look, frame::Look::Chip { text: None, .. }), "{:?} at 380 px is an icon alone: {:?}", p.control, p.look);
            assert!(matches!(&p.look, frame::Look::Chip { flag: Some(_), .. } | frame::Look::Chip { mark: Some(_), .. } | frame::Look::Chip { glyph: Some(_), .. }), "{:?} still shows an icon", p.control);
        }
    }
}

struct Withheld;

impl widget_core::art::ArtAtlas for Withheld {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        (handle == "flag:WHD").then_some(scene_marks::ArtId(1))
    }

    fn placeholder(&self, sprite: scene_marks::ArtId) -> bool {
        sprite == scene_marks::ArtId(1)
    }
}

#[test]
fn a_compact_country_chip_whose_flag_is_missing_keeps_the_country_name() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0).with_art(&Withheld);
    let chip = |art: Art| FrameContent { measure: Some("Land".into()), country: Some(CountryChip { label: "Arvenia · Pinned".into(), art: Some(art), count: None, shown: None, pinned: true }), ..content() };
    let country = |c: &FrameContent, width: f32| frame::layout(c, width, 300.0, true, &cx).controls.into_iter().find(|p| p.control == FrameControl::Country).expect("a country chip").look;
    let flagged = chip(Art::new("flag:ARV", "ARV"));
    let compacted = (k.styles.frame.compact_width as i32..=900).rev().step_by(10).map(|w| w as f32).find(|w| frame::layout(&flagged, *w, 300.0, true, &cx).stage >= 2).expect("a width where the header compacts");
    assert!(matches!(country(&flagged, compacted), frame::Look::Chip { text: None, flag: Some(_), .. }), "with its flag, or while it loads, a compact chip is the flag alone");
    for unflagged in [chip(Art::missing("ARV", "No flag is recorded")), chip(Art::new("flag:WHD", "WHD"))] {
        assert!(matches!(country(&unflagged, compacted), frame::Look::Chip { text: Some(_), flag: None, .. }), "without its flag, a compact chip still names the country, never a bare placeholder");
        assert!(matches!(country(&unflagged, 380.0), frame::Look::Chip { text: None, flag: None, glyph: Some((_, widget_core::Icon::Flag)), .. }), "as an icon, a chip without its flag is the flag glyph");
        assert!(matches!(country(&unflagged, 900.0), frame::Look::Chip { text: Some(_), flag: Some(_), .. }), "in full, the missing flag keeps its named placeholder beside the name");
    }
}

#[test]
fn time_chip_labels_name_the_hour_the_figures_belong_to() {
    crate::install();
    let hour = 24 * 365 * 4 + 24 * 40;
    assert_eq!(TimeChip::Live { playing: false }.label(), "Live");
    assert_eq!(TimeChip::Campaign.label(), "Whole campaign");
    assert!(TimeChip::Held { hour }.label().starts_with("Held · "));
    assert!(TimeChip::Reading { hour, spinner: true }.label().starts_with("Reading · "));
    assert_eq!(TimeChip::Pinned { hour: None }.label(), "Pinned");
    assert_eq!(TimeChip::Range { span: None }.label(), "Date range");
    let modes = [TimeChip::Live { playing: false }, TimeChip::Campaign, TimeChip::Pinned { hour: Some(hour) }, TimeChip::Range { span: Some((hour, hour + 24)) }, TimeChip::Held { hour }];
    let folded: Vec<frame::Mark> = modes.iter().map(|t| t.mark_in(false, frame::Form::Icon)).chain([modes[0].mark_in(true, frame::Form::Icon)]).collect();
    for (at, mark) in folded.iter().enumerate() {
        assert!(*mark != frame::Mark::None, "a folded chip always draws its mode's symbol");
        assert!(folded[at + 1..].iter().all(|other| other != mark), "live, whole campaign, pinned, range, held and loading each fold to their own symbol");
    }
}

#[test]
fn frame_controls_carry_hit_targets_and_spoken_names_that_map_to_actions() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let c = FrameContent { expand: Some(widget_core::Expand::Expand), ..content() };
    let l = frame::layout(&c, 900.0, 300.0, true, &cx);
    let mut out: Out<()> = Out::new();
    frame::marks(&c, &l, None, true, false, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    let nodes = scene.semantics();
    let names: Vec<&str> = nodes.iter().filter(|n| n.role == Role::Button).map(|n| n.name.as_str()).collect();
    for want in ["Configure Army size", "Expand Army size", "Army size: choose countries", "Army size: time, Live", "Army size view: Race"] {
        assert!(names.contains(&want), "{want} missing from {names:?}");
    }
    for p in &l.controls {
        let at = p.rect.centre();
        let got = scene.hit(at).and_then(|key| picture.target(key));
        assert_eq!(got, Some(Target::Frame(p.control)), "{:?} at {at:?}", p.control);
    }
}

fn state(body: &Body) -> (Vec<String>, Vec<Target<()>>, bool) {
    drawn(|cx, rect, out| states::marks(body, &body.text(&subject()), rect, cx, out))
}

fn drawn(draw: impl FnOnce(&Ctx<'_>, Rect, &mut Out<()>)) -> (Vec<String>, Vec<Target<()>>, bool) {
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut out: Out<()> = Out::new();
    draw(&cx, Rect::new(12.0, 38.0, 588.0, 390.0), &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    let spoken: Vec<String> = scene.semantics().into_iter().map(|n| n.name).collect();
    let mut targets: Vec<Target<()>> = picture.targets.values().cloned().collect();
    targets.sort_by_key(|t| format!("{t:?}"));
    let hatched = scene.draw_list().iter().any(|(r, _)| r.kind == scene_marks::record::kind::HATCH);
    (spoken, targets, hatched)
}

#[test]
fn every_body_state_draws_its_sentence_and_offers_its_actions() {
    crate::install();
    let failure = Failure { reason: None, detail: "socket closed".into() };
    let (spoken, targets, _) = state(&Body::Failed { failure, retry: Retry::Stream });
    assert!(spoken.iter().any(|s| s.starts_with("Couldn’t load naval losses.")));
    assert!(targets.contains(&Target::Action(Action::Retry(Retry::Stream))), "failed always offers retry");

    let (spoken, _, hatched) = state(&Body::NotRecorded { reason: Some("spy table absent".into()), span: Some(Span { first: 100, last: 200 }) });
    assert!(spoken.iter().any(|s| s.starts_with("Recording Gap · ")), "{spoken:?}");
    assert!(hatched, "a recording gap hatches the body");

    let missing = [
        (Body::NotRecorded { reason: Some("spy table absent".into()), span: None }, "spy table absent"),
        (Body::Refused { refusal: Refusal { subject: Some("convoy routes".into()), cause: None, reason: "Routes are drawn only for vanilla seas.".into(), detail: "sea zone table".into() } }, "Routes are drawn only for vanilla seas."),
    ];
    for (body, why) in missing {
        let (spoken, targets, hatched) = state(&body);
        assert_eq!(spoken, vec![format!("{} {why}", widget_core::body::STATE_NOT_RECORDED), "Change Time".to_owned()], "an unread reading says Not Recorded and its reason: {body:?}");
        assert_eq!(targets, vec![Target::Action(Action::ChangeTime)], "a pinned widget offers only to change time; its reason is on screen, so no hover repeats it: {body:?}");
        assert!(!hatched, "missing data is never a hatched box: {body:?}");
    }

    let (spoken, targets, hatched) = state(&Body::OutsideRecording { covers: Some(Span { first: 0, last: 1000 }) });
    assert_eq!(spoken.len(), 2, "{spoken:?}");
    assert!(spoken[0].starts_with("Outside Recording ") && spoken[0].contains('\u{2013}'), "a time outside the recording names the state and the range it covers: {spoken:?}");
    assert_eq!(spoken[1], "Change Time");
    assert_eq!(targets, vec![Target::Action(Action::ChangeTime)]);
    assert!(!hatched, "a time outside the recording is never a hatched box");

    let (spoken, targets, hatched) = state(&Body::NotApplicable { reason: "Estrel has no navy at this time.".into() });
    assert_eq!(spoken, vec![widget_core::body::NOTHING_SHOWN.to_owned()], "not applicable is the ordinary empty sentence");
    assert!(targets.is_empty() && !hatched, "an empty state offers nothing and hatches nothing");

    let (spoken, targets, hatched) = state(&Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: None, why: None } });
    assert_eq!(spoken, vec!["No Battles Yet".to_owned()]);
    assert!(targets.is_empty(), "an empty state with no reason offers no hover");
    assert!(!hatched, "an empty period draws no partial swatch");
    let why = "The total score multiplier is 0 in this recording, so the game gives every country a total score of 0.";
    let (spoken, targets, _) = state(&Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: Some("Every Country Scores 0".into()), why: Some(why.into()) } });
    assert_eq!(spoken, vec![format!("Every Country Scores 0 {why}")], "an empty state with a reason speaks it after its label");
    assert!(targets.is_empty(), "a reason shown whole has no hover card repeating it");
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut out: Out<()> = Out::new();
    let body = Body::Empty { reason: widget_core::body::EmptyReason::Nothing { message: Some("Every Country Scores 0".into()), why: Some(why.into()) } };
    states::marks(&body, &body.text(&subject()), Rect::new(0.0, 0.0, 300.0, 60.0), &cx, &mut out);
    let (_, short) = out.finish();
    assert_eq!(short.targets.values().cloned().collect::<Vec<Target<()>>>(), vec![Target::Note(why.into())], "a body too short to say the reason offers it on hover");
    let pick = widget_core::body::Pick::new("rankBy", "land", "Rank By Land");
    let said = states::Nothing { said: Some("Every Country Scores 0"), why: Some(&widget_core::body::Why::phrase(why)), pick: Some(&pick), ranked: false };
    let (spoken, targets, _) = drawn(|cx, rect, out| states::nothing("bars", 0, &said, rect, cx, out));
    assert_eq!(spoken, vec![format!("Every Country Scores 0 {why}"), "Rank By Land".to_owned()], "a family's empty state that offers a choice speaks it as its one button");
    assert_eq!(targets, vec![Target::Action(Action::Pick(pick.clone()))], "and the button carries the option it sets");

    let gone = "The chosen war is not in this recording at this hour.";
    let (spoken, targets, hatched) = state(&widget_core::body::Blocked::Gone(widget_core::body::Ask::titled("Chosen War Not Found").because(gone).offering(Action::Choose("Choose A War"))).body());
    assert_eq!(spoken, vec![format!("Chosen War Not Found {gone}"), "Choose A War".to_owned()], "a blocked state speaks its label, its reason, then its one control");
    assert_eq!(targets, vec![Target::Action(Action::Choose("Choose A War"))], "the control is a button; the reason is on its face, so no hover repeats it");
    assert!(!hatched, "a choice the user can make is never hatched as a gap");

    let (spoken, targets, _) = state(&Body::Choose { choice: widget_core::body::Choice::Country { prompt: None } });
    assert_eq!(spoken, vec!["Choose Country".to_owned()], "the body is its one action, never a sentence repeating it");
    assert!(targets.contains(&Target::Action(Action::ChooseCountry)));

    let (spoken, targets, _) = state(&Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: true });
    assert!(spoken.is_empty() && targets.is_empty(), "loading with nothing named says no word: {spoken:?}");
    let reading = Subject { loading_label: Some(TimeChip::Reading { hour: 24, spinner: true }.label()), ..subject() };
    let named = Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: true };
    assert_eq!(named.text(&reading).title, reading.loading_label, "a long wait says what it reads, in the time chip's words");
    let early = Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false };
    assert_eq!(early.text(&reading).title, None, "a brief wait is only the dots");
    let late = states::said_after(&early, true);
    assert_eq!(late, Some(named), "the wording comes once the wait passes the loading label delay");
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    for label_shown in [false, true] {
        let mut out: Out<()> = Out::new();
        let loading = Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown };
        states::marks(&loading, &loading.text(&subject()), Rect::new(12.0, 38.0, 588.0, 390.0), &cx, &mut out);
        let phases: Vec<f32> = out.picture().pulses.iter().map(|p| p.phase).collect();
        assert_eq!(phases.len(), k.styles.frame.busy_dot_count as usize, "one pulse a dot, the same for every family, however long the wait: {label_shown}");
        assert!(phases.windows(2).all(|w| w[1] > w[0]) && phases.iter().all(|p| (0.0..1.0).contains(p)), "the dots pulse one after another: {phases:?}");
    }

    for picture in [Body::Picture, Body::Waiting, Body::Held { since: 5 }] {
        let (spoken, targets, _) = state(&picture);
        assert!(spoken.is_empty() && targets.is_empty(), "{picture:?} leaves the body to the family");
    }
}

struct Five;

impl Rows<u8> for Five {
    fn len(&self) -> usize {
        5
    }
    fn target(&self, i: usize) -> u8 {
        i as u8
    }
    fn position(&self, t: &u8) -> Option<usize> {
        Some(usize::from(*t))
    }
    fn span(&self, i: usize) -> (f32, f32) {
        (i as f32 * 20.0, 20.0)
    }
    fn name(&self, i: usize) -> &str {
        ["Arvenia", "Belmar", "Belsen", "Cordia", "Dravia"][i]
    }
    fn viewport(&self) -> f32 {
        40.0
    }
    fn extent(&self) -> f32 {
        100.0
    }
}

#[test]
fn the_list_reducer_moves_focus_scrolls_it_into_view_and_activates_on_click() {
    crate::install();
    let rules = ListRules { click_slop: 4.0, typeahead_ms: 700 };
    let s = ListState::<u8>::default();
    let key = |nav| Input::Key { nav, mods: Mods::default(), time_ms: 0 };
    let (s, _) = s.reduce(&key(Nav::Down), &Five, &rules);
    assert_eq!(s.focus, Some(0));
    let (s, _) = s.reduce(&key(Nav::End), &Five, &rules);
    assert_eq!((s.focus, s.scroll.target()), (Some(4), 60.0));
    let (s, _) = s.reduce(&key(Nav::Home), &Five, &rules);
    assert_eq!((s.focus, s.scroll.target()), (Some(0), 0.0));
    let (s, e) = s.reduce(&key(Nav::Activate), &Five, &rules);
    assert_eq!(e, vec![ListEvent::Activate(0)]);
    let (escaped, _) = s.reduce(&key(Nav::Escape), &Five, &rules);
    assert_eq!(escaped.focus, None, "Escape leaves the list");
    let typed = |c, t| Input::Key { nav: Nav::Char(c), mods: Mods::default(), time_ms: t };
    let (s, _) = s.reduce(&typed('b', 1000), &Five, &rules);
    assert_eq!(s.focus, Some(1));
    let (s, _) = s.reduce(&typed('e', 1100), &Five, &rules);
    let (s, _) = s.reduce(&typed('l', 1200), &Five, &rules);
    let (s, _) = s.reduce(&typed('s', 1300), &Five, &rules);
    assert_eq!(s.focus, Some(2), "type-ahead extends the query within the reset window");
    let at = Point::new(10.0, 10.0);
    let (s, _) = s.reduce(&Input::Press { at, over: hit(3, at), button: Button::Primary }, &Five, &rules);
    let (s, e) = s.reduce(&Input::Release { at: Point::new(12.0, 11.0), over: hit(3, Point::new(12.0, 11.0)), button: Button::Primary }, &Five, &rules);
    assert_eq!(e, vec![ListEvent::Activate(3)]);
    let (s, _) = s.reduce(&Input::Press { at, over: hit(3, at), button: Button::Primary }, &Five, &rules);
    let (s, _) = s.reduce(&Input::Move { at: Point::new(40.0, 10.0), over: hit(3, Point::new(40.0, 10.0)) }, &Five, &rules);
    let (s, e) = s.reduce(&Input::Release { at: Point::new(40.0, 10.0), over: hit(3, Point::new(40.0, 10.0)), button: Button::Primary }, &Five, &rules);
    assert!(e.is_empty(), "a drag is not a click");
    let (s, _) = s.reduce(&Input::Wheel { at, delta: Point::new(0.0, 1000.0), step: widget_core::Step::Free }, &Five, &rules);
    assert_eq!(s.scroll.at(), 60.0, "the wheel stops at the end");
}

struct NoRows;

impl Rows<u8> for NoRows {
    fn len(&self) -> usize {
        0
    }
    fn target(&self, _: usize) -> u8 {
        unreachable!("an empty list has no rows")
    }
    fn position(&self, _: &u8) -> Option<usize> {
        None
    }
    fn span(&self, _: usize) -> (f32, f32) {
        (0.0, 0.0)
    }
    fn name(&self, _: usize) -> &str {
        ""
    }
    fn viewport(&self) -> f32 {
        40.0
    }
    fn extent(&self) -> f32 {
        0.0
    }
}

#[test]
fn a_row_that_left_the_model_is_no_longer_focused_or_hovered() {
    crate::install();
    let rules = ListRules { click_slop: 4.0, typeahead_ms: 700 };
    let key = |nav| Input::Key { nav, mods: Mods::default(), time_ms: 0 };
    let at = Point::new(10.0, 90.0);
    let (focused, _) = ListState::<u8>::default().reduce(&key(Nav::End), &Five, &rules);
    let (hovered, _) = focused.reduce(&Input::Move { at, over: hit(4, at) }, &Five, &rules);
    let (_, e) = focused.reduce(&key(Nav::Menu), &NoRows, &rules);
    assert_eq!(e, vec![ListEvent::Menu], "the menu always belongs to the widget");
    let (_, e) = focused.reduce(&key(Nav::Activate), &NoRows, &rules);
    assert!(e.is_empty(), "no activation of a removed row");
    let (s, _) = hovered.reduce(&Input::Wheel { at, delta: Point::new(0.0, 0.0), step: widget_core::Step::Free }, &NoRows, &rules);
    assert_eq!((s.hover, s.focus, s.pointed(&NoRows)), (None, None, None));
    assert_eq!((hovered.pointed(&NoRows), hovered.pointed(&Five)), (None, Some(4)), "a tooltip resolves only a row the list still holds");
}

struct Dot;

impl Family for Dot {
    type Model = ();
    type State = ();
    type Layout = ();
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &(), _: Rect, _: &Ctx<'_>) {}

    fn marks(_: &(), _: &(), _: &(), _: &Ctx<'_>, _: &mut Out<u8>) {}

    fn reduce(_: &(), _: &(), _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        ((), Vec::new())
    }

    fn pointed(_: &(), _: &(), _: &()) -> Option<u8> {
        None
    }

    fn tooltip(_: &(), _: &(), _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &()) -> Vec<Drawn> {
        Vec::new()
    }
}

fn unit() -> Valid<()> {
    Valid::new(()).expect("the unit model holds")
}

fn one_reading(fact: &str) -> Vec<Drawn> {
    vec![Drawn { subject: "".into(), fact: fact.into(), shown: Shown::Exact }]
}

fn point_on(panel: &Panel<Dot>, want: &Target<u8>) -> Point {
    (0..50)
        .flat_map(|y| (0..75).map(move |x| Point::new(x as f32 * 8.0 + 4.0, y as f32 * 8.0 + 4.0)))
        .find(|&p| panel.over(p).as_ref() == Some(want))
        .unwrap_or_else(|| panic!("{want:?} is not drawn"))
}

#[test]
fn frame_controls_and_state_actions_answer_only_a_primary_click() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut panel: Panel<Dot> = Panel::new(content(), subject(), (600.0, 400.0));
    panel.set_body(Body::Failed { failure: Failure { reason: None, detail: "socket closed".into() }, retry: Retry::Stream });
    panel.rebuild(&cx, Fades::NONE);
    let retry = point_on(&panel, &Target::Action(Action::Retry(Retry::Stream)));
    let menu = point_on(&panel, &Target::Frame(FrameControl::Menu));
    let click = |panel: &mut Panel<Dot>, at: Point, press: Button, release: Button| {
        panel.press(&cx, at, press);
        panel.release(&cx, at, release)
    };
    for at in [retry, menu] {
        assert!(click(&mut panel, at, Button::Secondary, Button::Secondary).is_empty(), "a right-click at {at:?} does nothing");
        assert!(click(&mut panel, at, Button::Secondary, Button::Primary).is_empty(), "a primary release with no primary press does nothing");
        assert!(click(&mut panel, at, Button::Primary, Button::Secondary).is_empty(), "a secondary release does not act for the primary press");
        panel.pointer_leave(&cx);
        panel.press(&cx, at, Button::Primary);
        panel.pointer_leave(&cx);
        assert!(panel.release(&cx, at, Button::Primary).is_empty(), "leaving cancels the press");
        panel.press(&cx, at, Button::Primary);
        panel.focus(&cx, false);
        assert!(panel.release(&cx, at, Button::Primary).is_empty(), "losing focus cancels the press");
    }
    assert_eq!(click(&mut panel, retry, Button::Primary, Button::Primary), vec![Intent::State(Action::Retry(Retry::Stream))]);
    assert_eq!(click(&mut panel, menu, Button::Primary, Button::Primary), vec![Intent::Control(FrameControl::Menu)]);
}

#[test]
fn tab_reaches_the_panel_then_each_header_control_in_reading_order_and_enter_opens_the_one_it_rests_on() {
    use widget_core::panel::KeyStop;
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut panel: Panel<Dot> = Panel::new(content(), subject(), (600.0, 400.0));
    panel.set_body(Body::Failed { failure: Failure { reason: None, detail: "socket closed".into() }, retry: Retry::Stream });
    panel.rebuild(&cx, Fades::NONE);
    panel.focus(&cx, true);
    let rings = |panel: &mut Panel<Dot>| {
        panel.rebuild(&cx, Fades::NONE);
        panel.scene().draw_list().len()
    };
    let at_rest = rings(&mut panel);
    let mut forward = Vec::new();
    while panel.tab(false) {
        forward.push(panel.keyed().expect("each tab that stays in the panel rests on a stop"));
        assert!(rings(&mut panel) > at_rest, "the stop at {:?} is ringed", forward.last());
    }
    let controls = [FrameControl::Country, FrameControl::ViewMenu, FrameControl::Time, FrameControl::Menu];
    assert_eq!(forward, std::iter::once(KeyStop::Panel).chain(controls.map(KeyStop::Control)).collect::<Vec<_>>(), "the panel first, then its header controls left to right");
    let xs: Vec<f32> = controls.iter().map(|control| point_on(&panel, &Target::Frame(*control)).x).collect();
    assert!(xs.windows(2).all(|pair| pair[0] < pair[1]), "that order is the order they are drawn in: {xs:?}");
    assert_eq!((panel.keyed(), rings(&mut panel)), (None, at_rest), "a tab past the last control leaves the panel to the page, unringed");
    assert!(panel.tab(true), "shift-tab comes back in at the last control");
    assert_eq!(panel.keyed(), Some(KeyStop::Control(FrameControl::Menu)));
    assert_eq!(panel.key(&cx, Nav::Activate, Mods::default(), 0), vec![Intent::Control(FrameControl::Menu)], "enter on the gear opens it as a click does");
    assert!(panel.key(&cx, Nav::Down, Mods::default(), 0).is_empty(), "arrows on a header control do not reach the body");
    panel.press(&cx, Point::new(300.0, 300.0), Button::Primary);
    assert_eq!((panel.keyed(), rings(&mut panel)), (None, at_rest), "a pointer press puts the keyboard stop away");
    assert!(panel.tab(false));
    panel.focus(&cx, false);
    assert_eq!(panel.keyed(), None, "losing focus forgets the stop");
}

#[test]
fn the_menu_is_drawn_while_the_panel_is_pointed_at_or_focused_and_is_always_reachable() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut panel: Panel<Dot> = Panel::new(content(), subject(), (600.0, 400.0));
    panel.set_body(Body::Failed { failure: Failure { reason: None, detail: "socket closed".into() }, retry: Retry::Stream });
    let ink = cx.ink(k.styles.frame.menu_mark).0;
    let hover_ink = cx.ink(k.styles.frame.menu_hover_mark).0;
    let count = |panel: &mut Panel<Dot>, color: u32| {
        panel.rebuild(&cx, Fades::NONE);
        panel.scene().draw_list().iter().filter(|(r, _)| r.color == color).count()
    };
    let at_rest = count(&mut panel, ink);
    assert!(at_rest > 0, "the settings gear is drawn at rest");
    assert!(panel.scene().semantics().iter().any(|n| n.name == "Configure Army size"), "the menu is spoken at rest");
    let menu = point_on(&panel, &Target::Frame(FrameControl::Menu));
    let before_hover = count(&mut panel, hover_ink);
    panel.pointer_move(&cx, menu);
    assert!(count(&mut panel, hover_ink) > before_hover, "hovering the gear switches it to hover ink");
    panel.press(&cx, menu, Button::Primary);
    assert_eq!(panel.release(&cx, menu, Button::Primary), vec![Intent::Control(FrameControl::Menu)], "and it answers");
    panel.pointer_leave(&cx);
    assert_eq!(count(&mut panel, ink), at_rest, "leaving returns the gear to resting ink");
}

#[test]
fn header_widget_icon_right_click_time_marks_and_pills_match_spec() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut c = content();
    c.icon = Some(widget_core::Icon::Factory.art());
    c.time = Some(TimeChip::Pinned { hour: Some(24 * 365 * 4) });
    let l = frame::layout(&c, 600.0, 300.0, true, &cx);
    let menu = l.controls.iter().find(|p| p.control == FrameControl::Menu).unwrap();
    assert_eq!((menu.rect.width(), menu.rect.height()), (28.0, 28.0), "settings button is 28x28");
    let country = l.controls.iter().find(|p| p.control == FrameControl::Country).unwrap();
    if let frame::Look::Chip { flag: Some(flag), chevron, .. } = &country.look {
        assert_eq!((flag.width(), flag.height()), (20.0, 13.0), "country flag is 20x13");
        assert!(*chevron, "country chip carries a chevron");
    } else {
        panic!("expected country chip with flag");
    }
    let time = l.controls.iter().find(|p| p.control == FrameControl::Time).unwrap();
    assert!(matches!(&time.look, frame::Look::Chip { mark: Some(m), chevron: true, .. } if m.width() == 12.0), "pinned time chip carries a 12px pin and chevron");

    c.time = Some(TimeChip::Campaign);
    let lc = frame::layout(&c, 600.0, 300.0, true, &cx);
    let time_c = lc.controls.iter().find(|p| p.control == FrameControl::Time).unwrap();
    assert!(matches!(&time_c.look, frame::Look::Chip { mark: Some(m), chevron: true, .. } if m.width() == 12.0), "campaign time chip carries a 12px history mark and chevron");

    let mut panel: Panel<Dot> = Panel::new(c, subject(), (600.0, 300.0));
    panel.rebuild(&cx, Fades::NONE);
    let icon_pt = point_on(&panel, &Target::Frame(FrameControl::Icon));
    panel.press(&cx, icon_pt, Button::Secondary);
    let intents = panel.release(&cx, icon_pt, Button::Secondary);
    assert!(
        matches!(intents.as_slice(), [Intent::IconMenu { .. }]),
        "right-clicking the widget icon emits the icon menu intent: {intents:?}"
    );
}

struct Lit;

impl Family for Lit {
    type Model = ();
    type State = bool;
    type Layout = ();
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &bool, _: Rect, _: &Ctx<'_>) {}

    fn marks(_: &(), _: &(), on: &bool, cx: &Ctx<'_>, out: &mut Out<u8>) {
        static STAMPS: std::sync::OnceLock<[scene_marks::Stamp; 2]> = std::sync::OnceLock::new();
        let stamps = STAMPS.get_or_init(|| [scene_marks::Stamp::fresh(), scene_marks::Stamp::fresh()]);
        out.group(scene_marks::Key::of("lit-group"), stamps[usize::from(*on)], |out| {
            out.area(0, Rect::new(0.0, 0.0, 600.0, 400.0));
            if *on {
                out.b.rect(scene_marks::Key::of("lit"), Rect::new(0.0, 0.0, 4.0, 4.0), &scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent)));
            }
        });
    }

    fn reduce(_: &(), _: &(), on: &bool, input: &Input<u8>, _: &Ctx<'_>) -> (bool, Vec<Intent>) {
        let clicked = matches!(input, Input::Release { over: Some(Hit { target: 0, .. }), button: Button::Primary, .. });
        (*on != clicked, Vec::new())
    }

    fn pointed(_: &(), _: &bool, _: &()) -> Option<u8> {
        None
    }

    fn tooltip(_: &(), _: &(), _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &()) -> Vec<Drawn> {
        one_reading("lit")
    }
}

#[test]
fn the_kit_clicks_both_panels_and_reports_what_each_kept_step_built() {
    crate::install();
    use widget_core::testing::{KeptKit, Poke, Step, kept_matches_full};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |_: &()| String::new();
    let check = KeptKit::<Lit> { cx, frame: content(), subject: subject(), fractions: &[0.0], layout: &view, targets: &|_| Vec::new(), acted: &widget_core::testing::acts_through_intents, refused: &[], seed: 1 };
    let step = |pokes: Vec<Poke>| Step { model: Some((unit(), None)), revision: 0, size: (600.0, 400.0), pokes };
    let stats = kept_matches_full(&check, &[step(Vec::new()), step(Vec::new()), step(vec![Poke::Click(Point::new(300.0, 300.0))])]).expect("kept matches full");
    assert_eq!(stats.len(), 3, "one figure per step");
    assert_eq!(stats[1].stats.records_built, 0, "an unchanged step builds nothing");
    assert!(stats[2].input.contains(&Poke::Click(Point::new(300.0, 300.0))), "the report names the input before the step");
    assert_eq!(stats[2].stats.records_built, 1, "the click reached the family on the kept panel and lit its mark");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Defect {
    None,
    LostRows,
    NarrowTarget,
    Tooltip,
    StaleSize,
    Intent,
    AnyRelease,
    TrustsOver,
    Silent,
    Lost,
    Upward,
    Swapped,
}

struct Mutant<const D: u8>;

#[derive(Clone, Debug, Default, PartialEq)]
struct MutantState {
    on: bool,
    pressed: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
struct MutantLayout {
    kept: bool,
    width: f32,
    stamp: scene_marks::Stamp,
}

const DEFECTS: [Defect; 12] = [Defect::None, Defect::LostRows, Defect::NarrowTarget, Defect::Tooltip, Defect::StaleSize, Defect::Intent, Defect::AnyRelease, Defect::TrustsOver, Defect::Silent, Defect::Lost, Defect::Upward, Defect::Swapped];

impl<const D: u8> Mutant<D> {
    fn defect() -> Defect {
        DEFECTS[usize::from(D)]
    }

    fn broken(l: &MutantLayout, d: Defect) -> bool {
        l.kept && Self::defect() == d
    }
}

impl<const D: u8> Family for Mutant<D> {
    type Model = ();
    type State = MutantState;
    type Layout = MutantLayout;
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &MutantState, body: Rect, _: &Ctx<'_>) -> MutantLayout {
        MutantLayout { kept: false, width: body.width(), stamp: scene_marks::Stamp::fresh() }
    }

    fn relayout(_: &(), _: Option<&()>, _: &MutantState, body: Rect, _: &Ctx<'_>, previous: widget_core::family::Previous<'_, Self>) -> MutantLayout {
        let width = if Self::defect() == Defect::StaleSize { previous.layout.width } else { body.width() };
        let stamp = if previous.layout.width == width { previous.layout.stamp } else { scene_marks::Stamp::fresh() };
        MutantLayout { kept: true, width, stamp }
    }

    fn marks(_: &(), l: &MutantLayout, _: &MutantState, cx: &Ctx<'_>, out: &mut Out<u8>) {
        out.group(scene_marks::Key::of("mutant"), l.stamp, |out| {
            out.area(0, Rect::new(0.0, 0.0, l.width, 400.0));
            out.area(3, Rect::new(0.0, 200.0, l.width, 400.0));
            out.b.rect(scene_marks::Key::of("bar"), Rect::new(0.0, 0.0, l.width, 4.0), &scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent)));
        });
        out.area(if Self::broken(l, Defect::NarrowTarget) { 2 } else { 1 }, Rect::new(7.0, 0.0, 10.0, 400.0));
        if Self::defect() == Defect::Swapped {
            let to = if l.kept { Rect::new(80.0, 0.0, 60.0, 100.0) } else { Rect::new(60.0, 0.0, 80.0, 100.0) };
            out.area(5, Tween::new(Rect::new(40.0, 0.0, 60.0, 100.0), to));
        }
        if Self::defect() == Defect::Lost && !l.kept {
            out.area(4, Rect::new(20.0, 0.0, 30.0, 100.0));
        }
        if !Self::broken(l, Defect::LostRows) {
            out.want_art(&std::sync::Arc::from("flag:mutant"), [20, 13]);
        }
    }

    fn reduce(_: &(), l: &MutantLayout, s: &MutantState, input: &Input<u8>, _: &Ctx<'_>) -> (MutantState, Vec<Intent>) {
        let on = |on: bool| MutantState { on, ..s.clone() };
        match input {
            Input::Move { over, .. } => (on(over.is_some()), Vec::new()),
            Input::Leave => (on(false), Vec::new()),
            Input::Press { over, .. } => (MutantState { pressed: over.as_ref().map(|h| h.target), ..s.clone() }, Vec::new()),
            Input::Release { .. } if Self::broken(l, Defect::Intent) => (s.clone(), vec![Intent::Announce("one".into())]),
            Input::Release { over: None, .. } if Self::defect() == Defect::Upward && s.pressed == Some(3) => (MutantState { pressed: None, ..s.clone() }, vec![Intent::Announce("two".into())]),
            Input::Release { over, .. } => {
                let trusted = Self::defect() == Defect::TrustsOver || over.as_ref().map(|h| h.target) == s.pressed;
                let acts = (over.is_some() && trusted) || Self::defect() == Defect::AnyRelease;
                let intents = if acts { vec![Intent::Announce("two".into())] } else { Vec::new() };
                (MutantState { pressed: None, ..s.clone() }, intents)
            }
            _ => (s.clone(), Vec::new()),
        }
    }

    fn pointed(_: &(), s: &MutantState, _: &MutantLayout) -> Option<u8> {
        s.on.then_some(0)
    }

    fn tooltip(_: &(), l: &MutantLayout, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        let title = if Self::broken(l, Defect::Tooltip) { "kept" } else { "fresh" };
        Some(Tooltip::new(title, None, Vec::new(), Rect::new(0.0, 0.0, 1.0, 1.0)))
    }

    fn drawn(_: &(), _: &MutantLayout) -> Vec<Drawn> {
        if Self::defect() == Defect::Silent { Vec::new() } else { one_reading("bar") }
    }
}

fn mutant_kept<const D: u8>(seed: u64) -> Result<(), String> {
    use widget_core::testing::{KeptKit, Step, kept_matches_full};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |l: &MutantLayout| format!("{:?}", l.width);
    let narrow = |l: &MutantLayout| {
        let lost = (Mutant::<D>::defect() == Defect::Lost && !l.kept).then(|| Rect::new(20.0, 0.0, 30.0, 100.0));
        let swapped = (Mutant::<D>::defect() == Defect::Swapped).then(|| Rect::new(40.0, 0.0, 60.0, 100.0));
        [Rect::new(7.0, 0.0, 10.0, 400.0), Rect::new(0.0, 0.0, l.width, 200.0), Rect::new(0.0, 200.0, l.width, 400.0)].into_iter().chain(lost).chain(swapped).collect()
    };
    let check = KeptKit::<Mutant<D>> { cx, frame: content(), subject: subject(), fractions: &[0.0, 1.0], layout: &view, targets: &narrow, acted: &widget_core::testing::acts_through_intents, refused: &[], seed };
    let step = || Step { model: Some((unit(), None)), revision: 0, size: (600.0, 400.0), pokes: Vec::new() };
    kept_matches_full(&check, &[step(), step(), step()]).map(|_| ())
}

#[test]
fn the_kit_sees_each_kind_of_kept_path_defect_its_steps_never_named() {
    crate::install();
    for seed in 0..DEFECTS.len() as u64 {
        assert_eq!(mutant_kept::<0>(seed), Ok(()), "a sound family passes whatever the seed");
    }
    let caught = [
        (Defect::LostRows, mutant_kept::<1>(0), "wants"),
        (Defect::NarrowTarget, mutant_kept::<2>(0), "the hit at Point { x: 8.0, y: 200.0 } differ"),
        (Defect::Tooltip, mutant_kept::<3>(0), "tooltips"),
        (Defect::StaleSize, mutant_kept::<4>(0), "Resize"),
        (Defect::Intent, mutant_kept::<5>(0), "intents"),
        (Defect::AnyRelease, mutant_kept::<6>(0), "released on"),
        (Defect::Silent, mutant_kept::<8>(0), "and its reading is empty"),
        (Defect::Lost, mutant_kept::<9>(0), "Some(Body(4)), Rect { x0: 20.0"),
        (Defect::Upward, mutant_kept::<10>(0), "a press on Some(Body(3)) released on Some(Body(0))"),
        (Defect::Swapped, mutant_kept::<11>(0), "posed at 0.75: the hit at"),
    ];
    for (defect, result, said) in caught {
        let e = result.expect_err(&format!("{defect:?} is caught"));
        assert!(e.contains(said), "{defect:?}: {e}");
    }
}

struct Stolen<const HAND: bool>;

impl<const HAND: bool> Family for Stolen<HAND> {
    type Model = ();
    type State = bool;
    type Layout = (Rect, scene_marks::Stamp);
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &bool, body: Rect, _: &Ctx<'_>) -> (Rect, scene_marks::Stamp) {
        (body, scene_marks::Stamp::fresh())
    }

    fn relayout(_: &(), _: Option<&()>, _: &bool, body: Rect, _: &Ctx<'_>, previous: widget_core::family::Previous<'_, Self>) -> (Rect, scene_marks::Stamp) {
        if previous.layout.0 == body { previous.layout } else { (body, scene_marks::Stamp::fresh()) }
    }

    fn marks(_: &(), (body, stamp): &(Rect, scene_marks::Stamp), _: &bool, cx: &Ctx<'_>, out: &mut Out<u8>) {
        let r = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::new(body.x0 + x0, body.y0 + y0, body.x0 + x1, body.y0 + y1);
        out.group(scene_marks::Key::of("stolen"), *stamp, |out| {
            out.owned(1, scene_marks::Reach::EXACT, |out| {
                out.b.rect(scene_marks::Key::of("bar"), Tween::new(r(100.0, 100.0, 200.0, 140.0), r(100.0, 100.0, 400.0, 140.0)), &scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent)));
            });
            if HAND {
                out.area(2, r(150.0, 90.0, 250.0, 150.0));
            }
        });
    }

    fn reduce(_: &(), _: &(Rect, scene_marks::Stamp), s: &bool, input: &Input<u8>, _: &Ctx<'_>) -> (bool, Vec<Intent>) {
        match input {
            Input::Move { over, .. } => (over.is_some(), Vec::new()),
            Input::Leave => (false, Vec::new()),
            _ => (*s, Vec::new()),
        }
    }

    fn pointed(_: &(), s: &bool, _: &(Rect, scene_marks::Stamp)) -> Option<u8> {
        s.then_some(1)
    }

    fn tooltip(_: &(), (body, _): &(Rect, scene_marks::Stamp), _: &u8, posed: Option<Rect>) -> Option<Tooltip> {
        Some(Tooltip::new("stolen", None, Vec::new(), posed.unwrap_or(*body)))
    }

    fn drawn(_: &(), _: &(Rect, scene_marks::Stamp)) -> Vec<Drawn> {
        one_reading("stolen")
    }
}

fn stolen_kept<const HAND: bool>() -> Result<(), String> {
    use widget_core::testing::{KeptKit, Step, kept_matches_full};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |l: &(Rect, scene_marks::Stamp)| format!("{:?}", l.0);
    let check = KeptKit::<Stolen<HAND>> { cx, frame: content(), subject: subject(), fractions: &[0.0, 1.0], layout: &view, targets: &|_| Vec::new(), acted: &widget_core::testing::acts_through_intents, refused: &[], seed: 0 };
    let step = || Step { model: Some((unit(), None)), revision: 0, size: (600.0, 400.0), pokes: Vec::new() };
    kept_matches_full(&check, &[step(), step()]).map(|_| ())
}

#[test]
fn an_area_registered_over_an_owned_mark_cannot_take_a_point_the_mark_paints() {
    crate::install();
    assert_eq!(stolen_kept::<false>(), Ok(()), "an owned mark alone picks its target wherever it is drawn");
    assert_eq!(stolen_kept::<true>(), Ok(()), "an area over part of an owned bar lies beneath it, so the kit's check holds");
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut p: Panel<Stolen<true>> = Panel::new(content(), subject(), (600.0, 400.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let body = p.body_rect().expect("a body");
    let at = |x: f32, y: f32| Point::new(body.x0 + x, body.y0 + y);
    p.pose(&cx, &Clock::still(0.0));
    assert_eq!((p.over(at(160.0, 120.0)), p.over(at(160.0, 95.0)), p.over(at(240.0, 120.0))), (Some(Target::Body(1)), Some(Target::Body(2)), Some(Target::Body(2))), "at rest the bar ends at 200: inside it the bar, above it and beyond it the area");
    p.pose(&cx, &Clock::still(0.5));
    assert_eq!(p.over(at(240.0, 120.0)), Some(Target::Body(1)), "halfway the bar has grown to 250 over the area, and the bar is picked where it is drawn");
}

#[test]
fn expected_facts_run_on_both_panels() {
    crate::install();
    use widget_core::testing::{Expected, KeptKit, Step, expected_facts_hold};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |l: &MutantLayout| format!("{:?}", l.width);
    let check = KeptKit::<Mutant<0>> { cx, frame: content(), subject: subject(), fractions: &[0.0], layout: &view, targets: &|_| Vec::new(), acted: &widget_core::testing::acts_through_intents, refused: &[], seed: 0 };
    let step = |pokes| Step { model: Some((unit(), None)), revision: 0, size: (600.0, 400.0), pokes };
    let steps = || vec![step(Vec::new()), step(vec![widget_core::testing::Poke::Move(Point::new(300.0, 200.0))])];
    let hovered = |p: &Panel<Mutant<0>>| if p.state().on { Ok(()) } else { Err("not hovered".to_owned()) };
    let never = |_: &Panel<Mutant<0>>| Err("this fact is false".to_owned());
    assert_eq!(expected_facts_hold(&check, &[Expected { name: "the pointer hovers", steps: steps(), holds: &hovered }]), Ok(()));
    let e = expected_facts_hold(&check, &[Expected { name: "a false fact", steps: steps(), holds: &never }]).unwrap_err();
    assert!(e.contains("a false fact") && e.contains("kept panel"), "{e}");
}

#[test]
fn a_picture_body_before_its_model_arrives_shows_loading() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut loading: Panel<Dot> = Panel::new(content(), subject(), (600.0, 400.0));
    loading.rebuild(&cx, Fades::NONE);
    for body in [Body::Picture, Body::Waiting, Body::Held { since: 5 }] {
        let mut early: Panel<Dot> = Panel::new(content(), subject(), (600.0, 400.0));
        early.set_body(body.clone());
        early.rebuild(&cx, Fades::NONE);
        assert_eq!(early.scene().draw_list(), loading.scene().draw_list(), "{body:?} without a model");
        early.set_model(unit(), None);
        early.rebuild(&cx, Fades::NONE);
        assert_ne!(early.scene().draw_list(), loading.scene().draw_list(), "{body:?} with its model");
    }
}

#[test]
fn pose_glides_rows_settles_on_seek_and_never_lets_the_axis_clip() {
    crate::install();
    let k = kit();
    let key = scene_marks::Key::of("row");
    let axis = AxisKey(scene_marks::Key::of("axis"));
    let build = |y: f32, target: f32, data: f32| {
        let mut out: Out<()> = Out::new();
        out.axis(Axis { key: axis, span: 200.0, target, data: Tween::from(data) });
        out.moving(Moving { key, x: 10.0, y, offset: 0.0, glide: true, axis: Some((axis, 1.0)), opacity: 1.0 });
        out.b.rect(scene_marks::Key::of("bar"), Rect::new(0.0, 0.0, 50.0, 10.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        out.finish()
    };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let (b, p) = build(0.0, 100.0, 90.0);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    let (b, p) = build(80.0, 100.0, 300.0);
    scene.reconcile(b, Fades::NONE);
    let clock = Clock { dt: 1.0 / 60.0, fraction: 0.5, interval: 1.0, playing: true, reduced: false, reset: false };
    pose.apply(&p, &clock, &k.tokens, &mut scene);
    let t = scene.transform(key).unwrap();
    assert!(t.translate.y > 0.0 && t.translate.y < 80.0, "the row glides toward its slot: {}", t.translate.y);
    assert!(t.scale.x <= 200.0 / 300.0 + 1e-6, "data above the target raises the domain in the same frame");
    for _ in 0..120 {
        pose.apply(&p, &clock, &k.tokens, &mut scene);
    }
    assert!((scene.transform(key).unwrap().translate.y - 80.0).abs() < 1.0);
    let (b, p) = build(10.0, 100.0, 90.0);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    assert_eq!(scene.transform(key).unwrap().translate.y, 10.0, "a seek snaps");
}

#[test]
fn glided_stack_labels_never_overlap_while_they_trade_places() {
    crate::install();
    use widget_core::project::{Domain, Stack, StackItem};
    use scene_marks::Key;
    let k = kit();
    let axis = AxisKey(Key::of("y"));
    let (a, b) = (Key::of("a"), Key::of("b"));
    let build = |at_a: f32, at_b: f32| {
        let mut out: Out<()> = Out::new();
        out.domain(Domain { key: axis, target: (0.0, 100.0), data: Tween::from((0.0, 100.0)) });
        let item = |key, at| StackItem { key, x: 5.0, anchor: Tween::from(at), height: 10.0, leader: None, tie: None };
        out.stack(Stack { axis, px: (0.0, 100.0), lane: (0.0, 100.0), gap: 2.0, opacity: 1.0, glide: true, items: vec![item(a, at_a), item(b, at_b)] });
        out.b.rect(Key::of("bar"), Rect::new(0.0, 0.0, 50.0, 10.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        out.finish()
    };
    let at = |scene: &Scene, key| scene.transform(key).unwrap().translate.y;
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let (marks, picture) = build(20.0, 30.0);
    scene.reconcile(marks, Fades::NONE);
    pose.apply(&picture, &Clock::still(0.0), &k.tokens, &mut scene);
    assert_eq!((at(&scene, a), at(&scene, b)), (20.0, 32.0), "a still frame moves the colliding labels apart");
    let (marks, picture) = build(80.0, 30.0);
    scene.reconcile(marks, Fades::NONE);
    let clock = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    for frame in 0..180 {
        pose.apply(&picture, &clock, &k.tokens, &mut scene);
        let (y_a, y_b) = (at(&scene, a), at(&scene, b));
        assert!((y_a - y_b).abs() >= 12.0 - 1e-3, "frame {frame}: the labels overlap as they trade places, at {y_a} and {y_b}");
    }
    assert_eq!((at(&scene, a), at(&scene, b)), (80.0, 30.0), "each label settles exactly at its own line");
    assert!(!pose.apply(&picture, &clock, &k.tokens, &mut scene), "labels within half a pixel of their places rest there, rather than creeping closer every frame");
}

#[test]
fn rows_whose_shown_figures_tie_keep_their_order_and_cue_nothing_until_the_figures_part() {
    crate::install();
    use widget_core::out::Ranked;
    use scene_marks::{Color, Key, RectStyle};
    let k = kit();
    let row = |name: &'static str| Key::of(("row", name));
    let rows = |hour: i32, places: &[(&'static str, u32, &str)]| {
        let mut out: Out<()> = Out::new();
        out.clock(hour);
        for &(name, place, shown) in places {
            let key = row(name);
            let slots = out.ranked(Ranked { row: key, with: (None, None), place, enter: None, leave: None, up: key.child("up"), down: key.child("down"), tie: Some(widget_core::pose::tie_of(shown)) });
            for slot in [slots.up, slots.down] {
                out.b.set_slot(slot);
                out.b.rect(key.child(("mark", slot)), Rect::new(0.0, 0.0, 10.0, 10.0), &RectStyle::fill(Color::TRANSPARENT));
            }
            out.moving(Moving { key, x: 0.0, y: place as f32 * 20.0, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
            out.b.rect(key.child("bar"), Rect::new(0.0, 0.0, 10.0, 10.0), &RectStyle::fill(Color::TRANSPARENT));
        }
        out.finish()
    };
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let mut show = |hour: i32, places: &[(&'static str, u32, &str)], clock: &Clock, frames: usize| {
        let (b, p) = rows(hour, places);
        scene.reconcile(b, Fades::NONE);
        for _ in 0..frames.max(1) {
            pose.apply(&p, clock, &k.tokens, &mut scene);
        }
        (scene.transform(row("a")).unwrap().translate.y, scene.transform(row("b")).unwrap().translate.y, pose.cue(row("a")), pose.cue(row("b")))
    };
    show(10, &[("a", 0, "50%"), ("b", 1, "50%")], &Clock::still(0.0), 1);
    let (a, b, cue_a, cue_b) = show(11, &[("b", 0, "50%"), ("a", 1, "50%")], &tick, 120);
    assert_eq!((a, b), (0.0, 20.0), "two rows that still show the same figure keep the order they had, whichever leads underneath");
    assert_eq!((cue_a, cue_b), (None, None), "and swapping places among themselves cues no rise or fall");
    let (a, b, ..) = show(12, &[("b", 0, "51%"), ("a", 1, "50%")], &tick, 120);
    assert_eq!((a, b), (20.0, 0.0), "once the figures part, the rows take their places");
}

#[test]
fn ranked_rows_all_glide_to_their_places_crossing_enter_and_leave_just_below_the_list_and_a_jump_settles_without_a_cue() {
    crate::install();
    use widget_core::out::Ranked;
    use widget_core::pose::{cue_opacity, jumped, seconds};
    use scene_marks::{Color, Key, RectStyle};
    let k = kit();
    let cue = k.tokens.followers.rank_cue;
    let (show, fade, quick) = (seconds(cue.show_ms), seconds(cue.fade_ms), seconds(cue.jump_ms));
    let hours = i32::try_from(cue.jump_hour_count).expect("a jump is a few days");
    assert!(!jumped(Some(10), Some(10 + hours), cue.jump_hour_count) && jumped(Some(10), Some(11 + hours), cue.jump_hour_count));
    assert!(jumped(Some(500), Some(10), cue.jump_hour_count) && !jumped(None, Some(10), cue.jump_hour_count), "a seek back is a jump; a first reading is not");
    assert_eq!([cue_opacity(0.0, show, fade), cue_opacity(fade, show, fade), cue_opacity(show, show, fade), cue_opacity(show + fade, show, fade)], [0.0, 1.0, 1.0, 0.0]);
    let row = |name: &'static str| Key::of(("row", name));
    let rows = |hour: i32, places: &[(&'static str, u32)], below: bool| {
        let mut out: Out<()> = Out::new();
        out.clock(hour);
        let slide = below.then(|| places.len() as f32 * 20.0);
        for &(name, place) in places {
            let key = row(name);
            let slots = out.ranked(Ranked { row: key, with: (None, None), place, enter: slide, leave: slide, up: key.child("up"), down: key.child("down"), tie: None });
            for slot in [slots.up, slots.down] {
                out.b.set_slot(slot);
                out.b.rect(key.child(("mark", slot)), Rect::new(0.0, 0.0, 10.0, 10.0), &RectStyle::fill(Color::TRANSPARENT));
            }
            out.moving(Moving { key, x: 0.0, y: place as f32 * 20.0, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
            out.b.rect(key.child("bar"), Rect::new(0.0, 0.0, 10.0, 10.0), &RectStyle::fill(Color::TRANSPARENT));
        }
        out.finish()
    };
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let shown = |scene: &mut Scene, pose: &mut Pose, hour: i32, places: &[(&'static str, u32)], clock: &Clock, fades: Fades| {
        let (b, p) = rows(hour, places, true);
        scene.reconcile(b, fades);
        pose.apply(&p, clock, &k.tokens, scene);
        p
    };
    let y = |scene: &Scene, name: &'static str| scene.transform(row(name)).unwrap().translate.y;
    let opacity = |scene: &Scene, key: Key| scene.transform(key).map_or(0.0, |t| t.opacity);
    let names = ["a", "b", "c", "d"];

    shown(&mut scene, &mut pose, 10, &[("a", 0), ("b", 1), ("c", 2), ("d", 3)], &Clock::still(0.0), Fades::NONE);
    assert_eq!((pose.cue(row("a")), pose.cue(row("b"))), (None, None), "the first ranking shown cues nothing");

    let order = [("a", 2), ("b", 0), ("c", 3), ("d", 1)];
    let reversed = shown(&mut scene, &mut pose, 11, &order, &tick, Fades::NONE);
    assert_eq!(pose.cue(row("b")).map(|c| c.up), Some(true), "b rose");
    assert_eq!(pose.cue(row("a")).map(|c| c.up), Some(false), "a fell");
    for _ in 0..4 {
        pose.apply(&reversed, &tick, &k.tokens, &mut scene);
    }
    let early = names.map(|name| y(&scene, name));
    assert!(early.iter().zip([0.0, 20.0, 40.0, 60.0]).all(|(now, from)| (now - from).abs() > 0.0), "all four rows set off together, none waits for another: {early:?}");
    let mut piled = 0;
    for _ in 0..120 {
        pose.apply(&reversed, &tick, &k.tokens, &mut scene);
        let at = names.map(|name| y(&scene, name));
        for (i, (name, place)) in order.into_iter().enumerate() {
            assert_eq!(opacity(&scene, row(name)), 1.0, "{name} itself is never faded");
            let (from, to) = (i as f32 * 20.0, place as f32 * 20.0);
            assert!(at[i] >= from.min(to) - 0.5 && at[i] <= from.max(to) + 0.5, "{name} moves only between where it was and its place: {}", at[i]);
        }
        let mut sorted = at;
        sorted.sort_by(f32::total_cmp);
        piled += usize::from(sorted.windows(3).any(|w| w[2] - w[0] < 2.0));
    }
    assert_eq!(piled, 0, "every row moves at once toward its own place: two rows crossing pass each other, but rows never collapse onto one place");
    assert!(order.iter().all(|&(name, place)| (y(&scene, name) - place as f32 * 20.0).abs() < 1.0), "and all land on their places");
    assert!(opacity(&scene, row("b").child("up")) > 0.0 && opacity(&scene, row("b").child("down")) == 0.0, "b shows only its up cue");
    let mut held = 0.0;
    while held < show + fade + tick.dt {
        pose.apply(&reversed, &tick, &k.tokens, &mut scene);
        held += tick.dt;
    }
    assert_eq!((pose.cue(row("a")), pose.cue(row("b"))), (None, None), "the cue fades out after its time");

    let fades = Fades { enter: 0.0, exit: 1.0 };
    let joined = [("b", 0), ("d", 1), ("a", 2), ("e", 3)];
    shown(&mut scene, &mut pose, 12, &joined, &tick, fades);
    assert!(y(&scene, "e") > 60.0 && y(&scene, "e") <= 80.0, "a row joining the ranking starts just below the list, not from the bottom of the widget: {}", y(&scene, "e"));
    assert_eq!(pose.cue(row("e")), None, "a row joining is not cued");
    let leaving = y(&scene, "c");
    let mut faded = 1.0_f32;
    for _ in 0..30 {
        shown(&mut scene, &mut pose, 12, &joined, &tick, fades);
        let now = opacity(&scene, row("c"));
        assert!(now <= faded, "a row leaving fades as it slides out: {now} after {faded}");
        faded = now;
    }
    assert!(faded < 1.0, "the leaving row has faded");
    assert!(y(&scene, "c") > leaving && y(&scene, "c") <= 80.0 + 0.5, "a row leaving slides down to just below the list, no further: {} after {leaving}", y(&scene, "c"));
    assert!((y(&scene, "e") - 60.0).abs() < 1.0, "the joining row glided up into its place");

    let still = shown(&mut scene, &mut pose, 12, &joined, &Clock::still(0.0), Fades::NONE);
    pose.apply(&still, &Clock::still(0.0), &k.tokens, &mut scene);
    let jumped_to = shown(&mut scene, &mut pose, 13 + hours, &[("d", 0), ("b", 1), ("a", 2), ("e", 3)], &tick, Fades::NONE);
    assert_eq!((pose.cue(row("d")), pose.cue(row("b"))), (None, None), "a jump changes places without a cue");
    let mut settled = 0.0;
    while settled < quick + tick.dt {
        pose.apply(&jumped_to, &tick, &k.tokens, &mut scene);
        settled += tick.dt;
    }
    assert!((y(&scene, "b") - 20.0).abs() < 1.0 && (y(&scene, "d") - 0.0).abs() < 1.0, "after a jump the rows settle within the jump time: {} {}", y(&scene, "b"), y(&scene, "d"));

    let (b, p) = rows(14 + hours, &[("d", 0), ("b", 1), ("a", 2), ("e", 3), ("f", 4)], false);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &tick, &k.tokens, &mut scene);
    assert_eq!(y(&scene, "f"), 80.0, "in a list too long to show whole, a row scrolled into view does not slide in");
}

#[test]
fn two_rows_trading_places_every_frame_never_settle_on_top_of_each_other() {
    crate::install();
    use widget_core::out::Ranked;
    use scene_marks::Key;
    let k = kit();
    let row = |name: &'static str| Key::of(("row", name));
    let rows = |a_first: bool| {
        let mut out: Out<()> = Out::new();
        out.clock(10);
        for (name, place) in [("a", if a_first { 0 } else { 1 }), ("b", if a_first { 1 } else { 0 })] {
            let key = row(name);
            out.ranked(Ranked { row: key, with: (None, None), place, enter: Some(40.0), leave: Some(40.0), up: key.child("up"), down: key.child("down"), tie: None });
            out.moving(Moving { key, x: 0.0, y: place as f32 * 20.0, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
            out.b.rect(key.child("bar"), Rect::new(0.0, 0.0, 10.0, 10.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        }
        out.finish()
    };
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced: false, reset: false };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let (b, p) = rows(true);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    let y = |scene: &Scene, name: &'static str| scene.transform(row(name)).unwrap().translate.y;
    let (mut run, mut longest, mut apart) = (0, 0, 0);
    let (mut last, mut heading) = (y(&scene, "a"), 0.0_f32);
    for frame in 0..240 {
        let (b, p) = rows(frame % 2 == 1);
        scene.reconcile(b, Fades::NONE);
        pose.apply(&p, &tick, &k.tokens, &mut scene);
        let now = y(&scene, "a");
        let step = now - last;
        if step.abs() > 1e-3 {
            if heading != 0.0 && step.signum() != heading {
                assert!(last.abs() < 1.0 || (last - 20.0).abs() < 1.0, "a row finishes its pass before it turns back, never meeting the other halfway and returning: turned at {last}");
            }
            heading = step.signum();
        }
        last = now;
        let gap = (y(&scene, "a") - y(&scene, "b")).abs();
        run = if gap < 10.0 { run + 1 } else { 0 };
        longest = longest.max(run);
        apart += usize::from(gap >= 15.0);
    }
    assert!(longest <= 20, "rows whose order flips every frame pass each other quickly, never sitting on top of each other: {longest} frames together");
    assert!(apart >= 100, "between passes they sit near their own places: {apart} of 240 frames apart");
}

#[test]
fn a_bar_eases_its_drawn_length_while_its_reading_and_axis_hold_the_recorded_value() {
    crate::install();
    use widget_core::pose::seconds;
    let k = kit();
    let key = scene_marks::Key::of("bar");
    let axis = AxisKey(scene_marks::Key::of("axis"));
    let build = |value: f32| {
        let mut out: Out<()> = Out::new();
        out.axis(Axis { key: axis, span: 200.0, target: 100.0, data: Tween::from(value) });
        out.moving(Moving { key, x: 10.0, y: 0.0, offset: 0.0, glide: false, axis: Some((axis, 1.0)), opacity: 1.0 });
        out.length(key, Tween::from(value));
        out.b.rect(key.child("rect"), Rect::new(0.0, 0.0, value, 10.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        out.finish()
    };
    let drawn = |scene: &Scene, value: f32| scene.transform(key).unwrap().scale.x * value;
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced: false, reset: false };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let (b, p) = build(40.0);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    assert!((drawn(&scene, 40.0) - 80.0).abs() < 0.01, "at rest the bar is drawn at its value: 40 of 100 over 200 px");
    let (b, p) = build(90.0);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &tick, &k.tokens, &mut scene);
    let first = drawn(&scene, 90.0);
    assert!(first > 80.0 && first < 180.0, "the next frame draws the bar part of the way to 90: {first} px");
    assert_eq!(p.lengths[0].length.at(0.0), 90.0, "the reading itself still says 90; only the drawing trails");
    let settle = seconds(k.tokens.followers.bar_follower.settle_ms);
    let mut t = tick.dt;
    while t < settle + tick.dt {
        pose.apply(&p, &tick, &k.tokens, &mut scene);
        t += tick.dt;
    }
    assert!((drawn(&scene, 90.0) - 180.0).abs() < 2.0, "within the settle time the bar has caught up to within 2% of its step: {}", drawn(&scene, 90.0));
    let (b, p) = build(30.0);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &tick, &k.tokens, &mut scene);
    let eased = pose.length(key).unwrap();
    assert!(eased > 30.0, "a falling bar eases down too: {eased}");
    assert!(pose.shown(axis).unwrap() >= eased, "the axis never cuts an eased bar short: shown {:?}, bar {eased}", pose.shown(axis));
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    assert!((drawn(&scene, 30.0) - 60.0).abs() < 0.01, "a seek or pause draws the recorded length at once");
}

#[test]
fn an_axis_fitted_to_the_largest_bar_grows_with_that_bar_so_the_others_never_shrink_at_once() {
    crate::install();
    let k = kit();
    let axis = AxisKey(scene_marks::Key::of("axis"));
    let (lead, other) = (scene_marks::Key::of("lead"), scene_marks::Key::of("other"));
    let build = |top: f32| {
        let mut out: Out<()> = Out::new();
        out.axis(Axis { key: axis, span: 200.0, target: top, data: Tween::from(top) });
        for (key, value) in [(lead, top), (other, 50.0)] {
            out.moving(Moving { key, x: 0.0, y: 0.0, offset: 0.0, glide: false, axis: Some((axis, 1.0)), opacity: 1.0 });
            out.length(key, Tween::from(value));
            out.b.rect(key.child("rect"), Rect::new(0.0, 0.0, value, 10.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        }
        out.finish()
    };
    let drawn = |scene: &Scene, key, value: f32| scene.transform(key).unwrap().scale.x * value;
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced: false, reset: false };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let (b, p) = build(100.0);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    assert!((drawn(&scene, other, 50.0) - 100.0).abs() < 0.01, "at rest 50 of 100 fills half the span");
    let (b, p) = build(200.0);
    scene.reconcile(b, Fades::NONE);
    let mut least = f32::INFINITY;
    for _ in 0..90 {
        pose.apply(&p, &tick, &k.tokens, &mut scene);
        let (o, l) = (drawn(&scene, other, 50.0), drawn(&scene, lead, 200.0));
        assert!((l - 200.0).abs() < 0.01, "the leading bar fills the fitted axis every frame, never wobbling short of it: {l}");
        least = least.min(o);
    }
    let first = {
        let (b, p) = build(100.0);
        let (mut scene, mut pose) = (Scene::new(), Pose::new());
        scene.reconcile(b, Fades::NONE);
        pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
        let (b, p) = build(200.0);
        scene.reconcile(b, Fades::NONE);
        pose.apply(&p, &tick, &k.tokens, &mut scene);
        drawn(&scene, other, 50.0)
    };
    assert!(first > 75.0, "one frame after the leader doubles, the other bar is still near its old length, not halved at once: {first} px of 100");
    assert!((least - 50.0).abs() < 1.0, "it settles on its new share: {least}");
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    assert!((drawn(&scene, other, 50.0) - 50.0).abs() < 0.01, "a seek draws the recorded scale at once");
}

#[test]
fn playback_crossfades_only_changed_digits_and_cuts_a_change_that_lands_mid_fade() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let mut shown = scene_marks::Presented::default();
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 24.0, playing: true, reduced: false, reset: false };
    let mut step = |hour, value: &str, clock: Clock| {
        let mut out: Out<()> = Out::new();
        out.clock(hour);
        let text = cx.shape(value, scene_style::TypeRole::Figure, None);
        out.b.text(scene_marks::Key::of("value"), Point::new(0.0, 0.0), &text, scene_marks::Color::hex(0xffffff));
        let (build, picture) = out.finish();
        scene.reconcile(build, Fades::NONE);
        pose.apply(&picture, &clock, &k.tokens, &mut scene);
        shown.apply(&scene.patch());
        assert_eq!(shown.draw_list(), scene.draw_list());
        shown.draw_iter()
            .filter(|(r, _)| r.kind == scene_marks::record::kind::GLYPH)
            .map(|(r, _)| (char::from_u32(r.color2).unwrap(), scene_marks::Color(r.color).a()))
            .collect::<Vec<_>>()
    };
    let settle = Clock { dt: 1.0, ..tick };
    assert_eq!(step(1, "12", tick), [('1', 255), ('2', 255)]);
    let changed = step(2, "13", tick);
    assert!(matches!(changed[..], [('1', 255), ('3', 1..=254), ('2', 1..=254)]), "{changed:?}");
    assert!(step(3, "13", tick)[1].1 > changed[1].1, "a fresh hour with the same number continues the fade");
    assert_eq!(step(3, "13", Clock { playing: false, ..tick }), [('1', 255), ('3', 255)]);
    step(4, "14", tick);
    assert_eq!(step(5, "15", Clock { reduced: true, ..tick }), [('1', 255), ('5', 255)]);
    step(6, "16", tick);
    assert_eq!(step(7, "17", Clock { reset: true, ..tick }), [('1', 255), ('7', 255)]);
    step(8, "99", settle);
    assert_eq!(step(9, "100", tick).len(), 5);
    step(9, "100", settle);
    assert!(matches!(step(10, "101", tick)[..], [('1', 255), ('0', 255), ('1', 1..=254), ('0', 1..=254)]));
    assert_eq!(step(10, "101", settle), [('1', 255), ('0', 255), ('1', 255)]);
    step(11, "102", tick);
    assert_eq!(step(12, "103", tick), [('1', 255), ('0', 255), ('3', 255)], "a change that lands mid-fade cuts to the new figure");
    let missing = step(13, scene_marks::Unrecorded::Value.token(), tick);
    assert!(!missing.is_empty() && !missing.iter().any(|(ch, _)| ch.is_ascii_digit()));
    assert_eq!(step(14, "4", tick), [('4', 255)]);
    assert_eq!(step(15, "5", tick).len(), 2);
    let mut disabled = k.tokens;
    disabled.appearance.smooth_numbers = false;
    let (_, picture) = Out::<()>::new().finish();
    pose.apply(&picture, &tick, &disabled, &mut scene);
    shown.apply(&scene.patch());
    assert!(scene.is_settled());
    assert_eq!(shown.draw_iter().map(|(r, _)| scene_marks::Color(r.color).a()).collect::<Vec<_>>(), [255]);
}

#[test]
fn an_eased_mark_rides_its_row_and_trails_its_recorded_shape_by_a_nudge_that_snaps_on_seek_and_reduced_motion() {
    crate::install();
    use widget_core::out::Eased;
    use widget_core::pose::seconds;
    let k = kit();
    let (row, bar, cell) = (scene_marks::Key::of("row"), scene_marks::Key::of("bar"), scene_marks::Key::of("cell"));
    let (label, wedge) = (scene_marks::Key::of("label"), scene_marks::Key::of("wedge"));
    let build = |y: f32, x1: f32, t: f32| {
        let mut out: Out<()> = Out::new();
        out.moving(Moving { key: row, x: 0.0, y, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
        let rect = Tween::from(Rect::new(10.0, 2.0, x1, 8.0));
        out.eased(Eased::rect(bar, row, rect));
        out.b.rect(bar.child("rect"), rect, &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        out.eased(Eased::shade(cell, row, Tween::from(t)));
        out.b.rect(cell.child("rect"), Rect::new(0.0, 0.0, 5.0, 5.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        out.eased(Eased::shift(label, row, Tween::from(Point::new(x1, 5.0))));
        out.b.rect(label.child("rect"), Rect::new(x1, 0.0, x1 + 4.0, 4.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        out.eased(Eased::flip(wedge, row, Point::new(3.0, 20.0), if t > 0.5 { -1.0 } else { 1.0 }));
        out.b.rect(wedge.child("rect"), Rect::new(1.0, 16.0, 6.0, 20.0), &scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT));
        out.finish()
    };
    let ride = |scene: &Scene, key: scene_marks::Key| {
        let (t, r) = (scene.transform(key).unwrap(), scene.transform(row).unwrap());
        (t.translate.x - r.translate.x, t.translate.y - r.translate.y, t.scale.y)
    };
    let drawn_at = |scene: &Scene, x0: f32| scene.draw_list().into_iter().find(|(r, _)| r.a[0] == x0).expect("the mark is drawn").1;
    let slot = |scene: &Scene, _: scene_marks::Key| drawn_at(scene, 10.0);
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced: false, reset: false };
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let (b, p) = build(0.0, 50.0, 0.2);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    assert_eq!(slot(&scene, bar).nudge, [0.0; 4], "at rest the mark is drawn as recorded");
    assert_eq!((ride(&scene, label), ride(&scene, wedge)), ((0.0, 0.0, 1.0), (0.0, 0.0, 1.0)), "at rest a following mark and an upright wedge are drawn as recorded");
    let (b, p) = build(40.0, 150.0, 0.8);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &tick, &k.tokens, &mut scene);
    let s = slot(&scene, bar);
    assert!(s.nudge[2] < 0.0 && s.nudge[2] > -100.0, "the far edge starts on its way from 50 to 150: nudged by {}", s.nudge[2]);
    assert_eq!((s.nudge[0], s.nudge[1], s.nudge[3]), (0.0, 0.0, 0.0), "edges that did not change stay put");
    assert_eq!(scene.transform(bar), scene.transform(row), "it rides its row's glide");
    let shade = drawn_at(&scene, 0.0).shade;
    assert!(shade < 0.0 && shade > -0.6, "the shade eases from 0.2 toward 0.8: nudged by {shade}");
    let (dx, dy, _) = ride(&scene, label);
    assert!((dx - s.nudge[2]).abs() < 1e-3 && dy == 0.0, "a label drawn at the bar's new end is shifted back exactly as far as the bar's end trails: {dx} and {}", s.nudge[2]);
    let (_, ty, sy) = ride(&scene, wedge);
    assert!(sy > -1.0 && sy < 1.0 && (ty - 20.0 * (1.0 - sy)).abs() < 1e-3, "a wedge turning down passes through its centre line rather than flipping in one frame: scale {sy}");
    let settle = seconds(k.tokens.followers.bar_follower.settle_ms);
    let mut t = tick.dt;
    while t < settle + tick.dt {
        pose.apply(&p, &tick, &k.tokens, &mut scene);
        t += tick.dt;
    }
    assert!(slot(&scene, bar).nudge[2].abs() < 2.0, "within the settle time it has caught up: {}", slot(&scene, bar).nudge[2]);
    let (b, p) = build(40.0, 60.0, 0.1);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock { reduced: true, ..tick }, &k.tokens, &mut scene);
    assert_eq!(slot(&scene, bar).nudge, [0.0; 4], "reduced motion draws the recorded shape at once");
    assert_eq!((ride(&scene, label), ride(&scene, wedge)), ((0.0, 0.0, 1.0), (0.0, 0.0, 1.0)), "and the following label and the wedge with it");
    let (b, p) = build(40.0, 120.0, 0.9);
    scene.reconcile(b, Fades::NONE);
    pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
    assert_eq!(slot(&scene, bar).nudge, [0.0; 4], "a seek draws the recorded shape at once");
}

#[test]
fn a_label_on_a_fill_takes_the_light_ink_only_where_it_reads_as_text() {
    crate::install();
    use scene_marks::Color;
    let srgb = |c: Color| scene_style::Srgb8 { r: c.r(), g: c.g(), b: c.b() };
    let (light, dark) = (Color::rgba(255, 255, 255, 245), Color::rgba(24, 24, 27, 224));
    let mid = Color::rgba(0x4a, 0x9a, 0x4a, 255);
    let (on_light, on_dark) = (scene_style::contrast_ratio(srgb(light), srgb(mid)), scene_style::contrast_ratio(srgb(dark), srgb(mid)));
    assert!(on_light >= scene_style::mark_floor() && on_light < scene_style::text_floor() && on_dark > on_light, "a mid-tone fill where light ink clears 3:1 but not 4.5:1, and dark ink reads better: {on_light} and {on_dark}");
    assert_eq!(widget_core::ctx::readable_on(mid, light, dark), dark, "so a label on it takes the dark ink, for a label is text");
    let deep = Color::rgba(0x1f, 0x4f, 0x8f, 255);
    assert_eq!(widget_core::ctx::readable_on(deep, light, dark), light, "a fill light ink reads on as text keeps it");
    assert_eq!(widget_core::ctx::readable_on(Color::rgba(0xc8, 0xe6, 0xc8, 255), light, dark), dark, "a pale fill takes the dark ink");
}

#[test]
fn axis_tick_labels_never_overlap_while_the_axis_eases() {
    crate::install();
    use widget_core::out::{TickLabel, Ticks};
    let labels: Vec<TickLabel> = (0..=8).map(|i| TickLabel { key: scene_marks::Key::of(("tick", i)), at: i as f32 * 250_000.0, width: 60.0 }).collect();
    let ticks = Ticks { axis: AxisKey(scene_marks::Key::of("axis")), origin: 100.0, sign: 1.0, gap: 6.0, reach: 0.0, labels, opacity: 1.0 };
    for shown in [1_000_000.0_f32, 1_100_000.0, 1_400_000.0, 2_000_000.0, 3_000_000.0, 6_000_000.0] {
        let scale = 500.0 / shown;
        let placed: Vec<(f32, f32)> = ticks.placed(scale, shown).into_iter().zip(&ticks.labels).filter_map(|(left, l)| left.map(|x| (x, x + l.width))).collect();
        assert!(!placed.is_empty(), "the zero label always fits");
        for w in placed.windows(2) {
            assert!(w[1].0 >= w[0].1 + ticks.gap - 0.5, "at {shown} shown, labels {:?} and {:?} overlap", w[0], w[1]);
        }
        assert!(placed.iter().all(|&(l, r)| l >= 100.0 - 0.5 && r <= 600.0 + 0.5), "labels stay within the axis: {placed:?}");
    }
}

#[test]
fn the_last_tick_label_sits_centred_on_its_tick_when_the_axis_has_reach_past_its_end() {
    crate::install();
    use widget_core::out::{TickLabel, Ticks};
    let labels: Vec<TickLabel> = (0..=3).map(|i| TickLabel { key: scene_marks::Key::of(("tick", i)), at: i as f32 * 1_000_000.0, width: 20.0 }).collect();
    let tight = Ticks { axis: AxisKey(scene_marks::Key::of("axis")), origin: 100.0, sign: 1.0, gap: 6.0, reach: 0.0, labels, opacity: 1.0 };
    let roomy = Ticks { reach: 40.0, ..tight.clone() };
    let (shown, scale) = (3_000_000.0_f32, 300.0 / 3_000_000.0);
    let last = |t: &Ticks| t.placed(scale, shown)[3].expect("the last label is placed");
    assert_eq!(last(&tight), 380.0, "with no reach the last label is pushed left off its tick");
    assert_eq!(last(&roomy), 390.0, "with reach into the value gutter it is centred on its tick at 400");
}

#[test]
fn the_date_stamp_slot_keeps_one_width_and_its_parts_hold_still_as_the_date_changes() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let first = widget_core::date::first_hour_of_month(1936, 1).expect("1 Jan 1936");
    let slots: Vec<widget_core::date::DateSlots> = (0..widget_core::date::DAYS_PER_YEAR * 24).step_by(7).filter_map(|h| widget_core::states::stamp_slots(first + h, &cx)).collect();
    assert!(slots.len() > 1000);
    let width = slots[0].width;
    assert!(slots.iter().all(|s| (s.width - width).abs() < 0.01), "one width for every date and hour, sized for the widest");
    let x_of = |s: &widget_core::date::DateSlots, part: widget_core::date::Part| s.parts.iter().find(|p| p.part == part).map(|p| p.x);
    for part in [widget_core::date::Part::Month, widget_core::date::Part::Year, widget_core::date::Part::Time] {
        let x = x_of(&slots[0], part);
        assert!(slots.iter().all(|s| x_of(s, part) == x), "{part:?} starts at the same place for every date");
    }
    let day_end = |s: &widget_core::date::DateSlots| {
        let day = s.parts.iter().find(|p| p.part == widget_core::date::Part::Day).unwrap();
        day.x + cx.shape(&day.text, widget_core::states::STAMP_ROLE, None).width
    };
    assert!(slots.iter().all(|s| (day_end(s) - day_end(&slots[0])).abs() < 0.01), "the day is right-aligned in its slot");
    let wide = widget_core::date::date_slots(first, true, true, 4.0, |_, t| t.chars().count() as f32 * 8.0).unwrap();
    assert_eq!(wide.width, 2.0 * 8.0 + 4.0 + 3.0 * 8.0 + 4.0 + 4.0 * 8.0 + 4.0 + 7.0 * 8.0, "day, month, year and '· 23:00' slots, each a gap apart");
}

#[test]
fn a_held_widget_keeps_its_time_chip_spins_after_half_a_second_paused_or_two_playing_and_dims_only_when_paused() {
    crate::install();
    use widget_core::pose::seconds;
    use widget_core::states::{HeldLook, held_look};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let f = &k.styles.frame;
    let (spin, dim) = (seconds(f.held_badge_delay_ms), seconds(f.held_dim_ms));
    assert_eq!(held_look(spin * 0.9, false, f), HeldLook { spinner: false, dimmed: false }, "a brief hold looks like nothing happened");
    assert_eq!(held_look(spin, false, f), HeldLook { spinner: true, dimmed: false }, "after about half a second the chip spins");
    assert_eq!(held_look(dim, false, f), HeldLook { spinner: true, dimmed: true }, "paused, it dims after about two seconds");
    assert_eq!(held_look(dim * 10.0, true, f), HeldLook { spinner: true, dimmed: false }, "it never dims during playback");
    assert_eq!(held_look(dim * 0.9, true, f), HeldLook { spinner: false, dimmed: false }, "while playing, a picture waiting for its next hour is not a stall, so the chip stays still");
    assert_eq!(held_look(dim, true, f), HeldLook { spinner: true, dimmed: false }, "a picture held as long as a paused one takes to dim has stalled, and spins");

    let body = scene_marks::Key::of("body");
    let time = |panel: &Panel<Dot>| panel.semantics().into_iter().map(|node| node.name).find(|name| name.starts_with("Army size: time, ")).unwrap_or_default();
    let mut panel: Panel<Dot> = Panel::new(content(), subject(), (600.0, 400.0));
    panel.set_body(Body::Picture);
    panel.set_model(unit(), None);
    panel.rebuild(&cx, Fades::NONE);
    panel.set_frame(FrameContent { time: Some(TimeChip::Held { hour: 5 }), ..content() });
    panel.set_body(Body::Held { since: 5 });
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(time(&panel), "Army size: time, Live", "a held widget keeps its Live chip");
    assert_eq!(panel.scene().transform(body).unwrap().opacity, 1.0);
    let paused = Clock { dt: spin, fraction: 0.0, interval: f32::INFINITY, playing: false, reduced: false, reset: false };
    panel.pose(&cx, &paused);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(time(&panel), "Army size: time, Live, reading", "the Live chip spins");
    assert_eq!(panel.scene().transform(body).unwrap().opacity, 1.0, "not dimmed yet");
    let arcs = |panel: &Panel<Dot>| panel.scene().draw_list().into_iter().map(|(record, _)| record).filter(|record| record.kind == scene_marks::record::kind::SECTOR).collect::<Vec<_>>();
    let turning = arcs(&panel).into_iter().find(|arc| arc.b[3] > 0.0).expect("the spinner turns");
    let shape = |arc: &scene_marks::record::Record| (arc.a, [arc.b[0], arc.b[1], arc.b[2]], arc.color);
    panel.pose(&cx, &Clock { dt: 0.0, reduced: true, ..paused });
    panel.rebuild(&cx, Fades::NONE);
    let still = arcs(&panel);
    assert!(still.iter().all(|arc| arc.b[3] == 0.0) && still.iter().any(|arc| shape(arc) == shape(&turning)), "under reduced motion the spinner is drawn still, where it starts: {still:?}");
    panel.pose(&cx, &Clock { dt: 0.0, ..paused });
    panel.rebuild(&cx, Fades::NONE);
    assert!(arcs(&panel).iter().any(|arc| arc.b[3] == turning.b[3] && shape(arc) == shape(&turning)), "and turns again when motion is back");
    panel.pose(&cx, &Clock { dt: dim - spin, ..paused });
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.scene().transform(body).unwrap().opacity, f.held_opacity, "paused and held for two seconds, the picture dims");
    panel.pose(&cx, &Clock { playing: true, ..paused });
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.scene().transform(body).unwrap().opacity, 1.0, "playback never dims");
    panel.set_body(Body::Picture);
    panel.set_frame(content());
    panel.pose(&cx, &paused);
    panel.set_body(Body::Held { since: 6 });
    panel.set_frame(FrameContent { time: Some(TimeChip::Held { hour: 6 }), ..content() });
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(time(&panel), "Army size: time, Live", "a new hold starts again");
    let playing = Clock { dt: spin * 0.6, playing: true, ..paused };
    for hour in 7..12 {
        panel.pose(&cx, &playing);
        panel.set_body(Body::Held { since: hour });
        panel.set_frame(FrameContent { time: Some(TimeChip::Held { hour }), ..content() });
        panel.rebuild(&cx, Fades::NONE);
        assert_eq!(time(&panel), "Army size: time, Live", "a widget an hour behind playback whose picture keeps moving on is not stalled, so its chip never spins (hour {hour})");
    }
    panel.pose(&cx, &playing);
    panel.pose(&cx, &playing);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(time(&panel), "Army size: time, Live", "while playing, one picture held past half a second is still not a stall");
    panel.pose(&cx, &Clock { dt: dim, ..playing });
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(time(&panel), "Army size: time, Live, reading", "once one picture has been held for two seconds of playback the chip spins");
}

type Declare = fn(&mut Out<u8>);

fn declarations() -> Vec<(&'static str, Declare)> {
    use widget_core::out::Pulse;
    use widget_core::project::{Domain, Projection, Stack, StackItem};
    use scene_marks::Key;
    use std::sync::Arc;
    vec![
        ("moving", |out| {
            out.moving(Moving { key: Key::of("m"), x: 1.0, y: 2.0, offset: 0.0, glide: true, axis: Some((AxisKey(Key::of("x")), 1.0)), opacity: 1.0 });
        }),
        ("pulse", |out| {
            out.pulse(Pulse { key: Key::of("p"), low: 0.4, high: 1.0, period: 1.0, phase: 0.0, only_playing: true });
        }),
        ("axis", |out| out.axis(Axis { key: AxisKey(Key::of("x")), span: 200.0, target: 50.0, data: Tween::new(40.0, 45.0) })),
        ("domain", |out| out.domain(Domain { key: AxisKey(Key::of("y")), target: (0.0, 10.0), data: Tween::new((0.0, 8.0), (0.0, 9.0)) })),
        ("project", |out| {
            out.project(Projection { key: Key::of("series"), x: None, y: Some((AxisKey(Key::of("y")), (100.0, 0.0))), point: None, fade: None, opacity: 1.0 });
        }),
        ("stack", |out| {
            out.stack(Stack { axis: AxisKey(Key::of("y")), px: (100.0, 0.0), lane: (0.0, 100.0), gap: 2.0, opacity: 1.0, glide: false, items: vec![StackItem { key: Key::of("label"), x: 5.0, anchor: Tween::new(3.0, 4.0), height: 10.0, leader: None, tie: None }] });
        }),
        ("layered", |out| {
            out.layered([(Key::of("m"), 2.0)]);
        }),
        ("want_art", |out| out.want_art(&Arc::from("flag:1"), [20, 13])),
        ("wake_after", |out| out.wake_after(250)),
        ("clock", |out| out.clock(7)),
        ("ranked", |out| {
            out.ranked(widget_core::out::Ranked { row: Key::of("m"), with: (None, None), place: 2, enter: Some(90.0), leave: Some(90.0), up: Key::of("up"), down: Key::of("down"), tie: None });
        }),
        ("ordered", |out| {
            out.ordered(widget_core::out::Ranked { row: Key::of("o"), with: (None, None), place: 3, enter: None, leave: None, up: Key::of("o-up"), down: Key::of("o-down"), tie: None });
        }),
        ("length", |out| out.length(Key::of("m"), Tween::new(30.0, 40.0))),
        ("eased", |out| {
            out.eased(widget_core::out::Eased::rect(Key::of("eased"), Key::of("m"), Tween::new(Rect::new(0.0, 0.0, 10.0, 5.0), Rect::new(0.0, 0.0, 20.0, 5.0))));
        }),
        ("ticks", |out| {
            let labels = vec![widget_core::out::TickLabel { key: Key::of("tick"), at: 25.0, width: 20.0 }];
            out.ticks(widget_core::out::Ticks { axis: AxisKey(Key::of("x")), origin: 0.0, sign: 1.0, gap: 4.0, reach: 0.0, labels, opacity: 1.0 }, 4.0, 50.0);
        }),
        ("slide", |out| {
            out.slide(widget_core::out::Slide { key: Key::of("s"), at: Point::new(3.0, 4.0), offset: Point::new(1.0, 2.0), enter: None, leave: None, opacity: 1.0 });
        }),
        ("glide", |out| out.glide(0.25)),
    ]
}

const NOT_DECLARING: &[&str] = &["begin", "begin_body", "forget", "group", "retain_targets", "node", "owned", "area", "still", "set_root", "hit_frame", "members", "with_frame_out", "ride"];

#[test]
fn every_declaration_through_out_survives_a_kept_group() {
    crate::install();
    use scene_marks::{Color, Key, RectStyle, Stamp};
    let source = include_str!("../../widget-core/src/out.rs");
    let mut methods = Vec::new();
    for line in source.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("pub fn ")
            && let Some((name, args)) = rest.split_once('(')
            && args.starts_with("&mut self")
        {
            methods.push(name.split('<').next().unwrap_or(name).to_owned());
        }
    }
    let listed = declarations();
    for m in &methods {
        assert!(
            listed.iter().any(|(n, _)| n == m) || NOT_DECLARING.contains(&m.as_str()),
            "Out::{m} is not listed: add it to declarations() if it declares into the picture, or to NOT_DECLARING"
        );
    }
    for (name, _) in &listed {
        assert!(methods.iter().any(|m| m == name), "{name} is listed but Out has no such method");
    }
    let draw = |out: &mut Out<u8>, stamp: Stamp, scene: Option<&Scene>| {
        out.begin();
        if let Some(scene) = scene {
            out.b.bind(scene);
        }
        out.group(Key::of("g"), stamp, |out| {
            for (_, declare) in declarations() {
                declare(out);
            }
            out.b.rect(Key::of("r"), Rect::new(0.0, 0.0, 5.0, 5.0), &RectStyle::fill(Color::hex(0x123456)));
        });
    };
    let stamp = Stamp::fresh();
    let mut kept: Out<u8> = Out::new();
    let mut scene = Scene::new();
    draw(&mut kept, stamp, None);
    scene.reconcile_from(&mut kept.b, Fades::NONE);
    draw(&mut kept, stamp, Some(&scene));
    let mut fresh: Out<u8> = Out::new();
    draw(&mut fresh, stamp, None);
    let (a, b) = (kept.picture(), fresh.picture());
    assert_eq!(a.moving, b.moving, "moving");
    assert_eq!(a.axes, b.axes, "axis");
    assert_eq!(a.pulses, b.pulses, "pulse");
    assert_eq!(a.domains, b.domains, "domain");
    assert_eq!(a.projections, b.projections, "project");
    assert_eq!(a.stacks, b.stacks, "stack");
    assert_eq!(a.painted, b.painted, "layered");
    assert_eq!(a.wants, b.wants, "want_art, wake_after");
    assert_eq!(a.ranked, b.ranked, "ranked");
    assert_eq!(a.lengths, b.lengths, "length");
    assert_eq!(a.eased, b.eased, "eased");
    assert_eq!(a.ticks, b.ticks, "ticks");
    assert_eq!(a.hour, b.hour, "clock");
    scene.reconcile_from(&mut kept.b, Fades::NONE);
    assert_eq!(scene.last_reconcile().groups_kept, 1);
    let mut full = Scene::new();
    full.reconcile_from(&mut fresh.b, Fades::NONE);
    assert_eq!((scene.clock(), full.clock()), (Some(7), Some(7)), "clock");
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let (mut pk, mut pf) = (Pose::new(), Pose::new());
    pk.apply(kept.picture(), &Clock::still(1.0), &tokens, &mut scene);
    pf.apply(fresh.picture(), &Clock::still(1.0), &tokens, &mut full);
    for key in ["m", "p", "series", "label", "tick", "eased"] {
        assert_eq!(scene.transform(Key::of(key)), full.transform(Key::of(key)), "slot {key}");
    }
    assert!(scene.transform(Key::of("m")).is_some_and(|t| t.scale.x > 0.0), "the axis-scaled slot keeps its scale");
    assert_eq!(scene.draw_list(), full.draw_list());
}

#[test]
fn a_pulse_that_runs_while_paused_is_declared_once_and_waves_by_the_clock_inside_the_body_dimming() {
    crate::install();
    use widget_core::out::Pulse;
    use scene_marks::Key;
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let mut out: Out<u8> = Out::new();
    out.begin();
    out.begin_body(0.5);
    out.pulse(Pulse { key: Key::of("skeleton"), low: 0.4, high: 1.0, period: 1.0, phase: 0.0, only_playing: false });
    out.b.rect(Key::of("bone"), Rect::new(0.0, 0.0, 10.0, 10.0), &scene_marks::RectStyle::fill(scene_marks::Color::hex(0x123456)));
    assert!(out.picture().pulses.iter().all(|p| p.high <= 0.5 && p.low <= 0.2), "{:?}", out.picture().pulses);
    let mut scene = Scene::new();
    scene.reconcile_from(&mut out.b, Fades::NONE);
    let _ = scene.patch();
    let mut pose = Pose::new();
    let paused = Clock { dt: 0.25, fraction: 0.0, interval: 1.0, playing: false, reduced: false, reset: false };
    let mut written = Vec::new();
    for _ in 0..4 {
        pose.apply(out.picture(), &paused, &tokens, &mut scene);
        written.push(scene.patch().slots.len());
    }
    assert_eq!(written, [1, 0, 0, 0], "the pulse is declared on its first frame and never written again");
    let (_, slot) = scene.draw_list().into_iter().find(|(_, s)| s.wave().is_some()).expect("the skeleton's marks wave");
    let seen: Vec<f32> = [0.0, 0.25, 0.5, 0.75].iter().map(|&clock| slot.opacity_at(clock)).collect();
    assert!(seen.iter().any(|o| (o - seen[0]).abs() > 0.05), "the skeleton pulse moves while paused: {seen:?}");
    assert!(seen.iter().all(|o| *o <= 0.5 + 1e-6), "and stays inside the dimmed body: {seen:?}");
    assert!((seen[0] - 0.5).abs() < 1e-6 && (seen[2] - 0.2).abs() < 1e-6, "it starts at its high and is at its low half a period on: {seen:?}");
    pose.apply(out.picture(), &Clock { reduced: true, ..paused }, &tokens, &mut scene);
    assert_eq!(scene.wave(Key::of("skeleton")), None, "reduced motion holds it still at its high");
}

#[test]
fn the_loading_dots_pulse_in_turn_and_sit_still_at_full_ink_under_reduced_motion() {
    crate::install();
    use scene_marks::Key;
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let area = Rect::new(12.0, 38.0, 588.0, 390.0);
    let mut out: Out<u8> = Out::new();
    out.begin();
    states::busy(area, &cx, &mut out);
    let mut scene = Scene::new();
    scene.reconcile_from(&mut out.b, Fades::NONE);
    let _ = scene.patch();
    let n = k.styles.frame.busy_dot_count as usize;
    let dots = states::busy_dots(area, &cx);
    assert_eq!(dots.len(), n);
    assert!(dots.iter().all(|d| d.x0 >= area.x0 && d.x1 <= area.x1 && d.y0 >= area.y0 && d.y1 <= area.y1), "the dots sit inside the body they stand in for: {dots:?}");
    let key = |i: usize| Key::of(("state", "busy", i));
    let mut pose = Pose::new();
    let playing = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    pose.apply(out.picture(), &playing, &k.tokens, &mut scene);
    let phases: Vec<f32> = (0..n).map(|i| scene.wave(key(i)).expect("every dot waves").phase).collect();
    assert!(phases.windows(2).all(|w| w[1] > w[0]), "one after another: {phases:?}");
    pose.apply(out.picture(), &Clock { reduced: true, ..playing }, &k.tokens, &mut scene);
    assert!((0..n).all(|i| scene.wave(key(i)).is_none()), "reduced motion holds every dot still");
    assert!(scene.draw_list().iter().all(|(_, s)| s.wave().is_none() && (s.opacity - 1.0).abs() < 1e-6), "at full ink");
}

#[test]
fn a_live_header_while_playing_declares_its_pulse_once_and_a_quiet_frame_patches_nothing() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut panel: Panel<Dot> = Panel::new(content(), subject(), (600.0, 400.0));
    panel.set_model(unit(), None);
    panel.set_body(Body::Picture);
    panel.rebuild(&cx, Fades::NONE);
    let playing = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    panel.pose(&cx, &playing);
    let first = panel.patch();
    assert!(first.slots.iter().any(|s| s.wave().is_some()), "the first playing frame declares the Live dot's pulse");
    for frame in 0..30 {
        assert!(!panel.rebuild(&cx, Fades::NONE), "frame {frame}: nothing to rebuild");
        panel.pose(&cx, &playing);
        let patch = panel.patch();
        assert!(patch.is_empty(), "frame {frame}: a playing header with nothing new patches nothing, not {} bytes", patch.bytes());
    }
    let (_, halo) = panel.scene().draw_list().into_iter().find(|(_, s)| s.wave().is_some()).expect("the halo is drawn in the waving slot");
    let period = widget_core::pose::seconds(k.styles.frame.pulse_ms);
    assert_eq!(halo.opacity_at(0.0), halo.opacity, "at clock zero the halo is at its high, as before");
    assert!(halo.opacity_at(period * 0.5) < halo.opacity * 0.5, "half a period on the renderer's clock it has dimmed");
    panel.pose(&cx, &Clock { reduced: true, ..playing });
    let reduced = panel.patch();
    assert!(!reduced.slots.is_empty() && reduced.slots.iter().all(|s| s.wave().is_none()), "reduced motion writes the pulse still, once");
    panel.pose(&cx, &Clock { reduced: true, ..playing });
    assert!(panel.patch().is_empty(), "and then nothing");
}

#[test]
fn every_frame_hit_has_a_node_and_the_selection_and_summary_are_spoken() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut c = content();
    c.editing = true;
    c.title = "Army size of every country in the whole wide campaign".into();
    let l = frame::layout(&c, 900.0, 300.0, true, &cx);
    let mut out: Out<()> = Out::new();
    frame::marks(&c, &l, None, true, false, &cx, &mut out);
    let mut scene = Scene::new();
    scene.reconcile(out.finish().0, Fades::NONE);
    let nodes = scene.semantics();
    for key in scene.hit_keys() {
        assert!(nodes.iter().any(|n| n.key == key), "a hit without a node: {key:?}");
    }
    let spoken = |want: &str| nodes.iter().any(|n| n.name.contains(want) || n.value.as_ref().is_some_and(|v| v.spoken.contains(want)));
    assert!(spoken("Arvenia"), "the country selection is in the tree");
    let l = frame::layout(&content(), 900.0, 300.0, true, &cx);
    let mut out: Out<()> = Out::new();
    frame::marks(&content(), &l, None, true, false, &cx, &mut out);
    let mut scene = Scene::new();
    scene.reconcile(out.finish().0, Fades::NONE);
    assert!(scene.semantics().iter().any(|n| n.name.contains("Ranked by divisions")), "the summary is in the tree");
}

#[test]
fn a_narrow_reading_chip_without_a_spinner_still_shows_a_mark() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut c = FrameContent { title: "Army".into(), ..content() };
    c.time = Some(TimeChip::Reading { hour: 24 * 365 * 4, spinner: false });
    let l = frame::layout(&c, cx.styles.frame.fold_time_width, 300.0, true, &cx);
    let chip = l.controls.iter().find(|p| p.control == FrameControl::Time).expect("time chip");
    assert!(matches!(&chip.look, frame::Look::Chip { mark: Some(_), .. }), "{:?}", chip.look);
}

#[test]
fn the_reading_chip_sets_its_date_in_fixed_slots_so_nothing_moves_sideways_as_the_date_changes() {
    crate::install();
    use game_base::calendar::{GameDate, engine_hour};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let chip = |month: u8, day: u8| {
        let mut c = content();
        c.time = Some(TimeChip::Reading { hour: engine_hour(GameDate { year: 1941, month, day, hour: 1 }).unwrap(), spinner: false });
        frame::layout(&c, 900.0, 300.0, true, &cx).controls.into_iter().find(|p| p.control == FrameControl::Time).expect("time chip")
    };
    let chips = [chip(1, 1), chip(5, 31), chip(9, 30), chip(11, 8)];
    assert!(chips.iter().all(|p| p.rect == chips[0].rect), "the chip keeps one place and width for every date: {:?}", chips.iter().map(|p| p.rect).collect::<Vec<_>>());
    let slots = |p: &frame::Placed| match &p.look {
        frame::Look::Chip { text: Some(lead), date: Some(d), .. } => (lead.width, d.parts.iter().skip(1).map(|(_, x)| *x).collect::<Vec<f32>>(), d.width),
        other => panic!("the reading chip carries a slotted date: {other:?}"),
    };
    assert!(chips.iter().all(|p| slots(p) == slots(&chips[0])), "the month and year start at the same place for every date");
    assert!(chips[0].name.contains("Reading \u{b7} 1 Jan 1941"), "the chip still names its date in full: {}", chips[0].name);
}

#[test]
fn a_held_chip_names_the_hour_it_is_held_from_in_full_and_compact_forms() {
    crate::install();
    let morning = game_base::calendar::engine_hour(game_base::calendar::GameDate { year: 1940, month: 10, day: 5, hour: 3 }).expect("a calendar hour");
    let evening = morning + 14;
    let (a, b) = (TimeChip::Held { hour: morning }, TimeChip::Held { hour: evening });
    assert_ne!(a.label(), b.label(), "two held readings on one day must not look or sound the same");
    assert!(a.label().ends_with("03:00") && b.label().ends_with("17:00"), "{} / {}", a.label(), b.label());
    assert_ne!(a.short(), b.short(), "the compact chip says which hour it holds");
    assert_eq!((a.short(), a.shortest()), ("Held 5 Oct 03:00".to_owned(), "Held 03:00".to_owned()), "the compact chip keeps the day when it fits, the narrowest the hour alone");
}

#[test]
fn a_window_projects_relative_to_its_origin_and_keeps_whole_pixels_far_from_the_first_hour() {
    crate::install();
    let window = |origin| widget_core::Window { px: (100.0, 700.0), data: Tween::from((437_976.0, 438_000.0)), origin };
    let at = |origin, point: Option<Point>| widget_core::Projection { key: scene_marks::Key::of("p"), x: Some(window(origin)), y: None, point: point.map(Tween::from), fade: None, opacity: 1.0 }.transform(0.0, None);
    let t = at(436_224.0, None);
    assert!(((438_000.0 - 436_224.0) * t.scale.x + t.translate.x - 700.0).abs() < 1e-3, "{t:?}");
    assert!((at(436_224.0, Some(Point::new(437_999.0, 0.0))).translate.x - 675.0).abs() < 1e-3);
    assert!((at(0.0, Some(Point::new(437_999.0, 0.0))).translate.x - at(436_224.0, Some(Point::new(437_999.0, 0.0))).translate.x).abs() < 1.0, "the origin only moves arithmetic, not the picture");
}

#[test]
fn a_lane_holds_as_many_items_as_fit_with_their_gaps() {
    crate::install();
    assert_eq!(widget_core::capacity((0.0, 100.0), 17.0, 3.0), 5);
    assert_eq!(widget_core::capacity((0.0, 16.0), 17.0, 3.0), 0);
    assert_eq!(widget_core::capacity((10.0, 27.0), 17.0, 3.0), 1);
}



#[test]
fn a_release_names_only_the_target_it_was_pressed_on() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut p: Panel<Mutant<7>> = Panel::new(content(), subject(), (600.0, 400.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let (top, bottom) = (Point::new(300.0, 198.5), Point::new(300.0, 201.5));
    assert_eq!((p.over(top), p.over(bottom)), (Some(Target::Body(0)), Some(Target::Body(3))));
    p.press(&cx, top, Button::Primary);
    assert!(p.release(&cx, bottom, Button::Primary).is_empty(), "a press on one body target released on another reaches the family over nothing");
    p.press(&cx, bottom, Button::Primary);
    assert_eq!(p.release(&cx, bottom, Button::Primary), vec![Intent::Announce("two".into())], "a press and release on one target still acts");
}

const ABOVE: &str = "a count above 200";

#[derive(Clone, Debug, PartialEq)]
struct Count(u8, u8);

#[derive(Clone, Debug, PartialEq)]
struct CountDelta(u8, u8);

impl widget_core::model::Codec for Count {
    fn encode(&self, w: &mut widget_core::model::Writer) {
        w.u8(self.0);
        w.u8(self.1);
    }

    fn decode(r: &mut widget_core::model::Reader<'_>) -> Result<Self, widget_core::model::CodecError> {
        Ok(Count(r.u8()?, r.u8()?))
    }
}

impl widget_core::model::Codec for CountDelta {
    fn encode(&self, w: &mut widget_core::model::Writer) {
        w.u8(self.0);
        w.u8(if self.1 == 2 { 0 } else { self.1 });
    }

    fn decode(r: &mut widget_core::model::Reader<'_>) -> Result<Self, widget_core::model::CodecError> {
        Ok(CountDelta(r.u8()?, r.u8()?))
    }
}

impl widget_core::model::Model for Count {
    type Delta = CountDelta;

    fn diff(&self, next: &Count) -> CountDelta {
        CountDelta(next.0, next.1)
    }

    fn change(&mut self, d: &CountDelta) -> Result<(), widget_core::model::DeltaError> {
        self.0 = if self.1 == 1 { d.0.saturating_add(1) } else { d.0 };
        self.1 = d.1;
        Ok(())
    }

    fn check(&self) -> Result<(), widget_core::model::Refusal> {
        if self.0 > 200 { Err(widget_core::model::Refusal::new(ABOVE)) } else { Ok(()) }
    }

    fn admits(&self, d: &CountDelta) -> Result<(), widget_core::model::Refusal> {
        if d.0 > 200 && self.1 != 3 { Err(widget_core::model::Refusal::new(ABOVE)) } else { Ok(()) }
    }
}

struct Counted;

impl Family for Counted {
    type Model = Count;
    type State = ();
    type Layout = ();
    type Target = u8;
    type Hover = ();

    fn layout(_: &Count, _: Option<&Count>, _: &(), _: Rect, _: &Ctx<'_>) {}

    fn marks(_: &Count, _: &(), _: &(), _: &Ctx<'_>, _: &mut Out<u8>) {}

    fn reduce(_: &Count, _: &(), _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        ((), Vec::new())
    }

    fn pointed(_: &Count, _: &(), _: &()) -> Option<u8> {
        None
    }

    fn tooltip(_: &Count, _: &(), _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &Count, _: &()) -> Vec<Drawn> {
        one_reading("count")
    }
}

fn counted(values: &[(u8, u8)], refused: &[widget_core::testing::Refused<Count>]) -> Result<(), String> {
    use widget_core::testing::{KeptKit, Step, kept_matches_full};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |_: &()| String::new();
    let check = KeptKit::<Counted> { cx, frame: content(), subject: subject(), fractions: &[0.0], layout: &view, targets: &|_| Vec::new(), acted: &widget_core::testing::acts_through_intents, refused, seed: 0 };
    let steps: Vec<_> = values.iter().map(|&(v, f)| Step { model: Some((Valid::new(Count(v, f)).expect("a count the check holds"), None)), revision: 0, size: (300.0, 200.0), pokes: Vec::new() }).collect();
    kept_matches_full(&check, &steps).map(|_| ())
}

#[test]
fn the_kit_checks_every_model_it_reaches_by_decode_or_by_a_delta() {
    crate::install();
    use widget_core::model::Codec;
    use widget_core::testing::{Names, Refused};
    let names = Names { row: None, column: None, rule: ABOVE };
    let refused = |flaw: u8| vec![Refused::Bytes { bytes: Count(250, 0).to_bytes(), names }, Refused::Delta { from: Valid::new(Count(1, flaw)).unwrap(), delta: CountDelta(250, flaw), names }];
    assert_eq!(counted(&[(1, 0), (2, 0)], &refused(0)), Ok(()));
    let e = counted(&[(1, 1), (2, 1)], &[]).unwrap_err();
    assert!(e.contains("the delta reaches a different model"), "{e}");
    let e = counted(&[(1, 2), (2, 2)], &[]).unwrap_err();
    assert!(e.contains("the delta does not survive its codec"), "{e}");
    let e = counted(&[(1, 0), (2, 0)], &refused(3)).unwrap_err();
    assert!(e.contains("refused delta 1 is applied"), "{e}");
    let wrong = [Refused::Bytes { bytes: Count(250, 0).to_bytes(), names: Names { row: Some("a"), ..names } }];
    let e = counted(&[(1, 0)], &wrong).unwrap_err();
    assert!(e.contains("refused bytes 0 is refused as"), "{e}");
}

#[test]
fn a_model_reaches_a_panel_only_through_its_check() {
    crate::install();
    use widget_core::model::{Codec, DeltaError};
    assert_eq!(Valid::new(Count(250, 0)).map(|_| ()), Err(widget_core::model::Refusal::new(ABOVE)));
    assert_eq!(Valid::<Count>::read(&Count(250, 0).to_bytes()).map(|_| ()), Err(widget_core::model::CodecError::Refused(widget_core::model::Refusal::new(ABOVE))));
    let mut v = Valid::new(Count(1, 0)).unwrap();
    assert_eq!(v.apply(&CountDelta(250, 0)), Err(DeltaError::Refused(widget_core::model::Refusal::new(ABOVE))));
    assert_eq!(*v, Count(1, 0), "a refused delta leaves the model as it was");
    v.apply(&CountDelta(7, 0)).unwrap();
    assert_eq!(v.into_model(), Count(7, 0));
}

#[test]
fn every_retired_model_comes_back_in_the_order_it_retired() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut p: Panel<Counted> = Panel::new(content(), subject(), (300.0, 200.0));
    p.set_body(Body::Picture);
    for v in [1, 2, 3] {
        p.set_model(Valid::new(Count(v, 0)).unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
    }
    let back: Vec<u8> = std::iter::from_fn(|| p.recycle()).map(|m| m.0).collect();
    assert_eq!(back, vec![1, 2], "a retirement nobody collected is kept, not overwritten");
}

struct Reported;

impl Family for Reported {
    type Model = Count;
    type State = ();
    type Layout = Vec<widget_core::format::Formatted>;
    type Target = u8;
    type Hover = ();

    fn layout(m: &Count, _: Option<&Count>, _: &(), _: Rect, _: &Ctx<'_>) -> Vec<widget_core::format::Formatted> {
        use widget_core::format::{FormatOptions, format_text};
        use widget_core::value::{Bound, Reason, Text, TextValue};
        let why = |text: &str| Reason::new(format!("{text} {}", m.0)).unwrap();
        let options = FormatOptions { figure: Some("Name"), compact: false };
        vec![
            format_text(&TextValue::NotRecorded(why("no name at hour")), &options),
            format_text(&TextValue::Partial { text: Text::new("Arvenia").unwrap(), reason: why("name read late at hour"), bound: Bound::Partial }, &options),
        ]
    }

    fn marks(_: &Count, _: &Vec<widget_core::format::Formatted>, _: &(), _: &Ctx<'_>, _: &mut Out<u8>) {}

    fn reduce(_: &Count, _: &Vec<widget_core::format::Formatted>, _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        ((), Vec::new())
    }

    fn pointed(_: &Count, _: &(), _: &Vec<widget_core::format::Formatted>) -> Option<u8> {
        None
    }

    fn tooltip(_: &Count, _: &Vec<widget_core::format::Formatted>, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &Count, l: &Vec<widget_core::format::Formatted>) -> Vec<Drawn> {
        l.iter().map(|f| Drawn { subject: "".into(), fact: "name".into(), shown: Shown::of(f.look) }).collect()
    }
}

#[test]
fn a_widget_reports_each_dash_and_plain_partial_it_draws_to_the_recording_once_under_its_subject() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let recording = std::sync::Arc::new(unheld::Unheld::default());
    let mut p: Panel<Reported> = Panel::new(content(), subject(), (300.0, 200.0));
    p.set_body(Body::Picture);
    {
        let _entered = recording.enter();
        for v in [1, 1, 2] {
            p.set_model(Valid::new(Count(v, 0)).unwrap(), None);
            p.rebuild(&cx, Fades::NONE);
        }
    }
    p.set_model(Valid::new(Count(3, 0)).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let drawn: Vec<String> = Reported::layout(&Count(1, 0), None, &(), Rect::new(0.0, 0.0, 0.0, 0.0), &cx).into_iter().map(|f| f.drawn).collect();
    assert_eq!(drawn, vec![widget_core::missing::DASH.to_owned(), "Arvenia".to_owned()], "a missing name is a dash and a partial one is plain");
    let mut met: Vec<(String, Vec<String>)> = recording.groups().into_iter().map(|g| (g.reason, g.data.into_iter().map(|(data, _)| data).collect())).collect();
    met.sort();
    let both = || vec!["Army size".to_owned(), "Name".to_owned()];
    let expected: Vec<(String, Vec<String>)> = ["name read late at hour 1", "name read late at hour 2", "no name at hour 1", "no name at hour 2"].into_iter().map(|r| (r.to_owned(), both())).collect();
    assert_eq!(met, expected, "each distinct reason once, under the widget's title and the figure's label, and nothing after the recording is left");
}

struct Stilled;

impl Family for Stilled {
    type Model = ();
    type State = ();
    type Layout = ();
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &(), _: Rect, _: &Ctx<'_>) {}

    fn marks(_: &(), _: &(), _: &(), cx: &Ctx<'_>, out: &mut Out<u8>) {
        static STAMP: std::sync::OnceLock<scene_marks::Stamp> = std::sync::OnceLock::new();
        let fill = scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent));
        let slot = out.moving(Moving { key: scene_marks::Key::of("stilled-row"), x: 0.0, y: 10.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
        out.b.set_slot(slot);
        out.group(scene_marks::Key::of("stilled"), *STAMP.get_or_init(scene_marks::Stamp::fresh), |out| {
            out.b.rect(scene_marks::Key::of("in-row"), Rect::new(0.0, 0.0, 4.0, 4.0), &fill);
            out.still();
            out.b.rect(scene_marks::Key::of("still"), Rect::new(0.0, 10.0, 4.0, 14.0), &fill);
        });
    }

    fn reduce(_: &(), _: &(), _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        ((), Vec::new())
    }

    fn pointed(_: &(), _: &(), _: &()) -> Option<u8> {
        None
    }

    fn tooltip(_: &(), _: &(), _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &()) -> Vec<Drawn> {
        one_reading("still")
    }
}

#[test]
fn still_inside_a_kept_group_returns_to_the_body_slot_without_a_fault() {
    crate::install();
    use widget_core::testing::{KeptKit, Step, kept_matches_full};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |_: &()| String::new();
    let check = KeptKit::<Stilled> { cx, frame: content(), subject: subject(), fractions: &[0.0], layout: &view, targets: &|_| Vec::new(), acted: &widget_core::testing::acts_through_intents, refused: &[], seed: 0 };
    let step = || Step { model: Some((unit(), None)), revision: 0, size: (600.0, 400.0), pokes: Vec::new() };
    let r = kept_matches_full(&check, &[step(), step()]).expect("still() in a group is no fault");
    assert!(r[1].stats.groups > 0 && r[1].stats.groups_kept == r[1].stats.groups, "{:?}", r[1].stats);
}

#[test]
fn one_rule_decides_whether_a_row_keeps_its_stamp() {
    crate::install();
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::stamp::{row_stamp, unchanged};
    let table = |a: i64, b: i64| {
        let mut t = Table::new(vec![Column::new("a", "A"), Column::new("b", "B")]);
        t.push(RowKey::from("r"), vec![Cell::Int(a), Cell::Int(b)]).unwrap();
        t
    };
    let kept = scene_marks::Stamp::fresh();
    let (before, same, other) = (table(1, 2), table(1, 2), table(1, 3));
    assert_eq!(row_stamp((&same, 0), Some(((&before, 0), kept)), None, true), kept, "an unchanged row keeps its stamp");
    assert_ne!(row_stamp((&other, 0), Some(((&before, 0), kept)), None, true), kept, "a changed cell takes a new one");
    assert_eq!(row_stamp((&other, 0), Some(((&before, 0), kept)), Some(&[0]), true), kept, "a change outside the columns asked about keeps it");
    assert_ne!(row_stamp((&same, 0), Some(((&before, 0), kept)), None, false), kept, "a changed context takes a new one");
    assert_ne!(row_stamp((&same, 0), None, None, true), kept, "a row with no earlier picture takes a new one");
    assert!(unchanged::<Cell>(None, None, None) && !unchanged(Some((&same, 0)), None, None));
}

#[test]
fn a_logged_row_is_unchanged_only_when_its_key_and_every_cell_are_the_same() {
    crate::install();
    use widget_core::model::{Cell, Column, Log, RowKey};
    use widget_core::stamp::logged_unchanged;
    let log = |key: &str, b: i64| {
        let mut l: Log = Log::new(vec![Column::new("a", "A"), Column::new("b", "B")]);
        l.append(RowKey::from("first"), vec![Cell::Int(0), Cell::Int(0)]).unwrap();
        l.append(RowKey::from(key), vec![Cell::Int(1), Cell::Int(b)]).unwrap();
        l
    };
    let before = log("r", 2);
    assert!(logged_unchanged((&log("r", 2), 1), (&before, 1)), "the same row is unchanged");
    assert!(!logged_unchanged((&log("r", 3), 1), (&before, 1)), "a changed cell is a change");
    assert!(!logged_unchanged((&log("s", 2), 1), (&before, 1)), "another key is a change");
    assert!(!logged_unchanged((&log("r", 2), 2), (&before, 2)), "a row the log does not hold is never unchanged");
    assert!(!logged_unchanged((&log("r", 2), 0), (&before, 1)), "rows are compared where they are asked for");
}

#[test]
fn each_design_ramp_has_its_own_renderer_ramp() {
    crate::install();
    use widget_core::paint::ramp_id;
    use scene_style::RampKind;
    assert_ne!(ramp_id(RampKind::Sequential), ramp_id(RampKind::Diverging), "a sequential and a diverging paint never read the same ramp table");
}

#[test]
fn a_dropped_group_leaves_no_declaration_behind() {
    crate::install();
    let k = kit();
    let row = scene_marks::Key::of("row");
    let fill = scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT);
    let axis = AxisKey(scene_marks::Key::of("axis"));
    let mut out: Out<()> = Out::new();
    out.begin();
    out.axis(Axis { key: axis, span: 200.0, target: 100.0, data: Tween::from(90.0) });
    let slot = out.moving(Moving { key: row, x: 0.0, y: 0.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
    out.b.set_slot(slot);
    out.b.rect(scene_marks::Key::of("bar"), Rect::new(0.0, 0.0, 4.0, 4.0), &fill);
    out.group(scene_marks::Key::of("g"), scene_marks::Stamp::fresh(), |out| {
        out.moving(Moving { key: row, x: 20.0, y: 0.0, offset: 0.0, glide: false, axis: None, opacity: 1.0 });
        out.want_art(&std::sync::Arc::from("flag:dropped"), [20, 13]);
        out.axis(Axis { key: axis, span: 200.0, target: 500.0, data: Tween::from(400.0) });
        out.b.rect(scene_marks::Key::of("bar"), Rect::new(0.0, 0.0, 4.0, 4.0), &fill);
    });
    let mut scene = Scene::new();
    scene.reconcile_from(&mut out.b, Fades::NONE);
    assert!(!scene.faults().is_empty(), "the group faults and is dropped");
    Pose::new().apply(out.picture(), &Clock::still(0.0), &k.tokens, &mut scene);
    assert_eq!(scene.transform(row).unwrap().translate.x, 0.0, "the dropped group's move is not posed onto the loose slot");
    assert!(out.picture().wants.art.is_empty(), "art wanted by a dropped group is not wanted: {:?}", out.picture().wants.art);
    assert_eq!(out.picture().axes.iter().map(|a| a.target).collect::<Vec<_>>(), vec![100.0], "an axis the dropped group replaced is restored");
}

#[test]
fn a_duplicate_group_key_neither_replaces_nor_relands_the_first_capture() {
    crate::install();
    let stamp = scene_marks::Stamp::fresh();
    let mut out: Out<()> = Out::new();
    let mut scene = Scene::new();
    for step in 0..3 {
        out.begin();
        out.group(scene_marks::Key::of("g"), stamp, |out| out.want_art(&std::sync::Arc::from("flag:first"), [20, 13]));
        out.group(scene_marks::Key::of("g"), stamp, |out| out.want_art(&std::sync::Arc::from("flag:second"), [20, 13]));
        scene.reconcile_from(&mut out.b, Fades::NONE);
        let art: Vec<&str> = out.picture().wants.art.iter().map(|(a, _)| &**a).collect();
        assert_eq!(art, vec!["flag:first"], "step {step}");
    }
}

#[test]
fn a_dropped_duplicate_group_leaves_the_winners_replay_as_a_fresh_build_has_it() {
    crate::install();
    let g = scene_marks::Key::of("g");
    let stamp = scene_marks::Stamp::fresh();
    let build = |out: &mut Out<u8>, scene: &mut Scene, twice: bool| {
        out.begin();
        out.group(g, stamp, |out| out.wake_after(20));
        if twice {
            out.group(g, stamp, |out| out.wake_after(1));
        }
        scene.reconcile_from(&mut out.b, Fades::NONE);
        out.picture().wants.wake_ms
    };
    let (mut kept, mut kept_scene) = (Out::new(), Scene::new());
    assert_eq!(build(&mut kept, &mut kept_scene, true), Some(20), "the duplicate's wake is not landed");
    let (mut fresh, mut fresh_scene) = (Out::new(), Scene::new());
    assert_eq!(build(&mut kept, &mut kept_scene, false), build(&mut fresh, &mut fresh_scene, false), "the kept replay asks for what a fresh build asks for");
}

#[test]
fn a_target_or_root_declared_in_a_dropped_group_is_not_landed() {
    crate::install();
    let fill = scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT);
    let mut out: Out<u8> = Out::new();
    out.begin();
    out.b.rect(scene_marks::Key::of("bar"), Rect::new(0.0, 0.0, 4.0, 4.0), &fill);
    out.group(scene_marks::Key::of("g"), scene_marks::Stamp::fresh(), |out| {
        out.area(7, Rect::new(0.0, 0.0, 40.0, 40.0));
        out.set_root(scene_marks::Key::of("dropped-root"));
        out.b.rect(scene_marks::Key::of("bar"), Rect::new(0.0, 0.0, 4.0, 4.0), &fill);
    });
    let mut scene = Scene::new();
    scene.reconcile_from(&mut out.b, Fades::NONE);
    assert!(!scene.faults().is_empty(), "the group faults and is dropped");
    assert_eq!((out.target_count(), out.root()), (0, None), "the dropped body's target and root are not landed");
}

struct Glide;

impl Family for Glide {
    type Model = ();
    type State = Option<Hit<u8>>;
    type Layout = Rect;
    type Target = u8;
    type Hover = Option<Hit<u8>>;

    fn layout(_: &(), _: Option<&()>, _: &Option<Hit<u8>>, body: Rect, _: &Ctx<'_>) -> Rect {
        body
    }

    fn marks(_: &(), body: &Rect, _: &Option<Hit<u8>>, _: &Ctx<'_>, out: &mut Out<u8>) {
        let at = |x: f32| Rect::new(body.x0 + x, body.y0, body.x0 + x + 100.0, body.y0 + 50.0);
        out.owned(0, scene_marks::Reach::EXACT, |out| out.b.rect(scene_marks::Key::of("glide"), Tween::new(at(0.0), at(200.0)), &scene_marks::RectStyle::fill(scene_marks::Color::hex(0x3d8bf0))));
        out.node(scene_marks::Node::new(scene_marks::Key::of("glide"), Role::Button, at(0.0)).name("glide"));
    }

    fn reduce(_: &(), _: &Rect, s: &Option<Hit<u8>>, input: &Input<u8>, _: &Ctx<'_>) -> (Option<Hit<u8>>, Vec<Intent>) {
        match input {
            Input::Move { over, .. } => (over.clone(), Vec::new()),
            Input::Leave => (None, Vec::new()),
            Input::Key { nav: Nav::Char('p'), .. } => (Some(Hit { target: 0, rect: Rect::default(), local: Point::new(0.0, 0.0) }), Vec::new()),
            _ => (s.clone(), Vec::new()),
        }
    }

    fn pointed(_: &(), s: &Option<Hit<u8>>, _: &Rect) -> Option<u8> {
        s.as_ref().map(|h| h.target)
    }

    fn hover(s: &Option<Hit<u8>>) -> Option<Hit<u8>> {
        s.clone()
    }

    fn hovered(_: &Option<Hit<u8>>, hover: Option<Hit<u8>>) -> Option<Hit<u8>> {
        hover
    }

    fn rest(_: &(), _: &Rect, _: &Option<Hit<u8>>, rest: &Rest<u8>) -> Option<Hit<u8>> {
        rest.over.clone()
    }

    fn tooltip(_: &(), body: &Rect, _: &u8, posed: Option<Rect>) -> Option<Tooltip> {
        Some(Tooltip::new("glide", None, Vec::new(), posed.unwrap_or(*body)))
    }

    fn drawn(_: &(), _: &Rect) -> Vec<Drawn> {
        one_reading("glide")
    }
}

struct Stacked;

#[derive(Clone, Debug, Default, PartialEq)]
struct StackedState {
    over: Option<Hit<u8>>,
    moves: u32,
    rests: u32,
}

impl Stacked {
    fn parts(body: &Rect) -> [(u8, Tween<Rect>); 2] {
        let at = |x0: f32, x1: f32| Rect::new(body.x0 + x0, body.y0, body.x0 + x1, body.y0 + 50.0);
        [(0, Tween::new(at(0.0, 100.0), at(0.0, 400.0))), (1, Tween::new(at(100.0, 500.0), at(400.0, 500.0)))]
    }
}

impl Family for Stacked {
    type Model = ();
    type State = StackedState;
    type Layout = Rect;
    type Target = u8;
    type Hover = Option<Hit<u8>>;

    fn layout(_: &(), _: Option<&()>, _: &StackedState, body: Rect, _: &Ctx<'_>) -> Rect {
        body
    }

    fn marks(_: &(), body: &Rect, _: &StackedState, _: &Ctx<'_>, out: &mut Out<u8>) {
        for (part, rect) in Self::parts(body) {
            out.owned(part, scene_marks::Reach::EXACT, |out| out.b.rect(scene_marks::Key::of(("stacked", part)), rect, &scene_marks::RectStyle::fill(scene_marks::Color::hex(0x3d8bf0))));
        }
    }

    fn reduce(_: &(), _: &Rect, s: &StackedState, input: &Input<u8>, _: &Ctx<'_>) -> (StackedState, Vec<Intent>) {
        match input {
            Input::Move { over, .. } => (StackedState { over: over.clone(), moves: s.moves + 1, ..s.clone() }, Vec::new()),
            Input::Release { over: Some(Hit { target: 1, .. }), button: Button::Primary, .. } => (s.clone(), vec![Intent::OpenDetail(widget_core::family::Open::new("test", "detail"))]),
            Input::Leave => (StackedState { over: None, ..s.clone() }, Vec::new()),
            _ => (s.clone(), Vec::new()),
        }
    }

    fn pointed(_: &(), s: &StackedState, _: &Rect) -> Option<u8> {
        s.over.as_ref().map(|h| h.target)
    }

    fn hover(s: &StackedState) -> Option<Hit<u8>> {
        s.over.clone()
    }

    fn hovered(s: &StackedState, over: Option<Hit<u8>>) -> StackedState {
        StackedState { over, rests: s.rests + 1, ..s.clone() }
    }

    fn rest(_: &(), _: &Rect, _: &Option<Hit<u8>>, rest: &Rest<u8>) -> Option<Hit<u8>> {
        rest.over.clone()
    }

    fn tooltip(_: &(), body: &Rect, target: &u8, posed: Option<Rect>) -> Option<Tooltip> {
        Some(Tooltip::new(format!("part {target}"), None, Vec::new(), posed.unwrap_or(*body)))
    }

    fn drawn(_: &(), _: &Rect) -> Vec<Drawn> {
        one_reading("stacked")
    }
}

struct Gliding;

impl Family for Gliding {
    type Model = ();
    type State = ();
    type Layout = Rect;
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &(), body: Rect, _: &Ctx<'_>) -> Rect {
        body
    }

    fn marks(_: &(), _: &Rect, _: &(), _: &Ctx<'_>, out: &mut Out<u8>) {
        use widget_core::project::{Domain, Stack, StackItem};
        let axis = AxisKey(scene_marks::Key::of("y"));
        out.domain(Domain { key: axis, target: (0.0, 100.0), data: Tween::from((0.0, 100.0)) });
        let item = StackItem { key: scene_marks::Key::of("label"), x: 0.0, anchor: Tween::new(20.0, 80.0), height: 10.0, leader: None, tie: None };
        out.stack(Stack { axis, px: (0.0, 100.0), lane: (0.0, 100.0), gap: 2.0, opacity: 1.0, glide: true, items: vec![item] });
    }

    fn reduce(_: &(), _: &Rect, _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        ((), Vec::new())
    }

    fn pointed(_: &(), _: &(), _: &Rect) -> Option<u8> {
        None
    }

    fn hover(_: &()) {}

    fn hovered(_: &(), _: ()) {}

    fn rest(_: &(), _: &Rect, _: &(), _: &Rest<u8>) {}

    fn tooltip(_: &(), _: &Rect, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &Rect) -> Vec<Drawn> {
        one_reading("gliding")
    }
}

#[test]
fn a_pose_that_takes_no_time_never_rests_the_panel_so_the_next_frame_still_glides() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut p: Panel<Gliding> = Panel::new(content(), subject(), (600.0, 400.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let label = |p: &Panel<Gliding>| p.scene().transform(scene_marks::Key::of("label")).unwrap().translate.y;
    p.pose(&cx, &Clock::still(0.0));
    assert_eq!(label(&p), 20.0);
    let frame = |dt: f32| Clock { dt, fraction: 1.0, interval: 1.0, playing: true, reduced: false, reset: false };
    p.pose(&cx, &frame(0.0));
    assert_eq!(label(&p), 20.0, "a pose that takes no time moves nothing");
    p.pose(&cx, &frame(1.0 / 30.0));
    assert!(label(&p) > 20.0, "the frame's own time still glides the label toward its line: {}", label(&p));
}

#[test]
fn a_resting_pointer_follows_the_part_that_moves_under_it() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut p: Panel<Stacked> = Panel::new(content(), subject(), (600.0, 400.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let body = p.body_rect().expect("a body");
    let posed = |part: usize, f: f32| {
        let r = Stacked::parts(&body)[part].1;
        Rect::new(r.from.x0 + (r.to.x0 - r.from.x0) * f, r.from.y0, r.from.x1 + (r.to.x1 - r.from.x1) * f, r.from.y1)
    };
    let at = Point::new(body.x0 + 200.0, body.y0 + 25.0);
    p.pose(&cx, &Clock::still(0.0));
    p.pointer_move(&cx, at);
    assert_eq!((p.state().over.as_ref().map(|h| h.target), p.state().moves, p.state().rests), (Some(1), 1, 0), "at the start the pointer moved onto B");
    assert_eq!(p.tooltip().unwrap().click, Some(widget_core::tooltip::Click::Detail));
    p.pose(&cx, &Clock::still(0.5));
    assert_eq!(p.state().over, Some(Hit { target: 0, rect: posed(0, 0.5), local: at }), "halfway, A has grown under the resting pointer and the family is told so");
    assert_eq!((p.state().moves, p.state().rests), (1, 1), "what the scene did under a still pointer reaches the family as a rest, never as a move");
    assert_eq!(p.tooltip().map(|t| (t.title, t.anchor)), Some(("part 0".to_owned(), posed(0, 0.5))), "the tooltip names and anchors on A");
    assert_eq!(p.tooltip().unwrap().click, None, "A has no popup even though the pointer last moved over B");
    let (rests, epoch) = (p.state().rests, p.scene().pick_epoch());
    p.pose(&cx, &Clock::still(0.5));
    assert_eq!((p.state().rests, p.scene().pick_epoch()), (rests, epoch), "a frame in which nothing moved leaves the scene's pick epoch alone, so the panel neither picks nor tells the family anything");
    p.pose(&cx, &Clock::still(0.75));
    assert_eq!(p.state().over, Some(Hit { target: 0, rect: posed(0, 0.75), local: at }), "a frame in which A moved again under the pointer is a rest that carries where A is now");
    assert_eq!(p.state().moves, 1, "and still no move");
    assert_eq!(p.tooltip().map(|t| t.anchor), Some(posed(0, 0.75)), "the tooltip still anchors on A where it is drawn now");
    p.pointer_leave(&cx);
    p.pose(&cx, &Clock::still(0.0));
    assert_eq!(p.state().over, None, "a pointer that left follows nothing");
}

#[test]
fn a_family_is_handed_its_target_as_it_is_drawn_mid_tween() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut p: Panel<Glide> = Panel::new(content(), subject(), (600.0, 400.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let body = p.body_rect().expect("a body");
    let at = |x: f32| Rect::new(body.x0 + x, body.y0, body.x0 + x + 100.0, body.y0 + 50.0);
    let nodes = |p: &Panel<Glide>| p.semantics().into_iter().find(|n| n.name == "glide").map(|n| n.bounds);
    p.pose(&cx, &Clock::still(0.0));
    let settled = nodes(&p);
    assert_eq!(settled, Some(at(0.0)));
    p.pose(&cx, &Clock::still(0.5));
    assert_eq!(p.over(at(0.0).centre()), None, "where the target started is not where it is drawn halfway");
    let pointer = Point::new(body.x0 + 150.0, body.y0 + 25.0);
    p.pointer_move(&cx, pointer);
    assert_eq!(p.state(), &Some(Hit { target: 0, rect: at(100.0), local: pointer }), "reduce is handed the posed target, its posed rectangle and the pointer in its slot");
    assert_eq!(p.tooltip().map(|t| t.anchor), Some(at(100.0)), "the tooltip is anchored where the target is drawn");
    p.pose(&cx, &Clock::still(1.0));
    assert_eq!((p.state(), p.tooltip()), (&None, None), "the target slid out from under the resting pointer, so it is no longer hovered");
    p.key(&cx, Nav::Char('p'), Mods::default(), 0);
    assert_eq!(p.tooltip().map(|t| t.anchor), Some(at(200.0)), "a pointed target the pointer is not over is anchored where it is drawn");
    assert_eq!(nodes(&p), settled, "the accessibility node describes the settled picture at every fraction");
    p.pointer_leave(&cx);
    assert_eq!(p.tooltip(), None);
}

struct Taps;

#[derive(Clone, Debug, Default, PartialEq)]
struct TapsState {
    log: Vec<String>,
    gone: bool,
}

impl Family for Taps {
    type Model = ();
    type State = TapsState;
    type Layout = Rect;
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &TapsState, body: Rect, _: &Ctx<'_>) -> Rect {
        body
    }

    fn marks(_: &(), body: &Rect, s: &TapsState, _: &Ctx<'_>, out: &mut Out<u8>) {
        if !s.gone {
            let rect = Rect::new(body.x0 + 10.0, body.y0 + 10.0, body.x0 + 110.0, body.y0 + 60.0);
            out.area(1, rect);
            out.node(scene_marks::Node::new(scene_marks::Key::of(("taps", "row")), Role::Row, rect).name("row"));
        }
    }

    fn reduce(_: &(), _: &Rect, s: &TapsState, input: &Input<u8>, _: &Ctx<'_>) -> (TapsState, Vec<Intent>) {
        let mut s = s.clone();
        match input {
            Input::Press { over, button, .. } => s.log.push(format!("press {button:?} {:?}", over.as_ref().map(|h| h.target))),
            Input::Release { over, button, .. } => s.log.push(format!("release {button:?} {:?}", over.as_ref().map(|h| h.target))),
            Input::Key { nav: Nav::Down, .. } => s.gone = !s.gone,
            _ => {}
        }
        (s, Vec::new())
    }

    fn pointed(_: &(), _: &TapsState, _: &Rect) -> Option<u8> {
        None
    }

    fn tooltip(_: &(), _: &Rect, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &Rect) -> Vec<Drawn> {
        Vec::new()
    }
}

fn taps() -> (Kit, Panel<Taps>) {
    let k = kit();
    let mut p: Panel<Taps> = Panel::new(content(), subject(), (600.0, 400.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    (k, p)
}

#[test]
fn secondary_button_events_preserve_an_outstanding_primary_capture() {
    crate::install();
    let (k, mut p) = taps();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    p.rebuild(&cx, Fades::NONE);
    let at = Point::new(p.body_rect().unwrap().x0 + 50.0, p.body_rect().unwrap().y0 + 30.0);
    p.press(&cx, at, Button::Primary);
    p.press(&cx, at, Button::Secondary);
    p.release(&cx, at, Button::Secondary);
    p.release(&cx, at, Button::Primary);
    assert_eq!(p.state().log, ["press Primary Some(1)", "press Secondary Some(1)", "release Secondary Some(1)", "release Primary Some(1)"], "each button keeps the target it pressed until it is released");
}

#[test]
fn activating_a_row_that_is_not_itself_a_target_clicks_what_is_drawn_under_it() {
    crate::install();
    let (k, mut p) = taps();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    p.rebuild(&cx, Fades::NONE);
    let row = p.semantics().into_iter().find(|n| n.role == Role::Row).expect("the row node");
    assert_eq!(p.picture().target(row.key), None, "the row's key is not a picture target");
    p.activate(&cx, row.key);
    assert_eq!(p.state().log, ["press Primary Some(1)", "release Primary Some(1)"], "it is clicked at its centre, as a pointer would");
    p.activate(&cx, scene_marks::Key::of(("taps", "gone")));
    assert_eq!(p.state().log.len(), 2, "a key with no node does nothing");
}

#[test]
fn a_target_removed_and_replaced_during_a_press_cancels_its_release() {
    crate::install();
    let (k, mut p) = taps();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    p.rebuild(&cx, Fades::NONE);
    let at = Point::new(p.body_rect().unwrap().x0 + 50.0, p.body_rect().unwrap().y0 + 30.0);
    p.press(&cx, at, Button::Primary);
    p.rebuild(&cx, Fades::NONE);
    p.release(&cx, at, Button::Primary);
    p.press(&cx, at, Button::Primary);
    p.key(&cx, Nav::Down, Mods::default(), 0);
    p.rebuild(&cx, Fades::NONE);
    p.key(&cx, Nav::Down, Mods::default(), 1);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.over(at), Some(Target::Body(1)), "a target of the same key is back under the pointer");
    p.release(&cx, at, Button::Primary);
    p.press(&cx, at, Button::Primary);
    p.pointer_leave(&cx);
    p.release(&cx, at, Button::Primary);
    p.press(&cx, at, Button::Primary);
    p.focus(&cx, false);
    p.release(&cx, at, Button::Primary);
    assert_eq!(
        p.state().log,
        ["press Primary Some(1)", "release Primary Some(1)", "press Primary Some(1)", "release Primary None", "press Primary Some(1)", "release Primary None", "press Primary Some(1)", "release Primary None"],
        "a rebuild that keeps the target keeps the press; one that removed it cancels the press although a target of the same key returned; leaving or losing focus ends it"
    );
}

struct Settles<const ONCE: bool>;

impl<const ONCE: bool> Family for Settles<ONCE> {
    type Model = ();
    type State = u8;
    type Layout = ();
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &u8, _: Rect, _: &Ctx<'_>) {}

    fn marks(_: &(), _: &(), _: &u8, _: &Ctx<'_>, _: &mut Out<u8>) {}

    fn reduce(_: &(), _: &(), s: &u8, input: &Input<u8>, _: &Ctx<'_>) -> (u8, Vec<Intent>) {
        match input {
            Input::Key { nav: Nav::Down, .. } => (2, Vec::new()),
            _ => (*s, Vec::new()),
        }
    }

    fn settle(_: &(), _: &(), s: &u8) -> u8 {
        if ONCE { 0 } else { s.saturating_sub(1) }
    }

    fn pointed(_: &(), _: &u8, _: &()) -> Option<u8> {
        None
    }

    fn tooltip(_: &(), _: &(), _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &()) -> Vec<Drawn> {
        one_reading("settles")
    }
}

fn settles_kept<const ONCE: bool>() -> Result<(), String> {
    use widget_core::testing::{KeptKit, Poke, Step, kept_matches_full};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |_: &()| String::new();
    let check = KeptKit::<Settles<ONCE>> { cx, frame: content(), subject: subject(), fractions: &[0.0], layout: &view, targets: &|_| Vec::new(), acted: &widget_core::testing::acts_through_intents, refused: &[], seed: 0 };
    let step = |pokes: Vec<Poke>| Step { model: Some((unit(), None)), revision: 0, size: (600.0, 400.0), pokes };
    kept_matches_full(&check, &[step(Vec::new()), step(vec![Poke::Key(Nav::Down)]), step(Vec::new())]).map(|_| ())
}

#[test]
fn the_kit_fails_a_family_whose_settled_state_settles_again_to_another() {
    crate::install();
    assert_eq!(settles_kept::<true>(), Ok(()), "a settle that reaches its answer at once passes");
    let e = settles_kept::<false>().expect_err("a settle that moves the state again on a second pass is caught");
    assert!(e.starts_with("step 1: settling the kept panel again changes its state"), "{e}");
}

struct RestLoop<const MODE: u8>;

impl<const MODE: u8> Family for RestLoop<MODE> {
    type Model = ();
    type State = Option<u8>;
    type Layout = (Rect, scene_marks::Stamp);
    type Target = u8;
    type Hover = Option<u8>;

    fn layout(_: &(), _: Option<&()>, _: &Option<u8>, body: Rect, _: &Ctx<'_>) -> (Rect, scene_marks::Stamp) {
        (body, scene_marks::Stamp::fresh())
    }

    fn relayout(_: &(), _: Option<&()>, state: &Option<u8>, body: Rect, _: &Ctx<'_>, previous: widget_core::Previous<'_, Self>) -> (Rect, scene_marks::Stamp) {
        let same = previous.body == body && (MODE != 2 || (*previous.state == Some(1)) == (*state == Some(1)));
        (body, if same { previous.layout.1 } else { scene_marks::Stamp::fresh() })
    }

    fn marks(_: &(), (body, stamp): &(Rect, scene_marks::Stamp), state: &Option<u8>, cx: &Ctx<'_>, out: &mut Out<u8>) {
        let shift = if MODE == 2 && *state == Some(1) { 120.0 } else { 0.0 };
        let rect = Rect::new(body.x0 + 10.0 + shift, body.y0 + 10.0, body.x0 + 90.0 + shift, body.y0 + 50.0);
        let style = scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent));
        out.group(scene_marks::Key::of("rest-loop-group"), *stamp, |out| {
            out.owned(1, scene_marks::Reach::EXACT, |out| {
                out.b.rect(scene_marks::Key::of("rest-loop"), rect, &style);
            });
        });
    }

    fn reduce(_: &(), _: &(Rect, scene_marks::Stamp), s: &Option<u8>, input: &Input<u8>, _: &Ctx<'_>) -> (Option<u8>, Vec<Intent>) {
        let next = match input {
            Input::Move { over, .. } => over.as_ref().map(|h| h.target),
            Input::Leave => None,
            _ => *s,
        };
        (next, Vec::new())
    }

    fn hover(s: &Option<u8>) -> Option<u8> {
        *s
    }

    fn hovered(_: &Option<u8>, hover: Option<u8>) -> Option<u8> {
        hover
    }

    fn rest(_: &(), _: &(Rect, scene_marks::Stamp), _: &Option<u8>, rest: &Rest<u8>) -> Option<u8> {
        rest.over.as_ref().map(|h| h.target)
    }

    fn settle(_: &(), _: &(Rect, scene_marks::Stamp), s: &Option<u8>) -> Option<u8> {
        if MODE == 1 { None } else { *s }
    }

    fn pointed(_: &(), _: &Option<u8>, _: &(Rect, scene_marks::Stamp)) -> Option<u8> {
        None
    }

    fn tooltip(_: &(), _: &(Rect, scene_marks::Stamp), _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &(Rect, scene_marks::Stamp)) -> Vec<Drawn> {
        one_reading("rest")
    }
}

fn rest_loop_kept<const MODE: u8>() -> Result<(), String> {
    use widget_core::testing::{KeptKit, Poke, Step, kept_matches_full};
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let view = |_: &(Rect, scene_marks::Stamp)| String::new();
    let check = KeptKit::<RestLoop<MODE>> { cx, frame: content(), subject: subject(), fractions: &[0.0], layout: &view, targets: &|_| Vec::new(), acted: &widget_core::testing::acts_through_intents, refused: &[], seed: 0 };
    let mut probe = Panel::<RestLoop<MODE>>::new(content(), subject(), (600.0, 400.0));
    probe.set_body(Body::Picture);
    probe.set_model(unit(), None);
    probe.rebuild(&cx, scene_marks::Fades::NONE);
    let body = probe.body_rect().expect("body rect");
    let at = Point::new(body.x0 + 50.0, body.y0 + 30.0);
    let step = |pokes: Vec<Poke>| Step { model: Some((unit(), None)), revision: 0, size: (600.0, 400.0), pokes };
    kept_matches_full(&check, &[step(vec![Poke::Move(at)])]).map(|_| ())
}

#[test]
fn the_kit_fails_a_family_whose_rest_is_undone_by_settle_or_rebuilds_again() {
    crate::install();
    assert_eq!(rest_loop_kept::<0>(), Ok(()), "a settled rest passes");
    let undone = rest_loop_kept::<1>().expect_err("a rest undone by settle is caught");
    assert!(undone.contains("after a pose that delivers a rest, settling the kept panel again changes its state"), "{undone}");
    let again = rest_loop_kept::<2>().expect_err("a rest that asks for another rebuild is caught");
    assert!(again.contains("after a pose that delivers a rest, the kept panel still asks for another rebuild"), "{again}");
}

struct Colliding;

impl Family for Colliding {
    type Model = Count;
    type State = ();
    type Layout = Rect;
    type Target = u8;
    type Hover = ();

    fn layout(_: &Count, _: Option<&Count>, _: &(), body: Rect, _: &Ctx<'_>) -> Rect {
        body
    }

    fn marks(mode: &Count, body: &Rect, _: &(), cx: &Ctx<'_>, out: &mut Out<u8>) {
        let rect = Rect::new(body.x0 + 10.0, body.y0 + 10.0, body.x0 + 110.0, body.y0 + 60.0);
        let style = scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent));
        out.group(scene_marks::Key::of(("colliding", "picture")), scene_marks::Stamp::fresh(), |out| {
            let mark_a = scene_marks::Key::of(("colliding", "mark", 0u32));
            let mark_b = if mode.0 == 2 { mark_a } else { scene_marks::Key::of(("colliding", "mark", 1u32)) };
            let node_a = scene_marks::Key::of(("colliding", "node", 0u32));
            let node_b = if mode.0 == 1 { node_a } else { scene_marks::Key::of(("colliding", "node", 1u32)) };
            out.owned(0, scene_marks::Reach::EXACT, |out| out.b.rect(mark_a, rect, &style));
            out.owned(1, scene_marks::Reach::EXACT, |out| out.b.rect(mark_b, rect.translate(120.0, 0.0), &style));
            out.node(scene_marks::Node::new(node_a, Role::ListItem, rect).name("first"));
            out.node(scene_marks::Node::new(node_b, Role::ListItem, rect.translate(120.0, 0.0)).name("second"));
        });
    }

    fn reduce(_: &Count, _: &Rect, _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        ((), Vec::new())
    }

    fn pointed(_: &Count, _: &(), _: &Rect) -> Option<u8> {
        None
    }

    fn tooltip(_: &Count, _: &Rect, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &Count, _: &Rect) -> Vec<Drawn> {
        one_reading("colliding")
    }
}

#[test]
fn a_key_collision_becomes_a_named_widget_fault_instead_of_silently_losing_hits() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut panel: Panel<Colliding> = Panel::new(content(), subject(), (600.0, 400.0));
    panel.set_body(Body::Picture);
    for (mode, expected_kind, expected_name) in [
        (1u8, scene_marks::FaultKind::DuplicateNode, "duplicate node key"),
        (2u8, scene_marks::FaultKind::DuplicateMark, "duplicate mark key"),
    ] {
        panel.set_model(widget_core::model::Valid::new(Count(mode, 0)).unwrap(), None);
        panel.rebuild(&cx, Fades::NONE);
        assert!(matches!(panel.body(), Body::Failed { retry: Retry::Render, .. }), "expected named widget failure for mode {mode}, got {:?}", panel.body());
        if let Body::Failed { failure, retry } = panel.body() {
            assert_eq!(*retry, Retry::Render);
            assert!(failure.detail.contains(expected_name), "detail should name {expected_name}: {}", failure.detail);
            assert!(failure.reason.as_deref().is_some_and(|r| r.contains(expected_name)), "reason should name {expected_name}: {:?}", failure.reason);
        }
        assert!(panel.scene().faults().iter().any(|f| f.kind == expected_kind), "scene faults preserved: {}", panel.scene().faults());
        assert!(panel.semantics().iter().any(|n| n.role == Role::Alert), "widget renders an alert node");
        assert!(panel.scene().hit_keys().any(|k| panel.picture().target(k) == Some(Target::Action(Action::Retry(Retry::Render)))), "retry action is pickable");
    }
    panel.set_model(widget_core::model::Valid::new(Count(0, 0)).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.body(), &Body::Picture, "clean rebuild recovers from the fault");
    assert!(panel.scene().faults().is_empty(), "clean rebuild clears scene faults");
    assert!(!panel.scene().owned_points().is_empty(), "clean rebuild restores owned hits");
}

struct ZoomProbe;

#[derive(Clone, Debug, PartialEq)]
struct ZoomLayout {
    row_height: f32,
    accent: scene_marks::Color,
    body: Rect,
}

impl Family for ZoomProbe {
    type Model = Count;
    type State = ();
    type Layout = ZoomLayout;
    type Target = u8;
    type Hover = ();

    fn layout(_: &Count, _: Option<&Count>, _: &(), body: Rect, cx: &Ctx<'_>) -> ZoomLayout {
        ZoomLayout { row_height: cx.styles.table.row_height.normal, accent: cx.ink(scene_style::ColourRole::Accent), body }
    }

    fn marks(_: &Count, layout: &ZoomLayout, _: &(), cx: &Ctx<'_>, out: &mut Out<u8>) {
        let rect = Rect::from_size(layout.body.x0, layout.body.y0, 120.0, layout.row_height);
        out.b.rect(scene_marks::Key::of(("zoom", "row")), rect, &scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent)));
    }

    fn reduce(_: &Count, _: &ZoomLayout, _: &(), _: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        ((), Vec::new())
    }

    fn pointed(_: &Count, _: &(), _: &ZoomLayout) -> Option<u8> {
        None
    }

    fn tooltip(_: &Count, _: &ZoomLayout, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &Count, _: &ZoomLayout) -> Vec<Drawn> {
        one_reading("zoom")
    }
}

#[test]
fn zoom_scales_a_panels_body_while_keeping_its_header_unscaled() {
    crate::install();
    let mut k = kit();
    k.tokens.colour.accent = scene_style::Colour::opaque(scene_style::Srgb8 { r: 0x12, g: 0x34, b: 0x56 });
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut panel: Panel<ZoomProbe> = Panel::new(content(), subject(), (600.0, 400.0));
    panel.set_body(Body::Picture);
    panel.set_model(widget_core::model::Valid::new(Count(1, 0)).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let header_at_100 = panel.body_rect().unwrap().y0;
    let base = panel.layout().unwrap().clone();

    panel.set_zoom(1.5);
    assert!(panel.needs_rebuild(&cx), "changing zoom marks the panel dirty");
    panel.rebuild(&cx, Fades::NONE);
    let header_at_150 = panel.body_rect().unwrap().y0;
    let zoomed = panel.layout().unwrap().clone();

    assert_eq!(header_at_150, header_at_100, "zoom leaves the header height unscaled");
    assert!(zoomed.row_height > base.row_height * 1.35, "body row height scales up at 150%: {} vs {}", zoomed.row_height, base.row_height);
    assert_eq!(zoomed.accent, base.accent, "custom theme colours survive zoom");

    panel.set_zoom(1.0);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.layout().unwrap().row_height, base.row_height, "returning to 100% restores the unscaled row height");
}

#[test]
fn activating_a_state_prompt_by_keyboard_or_semantic_key_emits_the_same_intent_as_a_click() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut panel: Panel<Colliding> = Panel::new(content(), subject(), (700.0, 400.0));
    panel.set_body(Body::Choose { choice: widget_core::body::Choice::Country { prompt: Some("Pick a country".into()) } });
    panel.rebuild(&cx, Fades::NONE);

    assert_eq!(panel.key(&cx, Nav::Activate, Mods::default(), 0), vec![Intent::State(Action::ChooseCountry)]);
    let semantics = panel.semantics();
    let choose = semantics.iter().find(|n| n.role == Role::Button && n.name == "Choose Country").expect("Choose country button");
    assert_eq!(panel.activate(&cx, choose.key), vec![Intent::State(Action::ChooseCountry)]);
    let country = semantics.iter().find(|n| n.role == Role::Button && n.name == "Army size: choose countries").expect("header country control");
    assert_eq!(panel.activate(&cx, country.key), vec![Intent::Control(FrameControl::Country)]);
    let view = semantics.iter().find(|n| n.role == Role::Button && n.name == "Army size view: Race").expect("header view chip");
    assert_eq!(panel.activate(&cx, view.key), vec![Intent::Control(FrameControl::ViewMenu)]);

    let failure = Failure { reason: Some("table missing".into()), detail: "missing unit".into() };
    panel.set_body(Body::Failed { failure, retry: Retry::Stream });
    panel.rebuild(&cx, Fades::NONE);
    let semantics = panel.semantics();
    let details = semantics.iter().find(|n| n.role == Role::Button && n.name == "Details").expect("Details button");
    assert_eq!(panel.activate(&cx, details.key), vec![Intent::State(Action::Details { technical: "missing unit".into() })]);
    assert_eq!(panel.key(&cx, Nav::Activate, Mods::default(), 0), vec![Intent::State(Action::Retry(Retry::Stream))]);

    let toggle = Action::Pick(widget_core::body::Pick::toggle("showFactories", true, "Show Factories"));
    panel.set_body(widget_core::body::Blocked::Choose(widget_core::body::Ask::titled("No Columns Chosen").offering(toggle.clone())).body());
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.key(&cx, Nav::Activate, Mods::default(), 0), vec![Intent::State(toggle.clone())], "a blocked state's one control is reached by keys");
    let shown = panel.semantics().into_iter().find(|n| n.role == Role::Button && n.name == "Show Factories").expect("the toggle is a button");
    assert_eq!(panel.activate(&cx, shown.key), vec![Intent::State(toggle)], "and by its semantic key, as a click");

    panel.set_body(widget_core::body::Blocked::Gone(widget_core::body::Ask::titled("Level Not Found").offering(Action::Back("Leave Panther".into()))).body());
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.key(&cx, Nav::Activate, Mods::default(), 0), Vec::<Intent>::new(), "leaving a level is the panel's own step, never sent to the app");
}

struct Opener;

impl Family for Opener {
    type Model = ();
    type State = ();
    type Layout = Rect;
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &(), body: Rect, _: &Ctx<'_>) -> Rect {
        body
    }

    fn marks(_: &(), body: &Rect, _: &(), _: &Ctx<'_>, out: &mut Out<u8>) {
        let rect = Rect::new(body.x0 + 20.0, body.y0 + 30.0, body.x0 + 220.0, body.y0 + 60.0);
        out.area(1, rect);
        out.node(scene_marks::Node::new(scene_marks::Key::of(("opener", "row")), Role::Row, rect).name("row"));
    }

    fn reduce(_: &(), _: &Rect, _: &(), input: &Input<u8>, _: &Ctx<'_>) -> ((), Vec<Intent>) {
        let open = || vec![Intent::OpenDetail(widget_core::family::Open::new("flow:others", "Others(L)"))];
        match input {
            Input::Release { over: Some(hit), button: Button::Primary, .. } if hit.target == 1 => ((), open()),
            Input::Key { nav: Nav::Activate, .. } => ((), open()),
            _ => ((), Vec::new()),
        }
    }

    fn pointed(_: &(), _: &(), _: &Rect) -> Option<u8> {
        Some(1)
    }

    fn tooltip(_: &(), _: &Rect, _: &u8, _: Option<Rect>) -> Option<Tooltip> {
        None
    }

    fn drawn(_: &(), _: &Rect) -> Vec<Drawn> {
        Vec::new()
    }
}

#[test]
fn pointer_keyboard_and_screen_reader_open_the_same_detail_from_the_same_mark() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut p: Panel<Opener> = Panel::new(content(), subject(), (600.0, 400.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let row = p.semantics().into_iter().find(|n| n.role == Role::Row).expect("the row node");
    let at = row.bounds.centre();
    let mut pointer = p.press(&cx, at, Button::Primary);
    pointer.extend(p.release(&cx, at, Button::Primary));
    let keyboard = p.key(&cx, Nav::Activate, Mods::default(), 0);
    let reader = p.activate(&cx, row.key);
    let source = |intents: &[Intent]| match intents {
        [Intent::OpenDetail(open)] => open.source,
        other => panic!("one detail opens: {other:?}"),
    };
    assert_eq!(pointer, keyboard);
    assert_eq!(pointer, reader);
    assert_eq!(source(&pointer), Some(row.bounds), "the source is the mark that was activated");
    assert_eq!(source(&keyboard), source(&pointer));
    assert_eq!(source(&reader), source(&pointer));
}

#[test]
fn a_header_chip_rests_without_its_plate_and_takes_it_while_hovered_or_while_its_menu_is_open() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let c = content();
    let plate = scene_marks::Key::of(("frame", FrameControl::ViewMenu));
    let l = frame::layout(&c, 900.0, 300.0, true, &cx);
    let drawn = |hover: Option<FrameControl>| {
        let mut out: Out<()> = Out::new();
        frame::marks(&c, &l, hover, true, false, &cx, &mut out);
        let mut scene = Scene::new();
        scene.reconcile(out.finish().0, Fades::NONE);
        scene.painted_bounds(plate).map(|(rect, _)| rect)
    };
    assert_eq!(drawn(None), None, "a resting header chip is its value and chevron, with no plate");
    assert!(drawn(Some(FrameControl::ViewMenu)).is_some(), "a hovered chip takes its plate");
    let mut p: Panel<Opener> = Panel::new(c.clone(), subject(), (900.0, 300.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let before = p.scene().painted_bounds(plate).map(|(rect, _)| rect);
    p.set_opened(Some(FrameControl::ViewMenu));
    p.rebuild(&cx, Fades::NONE);
    let open = p.scene().painted_bounds(plate).map(|(rect, _)| rect);
    p.set_opened(None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!((before.is_some(), open.is_some(), p.scene().painted_bounds(plate).map(|(rect, _)| rect).is_some()), (false, true, false), "the chip keeps its plate while its menu is open, with the pointer elsewhere");
}

#[test]
fn static_single_mode_time_chip_has_no_chevron_no_plate_and_is_not_clickable() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let mut c = content();
    c.time = Some(TimeChip::Live { playing: false }.as_static());
    let l = frame::layout(&c, 600.0, 300.0, true, &cx);
    let chip = l.controls.iter().find(|p| p.control == FrameControl::Time).expect("time chip");
    assert!(matches!(&chip.look, frame::Look::Chip { text: None, chevron: false, mark: Some(_), .. }), "a static live chip is its clock and dot at every width: {:?}", chip.look);
    let mut p: Panel<Opener> = Panel::new(c.clone(), subject(), (600.0, 300.0));
    p.set_body(Body::Picture);
    p.set_model(unit(), None);
    p.rebuild(&cx, Fades::NONE);
    let time_node = p.semantics().into_iter().find(|n| n.name.contains(": time, Live")).expect("static time node");
    assert_eq!(time_node.role, Role::Label);
    let at = time_node.bounds.centre();
    assert!(p.press(&cx, at, Button::Primary).is_empty());
    assert!(p.release(&cx, at, Button::Primary).is_empty());
    let compact = frame::layout(&c, cx.styles.frame.fold_time_width, 300.0, true, &cx);
    let compact_chip = compact.controls.iter().find(|p| p.control == FrameControl::Time).expect("compact time chip");
    assert_eq!(compact_chip.rect.width(), cx.styles.frame.control_height);
    assert_eq!(compact_chip.rect.height(), cx.styles.frame.control_height);
}

#[test]
fn chart_labels_fit_whole_words_keep_the_name_cut_after_a_word_or_are_dropped_never_cut_mid_word_or_tagged() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let role = scene_style::TypeRole::Body;
    let width = |s: &str| cx.shape(s, role, None).width;
    let fit = |text: &str, room: f32| cx.fit_words(text, role, room).map(|t| t.width);
    let name = "Second Brazilian Republic";
    assert_eq!(fit(name, width(name)), Some(width(name)), "a name that fits is drawn whole");
    assert_eq!(fit(name, width("Second Brazilian\u{2026}") + 1.0), Some(width("Second Brazilian\u{2026}")), "a name that does not fit is cut after its last whole word");
    assert_eq!(fit(name, width("Second\u{2026}")), Some(width("Second\u{2026}")), "a name keeps its first whole word before it would ever become its tag");
    assert_eq!(fit(name, width("Second\u{2026}") - 1.0), None, "with no whole word room it is dropped, never shown as Sec\u{2026} or its tag");
    assert_eq!(fit("Communism", width("Communism") - 1.0), None, "a single word that does not fit is dropped, never shown as Comm\u{2026}");
    assert!(cx.fit_words(name, role, width("Second Brazilian\u{2026}") + 1.0).is_some_and(|t| t.truncated), "a word-boundary cut must still expose the full name on hover");
}

#[test]
fn axis_ticks_keep_only_useful_decimals_and_collapse_repeated_labels() {
    crate::install();
    use scene_marks::motion::Decimal;
    let two = widget_core::Format::Number(widget_core::NumberFormat::new(2));
    let at = |units: &[i128], scale: u8| units.iter().map(|&u| Decimal { units: u, scale }).collect::<Vec<_>>();
    assert_eq!(widget_core::paint::tick_labels(&at(&[0, 5, 10, 15, 20], 0), &two), ["0", "5", "10", "15", "20"], "5, not 5.00");
    let mixed = widget_core::paint::tick_labels(&at(&[0, 25, 50], 1), &two);
    assert_eq!(mixed, ["0", "2.5", "5"]);
    assert_eq!(widget_core::paint::tick_labels(&at(&[0, 5, 10], 1), &widget_core::Format::Integer), ["0", "0.5", "1"], "a label that rounding would repeat takes the precision that tells it apart");
    let tiny = widget_core::paint::tick_labels(&at(&[0, 1, 2, 10, 12], 3), &two);
    assert_eq!(tiny, ["0", "<0.01", "", "0.01", ""], "collapse indistinguishable ticks at two decimals");
    let days = widget_core::paint::tick_labels(&at(&[0, 12, 24], 0), &widget_core::Format::Date);
    let named: Vec<&String> = days.iter().filter(|l| !l.is_empty()).collect();
    assert!(named.iter().enumerate().all(|(i, l)| !named[..i].contains(l)), "a label no precision tells apart is left off its tick, never repeated: {days:?}");
}

#[test]
fn a_drilled_header_puts_back_in_the_icon_slot_takes_the_drilled_title_and_keeps_every_chip() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let drill = widget_core::frame::Drill { title: Some("Heavy Tank Spending".into()), suffix: String::new(), parent: Some("Land Spending".into()), path: vec!["Land".into(), "Heavy Tank".into()] };
    let c = FrameContent { measure: Some("All".into()), back: Some(drill.clone()), ..content() };
    let plain = frame::layout(&content(), 900.0, 300.0, true, &cx);
    let l = frame::layout(&c, 900.0, 300.0, true, &cx);
    assert!(l.icon.is_none() && l.back.is_some_and(|b| plain.icon.is_some_and(|i| (b.centre().x - i.centre().x).abs() < 1.0)), "the back button takes the icon's slot");
    assert_eq!(l.title.as_ref().map(|(x, _)| *x), plain.title.as_ref().map(|(x, _)| *x), "so the header gains no width");
    let controls: Vec<FrameControl> = l.controls.iter().map(|p| p.control).collect();
    assert_eq!(controls, [FrameControl::Country, FrameControl::ViewMenu, FrameControl::Time, FrameControl::Menu], "country, view, time and gear all stay");
    assert!(l.measure.is_some(), "the measure stays");
    assert_eq!((drill.back("Army size"), drill.path("Army size")), ("Back To Land Spending".to_owned(), "Army size \u{203a} Land \u{203a} Heavy Tank".to_owned()));
    let narrow = frame::layout(&c, 600.0, 300.0, true, &cx);
    let country = narrow.controls.iter().find(|p| p.control == FrameControl::Country).expect("country");
    assert!(matches!(&country.look, frame::Look::Chip { text: None, flag: Some(_), .. }), "below 680 px a drilled header shows the country by its flag");
    let long = FrameContent { measure: Some("Resources".into()), ..c };
    let chip = |l: &frame::FrameLayout| match l.measure.as_ref().map(|p| &p.look) {
        Some(frame::Look::Chip { text: Some(t), .. }) => (t.width, t.truncated),
        _ => (0.0, true),
    };
    let wide = frame::layout(&long, 900.0, 300.0, true, &cx);
    assert!(!chip(&wide).1, "with room for the title, a drilled measure keeps its whole label");
    let crowded = frame::layout(&FrameContent { back: Some(widget_core::frame::Drill { title: Some("German Reich \u{2192} Greater Italy Trade".into()), ..drill }), ..long }, 460.0, 300.0, true, &cx);
    assert!(chip(&crowded).0 <= k.styles.frame.drilled_measure_width + 1.0, "without it, the measure shortens first: {:?}", chip(&crowded));
}

#[test]
fn an_exported_header_draws_no_controls_and_only_the_parts_the_export_keeps() {
    crate::install();
    let k = kit();
    let cx = Ctx::new(&k.tokens, &k.styles, &k.text, 0);
    let shown = |title: bool, country: bool| frame::layout(&FrameContent { exported: Some(widget_core::Exported { title, country }), ..content() }, 900.0, 300.0, true, &cx);
    let both = shown(true, true);
    assert_eq!(both.controls.iter().map(|p| p.control).collect::<Vec<_>>(), [FrameControl::Country], "no back, chips or gear: the country alone, right-aligned");
    assert!(both.icon.is_some() && both.title.is_some() && both.measure.is_none());
    assert!(matches!(&both.controls[0].look, frame::Look::Chip { chevron: false, .. }), "the country is named, not a menu");
    let none = shown(false, false);
    assert!(none.title.is_none() && none.controls.is_empty() && none.icon.is_none(), "with Title and Country off there is no header");
    assert!(none.body.y0 < both.body.y0, "and the body takes its room");
    assert!(shown(true, false).controls.is_empty());
}

#[test]
fn a_mark_that_appears_inside_another_starts_from_the_span_it_names_and_reduced_motion_places_it() {
    use widget_core::out::Eased;
    let k = kit();
    let (row, old, new) = (scene_marks::Key::of("row"), scene_marks::Key::of("old"), scene_marks::Key::of("new"));
    let fill = scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT);
    let parent = Rect::new(60.0, 2.0, 100.0, 8.0);
    let child = Rect::new(10.0, 2.0, 50.0, 8.0);
    let build = |drilled: bool| {
        let mut out: Out<()> = Out::new();
        out.moving(Moving { key: row, x: 0.0, y: 0.0, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
        if drilled {
            out.eased(Eased::rect(new, row, Tween::from(child)).entering(Some(parent)));
            out.b.rect(new.child("rect"), child, &fill);
        } else {
            out.eased(Eased::rect(old, row, Tween::from(parent)));
            out.b.rect(old.child("rect"), parent, &fill);
        }
        out.finish()
    };
    let nudge = |scene: &Scene| scene.draw_list().into_iter().find(|(r, _)| r.a[0] == 10.0).expect("the new mark is drawn").1.nudge;
    let tick = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced: false, reset: false };
    let run = |clock: Clock| {
        let mut scene = Scene::new();
        let mut pose = Pose::new();
        let (b, p) = build(false);
        scene.reconcile(b, Fades::NONE);
        pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
        let (b, p) = build(true);
        scene.reconcile(b, Fades::NONE);
        pose.apply(&p, &clock, &k.tokens, &mut scene);
        nudge(&scene)
    };
    let started = run(tick);
    assert!(started[0] > 40.0 && started[2] > 40.0, "the new mark starts where the span it came from was and is on its way out of it: {started:?}");
    assert_eq!(run(Clock { reduced: true, ..tick }), [0.0; 4], "reduced motion draws it in place at once");
}

#[test]
fn a_phased_mark_widens_over_one_motion_then_splits_over_the_next_with_its_colour_easing_from_the_one_it_came_from() {
    use widget_core::out::{Eased, Phases};
    let k = kit();
    let (row, old, new) = (scene_marks::Key::of("row"), scene_marks::Key::of("old"), scene_marks::Key::of("new"));
    let fill = scene_marks::RectStyle::fill(scene_marks::Color::TRANSPARENT);
    let parent = Rect::new(60.0, 2.0, 100.0, 8.0);
    let child = Rect::new(10.0, 2.0, 50.0, 8.0);
    let whole = Rect::new(0.0, 2.0, 100.0, 8.0);
    let m = &k.tokens.motion;
    let phases = Phases { via: whole.to_array(), tint: [0.5, -0.25, 0.0], tint_first: false, first: m.widen, second: m.split };
    let build = |drilled: bool| {
        let mut out: Out<()> = Out::new();
        out.moving(Moving { key: row, x: 0.0, y: 0.0, offset: 0.0, glide: true, axis: None, opacity: 1.0 });
        if drilled {
            out.eased(Eased::rect(new, row, Tween::from(child)).entering(Some(parent)).phased(Some(phases)));
            out.b.rect(new.child("rect"), child, &fill);
        } else {
            out.eased(Eased::rect(old, row, Tween::from(parent)));
            out.b.rect(old.child("rect"), parent, &fill);
        }
        out.finish()
    };
    let slot = |scene: &Scene| scene.draw_list().into_iter().find(|(r, _)| r.a[0] == 10.0).expect("the new mark is drawn").1;
    let dt = 1.0 / 100.0;
    let frames = |reduced: bool, n: usize| {
        let tick = Clock { dt, fraction: 0.0, interval: 1.0 / 360.0, playing: true, reduced, reset: false };
        let mut scene = Scene::new();
        let mut pose = Pose::new();
        let (b, p) = build(false);
        scene.reconcile(b, Fades::NONE);
        pose.apply(&p, &Clock::still(0.0), &k.tokens, &mut scene);
        let mut seen = Vec::new();
        for i in 0..n {
            let (b, p) = build(true);
            if i == 0 {
                scene.reconcile(b, Fades::NONE);
            }
            pose.apply(&p, &tick, &k.tokens, &mut scene);
            let s = slot(&scene);
            seen.push((s.nudge, s.tint));
        }
        seen
    };
    let (widen, split) = (m.widen.seconds(), m.split.seconds());
    let seen = frames(false, 50);
    let at = |t: f32| seen[(t / dt).round() as usize - 1];
    let (lanes, tint) = at(widen * 0.5);
    let drawn = |n: [f32; 4]| [child.x0 + n[0], child.x1 + n[2]];
    assert!(drawn(lanes)[0] < parent.x0 && drawn(lanes)[1] > parent.x1 - 1.0 && drawn(lanes)[0] > whole.x0, "half way through the first motion the part is widening from its old span to the whole bar: {:?}", drawn(lanes));
    assert_eq!(tint, phases.tint, "its colour is still the part it came from");
    let (lanes, _) = at(widen);
    assert!((drawn(lanes)[0] - whole.x0).abs() < 1.0 && (drawn(lanes)[1] - whole.x1).abs() < 1.0, "at the end of the first motion it fills the bar: {:?}", drawn(lanes));
    let (_, tint) = at(widen + split * 0.5);
    assert!(tint[0] > 0.0 && tint[0] < 0.5 && tint[1] < 0.0 && tint[1] > -0.25, "half way through the second its colour is between: {tint:?}");
    assert_eq!(at(widen + split + 2.0 * dt), ([0.0; 4], [0.0; 3]), "after both motions it is its own span and colour");
    assert_eq!(frames(true, 1)[0], ([0.0; 4], [0.0; 3]), "reduced motion draws it in place and in its colour at once");
}
