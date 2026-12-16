use widget_core::Resolve;
use std::collections::HashMap;
use std::sync::Arc;

use game_base::calendar::{GameDate, engine_hour};
use proptest::prelude::*;
use scene_marks::record::kind;
use scene_marks::{Fades, Point, Rect, Role, Scene};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::series::Block;
use widget_core::model::{Codec, Model, Paint, Reader, RowKey, Writer};
use widget_core::testing::MonoMeasure;
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Reason};
use widget_core::{Art, Clock, Ctx, Family, Fixed, Format, Input, Intent, Mods, Nav, NumberFormat, Out, Picture, Pose, Value};

use crate::{ChartLayout, ChartState, ChartTarget, TimeChart, TimeChartBuilder, TimeChartDelta, TimeChartModel, Who, time_ticks};

const H1936: i32 = 60_759_360;

struct Counting;

thread_local! {
    static ALLOCATIONS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn counted() {
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

fn allocations() -> u64 {
    ALLOCATIONS.with(std::cell::Cell::get)
}

// SAFETY: every call is passed to the system allocator with the caller's own arguments, so its contract is the system allocator's.
unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        counted();
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which is passed on unchanged.
        unsafe { std::alloc::System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: std::alloc::Layout) -> *mut u8 {
        counted();
        // SAFETY: the caller upholds `GlobalAlloc::alloc_zeroed`'s contract, which is passed on unchanged.
        unsafe { std::alloc::System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, size: usize) -> *mut u8 {
        counted();
        // SAFETY: `ptr` came from this allocator, which is the system allocator, and the caller upholds `realloc`'s contract.
        unsafe { std::alloc::System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        // SAFETY: `ptr` came from this allocator, which is the system allocator, with this layout.
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        widget_frame::install();
        Kit { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    pub(crate) fn shared() -> &'static Self {
        static KIT: std::sync::OnceLock<Kit> = std::sync::OnceLock::new();
        KIT.get_or_init(Self::new)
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

fn who(name: &str, slot: u8) -> Who {
    Who::named(name, Paint::Series(slot))
}

fn hour(year: i32, month: u8, day: u8) -> i32 {
    engine_hour(GameDate { year, month, day, hour: 1 }).unwrap()
}

struct Drawn {
    layout: ChartLayout,
    scene: Scene,
    picture: Picture<ChartTarget>,
    first: scene_marks::Patch,
    pose: Pose,
}

fn glyphs(t: &scene_marks::ShapedText) -> String {
    t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

fn draw(kit: &Kit, m: &TimeChartModel, next: Option<&TimeChartModel>, state: &ChartState, w: f32, h: f32) -> Drawn {
    let cx = kit.cx();
    let layout = TimeChart::layout(m, next, state, Rect::new(0.0, 0.0, w, h), &cx);
    let mut out = Out::new();
    TimeChart::marks(m, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    let mut pose = Pose::new();
    pose.apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let first = scene.patch();
    Drawn { layout, scene, picture, first, pose }
}

fn power(head: i32) -> TimeChartModel {
    let start = H1936 + 12;
    let mut b = TimeChartBuilder::lines(start, head, "Political power", Format::Number(NumberFormat::new(1)));
    b.line("GER", who("German Reich", 0)).readings([(start, known(0)), (start + 100 * 24, known(-10)), (start + 500 * 24, known(220)), (head, known(22))]);
    b.build().unwrap().into_model()
}

fn y_ticks(l: &ChartLayout) -> Vec<f64> {
    l.y_ticks.iter().map(|(d, _)| d.to_f64()).collect()
}

#[test]
fn picks_four_or_five_value_ticks_at_default_size_and_labels_dates_from_the_first_boundary() {
    let kit = Kit::new();
    let m = power(hour(1941, 9, 15));
    let wide = draw(&kit, &m, None, &ChartState::default(), 958.0, 314.0);
    assert_eq!(y_ticks(&wide.layout), vec![0.0, 50.0, 100.0, 150.0, 200.0]);
    let dates: Vec<&str> = wide.layout.time_ticks.iter().filter_map(|t| t.0.label.as_deref()).collect();
    assert_eq!(dates[..2], ["1936", "Jul"], "a chart starting twelve hours after New Year, less than a pixel, names its first year at its edge and steps by the finest half-year whose 12-point labels fit: {dates:?}");
    for year in 1936..=1941 {
        assert!(dates.contains(&year.to_string().as_str()), "a default-size chart still names every year of its span: {dates:?}");
    }
    assert_eq!(dates.iter().filter(|d| **d == "Jul").count(), 6, "and every half-year between them: {dates:?}");
    let small = draw(&kit, &m, None, &ChartState::default(), 476.0, 186.0);
    assert_eq!(y_ticks(&small.layout), vec![0.0, 100.0, 200.0]);
    assert!(small.layout.axis.lo < 0.0, "room below zero for a negative reading");
    let line = kit.cx().ty(kit.styles.time_chart.tick_font).line_height;
    for h in (60..=220).step_by(10).map(|h| h as f32) {
        let l = draw(&kit, &m, None, &ChartState::default(), 272.0, h).layout;
        let span = (l.axis.hi - l.axis.lo) as f32;
        let ys: Vec<f32> = l.y_ticks.iter().map(|(d, _)| (l.scale.y(d.to_f64() as f32) - l.axis.lo as f32) / span * l.plot.height()).collect();
        assert!(!ys.is_empty(), "at {h} px tall the axis keeps a labelled tick");
        for pair in ys.windows(2) {
            assert!((pair[1] - pair[0]).abs() >= line, "at {h} px tall two tick labels print over each other: {:?} in a plot {} tall", y_ticks(&l), l.plot.height());
        }
    }
    let cx = kit.cx();
    for w in (300..=960).step_by(4).map(|w| w as f32) {
        let l = draw(&kit, &m, None, &ChartState::default(), w, 220.0).layout;
        let (a, b) = l.playhead.as_ref().expect("a playhead chip at the head").clearance(&cx);
        for (t, text) in l.time_ticks.iter().filter(|(t, _)| l.tick_shown(t.hour)) {
            let Some(text) = text else { continue };
            let x = l.to_px((t.hour - l.origin) as f32);
            assert!(x >= b || x + text.width <= a, "at {w} px the {:?} label, which starts at its tick, runs under the playhead's date chip: [{x}, {}] against [{a}, {b}]", t.label, x + text.width);
        }
    }
}

#[test]
fn a_whole_number_axis_keeps_whole_ticks_and_a_decimal_one_keeps_fractions() {
    let kit = Kit::new();
    let model = |top: i64, format: Format| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 200 * 24, "Nuclear arsenal", format);
        b.step();
        b.line("USA", who("United States", 0)).readings([(H1936, known(0)), (H1936 + 200 * 24, known(top))]);
        b.build().unwrap().into_model()
    };
    for (top, want) in [(2, vec![0.0, 1.0, 2.0]), (1, vec![0.0, 1.0]), (0, vec![0.0]), (10, vec![0.0, 5.0, 10.0])] {
        assert_eq!(y_ticks(&draw(&kit, &model(top, Format::Integer), None, &ChartState::default(), 722.0, 378.0).layout), want, "top {top}");
    }
    let fractional = draw(&kit, &model(2, Format::Number(NumberFormat::new(2))), None, &ChartState::default(), 722.0, 378.0);
    assert!(y_ticks(&fractional.layout).iter().any(|t| t.fract() != 0.0));
    for (level, format) in [(1, Format::Integer), (0, Format::Integer), (7, Format::Decimal1)] {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 1, "Divisions engaged", format.clone());
        b.line("GER", who("German Reich", 0)).readings([(H1936, known(level)), (H1936 + 1, known(level))]);
        let flat = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 722.0, 378.0);
        let want = if level == 0 { vec![0.0] } else { vec![0.0, level as f64] };
        assert_eq!(y_ticks(&flat.layout), want, "a series of one value labels that value and the zero its plot stands on, so a tall plot reads its scale, {format:?}");
    }
}

fn percent(v: i64, min: Option<i64>, max: Option<i64>) -> TimeChartModel {
    let base = H1936;
    let mut b = TimeChartBuilder::lines(base, base + 50, "Fuel received", Format::Integer);
    b.full(Fixed::integer(100));
    if let Some(m) = min {
        b.min(Fixed::integer(i128::from(m)));
    }
    if let Some(m) = max {
        b.max(Fixed::integer(i128::from(m)));
    }
    b.line("army", who("Army", 0)).reading(base + 50, known(v));
    b.build().unwrap().into_model()
}

#[test]
fn a_percent_axis_grows_past_its_full_mark_and_never_clips_and_bounds_are_honoured() {
    let kit = Kit::new();
    let at = |m: &TimeChartModel| draw(&kit, m, None, &ChartState::default(), 600.0, 220.0).layout.axis;
    let a = at(&percent(60, None, None));
    assert_eq!((a.lo, a.hi), (0.0, 100.0));
    assert!(at(&percent(120, None, None)).hi >= 120.0);
    let bounded = at(&percent(60, Some(20), Some(80)));
    assert_eq!((bounded.lo, bounded.hi), (20.0, 80.0));
}

fn crowded() -> TimeChartModel {
    let h0 = H1936;
    let play = H1936 + 400 * 24;
    let mut b = TimeChartBuilder::lines(h0, play, "Political power", Format::Integer);
    b.line("GER", who("German Reich", 0).art(Art::new(format!("{}GER", widget_core::art::FLAG_PREFIX), "GER"))).readings([(h0, known(10)), (h0 + 100 * 24, known(-25)), (play, known(50))]);
    b.line("ENG", who("United Kingdom", 1)).readings([(h0, known(20)), (play, known(51))]);
    b.marker("m1", h0 + 50 * 24, "Early").art(Art::new("icon:1", "E"));
    b.marker("m2", h0 + 52 * 24, "Crowded").art(Art::new("icon:2", "C"));
    b.gap(h0 + 200 * 24, Some(h0 + 210 * 24), crate::Darkness::Gap, "Game not running");
    b.build().unwrap().into_model()
}

#[test]
fn crowded_markers_fold_into_one_gaps_band_and_close_end_labels_part() {
    let kit = Kit::new();
    let m = crowded();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 260.0);
    let l = &d.layout;
    assert!(l.axis.lo < 0.0 && l.axis.hi < 200.0);
    assert_eq!(l.markers.len(), 1);
    assert!(l.markers[0].icon.is_some() && l.markers[0].folded == [RowKey::from("m2")] && l.markers[0].count.is_some(), "the second marker is too close for its own icon and folds into the first, which counts it");
    assert_eq!(l.gaps.len(), 1);
    assert_eq!(l.labels.len(), 2);
    let stack = &d.picture.stacks[0];
    let ys = stack.place(0.0, d.pose.domain(stack.axis).unwrap());
    assert!((ys[0] - ys[1]).abs() >= kit.styles.time_chart.end_label_height + kit.styles.time_chart.end_label_gap - 1e-3, "{ys:?}");
    let wanted = stack.wanted(0.0, d.pose.domain(stack.axis).unwrap());
    let leaders: Vec<f32> = stack.items.iter().zip(&wanted).zip(&ys).map(|((item, w), y)| item.leader.expect("a line's label has a leader").transform(*w, *y, 1.0).opacity).collect();
    assert!(leaders.iter().any(|o| *o > 0.0), "a label moved off its line draws a leader back to it: {leaders:?}");
    assert!(stack.glide, "end labels slide to their places when lines cross");
    let still = stack.items[0].leader.unwrap();
    assert_eq!(still.transform(40.0, 40.0 + still.min * 0.5, 1.0).opacity, 0.0, "a label on its line draws no leader");
    assert!(l.labels.iter().all(|e| e.name.is_some()), "a chart with room names every line where it ends, beside its art or not");
    assert_eq!(d.picture.wants.art.len(), 2, "missing flag and icon art ask for themselves");
}

#[test]
fn a_line_that_has_not_changed_for_months_still_has_its_end_label() {
    let kit = Kit::new();
    let play = H1936 + 400 * 24;
    let mut b = TimeChartBuilder::lines(H1936, play, "States", Format::Integer);
    b.line("ITA", who("Italy", 0)).readings([(H1936, known(90)), (play, known(108))]);
    b.line("ENG", who("United Kingdom", 1)).readings([(H1936, known(83))]);
    b.line("SOV", who("Soviet Union", 2)).readings([(H1936, known(150)), (H1936 + 30 * 24, known(187))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 320.0);
    let mut labelled: Vec<&str> = d.layout.labels.iter().map(|e| e.key.as_str()).collect();
    labelled.sort_unstable();
    assert_eq!(labelled, ["ENG", "ITA", "SOV"], "every line drawn to the playback date ends in its label, however long its value has held");
}

#[test]
fn an_end_label_name_takes_plot_width_before_it_is_cut() {
    let kit = Kit::new();
    let play = H1936 + 400 * 24;
    let mut b = TimeChartBuilder::lines(H1936, play, "Command power", Format::Integer);
    b.line("now", who("Command Power", 0)).readings([(H1936, known(0)), (play, known(180))]);
    b.line("max", who("Maximum", 1)).readings([(H1936, known(80)), (play, known(200))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 380.0, 300.0);
    let label = d.layout.labels.iter().find(|e| e.key.as_str() == "now").expect("an end label");
    assert!(label.name.as_ref().is_some_and(|n| !n.truncated && glyphs(n) == "Command Power"), "a short name beside its value is whole while the plot keeps its room: {:?}", label.name.as_ref().map(glyphs));

    let mut b = TimeChartBuilder::lines(H1936, play, "Experience", Format::Integer);
    b.line("army", who("Land Forces", 0)).readings([(H1936, known(0)), (play, known(222))]);
    b.line("navy", who("Navy", 1)).readings([(H1936, known(0)), (play, known(0))]);
    b.line("air", who("Air", 2)).readings([(H1936, known(0)), (play, known(0))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 560.0, 300.0);
    let said: Vec<(String, usize)> = d.layout.labels.iter().map(|e| (e.full_name.clone(), e.also.len())).collect();
    assert_eq!(said, [("Land Forces".to_owned(), 0), ("Navy \u{b7} Air".to_owned(), 1)], "two series ending on one figure share one label that names both and keys both colours, where it fits the column the labels hold");
    let mut b = TimeChartBuilder::lines(H1936, play, "Experience", Format::Integer);
    for (k, name) in [("army", "Land Forces"), ("navy", "Navy"), ("air", "Air")] {
        let value = if k == "army" { 222 } else { 0 };
        b.line(k, who(name, 0).art(Art::new(format!("GFX_{k}_experience"), name))).readings([(H1936, known(0)), (play, known(value))]);
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 560.0, 300.0);
    let merged = d.layout.labels.iter().find(|e| e.full_name == "Navy \u{b7} Air").expect("branches keyed by their icons merge too");
    assert!(merged.art.is_none() && merged.also.len() == 1, "the merged label keys each branch by its colour rather than one branch's icon");
    assert!(d.layout.labels.iter().all(|e| e.art.is_none()), "an icon that is not a flag never stands for its line at the end: its colour does, as on the line itself");
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(play)).expect("a card at the playhead");
    assert!(!tip.rows.is_empty() && tip.rows.iter().all(|r| r.art.is_none() && r.swatch.is_some()), "and the card keys each branch by the same swatch, not its icon: {:?}", tip.rows);
    let printed = |tip: &widget_core::tooltip::Tooltip| tip.lines().iter().map(|r| (r.label.clone(), r.value.printed().0)).collect::<Vec<_>>();
    assert!(printed(&tip).iter().all(|(_, figure)| figure != "0"), "the merged label prints the figure of each series it names, so the playhead card repeats neither: {:?}", printed(&tip));
    let on_label = crate::tooltip(&m, &d.layout, &ChartTarget::Label(merged.key.clone())).expect("a card on the merged label");
    assert!(printed(&on_label).iter().all(|(_, figure)| figure != "0"), "and the merged label's own card repeats no tied figure: {:?}", printed(&on_label));
}

#[test]
fn tied_end_labels_merge_where_the_names_allow_and_otherwise_keep_their_order() {
    let kit = Kit::new();
    let play = H1936 + 400 * 24;
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let capped = |order: [&str; 3]| {
        let mut b = TimeChartBuilder::lines(H1936, play, "Political Power", Format::Integer);
        for tag in order {
            b.line(tag, who(&format!("Country {tag}"), 0).art(flag(tag))).readings([(H1936, known(0)), (play, known(2_000))]);
        }
        b.line("SPR", who("Nationalist Spain", 1).art(flag("SPR"))).readings([(H1936, known(0)), (play, known(594))]);
        b.build().unwrap().into_model()
    };
    let wide = draw(&kit, &capped(["BRA", "KAS", "WIN"]), None, &ChartState::default(), 800.0, 320.0);
    let named: Vec<(&str, bool)> = wide.layout.labels.iter().map(|e| (e.key.as_str(), e.name.is_some())).collect();
    assert_eq!(named.len(), 4, "with room for names each tied country keeps its own named label: {named:?}");
    let tied: Vec<&str> = wide.layout.labels.iter().filter(|e| e.drawn == "2,000").map(|e| e.key.as_str()).collect();
    let body = Rect::new(0.0, 0.0, 800.0, 320.0);
    let settled = crate::family::settle(&capped(["BRA", "KAS", "WIN"]), &wide.layout, &ChartState::default());
    let next = TimeChart::relayout(&capped(["WIN", "BRA", "KAS"]), None, &settled, body, &kit.cx(), widget_core::Previous { model: &capped(["BRA", "KAS", "WIN"]), next: None, state: &settled, body, layout: wide.layout.clone() });
    let fresh = TimeChart::layout(&capped(["WIN", "BRA", "KAS"]), None, &settled, body, &kit.cx());
    assert_eq!(fresh.labels.iter().filter(|e| e.drawn == "2,000").map(|e| e.key.as_str()).collect::<Vec<_>>(), tied, "the held order lives in the settled state, so a full rebuild keeps it too");
    let held: Vec<&str> = next.labels.iter().filter(|e| e.drawn == "2,000").map(|e| e.key.as_str()).collect();
    assert_eq!(held, tied, "ties keep the order they had when the series reorder");
    let anchors: Vec<f32> = next.labels.iter().filter(|e| e.drawn == "2,000").map(|e| e.anchor.from).collect();
    assert!(anchors.windows(2).all(|w| w[0] == w[1]), "tied labels share one anchor, so only their held order places them: {anchors:?}");
    let plot_of = |tie: bool| {
        let mut b = TimeChartBuilder::lines(H1936, play, "Political Power", Format::Integer);
        for (i, tag) in ["AAA", "BBB", "CCC"].into_iter().enumerate() {
            b.line(tag, who(&format!("Country {tag}"), i as u8)).readings([(H1936, known(0)), (play, known(if tie { 2_000 } else { 2_000 + 300 * i as i64 }))]);
        }
        draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0).layout.plot.x1
    };
    assert_eq!(plot_of(true), plot_of(false), "a tie never widens the label column, so the plot keeps its width while lines print one figure");
    let narrow = draw(&kit, &capped(["BRA", "KAS", "WIN"]), None, &ChartState::default(), 300.0, 200.0);
    let merged = narrow.layout.labels.iter().find(|e| e.drawn == "2,000").expect("a tied label");
    assert!(merged.name.is_none() && merged.flags.len() == 2 && merged.with.len() == 2, "flags standing alone merge a tie into one label with every flag: {merged:?}");
    let tip = TimeChart::tooltip(&capped(["BRA", "KAS", "WIN"]), &narrow.layout, &ChartTarget::Label(merged.key.clone()), None).expect("a merged label's card");
    assert_eq!(tip.rows.len(), 3, "its card names every country it holds");

    let mut b = TimeChartBuilder::lines(H1936, play, "Political Power", Format::Integer);
    for (tag, name, v) in [("MON", "Mongolian People's Republic", 1_176), ("URG", "Oriental Republic of Uruguay", 822), ("SPR", "Nationalist Spain", 594)] {
        b.line(tag, who(name, 0).art(flag(tag))).readings([(H1936, known(0)), (play, known(v))]);
    }
    let long = b.build().unwrap().into_model();
    let l = draw(&kit, &long, None, &ChartState::default(), 560.0, 300.0).layout;
    assert!(l.labels.iter().all(|e| e.name.as_ref().is_none_or(|n| widget_core::testing::beside_flag(&n.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>(), &e.full_name))), "names that would take more than a third of the chart are cut after a word that tells them apart, or leave their flags alone, so the plot keeps two thirds");
    assert_eq!(l.labels.iter().filter(|e| e.name.is_some()).count(), 3, "and here each keeps its unique prefix");
    assert!(l.body.x1 - l.plot.x1 <= l.body.width() * kit.styles.time_chart.end_label_max_ratio, "{:?} {:?}", l.plot, l.body);
    let l = draw(&kit, &long, None, &ChartState::default(), 1400.0, 600.0).layout;
    assert!(l.labels.iter().all(|e| e.name.is_some()), "a wide chart names them");

    let mut b = TimeChartBuilder::lines(H1936, play, "Stability", Format::WholePercent);
    b.line("stab", who("Stability", 0)).readings([(H1936, known(50)), (play, known(1))]);
    b.line("war", who("War Support", 1)).readings([(H1936, known(20)), (play, known(1))]);
    let m = b.build().unwrap().into_model();
    for width in [560.0, 300.0] {
        let d = draw(&kit, &m, None, &ChartState::default(), width, 260.0);
        let names: Vec<String> = d.layout.labels.iter().filter_map(|e| e.name.as_ref().map(glyphs)).collect();
        assert!(names.iter().any(|n| n.contains("Stability")) && names.iter().any(|n| n.contains("War Support")) && !names.iter().any(|n| n.ends_with('\u{2026}')), "at {width} px both measures stay named in full when they tie: {names:?}");
    }
}

#[test]
fn end_labels_print_compact_figures_and_name_their_flags_whole_or_not_at_all_and_no_line_is_filled() {
    let kit = Kit::new();
    let cx = kit.cx();
    let play = H1936 + 400 * 24;
    let mut b = TimeChartBuilder::lines(H1936, play, "Manpower", Format::Integer);
    b.line("ITA", who("Greater Italy", 0)).readings([(H1936, known(900_000)), (play, known(2_961_060))]);
    b.line("ENG", who("Protektorat Bohmen-Mahren", 1)).readings([(H1936, known(400_000)), (play, known(905_120))]);
    b.follow("ITA");
    let m = b.build().unwrap().into_model();
    for width in [800.0, 340.0] {
        let d = draw(&kit, &m, None, &ChartState::default(), width, 320.0);
        let label = |key: &str| d.layout.labels.iter().find(|e| e.key.as_str() == key).expect("a label for every line");
        assert_eq!(label("ITA").value.width, cx.shape("2.9M", scene_style::TypeRole::Data, None).width, "at {width} px the end label prints 2.9M, not 2,961,060");
        assert_eq!(label("ENG").value.width, cx.shape("905.1K", scene_style::TypeRole::Data, None).width, "and 905.1K for 905,120: each label takes its own suffix, and the set one count of decimals");
        assert!(label("ITA").printed.contains("2,961,060"), "the spoken figure stays exact: {}", label("ITA").printed);
        for e in &d.layout.labels {
            if let Some(n) = &e.name {
                let said = glyphs(n);
                let whole = said == e.full_name;
                let cut = said.strip_suffix('\u{2026}').is_some_and(|head| e.full_name.starts_with(head) && e.full_name[head.len()..].starts_with([' ', '-']));
                assert!(whole || cut, "at {width} px {} is named in full or cut after a whole word or hyphen: {said}", e.full_name);
            }
        }
        assert!(d.layout.lines.iter().all(|l| !l.area), "lines are plain: even the followed country gets no fill under its line");
    }
    let width_of = |m: &TimeChartModel, key: &str| draw(&kit, m, None, &ChartState::default(), 800.0, 320.0).layout.lines.iter().find(|l| l.key.as_str() == key).map(|l| l.width);
    let mut quiet = TimeChartBuilder::lines(H1936, play, "Manpower", Format::Integer);
    quiet.line("ITA", who("Greater Italy", 0)).readings([(H1936, known(900_000)), (play, known(2_961_060))]);
    quiet.line("ENG", who("Protektorat Bohmen-Mahren", 1)).readings([(H1936, known(400_000)), (play, known(905_120))]);
    quiet.follow("ITA").emphasis(false);
    let quiet = quiet.build().unwrap().into_model();
    assert!(width_of(&m, "ITA") > width_of(&m, "ENG"), "the followed line is drawn with the focus stroke");
    assert_eq!(width_of(&quiet, "ITA"), width_of(&quiet, "ENG"), "with the highlight off the followed line is drawn at the plain width");
    let cuts = (17..40).map(|step| draw(&kit, &m, None, &ChartState::default(), step as f32 * 20.0, 320.0)).filter(|d| d.layout.labels.iter().any(|e| e.name.as_ref().is_some_and(|n| glyphs(n) != e.full_name))).count();
    assert!(cuts > 0, "between the widths where a name fits whole and where none fits, it is cut after a whole word");
    let mut flagged = TimeChartBuilder::lines(H1936, play, "Manpower", Format::Integer);
    flagged.line("ITA", who("Vessin", 0).art(Art::new(format!("{}ITA", widget_core::art::FLAG_PREFIX), "ITA"))).readings([(H1936, known(900_000)), (play, known(2_961_060))]);
    flagged.line("BOH", who("Korrland of the Upper Valleys", 1).art(Art::new(format!("{}BOH", widget_core::art::FLAG_PREFIX), "BOH"))).readings([(H1936, known(400_000)), (play, known(1_905_120))]);
    let flagged = flagged.build().unwrap().into_model();
    let (mut bare, mut named_all) = (0, 0);
    for step in 15..90 {
        let d = draw(&kit, &flagged, None, &ChartState::default(), step as f32 * 20.0, 320.0);
        let shown: Vec<(String, Option<String>)> = d.layout.labels.iter().map(|e| (e.full_name.clone(), e.name.as_ref().map(glyphs))).collect();
        assert!(shown.iter().all(|(full, said)| said.as_ref().is_none_or(|t| widget_core::testing::beside_flag(t, full))), "at {} px a name beside a flag is whole or cut after a word that tells it apart: {shown:?}", step * 20);
        let half = (d.layout.body.width() * kit.styles.frame.plot_least_ratio).floor().max(kit.styles.frame.time_plot_least);
        assert!(d.layout.plot.x1 - d.layout.body.x0 >= kit.styles.time_chart.y_axis_min_width + half - 1.0, "at {} px the plot and its axis keep half the body beside flagged end labels: {:?} in {:?}", step * 20, d.layout.plot, d.layout.body);
        assert!(shown.iter().all(|(_, said)| said.is_some() == shown[0].1.is_some()), "at {} px the end labels are named together or show their flags alone together: {shown:?}", step * 20);
        if shown[0].1.is_some() { named_all += 1 } else { bare += 1 }
    }
    assert!(bare > 0 && named_all > 0, "a wide chart names its flags where the lines end and a narrow one shows the flags alone: {bare} {named_all}");
    let unnamed = TimeChart::layout(&flagged, None, &ChartState::default(), Rect::new(0.0, 0.0, 1800.0, 320.0), &kit.cx().naming(false));
    assert!(unnamed.labels.iter().all(|e| e.name.is_none()), "with country names off the end labels show their flags alone however wide the chart");

    let mut b = TimeChartBuilder::share(H1936, play, "Popularity", Format::Integer);
    b.line("F", who("Fascist", 0)).reading(play, known(64));
    b.line("N", who("Unaligned", 1)).reading(play, known(31));
    let share = b.build().unwrap().into_model();
    for width in [800.0, 340.0, 200.0] {
        let d = draw(&kit, &share, None, &ChartState::default(), width, 320.0);
        assert!(d.layout.labels.iter().all(|e| e.name.is_some() || e.art.is_some()), "at {width} px every area label names its band, or is left to the hover: {:?}", d.layout.labels.iter().map(|e| (&e.full_name, e.name.is_some())).collect::<Vec<_>>());
    }
    let mut b = TimeChartBuilder::lines(H1936, play, "Cipher progress", Format::Integer);
    b.line("ITA", who("Greater Italy", 0)).readings([(H1936, known(0)), (play, known(16_250))]);
    b.line("ENG", who("United Kingdom", 1)).readings([(H1936, known(0)), (play, known(13_000))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0);
    let label = |key: &str| d.layout.labels.iter().find(|e| e.key.as_str() == key).expect("a label for every line").value.width;
    assert_eq!((label("ITA"), label("ENG")), (cx.shape("16.2K", scene_style::TypeRole::Data, None).width, cx.shape("13.0K", scene_style::TypeRole::Data, None).width), "compact end labels share one count of decimals, never 16.2K beside 13K, and cut 16,250 toward zero as the game cuts its figures");
    let mut b = TimeChartBuilder::lines(H1936, play, "Aircraft", Format::Integer);
    for (k, v) in [("ENG", 15_681), ("USA", 11_677), ("GER", 4_295), ("ITA", 1_479), ("SOV", 1_005)] {
        b.line(k, who(k, 0)).readings([(H1936, known(0)), (play, known(v))]);
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0);
    let mut drawn: Vec<&str> = d.layout.labels.iter().map(|e| e.drawn.as_str()).collect();
    drawn.sort_unstable();
    assert_eq!(drawn, ["1.00K", "1.47K", "11.67K", "15.68K", "4.29K"], "a set of labels shares one count of decimals, each label cut toward zero from its own value, so 15,681 reads 15.68K beside the bar's 15,681, never the padded 15.60K");
    let mut b = TimeChartBuilder::lines(H1936, play, "Aircraft", Format::Integer);
    for (k, v) in [("ENG", 15_681), ("USA", 11_677), ("GER", 4_295), ("ITA", 840)] {
        b.line(k, who(k, 0)).readings([(H1936, known(0)), (play, known(v))]);
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0);
    let mut drawn: Vec<&str> = d.layout.labels.iter().map(|e| e.drawn.as_str()).collect();
    drawn.sort_unstable();
    assert_eq!(drawn, ["11.67K", "15.68K", "4.29K", "840"], "a label under a thousand stays whole beside the compacted ones");
    let mut b = TimeChartBuilder::lines(H1936, play, "Political Power", Format::Integer);
    for (k, v) in [("A", 2_000), ("B", 1_320), ("C", 594)] {
        b.line(k, who(k, 0)).readings([(H1936, known(0)), (play, known(v))]);
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0);
    let drawn: Vec<&str> = d.layout.labels.iter().map(|e| e.drawn.as_str()).collect();
    assert_eq!(drawn, ["2,000", "1,320", "594"], "one form for the set: full figures where the widest is no wider than its compact form, never 2K beside 1.32K");
    let mut b = TimeChartBuilder::stacked(H1936, play, "Contribution To World Tension", Format::RecordedPercent(2));
    for (k, v) in [("A", 60), ("B", 63), ("C", 1_461)] {
        b.line(k, who(k, 0)).readings([(H1936, known(0)), (play, Value::known(Fixed::from_i64(v, 2).unwrap()))]);
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0);
    let mut drawn: Vec<&str> = d.layout.labels.iter().map(|e| e.drawn.as_str()).collect();
    drawn.sort_unstable();
    assert_eq!(drawn, ["0.60%", "0.63%", "14.61%"], "and one count of decimals: 0.60% beside 0.63%, never 0.6%");
}

#[test]
fn a_stack_whose_bands_trade_places_tops_out_at_its_tallest_column_not_the_sum_of_band_peaks() {
    let kit = Kit::new();
    let end = H1936 + 400 * 24;
    let mut b = TimeChartBuilder::stacked(H1936, end, "Share of World Tension", Format::Integer);
    b.full(Fixed::integer(100));
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(80)), (H1936 + 200 * 24, known(20))]);
    b.line("B", who("Belmont", 1)).readings([(H1936, known(20)), (H1936 + 200 * 24, known(80))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0);
    assert_eq!(d.layout.axis.hi, 100.0, "every column totals 100, so the axis tops out at 100, not at 80 + 80 rounded up");
}

#[test]
fn a_log_scale_leaves_a_gap_at_zero_or_below_and_stays_logarithmic() {
    let kit = Kit::new();
    let end = H1936 + 40 * 24;
    let mut b = TimeChartBuilder::lines(H1936, end, "Divisions", Format::Integer);
    b.log(true);
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(10)), (H1936 + 10 * 24, known(1000)), (H1936 + 20 * 24, known(0)), (H1936 + 30 * 24, known(-5)), (H1936 + 35 * 24, known(100))]);
    b.line("B", who("Belmar", 1)).readings([(H1936, known(5)), (end, known(50))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let l = &d.layout;
    assert_eq!(l.scale, crate::Scale::Log, "a zero or a negative value no longer refuses the log scale");
    assert!(l.domain.target.0 > 0.0 && l.domain.target.0 <= 5f32.log10() + 1e-4, "the axis starts at the smallest value above zero, not at a vanishing floor: {:?}", l.domain.target);
    let trace = m.trace(&RowKey::from("A")).unwrap().scaled(crate::Scale::Log);
    let at = |h: i32| trace.bucket(0, m.offset(h).unwrap());
    assert!(!at(H1936 + 20 * 24).has_value() && at(H1936 + 20 * 24).breaks_before(), "a zero leaves a gap");
    assert!(!at(H1936 + 30 * 24).has_value(), "and so does a negative value");
    assert!(at(H1936 + 35 * 24).has_value() && at(H1936 + 10 * 24).has_value());
    assert_eq!((crate::Scale::Log.point(0.0), crate::Scale::Log.point(100.0)), (None, Some(2.0)));
    assert_eq!(crate::layout::foot(&m, &ChartState::default()).scope.map(|s| s.text()).as_deref(), Some(crate::layout::LOG_SCALE), "with no unit the foot still says the scale is logarithmic");
}

const PART_LEFT: i32 = H1936 + 20 * 24;

fn parted(split: bool) -> TimeChartModel {
    parted_hiding(split, &[])
}

fn parted_hiding(split: bool, hidden: &[&str]) -> TimeChartModel {
    let end = H1936 + 30 * 24;
    let mut b = TimeChartBuilder::lines(H1936, end, "Available", Format::Integer);
    b.step().unit("Factories").split(split).hidden(&hidden.iter().map(|h| Arc::from(*h)).collect::<Vec<Arc<str>>>());
    for (tag, name, parts) in [("ITA", "Italy", [20, 5, 15]), ("GER", "German Reich", [60, 10, 30])] {
        let total: i64 = parts.iter().sum();
        let left = if tag == "GER" { total - parts[1] } else { total };
        b.line(tag, who(name, 0).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag))).readings([(H1936, known(total)), (PART_LEFT, known(left)), (end, known(left))]);
        for (k, (part, v)) in ["Military", "Naval", "Civilian"].into_iter().zip(parts).enumerate() {
            let later = if tag == "GER" && k == 1 { Value::NotApplicable(reason("No row for this part at this hour")) } else { known(v) };
            b.line(&format!("{tag}~{k}"), who(part, k as u8).role(crate::Role::Part)).readings([(H1936, known(v)), (PART_LEFT, later)]);
        }
    }
    b.build().unwrap().into_model()
}

#[test]
fn split_draws_one_stacked_panel_per_country_on_one_scale_and_lines_draw_no_parts() {
    let kit = Kit::new();
    let d = draw(&kit, &parted(true), None, &ChartState::default(), 800.0, 320.0);
    let p = d.layout.panels.as_ref().expect("split panels");
    assert_eq!(p.panels.iter().map(|q| q.key.as_str()).collect::<Vec<_>>(), ["GER", "ITA"], "the largest country first");
    assert_eq!(p.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Military", "Naval", "Civilian"], "one part legend for every panel");
    assert!(p.top >= 100.0 && p.top < 200.0, "one value scale, set by the largest total: {}", p.top);
    let ends: Vec<Vec<f32>> = p.panels.iter().map(|q| q.stacks.iter().rev().flatten().next().cloned().unwrap()).collect();
    assert_eq!(ends, [vec![60.0, 60.0, 90.0], vec![20.0, 25.0, 40.0]], "each stack ends at its country's total, a part the country no longer holds counting as none of it");
    assert!(p.panels.iter().all(|q| q.stacks.iter().all(Option::is_some)), "a part that leaves never blanks the stack");
    assert!(p.panels[0].plot.height() == p.panels[1].plot.height() && p.panels[0].plot.y0 == p.panels[1].plot.y0, "panels of one row share their height");
    assert!(d.layout.lines.is_empty() && d.layout.labels.is_empty(), "no lines and no end labels while split");
    let lines = draw(&kit, &parted(false), None, &ChartState::default(), 800.0, 320.0);
    assert!(lines.layout.panels.is_none());
    assert_eq!(lines.layout.lines.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(), ["ITA", "GER"], "parts are not drawn as lines");
}

#[test]
fn split_panels_break_at_recording_gaps_even_inside_a_sample() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 4000, "Factories", Format::Integer);
    b.step().split(true);
    b.line("A", who("A", 0)).reading(H1936, known(10));
    b.line("A~0", who("Civilian", 0).role(crate::Role::Part)).reading(H1936, known(10));
    b.gap(H1936 + 256, Some(H1936 + 319), crate::Darkness::Gap, "Game not running");
    b.gap(H1936 + 387, Some(H1936 + 387), crate::Darkness::Blind, "Factories unread");
    b.gap(H1936 + 3936, None, crate::Darkness::Gap, "Game not running");
    let m = b.build().unwrap().into_model();
    for zoom in [None, Some(crate::Zoom::Window(H1936 + 240, H1936 + 400))] {
        let d = draw(&kit, &m, None, &ChartState { zoom, ..ChartState::default() }, 512.0, 300.0);
        let panels = d.layout.panels.as_ref().unwrap();
        let panel = &panels.panels[0];
        let bands: Vec<_> = presented(&d).into_iter().filter(|(r, _)| r.kind == kind::BAND).map(|(r, _)| (r.b[0], r.b[1])).collect();
        let filled = |hour: i32| {
            let x = panels.x_in(panel, hour as f32);
            bands.iter().any(|&(a, z)| a <= x && x <= z)
        };
        assert!(filled(340) && filled(355), "the run resumes after the gap");
        assert!(!filled(256) && !filled(300) && !filled(319) && !filled(387), "no band covers a gap at shift {}", d.layout.shift);
        if zoom.is_none() {
            assert!(d.layout.shift > 0 && filled(3900) && !filled(3970));
        } else {
            assert_eq!(d.layout.shift, 0);
            assert!(filled(255) && filled(320) && filled(386) && filled(388), "adjacent recorded hours stay visible");
        }
    }
}

#[test]
fn hover_lists_every_country_by_value_and_the_nearest_one_s_parts_under_it() {
    let kit = Kit::new();
    let m = parted(false);
    let at = H1936 + 10 * 24;
    let state = ChartState { hover: Some(at), line: Some(RowKey::from("ITA")), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at)).unwrap();
    let rows: Vec<(&str, bool, bool)> = tip.rows.iter().map(|r| (r.label.as_str(), r.indent, r.strong)).collect();
    assert_eq!(rows, [("German Reich", false, false), ("Italy", false, true), ("Military", true, false), ("Naval", true, false), ("Civilian", true, false)]);
    assert!(tip.rows[0].art.is_some(), "each country's row carries its flag");
    assert_eq!(d.layout.hover.as_ref().map(|h| h.dots.iter().map(|d| d.key.as_str()).collect::<Vec<_>>()), Some(vec!["ITA"]), "a dot marks the nearest line");
    let late = PART_LEFT + 24;
    let state = ChartState { hover: Some(late), line: Some(RowKey::from("GER")), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(late)).unwrap();
    let labels: Vec<&str> = tip.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(labels, ["German Reich", "Military", "Civilian", "Italy"], "a part the country no longer holds leaves its list, never shown as not recorded");
}

#[test]
fn whole_campaign_shades_the_future_past_the_playback_date() {
    let kit = Kit::new();
    let opening = |hour| {
        let mut b = TimeChartBuilder::lines(H1936, hour, "Value", Format::Integer);
        b.line("A", who("A", 0)).reading(H1936, known(1));
        let m = b.build().unwrap();
        let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 320.0);
        let l = &d.layout;
        let at = l.to_px((hour - H1936) as f32);
        let chip = &l.playhead.as_ref().unwrap().rect;
        assert!(chip.x0 <= at && at <= chip.x1, "the date chip stays with the last reading through the first day");
        assert_eq!(crate::family::under(&m, l, l.plot.centre(), None), None, "there is no reading in the unused part of the opening day");
        l.window
    };
    assert_eq!(opening(H1936), opening(H1936 + 3), "pressing play keeps the same scale");

    let m = parted(false);
    let mut state = ChartState::default();
    assert!(<TimeChart as widget_core::Family>::played(&mut state, Some(H1936 + 10 * 24)));
    assert!(!<TimeChart as widget_core::Family>::played(&mut state, Some(H1936 + 10 * 24)), "the same playback hour changes nothing");
    let d = draw(&kit, &m, None, &state, 800.0, 320.0);
    let (hour, at) = d.layout.playback.expect("a playhead before the end");
    assert_eq!((hour, at), (H1936 + 10 * 24, (10 * 24) as f32));
    let x = d.layout.to_px(at);
    assert!(x > d.layout.plot.x0 && x < d.layout.plot.x1);
    assert_eq!(d.layout.playhead.as_ref().map(|c| c.date.label.clone()), Some(widget_core::date::format_day(H1936 + 10 * 24)), "the date chip follows playback");
    let chips: Vec<widget_core::date_chip::DateChip> = (1..=12).map(|month| crate::layout::date_chip(widget_core::date::first_hour_of_month(1936, month).unwrap(), x, &d.layout, None, &kit.cx())).collect();
    let placed = |c: &widget_core::date_chip::DateChip| (c.rect.width(), c.date.parts.iter().map(|(_, at)| *at).collect::<Vec<f32>>());
    assert!(chips.iter().all(|c| placed(c) == placed(&chips[0])), "in every month the chip keeps one width and its day, month and year start in the same places");
    assert!(d.layout.labels.iter().all(|e| e.key.as_str() == "ITA" || e.key.as_str() == "GER"), "the lines still end at the recording's end");
    let end = draw(&kit, &m, None, &ChartState { playback: Some(m.hour()), ..ChartState::default() }, 800.0, 320.0);
    assert!(end.layout.playback.is_none(), "at the end nothing lies in the future");
}

#[test]
fn readings_are_unrepresentable_in_the_future_inside_a_gap_or_twice_an_hour() {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936 + 11, known(1));
    assert!(matches!(b.build(), Err(crate::BuildError::Series(widget_core::model::SeriesError::Future { .. }))));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.gap(H1936 + 2, Some(H1936 + 4), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).reading(H1936 + 3, known(1));
    assert!(matches!(b.build(), Err(crate::BuildError::ReadingInGap { .. })));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936 + 3, known(1)).reading(H1936 + 3, known(2));
    assert!(matches!(b.build(), Err(crate::BuildError::TwoReadingsAtOneHour { .. })));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.line("A", who("A", 0));
    b.line("A", who("A", 1));
    assert!(matches!(b.build(), Err(crate::BuildError::DuplicateKey(_))));
}

#[test]
fn a_single_unread_hour_keeps_a_visible_hittable_band() {
    let kit = Kit::new();
    let end = H1936 + 24 * 365 * 3;
    let mut b = TimeChartBuilder::lines(H1936, end, "Factories", Format::Integer);
    b.gap(H1936 + 5000, Some(H1936 + 5000), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 5001, known(6))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
    let g = &d.layout.gaps[0];
    assert!((g.x1 - g.x0) * d.layout.px_per_hour >= kit.styles.time_chart.min_gap_width - 1e-3);
}

fn gappy() -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Manpower", Format::Integer);
    b.line("A", who("Arvenia", 0)).readings([
        (H1936, known(10)),
        (H1936 + 20, Value::partial(Fixed::integer(30), reason("2 days not recorded"), Bound::AtLeast)),
        (H1936 + 40, Value::NotRecorded(reason("Country unread"))),
        (H1936 + 60, known(50)),
    ]);
    b.line("B", who("Belmar", 1)).readings([(H1936, known(80)), (H1936 + 70, known(90))]);
    b.build().unwrap().into_model()
}

#[test]
fn hover_reads_exact_recorded_values_and_a_lower_bound_as_its_figure_and_a_plus() {
    let kit = Kit::new();
    let m = gappy();
    let state = ChartState { hover: Some(H1936 + 30), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 30)).unwrap();
    assert_eq!(tip.rows[0].value, TipValue::Figure("80".into()), "rows sort by value, largest first; a held reading is the recorded one, never an interpolation towards 90");
    assert_eq!(tip.rows[1].value, TipValue::Figure("30+".into()), "a lower bound's hover is its figure and a plus (ADR 1397)");
    assert_eq!((tip.title.as_str(), tip.hour), ("Manpower", Some(H1936 + 30)), "the heading names the measure and the pointed hour");
    assert_eq!(tip.rows.iter().map(|r| tip.row_hour(r)).collect::<Vec<_>>(), [Some(H1936), Some(H1936 + 20)], "each row read at its own hour says it");
    assert!(d.layout.hover.as_ref().is_some_and(|h| h.dots.is_empty()), "without parts the crosshair marks no line");
    let shared = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 5)).unwrap();
    assert_eq!(shared.hour, Some(H1936), "readings that share an hour date the heading with it");
    assert!(shared.rows.iter().all(|r| shared.row_hour(r).is_none()), "and no row repeats it: {:?}", shared.rows);
    let gap = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 45)).unwrap();
    assert_eq!(gap.rows[1].value, TipValue::NotRecorded, "a reading not recorded sorts after every value");
    let points = d.scene.semantics().into_iter().filter(|n| n.role == Role::Point).count();
    assert_eq!(points, 1);
}

#[test]
fn a_share_hover_gives_each_part_its_share_and_count_and_reads_the_total_even_when_it_is_zero() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::share(H1936, H1936 + 20, "Supply health", Format::Integer);
    b.step();
    b.line("none", who("No supply", 0)).readings([(H1936, known(1)), (H1936 + 10, known(0))]);
    b.line("strained", who("Strained", 1)).readings([(H1936, known(3)), (H1936 + 10, known(0))]);
    b.line("in", who("In supply", 2)).readings([(H1936, known(6)), (H1936 + 10, known(0))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 5), ..ChartState::default() }, 600.0, 240.0);
    let values = |tip: &widget_core::tooltip::Tooltip| tip.rows.iter().map(|r| (r.label.clone(), r.value.clone())).collect::<Vec<_>>();
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 5)).unwrap();
    let figure = |s: &str| TipValue::Figure(s.into());
    assert_eq!(
        values(&tip),
        [(crate::family::TOTAL.into(), figure("10")), ("In supply".into(), figure("60% \u{b7} 6")), ("Strained".into(), figure("30% \u{b7} 3")), ("No supply".into(), figure("10% \u{b7} 1"))],
        "the total first, then each part from the top of the stack down, reading its share and its count together"
    );
    let zero = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 15)).unwrap();
    assert_eq!(values(&zero), [(crate::family::TOTAL.into(), figure("0")), ("In supply".into(), figure("0")), ("Strained".into(), figure("0")), ("No supply".into(), figure("0"))], "a zero total is read as zero, with no share");

    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 20, "Tension", Format::Integer);
    b.step();
    let most = usize::try_from(kit.cx().styles.chrome.tooltip_rows_count).unwrap();
    for i in 0..most + 2 {
        let held = if i % 2 == 0 { i64::try_from(i).unwrap() } else { 0 };
        b.line(&format!("k{i}"), who(&format!("K{i}"), u8::try_from(i).unwrap())).readings([(H1936, known(held))]);
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 5), ..ChartState::default() }, 600.0, 240.0);
    let crowded = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 5)).unwrap();
    let held: Vec<i64> = (0..most + 2).filter(|i| i % 2 == 0 && *i > 0).map(|i| i64::try_from(i).unwrap()).rev().collect();
    let sum: i64 = held.iter().sum();
    let wanted: Vec<(String, TipValue)> = std::iter::once((crate::family::TOTAL.to_owned(), figure(&sum.to_string()))).chain(held.iter().map(|v| (format!("K{v}"), figure(&v.to_string())))).collect();
    assert_eq!(values(&crowded), wanted, "a stack with more layers than a card holds lists only the layers held then, largest first, under the whole total");

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 20, "Political power", Format::Integer);
    for i in 0..most + 4 {
        b.line(&format!("c{i}"), who(&format!("C{i}"), u8::try_from(i % 7).unwrap())).readings([(H1936, known(i64::try_from(100 - i).unwrap()))]);
    }
    b.follow(&format!("c{}", most + 3));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 5), ..ChartState::default() }, 600.0, 240.0);
    let shown = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 5)).unwrap().summary(most);
    assert!(shown.len() <= most && shown.iter().any(|r| r.label == format!("C{}", most + 3)), "the followed series stays on a crowded card, never cut by its cap: {:?}", shown.iter().map(|r| r.label.as_str()).collect::<Vec<_>>());

    for layers in [most + 2, most - 1] {
        let mut b = TimeChartBuilder::stacked(H1936, H1936 + 20, "Tension", Format::Integer);
        b.step();
        for i in 0..layers {
            b.line(&format!("k{i}"), who(&format!("K{i}"), u8::try_from(i).unwrap())).readings([(H1936, known(i64::try_from(i).unwrap() + 1))]);
        }
        b.fact("Uncapped sum", Format::Integer, [(H1936, known(999))]);
        b.follow("k0");
        let m = b.build().unwrap().into_model();
        let d = draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 5), ..ChartState::default() }, 600.0, 240.0);
        let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 5)).unwrap();
        let summed = values(&tip);
        assert_eq!(summed.get(1), Some(&("Uncapped sum".to_owned(), figure("999"))), "a fact about the whole chart sits beside the total, so a crowded hover never folds it away: {summed:?}");
        let shown = tip.summary(most);
        assert!(shown.iter().any(|r| r.label == "K0") && shown.iter().any(|r| r.label == "Uncapped sum"), "with {layers} layers the followed layer stays on the card beside the total and the chart's facts: {:?}", shown.iter().map(|r| r.label.as_str()).collect::<Vec<_>>());
    }
}

#[test]
fn a_share_chart_two_tiles_tall_stacks_its_counts_under_its_shares_on_one_time_axis_and_any_other_chart_is_a_stack_of_one() {
    use crate::layout::Plot;
    use crate::model::Form;
    let kit = Kit::new();
    let share = {
        let mut b = TimeChartBuilder::share(H1936, H1936 + 200, "Supply health", Format::Integer);
        b.step().unit("Divisions");
        b.line("strained", who("Strained", 1)).readings([(H1936, known(3)), (H1936 + 100, known(0))]);
        b.line("in", who("In supply", 2)).readings([(H1936, known(6)), (H1936 + 100, known(40))]);
        b.build().unwrap().into_model()
    };
    let tile = draw(&kit, &share, None, &ChartState::default(), 560.0, 280.0);
    assert_eq!((tile.layout.stacked, tile.layout.under.is_none()), (Plot::ONLY, true), "a share chart in a tile is a stack of one plot, laid as before");
    let frame = &kit.styles.frame;
    let tall = frame.state_page_ratio * frame.tile_height;
    let lines = {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 200, "Divisions", Format::Integer);
        b.line("GER", who("German Reich", 0)).readings([(H1936, known(3)), (H1936 + 100, known(9))]);
        b.build().unwrap().into_model()
    };
    let one = draw(&kit, &lines, None, &ChartState::default(), 1600.0, tall + 40.0);
    assert_eq!((one.layout.stacked, one.layout.under.is_none()), (Plot::ONLY, true), "a chart of lines is a stack of one at any size");
    let popularity = {
        let mut b = TimeChartBuilder::share(H1936, H1936 + 200, "Party popularity", Format::RecordedPercent(2));
        b.line("fas", who("Fascist", 1)).readings([(H1936, known(30)), (H1936 + 100, known(60))]);
        b.line("dem", who("Democratic", 2)).readings([(H1936, known(70)), (H1936 + 100, known(40))]);
        b.build().unwrap().into_model()
    };
    let parts = draw(&kit, &popularity, None, &ChartState::default(), 1600.0, tall + 40.0);
    assert!(parts.layout.under.is_none(), "a share of parts that are already percentages has no counts to stack under it, so it is drawn once");

    let page = draw(&kit, &share, None, &ChartState::default(), 1600.0, tall + 40.0);
    let (above, under) = (&page.layout, page.layout.under.as_deref().expect("a share two tiles tall stacks its counts under it"));
    assert_eq!((above.form, under.form), (Form::Share, Form::Stacked), "the shares above, the counts the same model holds under them");
    assert!(above.plot.y1 < under.plot.y0, "one above the other: {:?} {:?}", above.plot, under.plot);
    assert_eq!((above.window, above.plot.x0, above.plot.x1), (under.window, under.plot.x0, under.plot.x1), "both plots read the same hours at the same x");
    assert!(above.time_ticks.is_empty() && !under.time_ticks.is_empty(), "the dates are written once, under the counts");
    assert!(under.y_ticks.last().is_some_and(|(_, t)| glyphs(t).ends_with(" Divisions")) && !above.y_ticks.iter().any(|(_, t)| glyphs(t).contains("Divisions")), "the counts' axis names its unit once, at its top tick");
    assert!(y_ticks(under).iter().any(|&v| v >= 40.0) && y_ticks(above).iter().all(|&v| v <= 1.0), "each plot has its own scale: {:?} {:?}", y_ticks(above), y_ticks(under));
    let charts = page.scene.semantics().into_iter().filter(|n| n.role == scene_marks::Role::Chart).count();
    assert_eq!(charts, 2, "both plots are drawn and each is a chart to a screen reader");
    let inside = scene_marks::Point::new(f32::midpoint(under.plot.x0, under.plot.x1), f32::midpoint(under.plot.y0, under.plot.y1));
    assert_eq!(page.scene.hit(inside).and_then(|key| page.picture.target(key)), None, "the counts plot takes no pointer of its own; the chart's hover drives both");
    let painted = |ns: &str, part: &str, child: &str| page.scene.painted_bounds(scene_marks::Key::of((ns, part)).child(child)).is_some();
    assert!(painted("tc", "playhead", "rule") && painted("tc-under", "playhead", "rule"), "the playhead's line runs through both plots");
    assert_eq!((painted("tc", "playhead-chip", "plate"), painted("tc-under", "playhead-chip", "plate")), (false, true), "and its date is written once, on the shared axis under the counts");
}

#[test]
fn keyboard_steps_along_recorded_changes_and_announces_each_reading() {
    let kit = Kit::new();
    let m = gappy();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let mut state = ChartState::default();
    let key = |nav| Input::Key { nav, mods: Mods::default(), time_ms: 0 };
    let mut seen = Vec::new();
    let (s, _) = TimeChart::reduce(&m, &d.layout, &state, &key(Nav::Down), &kit.cx());
    state = s;
    let (s, _) = TimeChart::reduce(&m, &d.layout, &state, &key(Nav::Home), &kit.cx());
    state = s;
    seen.push(state.cursor.unwrap());
    for _ in 0..4 {
        let (s, intents) = TimeChart::reduce(&m, &d.layout, &state, &key(Nav::Right), &kit.cx());
        let moved = s.cursor != state.cursor;
        state = s;
        seen.push(state.cursor.unwrap());
        assert_eq!(moved, intents.iter().any(|i| matches!(i, Intent::Announce(t) if t.starts_with("Arvenia"))), "{intents:?}");
    }
    assert_eq!(seen, vec![H1936, H1936 + 20, H1936 + 40, H1936 + 60, H1936 + 60]);
}

#[test]
fn a_zoomed_window_scales_from_its_own_span_and_wheel_and_drag_move_it() {
    let kit = Kit::new();
    let m = power(hour(1941, 9, 15));
    let zoom = (H1936 + 24 * 400, H1936 + 24 * 500);
    let state = ChartState { zoom: Some(crate::Zoom::Window(zoom.0, zoom.1)), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 800.0, 300.0);
    assert_eq!(d.layout.window, ((zoom.0 - m.series().origin()) as f32, (zoom.1 - m.series().origin()) as f32));
    assert!(d.layout.axis.lo < 0.0 && d.layout.axis.hi < 200.0, "the zoomed window holds its own -10 and is not flattened by the 220 recorded after it: {:?}", d.layout.axis);
    assert!(d.layout.labels.is_empty(), "end labels belong to the head, which is out of view");
    let plot = d.layout.plot;
    let mid = Point::new(plot.centre().x, plot.centre().y);
    let (wheeled, _) = TimeChart::reduce(&m, &d.layout, &state, &Input::Wheel { at: mid, delta: Point::new(0.0, -1.0), step: widget_core::Step::Free }, &kit.cx());
    let Some(crate::Zoom::Window(a, z)) = wheeled.zoom else { panic!("{:?}", wheeled.zoom) };
    assert!(z - a < zoom.1 - zoom.0, "wheel up zooms in");
    let press = Input::Press { at: mid, over: Some(widget_core::Hit { target: ChartTarget::Hour(0), rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: widget_core::Button::Primary };
    let (s, _) = TimeChart::reduce(&m, &d.layout, &state, &press, &kit.cx());
    let (s, _) = TimeChart::reduce(&m, &d.layout, &s, &Input::Move { at: Point::new(mid.x - 80.0, mid.y), over: None }, &kit.cx());
    assert!(matches!(s.zoom, Some(crate::Zoom::Window(a, _)) if a > zoom.0), "dragging left pans later in time");
    let (s, _) = TimeChart::reduce(&m, &d.layout, &s, &Input::Key { nav: Nav::Escape, mods: Mods::default(), time_ms: 0 }, &kit.cx());
    assert_eq!(s.zoom, None);

    let head = hour(1941, 9, 15);
    let past_head = ChartState { zoom: Some(crate::Zoom::Window(head - 24 * 30, head + 24 * 30)), ..ChartState::default() };
    let d = draw(&kit, &m, None, &past_head, 800.0, 300.0);
    let mid = Point::new(d.layout.plot.centre().x, d.layout.plot.centre().y);
    let (s, _) = TimeChart::reduce(&m, &d.layout, &past_head, &press, &kit.cx());
    let (s, _) = TimeChart::reduce(&m, &d.layout, &s, &Input::Move { at: Point::new(mid.x + 400.0, mid.y), over: None }, &kit.cx());
    let Some(crate::Zoom::Window(before_tick, _)) = s.zoom else { panic!("{:?}", s.zoom) };
    let ticked = power(head + 24);
    let d = draw(&kit, &ticked, None, &s, 800.0, 300.0);
    let s = crate::family::settle(&ticked, &d.layout, &s);
    assert!(s.drag.as_ref().is_some_and(|drag| drag.moved), "a playback tick keeps a pan pressed in a window that ends after the shown hour: {:?}", s.drag);
    let (s, _) = TimeChart::reduce(&ticked, &d.layout, &s, &Input::Move { at: Point::new(mid.x + 500.0, mid.y), over: None }, &kit.cx());
    assert!(matches!(s.zoom, Some(crate::Zoom::Window(a, _)) if a < before_tick), "and the pan carries on from where it was pressed: {:?} after {before_tick}", s.zoom);
}

fn released(t: ChartTarget) -> Input<ChartTarget> {
    Input::Release { at: Point::new(0.0, 0.0), over: Some(widget_core::Hit { target: t, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: widget_core::Button::Primary }
}

#[test]
fn markers_leave_playback_alone_and_an_end_label_focuses_its_series() {
    let kit = Kit::new();
    let m = crowded();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 260.0);
    let (_, intents) = TimeChart::reduce(&m, &d.layout, &ChartState::default(), &released(ChartTarget::Marker(RowKey::from("m1"))), &kit.cx());
    assert!(intents.is_empty());
    let (s, _) = TimeChart::reduce(&m, &d.layout, &ChartState::default(), &released(ChartTarget::Label(RowKey::from("ENG"))), &kit.cx());
    assert_eq!(s.focus, Some(RowKey::from("ENG")));
    let dimmed = draw(&kit, &m, None, &s, 800.0, 260.0);
    assert!(dimmed.layout.line(&RowKey::from("GER")).unwrap().opacity < 1.0);
    let focus = kit.cx().stroke(kit.styles.time_chart.focus_stroke);
    let hovered = |t: ChartTarget| {
        let hit = widget_core::Hit { target: t, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() };
        let (s, _) = TimeChart::reduce(&m, &d.layout, &ChartState::default(), &Input::Move { at: Point::new(0.0, 0.0), over: Some(hit) }, &kit.cx());
        draw(&kit, &m, None, &s, 800.0, 260.0).layout
    };
    for target in [ChartTarget::Label(RowKey::from("GER")), ChartTarget::Legend(RowKey::from("GER"))] {
        let l = hovered(target.clone());
        let (ger, eng) = (l.line(&RowKey::from("GER")).unwrap(), l.line(&RowKey::from("ENG")).unwrap());
        assert!(ger.opacity == 1.0 && ger.width == focus && ger.top && eng.opacity < 1.0 && !eng.top, "hovering {target:?} isolates its series");
    }
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Political power", Format::Integer);
    b.line("ESP", who("Spain", 0)).reading(H1936, known(5));
    b.line("GER", who("German Reich", 1)).reading(H1936, known(9));
    b.follow("ESP");
    let followed = b.build().unwrap().into_model();
    let l = draw(&kit, &followed, None, &ChartState::default(), 800.0, 260.0).layout;
    let esp = l.line(&RowKey::from("ESP")).unwrap();
    let rest = kit.cx().stroke(kit.styles.time_chart.rest_stroke);
    assert!(esp.top && esp.width == focus && esp.opacity == 1.0, "the followed country is on top at full strength with the focus stroke");
    assert!(l.lines.iter().filter(|x| x.key.as_str() != "ESP").all(|x| x.width == rest && rest < focus && x.opacity == kit.styles.time_chart.follow_rest_opacity), "and every other line rests on a thinner stroke, readable at the mark floor, so the followed line leads by its weight");
    let strong: Vec<(&str, bool)> = l.labels.iter().map(|e| (e.key.as_str(), e.strong)).collect();
    assert_eq!(strong, [("ESP", true), ("GER", false)], "and its end label alone is set strong");
    let l = hovered_in(&kit, &followed, ChartTarget::Label(RowKey::from("GER")));
    assert!(l.line(&RowKey::from("GER")).unwrap().opacity == 1.0 && l.line(&RowKey::from("ESP")).unwrap().opacity < 1.0, "a hovered series takes the full strength from the followed one");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Air Kills & Losses", Format::Integer);
    b.line("ESP~0", who("Spain · Enemy Losses", 0)).reading(H1936, known(5));
    b.line("ESP~1", who("Spain · Own Losses", 0).role(crate::Role::Comparison)).reading(H1936, known(3));
    b.line("GER~0", who("German Reich · Enemy Losses", 1)).reading(H1936, known(9));
    b.line("GER~1", who("German Reich · Own Losses", 1).role(crate::Role::Comparison)).reading(H1936, known(2));
    b.follow("ESP~0");
    let l = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 260.0).layout;
    let strength: Vec<(&str, bool)> = l.lines.iter().map(|x| (x.key.as_str(), x.width > kit.cx().stroke(kit.styles.time_chart.rest_stroke))).collect();
    assert_eq!(strength, [("ESP~0", true), ("ESP~1", true), ("GER~0", false), ("GER~1", false)], "both measures of the followed country lead by their weight");
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "V", Format::Integer);
    b.line("ESP", who("Spain", 0)).reading(H1936, known(5));
    b.line("GER", who("German Reich", 1)).reading(H1936, known(9));
    b.follow("ESP");
    let l = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 260.0).layout;
    assert!(l.lines.iter().all(|x| x.opacity == 1.0), "a stack mutes no layer, for its layers are read against each other");
}

#[test]
fn a_point_on_a_chart_that_opens_a_view_drills_into_that_hour() {
    let kit = Kit::new();
    let chart = |opens: bool| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Fuel", Format::Integer);
        b.line("ESP", who("Spain", 0)).reading(H1936, known(5));
        if opens {
            b.point(widget_core::drill::Sibling::new("day", &[("country", "ESP")]));
        }
        b.build().unwrap().into_model()
    };
    let click = |m: &TimeChartModel, drag: f32| {
        let d = draw(&kit, m, None, &ChartState::default(), 800.0, 260.0);
        let plot = d.layout.plot;
        let at = Point::new(f32::midpoint(plot.x0, plot.x1), f32::midpoint(plot.y0, plot.y1));
        let hit = widget_core::Hit { target: ChartTarget::Plot, rect: plot, local: scene_marks::Point::default() };
        let (pressed, _) = TimeChart::reduce(m, &d.layout, &ChartState::default(), &Input::Press { at, over: Some(hit.clone()), button: widget_core::Button::Primary }, &kit.cx());
        let (moved, _) = TimeChart::reduce(m, &d.layout, &pressed, &Input::Move { at: Point::new(at.x + drag, at.y), over: Some(hit.clone()) }, &kit.cx());
        TimeChart::reduce(m, &d.layout, &moved, &Input::Release { at: Point::new(at.x + drag, at.y), over: Some(hit), button: widget_core::Button::Primary }, &kit.cx()).1
    };
    let intents = click(&chart(true), 0.0);
    let [Intent::Drill(into)] = intents.as_slice() else { panic!("a click on the plot drills: {intents:?}") };
    let opened = into.view.as_ref().expect("into a sibling view");
    let hour = opened.hour.expect("at the clicked hour");
    assert!((H1936..=H1936 + 100).contains(&hour), "an hour the chart shows: {hour}");
    assert_eq!((&*opened.view, opened.options.as_slice()), ("day", [(Arc::from("country"), Arc::from("ESP"))].as_slice()), "the view and options the chart names");
    assert_eq!((&*into.ids[0], &*into.name), (format!("h:{hour}").as_str(), widget_core::date::format_day(hour).as_str()), "the step is the hour, named by its date for the way back");
    assert_eq!(widget_core::tooltip::Click::of(&intents[0]), Some(widget_core::tooltip::Click::Drill), "which the hover calls a breakdown");
    let m = chart(true);
    let state = ChartState { cursor: Some(hour), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 800.0, 260.0);
    let enter = Input::Key { nav: Nav::Activate, mods: Mods::default(), time_ms: 0 };
    assert_eq!(TimeChart::reduce(&m, &d.layout, &state, &enter, &kit.cx()).1, intents, "Enter drills into the same hour as a click");
    assert!(click(&chart(true), 40.0).is_empty(), "a drag pans and opens nothing");
    assert!(click(&chart(false), 0.0).is_empty(), "a chart that opens nothing takes no click");
}

fn hovered_in(kit: &Kit, m: &TimeChartModel, target: ChartTarget) -> ChartLayout {
    let d = draw(kit, m, None, &ChartState::default(), 800.0, 260.0);
    let hit = widget_core::Hit { target, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() };
    let (s, _) = TimeChart::reduce(m, &d.layout, &ChartState::default(), &Input::Move { at: Point::new(0.0, 0.0), over: Some(hit) }, &kit.cx());
    draw(kit, m, None, &s, 800.0, 260.0).layout
}

#[test]
fn a_legend_entry_hides_its_series_from_the_plot_and_stays_in_the_legend_dimmed() {
    let kit = Kit::new();
    let model = |hidden: &[&str]| {
        let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "V", Format::Integer);
        b.legend(true).hidden(&hidden.iter().map(|h| Arc::from(*h)).collect::<Vec<Arc<str>>>());
        for (i, k) in ["A", "B"].iter().enumerate() {
            b.line(k, who(&format!("Line {k}"), i as u8)).readings([(H1936, known(10)), (H1936 + 100, known(20))]);
        }
        b.build().unwrap().into_model()
    };
    let all = model(&[]);
    let d = draw(&kit, &all, None, &ChartState::default(), 800.0, 300.0);
    let (_, intents) = TimeChart::reduce(&all, &d.layout, &ChartState::default(), &released(ChartTarget::Legend(RowKey::from("A"))), &kit.cx());
    assert_eq!(intents, [Intent::Rows { option: widget_core::legend_toggle::OPTION.into(), keys: vec![Arc::from("A")] }], "hiding saves the series' key");
    let hidden = model(&["A"]);
    assert!(!hidden.has_line(&RowKey::from("A")), "the hidden series leaves the plotted data, so the stack and axis are what is left");
    let d = draw(&kit, &hidden, None, &ChartState::default(), 800.0, 300.0);
    let (_, entries, _) = d.layout.legend.clone().expect("the legend stays");
    assert!(entries.iter().any(|e| e.label == "Line A" && e.hidden), "its entry stays in place, dimmed: {entries:?}");
    assert!(d.layout.line(&RowKey::from("A")).is_none());
    assert!(d.scene.semantics().iter().any(|n| n.role == Role::Button && n.pressed == Some(false) && n.name == "Line A"), "and it is a toggle that reads as off");
    let (_, intents) = TimeChart::reduce(&hidden, &d.layout, &ChartState::default(), &released(ChartTarget::Legend(RowKey::from("B"))), &kit.cx());
    assert!(intents.is_empty(), "the last series shown cannot be hidden");
}

#[test]
fn a_hidden_line_or_layer_fades_out_over_the_exit_motion_and_back_in_over_the_enter_motion_and_a_cut_snaps() {
    use widget_core::Clock;
    let kit = Kit::new();
    let cx = kit.cx();
    for stacked in [false, true] {
        let model = |hidden: &[&str]| {
            let mut b = if stacked { TimeChartBuilder::stacked(H1936, H1936 + 100, "V", Format::Integer) } else { TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer) };
            b.legend(true).hidden(&hidden.iter().map(|h| Arc::from(*h)).collect::<Vec<Arc<str>>>());
            for (i, k) in ["A", "B"].iter().enumerate() {
                b.line(k, who(&format!("Line {k}"), i as u8)).readings([(H1936, known(10 + 10 * i as i64)), (H1936 + 100, known(20 + 10 * i as i64))]);
            }
            widget_core::model::Valid::new(b.build().unwrap().into_model()).unwrap()
        };
        let m = &kit.tokens.motion;
        let fades = Fades { enter: m.enter.seconds(), exit: m.exit.seconds() };
        let mut panel = chart_panel((800.0, 300.0));
        panel.set_model(model(&[]), None);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(1.0));
        let rgb = panel.layout().unwrap().line(&RowKey::from("A")).unwrap().colour.0 & 0x00ff_ffff;
        let a = |panel: &widget_core::Panel<TimeChart>| panel.scene().draw_list().into_iter().filter(|(r, _)| r.color & 0x00ff_ffff == rgb).map(|(_, s)| s.opacity).reduce(f32::min);
        assert_eq!(a(&panel), Some(1.0), "A is drawn, stacked {stacked}");
        panel.set_model(model(&["A"]), None);
        panel.rebuild(&cx, fades);
        panel.pose(&cx, &Clock { dt: fades.exit * 0.5, ..Clock::still(1.0) });
        assert!(a(&panel).is_some_and(|o| o > 0.0 && o < 1.0), "half way through the exit motion hidden A is fading where it was, stacked {stacked}: {:?}", a(&panel));
        panel.pose(&cx, &Clock { dt: fades.exit, ..Clock::still(1.0) });
        assert_eq!(a(&panel), None, "then it is gone, stacked {stacked}");
        panel.set_model(model(&[]), None);
        panel.rebuild(&cx, fades);
        panel.pose(&cx, &Clock { dt: fades.enter * 0.5, ..Clock::still(1.0) });
        assert!(a(&panel).is_some_and(|o| o > 0.0 && o < 1.0), "shown again it fades in, stacked {stacked}: {:?}", a(&panel));
        panel.pose(&cx, &Clock { dt: fades.enter, ..Clock::still(1.0) });
        assert_eq!(a(&panel), Some(1.0));
        panel.set_model(model(&["A"]), None);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(1.0));
        assert_eq!(a(&panel), None, "a cut, as under reduced motion, takes it at once, stacked {stacked}");
    }

    let m = &kit.tokens.motion;
    let fades = Fades { enter: m.enter.seconds(), exit: m.exit.seconds() };
    let mut panel = chart_panel((800.0, 320.0));
    panel.set_model(widget_core::model::Valid::new(parted_hiding(true, &[])).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(1.0));
    let rgb = panel.layout().unwrap().panels.as_ref().unwrap().layers[0].colour.0 & 0x00ff_ffff;
    let military = |panel: &widget_core::Panel<TimeChart>| panel.scene().draw_list().into_iter().filter(|(r, _)| r.color & 0x00ff_ffff == rgb).map(|(_, s)| s.opacity).reduce(f32::min);
    assert_eq!(military(&panel), Some(1.0));
    panel.set_model(widget_core::model::Valid::new(parted_hiding(true, &["Military"])).unwrap(), None);
    panel.rebuild(&cx, fades);
    panel.pose(&cx, &Clock { dt: fades.exit * 0.5, ..Clock::still(1.0) });
    assert!(military(&panel).is_some_and(|o| o > 0.0 && o < 1.0), "a part hidden from split panels fades out of every panel: {:?}", military(&panel));
    panel.pose(&cx, &Clock { dt: fades.exit, ..Clock::still(1.0) });
    assert_eq!(military(&panel), None);
}

fn chart_panel(size: (f32, f32)) -> widget_core::Panel<TimeChart> {
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "D".into(), ..widget_core::FrameContent::default() };
    widget_frame::install();
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, size);
    panel.set_body(widget_core::Body::Picture);
    panel
}

#[test]
fn a_marker_with_folded_events_shows_its_hour_without_a_click_action() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&reading::Placed);
    let mut panel = chart_panel((800.0, 320.0));
    panel.set_model(widget_core::model::Valid::new(crowded()).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let l = panel.layout().unwrap().clone();
    let icon = &l.markers[0];
    assert!(icon.icon.is_some() && !icon.folded.is_empty());
    let at = Point::new(l.to_px(icon.at), l.marker_lane.centre().y);
    let _ = panel.pointer_move(&cx, at);
    let tip = panel.tooltip().expect("the marker names the folded events");
    assert_eq!(tip.hour, Some(H1936 + 50 * 24));
    assert_eq!(tip.click, None);
    let mut intents = panel.press(&cx, at, widget_core::Button::Primary);
    intents.extend(panel.release(&cx, at, widget_core::Button::Primary));
    assert!(intents.is_empty(), "a folded marker leaves the campaign date alone");
    let _ = panel.pointer_move(&cx, l.plot.centre());
    assert_eq!(panel.tooltip().and_then(|tip| tip.click), None, "and says nothing where a click does nothing");
}

#[test]
fn time_ticks_label_days_months_and_years_as_today() {
    let kit = Kit::new();
    let cx = kit.cx();
    let days = time_ticks(hour(1936, 3, 1), hour(1936, 3, 20), 600.0, (false, None), &cx, &Default::default()).0;
    let labels: Vec<&str> = days.iter().filter_map(|t| t.label.as_deref()).collect();
    assert!(labels.len() >= 5 && labels.iter().all(|l| l.ends_with(" Mar")), "days are labelled by date, and a dated first label would crowd the next: {labels:?}");
    let months = time_ticks(hour(1936, 3, 1), hour(1937, 2, 1), 600.0, (false, None), &cx, &Default::default()).0;
    let labels: Vec<&str> = months.iter().filter_map(|t| t.label.as_deref()).collect();
    assert_eq!(labels, ["Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "1937"], "every month is named from its tick, the year on January; Mar 1936 would crowd April");
    let years = time_ticks(H1936, hour(1946, 1, 1), 600.0, (false, None), &cx, &Default::default()).0;
    assert_eq!(years.first().and_then(|t| t.label.as_deref()), Some("1936"));
    assert!(years.iter().filter(|t| t.label.is_some()).all(|t| t.major), "a ten-year span labels each year start");
    assert!(years.iter().any(|t| t.label.is_none() && !t.major), "half years are marked between the years");
}

fn wave(e: usize, h: i32) -> i64 {
    let x = f64::from(h - H1936);
    let s = e as f64 * 1.37;
    (1000.0 * (1.0 + 0.3 * (x * 0.0011 + s).sin() + 0.1 * (x * 0.013 + s * 2.1).sin())).round() as i64
}

fn chart(n: usize, start: i32, end: i32, every: i32, trailing: Option<u32>) -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(start, end, "Divisions", Format::Integer);
    if let Some(d) = trailing {
        b.trailing_days(d);
    }
    for e in 0..n {
        let mut line = b.line(&format!("C{e:02}"), who(&format!("Country {e}"), (e % 20) as u8));
        let mut h = start;
        while h <= end {
            line = line.reading(h, known(wave(e, h)));
            h += every;
        }
    }
    b.build().unwrap().into_model()
}

fn step_to(m: &TimeChartModel, to: i32, every: i32) -> TimeChartDelta {
    let mut st = m.step(to).unwrap();
    let n = m.series().lines().len();
    let mut h = m.hour() + 1;
    while h <= to {
        if (h - m.series().origin()) % every == 0 {
            for e in 0..n {
                st.reading_at(&format!("C{e:02}"), h, &known(wave(e, h)));
            }
        }
        h += 1;
    }
    st.finish().unwrap()
}

#[test]
fn the_delta_from_one_hour_to_the_next_rebuilds_the_next_model_and_stays_small() {
    let a = chart(20, H1936, H1936 + 24 * 300, 1, None);
    let d = step_to(&a, a.hour() + 1, 1);
    let bytes = d.to_bytes();
    let mut b = widget_core::model::Valid::new(a.clone()).unwrap();
    b.apply(&TimeChartDelta::from_bytes(&bytes).unwrap()).unwrap();
    let b = b.into_model();
    assert_eq!(b, chart(20, H1936, H1936 + 24 * 300 + 1, 1, None));
    assert!(bytes.len() < 400, "an hour of 20 series is {} bytes", bytes.len());
    assert_eq!(widget_core::model::Valid::<TimeChartModel>::read(&b.to_bytes()).unwrap().into_model(), b);
    let mut store: HashMap<u64, Arc<Block>> = HashMap::new();
    let mut w = Writer::default();
    b.encode_keyframe(&mut w, &mut |blk| {
        store.insert(blk.id(), blk.clone());
    });
    let back = TimeChartModel::decode_keyframe(&mut Reader::new(&w.bytes), &|id| store.get(&id).cloned()).unwrap();
    assert_eq!(back.into_model(), b);
    assert_eq!(a.diff(&b).series.appended.len(), 20);
}

fn run(kit: &Kit, models: &[TimeChartModel], w: f32, h: f32, mut each: impl FnMut(usize, &scene_marks::Patch, &ChartLayout)) -> Scene {
    let cx = kit.cx();
    let mut scene = Scene::new();
    let mut pose = Pose::new();
    let state = ChartState::default();
    let body = Rect::new(0.0, 0.0, w, h);
    for (i, m) in models.iter().enumerate() {
        let layout = TimeChart::layout(m, models.get(i + 1), &state, body, &cx);
        let mut out = Out::new();
        TimeChart::marks(m, &layout, &state, &cx, &mut out);
        let (build, picture) = out.finish();
        scene.reconcile(build, Fades::NONE);
        let clock = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 60.0, playing: true, reduced: false, reset: false };
        pose.apply(&picture, &clock, &kit.tokens, &mut scene);
        let patch = scene.patch();
        each(i, &patch, &layout);
    }
    scene
}

#[test]
fn a_top_speed_step_patches_new_history_and_slots_only() {
    let kit = Kit::new();
    let mut models = vec![chart(20, H1936, H1936 + 24 * 365 * 4, 24, None)];
    for _ in 0..40 {
        let last = models.last().unwrap();
        let mut next = last.clone();
        next.change(&step_to(last, last.hour() + 24, 24)).unwrap();
        models.push(next);
    }
    let mut max = 0usize;
    let mut records = 0usize;
    run(&kit, &models, 600.0, 320.0, |i, p, _| {
        if i > 1 {
            max = max.max(p.bytes());
            records = records.max(p.records.len());
        }
    });
    assert!(max <= 24 * 1024, "a top-speed step patched {max} bytes");
    assert!(records <= 20 * 20, "a top-speed step rewrote {records} records for 20 series");
}

#[test]
fn a_domain_change_alone_is_slot_writes() {
    let kit = Kit::new();
    let m = chart(5, H1936, H1936 + 24 * 400, 24, Some(60));
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 300.0);
    let mut scene = d.scene;
    let mut picture = d.picture;
    picture.domains[0].target.1 *= 3.0;
    let mut pose = d.pose;
    let clock = Clock { dt: 0.05, fraction: 0.0, interval: 1.0, playing: true, reduced: false, reset: false };
    pose.apply(&picture, &clock, &kit.tokens, &mut scene);
    let p = scene.patch();
    assert!(p.records.is_empty() && !p.slots.is_empty(), "{} records, {} slots", p.records.len(), p.slots.len());
}

#[derive(Clone, Debug)]
pub(crate) enum G {
    V(i64),
    Partial(i64),
    Missing,
    Na,
}

fn arb_edits() -> impl Strategy<Value = Vec<(Edit, Vec<PokeSpec>)>> {
    let seam = (any::<prop::sample::Index>(), prop::collection::vec(prop::option::of(arb_g()), 4), arb_late());
    (prop::collection::vec((arb_edit(), prop::collection::vec(arb_poke(), 0..3)), 1..14), prop::option::weighted(0.75, seam)).prop_map(|(mut edits, seam)| {
        if let Some((at, values, late)) = seam {
            let i = at.index(edits.len() + 1);
            edits.splice(i..i, [(Edit::Seam(values), Vec::new()), (Edit::Late(late), Vec::new())]);
        }
        edits
    })
}

fn arb_late() -> impl Strategy<Value = Option<G>> {
    prop_oneof![3 => (-500i64..0).prop_map(|v| Some(G::V(v))), 3 => Just(Some(G::V(0))), 1 => Just(Some(G::Missing)), 1 => Just(Some(G::Na)), 1 => (0i64..400).prop_map(|v| Some(G::Partial(v))), 1 => Just(None)]
}

fn arb_g() -> impl Strategy<Value = G> {
    prop_oneof![6 => (-500i64..5000).prop_map(G::V), 1 => (0i64..400).prop_map(G::Partial), 1 => Just(G::Missing), 1 => Just(G::Na)]
}

impl G {
    fn value(&self) -> Value {
        match self {
            G::V(v) => known(*v),
            G::Partial(v) => Value::partial(Fixed::integer(i128::from(*v)), reason("unread days"), Bound::Partial),
            G::Missing => Value::NotRecorded(reason("Game not running")),
            G::Na => Value::NotApplicable(reason("No navy")),
        }
    }
}

fn arb_chart() -> impl Strategy<Value = (TimeChartModel, Vec<Vec<(i32, G)>>)> {
    (1i32..20_000, prop::collection::vec(prop::collection::vec((1i32..400, arb_g()), 0..40), 1..5), 0u8..3, any::<bool>(), prop::option::of(1u32..400), prop::option::of((0i64..50, 1i64..200))).prop_map(|(span, lines, form, step, days, bounds)| {
        let end = H1936 + span;
        let mut b = match form {
            0 => TimeChartBuilder::lines(H1936, end, "Value", Format::Integer),
            1 => TimeChartBuilder::stacked(H1936, end, "Value", Format::Integer),
            _ => TimeChartBuilder::share(H1936, end, "Value", Format::Integer),
        };
        if step {
            b.step();
        }
        if let Some(d) = days {
            b.trailing_days(d);
        }
        if let Some((lo, span)) = bounds {
            b.min(Fixed::integer(i128::from(lo))).max(Fixed::integer(i128::from(lo + span)));
        }
        let mut kept = Vec::new();
        for (i, steps) in lines.into_iter().enumerate() {
            let mut h = H1936;
            let mut pts = Vec::new();
            for (k, (d, g)) in steps.into_iter().enumerate() {
                h = if k == 0 { H1936 + d - 1 } else { h + d };
                if h > end {
                    break;
                }
                pts.push((h, g));
            }
            b.line(&format!("L{i}"), who(&format!("Line {i}"), i as u8)).readings(pts.iter().map(|(h, g)| (*h, g.value())));
            kept.push(pts);
        }
        (b.build().unwrap().into_model(), kept)
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn any_chart_at_any_size_draws_the_same_bytes_twice((m, _) in arb_chart(), w in 1.0f32..1800.0, h in 1.0f32..900.0, hover in prop::option::of(0i32..20_000)) {
        let kit = Kit::shared();
        let state = ChartState { hover: hover.map(|x| H1936 + x), pointer_y: Some(h * 0.5), ..ChartState::default() };
        let a = draw(kit, &m, None, &state, w, h);
        let b = draw(kit, &m, None, &state, w, h);
        prop_assert_eq!(&a.first, &b.first);
    }

    #[test]
    fn no_line_is_drawn_across_a_missing_hour((m, lines) in arb_chart(), w in 200.0f32..1800.0) {
        let kit = Kit::new();
        prop_assume!(m.spec().form == crate::Form::Lines && lines.len() == 1);
        let d = draw(&kit, &m, None, &ChartState::default(), w, 400.0);
        let bad = crossings(&d, &m.series().lines()[0].history);
        prop_assert!(bad.is_empty(), "{:?}", bad);
    }

    #[test]
    fn the_domain_holds_every_drawn_value((m, _) in arb_chart(), w in 120.0f32..1600.0, h in 120.0f32..900.0) {
        let kit = Kit::new();
        let d = draw(&kit, &m, None, &ChartState::default(), w, h);
        let mut p = scene_marks::Presented::default();
        p.apply(&d.first);
        let plot = d.layout.plot;
        let plots: Vec<scene_marks::Rect> = std::iter::once(plot).chain(d.layout.under.as_ref().map(|under| under.plot)).collect();
        let eps = 0.5;
        for (r, slot) in p.draw_list() {
            if !matches!(r.kind, kind::CAPSULE | kind::RECT) || slot.scale[0] == 1.0 || slot.scale[1] == 1.0 {
                continue;
            }
            let (x0, x1) = (r.a[0] * slot.scale[0] + slot.translate[0], r.a[2] * slot.scale[0] + slot.translate[0]);
            let (lo, hi) = (x0.min(x1).max(plot.x0), x0.max(x1).min(plot.x1));
            if lo > hi || (lo == hi && x0 != x1) {
                continue;
            }
            for (x, y) in [(r.a[0], r.a[1]), (r.a[2], r.a[3])] {
                let px = x * slot.scale[0] + slot.translate[0];
                let py = y * slot.scale[1] + slot.translate[1];
                if px >= plot.x0 && px <= plot.x1 {
                    prop_assert!(plots.iter().any(|plot| py >= plot.y0 - eps && py <= plot.y1 + eps), "value {} drew at {} outside {:?}", y, py, plots);
                }
            }
        }
    }
}

type Drawn2 = Vec<(scene_marks::record::Record, scene_marks::record::SlotRecord)>;

fn presented(d: &Drawn) -> Drawn2 {
    let mut p = scene_marks::Presented::default();
    p.apply(&d.first);
    p.draw_list()
}

fn in_data(slot: &scene_marks::record::SlotRecord) -> bool {
    slot.scale[0] != 1.0 && slot.scale[1] != 1.0
}

fn hour_at_px(l: &ChartLayout, px: f32) -> f64 {
    f64::from(l.window.0) + f64::from(px - l.plot.x0) / f64::from(l.px_per_hour)
}

fn local_hour(l: &ChartLayout, slot: &scene_marks::record::SlotRecord, x: f32) -> f64 {
    hour_at_px(l, x * slot.scale[0] + slot.translate[0])
}

fn crossings(d: &Drawn, line: &widget_core::model::series::History) -> Vec<String> {
    let l = &d.layout;
    let mut bad = Vec::new();
    for (r, slot) in presented(d) {
        if r.kind != kind::CAPSULE || !in_data(&slot) {
            continue;
        }
        let (a, b) = (local_hour(l, &slot, r.a[0]), local_hour(l, &slot, r.a[2]));
        let (a, b) = (a.min(b), a.max(b));
        let mut h = (a + 1e-3).ceil();
        while h < b - 1e-3 {
            if h >= 0.0 && !line.bucket(0, h as u64).has_value() {
                bad.push(format!("a segment from {a} to {b} crosses unrecorded hour {h}"));
            }
            h += 1.0;
        }
    }
    bad
}

fn points_at(d: &Drawn) -> Vec<(f64, f32)> {
    presented(d)
        .into_iter()
        .filter(|(r, s)| r.kind == kind::CAPSULE && in_data(s) && r.a[0] == r.a[2] && r.a[1] == r.a[3])
        .map(|(r, s)| (local_hour(&d.layout, &s, r.a[0]), r.a[1]))
        .collect()
}

#[test]
fn a_line_never_joins_across_a_missing_hour_inside_a_compressed_bucket() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 2000, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 101, Value::NotRecorded(reason("Country unread"))), (H1936 + 102, known(5))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 640.0, 240.0);
    assert_eq!(d.layout.shift, 2, "a bucket holds four hours at this size");
    let bad = crossings(&d, &m.series().lines()[0].history);
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn a_lone_recorded_reading_is_drawn_as_a_point() {
    let kit = Kit::new();
    for (end, at) in [(100, 50), (20_000, 5_000)] {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + end, "V", Format::Integer);
        b.line("A", who("A", 0)).readings([(H1936, Value::NotRecorded(reason("Country unread"))), (H1936 + at, known(7)), (H1936 + at + 1, Value::NotRecorded(reason("Country unread")))]);
        let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
        let found = points_at(&d);
        assert!(found.iter().any(|(h, v)| (*h - f64::from(at)).abs() < 1.0 && *v == 7.0), "end {end}: {found:?}");
    }
}

fn fills_of(d: &Drawn, line: usize, cx: &Ctx<'_>) -> Vec<(f64, f64, f32, f32)> {
    let l = &d.layout;
    let p = &l.lines[line];
    let fill = p.colour.with_alpha(cx.styles.time_chart.stack_fill_opacity * p.opacity);
    presented(d)
        .into_iter()
        .filter(|(r, s)| r.kind == kind::BAND && in_data(s) && r.color == fill.0)
        .map(|(r, s)| (local_hour(l, &s, r.b[0]), local_hour(l, &s, r.b[1]), r.a[0], r.a[1]))
        .collect()
}

#[test]
fn a_share_paints_a_contributor_only_from_its_first_reading() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::share(H1936, H1936 + 5000, "Factories", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(10));
    b.line("B", who("B", 1)).reading(H1936 + 12, known(10));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 900.0, 300.0);
    assert_eq!(d.layout.shift, 3, "hours 8 to 15 share one bucket");
    let first = fills_of(&d, 1, &kit.cx()).iter().map(|f| f.0).fold(f64::INFINITY, f64::min);
    assert!(first >= 12.0 - 1e-3, "B is painted from hour {first}, before its first reading at 12");
    let a = fills_of(&d, 0, &kit.cx());
    assert!(a.iter().any(|f| f.0 <= 8.0 + 1e-3 && f.1 >= 12.0 - 1e-3 && (f.2 - f.3 - 1.0).abs() < 1e-6), "A holds the whole share until B arrives: {a:?}");
}

#[test]
fn a_share_with_a_partial_contributor_is_withheld_not_normalised() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::share(H1936, H1936 + 500, "Factories", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(10));
    b.line("B", who("B", 1)).reading(H1936, Value::partial(Fixed::integer(10), reason("2 states unread"), Bound::AtLeast));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
    let columns = |m: &TimeChartModel, l: &ChartLayout| TimeChart::drawn(m, l).into_iter().filter(|d| d.fact == "column").map(|d| d.shown).collect::<Vec<_>>();
    assert_eq!(columns(&m, &d.layout), vec![widget_core::Shown::Withheld], "a total with a partial part is never split into shares");
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 500, "Factories", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(10));
    b.line("B", who("B", 1)).reading(H1936, Value::NotRecorded(reason("Country unread")));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
    assert_eq!(columns(&m, &d.layout), vec![widget_core::Shown::Missing], "an unknown part of a stack is drawn as missing");
    for share in [false, true] {
        let mut b = if share { TimeChartBuilder::share(H1936, H1936 + 500, "Factories", Format::Integer) } else { TimeChartBuilder::stacked(H1936, H1936 + 500, "Factories", Format::Integer) };
        b.line("A", who("A", 0)).reading(H1936, Value::partial(Fixed::integer(1), reason("unread days"), Bound::AtLeast));
        b.line("B", who("B", 1)).reading(H1936, Value::NotRecorded(reason("Country unread")));
        let m = b.build().unwrap().into_model();
        let d = draw(&kit, &m, None, &ChartState::default(), 200.0, 400.0);
        assert_eq!(columns(&m, &d.layout), vec![widget_core::Shown::Missing], "share {share}: a partial part beside an unknown one is never drawn as a plain stack");
    }
}

#[test]
fn a_step_refuses_a_reading_inside_a_gap_it_or_the_model_declares() {
    let m = chart(2, H1936, H1936 + 100, 1, None);
    let mut st = m.step(H1936 + 105).unwrap();
    st.gap_begins(H1936 + 102, crate::Darkness::Gap, "Game not running");
    st.reading_at("C00", H1936 + 103, &known(1));
    assert!(matches!(st.finish(), Err(crate::BuildError::ReadingInGap { hour, .. }) if hour == H1936 + 103));
    let mut st = m.step(H1936 + 105).unwrap();
    st.gap_begins(H1936 + 102, crate::Darkness::Gap, "Game not running").gap_ends(H1936 + 103);
    st.reading_at("C00", H1936 + 104, &known(1));
    assert!(st.finish().is_ok(), "a reading after the gap ends is accepted");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.gap(H1936 + 5, None, crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).reading(H1936, known(1));
    let open = b.build().unwrap().into_model();
    let mut st = open.step(H1936 + 12).unwrap();
    st.reading_at("A", H1936 + 11, &known(2));
    assert!(matches!(st.finish(), Err(crate::BuildError::ReadingInGap { .. })), "a gap the model holds open refuses the reading too");
}

#[test]
fn configured_bounds_are_a_target_and_never_clip_a_recorded_value() {
    let kit = Kit::new();
    let d = draw(&kit, &percent(120, Some(20), Some(80)), None, &ChartState::default(), 600.0, 220.0);
    assert_eq!((d.layout.axis.lo, d.layout.axis.hi), (20.0, 80.0));
    assert!(d.layout.domain.shown_at_rest().1 >= 120.0, "{:?}", d.layout.domain);
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 50, "V", Format::Integer);
    b.min(Fixed::integer(100_000_000)).max(Fixed::integer(100_000_001));
    b.line("A", who("A", 0)).reading(H1936, known(100_000_000));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 220.0);
    let (lo, hi) = d.layout.domain.shown_at_rest();
    assert!(hi > lo && d.layout.domain.target.1 > d.layout.domain.target.0, "{:?}", d.layout.domain);
}

#[test]
fn the_automatic_domain_measures_what_is_drawn_in_the_window() {
    let kit = Kit::new();
    let flat = |spike: Option<i32>, end: i32| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + end, "V", Format::Integer);
        b.trailing_days(1000);
        let mut pts = vec![(H1936, known(10))];
        if let Some(s) = spike {
            pts.extend([(H1936 + s, known(1000)), (H1936 + s + 1, known(10))]);
        }
        b.line("A", who("A", 0)).readings(pts);
        b.build().unwrap().into_model()
    };
    let mut seen = false;
    for end in 40_000..40_064 {
        let d = draw(&kit, &flat(None, end), None, &ChartState::default(), 520.0, 240.0);
        let (s, w0) = (d.layout.shift, d.layout.window.0);
        let start = ((w0 as u64) >> s) << s;
        let into = w0 - start as f32;
        if s < 6 || into < 16.0 || into > ((1u64 << s) as f32 - 1.0) / 2.0 {
            continue;
        }
        seen = true;
        let d = draw(&kit, &flat(Some(start as i32), end), None, &ChartState::default(), 520.0, 240.0);
        assert!(d.layout.domain.shown_at_rest().1 >= 1000.0, "the spike drawn by the bucket at the window's start is in the domain: {:?}", d.layout.domain);
    }
    assert!(seen, "some head puts a drawn spike before the window start");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 5000, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 4000, known(100_000)), (H1936 + 4001, known(10))]);
    let state = ChartState { zoom: Some(crate::Zoom::Window(H1936 + 100, H1936 + 400)), ..ChartState::default() };
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &state, 600.0, 240.0);
    assert!(d.layout.domain.shown_at_rest().1 < 1000.0, "a spike after a zoomed window does not flatten it: {:?}", d.layout.domain);
}

#[test]
fn a_step_series_holds_its_value_until_the_change_hour() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.step();
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 100, known(10))]);
    let m = b.build().unwrap().into_model();
    let mut n = m.clone();
    let mut st = m.step(H1936 + 101).unwrap();
    st.reading("A", &known(20));
    n.change(&st.finish().unwrap()).unwrap();
    let d = draw(&kit, &m, Some(&n), &ChartState::default(), 600.0, 240.0);
    let h = d.layout.lines[0].head.unwrap();
    assert_eq!(h.next.y, h.now.y, "the dot holds 10 until hour 101 arrives");
    let label = &d.layout.labels[0];
    assert_eq!(label.anchor.to, label.anchor.from);
    let diagonals = |d: &Drawn| presented(d).into_iter().filter(|(r, s)| r.kind == kind::CAPSULE && in_data(s) && r.a[0] != r.a[2] && r.a[1] != r.a[3]).count();
    assert_eq!(diagonals(&d), 0, "a sparse step series draws flat runs and upright rises, never a diagonal");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 900, "Experience", Format::Integer);
    b.step();
    b.line("A", who("Army", 0)).readings((0..=900).map(|h| (H1936 + h, known(i64::from(h / 37 * 3 + h % 2)))));
    let dense = b.build().unwrap().into_model();
    let d = draw(&kit, &dense, None, &ChartState::default(), 600.0, 240.0);
    assert!(!d.layout.lines[0].sparse, "the dense series takes the bucketed path");
    assert_eq!(diagonals(&d), 0, "a bucketed step series draws flat runs and upright rises, never a diagonal");
}

#[test]
fn hover_rows_announcements_and_the_point_node_carry_each_reading_s_own_hour() {
    let kit = Kit::new();
    let m = gappy();
    let state = ChartState { hover: Some(H1936 + 30), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 30)).unwrap();
    assert_eq!(tip.hour, Some(H1936 + 30));
    assert_eq!(tip.rows.iter().map(|r| (r.label.as_str(), r.hour)).collect::<Vec<_>>(), vec![("Belmar", Some(H1936)), ("Arvenia", Some(H1936 + 20))], "rows by value, each dated at its own reading");
    let point = d.scene.semantics().into_iter().find(|n| n.role == Role::Point).unwrap();
    assert_eq!(point.hour, Some(H1936 + 20));
    assert!(point.name.contains(&widget_core::date::format_date_time(H1936 + 20)), "{}", point.name);
    let key = |nav| Input::Key { nav, mods: Mods::default(), time_ms: 0 };
    let cursor = ChartState { cursor: Some(H1936 + 30), line: Some(RowKey::from("B")), ..ChartState::default() };
    let (_, intents) = TimeChart::reduce(&m, &d.layout, &cursor, &key(Nav::Up), &kit.cx());
    let said = intents.iter().find_map(|i| if let Intent::Announce(t) = i { Some(t.clone()) } else { None }).unwrap();
    assert!(said.contains(&widget_core::date::format_date_time(H1936 + 20)), "{said}");
}

#[test]
fn a_marker_found_in_a_long_step_keeps_its_own_hour() {
    let m = chart(1, H1936, H1936 + 499, 1, None);
    let mut st = m.step(H1936 + 502).unwrap();
    st.marker("war", H1936 + 500, "War declared");
    let mut n = m.clone();
    n.change(&st.finish().unwrap()).unwrap();
    assert_eq!(n.marker_hours().iter().map(|k| k.hour).collect::<Vec<_>>(), vec![H1936 + 500]);
    let mut st = m.step(H1936 + 502).unwrap();
    st.marker("late", H1936 + 503, "After the step");
    assert!(st.finish().is_err(), "a marker after the step's hour is refused");
}

#[test]
fn a_hovered_gap_band_says_recording_gap_and_never_a_neighbour_s_number() {
    let kit = Kit::new();
    let end = H1936 + 24 * 365 * 3;
    let mut b = TimeChartBuilder::lines(H1936, end, "Factories", Format::Integer);
    b.gap(H1936 + 5000, Some(H1936 + 5000), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 5001, known(6))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let g = &d.layout.gaps[0];
    let mid = Point::new(d.layout.to_px(f32::midpoint(g.x0, g.x1)), d.layout.plot.centre().y);
    let over = d.scene.hit(mid).and_then(|k| d.picture.target(k));
    let Some(widget_core::Target::Body(t @ ChartTarget::Gap(_))) = over else { panic!("{over:?}") };
    let (s, _) = TimeChart::reduce(&m, &d.layout, &ChartState::default(), &Input::Move { at: mid, over: Some(widget_core::Hit { target: t, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }) }, &kit.cx());
    let pointed = TimeChart::pointed(&m, &s, &d.layout).unwrap();
    let tip = TimeChart::tooltip(&m, &d.layout, &pointed, None).unwrap();
    let words = format!("{:?}", tip.rows);
    assert!(tip.title.starts_with(widget_core::body::STATE_NOT_RECORDED) && tip.rows.is_empty(), "{tip:?}");
    assert!(!words.contains("Game not running") && !words.contains("Exact"), "{words}");
    let why = "Bombing events were read in part in the hour of a load";
    let mut b = TimeChartBuilder::lines(H1936, end, "Factories", Format::Integer);
    b.gap(H1936 + 5000, Some(H1936 + 5000), crate::Darkness::Blind, why);
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 5001, known(6))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    assert!(d.layout.gaps.is_empty(), "an hour read in part is no gap and draws no band");
}

#[test]
fn an_inspected_missing_reading_stays_in_the_accessibility_tree() {
    let kit = Kit::new();
    let m = gappy();
    let d = draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 45), line: Some(RowKey::from("A")), ..ChartState::default() }, 600.0, 240.0);
    let point = d.scene.semantics().into_iter().find(|n| n.role == Role::Point).expect("a point node for the missing reading");
    assert!(point.value.as_ref().is_some_and(|v| v.spoken.contains(widget_core::missing::BLANK_VALUE)), "{point:?}");
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Factories", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(10));
    b.line("B", who("B", 1)).reading(H1936, known(5));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState { hover: Some(H1936 + 50), ..ChartState::default() }, 600.0, 240.0);
    assert!(d.scene.semantics().iter().any(|n| n.role == Role::Point), "a stacked chart speaks its inspected reading");
}

#[test]
fn wheel_zoom_clamps_its_span_and_the_whole_campaign_is_not_the_default_window() {
    let kit = Kit::new();
    let m = chart(1, H1936, H1936 + 24 * 400, 24, Some(30));
    let wheel = |state: &ChartState, dy: f32| {
        let d = draw(&kit, &m, None, state, 600.0, 240.0);
        let at = Point::new(d.layout.plot.x0 + d.layout.plot.width() * 0.3, d.layout.plot.centre().y);
        TimeChart::reduce(&m, &d.layout, state, &Input::Wheel { at, delta: Point::new(0.0, dy), step: widget_core::Step::Free }, &kit.cx()).0
    };
    let mut state = ChartState::default();
    for _ in 0..64 {
        state = wheel(&state, 1.0);
    }
    assert_eq!(state.zoom, Some(crate::Zoom::Whole));
    assert_eq!(draw(&kit, &m, None, &state, 600.0, 240.0).layout.window.0, 0.0, "zooming out reaches the whole campaign, not the trailing window");
    for _ in 0..64 {
        state = wheel(&state, -1.0);
    }
    let at_min = state.zoom;
    let Some(crate::Zoom::Window(a, z)) = at_min else { panic!("{at_min:?}") };
    assert_eq!(i64::from(z - a), i64::from(kit.styles.time_chart.min_zoom_count));
    assert_eq!(wheel(&state, -1.0).zoom, at_min, "another inward step at the minimum span leaves the window where it is");
}

#[test]
fn a_marker_hit_follows_the_window_the_screen_shows() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 24 * 60, "V", Format::Integer);
    b.trailing_days(14);
    b.line("A", who("A", 0)).readings((0..=60).map(|d| (H1936 + 24 * d, known(i64::from(d)))));
    b.marker("m", H1936 + 24 * 52, "War declared");
    let m = b.build().unwrap().into_model();
    let mut n = m.clone();
    let mut st = m.step(m.hour() + 72).unwrap();
    st.reading("A", &known(7));
    n.change(&st.finish().unwrap()).unwrap();
    let mut d = draw(&kit, &m, Some(&n), &ChartState::default(), 600.0, 240.0);
    d.pose.apply(&d.picture, &Clock::still(1.0), &kit.tokens, &mut d.scene);
    let l = &d.layout;
    let at = l.markers[0].at;
    let shown = l.plot.x0 + (at - l.window_next.0) * l.plot.width() / (l.window_next.1 - l.window_next.0);
    assert!((shown - l.markers[0].hit.centre().x).abs() > 4.0, "the window moves far enough to tell");
    let over = d.scene.hit(Point::new(shown, l.marker_lane.centre().y)).and_then(|k| d.picture.target(k));
    assert!(matches!(over, Some(widget_core::Target::Body(ChartTarget::Marker(_)))), "{over:?}");
}

#[test]
fn end_labels_that_do_not_fit_the_lane_give_way_and_every_series_stays_reachable() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 500, "Divisions", Format::Integer);
    for e in 0..12 {
        b.line(&format!("C{e:02}"), who(&format!("Country {e}"), e as u8)).readings([(H1936, known(100)), (H1936 + 500, known(100 + e))]);
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 190.0);
    let l = &d.layout;
    let st = &kit.styles.time_chart;
    let lane = l.label_lane;
    assert!(!l.labels.is_empty() && l.labels.len() < 12, "{} labels", l.labels.len());
    assert!(l.labels.iter().any(|e| e.key.as_str() == "C11"), "the largest line keeps an end label even when its series was listed last");
    let ys = d.picture.stacks[0].place(0.0, d.pose.domain(d.picture.stacks[0].axis).unwrap());
    let half = f32::midpoint(st.end_label_height, 0.0);
    assert!(ys.iter().all(|y| *y - half >= lane.0 - 1e-3 && *y + half <= lane.1 + 1e-3), "{ys:?} in {lane:?}");
    assert!(l.legend.is_none(), "end labels are the chart's one legend: no band legend beside them");
    let more = l.label_more.as_ref().expect("the series the lane cannot hold are counted on its last row");
    assert_eq!(l.labels.len() + more.keys.len(), 12, "every series is labelled or counted, once");
    assert!(more.rect.y0 >= lane.1 && more.rect.x0 == l.label_x, "the count sits on its own row below the labels, at the labels' edge: {:?} {lane:?}", more.rect);
    let tip = TimeChart::tooltip(&m, l, &ChartTarget::LabelMore, Some(more.rect)).expect("the count names what it holds");
    assert_eq!(tip.rows.len(), more.keys.len(), "with each one's reading");
    assert_eq!(d.scene.semantics().iter().filter(|n| n.role == Role::Series).count(), 12);

    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 500, "Tension", Format::Integer);
    for e in 0..12 {
        b.line(&format!("C{e:02}"), who(&format!("Country {e}"), e as u8)).readings([(H1936, known(10)), (H1936 + 500, known(10 + e))]);
    }
    b.follow("C00");
    let m = b.build().unwrap().into_model();
    for (w, h) in [(300.0, 150.0), (600.0, 190.0)] {
        let d = draw(&kit, &m, None, &ChartState::default(), w, h);
        let l = &d.layout;
        let lane = l.label_lane;
        assert!(!l.labels.is_empty() && l.labels.len() < 12, "a stacked chart keeps only the labels its plot holds: {}", l.labels.len());
        assert!(lane.1 <= l.axis_band.y0 + st.end_label_overhang + 1e-3, "the lane ends at the plot, above the date axis: {lane:?} {:?}", l.axis_band);
        let ys = d.picture.stacks[0].place(0.0, d.pose.domain(d.picture.stacks[0].axis).unwrap());
        assert!(ys.iter().all(|y| *y - half >= lane.0 - 1e-3 && *y + half <= lane.1 + 1e-3), "{ys:?} in {lane:?}");
        assert!(l.labels.iter().any(|e| e.key.as_str() == "C00"), "the followed series keeps its label though it is the smallest");
        assert!(l.labels.iter().any(|e| e.key.as_str() == "C11"), "the largest band keeps its label");
        assert!(l.legend.is_none(), "no band legend beside the end labels");
        assert_eq!(l.labels.len() + l.label_more.as_ref().map_or(0, |m| m.keys.len()), 12, "every series stays reachable");
    }
}

#[test]
fn stacked_end_labels_anchor_on_the_signed_bands_drawn() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Balance", Format::Integer);
    b.line("T", who("Others", 0).role(crate::Role::Tail)).reading(H1936, known(10));
    b.line("N", who("Negative", 1)).reading(H1936 + 100, known(-10));
    b.line("P", who("Positive", 2)).reading(H1936 + 100, known(10));
    b.end_labels(true);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 300.0);
    let anchor = |k: &str| d.layout.labels.iter().find(|e| e.key == RowKey::from(k)).map(|e| e.anchor.from);
    assert_eq!(anchor("N"), Some(-5.0), "a negative band anchors at its own middle");
    assert_eq!(anchor("P"), Some(15.0), "a hidden band below still lifts the band above it");
}

#[test]
fn legend_hit_rows_are_the_painted_rows_when_the_legend_wraps() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Factories", Format::Integer);
    b.months(false).unit("civilian and military factories, all states");
    for e in 0..8 {
        b.line(&format!("C{e}"), who(&format!("Country number {e}"), e as u8)).reading(H1936, known(10));
    }
    let open = ChartState { legend_open: true, ..ChartState::default() };
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &open, 420.0, 300.0);
    let (rect, entries, hits) = d.layout.legend.as_ref().unwrap();
    let rows = widget_core::paint::legend_rows(entries, rect.width(), None, &cx);
    assert!(rows.len() > 1, "the entries wrap the legend");
    let mut tops: Vec<f32> = hits.iter().map(|(_, r)| r.y0).collect();
    tops.dedup();
    assert_eq!(tops.len(), rows.len());
    for (r, range) in rows.iter().enumerate() {
        for i in range.clone() {
            assert_eq!(hits[i].1.y0, tops[r], "entry {i} is hit in the row it is painted in");
        }
    }
}

#[test]
fn a_folded_legend_keeps_to_its_one_line_band_even_when_its_first_name_is_long() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Political Power", Format::Integer);
    b.legend(true);
    b.line("L", who("Protektorat Böhmen-Mähren und Sudetenland", 0)).reading(H1936, known(10));
    for e in 1..11 {
        b.line(&format!("C{e}"), who(&format!("Country {e}"), e as u8)).reading(H1936, known(10));
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 260.0, 160.0);
    let (rect, entries, _) = d.layout.legend.as_ref().unwrap();
    let rows = widget_core::paint::legend_rows(entries, rect.width(), None, &cx);
    assert_eq!(rows.len(), 1, "a short chart's legend has one line, so what it shows fits one line: {rows:?}");
}

#[test]
fn a_keyed_stack_still_marks_each_flagged_layer_at_its_end() {
    let kit = Kit::new();
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Share Of World Tension", Format::Integer);
    b.legend(true);
    b.line("GER", who("German Reich", 0).art(flag("GER"))).readings([(H1936, known(60)), (H1936 + 100, known(64))]);
    b.line("ITA", who("Greater Italy", 1).art(flag("ITA"))).readings([(H1936, known(10)), (H1936 + 100, known(12))]);
    b.line("other", who("Other", 2)).readings([(H1936, known(1)), (H1936 + 100, known(1))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 1200.0, 420.0);
    assert!(d.layout.legend.is_some(), "the legend names the layers");
    let ends: Vec<(&str, bool, bool, bool)> = d.layout.labels.iter().map(|e| (e.key.as_str(), e.value_only, e.art.is_some(), e.name.is_some())).collect();
    assert_eq!(ends, [("GER", false, true, false), ("ITA", false, true, false), ("other", false, false, true)], "a wide stack's end labels keep each layer's flag beside its figure, as a narrow one does, and a layer with no flag keeps its name");
}

#[test]
fn two_series_requesting_one_slot_get_distinct_colours_and_solid_lines() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.legend(true);
    b.line("A", who("A", 3)).readings([(H1936, known(1)), (H1936 + 100, known(5))]);
    b.line("B", who("B", 3)).readings([(H1936, known(2)), (H1936 + 100, known(4))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
    let (_, entries, _) = d.layout.legend.as_ref().unwrap();
    assert_ne!(entries[0].colour, entries[1].colour);
    assert!(entries.iter().all(|e| e.dash.is_none()));
    let drawn = presented(&d);
    let line_strokes: std::collections::BTreeSet<(u32, u32)> = drawn.iter().filter(|(r, s)| r.kind == kind::CAPSULE && in_data(s)).map(|(r, _)| (r.b[1].to_bits(), r.b[2].to_bits())).collect();
    assert_eq!(line_strokes, std::collections::BTreeSet::from([(0, 0)]));

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.line("A", who("A", 3)).readings([(H1936, known(1)), (H1936 + 50, Value::NotApplicable(reason("Dissolved")))]);
    b.line("B", who("B", 3)).readings([(H1936, known(2)), (H1936 + 100, known(4))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
    let current = d.layout.lines.iter().find(|l| l.key.as_str() == "B").expect("B is drawn");
    assert_eq!(current.colour, Paint::Series(3).resolve(&kit.tokens), "a series held at the shown hour keeps its slot over one that has ended, as a view of the current series alone gives it");
}

#[test]
fn paired_measures_of_one_country_are_a_solid_and_a_dashed_line_in_its_hue_on_the_line_the_key_and_the_end_label() {
    let kit = Kit::new();
    let st = &kit.styles.time_chart;
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Air Kills & Losses", Format::Integer);
    b.legend(true);
    b.line("K~0", who("Korrland · Kills", 2)).readings([(H1936, known(1)), (H1936 + 100, known(9))]);
    b.line("K~1", who("Korrland · Losses", 2).role(crate::Role::Comparison)).readings([(H1936, known(2)), (H1936 + 100, known(4))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let paired = (st.paired_dash, st.paired_gap);
    let look: Vec<(&str, Option<(f32, f32)>, f32)> = d.layout.lines.iter().map(|l| (l.key.as_str(), l.dash, l.opacity)).collect();
    assert_eq!(look, [("K~0", None, 1.0), ("K~1", Some(paired), 1.0)], "the pair differs by stroke, never by opacity");
    assert_eq!(d.layout.lines[0].colour, d.layout.lines[1].colour, "both lines keep the country's hue");
    let (_, entries, _) = d.layout.legend.as_ref().unwrap();
    let keyed: Vec<(widget_core::paint::Pattern, Option<(f32, f32)>)> = entries.iter().filter(|e| e.id.is_some()).map(|e| (e.pattern, e.dash)).collect();
    assert_eq!(keyed, [(widget_core::paint::Pattern::Stroke, None), (widget_core::paint::Pattern::Solid, Some(paired))], "the key draws a solid and a dashed line");
    let said: Vec<(&str, Option<(f32, f32)>)> = entries.iter().filter(|e| e.id.is_none()).map(|e| (e.label.as_str(), e.dash)).collect();
    assert_eq!(said, [("Kills", None), ("Losses", Some(paired))], "and says what the solid and the dashed line each mean");
    let samples: Vec<Option<crate::layout::Sample>> = d.layout.labels.iter().map(|e| e.sample).collect();
    assert_eq!(samples, [Some(crate::layout::Sample::Solid), Some(crate::layout::Sample::Dashed(paired))], "each end label carries its line's stroke");
    for (line, sample) in d.layout.lines.iter().zip([widget_core::paint::Pattern::Stroke, widget_core::paint::Pattern::Dashed]) {
        let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Label(line.key.clone())).unwrap();
        assert_eq!(tip.rows[0].swatch, Some(widget_core::paint::Swatch::Legend(line.colour, sample)));
        let label = d.layout.labels.iter().find(|e| e.key == line.key).expect("the line's end label");
        assert!(tip.lines().iter().all(|r| r.value.printed().0 != label.drawn), "an end label's card never repeats the figure the label prints: {} in {:?}", label.drawn, tip.lines());
    }

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Air Kills & Losses", Format::Integer);
    for country in ["K", "L"] {
        let flag = Art::new(format!("{}{country}", widget_core::art::FLAG_PREFIX), country);
        b.line(&format!("{country}~part0"), who(&format!("{country} · Losses"), 2).art(flag.clone()).role(crate::Role::Comparison)).reading(H1936, known(2));
        b.line(&format!("{country}~part1"), who(&format!("{country} · Kills"), 2).art(flag)).reading(H1936, known(3));
    }
    b.follow("L~part0");
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    for pair in d.layout.lines.chunks_exact(2) {
        assert_eq!(pair[0].colour, pair[1].colour, "a country keeps its own pair together when two countries ask for the same slot");
    }
    for line in &d.layout.lines {
        let followed = line.key.as_str().starts_with('L');
        assert_eq!((line.top, line.width > kit.cx().stroke(kit.styles.time_chart.rest_stroke)), (followed, followed), "ranking by losses still highlights both measures of the followed country");
    }
    let narrow = draw(&kit, &m, None, &ChartState::default(), 290.0, 200.0);
    let (_, entries, _) = narrow.layout.legend.as_ref().expect("the dash key stays in a narrow tile");
    assert!(entries.iter().all(|e| e.id.is_none()), "it keys the strokes, never the countries the end labels name: {entries:?}");
    for line in &narrow.layout.lines {
        let labelled = narrow.layout.labels.iter().find(|e| e.key == line.key || e.with.contains(&line.key));
        let counted = narrow.layout.label_more.as_ref().is_some_and(|m| m.keys.contains(&line.key));
        assert!(labelled.is_some_and(|e| e.art.is_some()) || counted, "{} keeps its flag at its end, or is counted below the labels", line.key.as_str());
    }

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(1)), (H1936 + 100, known(5))]);
    b.line("B", who("B", 1)).readings([(H1936, known(2)), (H1936 + 100, known(4))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
    assert!(d.layout.lines.iter().all(|l| l.dash.is_none()) && d.layout.labels.iter().all(|e| e.sample.is_none()), "one line per country stays solid with no stroke sample");

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Fuel", Format::Integer);
    b.line("fuel", who("Fuel", 0)).readings([(H1936, known(30_000)), (H1936 + 100, known(154_000))]);
    b.line("cap", who("Capacity", 1).role(crate::Role::Ceiling)).readings([(H1936, known(120_000)), (H1936 + 100, known(225_000))]);
    b.area();
    let fuel = b.build().unwrap().into_model();
    let filled: Vec<(String, bool)> = draw(&kit, &fuel, None, &ChartState::default(), 560.0, 300.0).layout.lines.iter().map(|l| (l.key.as_str().to_owned(), l.area)).collect();
    assert_eq!(filled, [("fuel".to_owned(), true), ("cap".to_owned(), false)], "only the stock is filled; its ceiling is a dashed line over the fill, never a second fill blending into it");
    for (w, h) in [(560.0, 300.0), (300.0, 200.0)] {
        let d = draw(&kit, &fuel, None, &ChartState::default(), w, h);
        assert!(d.layout.legend.is_none(), "at {w} px the end labels name the stock and its ceiling, so no legend repeats them");
        let said: Vec<(Option<String>, Option<crate::layout::Sample>)> = d.layout.labels.iter().map(|e| (e.name.as_ref().map(glyphs), e.sample)).collect();
        assert_eq!(said, [(Some("Fuel".to_owned()), Some(crate::layout::Sample::Solid)), (Some("Capacity".to_owned()), Some(crate::layout::Sample::Dashed((st.paired_dash, st.paired_gap))))], "at {w} px each end label names its line and draws its stroke");
    }
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Party Popularity", Format::RecordedPercent(2));
    b.unit("Popularity");
    b.line("F", who("Fascist", 0)).reading(H1936, known(58));
    b.line("N", who("Non-Aligned", 1)).reading(H1936, known(42));
    let foot = crate::layout::foot(&b.build().unwrap().into_model(), &ChartState::default());
    assert!(foot.total.is_none(), "a stack of recorded percentages always sums to its whole, so its foot gives no Total: {foot:?}");
}

#[test]
fn a_flagged_line_names_its_country_and_measure_where_it_ends_when_the_frame_has_room_and_on_hover_when_it_does_not() {
    let kit = Kit::new();
    let flag = || Art::new(format!("{}K", widget_core::art::FLAG_PREFIX), "K");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Air Kills & Losses", Format::Integer);
    b.line("K~0", who("Korrland · Kills", 2).art(flag())).readings([(H1936, known(1)), (H1936 + 100, known(9))]);
    b.line("K~1", who("Korrland · Losses", 2).art(flag()).role(crate::Role::Comparison)).readings([(H1936, known(2)), (H1936 + 100, known(4))]);
    b.line("L", who("Lunmark", 3).art(Art::new(format!("{}L", widget_core::art::FLAG_PREFIX), "L"))).readings([(H1936, known(3)), (H1936 + 100, known(6))]);
    let m = b.build().unwrap().into_model();
    let wide = draw(&kit, &m, None, &ChartState::default(), 1600.0, 700.0);
    let named: Vec<(String, Option<String>)> = wide.layout.labels.iter().map(|e| (e.full_name.clone(), e.name.as_ref().map(glyphs))).collect();
    assert!(named.iter().all(|(full, said)| said.as_deref() == Some(full.as_str())), "a wide frame names every flagged line in full where it ends: {named:?}");
    let tile = draw(&kit, &m, None, &ChartState::default(), 400.0, 240.0);
    assert!(tile.layout.plot.width() > 400.0 * 0.6, "a tile keeps its plot and leaves the names to the hover");
    for e in &tile.layout.labels {
        let tip = TimeChart::tooltip(&m, &tile.layout, &ChartTarget::Label(e.key.clone()), None).expect("every end label has a hover");
        assert_eq!(tip.title, e.full_name, "hovering or focusing an end label names its country and measure in full");
    }
}

#[test]
fn a_series_read_only_at_isolated_hours_keeps_its_end_label_with_its_reading_not_recorded_and_an_ended_one_has_none() {
    let kit = Kit::new();
    let play = H1936 + 400;
    let unread = || Value::NotRecorded(reason("Stockpile not read this hour"));
    let mut b = TimeChartBuilder::lines(H1936, play, "Stockpile", Format::Integer);
    b.line("INF", who("Infantry Equipment", 0)).readings([(H1936, known(10)), (play, known(20))]);
    b.line("TRK", who("Trucks", 1)).readings([(H1936 + 100, known(300)), (H1936 + 101, unread()), (H1936 + 250, known(380)), (H1936 + 251, unread())]);
    b.line("FTR", who("Fighters", 2)).readings([(H1936 + 120, known(40)), (H1936 + 121, Value::NotApplicable(reason("No stock listed this hour")))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 900.0, 320.0);
    let trk = d.layout.labels.iter().find(|e| e.key.as_str() == "TRK").expect("a series read only at isolated hours still ends in its label");
    assert_eq!(glyphs(&trk.value), widget_core::missing::BLANK_VALUE, "its figure at the hour is not recorded, never its last reading passed off as current");
    assert!((trk.anchor.from - 380.0).abs() < 0.5, "the label sits at its last drawn mark: {}", trk.anchor.from);
    let tip = TimeChart::tooltip(&m, &d.layout, &ChartTarget::Label(trk.key.clone()), None).expect("its label has a hover");
    assert_eq!(tip.title, "Trucks", "the hover names the series");
    assert!(!d.layout.labels.iter().any(|e| e.key.as_str() == "FTR"), "a series with nothing listed at the hour has no end value, so it has no end label rather than one saying None");
    let mut crowded = TimeChartBuilder::lines(H1936, play, "Autonomy", Format::Integer);
    for i in 0..12 {
        crowded.line(&format!("GONE{i:02}"), who(&format!("Ended {i}"), 3)).readings([(H1936 + 10, known(50)), (H1936 + 11, Value::NotApplicable(reason("No longer a subject")))]);
    }
    crowded.line("LIVE", who("Live Subject", 4)).readings([(H1936, known(90)), (play, known(90))]);
    let crowded = crowded.build().unwrap().into_model();
    let small = draw(&kit, &crowded, None, &ChartState::default(), 500.0, 200.0);
    assert!(small.layout.labels.iter().any(|e| e.key.as_str() == "LIVE"), "when labels must give way, a series read at the hour keeps its label before ones with nothing to say: {:?}", small.layout.labels.iter().map(|e| e.key.as_str()).collect::<Vec<_>>());
    let page = draw(&kit, &crowded, None, &ChartState::default(), 1600.0, 800.0);
    let named: Vec<&str> = page.layout.legend.as_ref().map(|(_, entries, _)| entries.iter().filter_map(|e| e.id.as_deref()).collect()).unwrap_or_default();
    assert!(page.layout.label_more.is_none() && named.contains(&"GONE00") && named.contains(&"LIVE"), "on a page, lines that end before the chart's edge are named in a legend rather than folded into +N More: {named:?}");
}

#[test]
fn far_from_the_first_hour_every_hour_lands_on_its_pixel() {
    let kit = Kit::new();
    for end in [87_599, 438_000] {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + end, "V", Format::Integer);
        b.trailing_days(1);
        b.line("A", who("A", 0)).readings((end - 40..=end).map(|h| (H1936 + h, known(i64::from(h % 7)))));
        let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
        let l = &d.layout;
        assert_eq!(l.shift, 0);
        let per = f64::from(l.plot.width()) / f64::from(l.window.1 - l.window.0);
        let worst = presented(&d)
            .into_iter()
            .filter(|(r, s)| r.kind == kind::CAPSULE && in_data(s))
            .flat_map(|(r, s)| [r.a[0], r.a[2]].map(|x| f64::from(x * s.scale[0] + s.translate[0])))
            .filter(|px| *px >= f64::from(l.plot.x0) && *px <= f64::from(l.plot.x1))
            .map(|px| {
                let k = ((px - f64::from(l.plot.x0)) / per - f64::from(l.window.0.fract())).round();
                (px - (f64::from(l.plot.x0) + (k + f64::from(l.window.0.fract())) * per)).abs()
            })
            .fold(0.0f64, f64::max);
        assert!(worst < 0.01, "end {end}: an hour draws {worst} px from its place");
    }
}

#[test]
fn a_negative_end_label_figure_uses_the_text_role() {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 50, "V", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936 + 50, known(-4));
    let m = b.build().unwrap().into_model();
    for mode in [Mode::Dark, Mode::Light] {
        let kit = Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), ..Kit::new() };
        let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
        assert_eq!(d.layout.labels[0].value_ink, kit.cx().ink(kit.styles.time_chart.negative_value_ink), "{mode:?}");
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Edit {
    Step(i32, Vec<Option<G>>),
    Seam(Vec<Option<G>>),
    Late(Option<G>),
    GapBegin,
    GapEnd,
    Marker,
    Nothing,
    Replace(i64),
    AddLine,
    RemoveLine(usize),
    RenameLine(usize),
    Reorder(usize),
    Form(u8),
    Theme,
    Resize(f32, f32),
    Input,
    Branch(i32),
    Truncate(u8),
    DropMarker(usize),
    DropGap,
    Legend,
}

#[derive(Clone, Debug)]
pub(crate) enum PokeSpec {
    Move(f32, f32),
    Leave,
    Click(f32, f32),
    Key(u8),
    Wheel(f32, f32, bool),
    Drag(f32, f32, f32, f32),
    Press(f32, f32),
}

fn arb_edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        8 => (1i32..48, prop::collection::vec(prop::option::of(arb_g()), 4)).prop_map(|(h, v)| Edit::Step(h, v)),
        3 => prop::collection::vec(prop::option::of(arb_g()), 4).prop_map(Edit::Seam),
        4 => arb_late().prop_map(Edit::Late),
        1 => Just(Edit::GapBegin),
        1 => Just(Edit::GapEnd),
        1 => Just(Edit::Marker),
        3 => Just(Edit::Nothing),
        1 => (1i64..9).prop_map(Edit::Replace),
        1 => Just(Edit::AddLine),
        1 => (0usize..4).prop_map(Edit::RemoveLine),
        1 => (0usize..4).prop_map(Edit::RenameLine),
        1 => (1usize..4).prop_map(Edit::Reorder),
        1 => (0u8..3).prop_map(Edit::Form),
        1 => Just(Edit::Theme),
        1 => (0.6f32..1.4, 0.6f32..1.4).prop_map(|(w, h)| Edit::Resize(w, h)),
        2 => Just(Edit::Input),
        1 => (1i32..2000).prop_map(Edit::Branch),
        1 => (5u8..95).prop_map(Edit::Truncate),
        1 => (0usize..4).prop_map(Edit::DropMarker),
        1 => Just(Edit::DropGap),
        1 => Just(Edit::Legend),
    ]
}

fn arb_poke() -> impl Strategy<Value = PokeSpec> {
    prop_oneof![
        3 => (0.0f32..1.0, 0.0f32..1.0).prop_map(|(x, y)| PokeSpec::Move(x, y)),
        1 => Just(PokeSpec::Leave),
        2 => (0.0f32..1.0, 0.0f32..1.0).prop_map(|(x, y)| PokeSpec::Click(x, y)),
        2 => (0u8..8).prop_map(PokeSpec::Key),
        2 => (0.0f32..1.0, 0.0f32..1.0, any::<bool>()).prop_map(|(x, y, inward)| PokeSpec::Wheel(x, y, inward)),
        2 => (0.0f32..1.0, 0.0f32..1.0, 0.0f32..1.0, 0.0f32..1.0).prop_map(|(x, y, u, v)| PokeSpec::Drag(x, y, u, v)),
        1 => (0.0f32..1.0, 0.0f32..1.0).prop_map(|(x, y)| PokeSpec::Press(x, y)),
    ]
}

#[derive(Clone, Debug)]
pub(crate) struct Script {
    form: u8,
    step: bool,
    days: Option<u32>,
    keys: Vec<String>,
    born: usize,
    readings: Vec<(i32, String, Value)>,
    gaps: Vec<(i32, Option<i32>)>,
    markers: Vec<(String, i32)>,
    hour: i32,
    origin: i32,
    legend: Option<bool>,
    end_labels: bool,
}

impl Script {
    fn build(&self) -> TimeChartModel {
        let mut b = match self.form {
            0 => TimeChartBuilder::lines(self.origin, self.hour, "Value", Format::Integer),
            1 => TimeChartBuilder::stacked(self.origin, self.hour, "Value", Format::Integer),
            _ => TimeChartBuilder::share(self.origin, self.hour, "Value", Format::Integer),
        };
        if let Some(on) = self.legend {
            b.legend(on);
        }
        b.end_labels(self.end_labels);
        if self.step {
            b.step();
        }
        if let Some(d) = self.days {
            b.trailing_days(d);
        }
        for &(first, last) in &self.gaps {
            b.gap(first, last, crate::Darkness::Gap, "Game not running");
        }
        for (i, k) in self.keys.iter().enumerate() {
            b.line(k, who(&format!("Line {k}"), i as u8)).readings(self.readings.iter().filter(|r| &r.1 == k).map(|r| (r.0, r.2.clone())));
        }
        for (k, h) in &self.markers {
            b.marker(k, *h, "Event");
        }
        b.build().unwrap().into_model()
    }

    fn open(&self) -> bool {
        self.gaps.last().is_some_and(|g| g.1.is_none())
    }
}

fn arb_script() -> impl Strategy<Value = Script> {
    (0u8..3, any::<bool>(), prop::option::of(1u32..120), 1usize..4, 24i32..3000, prop::collection::vec((0i32..3000, 0usize..3, arb_g()), 0..30)).prop_map(|(form, step, days, lines, span, raw)| {
        let hour = H1936 + span;
        let keys: Vec<String> = (0..lines).map(|i| format!("L{i}")).collect();
        let mut readings: Vec<(i32, String, Value)> = raw.into_iter().filter(|(h, l, _)| *h <= span && *l < lines).map(|(h, l, g)| (H1936 + h, keys[l].clone(), g.value())).collect();
        readings.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        readings.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        Script { form, step, days, keys, born: lines, readings, gaps: Vec::new(), markers: Vec::new(), hour, origin: H1936, legend: None, end_labels: true }
    })
}

fn advance(script: &mut Script, model: &TimeChartModel, edit: &Edit, k: usize) -> TimeChartModel {
    match edit {
        Edit::Replace(nudge) => {
            if let Some(r) = script.readings.iter_mut().find(|r| matches!(r.2, Value::Known(_))) {
                let v = r.2.measured().map_or(0, |f| f.approx_f64() as i64);
                r.2 = known(v + nudge);
                return script.build();
            }
            return model.clone();
        }
        Edit::AddLine => {
            script.keys.push(format!("L{}", script.born));
            script.born += 1;
            return script.build();
        }
        Edit::RemoveLine(i) if script.keys.len() > 1 => {
            let i = i % script.keys.len();
            script.keys.remove(i);
            return script.build();
        }
        Edit::RenameLine(i) => {
            let i = i % script.keys.len();
            let new = format!("L{}", script.born);
            script.born += 1;
            for r in &mut script.readings {
                if r.1 == script.keys[i] {
                    r.1.clone_from(&new);
                }
            }
            script.keys[i] = new;
            return script.build();
        }
        Edit::Reorder(by) => {
            let n = script.keys.len();
            script.keys.rotate_left(by % n);
            return script.build();
        }
        Edit::Form(f) => {
            script.form = *f;
            return script.build();
        }
        Edit::Branch(by) => {
            let delta = script.hour - script.origin + by;
            script.origin += delta;
            script.hour += delta;
            for r in &mut script.readings {
                r.0 += delta;
            }
            for g in &mut script.gaps {
                *g = (g.0 + delta, g.1.map(|l| l + delta));
            }
            for m in &mut script.markers {
                m.1 += delta;
            }
            return script.build();
        }
        Edit::Truncate(percent) => {
            let span = (i64::from(script.hour - script.origin) * i64::from(*percent) / 100).max(24);
            let end = script.origin + i32::try_from(span).unwrap_or(i32::MAX);
            if end >= script.hour {
                return model.clone();
            }
            script.hour = end;
            script.readings.retain(|r| r.0 <= end);
            script.markers.retain(|m| m.1 <= end);
            script.gaps.retain(|g| g.0 <= end);
            for g in &mut script.gaps {
                g.1 = g.1.filter(|l| *l <= end);
            }
            return script.build();
        }
        Edit::DropMarker(i) if !script.markers.is_empty() => {
            let i = i % script.markers.len();
            script.markers.remove(i);
            return script.build();
        }
        Edit::DropGap if !script.gaps.is_empty() => {
            script.gaps.pop();
            return script.build();
        }
        Edit::Legend => {
            script.legend = Some(!script.legend.unwrap_or(script.form != 0));
            return script.build();
        }
        _ => {}
    }
    let to = script.hour + match edit {
        Edit::Step(h, _) => *h,
        Edit::Seam(_) => (script.hour - script.origin) / 1024 * 1024 + 1024 - (script.hour - script.origin),
        Edit::Late(_) => 1,
        Edit::GapBegin | Edit::GapEnd | Edit::Marker => 1,
        _ => 0,
    };
    if to == script.hour {
        return model.clone();
    }
    let mut st = model.step(to).unwrap();
    match edit {
        Edit::GapBegin if !script.open() => {
            st.gap_begins(to, crate::Darkness::Gap, "Game not running");
            script.gaps.push((to, None));
        }
        Edit::GapEnd if script.open() => {
            st.gap_ends(to - 1);
            if let Some(g) = script.gaps.last_mut() {
                g.1 = Some(to - 1);
            }
        }
        Edit::Marker => {
            let key = format!("m{k}");
            st.marker(&key, to, "Event");
            script.markers.push((key, to));
        }
        _ => {}
    }
    let values = match edit {
        Edit::Step(_, v) | Edit::Seam(v) => v.clone(),
        Edit::Late(g) => vec![g.clone(); script.keys.len()],
        _ => Vec::new(),
    };
    if !script.open() {
        for (key, v) in script.keys.iter().zip(&values) {
            if let Some(g) = v {
                st.reading_at(key, to, &g.value());
                script.readings.push((to, key.clone(), g.value()));
            }
        }
    }
    script.hour = to;
    let mut next = widget_core::model::Valid::new(model.clone()).unwrap();
    next.apply(&st.finish().unwrap()).unwrap();
    next.into_model()
}

fn poke_of(p: &PokeSpec, size: (f32, f32)) -> Vec<widget_core::testing::Poke> {
    use widget_core::testing::Poke;
    let at = |x: f32, y: f32| Point::new(size.0 * x, size.1 * y);
    let navs = [Nav::Left, Nav::Right, Nav::Up, Nav::Down, Nav::Home, Nav::End, Nav::Activate, Nav::Escape];
    match *p {
        PokeSpec::Move(x, y) => vec![Poke::Move(at(x, y))],
        PokeSpec::Leave => vec![Poke::Leave],
        PokeSpec::Click(x, y) => vec![Poke::Click(at(x, y))],
        PokeSpec::Key(n) => vec![Poke::Key(navs[usize::from(n) % navs.len()])],
        PokeSpec::Wheel(x, y, inward) => vec![Poke::WheelAt(at(x, y), Point::new(0.0, if inward { -1.0 } else { 1.0 }))],
        PokeSpec::Drag(x, y, u, v) => vec![Poke::Press(at(x, y)), Poke::Move(at(u, v)), Poke::Release(at(u, v))],
        PokeSpec::Press(x, y) => vec![Poke::Move(at(x, y)), Poke::Press(at(x, y))],
    }
}

fn chart_targets(l: &ChartLayout) -> Vec<Rect> {
    let mut out = vec![l.plot];
    if let Some((_, _, hits)) = &l.legend {
        out.extend(hits.iter().map(|(_, r)| *r));
    }
    out.extend(l.gaps.iter().map(|g| Rect::new(l.to_px(g.x0), l.plot.y0, l.to_px(g.x1), l.plot.y1)));
    out.extend(l.markers.iter().map(|m| {
        let x = l.to_px(m.at);
        let half = f32::midpoint(m.hit.width(), 0.0);
        Rect::new(x - half, l.marker_lane.y0, x + half, l.marker_lane.y1)
    }));
    out.extend(l.labels.iter().map(|e| Rect::new(l.label_x, l.label_lane.0, l.label_x + e.width, l.label_lane.1)));
    out
}

fn summary(l: &ChartLayout) -> String {
    static ONE: std::sync::OnceLock<scene_marks::Stamp> = std::sync::OnceLock::new();
    let one = *ONE.get_or_init(scene_marks::Stamp::fresh);
    let mut l = l.clone();
    l.stamps = crate::layout::Stamps { chunks: l.stamps.chunks.iter().map(|c| (c.0, c.1, one, c.3)).collect(), head: one, dots: one, ticks: one, time: one, tlabels: one, markers: one, legend: one, hover: one, unread: one, playhead: one, overlays: one };
    for line in &mut l.lines {
        line.stamp = one;
    }
    for e in &mut l.labels {
        e.stamp = one;
        e.who = one;
    }
    if let Some(r) = &mut l.readout {
        r.stamp = one;
    }
    if let Some(more) = &mut l.label_more {
        more.stamp = one;
    }
    format!("{l:?}")
}

pub(crate) fn script_steps(script: Script, edits: &[(Edit, Vec<PokeSpec>)], with_next: bool, (w, h): (f32, f32)) -> Vec<widget_core::testing::Step<TimeChartModel>> {
    let mut script = script;
    let mut models = vec![script.build()];
    let mut sizes = vec![(w, h)];
    let mut revisions = vec![1u64];
    for (k, (e, _)) in edits.iter().enumerate() {
        models.push(advance(&mut script, models.last().unwrap(), e, k));
        let (mut size, mut revision) = (*sizes.last().unwrap(), *revisions.last().unwrap());
        match e {
            Edit::Theme => revision += 1,
            Edit::Resize(a, b) => size = ((size.0 * a).clamp(200.0, 900.0), (size.1 * b).clamp(140.0, 520.0)),
            _ => {}
        }
        sizes.push(size);
        revisions.push(revision);
    }
    (0..models.len())
        .map(|k| {
            let edit = k.checked_sub(1).map(|i| &edits[i]);
            let pokes = match edit {
                Some((Edit::Nothing, _)) | None => Vec::new(),
                Some((_, p)) => p.iter().flat_map(|p| poke_of(p, sizes[k])).collect(),
            };
            let model = match edit {
                Some((Edit::Theme | Edit::Resize(..), _)) => None,
                _ => Some((widget_core::model::Valid::new(models[k].clone()).unwrap(), if with_next { models.get(k + 1).cloned().map(|n| widget_core::model::Valid::new(n).unwrap()) } else { None })),
            };
            widget_core::testing::Step { model, revision: revisions[k], size: sizes[k], pokes }
        })
        .collect()
}

pub(crate) fn shared_refused_set() -> &'static [widget_core::testing::Refused<TimeChartModel>] {
    static REFUSED: std::sync::OnceLock<Vec<widget_core::testing::Refused<TimeChartModel>>> = std::sync::OnceLock::new();
    REFUSED.get_or_init(refused_set)
}

pub(crate) fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(default)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(48), ..ProptestConfig::default() })]

    #[test]
    fn kept_history_and_groups_draw_the_same_scene_as_a_full_rebuild(script in arb_script(), edits in arb_edits(), with_next in any::<bool>(), w in 200.0f32..900.0, h in 140.0f32..520.0, seed in any::<u64>()) {
        let result = kept_case(script, &edits, with_next, (w, h), seed);
        prop_assert!(result.is_ok(), "{:?}", result);
    }
}

fn kept_case(script: Script, edits: &[(Edit, Vec<PokeSpec>)], with_next: bool, size: (f32, f32), seed: u64) -> Result<Vec<widget_core::testing::Report>, String> {
    let kit = Kit::shared();
    let steps = script_steps(script, edits, with_next, size);
    let check = widget_core::testing::KeptKit::<TimeChart> {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Value".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 0.5, 1.0],
        layout: &summary,
        targets: &chart_targets,
        acted: &widget_core::testing::acts_through_intents,
        refused: shared_refused_set(),
        seed,
    };
    widget_core::testing::kept_matches_full(&check, &steps)
}

#[test]
fn a_seam_an_hour_and_a_second_seam_keep_the_scene_a_full_rebuild_draws() {
    let script = Script { form: 0, step: false, days: None, keys: vec!["L0".into()], born: 1, readings: vec![(H1936, "L0".into(), Value::Zero)], gaps: Vec::new(), markers: Vec::new(), hour: H1936 + 2048, origin: H1936, legend: None, end_labels: true };
    let edits = [(Edit::Seam(vec![None; 4]), Vec::new()), (Edit::GapEnd, Vec::new()), (Edit::Seam(vec![None; 4]), Vec::new())];
    kept_case(script, &edits, false, (200.0, 140.0), 486_032_457_058_417).unwrap();
}

#[test]
fn a_kept_panel_comes_to_rest_in_one_settle() {
    let keys = |n: usize| (0..n).map(|i| format!("L{i}")).collect::<Vec<_>>();
    let script = Script { form: 0, step: false, days: None, keys: keys(3), born: 3, readings: vec![(H1936, "L1".into(), Value::Zero)], gaps: Vec::new(), markers: Vec::new(), hour: H1936 + 34, origin: H1936, legend: None, end_labels: true };
    let edits = [(Edit::Seam(vec![Some(G::V(2454)), None, Some(G::V(1103)), None]), Vec::new()), (Edit::Late(None), Vec::new()), (Edit::Theme, Vec::new()), (Edit::Step(1, vec![Some(G::Missing), Some(G::Missing), None, None]), Vec::new())];
    let result = kept_case(script, &edits, false, (272.075_62, 140.0), 5_768_927_001_944_334_570);
    assert!(result.is_ok(), "a rest after a theme change asks for no further rebuild: {result:?}");
    let script = Script { form: 0, step: false, days: None, keys: keys(2), born: 2, readings: Vec::new(), gaps: Vec::new(), markers: Vec::new(), hour: H1936 + 24, origin: H1936, legend: None, end_labels: true };
    let none = || Edit::Step(1, vec![None; 4]);
    let edits = [
        (Edit::Seam(vec![None; 4]), Vec::new()),
        (Edit::Late(Some(G::V(-2))), Vec::new()),
        (none(), Vec::new()),
        (none(), Vec::new()),
        (Edit::Input, Vec::new()),
        (Edit::Legend, Vec::new()),
        (none(), vec![PokeSpec::Move(0.642_821, 0.657_948_6)]),
        (Edit::DropMarker(0), Vec::new()),
        (Edit::Nothing, Vec::new()),
        (Edit::Seam(vec![Some(G::Missing), None, None, None]), Vec::new()),
    ];
    let result = kept_case(script, &edits, false, (200.0, 159.000_34), 716_475_317_841_979_413);
    assert!(result.is_ok(), "after a resize, one settle brings the end labels to rest: {result:?}");
    let script = Script { form: 1, step: false, days: None, keys: keys(1), born: 1, readings: vec![(H1936 + 1, "L0".into(), known(1))], gaps: Vec::new(), markers: Vec::new(), hour: H1936 + 194, origin: H1936, legend: None, end_labels: true };
    let edits = [
        (Edit::Seam(vec![None; 4]), Vec::new()),
        (Edit::Late(Some(G::V(-2))), Vec::new()),
        (none(), Vec::new()),
        (none(), Vec::new()),
        (none(), Vec::new()),
        (Edit::Branch(1), vec![PokeSpec::Wheel(0.336_707_4, 0.674_269_3, true)]),
    ];
    let result = kept_case(script, &edits, false, (200.0, 163.709_5), 12_659_325_949_972_192_518);
    assert!(result.is_ok(), "a branch that moves the zoom window settles once, though the window it lands on leaves room only for a readout: {result:?}");
}

#[test]
fn an_unchanged_panel_step_keeps_every_group_and_a_step_keeps_sealed_history() {
    let kit = Kit::new();
    let cx = kit.cx();
    let subject = widget_core::body::Subject { subject: "armies".into(), things: "divisions".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "Divisions".into(), ..widget_core::FrameContent::default() };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, (720.0, 420.0));
    panel.set_body(widget_core::Body::Picture);
    let a = chart(6, H1936, H1936 + 24 * 400, 1, None);
    let mut b = a.clone();
    b.change(&step_to(&a, a.hour() + 1, 1)).unwrap();
    panel.set_model(widget_core::model::Valid::new(a.clone()).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let _ = panel.patch();
    panel.set_model(widget_core::model::Valid::new(a).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let r = panel.scene().last_reconcile();
    assert_eq!((r.groups_kept, r.records_built), (r.groups, 0), "{r:?}");
    let _ = panel.patch();
    let stamps = |p: &widget_core::Panel<TimeChart>| p.layout().unwrap().stamps.chunks.iter().map(|c| c.2).collect::<Vec<_>>();
    let before = stamps(&panel);
    panel.set_model(widget_core::model::Valid::new(b).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let after = stamps(&panel);
    let kept = after.iter().filter(|s| before.contains(s)).count();
    assert!(after.len() > 4 && kept + 2 >= after.len(), "an hourly step keeps every sealed chunk: {kept} of {}", after.len());
    let _ = panel.patch();
    let mut other = chart(6, H1936 + 1, H1936 + 24 * 400 + 1, 1, None);
    other.spec = panel.model().unwrap().spec.clone();
    panel.set_model(widget_core::model::Valid::new(other).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    assert!(stamps(&panel).iter().all(|s| !after.contains(s)), "a replaced history keeps no history chunk");
}


#[test]
fn a_step_that_takes_the_axis_below_zero_redraws_its_unchanged_ticks() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "F", Format::Integer);
    b.end_labels(false);
    b.line("A", who("A", 0)).readings([(H1936, known(100)), (H1936 + 50, known(5))]);
    let above = b.build().unwrap();
    let mut below = above.clone();
    let mut st = above.step(H1936 + 101).unwrap();
    st.reading_at("A", H1936 + 101, &known(-1));
    below.apply(&st.finish().unwrap()).unwrap();
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "F".into(), ..widget_core::FrameContent::default() };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, (700.0, 300.0));
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(above, None);
    panel.rebuild(&cx, Fades::NONE);
    let _ = panel.patch();
    let (ticks, stamp) = (y_ticks(panel.layout().unwrap()), panel.layout().unwrap().stamps.ticks);
    panel.set_model(below, None);
    panel.rebuild(&cx, Fades::NONE);
    let l = panel.layout().unwrap();
    assert!(y_ticks(l) == ticks && l.axis.lo < 0.0, "the step keeps every tick and takes the axis below zero: {:?} from {}", y_ticks(l), l.axis.lo);
    assert_ne!(l.stamps.ticks, stamp, "the zero rule is drawn as the axis once the axis crosses zero, so the ticks are drawn again");
}

#[test]
fn a_kept_chunk_redraws_when_the_column_it_joins_across_its_seam_changes() {
    let kit = Kit::new();
    let cx = kit.cx();
    let size = (700.0, 300.0);
    let base = |hour: i32| Script { form: 1, step: false, days: None, keys: vec!["L0".into(), "L1".into()], born: 2, readings: vec![(H1936, "L0".into(), known(100)), (H1936, "L1".into(), known(50)), (H1936 + 100, "L0".into(), known(-200)), (H1936 + 101, "L0".into(), known(100))], gaps: Vec::new(), markers: Vec::new(), hour, origin: H1936, legend: None, end_labels: false };
    let laid = |hour: i32| TimeChart::layout(&base(hour).build(), None, &ChartState::default(), Rect::new(0.0, 0.0, size.0, size.1), &cx);
    let probe = laid(H1936 + 2000);
    let span = i32::try_from(probe.chunk << probe.shift).unwrap();
    let seam = (2000 / span + 1) * span;
    assert!(probe.shift >= 1 && [seam - 1, seam + span / 2].iter().all(|&h| laid(H1936 + h).shift == probe.shift), "the steps stay on one bucket size of at least two hours");
    let v = |a: i64| vec![Some(G::V(a)), Some(G::V(50))];
    let edits = vec![(Edit::Step(1, v(100)), Vec::new()), (Edit::Step(1, v(-100)), Vec::new()), (Edit::Nothing, Vec::new()), (Edit::Step(span / 2, v(-100)), Vec::new())];
    let steps = script_steps(base(H1936 + seam - 1), &edits, false, size);
    let check = widget_core::testing::KeptKit::<TimeChart> {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Value".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 1.0],
        layout: &summary,
        targets: &chart_targets,
        acted: &widget_core::testing::acts_through_intents,
        refused: &refused_set(),
        seed: 1,
    };
    let reports = widget_core::testing::kept_matches_full(&check, &steps);
    assert!(reports.is_ok(), "a series turning negative in the first bucket after a sealed chunk redraws that chunk's last column: {reports:?}");
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(widget_core::FrameContent::default(), subject, size);
    panel.set_body(widget_core::Body::Picture);
    let mut seen: Vec<(Vec<(u64, scene_marks::Stamp)>, usize)> = Vec::new();
    for step in &steps {
        let (m, _) = step.model.clone().unwrap();
        panel.set_model(m, None);
        panel.rebuild(&cx, Fades::NONE);
        let _ = panel.patch();
        seen.push((panel.layout().unwrap().stamps.chunks.iter().map(|c| (c.0, c.2)).collect(), panel.scene().last_reconcile().records_built));
    }
    let changed = |a: usize, b: usize| seen[b].0.iter().filter(|x| !seen[a].0.contains(x)).map(|x| x.0).collect::<Vec<_>>();
    let c = u64::try_from(seam).unwrap() / (probe.chunk << probe.shift);
    assert_eq!(changed(1, 2), vec![c - 1, c], "the flip rebuilds the chunk before the seam and the head chunk, nothing else");
    assert_eq!(seen[3].1, 0, "an unchanged step builds nothing");
    assert_eq!(changed(3, 4), vec![c], "a step far from a seam rebuilds only its own chunk");
}

#[test]
fn interaction_targets_name_lines_and_gaps_by_key_across_a_reorder() {
    let kit = Kit::new();
    let build = |order: &[&str], gaps: &[(i32, &str)]| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
        for &(first, reason) in gaps {
            b.gap(H1936 + first, Some(H1936 + first + 2), crate::Darkness::Gap, reason);
        }
        for (i, k) in order.iter().enumerate() {
            b.line(k, who(&format!("Line {k}"), i as u8)).readings([(H1936, known(10 + i as i64)), (H1936 + 90, known(20 + i as i64))]);
        }
        b.build().unwrap().into_model()
    };
    let before = build(&["A", "B", "C"], &[(40, "Game not running")]);
    let gap = before.gap_spans()[0].key.clone();
    let state = ChartState { focus: Some(RowKey::from("B")), line: Some(RowKey::from("B")), cursor: Some(H1936 + 95), over: Some(ChartTarget::Gap(gap)), ..ChartState::default() };
    let after = build(&["C", "B"], &[(20, "Country unread"), (40, "Game not running")]);
    let d = draw(&kit, &after, None, &state, 600.0, 240.0);
    let l = &d.layout;
    assert!(l.line(&RowKey::from("B")).unwrap().opacity == 1.0 && l.line(&RowKey::from("C")).unwrap().opacity < 1.0, "focus still names B");
    assert_eq!(l.hover.as_ref().and_then(|h| h.nearest.clone()), Some(RowKey::from("B")), "the selected line is still B");
    let hovering = state;
    let tip = TimeChart::tooltip(&after, l, &TimeChart::pointed(&after, &hovering, l).unwrap(), None).unwrap();
    assert_eq!(tip.title, format!("{} \u{b7} {}", widget_core::body::STATE_NOT_RECORDED, widget_core::date::format_date_range(H1936 + 40, H1936 + 42)), "a hovered gap still names the same gap by its dates: {tip:?}");
}

#[test]
fn the_hovered_hour_is_the_hour_the_screen_shows_under_the_pointer_during_a_glide() {
    let kit = Kit::new();
    let cx = kit.cx();
    let a = chart(2, H1936, H1936 + 24 * 60, 1, Some(14));
    let mut b = a.clone();
    b.change(&step_to(&a, a.hour() + 72, 1)).unwrap();
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "D".into(), ..widget_core::FrameContent::default() };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, (720.0, 420.0));
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(widget_core::model::Valid::new(a).unwrap(), Some(widget_core::model::Valid::new(b).unwrap()));
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(1.0));
    let l = panel.layout().unwrap().clone();
    let shown = l.origin + l.window_next.0 as i32 + 100;
    let x = l.plot.x0 + 100.0 * l.plot.width() / (l.window_next.1 - l.window_next.0);
    let _ = panel.pointer_move(&cx, Point::new(x, l.plot.centre().y));
    assert_eq!(panel.state().hover, Some(shown), "at fraction 1 the screen shows the next window");
}

#[test]
fn an_hour_tooltip_points_at_the_column_the_screen_shows_during_a_glide() {
    let kit = Kit::new();
    let cx = kit.cx();
    let a = chart(2, H1936, H1936 + 24 * 60, 1, Some(14));
    let mut b = a.clone();
    b.change(&step_to(&a, a.hour() + 72, 1)).unwrap();
    let mut panel = chart_panel((720.0, 420.0));
    panel.set_model(widget_core::model::Valid::new(a).unwrap(), Some(widget_core::model::Valid::new(b).unwrap()));
    panel.rebuild(&cx, Fades::NONE);
    let l = panel.layout().unwrap().clone();
    for f in [0.0, 0.5, 1.0] {
        panel.pose(&cx, &Clock::still(f));
        let _ = panel.pointer_move(&cx, Point::new(l.plot.x0 + 0.4 * l.plot.width(), l.plot.centre().y));
        let hour = panel.state().hover.expect("an hour under the pointer");
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(f));
        let at = (hour - l.origin) as f32;
        let (w0, w1) = (l.window.0 + (l.window_next.0 - l.window.0) * f, l.window.1 + (l.window_next.1 - l.window.1) * f);
        let drawn = l.plot.x0 + (at - w0) * l.plot.width() / (w1 - w0);
        let anchor = panel.tooltip().expect("the hovered hour's tooltip").anchor;
        assert!((anchor.x0 - drawn).abs() < 0.05, "at {f} the hour {hour} is drawn at x {drawn} and its tooltip points at {}", anchor.x0);
        assert_eq!((anchor.y0, anchor.y1), (l.plot.y0, l.plot.y1));
    }
}

#[test]
fn a_resting_pointer_s_tooltip_names_the_hour_drawn_under_it_as_the_chart_glides() {
    let kit = Kit::new();
    let cx = kit.cx();
    let a = chart(2, H1936, H1936 + 24 * 60, 1, Some(14));
    let mut b = a.clone();
    b.change(&step_to(&a, a.hour() + 72, 1)).unwrap();
    let mut panel = chart_panel((720.0, 420.0));
    panel.set_model(widget_core::model::Valid::new(a).unwrap(), Some(widget_core::model::Valid::new(b).unwrap()));
    panel.rebuild(&cx, Fades::NONE);
    let l = panel.layout().unwrap().clone();
    let x = l.plot.x0 + 0.4 * l.plot.width();
    panel.pose(&cx, &Clock::still(0.0));
    let _ = panel.pointer_move(&cx, Point::new(x, l.plot.centre().y));
    panel.rebuild(&cx, Fades::NONE);
    for f in [0.0, 0.3, 0.5, 1.0] {
        panel.pose(&cx, &Clock::still(f));
        let (w0, w1) = (l.window.0 + (l.window_next.0 - l.window.0) * f, l.window.1 + (l.window_next.1 - l.window.1) * f);
        let under = w0 + (x - l.plot.x0) * (w1 - w0) / l.plot.width();
        let hour = l.origin + under.round() as i32;
        let drawn = l.plot.x0 + (under.round() - w0) * l.plot.width() / (w1 - w0);
        let tip = panel.tooltip().expect("the hour under the resting pointer");
        assert_eq!(tip.hour, Some(hour), "at {f} the pointer rests over the hour {hour}");
        assert!((tip.anchor.x0 - drawn).abs() < 0.05, "at {f} the hour {hour} is drawn at {drawn} and its tooltip points at {}", tip.anchor.x0);
    }
}

#[test]
fn a_linear_stacked_band_slopes_at_both_edges() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 40, "Factories", Format::Integer);
    b.line("A", who("A", 0)).readings((0..=40).map(|h| (H1936 + h, known(10 + i64::from(h)))));
    b.line("B", who("B", 1)).readings((0..=40).map(|h| (H1936 + h, known(5 + i64::from(h % 3)))));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 700.0, 300.0);
    let l = &d.layout;
    let fill = l.lines[1].colour.with_alpha(kit.styles.time_chart.stack_fill_opacity * l.lines[1].opacity);
    let edges: Vec<[f32; 4]> = presented(&d).into_iter().filter(|(r, s)| r.kind == kind::BAND && in_data(s) && r.color == fill.0).map(|(r, _)| r.a).collect();
    assert!(edges.iter().any(|e| e[0] != e[2] && e[1] != e[3]), "B's band slopes between bucket centres, and its bottom (A's top) slopes with it: {edges:?}");
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 3000, "Factories", Format::Integer);
    b.line("A", who("A", 0)).readings((0..=3000).map(|h| (H1936 + h, known(10 + i64::from(h % 7)))));
    b.line("B", who("B", 1)).readings((0..=3000).map(|h| (H1936 + h, known(5 + i64::from(h % 3)))));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 700.0, 300.0);
    let l = &d.layout;
    assert!(l.stamps.chunks.len() > 1, "the history spans chunks: {:?}", l.stamps.chunks.len());
    let mut spans: Vec<(f64, f64)> = presented(&d).into_iter().filter(|(r, s)| r.kind == kind::BAND && in_data(s) && r.color == fill.0).map(|(r, s)| (local_hour(l, &s, r.b[0]), local_hour(l, &s, r.b[1]))).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let holes: Vec<(f64, f64)> = spans.windows(2).filter(|w| (w[1].0 - w[0].1).abs() > 1e-2).map(|w| (w[0].1, w[1].0)).collect();
    assert!(holes.is_empty(), "B's bands meet across every bucket and chunk boundary: {holes:?}");
}

fn relaid(kit: &Kit, before: &TimeChartModel, after: &TimeChartModel, state: &ChartState, w: f32, h: f32) -> ChartLayout {
    let cx = kit.cx();
    let body = Rect::new(0.0, 0.0, w, h);
    let first = TimeChart::layout(before, None, state, body, &cx);
    TimeChart::relayout(after, None, state, body, &cx, widget_core::Previous { model: before, next: None, state, body, layout: first })
}

#[test]
fn a_reason_changed_in_place_is_still_said_as_data_missing_and_never_by_its_words() {
    let kit = Kit::new();
    let with = |why: &str| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 20, "V", Format::Integer);
        b.line("A", who("A", 0)).readings([(H1936, known(3)), (H1936 + 10, Value::NotRecorded(reason(why)))]);
        b.build().unwrap().into_model()
    };
    let l = relaid(&kit, &with("old reason"), &with("new reason"), &ChartState::default(), 600.0, 240.0);
    let said = &l.lines[0].spoken.spoken;
    assert!(said.contains(widget_core::missing::BLANK_VALUE) && !said.contains("new reason") && !said.contains("old reason"), "{:?}", l.lines[0].spoken);
}

#[test]
fn a_step_across_a_declared_gap_breaks_every_line_that_exists_like_a_bulk_build() {
    let base = |hour: i32| {
        let mut b = TimeChartBuilder::lines(H1936, hour, "V", Format::Integer);
        b.gap(H1936 + 12, Some(H1936 + 13), crate::Darkness::Gap, "Game not running");
        b.line("A", who("A", 0)).reading(H1936, known(5));
        b.build().unwrap().into_model()
    };
    let at10 = base(H1936 + 10);
    let mut stepped = at10.clone();
    stepped.change(&at10.step(H1936 + 14).unwrap().finish().unwrap()).unwrap();
    assert!(matches!(stepped.answer(&RowKey::from("A"), H1936 + 12), Some(crate::Answer::Dark { .. })), "the gap breaks A when the step crosses it");
    assert_eq!(stepped, base(H1936 + 14), "a step across a declared gap equals building at the later hour");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(5));
    let m = b.build().unwrap().into_model();
    let mut st = m.step(H1936 + 14).unwrap();
    st.reading_at("B", H1936 + 11, &known(1));
    st.gap_begins(H1936 + 12, crate::Darkness::Gap, "Game not running");
    let mut n = m.clone();
    n.change(&st.finish().unwrap()).unwrap();
    assert!(matches!(n.answer(&RowKey::from("B"), H1936 + 12), Some(crate::Answer::Dark { .. })), "a line born earlier in the same step is broken too");
}

#[test]
fn a_gap_that_ends_before_it_starts_is_refused_on_both_paths() {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 20, "V", Format::Integer);
    b.gap(H1936 + 10, Some(H1936 + 9), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).reading(H1936, known(5));
    assert!(matches!(b.build(), Err(crate::BuildError::GapEndsBeforeStart { .. })));
    let m = chart(1, H1936, H1936 + 10, 1, None);
    let mut st = m.step(H1936 + 14).unwrap();
    st.gap_begins(H1936 + 12, crate::Darkness::Gap, "Game not running").gap_ends(H1936 + 11);
    assert!(matches!(st.finish(), Err(crate::BuildError::GapEndsBeforeStart { .. })));
}

pub(crate) fn refused_models() -> Vec<(&'static str, Option<&'static str>, TimeChartModel)> {
    let good = gappy();
    let mut gaps = good.clone();
    gaps.gaps = widget_core::model::Log::new(Vec::new());
    gaps.gaps.append(RowKey::from("g"), Vec::new()).unwrap();
    let mut markers = good.clone();
    markers.markers = widget_core::model::Log::new(Vec::new());
    markers.markers.append(RowKey::from("m"), Vec::new()).unwrap();
    let mut looks = good.clone();
    let cols: Vec<widget_core::model::Column> = ["paint", "name", "art", "role"].into_iter().map(|k| widget_core::model::Column::new(k, k)).collect();
    looks.looks = widget_core::model::Table::new(cols);
    for r in good.looks.rows() {
        looks.looks.push(r.key.clone(), vec![r.cells[1].clone(), r.cells[0].clone(), r.cells[2].clone(), r.cells[3].clone()]).unwrap();
    }
    let gap = |first: i32, last: i32| vec![widget_core::model::Cell::Int(i64::from(first)), widget_core::model::Cell::Int(i64::from(last)), crate::Darkness::Gap.cell(), widget_core::model::Cell::Text(widget_core::TextValue::Known(widget_core::Text::new("Game not running").unwrap()))];
    let mut inside = good.clone();
    inside.gaps.append(RowKey::from("g"), gap(H1936 + 60, H1936 + 61)).unwrap();
    let mut backwards = good;
    backwards.gaps.append(RowKey::from("g"), gap(H1936 + 90, H1936 + 80)).unwrap();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "Stability", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(0)), (H1936 + 5, known(2))]);
    let mut share = b.build().unwrap().into_model();
    share.spec.0.format = Format::Share;
    vec![
        ("a gap log without its columns", None, gaps),
        ("a marker log without its columns", None, markers),
        ("look columns in another order", None, looks),
        ("a reading inside a gap", Some("A"), inside),
        ("a gap that ends before it starts", None, backwards),
        ("a share format over a reading of two", Some("A"), share),
    ]
}

fn reading_of(units: i64) -> widget_core::model::Reading {
    widget_core::model::Reading::Value { units: i128::from(units), scale: 0, bound: None, reason: 0 }
}

pub(crate) fn refused_deltas() -> Vec<(&'static str, &'static str, &'static str, TimeChartModel, TimeChartDelta)> {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.gap(H1936 + 90, None, crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 50, known(12))]);
    let open = b.build().unwrap().into_model();
    let mut inside = TimeChartDelta::default();
    inside.series.hour = Some(H1936 + 101);
    inside.facts.hour = inside.series.hour;
    inside.series.appended = vec![(RowKey::from("A"), vec![(H1936 + 101, reading_of(5))])];

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 50, known(12))]);
    let plain = b.build().unwrap().into_model();
    let mut over = TimeChartDelta::default();
    let reason = widget_core::model::Cell::Text(widget_core::TextValue::Known(widget_core::Text::new("Game not running").unwrap()));
    over.gaps.appended = vec![widget_core::model::Row { key: RowKey::from("gap:late"), cells: vec![widget_core::model::Cell::Int(i64::from(H1936 + 50)), widget_core::model::Cell::Int(i64::from(H1936 + 55)), crate::Darkness::Gap.cell(), reason].into()}];

    let mut share = TimeChartDelta::default();
    let mut spec = plain.spec().clone();
    spec.format = Format::Share;
    share.spec = Some(spec);

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Share);
    b.line("A", who("A", 0)).readings([(H1936, Value::known(Fixed::new(5, 1).unwrap()))]);
    let shares = b.build().unwrap().into_model();
    let mut two = TimeChartDelta::default();
    two.series.hour = Some(H1936 + 101);
    two.facts.hour = two.series.hour;
    two.series.appended = vec![(RowKey::from("A"), vec![(H1936 + 101, reading_of(2))])];
    vec![
        ("a reading inside an open gap", "A", "inside a recording gap", open, inside),
        ("a gap over a recorded reading", "A", "inside a recording gap", plain.clone(), over),
        ("a share format over a reading of twelve", "A", "a share cannot show", plain, share),
        ("a share reading of two", "A", "a share cannot show", shares, two),
    ]
}

pub(crate) fn refused_set() -> Vec<widget_core::testing::Refused<TimeChartModel>> {
    let names = |row: &'static str, rule: &'static str| widget_core::testing::Names { row: Some(row), column: None, rule };
    let bytes = refused_models().into_iter().filter_map(|(_, row, m)| {
        let rule = m.check().err()?.rule;
        Some(widget_core::testing::Refused::Bytes { bytes: m.to_bytes(), names: widget_core::testing::Names { row, column: None, rule: Box::leak(rule.into_boxed_str()) } })
    });
    let deltas = refused_deltas().into_iter().map(|(_, row, rule, from, delta)| widget_core::testing::Refused::Delta { from: widget_core::model::Valid::new(from).unwrap(), delta, names: names(row, rule) });
    bytes.chain(deltas).collect()
}

#[test]
fn a_delta_that_would_break_the_chart_is_refused_by_name_and_changes_nothing() {
    for (what, row, rule, from, delta) in refused_deltas() {
        let mut m = widget_core::model::Valid::new(from.clone()).unwrap();
        let refused = m.apply(&delta);
        let Err(widget_core::model::DeltaError::Refused(r)) = refused else { panic!("{what}: {refused:?}") };
        assert!(r.row.as_ref().map(RowKey::as_str) == Some(row) && r.rule.contains(rule), "{what}: {r:?}");
        assert_eq!(*m, from, "{what}: the model is unchanged");
    }
}

#[test]
fn decoding_refuses_a_chart_that_breaks_its_invariants_by_name() {
    for (what, row, bad) in refused_models() {
        let refusal = bad.check().expect_err(what);
        assert!(!refusal.rule.is_empty() && refusal.row.as_ref().map(RowKey::as_str) == row, "{what}: {refusal:?}");
        assert!(widget_core::model::Valid::<TimeChartModel>::read(&bad.to_bytes()).is_err(), "{what}: decode");
        let mut store: HashMap<u64, Arc<Block>> = HashMap::new();
        let mut w = Writer::default();
        bad.encode_keyframe(&mut w, &mut |b| {
            store.insert(b.id(), b.clone());
        });
        assert!(TimeChartModel::decode_keyframe(&mut Reader::new(&w.bytes), &|id| store.get(&id).cloned()).is_err(), "{what}: the keyframe path checks the same");
    }
    let good = gappy();
    assert_eq!(widget_core::model::Valid::<TimeChartModel>::read(&good.to_bytes()).unwrap().into_model(), good);
}

fn hatches_in_data_hours(d: &Drawn) -> Vec<(f64, f64)> {
    let l = &d.layout;
    let kit = Kit::new();
    let cx = kit.cx();
    let ground = cx.ink(cx.styles.missing.hatch_ground).0;
    presented(d)
        .into_iter()
        .filter(|(r, s)| (r.kind == kind::HATCH || (r.kind == kind::RECT && r.color == ground)) && s.scale[0] != 1.0)
        .map(|(r, s)| (local_hour(l, &s, r.a[0]), local_hour(l, &s, r.a[2])))
        .collect()
}

#[test]
fn a_share_column_splits_where_a_contributor_turns_exact_or_changes_sign() {
    let kit = Kit::new();
    let cx = kit.cx();
    let partial = Value::partial(Fixed::integer(10), reason("2 states unread"), Bound::AtLeast);
    let mut b = TimeChartBuilder::share(H1936, H1936 + 5000, "Factories", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(10));
    b.line("B", who("B", 1)).readings([(H1936, partial), (H1936 + 4, known(10))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 900.0, 300.0);
    assert_eq!(d.layout.shift, 3);
    let hatched = hatches_in_data_hours(&d);
    assert!(!hatched.is_empty() && hatched.iter().all(|h| h.1 <= 4.0 + 1e-3), "only the partial hours are unknown: {hatched:?}");
    let a = fills_of(&d, 0, &cx);
    assert!(a.iter().map(|f| f.0).fold(f64::INFINITY, f64::min) <= 4.0 + 1e-3, "the known 50/50 hours from 4 are painted: {a:?}");
    let mut b = TimeChartBuilder::share(H1936, H1936 + 5000, "Factories", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(10));
    b.line("B", who("B", 1)).readings([(H1936, known(-10)), (H1936 + 4, known(10))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 700.0, 300.0);
    let first = fills_of(&d, 1, &cx).iter().map(|f| f.0).fold(f64::INFINITY, f64::min);
    assert!(first >= 4.0 - 1e-3, "the negative hours paint no share of B: from {first}");
}

#[test]
fn share_end_labels_follow_the_column_they_label() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::share(H1936, H1936 + 100, "Factories", Format::Integer);
    b.end_labels(true);
    b.line("A", who("A", 0)).reading(H1936 + 100, known(10));
    b.line("B", who("B", 1)).reading(H1936 + 100, Value::partial(Fixed::integer(10), reason("2 states unread"), Bound::AtLeast));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 300.0);
    assert!(d.layout.labels.is_empty(), "a withheld column has no band to anchor on: {:?}", d.layout.labels.iter().map(|e| e.anchor).collect::<Vec<_>>());

    let mut b = TimeChartBuilder::share(H1936, H1936 + 100, "Factories", Format::Integer);
    b.unit("Factories");
    b.line("A", who("A", 0)).reading(H1936 + 100, known(30));
    b.line("B", who("B", 1)).reading(H1936 + 100, known(10));
    let share = b.build().unwrap().into_model();
    let d = draw(&kit, &share, None, &ChartState::default(), 600.0, 300.0);
    let printed: Vec<&str> = d.layout.labels.iter().map(|e| e.printed.as_str()).collect();
    assert_eq!(printed, ["75%", "25%"], "a share chart's end labels read each band's share");
    let foot = |m: &TimeChartModel| crate::layout::foot(m, &ChartState::default());
    assert_eq!(foot(&share).scope.map(|s| s.text()).as_deref(), Some("Share Of Factories"), "a share chart says what it is a share of in the foot");
    assert!(d.layout.legend.is_none(), "end labels name the bands, so no legend");

    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Factories", Format::Integer);
    b.unit("Factories");
    b.line("A", who("A", 0)).reading(H1936 + 100, known(1200));
    b.line("B", who("B", 1)).reading(H1936 + 100, known(34));
    let model = b.build().unwrap().into_model();
    let d = draw(&kit, &model, None, &ChartState::default(), 600.0, 300.0);
    let stacked = foot(&model);
    assert_eq!(stacked.total.map(|t| t.said()).as_deref(), Some("Total 1,234 Factories"), "a stacked chart's foot reads its total, with its unit");
    assert_eq!(stacked.scope, None, "the unit is said once, in the total");
    assert_eq!(d.layout.labels.len(), 2);
}

#[test]
fn a_partial_run_is_drawn_plain_and_its_end_figure_is_plain() {
    let kit = Kit::new();
    let partial = |v| Value::partial(Fixed::integer(v), reason("2 states unread"), Bound::AtLeast);
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 30, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 10, partial(10)), (H1936 + 20, known(10))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
    let l = &d.layout;
    let colour = l.lines[0].colour.0;
    let through = presented(&d).into_iter().filter(|(r, s)| r.kind == kind::CAPSULE && in_data(s) && r.color == colour).any(|(r, s)| {
        let (a, z) = (local_hour(l, &s, r.a[0]).min(local_hour(l, &s, r.a[2])), local_hour(l, &s, r.a[0]).max(local_hour(l, &s, r.a[2])));
        a <= 18.0 && z >= 11.0
    });
    assert!(through, "the stroke runs through the partial hours in the line's own colour");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 30, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 30, partial(12))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let reading = TimeChart::drawn(&m, &d.layout);
    assert!(reading.iter().any(|x| x.fact == "end label" && x.shown == widget_core::Shown::Exact), "the end label is drawn plain: {reading:?}");
    assert!(reading.iter().all(|x| x.fact != "history" || x.shown == widget_core::Shown::Exact), "and the run into it is drawn plain: {reading:?}");
}

#[test]
fn stacked_band_edges_sum_like_the_domain() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 50, "Share", Format::Number(NumberFormat::new(1)));
    b.min(Fixed::integer(0)).max(Fixed::integer(1));
    for i in 0..10 {
        b.line(&format!("L{i}"), who(&format!("L{i}"), i as u8)).reading(H1936, Value::known(Fixed::new(1, 1).unwrap()));
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
    let top = presented(&d).into_iter().filter(|(r, s)| r.kind == kind::BAND && in_data(s)).map(|(r, _)| r.a[0].max(r.a[2])).fold(f32::NEG_INFINITY, f32::max);
    assert!(top <= d.layout.domain.shown_at_rest().1, "the top band edge {top} is above the domain {:?}", d.layout.domain);
}

#[test]
fn history_heads_and_hover_convert_a_value_the_same_way() {
    let kit = Kit::new();
    let v = Value::known(Fixed::new(1_937_151_026_254_469_121, 25).unwrap());
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 20, "V", Format::Number(NumberFormat::new(2)));
    b.line("A", who("A", 0)).readings([(H1936, v.clone()), (H1936 + 20, v.clone())]);
    b.line("A~0", who("Part", 1).role(crate::Role::Part)).readings([(H1936, v.clone()), (H1936 + 20, v)]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState { hover: Some(H1936 + 10), line: Some(RowKey::from("A")), ..ChartState::default() }, 600.0, 240.0);
    let drawn = presented(&d).into_iter().find(|(r, s)| r.kind == kind::CAPSULE && in_data(s)).map(|(r, _)| r.a[1]).unwrap();
    let hover = d.layout.hover.as_ref().unwrap().dots[0].value;
    let head = d.layout.lines[0].head.unwrap().now.y;
    assert_eq!((hover.to_bits(), head.to_bits()), (drawn.to_bits(), drawn.to_bits()), "{drawn:e} {hover:e} {head:e}");
}

fn arb_next() -> impl Strategy<Value = (i32, Vec<Option<G>>, u8)> {
    (1i32..48, prop::collection::vec(prop::option::of(arb_g()), 5), 0u8..3)
}

fn stepped_by(m: &TimeChartModel, (k, values, gap): &(i32, Vec<Option<G>>, u8)) -> TimeChartModel {
    let to = m.hour() + k;
    let mut st = m.step(to).unwrap();
    match gap {
        1 => {
            st.gap_begins(m.hour() + 1, crate::Darkness::Gap, "Game not running");
        }
        2 if *k >= 3 => {
            st.gap_begins(m.hour() + 1, crate::Darkness::Gap, "Game not running").gap_ends(to - 1);
        }
        _ => {}
    }
    if *gap != 1 {
        for (line, v) in m.series().lines().iter().zip(values) {
            if let Some(g) = v {
                st.reading_at(line.key.as_str(), to, &g.value());
            }
        }
    }
    let mut n = m.clone();
    n.change(&st.finish().unwrap()).unwrap();
    n
}

fn draw_posed(kit: &Kit, m: &TimeChartModel, next: Option<&TimeChartModel>, w: f32, h: f32, fraction: f32) -> (ChartLayout, Drawn2) {
    let cx = kit.cx();
    let layout = TimeChart::layout(m, next, &ChartState::default(), Rect::new(0.0, 0.0, w, h), &cx);
    let mut out = Out::new();
    TimeChart::marks(m, &layout, &ChartState::default(), &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    let mut pose = Pose::new();
    pose.apply(&picture, &Clock::still(fraction), &kit.tokens, &mut scene);
    let mut p = scene_marks::Presented::default();
    p.apply(&scene.patch());
    (layout, p.draw_list())
}

fn posed(r: &scene_marks::record::Record, i: usize, fraction: f32) -> f32 {
    if r.flags & scene_marks::record::flag::TWO_STATE != 0 { r.f[i] + (r.a[i] - r.f[i]) * fraction } else { r.a[i] }
}

fn posed_hour(l: &ChartLayout, fraction: f32, px: f32) -> f64 {
    let lerp = |a: f32, b: f32| f64::from(a) + (f64::from(b) - f64::from(a)) * f64::from(fraction);
    let (w0, w1) = (lerp(l.window.0, l.window_next.0), lerp(l.window.1, l.window_next.1));
    w0 + f64::from(px - l.plot.x0) * (w1 - w0) / f64::from(l.plot.width())
}

fn posed_crossings(l: &ChartLayout, list: &Drawn2, truth: &TimeChartModel, fraction: f32) -> Vec<String> {
    let mut bad = Vec::new();
    let rgb = |c: u32| scene_marks::Color(c).with_alpha(1.0).0;
    let lines = truth.series().lines();
    for (r, slot) in list {
        if !in_data(slot) {
            continue;
        }
        let hour = |x: f32| posed_hour(l, fraction, x * slot.scale[0] + slot.translate[0]);
        let (a, z, who): (f64, f64, Vec<usize>) = match r.kind {
            kind::CAPSULE => {
                let Some(i) = l.lines.iter().position(|p| rgb(p.colour.0) == rgb(r.color)) else { continue };
                (hour(posed(r, 0, fraction)), hour(posed(r, 2, fraction)), vec![i])
            }
            kind::TRAPEZOID => (hour(posed(r, 0, fraction)), hour(posed(r, 1, fraction)), (0..lines.len()).collect()),
            kind::BAND => (hour(r.b[0]), hour(r.b[1]), (0..lines.len()).collect()),
            _ => continue,
        };
        let (a, z) = (a.min(z), a.max(z));
        let areas = l.form != crate::Form::Lines;
        let (mut h, end) = if areas { ((a + 1e-2).floor(), (z - 1e-2).ceil() - 1.0) } else { ((a + 1e-2).ceil(), (z - 1e-2).ceil() - 1.0) };
        while h <= end {
            for &i in &who {
                let b = lines[i].history.bucket(0, h as u64);
                let fine = match l.form {
                    crate::Form::Lines => b.has_value(),
                    crate::Form::Stacked => !b.is_missing(),
                    crate::Form::Share => !b.is_missing() && !b.is_partial(),
                };
                if h >= 0.0 && !fine {
                    bad.push(format!("at fraction {fraction} a {} from {a} to {z} crosses hour {h} of line {i}", if r.kind == kind::CAPSULE { "segment" } else { "band" }));
                }
            }
            h += 1.0;
        }
    }
    bad
}

fn posed_outside(l: &ChartLayout, list: &Drawn2, fraction: f32) -> Vec<String> {
    let plot = l.plot;
    let plots: Vec<Rect> = std::iter::once(plot).chain(l.under.as_ref().map(|under| under.plot)).collect();
    let eps = 0.5;
    let mut bad = Vec::new();
    for (r, slot) in list {
        if !in_data(slot) || !matches!(r.kind, kind::CAPSULE | kind::TRAPEZOID | kind::BAND) {
            continue;
        }
        let px = |x: f32| x * slot.scale[0] + slot.translate[0];
        let py = |y: f32| y * slot.scale[1] + slot.translate[1];
        let ends: Vec<(f32, f32)> = match r.kind {
            kind::CAPSULE => vec![(posed(r, 0, fraction), posed(r, 1, fraction)), (posed(r, 2, fraction), posed(r, 3, fraction))],
            kind::BAND => vec![(r.b[0], posed(r, 0, fraction).max(posed(r, 1, fraction))), (r.b[1], posed(r, 2, fraction).max(posed(r, 3, fraction)))],
            _ => vec![(posed(r, 0, fraction), posed(r, 2, fraction)), (posed(r, 1, fraction), posed(r, 3, fraction))],
        };
        let ((x0, y0), (x1, y1)) = ((px(ends[0].0), py(ends[0].1)), (px(ends[1].0), py(ends[1].1)));
        let (lo, hi) = (x0.min(x1).max(plot.x0), x0.max(x1).min(plot.x1));
        if lo > hi || (lo == hi && x0 != x1) {
            continue;
        }
        let at = |x: f32| if (x1 - x0).abs() < 1e-6 { y0.min(y1).min(y0.max(y1)) } else { y0 + (y1 - y0) * (x - x0) / (x1 - x0) };
        let ys: Vec<f32> = if (x1 - x0).abs() < 1e-6 { vec![y0, y1] } else { vec![at(lo), at(hi)] };
        for y in ys {
            if !plots.iter().any(|plot| y >= plot.y0 - eps && y <= plot.y1 + eps) {
                bad.push(format!("at fraction {fraction} a drawn value lands at {y}, outside {:?}", plots.iter().map(|plot| (plot.y0, plot.y1)).collect::<Vec<_>>()));
            }
        }
    }
    bad
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn no_line_or_band_is_drawn_across_a_missing_hour_at_any_point_of_a_glide((m, _) in arb_chart(), next in arb_next(), w in 200.0f32..1200.0) {
        let kit = Kit::shared();
        let n = stepped_by(&m, &next);
        for fraction in [0.0, 0.5, 1.0] {
            let (l, list) = draw_posed(kit, &m, Some(&n), w, 400.0, fraction);
            let bad = posed_crossings(&l, &list, &n, fraction);
            prop_assert!(bad.is_empty(), "{:?}", bad);
        }
    }

}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    #[test]
    fn the_axis_never_clips_a_drawn_value_at_any_point_of_a_glide((m, _) in arb_chart(), next in arb_next(), w in 200.0f32..1200.0, h in 120.0f32..700.0) {
        let kit = Kit::shared();
        let n = stepped_by(&m, &next);
        for fraction in [0.0, 0.5, 1.0] {
            let (l, list) = draw_posed(kit, &m, Some(&n), w, h, fraction);
            let bad = posed_outside(&l, &list, fraction);
            prop_assert!(bad.is_empty(), "{:?}", bad);
        }
    }
}

#[test]
fn the_lead_never_glides_through_hours_the_next_reading_skips() {
    let kit = Kit::new();
    for step in [false, true] {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "V", Format::Integer);
        if step {
            b.step();
        }
        b.line("A", who("A", 0)).reading(H1936 + 10, known(10));
        let m = b.build().unwrap().into_model();
        let mut st = m.step(H1936 + 13).unwrap();
        st.gap_begins(H1936 + 11, crate::Darkness::Gap, "Game not running").gap_ends(H1936 + 12);
        st.reading("A", &known(20));
        let mut n = m.clone();
        n.change(&st.finish().unwrap()).unwrap();
        let (l, list) = draw_posed(&kit, &m, Some(&n), 600.0, 240.0, 1.0);
        let bad = posed_crossings(&l, &list, &n, 1.0);
        assert!(bad.is_empty(), "step {step}: {bad:?}");
        let mut st = m.step(H1936 + 13).unwrap();
        st.reading_at("A", H1936 + 11, &known(15)).reading("A", &known(20));
        let mut n = m.clone();
        n.change(&st.finish().unwrap()).unwrap();
        let l = TimeChart::layout(&m, Some(&n), &ChartState::default(), Rect::new(0.0, 0.0, 600.0, 240.0), &kit.cx());
        let h = l.lines[0].head.unwrap();
        assert_eq!(h.next, h.now, "step {step}: an exact change in between holds the head");
    }
}

#[test]
fn the_axis_holds_a_spike_until_the_glide_has_left_it() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.min(Fixed::integer(0)).max(Fixed::integer(10));
    b.window(crate::Span::Trailing { hours: 100 });
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 80, known(1000)), (H1936 + 81, known(5))]);
    let m = b.build().unwrap().into_model();
    let mut n = m.clone();
    n.change(&step_to(&m, H1936 + 200, 1000)).unwrap();
    let (l, list) = draw_posed(&kit, &m, Some(&n), 600.0, 240.0, 0.5);
    let bad = posed_outside(&l, &list, 0.5);
    assert!(bad.is_empty(), "{bad:?}");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.step();
    b.line("A", who("A", 0)).readings([(H1936, known(1000)), (H1936 + 32, known(10))]);
    let m = b.build().unwrap().into_model();
    let state = ChartState { zoom: Some(crate::Zoom::Window(H1936 + 32, H1936 + 56)), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    assert!(d.layout.domain.shown_at_rest().1 >= 1000.0, "the step at the window's first hour is drawn from 1000: {:?}", d.layout.domain);
    let sparse = vec![(H1936, known(2218)), (H1936 + 1, known(2210))];
    let mut dense: Vec<(i32, Value)> = (0..300).map(|h| (H1936 + h, known(2218))).collect();
    dense.push((H1936 + 8200, known(2210)));
    for readings in [sparse, dense] {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 8224, "Value", Format::Integer);
        b.trailing_days(1);
        b.min(Fixed::integer(0)).max(Fixed::integer(1));
        b.line("L0", who("Line 0", 0)).readings(readings);
        let m = b.build().unwrap().into_model();
        let n = stepped_by(&m, &(1, vec![None; 5], 0));
        for fraction in [0.0, 0.5, 1.0] {
            let (l, list) = draw_posed(&kit, &m, Some(&n), 200.0, 263.16458, fraction);
            let bad = posed_outside(&l, &list, fraction);
            assert!(bad.is_empty(), "a level a sub-pixel change left before the window is never held into view: {bad:?} {:?}", l.domain);
        }
    }
}

#[test]
fn a_head_dot_far_from_the_first_hour_keeps_to_its_lead() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 437_999, "V", Format::Integer);
    b.trailing_days(1);
    b.line("A", who("A", 0)).readings((437_990..=437_999).map(|h| (H1936 + h, known(i64::from(h % 5)))));
    let m = b.build().unwrap().into_model();
    let mut n = m.clone();
    let mut st = m.step(m.hour() + 1).unwrap();
    st.reading("A", &known(9));
    n.change(&st.finish().unwrap()).unwrap();
    let fraction = 1.0 / 64.0;
    let cx = kit.cx();
    let layout = TimeChart::layout(&m, Some(&n), &ChartState::default(), Rect::new(0.0, 0.0, 600.0, 240.0), &cx);
    let mut out = Out::new();
    TimeChart::marks(&m, &layout, &ChartState::default(), &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    let mut pose = Pose::new();
    pose.apply(&picture, &Clock::still(fraction), &kit.tokens, &mut scene);
    let dot = scene.transform(scene_marks::Key::of(("tc", "dot", "A"))).unwrap().translate.x;
    let mut p = scene_marks::Presented::default();
    p.apply(&scene.patch());
    let lead = p.draw_list().into_iter().filter(|(r, s)| r.kind == kind::CAPSULE && in_data(s) && r.flags & scene_marks::record::flag::TWO_STATE != 0).map(|(r, s)| posed(&r, 2, fraction) * s.scale[0] + s.translate[0]).next().unwrap();
    assert!((dot - lead).abs() < 0.01, "the dot is {} px from its lead", dot - lead);
}

#[test]
fn a_marker_gliding_out_of_the_plot_stays_in_its_lane() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 24 * 30, "V", Format::Integer);
    b.trailing_days(14);
    b.line("A", who("A", 0)).readings((0..=30).map(|d| (H1936 + 24 * d, known(i64::from(d)))));
    b.marker("m", H1936 + 24 * 30 - 24 * 14 + 2, "War declared");
    let m = b.build().unwrap().into_model();
    let mut n = m.clone();
    n.change(&m.step(m.hour() + 24).unwrap().finish().unwrap()).unwrap();
    let (l, list) = draw_posed(&kit, &m, Some(&n), 600.0, 240.0, 1.0);
    let colour = l.markers[0].colour.0;
    let lane_clips: Vec<u32> = list.iter().filter(|(r, s)| r.kind == kind::CAPSULE && r.color == colour && s.scale[0] != 1.0 && s.scale[1] == 1.0).map(|(r, _)| u32::from(r.clip)).collect();
    assert!(!lane_clips.is_empty());
    let d = draw(&kit, &m, Some(&n), &ChartState::default(), 600.0, 240.0);
    let mut shown = scene_marks::Presented::default();
    shown.apply(&d.first);
    let clips = shown.clips.clone();
    let lane = Rect::new(l.marker_lane.x0, l.marker_lane.y0, l.body.x1, l.marker_lane.y1);
    assert!(lane_clips.iter().all(|&c| c > 0 && clips.get(c as usize - 1) == Some(&lane)), "marker ticks clip to their lane, which runs on past the plot to the widget's edge so a count beside a marker stays drawn: {lane_clips:?} of {clips:?}");
}

#[test]
fn zooming_to_the_first_day_of_a_long_wide_campaign_declares_slots_for_what_is_visible() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 438_000, "Divisions", Format::Integer);
    b.end_labels(false);
    for e in 0..1500 {
        b.line(&format!("C{e:04}"), who(&format!("Country {e}"), (e % 20) as u8)).readings([(H1936, known(e)), (H1936 + 438_000, known(e + 1))]);
    }
    let m = b.build().unwrap().into_model();
    let state = ChartState { zoom: Some(crate::Zoom::Window(H1936, H1936 + 24)), ..ChartState::default() };
    let cx = kit.cx();
    let l = TimeChart::layout(&m, None, &state, Rect::new(0.0, 0.0, 700.0, 400.0), &cx);
    let mut out = Out::new();
    TimeChart::marks(&m, &l, &state, &cx, &mut out);
    let declared = out.picture().projections.len();
    assert!(declared <= 1500 * 2 + 200, "{declared} projections declared for a 24-hour view");
}

#[test]
fn a_zoomed_chart_announces_the_window_it_shows() {
    let kit = Kit::new();
    let m = chart(1, H1936, H1936 + 1000, 1, None);
    let state = ChartState { zoom: Some(crate::Zoom::Window(H1936 + 100, H1936 + 124)), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    let chart_node = d.scene.semantics().into_iter().find(|n| n.role == Role::Chart).unwrap();
    assert_eq!(chart_node.name, format!("Divisions: 1 series, {}", widget_core::date::format_date_range(H1936 + 100, H1936 + 124)));
}

#[test]
fn an_unflagged_end_label_measures_the_swatch_it_paints() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 50, "V", Format::Integer);
    b.line("A", who("A country with a long name", 0)).reading(H1936 + 50, known(123_456));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 600.0, 240.0);
    let e = &d.layout.labels[0];
    let lg = &kit.styles.legend;
    let painted = lg.swatch + lg.swatch_gap + e.name.as_ref().map_or(0.0, |n| n.width + kit.styles.time_chart.end_label_inner_gap) + e.value.width;
    assert!(painted <= e.width + 1e-3 && d.layout.label_x + e.width <= d.layout.body.x1 + 1e-3, "painted {painted} in {} at {}", e.width, d.layout.label_x);
}

#[test]
fn icon_markers_get_their_space_in_time_order_whatever_order_they_arrive_in() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 1000, "V", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936, known(1));
    b.marker("late", H1936 + 900, "Late").art(Art::new("icon:1", "L"));
    b.marker("early", H1936 + 100, "Early").art(Art::new("icon:2", "E"));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 260.0);
    assert!(d.layout.markers.iter().all(|m| m.icon.is_some()), "{:?}", d.layout.markers.iter().map(|m| (&m.key, m.icon.is_some())).collect::<Vec<_>>());
}
#[test]
fn a_legend_never_takes_the_plot_and_its_overflow_can_be_reached() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Factories", Format::Integer);
    b.end_labels(false);
    for e in 0..40 {
        b.line(&format!("C{e:02}"), who(&format!("A country with a long name, number {e}"), (e % 20) as u8)).reading(H1936, known(10));
    }
    let m = b.build().unwrap().into_model();
    let body = Rect::new(0.0, 0.0, 420.0, 300.0);
    let d = draw(&kit, &m, None, &ChartState::default(), body.width(), body.height());
    let l = &d.layout;
    let (rect, _, hits) = l.legend.as_ref().unwrap();
    assert!(rect.height() <= f32::midpoint(body.height(), 0.0) && l.plot.y1 <= body.y1 && l.plot.height() > 0.0, "legend {rect:?} plot {:?}", l.plot);
    let more = hits.iter().find_map(|(t, r)| matches!(t, ChartTarget::LegendMore).then_some(*r)).expect("an entry that reaches the hidden ones");
    let first = hits.iter().find_map(|(t, _)| if let ChartTarget::Legend(k) = t { Some(k.clone()) } else { None });
    let stops = TimeChart::stops(&m, l);
    assert_eq!(stops.last().map(|(t, r)| (t.clone(), *r)), Some((ChartTarget::LegendMore, more)), "the keys are keyboard stops in reading order, ending on the overflow");
    assert!(stops.iter().filter(|(t, _)| matches!(t, ChartTarget::Legend(_))).count() == hits.iter().filter(|(t, _)| matches!(t, ChartTarget::Legend(_))).count(), "every drawn key is a stop");
    let tip = TimeChart::tooltip(&m, l, &ChartTarget::LegendMore, Some(more)).expect("the overflow names what it folds");
    assert!(tip.rows.iter().any(|r| r.label.contains("A country with a long name")) || tip.title.contains("More"), "{tip:?}");
    let rel =Input::Release { at: more.centre(), over: Some(widget_core::Hit { target: ChartTarget::LegendMore, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: widget_core::Button::Primary };
    let (s, _) = TimeChart::reduce(&m, l, &ChartState::default(), &rel, &kit.cx());
    let d = draw(&kit, &m, None, &s, body.width(), body.height());
    let shown = d.layout.legend.as_ref().unwrap().2.iter().filter(|(t, _)| matches!(t, ChartTarget::Legend(_))).count();
    assert!(first.is_some() && shown == 40, "the overflow entry opens the legend to every series: {shown}");
}


mod interaction;
mod months;
mod options;
mod said;
mod reading;
mod round4;
mod steps;

fn extents_of(h: &widget_core::model::series::History, shift: u32, count: usize) -> Option<widget_core::model::series::Exact> {
    use widget_core::model::series::{Exact, Reading};
    let mut scale = 0u8;
    h.runs(0, (count as u64) << shift, |_, _, r| {
        if let Some(Reading::Value { scale: s, .. }) = r {
            scale = scale.max(*s);
        }
    });
    let units = (0..count as u64)
        .map(|b| {
            let mut e: Option<(i64, i64)> = None;
            h.runs(b << shift, (b + 1) << shift, |_, _, r| {
                if let Some(Reading::Value { units, scale: s, .. }) = r {
                    let u = i64::try_from(units * 10i128.pow(u32::from(scale - s))).unwrap();
                    e = Some(e.map_or((u, u), |(lo, hi)| (lo.min(u), hi.max(u))));
                }
            });
            e.unwrap_or_default()
        })
        .collect();
    Some(Exact::new(scale, units))
}

pub(crate) fn windowed(full: &TimeChartModel, shift: u32, edge_hour: i32) -> TimeChartModel {
    let s = &full.series();
    let origin = s.origin();
    let edge = u64::try_from(edge_hour - origin).unwrap() >> shift << shift;
    let mut b = TimeChartBuilder::lines(origin, full.hour(), &full.spec().measure, full.spec().format.clone());
    if full.spec().interpolation == crate::Interpolation::Step {
        b.step();
    }
    for g in full.gap_spans() {
        b.gap(g.first, g.last, g.kind, &g.reason);
    }
    for (i, line) in s.lines().iter().enumerate() {
        let mut sums = Vec::new();
        line.history.buckets(shift, 0, usize::try_from(edge >> shift).unwrap(), &mut sums);
        let enter = edge.checked_sub(1).and_then(|e| line.history.at(e)).map(|p| (s.hour_of(u64::from(p.at)), s.value(&p.reading)));
        let name = full.name(&line.key).and_then(|t| t.text()).map_or_else(String::new, |t| t.as_str().to_owned());
        let readings: Vec<(i32, Value)> = line.history.points().into_iter().filter(|p| u64::from(p.at) >= edge).map(|p| (s.hour_of(u64::from(p.at)), s.value(&p.reading))).collect();
        let extents = extents_of(&line.history, shift, sums.len());
        b.line(line.key.as_str(), who(&name, (i % 20) as u8)).window(shift, origin, sums, extents, enter).readings(readings);
    }
    b.build().unwrap().into_model()
}

fn gappy_years(n: usize) -> TimeChartModel {
    let (start, end) = (H1936, H1936 + 3 * 8_760);
    let mut b = TimeChartBuilder::lines(start, end, "Divisions", Format::Integer);
    b.gap(start + 9_000, Some(start + 9_200), crate::Darkness::Gap, "No session was recorded at these hours");
    for e in 0..n {
        let mut line = b.line(&format!("C{e:02}"), who(&format!("Country {e}"), (e % 20) as u8));
        let mut h = start;
        while h <= end {
            if !(start + 9_000..=start + 9_200).contains(&h) {
                line = line.reading(h, if (h / 24 + e as i32) % 97 == 0 { Value::NotRecorded(reason("Country unread")) } else { known(wave(e, h)) });
            }
            h += 24;
        }
    }
    b.build().unwrap().into_model()
}

#[test]
fn a_chart_held_as_its_window_at_its_shift_draws_what_its_readings_draw() {
    let kit = Kit::new();
    let full = chart(20, H1936, H1936 + 3 * 8_760, 24, None);
    let whole = draw(&kit, &full, None, &ChartState::default(), 500.0, 300.0);
    let shift = whole.layout.shift;
    assert!(shift >= 4, "a three-year window at 500 px draws buckets of at least 16 hours, not {shift}");
    let held = windowed(&full, shift, full.hour() - 200);
    assert!(held.memory() * 4 < full.memory(), "the window costs a fraction of the readings: {} against {}", held.memory(), full.memory());
    let part = draw(&kit, &held, None, &ChartState::default(), 500.0, 300.0);
    assert_eq!(part.layout.shift, shift);
    assert_eq!(presented(&part), presented(&whole), "the same marks, slot for slot");
    let wide = draw(&kit, &held, None, &ChartState::default(), 4_000.0, 300.0);
    assert!(wide.layout.shift >= shift, "a chart never draws finer than the window it holds");
}

#[test]
fn a_held_window_never_draws_a_line_through_a_missing_hour_it_cannot_place() {
    let kit = Kit::new();
    let full = gappy_years(1);
    let whole = draw(&kit, &full, None, &ChartState::default(), 500.0, 300.0);
    let held = windowed(&full, whole.layout.shift, full.hour() - 200);
    let part = draw(&kit, &held, None, &ChartState::default(), 500.0, 300.0);
    for line in full.series().lines() {
        let bad = crossings(&part, &line.history);
        assert!(bad.is_empty(), "{}: {bad:?}", line.key.as_str());
    }
    assert!(presented(&part).len() <= presented(&whole).len(), "a bucket it cannot place is drawn whole and alone, never as finer pieces it does not hold");
}

#[test]
fn a_held_window_steps_in_place_by_what_its_edge_gained() {
    let end = H1936 + 3 * 8_760;
    let full = chart(20, H1936, end, 24, None);
    let shift = 7;
    let edge = end - 200;
    let mut held = widget_core::model::Valid::new(windowed(&full, shift, edge)).unwrap();
    let window = Arc::clone(held.series().lines()[0].history.prefix().unwrap());
    for _ in 0..30 {
        let to = held.hour() + 1;
        let delta = step_to(&held, to, 24);
        assert!(delta.series.reset.is_none(), "a step past the edge sends only what the edge gained");
        assert!(delta.to_bytes().len() < 2_048, "and that is small: {} bytes", delta.to_bytes().len());
        held.apply(&delta).unwrap();
    }
    let after = held.series().lines()[0].history.prefix().unwrap();
    assert!(Arc::ptr_eq(&window, after), "the window is stepped in place, never copied");
    let rebuilt = windowed(&chart(20, H1936, end + 30, 24, None), shift, edge);
    assert_eq!(*held, rebuilt, "kept equals rebuilt");
}

#[test]
fn hovering_an_hour_a_held_window_keeps_as_one_summary_says_that_summary_never_one_reading() {
    use widget_core::model::series::flag;
    use widget_core::tooltip::TipValue;
    let kit = Kit::new();
    let full = gappy_years(1);
    let whole = draw(&kit, &full, None, &ChartState::default(), 500.0, 300.0);
    let shift = whole.layout.shift;
    let held = windowed(&full, shift, full.hour() - 200);
    let laid = draw(&kit, &held, None, &ChartState::default(), 500.0, 300.0);
    let line = &held.series().lines()[0];
    let p = line.history.prefix().expect("a held window");
    let at = |b: u64| held.series().hour_of((p.first + b) << p.shift) + 3;
    let mixed = (0..p.sums.len() as u64).find(|&b| p.sums[b as usize].flags & (flag::VALUE | flag::MISSING) == flag::VALUE | flag::MISSING).expect("a bucket with a reading and a missing hour");
    let plain = (0..p.sums.len() as u64).find(|&b| p.sums[b as usize].flags & (flag::MISSING | flag::ABSENT) == 0 && p.sums[b as usize].flags & flag::VALUE != 0 && p.sums[b as usize].min != p.sums[b as usize].max).expect("a bucket of readings only");
    let tip = |hour: i32| crate::family::tooltip(&held, &laid.layout, &ChartTarget::Hour(hour)).expect("an hour tooltip");
    let row = |hour: i32| tip(hour).rows.into_iter().find(|r| r.label == "Country 0").expect("the line's row");
    let sum = p.sums[mixed as usize];
    assert!(matches!(&row(at(mixed)).value, TipValue::Figure(range) if range.contains('–')), "a bucket with a missing hour says its range and never that part is missing: {:?} for {sum:?}", row(at(mixed)).value);
    assert!(matches!(&row(at(plain)).value, TipValue::Figure(range) if range.contains('–')), "a bucket of readings says its lowest and highest: {:?}", row(at(plain)).value);
    assert!(full.series().value_at(&line.key, at(plain)).is_some() && held.series().value_at(&line.key, at(plain)).is_none(), "the held window has no reading at that hour, and invents none");
    let edge = held.hour() - 10;
    assert!(matches!(&row(edge).value, TipValue::Figure(v) if !v.contains('–')), "past the window's edge an hour shows its own reading");
}

fn held_and_hourly(values: &[Value], format: Format) -> (TimeChartModel, Kit) {
    let end = H1936 + 63;
    let mut b = TimeChartBuilder::lines(H1936, end, "Score", format);
    b.line("a", who("Country 0", 0)).readings((H1936..=end).map(|h| (h, values[usize::try_from(h - H1936).unwrap() % values.len()].clone())));
    let full = b.build().unwrap().into_model();
    (windowed(&full, 4, H1936 + 48), Kit::new())
}

fn tip_row_at(kit: &Kit, m: &TimeChartModel, hour: i32) -> widget_core::TipRow {
    let d = draw(kit, m, None, &ChartState::default(), 500.0, 300.0);
    crate::family::tooltip(m, &d.layout, &ChartTarget::Hour(hour)).unwrap().rows.into_iter().find(|r| r.label == "Country 0").unwrap()
}

fn row_at(kit: &Kit, m: &TimeChartModel, hour: i32) -> TipValue {
    tip_row_at(kit, m, hour).value
}

fn exact_text(row: &widget_core::TipRow) -> String {
    match &row.value {
        TipValue::Figure(t) => t.clone(),
        other => panic!("not a value: {other:?}"),
    }
}

#[test]
fn a_held_score_of_one_tenth_prints_exactly_one_tenth() {
    let tenth = Value::known(Fixed::new(10_000, 5).unwrap());
    let (m, kit) = held_and_hourly(&[tenth], Format::Decimal1);
    let hourly = exact_text(&tip_row_at(&kit, &m, H1936 + 50));
    let held = row_at(&kit, &m, H1936 + 5);
    assert!(matches!(&held, TipValue::Figure(t) if *t == hourly), "a held 0.1 prints as the hour's own reading {hourly:?}: {held:?}");
}

#[test]
fn a_held_bucket_whose_extremes_print_alike_shows_one_figure_and_no_extra_digits() {
    let (lo, hi) = (Fixed::new(102_400_001, 5).unwrap(), Fixed::new(102_400_002, 5).unwrap());
    let (m, kit) = held_and_hourly(&[Value::known(lo), Value::known(hi)], Format::Decimal1);
    let (a, z) = (exact_text(&tip_row_at(&kit, &m, H1936 + 50)), exact_text(&tip_row_at(&kit, &m, H1936 + 51)));
    assert_eq!(a, z, "at the measure's one decimal the two hours print alike");
    let held = tip_row_at(&kit, &m, H1936 + 5);
    assert!(matches!(&held.value, TipValue::Figure(t) if *t == a), "so the held bucket says that one figure and adds no recorded digits: {held:?}");
}

#[test]
fn a_held_partial_reading_of_thirty_is_reported_as_thirty() {
    let partial = Value::partial(Fixed::integer(30), reason("only some divisions were read"), Bound::Partial);
    let (m, kit) = held_and_hourly(&[partial], Format::Integer);
    let held = row_at(&kit, &m, H1936 + 5);
    assert!(matches!(&held, TipValue::Figure(figure) if figure == "30"), "a held partial 30 is 30, never zero: {held:?}");
}

fn summarised_factories() -> TimeChartModel {
    use widget_core::model::series::{Exact, Summary, flag};
    let held = |lo: i64, hi: i64| Summary { first: lo as f32, last: hi as f32, min: lo as f32, max: hi as f32, flags: flag::VALUE | flag::EXACT, ..Summary::EMPTY };
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 127, "Available", Format::Integer);
    b.step().unit("Factories");
    for (key, name, role, (lo, hi)) in [("GER", "German Reich", crate::Role::Primary, (184, 199)), ("GER~0", "Military", crate::Role::Part, (60, 70)), ("ITA", "Italy", crate::Role::Primary, (74, 77))] {
        b.line(key, who(name, 0).role(role)).window(6, H1936, vec![held(lo, hi), held(hi, hi)], Some(Exact::new(0, vec![(lo, hi), (hi, hi)])), None);
    }
    b.build().unwrap().into_model()
}

fn read_at(at: i32, values: &[(&str, &str, crate::Role, i64)]) -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(at, at, "Available", Format::Integer);
    b.step().unit("Factories");
    for &(key, name, role, v) in values {
        b.line(key, who(name, 0).role(role)).reading(at, known(v));
    }
    b.build().unwrap().into_model()
}

#[test]
fn a_summarised_hover_asks_for_its_hour_and_shows_exact_values_once_they_arrive() {
    let kit = Kit::new();
    let m = summarised_factories();
    let at = H1936 + 20;
    let value = |tip: &widget_core::Tooltip, name: &str| tip.rows.iter().find(|r| r.label == name).map(|r| r.value.clone());
    let hovered = ChartState { hover: Some(at), pointer_y: Some(30.0), ..ChartState::default() };
    assert_eq!(hovered.wanted(&m), Some(at), "a column summary asks for the hovered hour");
    let d = draw(&kit, &m, None, &hovered, 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at)).unwrap();
    assert_eq!(value(&tip, "German Reich"), Some(TipValue::Figure("184 – 199".into())), "until the hour arrives the column's range stays: {tip:?}");
    assert_eq!((tip.hour, tip.rows.iter().find_map(|r| tip.row_hour(r))), (Some(at), None), "a column's range is dated at the guide's hour, never at the column's first hour: {tip:?}");
    assert!(d.layout.hover.as_ref().is_some_and(|h| h.dots.is_empty()), "no point is placed on a range");

    let read = read_at(at, &[("GER", "German Reich", crate::Role::Primary, 191), ("GER~0", "Military", crate::Role::Part, 65), ("ITA", "Italy", crate::Role::Primary, 75)]);
    let arrived = hovered.read(at, Ok(read));
    assert_eq!(arrived.wanted(&m), None, "an hour that arrived is not asked again");
    let d = draw(&kit, &m, None, &arrived, 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at)).unwrap();
    let rows: Vec<(&str, TipValue, bool)> = tip.rows.iter().map(|r| (r.label.as_str(), r.value.clone(), r.indent)).collect();
    assert_eq!(rows, [("German Reich", TipValue::Figure("191".into()), false), ("Military", TipValue::Figure("65".into()), true), ("Italy", TipValue::Figure("75".into()), false)], "every country's exact value, and the nearest one's parts: {tip:?}");
    assert_eq!(tip.hour, Some(at), "the values are dated at the hovered hour");
    assert_eq!(d.layout.hover.as_ref().and_then(|h| h.nearest.as_ref()).map(RowKey::as_str), Some("GER"), "the exact values place the pointer's nearest line");

    let moved = ChartState { hover: Some(at + 1), ..arrived };
    assert_eq!(moved.wanted(&m), Some(at + 1), "moving on asks for the new hour");
    let d = draw(&kit, &m, None, &moved, 800.0, 320.0);
    let held = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at + 1)).unwrap();
    assert_eq!((value(&held, "German Reich"), held.hour), (Some(TipValue::Figure("191".into())), Some(at)), "while the new hour is read the last exact tooltip holds, dated at its own hour, never dashes or ranges: {held:?}");
    let next = read_at(at + 1, &[("GER", "German Reich", crate::Role::Primary, 192), ("GER~0", "Military", crate::Role::Part, 66), ("ITA", "Italy", crate::Role::Primary, 75)]);
    let d = draw(&kit, &m, None, &moved.read(at + 1, Ok(next)), 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at + 1)).unwrap();
    assert_eq!((value(&tip, "German Reich"), tip.hour), (Some(TipValue::Figure("192".into())), Some(at + 1)), "and gives way to the new hour's values once they arrive");

    let unread = hovered.read(at, Err(reason("The collector was not attached at this hour.")));
    let d = draw(&kit, &m, None, &unread, 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at)).unwrap();
    assert_eq!(value(&tip, "Italy"), Some(TipValue::NotRecorded), "an unrecorded hour says so with its reason: {tip:?}");

    let exact = ChartState { hover: Some(H1936 + 127), ..ChartState::default() };
    assert_eq!(exact.wanted(&parted(false)), None, "a chart that holds every hour asks for nothing");
}

#[test]
fn a_stacked_hover_over_a_summarised_column_says_its_summary_and_a_layer_with_none_is_not_recorded() {
    use widget_core::model::series::{Exact, Summary, flag};
    let held = Summary { first: 20.0, last: 20.0, min: 20.0, max: 20.0, flags: flag::VALUE | flag::EXACT, ..Summary::EMPTY };
    let unread = Summary { flags: flag::MISSING, ..Summary::EMPTY };
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 127, "Line Battalions", Format::Integer);
    b.line("inf", who("Infantry Battalions", 0)).window(6, H1936, vec![held, held], Some(Exact::new(0, vec![(20, 20), (20, 20)])), None);
    b.line("mob", who("Mobile Battalions", 1)).window(6, H1936, vec![unread, unread], None, None);
    let m = b.build().unwrap().into_model();
    let at = H1936 + 20;
    let kit = Kit::new();
    let hovered = ChartState { hover: Some(at), ..ChartState::default() };
    assert_eq!(hovered.wanted(&m), Some(at), "the summarised column asks for its exact hour");
    let d = draw(&kit, &m, None, &hovered, 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at)).unwrap();
    let row = |name: &str| tip.rows.iter().find(|r| r.label == name).unwrap_or_else(|| panic!("{name} in {tip:?}"));
    assert_eq!(row("Infantry Battalions").value, TipValue::Figure("20".into()), "a layer the column holds says its summary: {tip:?}");
    assert!(matches!(row("Mobile Battalions").value, TipValue::NotRecorded), "a layer whose summary holds no reading is not recorded, never being read: {tip:?}");
    assert!(matches!(row(crate::family::TOTAL).value, TipValue::NotRecorded), "and the total it cannot sum is not known: {tip:?}");

    let mut r = TimeChartBuilder::stacked(at, at, "Line Battalions", Format::Integer);
    r.line("inf", who("Infantry Battalions", 0)).reading(at, known(20));
    r.fact("Uncapped sum", Format::Integer, [(at, known(31))]);
    let arrived = hovered.read(at, Ok(r.build().unwrap().into_model()));
    let d = draw(&kit, &m, None, &arrived, 800.0, 320.0);
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at)).unwrap();
    let row = |name: &str| tip.rows.iter().find(|r| r.label == name).unwrap_or_else(|| panic!("{name} in {tip:?}"));
    assert!(matches!(row("Mobile Battalions").value, TipValue::NotApplicable) && row("Mobile Battalions").hour.is_none(), "a layer the hour's read does not hold has nothing then, with no stray date: {tip:?}");
    assert_eq!(row(crate::family::TOTAL).value, TipValue::Figure("20".into()), "and the total is the read's own sum: {tip:?}");
    assert_eq!(row("Uncapped sum").value, TipValue::Figure("31".into()), "a fact about the whole chart comes from the hour's read too, where the summarised chart holds none: {tip:?}");
}

#[test]
fn a_wider_draw_bucket_keeps_the_valued_child_of_a_mixed_held_bucket() {
    use widget_core::model::series::{Summary, flag};
    let known = Summary { first: 5.0, last: 5.0, min: 5.0, max: 5.0, flags: flag::VALUE | flag::EXACT, ..Summary::EMPTY };
    let missing = Summary { flags: flag::MISSING | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..Summary::EMPTY };
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 31, "Score", Format::Integer);
    b.line("a", who("A", 0)).window(4, H1936, vec![known, missing], None, None);
    let m = b.build().unwrap().into_model();
    let pieces = crate::facts::pieces_of(m.trace(&RowKey::from("a")).unwrap(), 5, 0, 31.0);
    assert!(pieces.iter().any(|p| p.sum.has_value() && p.lo == 0 && p.hi == 16), "the known half is drawn: {pieces:?}");
    assert!(pieces.iter().any(|p| p.sum.is_missing() && p.lo == 16), "and the missing half is a break: {pieces:?}");
}

#[test]
fn hovering_before_the_first_recorded_hour_finds_nothing() {
    use widget_core::model::series::{Exact, Summary, flag};
    let first = H1936 + 5;
    let seven = Summary { first: 7.0, last: 7.0, min: 7.0, max: 7.0, flags: flag::VALUE | flag::EXACT, ..Summary::EMPTY };
    let exact = Some(Exact::new(0, vec![(7, 7), (7, 7)]));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 40, "Score", Format::Integer);
    b.first(first);
    b.line("a", who("Country 0", 0)).window(4, H1936, vec![seven, seven], exact, Some((H1936 + 31, known(7)))).readings([(H1936 + 35, known(8))]);
    let m = b.build().unwrap().into_model();
    let kit = Kit::new();
    let d = draw(&kit, &m, None, &ChartState::default(), 500.0, 300.0);
    assert!(d.layout.window.0 >= 5.0, "the whole chart starts at its first recorded hour: {:?}", d.layout.window);
    let settled = crate::family::settle(&m, &d.layout, &ChartState { hover: Some(H1936 + 2), cursor: Some(H1936 + 2), ..ChartState::default() });
    assert_eq!((settled.hover, settled.cursor), (None, None), "an hour before the first recorded hour is not inside the chart");
    let tip = crate::family::tooltip(&m, &d.layout, &ChartTarget::Hour(first + 3)).unwrap();
    let row = tip.rows.iter().find(|r| r.label == "Country 0").unwrap();
    assert_eq!((tip.hour, row.hour), (Some(first + 3), None), "a held bucket is dated at the guide's hour, which settles inside the chart, never at the bucket's start before the first recorded hour");
}

#[test]
fn a_mixed_held_contributor_cannot_make_the_other_series_an_exact_full_share() {
    use widget_core::model::series::{GapKind, Reading, Summary};
    let kit = Kit::new();
    let mixed = Summary::held(Some(&Reading::Value { units: 5, scale: 0, bound: None, reason: 0 })).then(Summary::held(Some(&Reading::Gap { kind: GapKind::NotRecorded, reason: 0 })));
    let mut b = TimeChartBuilder::share(H1936, H1936 + 15, "Factories", Format::Integer);
    b.line("A", who("A", 0)).window(4, H1936, vec![mixed], None, None);
    b.line("B", who("B", 1)).reading(H1936, known(10));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
    let columns: Vec<_> = TimeChart::drawn(&m, &d.layout).into_iter().filter(|x| x.fact == "column").map(|x| x.shown).collect();
    assert!(!columns.contains(&widget_core::Shown::Exact), "a column with a contributor not known in part is never an exact share: {columns:?}");
    assert!(columns.contains(&widget_core::Shown::Missing), "it says what is not known: {columns:?}");
}

#[test]
fn gap_steps_on_1500_lines_validate_only_changed_gaps_without_cloning_the_model() {
    let start = H1936;
    let mut b = TimeChartBuilder::lines(start, start + 1_000, "Score", Format::Integer);
    for band in 0..100 {
        b.gap(start + 10 + band * 9, Some(start + 12 + band * 9), crate::Darkness::Gap, "the recorder was not attached");
    }
    for i in 0..1_500u32 {
        b.line(&format!("{i}"), who(&format!("Country {i}"), 0)).readings([(start, known(i64::from(i)))]);
    }
    let mut m = b.build().unwrap();
    crate::model::VALIDATION.with(|v| v.set((0, 0)));
    let absent = Value::NotApplicable(reason("no row for this country at this hour"));
    let mut s = m.step(start + 1_001).unwrap();
    s.gap_begins(start + 1_001, crate::Darkness::Gap, "the recorder was not attached");
    for i in 0..1_500u32 {
        s.reading(&format!("{i}"), &absent);
    }
    let opened = s.finish().unwrap();
    m.apply(&opened).unwrap();
    let mut s = m.step(start + 1_003).unwrap();
    s.gap_ends(start + 1_002);
    let closed = s.finish().unwrap();
    m.apply(&closed).unwrap();
    let (bands, clones) = crate::model::VALIDATION.with(std::cell::Cell::get);
    assert_eq!(clones, 0, "opening and closing a gap clones no part of the model");
    assert!(bands <= 4, "opening and closing one gap visits {bands} bands, with 100 earlier bands");
}

#[test]
fn seeking_inside_a_zoom_keeps_its_requested_endpoints_across_the_next_input() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936 + 100, H1936 + 150, "Score", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936 + 100, known(5)), (H1936 + 140, known(6))]);
    let m = b.build().unwrap().into_model();
    let zoom = Some(crate::Zoom::Window(H1936 + 100, H1936 + 200));
    let state = ChartState { zoom, ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    let settled = crate::family::settle(&m, &d.layout, &state);
    assert_eq!(settled.zoom, zoom, "a seek inside the zoom keeps the requested endpoints");
    let mid = Point::new(f32::midpoint(d.layout.plot.x0, d.layout.plot.x1), f32::midpoint(d.layout.plot.y0, d.layout.plot.y1));
    let (moved, _) = TimeChart::reduce(&m, &d.layout, &settled, &Input::Move { at: mid, over: None }, &kit.cx());
    assert_eq!(moved.zoom, zoom, "and the next input keeps them");
}

#[test]
fn a_line_breaks_across_a_dark_band_without_a_point_in_the_line() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.gap(H1936 + 20, Some(H1936 + 30), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 50, known(6))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 640.0, 240.0);
    let l = &d.layout;
    let crossing: Vec<(f64, f64)> = presented(&d)
        .into_iter()
        .filter(|(r, slot)| r.kind == kind::CAPSULE && in_data(slot))
        .map(|(r, slot)| {
            let (a, z) = (local_hour(l, &slot, r.a[0]), local_hour(l, &slot, r.a[2]));
            (a.min(z), a.max(z))
        })
        .filter(|&(a, z)| a < 30.0 && z > 20.0)
        .collect();
    assert!(crossing.is_empty(), "no segment of the line crosses the dark hours 20 to 30: {crossing:?}");
}

#[test]
fn a_bucket_that_only_touches_a_dark_band_joins_neither_neighbour() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 4_000, "V", Format::Integer);
    b.gap(H1936 + 1_003, Some(H1936 + 1_050), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings((0..=4_000).filter(|h| !(1_003..=1_050).contains(h)).map(|h| (H1936 + h, known(5))));
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 640.0, 240.0);
    let l = &d.layout;
    assert!(l.shift >= 1, "the band's start at 1,003 falls inside a drawing bucket: shift {}", l.shift);
    let crossing: Vec<(f64, f64)> = presented(&d)
        .into_iter()
        .filter(|(r, slot)| r.kind == kind::CAPSULE && in_data(slot))
        .map(|(r, slot)| {
            let (a, z) = (local_hour(l, &slot, r.a[0]), local_hour(l, &slot, r.a[2]));
            (a.min(z), a.max(z))
        })
        .filter(|&(a, z)| z > a && a < 1_050.0 && z > 1_003.0)
        .collect();
    assert!(crossing.is_empty(), "no segment joins a bucket that only touches the dark hours: {crossing:?}");
}

fn partly_two_buckets(seven: [i64; 2]) -> TimeChartModel {
    use widget_core::model::series::{Exact, Summary, flag};
    let held = |v: i64| Summary { first: v as f32, last: (v + 2) as f32, min: v as f32, max: (v + 2) as f32, flags: flag::VALUE | flag::EXACT | flag::ABSENT | flag::BREAK_AFTER, ..Summary::EMPTY };
    let exact = Some(Exact::new(0, vec![(seven[0], seven[0] + 2), (seven[1], seven[1] + 2)]));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 180, "Score", Format::Integer);
    b.partly(H1936, H1936 + 63).partly(H1936 + 64, H1936 + 127);
    b.line("7", who("Country 7", 7)).window(6, H1936, vec![held(seven[0]), held(seven[1])], exact, None).readings([(H1936 + 128, known(9))]);
    b.line("9", who("Country 9", 9)).readings([(H1936 + 150, known(4))]);
    b.build().unwrap().into_model()
}

#[test]
fn an_edge_only_key_preserves_the_tooltip_dates_of_adjacent_partial_buckets() {
    let kit = Kit::new();
    let m = partly_two_buckets([1, 10]);
    let span = |key: &str| match m.answer(&RowKey::from(key), H1936 + 80) {
        Some(crate::Answer::Held { first, last, .. }) => (first, last),
        other => panic!("{key}: {other:?}"),
    };
    assert_eq!(span("7"), (H1936 + 64, H1936 + 127), "country 7 answers for its own bucket");
    assert_eq!(span("9"), (H1936 + 64, H1936 + 127), "country 9, first seen at the edge, answers for the same bucket, not the two joined");
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let tip = crate::family::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 80)).unwrap();
    let hour = |name: &str| tip.rows.iter().find(|r| r.label == name).and_then(|r| r.hour);
    assert_eq!((tip.hour, hour("Country 7"), hour("Country 9")), (Some(H1936 + 80), None, None), "the card is dated at the guide's hour and neither summary row claims an hour of its own, never 0: {tip:?}");
}

#[test]
fn a_listed_country_with_a_missing_score_is_not_absent_where_recorded() {
    use widget_core::model::series::{Summary, flag};
    use widget_core::tooltip::TipValue;
    let kit = Kit::new();
    let listed = Summary { flags: flag::MISSING | flag::ABSENT | flag::BREAK_BEFORE | flag::BREAK_AFTER, ..Summary::EMPTY };
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 44, "Score", Format::Integer);
    b.partly(H1936, H1936 + 15);
    b.line("7", who("Country 7", 7)).window(4, H1936, vec![listed, listed], None, None).readings([(H1936 + 32, Value::NotRecorded(reason("the score was not read")))]);
    b.line("9", who("Country 9", 9)).readings([(H1936 + 40, known(4))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let tip = crate::family::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 2)).unwrap();
    let row = |name: &str| tip.rows.iter().find(|r| r.label == name).map(|r| r.value.clone()).unwrap();
    assert!(matches!(row("Country 7"), TipValue::NotRecorded), "a listed country with a missing score is never called absent: {:?}", row("Country 7"));
    assert_eq!(row("Country 9"), TipValue::NotRecorded, "an omitted country is absent where recorded");
}

#[test]
fn a_coverage_only_blindness_suppresses_the_head_and_end_label() {
    use widget_core::tooltip::TipValue;
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 12, "Score", Format::Integer);
    b.gap(H1936 + 10, None, crate::Darkness::Blind, "the score input was not read");
    b.line("A", who("A", 0)).readings([(H1936, known(4)), (H1936 + 9, known(5))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    assert_eq!(d.layout.lines[0].head, None, "a dark playhead draws no head dot");
    assert!(d.layout.labels.iter().all(|e| e.key.as_str() != "A"), "and no end label with a carried value");
    let legend = crate::family::tooltip(&m, &d.layout, &ChartTarget::Legend(RowKey::from("A"))).unwrap();
    assert!(matches!(&legend.rows[0].value, TipValue::NotRecorded), "the legend's last reading is the blindness: {:?}", legend.rows[0].value);
}

#[test]
fn adjacent_dark_kinds_blank_the_whole_drawing_bucket() {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 63, "Score", Format::Integer);
    b.gap(H1936 + 16, Some(H1936 + 23), crate::Darkness::Gap, "Game not running");
    b.gap(H1936 + 24, Some(H1936 + 31), crate::Darkness::Blind, "the score input was not read");
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 40, known(6))]);
    let m = b.build().unwrap().into_model();
    assert_eq!(m.darkness_over(16, 32), (true, true), "a bucket covered by a gap then a blindness is wholly dark");
    assert_eq!(m.darkness_over(16, 33), (true, false), "one lit hour more and it is not");
    assert_eq!(m.darkness_over(8, 32), (true, false), "nor with lit hours before");
}

#[test]
fn keyboard_inspection_announces_held_ranges_and_genuine_gaps_alone() {
    let kit = Kit::new();
    let m = partly_two_buckets([1, 10]);
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let down = Input::Key { nav: Nav::Down, mods: Mods::default(), time_ms: 0 };
    let s = ChartState { cursor: Some(H1936 + 80), ..ChartState::default() };
    let (_, said) = TimeChart::reduce(&m, &d.layout, &s, &down, &kit.cx());
    let range = widget_core::date::format_date_range(H1936 + 64, H1936 + 127);
    assert!(said.iter().any(|i| matches!(i, Intent::Announce(t) if t.contains(&range) && t.contains("10") && t.contains("12"))), "a held hour is announced with its bucket and range: {said:?}");
    const WHY: &str = "the score input was unavailable";
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 40, "Score", Format::Integer);
    b.gap(H1936 + 10, Some(H1936 + 19), crate::Darkness::Gap, WHY);
    b.gap(H1936 + 20, Some(H1936 + 29), crate::Darkness::Blind, WHY);
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 30, known(6))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let spoken = |hour: i32| {
        let s = ChartState { cursor: Some(hour), ..ChartState::default() };
        let (_, said) = TimeChart::reduce(&m, &d.layout, &s, &down, &kit.cx());
        said.into_iter().find_map(|i| if let Intent::Announce(t) = i { Some(t) } else { None }).unwrap()
    };
    let row = |hour: i32| crate::family::tooltip(&m, &d.layout, &ChartTarget::Hour(hour)).unwrap().rows[0].value.clone();
    let undated = |hour: i32, from: i32| spoken(hour).replace(&widget_core::date::format_date_time(from), "");
    let _ = undated;
    let gap = format!("{} \u{b7} {}", widget_core::body::STATE_NOT_RECORDED, widget_core::date::format_hour_span(H1936 + 10, H1936 + 19));
    assert!(spoken(H1936 + 12).ends_with(&gap) && !spoken(H1936 + 12).contains(WHY), "a gap is said as Recording gap with its hours: {}", spoken(H1936 + 12));
    assert_eq!(row(H1936 + 12), TipValue::Text(gap), "and its hour row says the same");
    assert!(!spoken(H1936 + 22).contains(WHY) && !spoken(H1936 + 22).contains(widget_core::body::STATE_NOT_RECORDED), "an hour read in part is no gap and says nothing about it: {}", spoken(H1936 + 22));
}

#[test]
fn a_held_stack_or_share_column_draws_the_composition_recorded_at_its_end_hour() {
    use widget_core::model::series::{Exact, Summary, flag};
    let kit = Kit::new();
    let held = |first: f32, last: f32, flags: u8| Summary { first, last, min: first.min(last), max: first.max(last), flags: flag::VALUE | flag::EXACT | flags, ..Summary::EMPTY };
    for share in [true, false] {
        let mut builder = if share { TimeChartBuilder::share(H1936, H1936 + 31, "Factories", Format::Integer) } else { TimeChartBuilder::stacked(H1936, H1936 + 31, "Factories", Format::Integer) };
        builder.line("A", who("A", 0)).window(4, H1936, vec![held(2.0, 6.0, 0), held(10.0, 10.0, flag::ABSENT | flag::BREAK_AFTER)], Some(Exact::new(0, vec![(2, 6), (10, 10)])), None);
        builder.line("B", who("B", 1)).window(4, H1936, vec![held(4.0, 4.0, 0), held(10.0, 10.0, flag::ABSENT | flag::BREAK_BEFORE)], Some(Exact::new(0, vec![(4, 4), (10, 10)])), None);
        let m = builder.build().unwrap().into_model();
        let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
        let shown: Vec<_> = TimeChart::drawn(&m, &d.layout).into_iter().filter(|x| x.fact == "column").map(|x| x.shown).collect();
        assert_eq!(shown, vec![widget_core::Shown::Exact], "share {share}: a part that changes or leaves inside a held column never withholds it");
        let scale = if share { 10.0 } else { 1.0 };
        let span = |fills: Vec<(f64, f64, f32, f32)>, from: f64| fills.into_iter().filter(|f| f.0 >= from - 1e-3 && f.0 < from + 16.0 - 1e-3).map(|f| ((f.3 * scale).round(), (f.2 * scale).round())).collect::<Vec<_>>();
        let (a, b) = (fills_of(&d, 0, &kit.cx()), fills_of(&d, 1, &kit.cx()));
        assert_eq!(span(a.clone(), 0.0), vec![(0.0, 6.0)], "share {share}: A ends the first column at 6, its end hour's reading");
        assert_eq!(span(b.clone(), 0.0), vec![(6.0, 10.0)], "share {share}: and B's 4 stacks on it");
        assert_eq!(span(a, 16.0), Vec::new(), "share {share}: A is absent at the second column's end hour, so it is not drawn there");
        assert_eq!(span(b, 16.0), vec![(0.0, 10.0)], "share {share}: and B holds the whole column alone");
    }
}

#[test]
fn a_dropped_gap_redraws_the_kept_stacked_columns_it_darkened() {
    let script = Script { form: 1, step: false, days: None, keys: vec!["L0".to_owned()], born: 1, readings: Vec::new(), gaps: Vec::new(), markers: Vec::new(), hour: 60_759_384, origin: 60_759_360, legend: None, end_labels: true };
    let edits = vec![(Edit::Seam(vec![None; 4]), Vec::new()), (Edit::Late(Some(G::V(-2))), Vec::new()), (Edit::GapBegin, Vec::new()), (Edit::DropGap, Vec::new())];
    let result = kept_case(script, &edits, false, (200.0, 140.0), 244_622_588_812_829_177);
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn quiet_and_sparse_steps_at_1500_lines_patch_only_changed_lines() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 240, "Strength", Format::Integer);
    b.step();
    for i in 0..1_500usize {
        let key = format!("K{i:04}");
        let base = 1_000 + (i as i64) * 13;
        if i == 0 {
            b.line(&key, who(&key, (i % 20) as u8)).readings([(H1936, known(base)), (H1936 + 168, known(base + 35)), (H1936 + 240, known(base + 50))]);
        } else {
            b.line(&key, who(&key, (i % 20) as u8)).readings([(H1936, known(base)), (H1936 + 168, known(base + 35))]);
        }
    }
    let mut m = b.build().unwrap();
    let subject = widget_core::body::Subject { subject: "countries".into(), things: "strength".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "Strength".into(), ..widget_core::FrameContent::default() };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, (512.0, 288.0));
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(m.clone(), None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let _ = panel.patch();

    let mut advance = |to_offset: i32, changes: &[(usize, i64)]| -> scene_marks::Patch {
        let mut st = m.step(H1936 + to_offset).unwrap();
        for &(i, v) in changes {
            st.reading(&format!("K{i:04}"), &known(v));
        }
        m.apply(&st.finish().unwrap()).unwrap();
        panel.set_model(m.clone(), None);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        panel.patch()
    };

    let p_quiet = advance(264, &[]);
    assert!(p_quiet.bytes() <= 4 * 1024 && p_quiet.records.len() <= 32 && p_quiet.slots.len() <= 32, "quiet step patched {} B ({} records, {} slots)", p_quiet.bytes(), p_quiet.records.len(), p_quiet.slots.len());

    let p_one = advance(288, &[(0, 1_080)]);
    assert!(p_one.bytes() <= 8 * 1024 && p_one.records.len() <= 40 && p_one.slots.len() <= 32, "1-line step across shift 0->1 patched {} B ({} records, {} slots)", p_one.bytes(), p_one.records.len(), p_one.slots.len());

    let _ = advance(528, &[]);
    let p_shift2 = advance(552, &[]);
    assert!(p_shift2.bytes() <= 4 * 1024 && p_shift2.records.len() <= 32 && p_shift2.slots.len() <= 32, "quiet step across shift 1->2 patched {} B ({} records, {} slots)", p_shift2.bytes(), p_shift2.records.len(), p_shift2.slots.len());

    let dense: Vec<(usize, i64)> = (0..1_500).map(|i| (i, 1_000 + (i as i64) * 13 + 70)).collect();
    let _ = advance(672, &dense);
    let p_after_dense = advance(696, &[]);
    assert!(p_after_dense.bytes() <= 4 * 1024 && p_after_dense.records.len() <= 32 && p_after_dense.slots.len() <= 32, "quiet step after dense frame patched {} B ({} records, {} slots)", p_after_dense.bytes(), p_after_dense.records.len(), p_after_dense.slots.len());

    let _ = advance(1_056, &[]);
    let p_shift3 = advance(1_080, &[]);
    assert!(p_shift3.bytes() <= 4 * 1024 && p_shift3.records.len() <= 32 && p_shift3.slots.len() <= 32, "quiet step across shift 2->3 patched {} B ({} records, {} slots)", p_shift3.bytes(), p_shift3.records.len(), p_shift3.slots.len());

    let _ = advance(1_088, &[(0, 1_100)]);
    let _ = advance(1_104, &[]);
    let held = windowed(&m, 4, H1936 + 1_024);
    let mut wm = widget_core::model::Valid::new(held).unwrap();
    let subject = widget_core::body::Subject { subject: "countries".into(), things: "strength".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "Strength".into(), ..widget_core::FrameContent::default() };
    let mut wpanel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, (512.0, 288.0));
    wpanel.set_body(widget_core::Body::Picture);
    wpanel.set_model(wm.clone(), None);
    wpanel.rebuild(&cx, Fades::NONE);
    wpanel.pose(&cx, &Clock::still(0.0));
    let _ = wpanel.patch();

    let st = wm.step(H1936 + 1_120).unwrap().finish().unwrap();
    wm.apply(&st).unwrap();
    wpanel.set_model(wm.clone(), None);
    wpanel.rebuild(&cx, Fades::NONE);
    wpanel.pose(&cx, &Clock::still(0.0));
    let wp_quiet = wpanel.patch();
    assert!(wp_quiet.bytes() <= 4 * 1024 && wp_quiet.records.len() <= 32 && wp_quiet.slots.len() <= 32, "windowed quiet step patched {} B ({} records, {} slots)", wp_quiet.bytes(), wp_quiet.records.len(), wp_quiet.slots.len());

    let mut st = wm.step(H1936 + 1_144).unwrap();
    st.reading("K0000", &known(1_120));
    wm.apply(&st.finish().unwrap()).unwrap();
    wpanel.set_model(wm.clone(), None);
    wpanel.rebuild(&cx, Fades::NONE);
    wpanel.pose(&cx, &Clock::still(0.0));
    let wp_one = wpanel.patch();
    assert!(wp_one.bytes() <= 8 * 1024 && wp_one.records.len() <= 40 && wp_one.slots.len() <= 32, "windowed 1-line step patched {} B ({} records, {} slots)", wp_one.bytes(), wp_one.records.len(), wp_one.slots.len());
}

#[test]
fn stacked_chart_draws_ceiling_line_unstacked_over_stack() {
    let kit = Kit::new();
    let end = H1936 + 48;
    let mut b = TimeChartBuilder::stacked(H1936, end, "Tension", Format::Integer);
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(30)), (end, known(70))]);
    b.line("B", who("Borelia", 1)).readings([(H1936, known(20)), (end, known(60))]);
    b.line("CAP", Who::named("Capped total", Paint::Role(scene_style::ColourRole::TextPrimary)).role(crate::Role::Ceiling))
        .readings([(H1936, known(50)), (end, known(100))]);
    let model = b.build().unwrap().into_model();
    let d = draw(&kit, &model, None, &ChartState { hover: Some(end), ..ChartState::default() }, 720.0, 320.0);
    assert!(d.layout.axis.hi >= 130.0, "axis includes stacked sum 70 + 60");
    let cap = d.layout.line(&RowKey::from("CAP")).unwrap();
    assert_eq!(cap.role, crate::Role::Ceiling);
    assert!(cap.head.is_some());
    assert_eq!(cap.opacity, 1.0);
    let hover = d.layout.hover.as_ref().unwrap();
    assert!(hover.dots.iter().any(|dot| dot.key == RowKey::from("CAP") && (dot.value - 100.0).abs() < 0.01));
    let shown = TimeChart::drawn(&model, &d.layout);
    assert!(shown.iter().any(|x| &*x.subject == "stack" && &*x.fact == "column"));
    assert!(shown.iter().any(|x| &*x.subject == "CAP" && &*x.fact == "history"));
}

#[test]
fn range_bands_and_thresholds_round_trip_and_draw() {
    let kit = Kit::new();
    let end = H1936 + 72;
    let mut b = TimeChartBuilder::lines(H1936, end, "Balance", Format::Integer);
    b.min(Fixed::integer(-100)).max(Fixed::integer(100));
    b.band(crate::RangeBand { min: Fixed::integer(-100), max: Fixed::integer(-30), label: Some("Left dominance".into()), paint: Some(Paint::Series(0)) });
    b.band(crate::RangeBand { min: Fixed::integer(-30), max: Fixed::integer(30), label: Some("Middle ground".into()), paint: None });
    b.band(crate::RangeBand { min: Fixed::integer(30), max: Fixed::integer(100), label: Some("Right dominance".into()), paint: Some(Paint::Series(1)) });
    b.threshold(crate::Threshold { value: Fixed::integer(-30), label: None, paint: None });
    b.threshold(crate::Threshold { value: Fixed::integer(0), label: Some("Centre".into()), paint: None });
    b.threshold(crate::Threshold { value: Fixed::integer(30), label: None, paint: None });
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(-10)), (end, known(45))]);
    let valid = b.build().unwrap();
    let bytes = valid.to_bytes();
    let decoded = widget_core::model::Valid::<TimeChartModel>::read(&bytes).unwrap();
    assert_eq!(decoded.spec().bands, valid.spec().bands);
    assert_eq!(decoded.spec().thresholds, valid.spec().thresholds);
    let d = draw(&kit, &decoded, None, &ChartState::default(), 720.0, 320.0);
    assert_eq!(d.layout.bands.len(), 3);
    assert_eq!(d.layout.thresholds.len(), 3);
    assert!(d.first.records.iter().any(|r| r.kind == kind::BAND));
    let names: Vec<&str> = d.layout.labels.iter().map(|e| e.full_name.as_str()).collect();
    assert_eq!(names, ["Right dominance"], "a lone line among named ranges is labelled by the range it ends in, beside its value");
    let compact = draw(&kit, &decoded, None, &ChartState::default(), 300.0, 200.0);
    assert!(compact.layout.bands.iter().all(|b| b.label.is_none()), "a compact plot drops its range captions: its end label names the range it is in");
    assert!(compact.layout.labels.iter().any(|e| e.full_name == "Right dominance"));

    let mut b = TimeChartBuilder::lines(H1936, end, "Balance", Format::Integer);
    b.min(Fixed::integer(-100)).max(Fixed::integer(100));
    b.band(crate::RangeBand { min: Fixed::integer(-100), max: Fixed::integer(-30), label: Some("Left dominance".into()), paint: Some(Paint::Series(0)) });
    b.band(crate::RangeBand { min: Fixed::integer(-100), max: Fixed::integer(-30), label: Some("Left resurgent".into()), paint: Some(Paint::Series(0)) });
    b.band(crate::RangeBand { min: Fixed::integer(-30), max: Fixed::integer(-27), label: Some("Left edge".into()), paint: None });
    b.band(crate::RangeBand { min: Fixed::integer(-27), max: Fixed::integer(100), label: Some("Rest".into()), paint: None });
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(-10)), (end, known(45))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 720.0, 320.0);
    let captions: Vec<&str> = d.layout.bands.iter().filter(|band| band.label.is_some()).filter_map(|band| band.label_text.as_deref()).collect();
    assert_eq!(captions, ["Left dominance", "Rest"], "each range shows one caption, and a caption that would overlap another or overflow its band is left out");
}

#[test]
fn marker_gaps_and_unrecorded_markers_draw_in_lane_without_blocking_series() {
    let kit = Kit::new();
    let end = H1936 + 48;
    let mut b = TimeChartBuilder::lines(H1936, end, "Stability", Format::Integer);
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(50)), (H1936 + 24, known(60)), (end, known(65))]);
    b.marker_gap(H1936, Some(H1936 + 12), crate::Darkness::Gap, "Markers were not recorded for these hours.");
    b.marker_value("m1", H1936 + 24, widget_core::TextValue::NotRecorded(reason("Name not recorded.")))
        .detail_value(widget_core::TextValue::Known(widget_core::value::Text::new("Event detail").unwrap()));
    let mut valid = b.build().unwrap();
    let mut step = valid.step(end + 24).unwrap();
    step.reading("A", &known(70));
    step.marker_gap_begins(end + 1, crate::Darkness::Gap, "Recorder paused marker capture.");
    step.marker_gap_ends(end + 12);
    step.marker_painted(
        "m2",
        end + 24,
        widget_core::TextValue::Known(widget_core::value::Text::new("Treaty signed").unwrap()),
        None,
        None,
        Some(Paint::Series(2)),
    );
    valid.apply(&step.finish().unwrap()).unwrap();
    let m = &*valid;
    assert_eq!(m.marker_gap_spans().len(), 2);
    assert_eq!(m.markers.len(), 2);
    let d = draw(&kit, m, None, &ChartState::default(), 720.0, 320.0);
    assert_eq!(d.layout.marker_gaps.len(), 2);
    assert!(d.layout.marker_lane.height() > 0.0);
    let gkey = d.layout.marker_gaps[0].key.clone();
    let gtip = TimeChart::tooltip(m, &d.layout, &ChartTarget::MarkerGap(gkey.clone()), None).unwrap();
    assert!(gtip.title.starts_with(widget_core::body::STATE_NOT_RECORDED), "{}", gtip.title);
    assert!(gtip.rows.is_empty());
    let mtip = TimeChart::tooltip(m, &d.layout, &ChartTarget::Marker(RowKey::from("m1")), None).unwrap();
    assert_eq!(mtip.title, widget_core::missing::BLANK_VALUE);
    assert_eq!(mtip.sub.as_deref(), Some("Event detail"));
    let shown = TimeChart::drawn(m, &d.layout);
    assert!(shown.iter().any(|x| &*x.subject == gkey.as_str() && &*x.fact == "marker gap" && x.shown == widget_core::Shown::Missing));
    assert!(shown.iter().any(|x| &*x.subject == "m1" && &*x.fact == "marker" && x.shown == widget_core::Shown::Missing));
}

#[test]
fn charts_deal_available_colours_and_each_hover_swatch_is_its_drawn_colour() {
    let kit = Kit::new();
    let cx = kit.cx();
    let apart = |a: scene_marks::Color, b: scene_marks::Color| scene_style::series_apart(scene_style::Srgb8::new(a.r(), a.g(), a.b()), scene_style::Srgb8::new(b.r(), b.g(), b.b()));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Wings", Format::Integer);
    b.legend(true);
    for (k, slot, v) in [("cas", 0, 1), ("tac", 0, 2), ("fighter", 2, 3), ("naval", 8, 4)] {
        b.line(k, who(k, slot)).readings([(H1936, known(v)), (H1936 + 100, known(v + 1))]);
    }
    let m = b.build().unwrap().into_model();
    let at = H1936 + 50;
    let d = draw(&kit, &m, None, &ChartState { hover: Some(at), ..ChartState::default() }, 600.0, 240.0);
    let drawn: Vec<(&str, scene_marks::Color, Option<(f32, f32)>)> = d.layout.lines.iter().map(|l| (l.key.as_str(), l.colour, l.dash)).collect();
    assert_eq!(drawn.len(), 4);
    for (n, (a, ca, da)) in drawn.iter().enumerate() {
        for (b, cb, db) in &drawn[n + 1..] {
            assert!(da != db || apart(*ca, *cb), "{a} and {b} are drawn alike: {drawn:?}");
        }
    }
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(at)).unwrap();
    for (key, colour, _) in &drawn {
        let row = tip.rows.iter().find(|r| r.label == *key).expect("the hover names each line");
        assert_eq!(row.swatch.map(|p| p.resolve(cx.tokens)), Some(*colour), "{key}'s hover swatch is its line's colour");
    }

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Many", Format::Integer);
    for k in 0..25i64 {
        b.line(&format!("l{k}"), who(&format!("Line {k}"), u8::try_from(k % 20).unwrap())).readings([(H1936, known(k)), (H1936 + 100, known(k + 1))]);
    }
    let many = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 900.0, 400.0);
    let looks: Vec<(scene_marks::Color, Option<(f32, f32)>)> = many.layout.lines.iter().map(|l| (l.colour, l.dash)).collect();
    assert_eq!(looks.len(), 25);
    assert!(looks.iter().all(|(_, dash)| dash.is_none()), "a crowded chart still reserves dashes for paired measures");

    let end = H1936 + 30 * 24;
    let mut b = TimeChartBuilder::lines(H1936, end, "Available", Format::Integer);
    b.step().split(true);
    b.line("GER", who("German Reich", 0)).readings([(H1936, known(100)), (end, known(100))]);
    for (k, (part, slot, v)) in [("Military", 0, 60), ("Naval", 0, 10), ("Civilian", 2, 20), ("Synthetic", 8, 10)].into_iter().enumerate() {
        b.line(&format!("GER~{k}"), who(part, slot).role(crate::Role::Part)).readings([(H1936, known(v)), (end, known(v))]);
    }
    let split = b.build().unwrap().into_model();
    let d = draw(&kit, &split, None, &ChartState::default(), 800.0, 320.0);
    let layers: Vec<(&str, scene_marks::Color)> = d.layout.panels.as_ref().expect("split panels").layers.iter().map(|l| (l.name.as_str(), l.colour)).collect();
    assert_eq!(layers.len(), 4, "{layers:?}");
    for (n, (a, ca)) in layers.iter().enumerate() {
        assert!(layers[n + 1..].iter().all(|(_, cb)| apart(*ca, *cb)), "{a} looks like another layer: {layers:?}");
    }
}

#[test]
fn an_event_marker_flag_stands_alone_on_the_axis_so_a_failed_one_carries_its_tag() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 24 * 60, "Tension", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(1)), (H1936 + 24 * 60, known(5))]);
    b.marker("war", H1936 + 24 * 30, "War declared").art(Art::missing("GER", widget_core::flag::NOT_RECORDED));
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 320.0);
    assert!(d.layout.markers.iter().any(|m| m.icon.is_some()), "the marker draws its picture: {:?}", d.layout.markers);
    let tag = scene_marks::Key::of(("tc", "marker-icon", "war")).child("art").child("tag");
    assert!(d.scene.painted_bounds(tag).is_some(), "a marker's flag has no name beside it, so its failed picture carries the tag");
}

#[test]
fn dense_bare_events_fold_into_counted_ticks_that_never_crowd() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 24 * 400, "Stability", Format::Integer);
    b.line("A", who("Stability", 0)).readings([(H1936, known(1)), (H1936 + 24 * 400, known(5))]);
    for i in 0..60 {
        b.marker(&format!("e{i}"), H1936 + 24 * (5 + i * 6), "An event");
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 330.0, 180.0);
    let ticks: Vec<&crate::layout::MarkerPlace> = d.layout.markers.iter().collect();
    assert!(ticks.len() < 60 && ticks.iter().map(|t| 1 + t.folded.len()).sum::<usize>() == 60, "dense events fold, and every event is shown or counted: {} kept", ticks.len());
    let st = &kit.styles.time_chart;
    let half = f32::midpoint(if d.layout.marker_lane.height() >= st.marker_lane { st.marker_tick } else { st.marker_tick_small }, 0.0);
    let gap = (st.marker_icon_gap - st.marker_icon).max(0.0);
    let drawn = |t: &crate::layout::MarkerPlace| {
        let x = d.layout.to_px(t.at);
        (x - half, x + half + t.count.as_ref().map_or(0.0, |c| gap + c.width))
    };
    for pair in ticks.windows(2) {
        assert!(drawn(pair[0]).1 <= drawn(pair[1]).0 + 0.5, "a kept tick and its count never run into the next: {:?} {:?}", drawn(pair[0]), drawn(pair[1]));
    }
    assert!(ticks.iter().any(|t| t.count.is_some()), "a tick standing for others says how many");
}

#[test]
fn crowded_event_markers_never_overlap_their_tags_and_fold_into_one_that_names_them_all() {
    let kit = Kit::new();
    let tags = ["GER", "ITA", "FRA", "SOV", "CUB", "MEX"];
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 24 * 60, "Tension", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(1)), (H1936 + 24 * 60, known(5))]);
    for (i, tag) in tags.iter().enumerate() {
        let day = i32::try_from(i).unwrap();
        b.marker(&format!("m{i}"), H1936 + 24 * (20 + day), &format!("{tag} acts")).art(Art::missing(*tag, widget_core::flag::NOT_RECORDED));
    }
    b.marker("tick", H1936 + 24 * 21, "A plain event");
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 320.0);
    assert!(!d.layout.markers.iter().any(|p| p.key.as_str() == "tick"), "a bare event inside a marker's room folds into it, never drawn over its count");
    let drawn: Vec<(usize, scene_marks::Rect)> = (0..tags.len()).filter_map(|i| d.scene.painted_bounds(scene_marks::Key::of(("tc", "marker-icon", format!("m{i}").as_str())).child("art").child("tag")).map(|(r, _)| (i, r))).collect();
    assert!(!drawn.is_empty() && drawn.len() < tags.len(), "markers too close for their tags fold: {drawn:?}");
    for (n, (a, ra)) in drawn.iter().enumerate() {
        for (b, rb) in &drawn[n + 1..] {
            assert!(ra.x1 <= rb.x0 || rb.x1 <= ra.x0, "the tags of markers {a} and {b} overlap: {ra:?} {rb:?}");
        }
    }
    let shown: Vec<&crate::layout::MarkerPlace> = d.layout.markers.iter().filter(|p| p.icon.is_some()).collect();
    let folded: usize = shown.iter().map(|p| p.folded.len()).sum();
    assert_eq!(shown.len() + folded, tags.len() + 1, "every event is either shown or counted in the marker it folds into");
    let crowded = shown.iter().find(|p| !p.folded.is_empty()).expect("a marker stands for the ones folded into it");
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Marker(crowded.key.clone())).unwrap();
    let named: Vec<&str> = tip.rows.iter().map(|r| r.label.as_str()).collect();
    for k in std::iter::once(&crowded.key).chain(&crowded.folded).filter(|k| k.as_str() != "tick") {
        let i: usize = k.as_str()[1..].parse().unwrap();
        assert!(named.iter().any(|n| n.starts_with(tags[i])), "the folded marker's hover names {}: {named:?}", tags[i]);
    }

    let end = H1936 + 24 * 60;
    let mut b = TimeChartBuilder::lines(H1936, end, "Stability", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(1)), (end, known(5))]);
    for (i, tag) in tags.iter().enumerate() {
        b.marker(&format!("e{i}"), end - i32::try_from(i).unwrap(), &format!("{tag} acts")).art(Art::missing(*tag, widget_core::flag::NOT_RECORDED));
    }
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 560.0, 300.0);
    let (lane, st) = (d.layout.marker_lane, &kit.styles.time_chart);
    for m in &d.layout.markers {
        let centre = d.layout.to_px(m.at);
        assert!(centre - st.marker_icon / 2.0 >= lane.x0 - 1e-3 && centre + st.marker_icon / 2.0 <= lane.x1 + 1e-3, "the events at the playhead draw their icon whole inside the strip: {centre} in {lane:?}");
        assert!(m.hit.x1 <= d.layout.body.x1 + 1e-3, "and a count beside it stays inside the widget, beside the end labels: {:?}", m.hit);
    }
}

#[test]
fn a_chart_of_paired_lines_says_what_its_dash_means_even_when_its_legend_folds_and_its_end_labels_have_room() {
    let kit = Kit::new();
    let st = &kit.styles.time_chart;
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Raids", Format::Integer);
    for (k, name) in ["Arvenia", "Belmar", "Cordia", "Dravia", "Estrel", "Falkmark", "Galdor", "Hesper", "Ilvany", "Jorrin", "Kessa", "Lunmark"].iter().enumerate() {
        let slot = u8::try_from(k).unwrap();
        b.line(&format!("{k}~0"), who(&format!("{name} \u{b7} Raids Made"), slot)).readings([(H1936, known(1)), (H1936 + 100, known(i64::from(slot) + 2))]);
        b.line(&format!("{k}~1"), who(&format!("{name} \u{b7} Raids Suffered"), slot).role(crate::Role::Comparison)).readings([(H1936, known(0)), (H1936 + 100, known(i64::from(slot)))]);
    }
    let m = b.build().unwrap().into_model();
    for (w, h) in [(560.0, 300.0), (1180.0, 640.0)] {
        let d = draw(&kit, &m, None, &ChartState::default(), w, h);
        let (rect, entries, _) = d.layout.legend.as_ref().expect("a chart of paired lines shows its key");
        let said: Vec<(&str, Option<(f32, f32)>)> = entries.iter().filter(|e| e.id.is_none()).map(|e| (e.label.as_str(), e.dash)).collect();
        assert_eq!(said, [("Raids Made", None), ("Raids Suffered", Some((st.paired_dash, st.paired_gap)))], "at {w}x{h}: {entries:?}");
        let places = widget_core::paint::legend_places(entries, *rect, None, d.layout.placed, &kit.cx());
        for (e, r) in entries.iter().zip(&places).filter(|(e, _)| e.id.is_none()) {
            assert!(r.y1 <= rect.y1 + 0.5 && r.x1 <= rect.x1 + 0.5 && r.height() > 0.0, "at {w}x{h}: the key {} is drawn inside the legend {rect:?}, not on a row it cuts: {r:?}", e.label);
        }
    }
    let narrow = draw(&kit, &m, None, &ChartState::default(), 300.0, 220.0);
    let dashed = |e: &crate::layout::EndLabel| matches!(e.sample, Some(crate::layout::Sample::Dashed(_)));
    let (solid, dash) = (narrow.layout.labels.iter().filter(|e| !dashed(e)).count(), narrow.layout.labels.iter().filter(|e| dashed(e)).count());
    assert!(solid.abs_diff(dash) <= 1 && solid + dash > 1, "the labels a short lane keeps are shared between the two measures, not all given to the larger: {solid} solid, {dash} dashed");

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Raids Launched and Lost", Format::Integer);
    b.line("A~0", who("Arvenia", 0)).readings([(H1936, known(1)), (H1936 + 100, known(3))]);
    b.line("A~1", who("Arvenia \u{b7} Lost", 0).role(crate::Role::Comparison)).readings([(H1936, known(0)), (H1936 + 100, known(1))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 560.0, 300.0);
    let (_, entries, _) = d.layout.legend.as_ref().unwrap();
    let said: Vec<&str> = entries.iter().filter(|e| e.id.is_none()).map(|e| e.label.as_str()).collect();
    assert_eq!(said, ["Lost"], "solid lines that name no measure of their own are not given the chart's: the key says only what the dash means");
}

#[test]
fn two_countries_the_game_paints_alike_keep_solid_lines_and_keys() {
    let kit = Kit::new();
    let recorded = |name: &str, rgb: u32| Who::named(name, Paint::Recorded(scene_marks::Color::hex(rgb)));
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "States", Format::Integer);
    b.legend(true);
    b.line("SOV", recorded("Soviet Union", 0x9b3a55)).readings([(H1936, known(150)), (H1936 + 100, known(200))]);
    b.line("RAJ", recorded("British Raj", 0x993c58)).readings([(H1936, known(40)), (H1936 + 100, known(45))]);
    b.line("BRA", recorded("Brazil", 0x2f8a3c)).readings([(H1936, known(44)), (H1936 + 100, known(44))]);
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 800.0, 300.0);
    assert!(d.layout.lines.iter().all(|line| line.dash.is_none()), "a country's colour cannot change its line style");
    let (_, entries, _) = d.layout.legend.as_ref().unwrap();
    assert!(entries.iter().all(|e| e.dash.is_none()));
    assert!(d.layout.labels.iter().all(|e| e.sample.is_none()));
}

#[test]
fn a_share_names_every_state_it_drew_in_view_and_says_since_when_one_state_has_held_the_whole() {
    let kit = Kit::new();
    let end = H1936 + 2_000 * 24;
    let calm = H1936 + 400 * 24;
    let mut b = TimeChartBuilder::share(H1936, end, "Supply health", Format::Integer);
    b.step().unit("Divisions");
    b.line("none", who("No Supply", 0)).readings([(H1936, known(1)), (H1936 + 200 * 24, known(0))]);
    b.line("strained", who("Strained", 1)).readings([(H1936, known(3)), (calm, known(0))]);
    b.line("in", who("In Supply", 2)).readings([(H1936, known(6)), (calm, known(10))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 560.0, 300.0);
    assert!(d.layout.legend.is_none(), "the end labels name every state, so there is no legend");
    let named: Vec<(&str, &str)> = d.layout.labels.iter().map(|e| (e.full_name.as_str(), e.drawn.as_str())).collect();
    for state in ["No Supply", "Strained", "In Supply"] {
        assert!(named.iter().any(|(n, _)| *n == state), "{state} drew in view and is named where the stack ends, at 0% if it holds none now: {named:?}");
    }
    let scope = crate::layout::foot(&m, &ChartState::default()).scope.map(|s| s.text()).unwrap_or_default();
    let since = widget_core::date::format_date(widget_core::date::clock(calm).unwrap());
    assert!(scope.ends_with(&format!("In Supply Since {since}")), "the foot says since when the whole has been in one state: {scope}");
    let mut b = TimeChartBuilder::share(H1936, end, "Supply health", Format::Integer);
    b.step().unit("Divisions");
    b.line("strained", who("Strained", 1)).readings((0..2_000).map(|d| (H1936 + d * 24, known(if d < 400 { 3 + i64::from(d % 2) } else { 0 }))));
    b.line("in", who("In Supply", 2)).readings((0..2_000).map(|d| (H1936 + d * 24, known(if d < 400 { 6 + i64::from(d % 3) } else { 10 }))));
    let long = b.build().unwrap().into_model();
    let scope = crate::layout::foot(&long, &ChartState::default()).scope.map(|s| s.text()).unwrap_or_default();
    assert!(scope.contains("In Supply Since"), "a long history whose early hours are folded into its prefix still says since when: {scope}");
    let mut b = TimeChartBuilder::share(H1936, end, "Supply health", Format::Integer);
    b.step().unit("Divisions");
    b.line("strained", who("Strained", 1)).readings([(H1936, known(3)), (end, known(1))]);
    b.line("in", who("In Supply", 2)).readings([(H1936, known(6)), (end, known(9))]);
    let mixed = b.build().unwrap().into_model();
    let scope = crate::layout::foot(&mixed, &ChartState::default()).scope.map(|s| s.text()).unwrap_or_default();
    assert!(!scope.contains("Since"), "a share that is not whole says no since: {scope}");

    let mut b = TimeChartBuilder::stacked(H1936, end, "Party Popularity", Format::Integer);
    b.ruled();
    b.line("dem", who("Democratic", 0)).readings([(H1936, known(60)), (end, known(10))]);
    b.line("fas", who("Fascist", 1)).readings([(H1936, known(40)), (end, known(90))]);
    b.marker("p1", H1936 + 10 * 24, "Democratic");
    b.marker("p2", H1936 + 900 * 24, "Fascist");
    let d = draw(&kit, &b.build().unwrap().into_model(), None, &ChartState::default(), 560.0, 300.0);
    let periods: Vec<&crate::layout::MarkerPlace> = d.layout.markers.iter().filter(|m| m.label.is_some()).collect();
    assert_eq!(periods.len(), 2, "each period is named");
    for m in periods {
        let k = scene_marks::Key::of(("tc", "marker-rule", m.key.as_str())).child("label");
        let (r, _) = d.scene.painted_bounds(k).expect("its name is painted");
        assert!(r.y1 <= d.layout.plot.y0 + 0.5, "a period's name sits in its strip above the plot, clear of the stack and the rules: {r:?} above {:?}", d.layout.plot);
        assert_eq!(m.ink, kit.cx().ink(kit.styles.time_chart.marker_label_ink), "in the label ink, never chosen against a fill it no longer sits on");
    }
}

#[test]
fn a_chart_whose_plot_cannot_carry_a_scale_is_a_named_readout() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Factories", Format::Integer);
    b.line("ESP", who("Spain", 0)).readings([(H1936, known(10)), (H1936 + 100, known(42))]);
    b.line("GER", who("German Reich", 1)).readings([(H1936, known(90)), (H1936 + 100, known(400))]);
    b.follow("ESP");
    let m = b.build().unwrap().into_model();
    let tall = draw(&kit, &m, None, &ChartState::default(), 560.0, 300.0);
    assert!(tall.layout.readout.is_none(), "a plot with room keeps its scale");
    let short = draw(&kit, &m, None, &ChartState::default(), 560.0, 60.0);
    let r = short.layout.readout.as_ref().expect("a plot too short for a scale becomes a readout");
    assert_eq!(glyphs(&r.figure), "42", "the followed country's latest figure");
    let said = glyphs(&r.said);
    assert!(said.contains("Spain") && said.contains("Factories"), "named by country and measure: {said}");
    let (_, intents) = TimeChart::reduce(&m, &short.layout, &ChartState::default(), &released(ChartTarget::Readout), &kit.cx());
    assert!(intents.is_empty(), "the figure itself has no expand action");
    assert!(short.scene.semantics().iter().any(|n| n.role == Role::Label && n.name == r.spoken));
    assert!(TimeChart::stops(&m, &short.layout).is_empty(), "tab cannot reach hidden chart controls");
    assert!(!TimeChart::wheels(&short.layout, short.layout.plot.centre()));
    let narrow = draw(&kit, &m, None, &ChartState::default(), 100.0, 60.0);
    let readout = narrow.layout.readout.as_ref().unwrap();
    assert!(readout.said.truncated);
    assert_eq!(TimeChart::tooltip(&m, &narrow.layout, &ChartTarget::Readout, None).unwrap().title, readout.spoken);
}

#[test]
fn the_pointers_date_chip_hides_no_year_but_its_own_and_leaves_the_end_chip_where_both_fit() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = power(hour(1942, 1, 4));
    for (w, h) in [(300.0, 200.0), (560.0, 300.0), (900.0, 300.0)] {
        for month in 1..=12u8 {
            for year in [1938, 1939, 1940] {
                let at = hour(year, month, 15);
                let d = draw(&kit, &m, None, &ChartState { hover: Some(at), ..ChartState::default() }, w, h);
                let l = &d.layout;
                let Some(chip) = l.hover.as_ref().and_then(|h| h.chip.as_ref()) else { continue };
                for (t, text) in l.time_ticks.iter().filter(|(t, _)| !l.tick_shown(t.hour)) {
                    let Some(label) = t.label.as_deref() else { continue };
                    let named = label.trim_start_matches('\'');
                    let own = widget_core::date::game_date(at).is_some_and(|d| d.year.to_string().ends_with(named));
                    assert!(own || !label.chars().all(|c| c.is_ascii_digit() || c == '\'') || text.is_none() || l.playhead_chip(&cx).is_some_and(|p| { let (a, b) = p.clearance(&cx); let x = l.to_px((t.hour - l.origin) as f32); x < b && x + text.as_ref().unwrap().width > a }), "at {w} px hovering {year}-{month} hides the {label} tick, a year the chip does not name: chip {:?}", chip.rect);
                }
                if let Some(end) = l.playhead.as_ref() {
                    let apart = end.rect.x1 + cx.styles.date_chip.clear <= chip.rect.x0 || chip.rect.x1 + cx.styles.date_chip.clear <= end.rect.x0;
                    assert_eq!(l.playhead_chip(&cx).is_some(), apart, "at {w} px hovering {year}-{month} shows the end chip exactly when the two chips do not overlap");
                }
            }
        }
    }
}

#[test]
fn a_compact_chart_names_two_years_beside_its_resting_date_chip() {
    let kit = Kit::new();
    let m = power(hour(1942, 1, 4));
    for w in (220..=420).step_by(20).map(|w| w as f32) {
        let l = draw(&kit, &m, None, &ChartState::default(), w, 200.0).layout;
        let years: Vec<&str> = l.time_ticks.iter().filter(|(t, _)| l.tick_shown(t.hour)).filter_map(|(t, _)| t.label.as_deref()).filter(|label| label.chars().all(|c| c.is_ascii_digit() || c == '\'')).collect();
        assert!(years.len() >= 2, "at {w} px the axis names two years beside its chip: {years:?}");
    }
}

#[test]
fn the_card_at_the_shown_hour_says_nothing_an_end_label_prints_though_its_reading_is_older() {
    let kit = Kit::new();
    let day = H1936 + 400 * 24;
    let shown = day + 19;
    let mut b = TimeChartBuilder::lines(H1936, shown, "Popularity", Format::Integer);
    b.line("dem", who("Democratic", 0)).readings([(H1936, known(80)), (day, known(84))]);
    b.line("fas", who("Fascist", 1)).readings([(H1936, known(12)), (day, known(9))]);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 320.0);
    let printed: Vec<String> = d.layout.labels.iter().filter(|e| !e.value.truncated && e.name.as_ref().is_some_and(|n| !n.truncated)).map(|e| e.full_name.clone()).collect();
    assert_eq!(printed.len(), 2, "both end labels print their name and value whole: {:?}", d.layout.labels.iter().map(|e| &e.full_name).collect::<Vec<_>>());
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(shown)).expect("a card at the shown hour");
    let said: Vec<String> = tip.lines().into_iter().map(|r| r.label).collect();
    assert!(said.iter().all(|label| !printed.contains(label)), "the card at the hour the chart shows repeats no figure its end labels print, though both were read {} hours before: {said:?}", shown - day);
}
