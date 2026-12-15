use widget_core::Resolve;
use std::sync::Arc;

use proptest::prelude::*;
use scene_marks::motion::nice_ceiling;
use scene_marks::{Corners, Fades, Point, Rect, Role, Scene};
use scene_style::{ColourRole, FamilyStyles, Mode, Scale, Theme, Tokens};
use widget_core::model::{Codec, Model, Paint, RowKey, Valid};
use widget_core::testing::MonoMeasure;
use widget_core::tooltip::TipValue;
use widget_core::value::{Bound, Direction, Reason};
use widget_core::{Art, Clock, Ctx, Family, Fixed, Format, NumberFormat, Out, Picture, Pose, Shown, Target, TextValue, Value};

use crate::layout::formatted;
use crate::layout::{SWATCH_LEFT, SWATCH_RIGHT};
use crate::ratio::Ratio;
use crate::{AxisChoice, BarTarget, Bars, BarsBuilder, BarsLayout, BarsModel, BarsState, BuildError, Form, Head, Mark, PartSpec, RatioTone, Readout, Side, Who};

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
        let theme = Theme::built_in(Mode::Dark);
        Kit { tokens: Tokens::resolve(theme, scale), styles: FamilyStyles::at(scale), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn canvas(kit: &Kit, w: f32, h: f32) -> Rect {
    let pad = kit.styles.bars.pad_x;
    Rect::new(pad, 0.0, w - pad, h)
}

fn known(v: i64) -> Value {
    Value::known(Fixed::integer(i128::from(v)))
}

fn tv(s: &str) -> TextValue {
    TextValue::from_option(Some(s), reason("no text"))
}

fn reason(r: &str) -> Reason {
    Reason::new(r).unwrap()
}

fn who(name: &str, slot: u8) -> Who {
    Who::named(name, Paint::Series(slot))
}

struct Drawn {
    layout: BarsLayout,
    scene: Scene,
    picture: Picture<BarTarget>,
    first_patch: scene_marks::Patch,
}

fn draw(kit: &Kit, model: &BarsModel, next: Option<&BarsModel>, state: &BarsState, body: Rect) -> Drawn {
    let cx = kit.cx();
    let layout = Bars::layout(model, next, state, body, &cx);
    let mut out = Out::new();
    Bars::marks(model, &layout, state, &cx, &mut out);
    let (build, picture) = out.finish();
    let mut scene = Scene::new();
    scene.reconcile(build, Fades::NONE);
    Pose::new().apply(&picture, &Clock::still(0.0), &kit.tokens, &mut scene);
    let first_patch = scene.patch();
    Drawn { layout, scene, picture, first_patch }
}

fn texts(l: &BarsLayout, key: &str) -> Vec<String> {
    let p = l.placed(&RowKey::from(key)).expect("row placed");
    p.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(glyph_string(text)) } else { None }).collect()
}

fn glyph_string(t: &scene_marks::ShapedText) -> String {
    t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

fn race_model() -> Valid<BarsModel> {
    let mut b = BarsBuilder::race(100, "Factories", Format::Integer);
    b.unit("Factories").axis(AxisChoice::On).scale_max(Fixed::integer(293));
    b.row("GER", who("German Reich", 0).art(Art::new("flag:GER", "GER")), known(293));
    b.row("USA", who("United States of America Long Name", 1), Value::partial(Fixed::integer(292), reason("1 state unread"), Bound::Partial));
    b.row("LUX", who("Luxembourg", 2), Value::Zero);
    b.row("TIB", who("Tibet", 3), Value::NotRecorded(reason("Country unread")));
    b.build().unwrap()
}

#[test]
fn race_rows_print_their_recorded_figures_and_missing_reads_as_missing() {
    let kit = Kit::new();
    let m = race_model();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 540.0, 260.0));
    assert_eq!(d.layout.visible.len(), 4);
    for (key, shown) in [("GER", Shown::Exact), ("USA", Shown::Exact), ("LUX", Shown::Exact), ("TIB", Shown::Missing)] {
        assert_eq!(shown_as(&m, &d.layout, key, "value"), Some(shown), "{key}");
    }
    assert!(!d.layout.visible.iter().flat_map(|p| texts(&d.layout, p.key.as_str())).any(|t| t == "1"), "no rank numbers unless ranked");
    let at = Point::new(100.0, d.layout.rows_top + 10.0);
    let hit = d.scene.hit(at).and_then(|k| d.picture.target(k));
    assert_eq!(hit, Some(Target::Body(BarTarget::Row(RowKey::from("GER")))));
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Row(RowKey::from("TIB"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.value == TipValue::NotRecorded("Country unread".into())));
    assert_eq!(d.picture.wants.art, vec![(Arc::<str>::from("flag:GER"), [20, 13])], "missing art asks for itself at its whole-pixel size and draws the named placeholder");
}

#[test]
fn every_figure_of_a_column_is_printed_in_one_form() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Damage", Format::Number(NumberFormat::new(2)));
    b.row("FRA", who("Free France", 0), Value::known(Fixed::new(1231, 2).unwrap()));
    b.row("POL", who("Polish Republic", 1), Value::known(Fixed::new(2, 2).unwrap()));
    b.row("GER", who("German Reich", 2), Value::Zero);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 540.0, 260.0));
    let drawn: Vec<Vec<String>> = ["FRA", "POL", "GER"].iter().map(|key| texts(&d.layout, key).into_iter().filter(|t| t.starts_with(|c: char| c.is_ascii_digit())).collect()).collect();
    assert_eq!(drawn, [vec!["12.31".to_owned()], vec!["0.02".to_owned()], vec!["0.00".to_owned()]], "a zero beside figures with two decimals is printed with two decimals too");
}

#[test]
fn a_race_of_countries_counts_its_top_and_its_total_says_it_covers_every_country() {
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.unit("Factories").top(2);
    for (slot, (tag, value)) in [("GER", 10), ("USA", 9), ("ITA", 8)].into_iter().enumerate() {
        let _ = b.row(tag, who(tag, u8::try_from(slot).unwrap()), known(value)).country(tag);
    }
    let m = b.build().unwrap();
    assert_eq!(crate::layout::foot(&m).scope.map(|s| s.text()).as_deref(), Some("Top 2 Of 3 Countries \u{b7} By Factories"), "the foot says how many countries the Top is drawn from");
    let mut summed = (*m).clone();
    summed.spec.0.total = Some(widget_core::frame::Total { value: known(27), format: Format::Integer, unit: Some("Factories".into()), out: None });
    let foot = crate::layout::foot(&summed);
    assert_eq!(foot.scope.map(|s| s.text()).as_deref(), Some("Top 2 Of 3 Countries"), "a unit is said once, in the Total");
    assert_eq!(foot.total.map(|t| t.of_all(foot.all).said()).as_deref(), Some("Total 27 Factories In All 3"), "the Total says it covers every country, not only the Top");
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.unit("Factories").top(2).follow("FRA");
    for (slot, (tag, value)) in [("GER", 10), ("USA", 9), ("ITA", 8), ("FRA", 7)].into_iter().enumerate() {
        let _ = b.row(tag, who(tag, u8::try_from(slot).unwrap()), known(value)).country(tag);
    }
    let kept = b.build().unwrap();
    let t = &kept.rows;
    let drawn: Vec<&str> = crate::layout::drawn_rows(t, &crate::layout::Cols::of(t), kept.spec.0.top, kept.spec.0.followed.as_ref()).into_iter().map(|i| t.rows()[i].key.as_str()).collect();
    assert_eq!((t.len(), drawn), (4, vec!["GER", "USA", "FRA"]), "the model keeps every row for a page to draw, and a tile draws the Top and the followed country");
    assert_eq!(crate::layout::foot(&kept).scope.map(|s| s.text()).as_deref(), Some("Top 2 Of 4 Countries \u{b7} By Factories"), "and the foot still counts it");
    assert_eq!(BarsModel::from_bytes(&kept.to_bytes()).unwrap(), *kept, "the count round-trips");
    use widget_core::frame::{COUNTRIES, Count, Phrase};
    let mut footed = (*kept).clone();
    let cut = Count { cut: widget_core::frame::Cut::Of, ..Count::new(74, Some(10), COUNTRIES, true) };
    footed.spec.0.foot = vec![widget_models::bars::top_by(10, "Losses"), widget_models::bars::chosen_by("Kills"), Phrase::ranked(None, "Aircraft"), Phrase::said("Every Theatre"), Phrase::Count(cut), Phrase::ShareOf("Ships".into()), Phrase::NotRecorded, Phrase::PartNotRecorded];
    assert_eq!(BarsModel::from_bytes(&footed.to_bytes()).unwrap(), footed, "a foot's phrases round-trip, each kept as what it is");
    let parts = [PartSpec::new("dd", "Destroyer", Paint::Series(0)), PartSpec::new("ss", "Submarine", Paint::Series(1))];
    let mut b = BarsBuilder::shares(1, "Ships", Format::Integer, &parts);
    b.counted().top(2);
    for (slot, (tag, value)) in [("USA", 460), ("ENG", 145), ("CHL", 74)].into_iter().enumerate() {
        let _ = b.share_row(tag, who(tag, u8::try_from(slot).unwrap()).art(Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag)), known(value), [(Arc::from("dd"), known(value - 10)), (Arc::from("ss"), known(10))]);
    }
    let mut mix = (*b.build().unwrap()).clone();
    mix.spec.0.total = Some(widget_core::frame::Total { value: known(679), format: Format::Integer, unit: Some("Ships".into()), out: None });
    let foot = crate::layout::foot(&mix);
    assert_eq!((foot.scope.map(|s| s.text()).as_deref(), foot.total.map(|t| t.of_all(foot.all).said()).as_deref()), (Some("Top 2 Of 3 Countries"), Some("Total 679 Ships In All 3")), "a mix of countries' ships counts its Top the same way, its rows known as countries by their flags where the view keys them by slot");
}

#[test]
fn a_warning_travels_with_the_model_and_is_never_drawn_above_the_rows() {
    let kit = Kit::new();
    let built = |warned: bool| {
        let mut b = BarsBuilder::race(100, "Factories", Format::Integer);
        if warned {
            b.warn("2 rows are withheld: their country is not known").warn("2 rows are withheld: their country is not known");
        }
        b.caption(tv("Factories"), None);
        b.row("GER", who("Gerlan", 0), known(293));
        b.build().unwrap()
    };
    let plain = built(false);
    let m = built(true);
    assert_eq!(&*m.spec.0.warnings, [Arc::<str>::from("2 rows are withheld: their country is not known")], "one line per distinct warning");
    let body = canvas(&kit, 540.0, 260.0);
    let d = draw(&kit, &m, None, &BarsState::default(), body);
    assert!(d.scene.semantics().iter().all(|n| n.role != Role::Alert && !n.name.contains("withheld")), "no notice line is drawn or spoken");
    let quiet = draw(&kit, &plain, None, &BarsState::default(), body);
    assert_eq!(d.layout.rows_top, quiet.layout.rows_top, "the rows start where they would with no warning");
    assert_eq!(Valid::<BarsModel>::read(&m.to_bytes()).unwrap(), m, "the warning travels with the model");
}

#[test]
fn a_missing_picture_is_a_placeholder_that_says_nothing_about_why() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Operatives", Format::Integer);
    b.row("a", who("Ash Vole", 0).art(Art::missing("Portrait", "No single character is linked")), known(3));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 540.0, 200.0));
    assert!(d.picture.wants.art.is_empty(), "a missing picture is never asked for");
    let p = d.layout.placed(&RowKey::from("a")).unwrap();
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Art { art, .. } if art.why_missing() == Some("No single character is linked"))), "it keeps its cell");
    assert!(!p.spoken.spoken.contains("picture not available"), "{}", p.spoken.spoken);
    let tip = crate::tooltip(&m, &d.layout, &crate::BarTarget::Row(RowKey::from("a"))).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Picture"), "{:?}", tip.rows);
}

#[test]
fn a_need_draws_a_target_tick_and_the_shortfall_in_the_negative_ink() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(5, "Fuel", Format::Integer);
    b.scale_max(Fixed::integer(191)).axis(AxisChoice::Off);
    b.row("navy", who("Navy", 4), known(31)).target(known(42)).readout(Readout { primary: tv("31 / 42 a day"), note: None, shortfall: Some(tv("\u{2212}11")) });
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 560.0, 140.0));
    let p = &d.layout.visible[0];
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Tick { .. })), "the need is a tick");
    let neg = kit.cx().ink(ColourRole::TextNegative);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Text { text, ink, .. } if glyph_string(text) == "\u{2212}11" && *ink == neg)));
}

#[test]
fn a_butterfly_heads_its_columns_paints_left_orange_and_right_blue_and_prints_values_at_the_outer_ends() {
    let kit = Kit::new();
    let cx = kit.cx();
    let one = Format::Decimal1;
    let mut b = BarsBuilder::butterfly(5, "Industry Received", "Industry Sent", one);
    b.name_header("Country").foot([widget_models::bars::top_by(10, "Industry Received")]).unit("Industry");
    b.sides_row("ETH", who("Ethiopia", 5), Value::known(Fixed::new(67815, 1).unwrap()), Value::Zero);
    b.sides_row("ITA", who("Italy", 2), known(1166), known(400));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 180.0));
    let l = &d.layout;
    let t = texts(l, "ETH");
    assert!(t.contains(&"0".to_owned()), "zero prints as 0");
    assert!(t.contains(&"6,781".to_owned()) && texts(l, "ITA").contains(&"1,166".to_owned()) && texts(l, "ITA").contains(&"400".to_owned()), "large and whole amounts use plain integers: {t:?} {:?}", texts(l, "ITA"));
    let bars = |key: &str| -> Vec<(usize, Corners, scene_marks::Color)> {
        l.placed(&RowKey::from(key)).unwrap().marks.iter().filter_map(|m| if let Mark::Bar { axis, corners, colour, .. } = m { Some((*axis, *corners, *colour)) } else { None }).collect()
    };
    assert_eq!(bars("ITA"), [(0, Corners::ROUND_LEFT, SWATCH_LEFT.resolve(cx.tokens)), (1, Corners::ROUND_RIGHT, SWATCH_RIGHT.resolve(cx.tokens))], "one colour per side, never the country's, rounded only at the outer ends");
    assert!(!l.visible.iter().flat_map(|p| &p.marks).any(|m| matches!(m, Mark::Outline { .. })), "no outlined or tinted side");
    assert!(l.caption.is_none() && l.head_rect.is_some(), "a head row, not a caption");
    let heads: Vec<(Option<Head>, Option<String>)> = l.heads.iter().map(|h| (h.head, h.text.as_ref().map(glyph_string))).collect();
    assert_eq!(heads, [(Some(Head::Name), Some("Country".into())), (Some(Head::Left), Some("Industry Received".into())), (Some(Head::Right), Some("Industry Sent".into()))]);
    assert_eq!(l.heads[1].swatch.map(|(_, c)| c), Some(SWATCH_LEFT.resolve(cx.tokens)), "each side's head carries its colour");
    let foot = crate::layout::foot(&m);
    assert_eq!(foot.scope.map(|s| s.text()).as_deref(), Some("Top 10 By Industry Received"), "the ranking basis goes to the frame's foot; the side heads already name the unit");
    let x_of = |key: &str, said: &str| {
        l.placed(&RowKey::from(key)).unwrap().marks.iter().find_map(|m| match m {
            Mark::Text { origin, text, .. } if glyph_string(text) == said => Some((origin.from.x, origin.from.x + text.width)),
            _ => None,
        })
    };
    assert!(x_of("ITA", "1,166").is_some_and(|(x, _)| x < l.geo.plot_left), "the left value sits outside the left bars: {:?}", texts(l, "ITA"));
    assert!(x_of("ITA", "400").is_some_and(|(x, _)| x > l.geo.plot_right), "the right value sits outside the right bars");
    let (Some((_, a)), Some((_, b))) = (x_of("ITA", "400"), x_of("ETH", "0")) else { panic!("right values drawn") };
    assert!((a - b).abs() < 1.0, "values sit in a column whose digits line up at the right, not at their bar's end: {a} {b}");
    let mut b = BarsBuilder::butterfly(5, "Industry Received", "Industry Sent", Format::Decimal1);
    b.name_header("Country").ratio(RatioTone::Neutral, 2);
    b.sides_row("ITA", who("Italy", 2), known(1166), known(400));
    let capped = b.build().unwrap();
    let page = layout_of(&kit, &capped, None, 1600.0, 180.0);
    let g = &page.geo;
    assert!(g.plot_right - g.plot_left <= kit.styles.bars.track_max_width + 0.5, "a page-wide butterfly keeps a reading width: {} px", g.plot_right - g.plot_left);
    assert!(g.pair_x - g.plot_right <= g.gap + 0.5 && g.readout_x - (g.pair_x + g.gutter_right) <= g.gap + 0.5, "its right figures and ratio stay beside the bars: {g:?}");
    let body = canvas(&kit, 1600.0, 180.0);
    let wide = page.natural.width.expect("a butterfly held to its reading width says how wide it is");
    assert!(wide >= g.readout_x + g.readout_w - body.x0 && wide < body.width() / 2.0, "its natural width is the capped content, not the page: {wide} of {}", body.width());
    assert_eq!(layout_of(&kit, &capped, None, 600.0, 180.0).natural.width, Some(wide), "one narrower than its reading width still wants it, so a column laid at its natural width keeps it");
}

#[test]
fn a_page_wide_race_keeps_its_bars_at_a_reading_length_with_each_figure_beside_its_bar() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    for (slot, (tag, value)) in [("GER", 564), ("USA", 520), ("ITA", 286)].into_iter().enumerate() {
        let _ = b.row(tag, who(tag, u8::try_from(slot).unwrap()), known(value)).country(tag);
    }
    let m = b.build().unwrap();
    let page = layout_of(&kit, &m, None, 1600.0, 200.0);
    let g = &page.geo;
    assert!(g.plot_right - g.plot_left <= kit.styles.bars.track_max_width + 0.5, "a race across a page keeps a reading length: {} px", g.plot_right - g.plot_left);
    assert!((g.right - g.plot_right - g.gutter_right).abs() < 0.5 && g.right < 800.0, "its figures keep their gutter beside the held bars, not at the page's edge: {g:?}");
    let body = canvas(&kit, 1600.0, 200.0);
    let wide = page.natural.width.expect("a race held to its reading length says how wide it is");
    assert!(wide < body.width() / 2.0 && wide >= g.right - body.x0, "so the room past its figures goes to a companion or a centred column: {wide}");
    let at = |w: f32| layout_of(&kit, &m, None, w, 200.0).natural.width;
    assert_eq!(at(wide + 2.0 * kit.styles.bars.pad_x), Some(wide), "laid at its natural width it wants the same width, so the plate never flips between a column and the whole");
    assert_eq!(at(400.0), Some(wide), "a tile narrower than its reading length still wants it");

    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.top(2);
    for (slot, (tag, value)) in [("GER", 564), ("USA", 520), ("ITA", 286), ("FRA", 120), ("JAP", 90)].into_iter().enumerate() {
        let _ = b.row(tag, who(tag, u8::try_from(slot).unwrap()), known(value)).country(tag);
    }
    let grown = layout_of(&kit, &b.build().unwrap(), None, 1600.0, 800.0);
    assert_eq!(grown.visible.len(), 5, "a page draws every row past the Top of 2");
    let rows = 5.0 * kit.styles.bars.row_height;
    assert!(!grown.natural.grows && grown.natural.height.is_some_and(|h| h >= rows), "and says the height they take, so its foot sits under its last row, never on it: {:?}", grown.natural);
}

#[test]
fn a_butterfly_ratio_divides_right_by_left_and_prints_in_the_row_ink_whichever_side_is_better() {
    assert_eq!(Ratio::of(&known(7), &known(2)).text(2), "0.29", "a ratio shows its nearest value");
    assert_eq!(Ratio::of(&known(2_569), &known(4_721)).text(2), "1.84", "1.8377 rounds to 1.84, not cut to 1.83");
    assert_eq!(Ratio::of(&known(200), &known(199)).text(2), "1.00", "0.995 rounds half up and keeps the widget's two places");
    assert_eq!(Ratio::of(&known(1_000), &known(1)).text(2), "<0.01", "a ratio nearer zero than the last place stays above zero");
    assert_eq!(Ratio::of(&known(4), &known(10)).text(2), "2.50", "every ratio of a column prints the same places, so they scan as one column");
    assert_eq!(Ratio::of(&known(4), &Value::Zero).text(2), "0.00", "a zero dealt is a figure in the same places");
    assert_eq!(Ratio::of(&known(1), &known(4_000)).text(2), "4,000", "a ratio past a thousand drops its places, as every rational figure does");
    assert_eq!(Ratio::of(&Value::Zero, &known(3)), Ratio::Undivided, "nothing on the left to divide by");
    assert_eq!(Ratio::of(&Value::Zero, &known(3)).text(2), widget_core::format::NOT_APPLICABLE_LABEL, "a ratio with nothing to divide by does not apply and says so, never the dash of a side not recorded");
    let at_least = |n: i64| Value::partial(Fixed::integer(i128::from(n)), reason("Air losses in hours the recording missed are not counted"), Bound::AtLeast);
    let bounded = Ratio::of(&at_least(34), &at_least(439));
    assert_eq!(bounded.text(2), "12.91", "a ratio of two known amounts is a figure even where they are lower bounds; the foot says the figures are");
    assert!(matches!(&bounded, Ratio::Bounded(_, why) if why.as_str() == "Air losses in hours the recording missed are not counted"), "and it keeps the reason for its hover: {bounded:?}");
    assert_eq!(Ratio::of(&known(4), &at_least(3)).text(2), "0.75", "one side a lower bound is a figure too");
    assert!(matches!(Ratio::of(&at_least(0), &known(3)), Ratio::Unknown(_)), "a lower bound of zero on the left is not known to be nothing to divide by");
    assert!(matches!(Ratio::of(&Value::NotRecorded(reason("gone")), &known(3)), Ratio::Unknown(_)), "a side not recorded at all gives no ratio");

    let kit = Kit::new();
    let cx = kit.cx();
    let st = &kit.styles.bars;
    let model = |tone: RatioTone| {
        let mut b = BarsBuilder::butterfly(1, "Own Losses", "Enemy Losses", Format::Integer);
        b.ratio(tone, 2);
        b.sides_row("up", who("Up", 0), known(4), known(10));
        b.sides_row("down", who("Down", 1), known(10), known(4));
        b.sides_row("none", who("None", 2), Value::Zero, known(3));
        b.build().unwrap()
    };
    let ink_of = |l: &BarsLayout, key: &str, said: &str| {
        l.placed(&RowKey::from(key)).unwrap().marks.iter().find_map(|m| match m {
            Mark::Text { text, ink, .. } if glyph_string(text) == said => Some(*ink),
            _ => None,
        })
    };
    let toned = model(RatioTone::HigherIsBetter);
    let l = layout_of(&kit, &toned, None, 640.0, 200.0);
    assert_eq!(ink_of(&l, "up", "2.50"), Some(cx.ink(st.primary_ink)), "a ratio carries no sign, so it is never toned, even where a higher one is better");
    assert_eq!(ink_of(&l, "down", "0.40"), Some(cx.ink(st.primary_ink)));
    assert!(ink_of(&l, "none", widget_core::format::NOT_APPLICABLE_LABEL).is_some(), "a zero left has nothing to divide by and prints None, never the dash of a side not recorded");
    assert_eq!(l.heads.last().map(|h| h.head), Some(Some(Head::Ratio)));
    assert_eq!(crate::ratio::named("Own Losses", "Enemy Losses"), "Enemy \u{f7} Own", "a ratio is named by the words that tell its sides apart, right over left");
    let tip = crate::tooltip(&toned, &l, &BarTarget::Side(RowKey::from("up"), Side::Right)).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Enemy \u{f7} Own" && r.value == TipValue::Figure("2.50".into())), "the hover names what the ratio divides: {:?}", tip.rows);
    assert!(l.placed(&RowKey::from("up")).unwrap().spoken.spoken.contains("Enemy \u{f7} Own 2.50"));
    let head = l.heads.iter().find(|h| h.head == Some(Head::Ratio)).unwrap();
    assert_eq!(head.name, "Enemy \u{f7} Own", "the ratio head is named by what it divides, whole on hover where it is cut");

    let neutral = model(RatioTone::Neutral);
    let l = layout_of(&kit, &neutral, None, 640.0, 200.0);
    assert_eq!(ink_of(&l, "up", "2.50"), Some(cx.ink(st.primary_ink)), "lend-lease has no better side, so no colour");
    assert_eq!(ink_of(&l, "down", "0.40"), Some(cx.ink(st.primary_ink)));

    let mut narrowest = None;
    for w in (120..=640).rev().step_by(10).map(|w| w as f32) {
        let l = layout_of(&kit, &toned, None, w, 200.0);
        assert!(!l.geo.show_pair || l.geo.show_readout, "at {w} px the side figures, which the hover repeats, drop before the ratio");
        if l.geo.show_readout && !l.geo.show_pair {
            narrowest.get_or_insert(w);
        }
    }
    assert!(narrowest.is_some(), "some width keeps the ratio with no figure columns");
    let short = layout_of(&kit, &toned, None, st.short_below - 20.0, 200.0);
    assert!(short.geo.show_readout && ink_of(&short, "up", "2.50").is_some(), "a small butterfly keeps its ratio, the widget's point");

    let two = Format::Number(NumberFormat::new(2));
    let mut b = BarsBuilder::butterfly(1, "Industry Received", "Industry Sent", two);
    b.name_header("Country").ratio(RatioTone::Neutral, 2);
    let hundredths = |v: i64| Value::known(Fixed::new(i128::from(v), 2).unwrap());
    b.sides_row("DEI", who("Dutch East Indies", 0), hundredths(8_000), hundredths(157_009));
    b.sides_row("WIDE", who("Wide", 1), hundredths(1), hundredths(1_098_414));
    b.sides_row("ZERO", who("Zero", 2), hundredths(4_000), Value::Zero);
    b.sides_row("UNDIVIDED", who("Undivided", 3), Value::Zero, hundredths(6_321));
    let lend = b.build().unwrap();
    for scale in [1.0f32, 1.5] {
        let kit = Kit::at(Scale::new(scale).unwrap());
        let l = layout_of(&kit, &lend, None, 900.0 * scale, 260.0 * scale);
        let ratio = l.heads.iter().find(|h| h.head == Some(Head::Ratio)).expect("a wide butterfly heads its ratio column");
        assert_eq!(ratio.text.as_ref().map(glyph_string), Some("Sent \u{f7} Received".to_owned()), "at {scale}x a wide butterfly heads its ratio column with what it divides, on one line");
        for w in [640.0, 560.0, 480.0, 360.0] {
            let l = layout_of(&kit, &lend, None, w * scale, 260.0 * scale);
            let ratio = l.heads.iter().find(|h| h.head == Some(Head::Ratio)).expect("a ratio column");
            let said = ratio.text.as_ref().map(glyph_string).unwrap_or_default();
            assert!(said == "Sent \u{f7} Received" || said == crate::ratio::RATIO && !ratio.whole, "at {w} px and {scale}x the head says what it divides on one line, or reads Ratio and names it on hover where the words would cost the names or figures: {said:?}");
        }
        for key in ["DEI", "WIDE", "ZERO", "UNDIVIDED"] {
            let spans: Vec<(String, f32, f32)> = l.placed(&RowKey::from(key)).unwrap().marks.iter().filter_map(|m| match m {
                Mark::Text { origin, text, .. } => Some((glyph_string(text), origin.from.x, origin.from.x + text.width)),
                _ => None,
            }).collect();
            let value = spans.iter().filter(|s| s.1 > l.geo.centre).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let readout = spans.iter().filter(|s| s.1 > value.1).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            assert!(value.2 + l.geo.gap <= readout.1, "at {scale}x {key}'s value {:?} runs into its ratio {:?}", value, readout);
            assert!(readout.1 >= l.geo.readout_x, "at {scale}x {key}'s ratio {:?} starts left of its column at {}", readout, l.geo.readout_x);
        }
    }
}

#[test]
fn a_butterfly_head_click_sorts_its_column_marks_the_head_and_a_second_click_reverses() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BarsBuilder::butterfly(1, "Taken", "Dealt", Format::Integer);
    b.name_header("Country").ratio(RatioTone::HigherIsBetter, 2).ordered_by(Head::Left);
    b.sides_row("B", who("Bravo", 0), known(30), known(3));
    b.sides_row("C", who("Charlie", 1), known(20), known(40));
    b.sides_row("A", who("Alpha", 2), known(10), known(5));
    let m = b.build().unwrap();
    let mut p = panel(&kit, (700.0, 240.0));
    p.set_model(m.clone(), None);
    p.rebuild(&cx, Fades::NONE);
    let shown = |p: &widget_core::Panel<Bars>| {
        let l = p.layout().expect("layout");
        let mut rows: Vec<(f32, String)> = l.visible.iter().map(|r| (r.top, r.key.as_str().to_owned())).collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.into_iter().map(|(_, k)| k).collect::<Vec<_>>()
    };
    let arrow = |p: &widget_core::Panel<Bars>| p.layout().expect("layout").heads.iter().find_map(|h| h.arrow.map(|(_, d)| (h.head, d)));
    assert_eq!(shown(&p), ["B", "C", "A"]);
    let tip = crate::tooltip(&m, p.layout().expect("layout"), &BarTarget::Row(RowKey::from("B"))).expect("a card");
    let printed = &p.layout().expect("layout").visible.iter().find(|r| r.key.as_str() == "B").expect("row").spoken.printed;
    assert!(tip.lines().is_empty() && tip.title_seen, "a butterfly row's card repeats neither its name, its two sides nor its ratio: {printed} against {:?}", tip.lines());
    assert_eq!(arrow(&p), Some((Some(Head::Left), Direction::Descending)), "the head the rows are ranked by carries the arrow");
    let heads = &p.layout().expect("layout").heads;
    let cue = |head: Head| heads.iter().find(|h| h.head == Some(head)).and_then(|h| h.cue).map(|(_, d)| d);
    assert_eq!((cue(Head::Right), cue(Head::Ratio)), (Some(Direction::Descending), Some(Direction::Descending)), "a sortable head with room keeps a cue for hover, pointing the way a first click sorts: {heads:?}");
    assert!(heads.iter().all(|h| h.arrow.is_none() || h.cue.is_none()), "a head carries its sort arrow or its cue, never both");
    let drawn_cues = |state: &BarsState| {
        let d = draw(&kit, &m, None, state, canvas(&kit, 700.0, 240.0));
        d.layout.heads.iter().enumerate().filter(|(k, _)| d.scene.painted_bounds(scene_marks::Key::of(("bars", "head cue", *k)).child("arrow-shaft")).is_some()).map(|(_, h)| h.head).collect::<Vec<_>>()
    };
    assert!(drawn_cues(&BarsState::default()).is_empty(), "at rest only the sorted head shows an arrow");
    let mut hovered = BarsState::default();
    hovered.list.hover = Some(BarTarget::Head(Head::Right));
    assert_eq!(drawn_cues(&hovered), [Some(Head::Right)], "a sortable head shows its arrow on hover");
    let at_rest: Vec<f32> = heads.iter().map(|h| h.x).collect();
    let click = |p: &mut widget_core::Panel<Bars>, head: Head| {
        let at = p.layout().expect("layout").heads.iter().find(|h| h.head == Some(head)).expect("head placed").rect.centre();
        let _ = p.press(&cx, at, widget_core::Button::Primary);
        assert!(p.release(&cx, at, widget_core::Button::Primary).is_empty(), "a head click sorts in place and asks the shell for nothing");
        p.rebuild(&cx, Fades::NONE);
    };
    click(&mut p, Head::Ratio);
    assert_eq!(p.layout().expect("layout").heads.iter().map(|h| h.x).collect::<Vec<_>>(), at_rest, "a head's words stay put when the sort moves to it");
    assert_eq!(shown(&p), ["C", "A", "B"], "by dealt over taken: 2.00, 0.50, 0.10");
    assert_eq!(arrow(&p), Some((Some(Head::Ratio), Direction::Descending)));
    click(&mut p, Head::Ratio);
    assert_eq!(shown(&p), ["B", "A", "C"], "a second click reverses");
    click(&mut p, Head::Name);
    assert_eq!(shown(&p), ["A", "B", "C"], "names sort A to Z first");
    assert_eq!(arrow(&p), Some((Some(Head::Name), Direction::Ascending)));
    assert_eq!(p.layout().expect("layout").heads.iter().map(|h| h.x).collect::<Vec<_>>(), at_rest, "a start-aligned head's arrow trails its words, so they stay put too");
    click(&mut p, Head::Right);
    assert_eq!(shown(&p), ["C", "A", "B"]);
    let l = p.layout().unwrap();
    assert_eq!(l.index_of(&m, &RowKey::from("C")), Some(0), "a row is found where it is shown");
    assert_eq!(l.row_rect(0).y0, l.rows_top, "and drawn there");
    assert_eq!(p.state().sort, Some((Head::Right, Direction::Descending)));
}

#[test]
fn a_shown_lower_bound_is_said_once_in_the_foot_and_never_on_a_row() {
    let kit = Kit::new();
    let cx = kit.cx();
    let gaps = "Bombing in hours the recording missed is not counted";
    let bound = |v: i64| Value::partial(Fixed::integer(i128::from(v)), reason(gaps), Bound::AtLeast);
    let butterfly = |second: Value, top: Option<u32>| {
        let mut b = BarsBuilder::butterfly(1, "Damage Suffered", "Damage Inflicted", Format::Integer);
        b.name_header("Country").ordered_by(Head::Right).foot([widget_models::bars::top_by(10, "Damage Inflicted")]);
        if let Some(n) = top {
            b.top(n);
        }
        b.sides_row("CZE", who("Protektorat", 0), known(3), known(84));
        b.sides_row("ENG", who("United Kingdom", 1), second, known(2));
        b.build().unwrap()
    };
    let drawn = |m: Valid<BarsModel>, size: (f32, f32)| {
        let mut p = panel(&kit, size);
        p.set_model(m, None);
        p.rebuild(&cx, Fades::NONE);
        p
    };
    let foot = |p: &widget_core::Panel<Bars>| p.semantics().into_iter().find(|n| n.key == scene_marks::Key::of(("frame", "scope", "said"))).map(|n| (n.name, n.value.map(|v| v.printed)));
    let mut bounded = drawn(butterfly(bound(84), None), (700.0, 240.0));
    assert_eq!(foot(&bounded), Some(("Top 10 By Damage Inflicted \u{b7} Part Not Recorded".to_owned(), Some(gaps.to_owned()))), "a shown lower bound is said once in the foot, with its reason on the foot's note");
    assert!(bounded.semantics().iter().all(|n| !n.name.contains('\u{2265}') && !n.name.contains("Part Not Recorded") || n.key == scene_marks::Key::of(("frame", "scope", "said"))), "the rows stay clean");
    let stated = foot(&bounded);
    bounded.set_footers(false);
    bounded.rebuild(&cx, Fades::NONE);
    assert_eq!(foot(&bounded), stated, "the header keeps both the warning and its reason available");
    let (dot, _) = bounded.scene().painted_bounds(scene_marks::Key::of(("frame", "scope", "dot"))).unwrap();
    let label = bounded.semantics().into_iter().find(|n| n.key == scene_marks::Key::of(("frame", "scope", "said"))).unwrap();
    for area in [label.bounds, dot] {
        bounded.pointer_move(&cx, area.centre());
        assert!(bounded.tooltip().and_then(|tip| tip.note).is_some_and(|note| note.contains(gaps)));
    }
    assert_eq!(foot(&drawn(butterfly(known(84), None), (700.0, 240.0))), Some(("Top 10 By Damage Inflicted".to_owned(), None)), "a foot whose figures are all whole says nothing more");
    assert_eq!(foot(&drawn(butterfly(bound(84), Some(1)), (700.0, 240.0))).map(|(name, _)| name), Some("Top 10 By Damage Inflicted".to_owned()), "a lower bound the top leaves out is not shown, so not said");
    let narrow = drawn(butterfly(bound(84), None), (180.0, 240.0));
    assert_eq!(foot(&narrow).map(|(name, _)| name), Some("Top 10 By Damage Inflicted \u{b7} Part Not Recorded".to_owned()), "a narrow foot still speaks the words");
    let dot = narrow.scene().painted().iter().any(|m| m.key == scene_marks::Key::of(("frame", "scope", "dot")));
    assert!(dot, "and marks them with the Total's dot where they do not fit");

    let unread = "This country is in no war at this hour";
    let dashed = drawn(butterfly(Value::NotRecorded(reason(unread)), None), (700.0, 240.0));
    assert_eq!(foot(&dashed), Some(("Top 10 By Damage Inflicted \u{b7} \u{2014} Not Recorded".to_owned(), Some(unread.to_owned()))), "a dash on a row is keyed in the same tile's foot, with its reason on the foot's note");
    let narrow = drawn(butterfly(Value::NotRecorded(reason(unread)), None), (180.0, 240.0));
    let key = narrow.scene().painted().iter().any(|m| m.key == scene_marks::Key::of(("frame", "scope", "key")));
    assert!(key, "a narrow foot cuts its own words before the key");
    assert_eq!(foot(&drawn(butterfly(Value::NotApplicable(reason(unread)), None), (700.0, 240.0))).map(|(name, _)| name), Some("Top 10 By Damage Inflicted".to_owned()), "a reading that does not apply is no dash, so nothing is keyed");
}

#[test]
fn a_narrow_butterfly_shortens_its_numbers_and_its_side_heads_to_the_words_that_tell_them_apart() {
    let kit = Kit::new();
    let st = &kit.styles.bars;
    let mut b = BarsBuilder::butterfly(1, "Casualties Taken", "Casualties Dealt", Format::Integer);
    b.name_header("Country").ratio(RatioTone::HigherIsBetter, 2).ordered_by(Head::Left).foot([widget_models::bars::top_by(10, "Casualties Taken")]).unit("Casualties");
    b.sides_row("JAP", who("Imperial Japan", 0), known(2_527_700), known(3_638_272));
    let m = b.build().unwrap();
    let wide = layout_of(&kit, &m, None, 640.0, 200.0);
    assert!(texts(&wide, "JAP").contains(&"2,527,700".to_owned()));
    let short = layout_of(&kit, &m, None, st.short_below - 40.0, 200.0);
    let t = texts(&short, "JAP");
    assert!(!t.iter().any(|s| s == "2.52M" || s == "2,527,700"), "where its figures would squeeze the bars under their least, the figures go to the hover before the names do: {t:?}");
    assert!(t.contains(&"Imperial Japan".to_owned()) && t.contains(&"1.44".to_owned()), "the name and the ratio stay: {t:?}");
    let card = |l: &crate::BarsLayout, side: Side| -> Vec<String> { crate::tooltip(&m, l, &BarTarget::Side(RowKey::from("JAP"), side)).unwrap().lines().into_iter().map(|r| r.value.printed().0).collect() };
    for (side, figure) in [(Side::Left, "2,527,700"), (Side::Right, "3,638,272")] {
        assert!(card(&short, side).iter().any(|said| said == figure), "a figure the narrow row leaves out is on its card: {:?}", card(&short, side));
        assert!(!card(&wide, side).iter().any(|said| said == figure), "and a figure the row draws is not: {:?}", card(&wide, side));
    }
    let sides: Vec<_> = short.heads.iter().filter(|h| matches!(h.head, Some(Head::Left | Head::Right))).map(|h| (h.text.as_ref().map(glyph_string), h.swatch.is_some(), h.name.clone())).collect();
    assert_eq!(sides, [(Some("Taken".into()), true, "Casualties Taken".into()), (Some("Dealt".into()), true, "Casualties Dealt".into())], "each side keeps its swatch and the word that tells it apart, and is named in full");
    assert_eq!(crate::tooltip(&m, &short, &BarTarget::Head(Head::Left)).map(|t| t.title), Some("Casualties Taken".to_owned()), "a shortened head gives its full name on hover");
    assert_eq!(crate::tooltip(&m, &wide, &BarTarget::Head(Head::Left)), None, "a head drawn whole needs no hover");
    let tiny = layout_of(&kit, &m, None, 150.0, 200.0);
    assert!(tiny.heads.iter().filter(|h| matches!(h.head, Some(Head::Left | Head::Right))).all(|h| h.text.as_ref().is_none_or(|t| ["Taken", "Dealt", "Casualties Taken", "Casualties Dealt"].contains(&glyph_string(t).as_str()))), "a head too narrow for a whole word drops the word, never cuts it");
    assert_eq!(crate::layout::foot(&m).scope.map(|s| s.text()).as_deref(), Some("Top 10 By Casualties Taken"), "the foot keeps the ranking basis at every width");
}

#[test]
fn a_balance_bar_is_green_above_zero_and_red_below_with_net_in_and_out_heads() {
    let kit = Kit::new();
    let cx = kit.cx();
    let st = &kit.styles.bars;
    let mut b = BarsBuilder::net(1, "Net", Format::Number(NumberFormat::new(2).signed()), ("In", "Out"), Format::Number(NumberFormat::new(2)));
    b.name_header("Resource").bar_header("Surplus Or Shortage", "Balance").balance().foot([widget_core::frame::Phrase::said("1 Short")]).unit("Units Per Day");
    b.row("oil", who("Oil", 0), known(224)).in_out(known(1122), known(898));
    b.row("steel", who("Steel", 1), known(-6)).in_out(known(10), known(16));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 640.0, 260.0);
    let fill = |key: &str| l.placed(&RowKey::from(key)).unwrap().marks.iter().find_map(|m| if let Mark::Bar { colour, .. } = m { Some(*colour) } else { None });
    assert_eq!((fill("oil"), fill("steel")), (Some(cx.ink(st.surplus_mark)), Some(cx.ink(st.shortage_mark))));
    let heads: Vec<String> = l.heads.iter().filter_map(|h| h.text.as_ref().map(glyph_string)).collect();
    assert_eq!(heads, ["Resource", "Surplus Or Shortage", "Net", "In", "Out"]);
    assert!(texts(&l, "oil").iter().any(|t| t == "1,122") && texts(&l, "oil").iter().any(|t| t == "+224"), "{:?}", texts(&l, "oil"));
    assert_eq!(l.row_height, st.row_height, "one line a row");
    let narrow = layout_of(&kit, &m, None, st.columns_below - 20.0, 260.0);
    let heads: Vec<String> = narrow.heads.iter().filter_map(|h| h.text.as_ref().map(glyph_string)).collect();
    assert_eq!(heads, ["Resource", "Surplus Or Shortage", "Net"], "In and Out drop below the columns width");
    let short = layout_of(&kit, &m, None, st.short_below - 20.0, 260.0);
    assert!(short.heads.iter().filter_map(|h| h.text.as_ref().map(glyph_string)).any(|t| t == "Balance"), "a short head when small");
    let mut b = BarsBuilder::net(1, "Net", Format::Number(NumberFormat::new(2).signed()), ("In", "Out"), Format::Number(NumberFormat::new(2)));
    b.name_header("Resource").bar_header("Surplus Or Shortage", "Balance").balance().unit("Units Per Day");
    b.row("steel", who("Steel", 0), known(-11)).in_out(known(10), known(21));
    b.row("aluminium", who("Aluminium", 1), known(-1)).in_out(known(4), known(5));
    let few = b.build().unwrap();
    for w in (200..=320).step_by(10).map(|w| w as f32) {
        let l = layout_of(&kit, &few, None, w, 260.0);
        let drawn: Vec<(String, f32, f32)> = l.heads.iter().filter_map(|h| h.text.as_ref().filter(|t| !t.glyphs.is_empty()).map(|t| (glyph_string(t), h.x, h.x + t.width))).collect();
        let bar = drawn.iter().skip(1).find(|(t, ..)| t != "Net");
        assert!(bar.is_none_or(|(t, ..)| ["Surplus Or Shortage", "Balance"].contains(&t.as_str())), "at {w} px the bars' heading is whole or not drawn: {drawn:?}");
        assert!(bar.is_some(), "at {w} px the bars' heading is dropped while it fits between its neighbours: {drawn:?}");
        for (i, a) in drawn.iter().enumerate() {
            for b in &drawn[i + 1..] {
                assert!(a.2 <= b.1 || b.2 <= a.1, "at {w} px the headings {a:?} and {b:?} overlap");
            }
        }
    }
}

#[test]
fn both_sides_of_a_two_sided_tooltip_keep_partial_values_and_reasons_and_no_extra_digits() {
    let kit = Kit::new();
    let mut b = BarsBuilder::butterfly(7, "Left", "Right", Format::Decimal1);
    let l = Value::partial(Fixed::new(172_468, 4).unwrap(), reason("Left coverage missing"), Bound::Partial);
    let r = Value::partial(Fixed::new(318_642, 4).unwrap(), reason("Right coverage missing"), Bound::Partial);
    b.sides_row("A01", who("A01", 0), l.clone(), r);
    let m = b.build().unwrap();
    assert_eq!(formatted(&l, &Format::Decimal1).drawn, "17.2");
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 180.0));
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Side(RowKey::from("A01"), Side::Left)).unwrap();
    let got: Vec<TipValue> = tip.rows.iter().map(|r| r.value.clone()).collect();
    assert_eq!(
        got,
        vec![
            TipValue::Partial { figure: "17.2".into(), reason: "Left coverage missing".into(), bound: Bound::Partial },
            TipValue::Partial { figure: "31.8".into(), reason: "Right coverage missing".into(), bound: Bound::Partial },
        ],
        "each side prints as the widget does, at the measure's own decimals, and adds no further digits"
    );
    let lines: Vec<(String, String)> = tip.lines().into_iter().map(|row| (row.label, row.value.printed().0)).collect();
    let sides = format!("{}, {}", tip.rows[0].label, tip.rows[1].label);
    assert_eq!(lines, [(widget_core::tooltip::State::Partial.words().to_owned(), sides)], "the row prints both sides whole, so the card says only their shared state, once, and no reason sentence");
}

fn share_model(parts_b: Value) -> Valid<BarsModel> {
    let parts = [PartSpec::new("axis", "Axis", Paint::Series(0)), PartSpec::new("comintern", "Comintern", Paint::Series(5))];
    let mut b = BarsBuilder::shares(9, "Air wings", Format::Integer, &parts);
    b.share_row("reg:poland", who("Ostmark Gulf", 1), known(100), [(Arc::from("axis"), known(59)), (Arc::from("comintern"), parts_b)]).readout(Readout::of(tv("90 air wings")));
    b.share_row("reg:atlantic", who("Kesprais Ridge", 2), Value::NotRecorded(reason("Air region unread")), []);
    b.build().unwrap()
}

#[test]
fn share_rows_label_parts_with_their_share_and_drop_the_count_column_when_small() {
    let kit = Kit::new();
    let m = share_model(known(41));
    let wide = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 680.0, 220.0));
    assert!(wide.layout.geo.show_readout);
    assert_eq!(shown_as(&m, &wide.layout, "reg:poland", "part:axis share"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &wide.layout, "reg:poland", "readout"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &wide.layout, "reg:atlantic", "whole"), Some(Shown::Missing));
    let narrow = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 320.0, 220.0));
    assert!(narrow.layout.geo.show_readout, "the result stays at the smallest tile, directly after its bar");
    assert!(narrow.layout.geo.readout_x - narrow.layout.geo.plot_right <= kit.styles.bars.name_gap + 0.5, "with no gap wider than the bars keep between columns: {:?}", narrow.layout.geo);
    let tiny = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 200.0, 220.0));
    assert!(!tiny.layout.geo.show_readout, "it drops to the tooltip only where the bars would lose their least");
    assert_eq!(shown_as(&m, &tiny.layout, "reg:poland", "readout"), None);
    assert_eq!(wide.layout.legend.as_ref().map(|(_, e)| e.len()), Some(2));

    let parts = [PartSpec::new("allies", "Allies", Paint::Series(0)), PartSpec::new("enemies", "Enemies", Paint::Series(1))];
    let mut b = BarsBuilder::shares(9, "Air superiority score", Format::Integer, &parts);
    b.readout_header("State");
    b.share_row("reg:england", who("Southern England", 1), known(100), [(Arc::from("allies"), known(100)), (Arc::from("enemies"), Value::Zero)]).readout(Readout::of(tv("Allies: Air Superiority")));
    let long = b.build().unwrap();
    for width in [520.0, 680.0] {
        let d = draw(&kit, &long, None, &BarsState::default(), canvas(&kit, width, 220.0));
        let said = texts(&d.layout, "reg:england");
        assert!(said.contains(&"Allies: Air Superiority".to_owned()), "at {width} px the bar gives up length before the state is cut: {said:?}");
    }
    let mut b = BarsBuilder::shares(9, "Air superiority score", Format::Integer, &parts);
    b.readout_header("State");
    b.share_row("reg:england", who("Southern England", 1), known(100), [(Arc::from("allies"), known(60)), (Arc::from("enemies"), known(40))]).readout(Readout::of(tv("Allies / Comintern: Air Superiority 18 air wings")));
    let wordy = b.build().unwrap();
    for width in [400.0f32, 520.0, 680.0] {
        let l = layout_of(&kit, &wordy, None, width, 220.0);
        let cap = kit.styles.bars.readout_max.min((kit.styles.bars.readout_max_ratio * width).round());
        assert!(!l.geo.show_readout || l.geo.readout_w <= cap + 0.5, "at {width} px a long state takes at most what a race's readout may: {} > {cap}", l.geo.readout_w);
    }
    let state = tip_of(&long, "reg:england", BarTarget::Row(RowKey::from("reg:england")));
    assert!(state.rows.iter().any(|r| r.label == "State" && r.value == TipValue::Text("Allies: Air Superiority".into())), "the hover names a readout by its column's heading: {:?}", state.rows);
    let unheaded = tip_of(&m, "reg:poland", BarTarget::Row(RowKey::from("reg:poland")));
    assert!(unheaded.rows.iter().all(|r| r.label != crate::col::READOUT), "a readout is never labelled with its key: {:?}", unheaded.rows);
    assert!(unheaded.rows.iter().any(|r| r.value == TipValue::Text("90 air wings".into())), "and still shows: {:?}", unheaded.rows);
}

#[test]
fn a_mix_folds_its_smallest_parts_into_other_ends_each_row_with_its_total_and_scales_by_count_when_asked() {
    let kit = Kit::new();
    let counts = [40, 30, 20, 15, 10, 8, 6, 1, 2];
    let parts: Vec<PartSpec> = (0..counts.len()).map(|k| PartSpec::new(format!("p{k}"), format!("Part {k}"), Paint::Series(u8::try_from(k).unwrap()))).collect();
    let model = |build: &dyn Fn(&mut BarsBuilder)| {
        let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &parts);
        for (key, halved) in [("big", 1), ("small", 2)] {
            let values: Vec<(Arc<str>, Value)> = counts.iter().enumerate().map(|(k, &n)| (Arc::from(format!("p{k}")), known(n / halved))).collect();
            let whole = counts.iter().map(|&n| n / halved).sum::<i64>();
            b.share_row(key, who(key, 0), known(whole), values);
        }
        build(&mut b);
        b.build().unwrap()
    };
    let shares = model(&|_| {});
    let l = layout_of(&kit, &shares, None, 640.0, 300.0);
    let legend: Vec<String> = l.legend.as_ref().unwrap().1.iter().map(|e| e.label.clone()).collect();
    assert_eq!(legend, ["Part 0", "Part 1", "Part 2", "Part 3", "Part 4", "Part 5", "Part 6", "Other"], "the seven largest keep their colour, the rest are Other");
    assert!(l.legend.as_ref().unwrap().0.y1 <= l.rows_top, "the legend sits above the rows");
    assert_eq!(crate::layout::foot(&shares).scope, None, "no unit was given");
    let texts = |p: &crate::Placed| p.marks.iter().filter_map(|m| if let Mark::Text { text, .. } = m { Some(glyph_string(text)) } else { None }).collect::<Vec<_>>();
    assert!(texts(&l.visible[0]).contains(&"132".to_owned()), "the row ends with its total: {:?}", texts(&l.visible[0]));
    assert!(texts(&l.visible[0]).iter().any(|t| t.ends_with('%')), "a wide segment shows its share");
    let tip = crate::tooltip(&shares, &l, &BarTarget::Row(RowKey::from("big"))).unwrap();
    let other = tip.lines().into_iter().find(|r| r.label == "Other").expect("Other is one part in the hover");
    assert!(matches!(&other.value, TipValue::Figure(f) if f.starts_with("3 (")), "a share the narrow segment does not print stays beside its count: {other:?}");
    let reach = |l: &BarsLayout, i: usize| bar_rects(&l.visible[i]).iter().map(|r| r.from.x1).fold(0.0, f32::max);
    assert_eq!((reach(&l, 0), reach(&l, 1)), (1.0, 1.0), "as shares every bar fills the track");
    let counted = model(&|b| {
        b.counted().unlabelled().unit("Battalions");
    });
    let l = layout_of(&kit, &counted, None, 640.0, 300.0);
    assert_eq!((reach(&l, 0), reach(&l, 1)), (132.0, 65.0), "as counts each bar is as long as its total");
    assert!(!texts(&l.visible[0]).iter().any(|t| t.ends_with('%')), "labels on bars are off");
    assert_eq!(crate::layout::foot(&counted).scope.map(|s| s.text()).as_deref(), Some("Battalions"), "counts without a whole name their unit in the foot");
    let shared = model(&|b| {
        b.unit("Battalions");
    });
    assert_eq!(crate::layout::foot(&shared).scope.map(|s| s.text()).as_deref(), Some("Share Of Battalions"));
    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &parts[..2]);
    b.share_row("huge", who("huge", 0), known(2_960_400), [(Arc::from("p0"), known(2_000_000)), (Arc::from("p1"), known(960_400))]);
    let huge = b.build().unwrap();
    assert!(texts(&layout_of(&kit, &huge, None, 640.0, 300.0).visible[0]).contains(&"2,960,400".to_owned()), "a wide mix ends each row with its exact total");
    let narrow = layout_of(&kit, &huge, None, 340.0, 300.0);
    assert!(texts(&narrow.visible[0]).contains(&"2.96M".to_owned()), "a narrow mix keeps the row-end total as a compact figure: {:?}", texts(&narrow.visible[0]));
    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &parts[..2]);
    b.share_row("none", who("none", 0), known(0), [(Arc::from("p0"), known(0)), (Arc::from("p1"), known(0))]);
    b.share_row("unsplit", who("unsplit", 1), known(0), []);
    let zero = layout_of(&kit, &b.build().unwrap(), None, 640.0, 300.0);
    for row in &zero.visible {
        let bars = row.marks.iter().filter(|m| matches!(m, Mark::Bar { .. })).count();
        assert_eq!(bars, 0, "a whole of zero draws no bar, never a full-width track that reads as all of it: {:?}", row.key);
        assert!(texts(row).contains(&"0".to_owned()), "and still says its 0: {:?}", texts(row));
    }
}

#[test]
fn a_part_above_zero_keeps_the_bars_least_length_and_its_larger_siblings_give_it_way() {
    let kit = Kit::new();
    let st = &kit.styles.bars;
    let parts = [PartSpec::new("cap", "Capital Ships", Paint::Series(0)), PartSpec::new("scr", "Screen Ships", Paint::Series(1)), PartSpec::new("none", "Other Ships", Paint::Series(2))];
    let split = [(Arc::from("cap"), known(2)), (Arc::from("scr"), known(998)), (Arc::from("none"), Value::Zero)];
    let mut b = BarsBuilder::shares(1, "Ships", Format::Integer, &parts);
    b.share_row("JAP", who("Imperial Japan", 0), known(1000), split.clone());
    let shares = b.build().unwrap();
    let mut b = BarsBuilder::race_with_parts(1, "Ships", Format::Integer, &parts);
    b.row("JAP", who("Imperial Japan", 0), known(1000)).parts(split);
    b.row("SPR", who("Nationalist Spain", 1), known(900));
    let race = b.build().unwrap();
    for (form, m) in [("share", &shares), ("race", &race)] {
        let l = layout_of(&kit, m, None, 600.0, 200.0);
        let scale = l.axes[0].scale();
        let row = l.placed(&RowKey::from("JAP")).unwrap();
        let widths: Vec<f32> = bar_rects(row).iter().map(|r| r.from.width() * scale).collect();
        assert_eq!(widths.len(), 2, "{form}: a part at zero draws nothing: {widths:?}");
        assert!(widths[0] >= st.min_bar - 1e-3, "{form}: 0.2% keeps a visible segment of the least length after its separator, not a sliver: {widths:?}");
        let whole = bar_rects(row).iter().map(|r| r.from.x1).fold(0.0f32, f32::max) * scale;
        assert!((whole - widths.iter().sum::<f32>() - st.segment_gap).abs() < 0.5, "{form}: the bar keeps its length, its larger part giving way: {widths:?} in {whole}");
    }
}

#[test]
fn a_name_too_long_for_its_column_wraps_onto_a_second_line_and_its_row_grows_to_hold_it() {
    let kit = Kit::new();
    let long = "Greater East-Asian Co-Prosperity Sphere";
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.sorted(Direction::Descending).ranked();
    for (k, name, v) in [("ALL", "Allies", 1185), ("AXI", "Axis", 1135), ("COM", "Comintern", 313), ("GEA", long, 5)] {
        b.row(k, Who::named(name, Paint::Series(0)), known(v));
    }
    let m = b.build().unwrap();
    let wide = layout_of(&kit, &m, None, 640.0, 260.0);
    let height = |l: &BarsLayout, key: &str| l.placed(&RowKey::from(key)).unwrap().height;
    assert_eq!(height(&wide, "GEA"), height(&wide, "ALL"), "where the name fits whole its row is like the others");
    let narrow = layout_of(&kit, &m, None, 340.0, 260.0);
    let said: Vec<String> = texts(&narrow, "GEA").into_iter().filter(|t| t.chars().any(char::is_alphabetic)).collect();
    assert!(said.len() == 2 && said.iter().all(|t| !t.contains('\u{2026}')), "the name wraps onto two whole lines rather than being cut: {said:?}");
    assert_eq!(said.join(" ").replace("- ", "-"), long, "and the two lines say the whole name");
    assert!(height(&narrow, "GEA") > height(&narrow, "ALL"), "its row grows to hold the second line");
}

#[test]
fn a_race_too_narrow_for_its_readout_keeps_room_for_its_figures_after_the_bars() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Succeeded", Format::Integer);
    b.sorted(Direction::Descending).readout_header("Succeeded Of Launched");
    b.row("CSR", who("Chinese Soviet Republic", 0), known(2)).readout(Readout::of(tv("2 of 2")));
    b.row("GDG", who("Guangdong Clique", 1), known(1)).readout(Readout::of(tv("1 of 1")));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 300.0, 200.0);
    assert!(!l.geo.show_readout, "the readout column goes at the smallest width");
    let p = l.placed(&RowKey::from("CSR")).unwrap();
    let end = bar_rects(p).iter().map(|r| l.axes[0].px(r.from.x1)).fold(0.0f32, f32::max);
    let figure = p.labels.first().map(|r| r.x0);
    assert!(figure.is_some_and(|x| x >= end && x <= l.geo.right), "the longest bar's figure sits after it, in room kept for it, not over its end: {figure:?} against {end}");
}

#[test]
fn a_shared_rank_reads_as_a_tie_in_the_hover() {
    let mut b = BarsBuilder::race(1, "States", Format::Integer);
    b.sorted(Direction::Descending).ranked();
    for (k, v) in [("A", 50), ("B", 44), ("C", 44), ("D", 10)] {
        b.row(k, who(k, 0), known(v));
    }
    let m = b.build().unwrap();
    let rank_of = |key: &str| tip_of(&m, key, BarTarget::Row(RowKey::from(key))).rows.iter().find(|r| r.label == "Rank").map(|r| r.value.clone());
    let figure = |s: &str| Some(TipValue::Figure(s.to_owned()));
    assert_eq!([rank_of("A"), rank_of("B"), rank_of("C"), rank_of("D")], [figure("1"), figure("=2"), figure("=2"), figure("4")], "two rows sharing a place say so, as a league table does");
    let l = layout_of(&Kit::new(), &m, None, 600.0, 300.0);
    let drawn = |key: &str| texts(&l, key).into_iter().find(|t| t.len() == 1 || (t.starts_with('=') && t[1..].chars().all(|c| c.is_ascii_digit())));
    assert_eq!([drawn("A"), drawn("B"), drawn("D")], [Some("1".to_owned()), Some("=2".to_owned()), Some("4".to_owned())], "and the row reads its rank as the card does");

    let hour = |c: i64| {
        let mut b = BarsBuilder::race(1, "States", Format::Integer);
        b.sorted(Direction::Descending).ranked();
        for (k, v) in [("A", 50), ("B", 44), ("C", c), ("D", 10)] {
            b.row(k, who(k, 0), known(v));
        }
        b.build().unwrap()
    };
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, (600.0, 300.0));
    p.set_model(hour(44), None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(hour(40), None);
    p.rebuild(&cx, Fades::NONE);
    let l = p.layout().unwrap();
    let drawn = |key: &str| texts(l, key).into_iter().find(|t| t.len() == 1 || (t.starts_with('=') && t[1..].chars().all(|c| c.is_ascii_digit())));
    assert_eq!([drawn("B"), drawn("C")], [Some("2".to_owned()), Some("3".to_owned())], "a row whose tie ends with its neighbour's move reads its own rank again, though its own figures did not change");
}

#[test]
fn a_bars_whole_percent_labels_add_up_to_its_whole() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "A", Paint::Series(0)), PartSpec::new("b", "B", Paint::Series(1)), PartSpec::new("c", "C", Paint::Series(2))];
    let mut b = BarsBuilder::shares(1, "Ships", Format::Integer, &parts);
    b.share_row("r", who("Region", 0), known(1000), [(Arc::from("a"), known(333)), (Arc::from("b"), known(333)), (Arc::from("c"), known(334))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let said: Vec<String> = texts(&l, "r").into_iter().filter(|t| t.ends_with('%')).collect();
    assert_eq!(said, ["33%", "33%", "34%"], "each rounded alone reads 33%, which adds to 99%; the largest remainder takes the missing point");
    let tip = crate::tooltip(&m, &l, &BarTarget::Part(RowKey::from("r"), Arc::from("part:c"))).unwrap();
    assert!(!tip.rows.iter().any(|r| matches!(&r.value, TipValue::Figure(f) if f.contains("34%"))), "the hover keeps the share as recorded: {:?}", tip.rows);
}

#[test]
fn a_known_share_beside_an_unrecorded_part_fills_its_share_and_greys_the_rest() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "A", Paint::Series(0)), PartSpec::new("b", "B", Paint::Series(1))];
    let mut b = BarsBuilder::shares(9, "Total", Format::Integer, &parts);
    b.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(40)), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "r", "part:a share"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &l, "r", "part:b"), Some(Shown::Missing));
    assert_eq!(shown_as(&m, &l, "r", "part:b share"), None, "an unread part has no share to draw");
}

#[test]
fn net_bars_show_the_in_out_pair_when_wide() {
    let kit = Kit::new();
    let signed = Format::Number(NumberFormat::new(0).signed());
    let mut b = BarsBuilder::net(9, "Net", signed, ("In", "Out"), Format::Integer);
    b.scale_max(Fixed::integer(13));
    b.row("oil", who("Oil", 7), known(-13)).in_out(known(11), known(24)).caption(tv("Short a day"));
    b.row("coal", who("Coal", 8), known(4)).in_out(known(20), known(16)).caption(tv("Surplus a day"));
    b.row("tungsten", who("Tungsten", 9), Value::NotApplicable(reason("Mod has no tungsten")));
    let m = b.build().unwrap();
    let wide = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 640.0, 240.0));
    assert!(wide.layout.geo.show_pair);
    for fact in ["value", "in", "out"] {
        assert_eq!(shown_as(&m, &wide.layout, "oil", fact), Some(Shown::Exact), "{fact}");
    }
    assert_eq!(shown_as(&m, &wide.layout, "oil", "caption"), None, "a row's caption is read in its tooltip, not drawn on its line");
    assert_eq!(shown_as(&m, &wide.layout, "tungsten", "value"), Some(Shown::Withheld));
    let said = |layout: &crate::BarsLayout| -> Vec<String> { crate::tooltip(&m, layout, &BarTarget::Row(RowKey::from("oil"))).unwrap().lines().into_iter().map(|r| r.label).collect() };
    assert!(!said(&wide.layout).iter().any(|label| label == "In" || label == "Out"), "the card does not repeat the in/out pair its row draws: {:?}", said(&wide.layout));
    let narrow = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 320.0, 220.0));
    assert!(!narrow.layout.geo.show_pair, "the in/out pair moves to the tooltip at minimum size");
    assert_eq!(shown_as(&m, &narrow.layout, "oil", "in"), None);
    assert!(["In", "Out"].iter().all(|pair| said(&narrow.layout).iter().any(|label| label == pair)), "and says it when the row does not: {:?}", said(&narrow.layout));
    let page = layout_of(&kit, &m, None, 1600.0, 240.0);
    let g = &page.geo;
    assert!(g.plot_right - g.plot_left <= kit.styles.bars.track_max_width + 0.5, "a page-wide net bar keeps a reading width: {} px", g.plot_right - g.plot_left);
    assert!(g.readout_x - g.plot_right <= kit.styles.bars.net_gap + 0.5 && g.pair_x - (g.readout_x + g.readout_w) <= kit.styles.bars.net_gap + 0.5, "its net, in and out columns stay beside the bars, not at the far edge: {g:?}");
}

#[test]
fn paired_bars_too_narrow_for_both_figure_columns_move_the_figures_to_the_tooltip() {
    let kit = Kit::new();
    let spec = ModelSpec { form: 3, rows: vec![(0, known(10), known(1_010_000), String::new())], ranked: true, sorted: false, parts: vec!["a", "b"], mirrored: false };
    let m = model_of(&spec);
    let d = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, 130.91628, 60.0));
    assert!(!d.layout.geo.show_pair);
    let labels: Vec<Rect> = d.layout.visible.iter().flat_map(|p| p.labels.iter().map(|r| r.translate(0.0, p.top))).collect();
    for (i, a) in labels.iter().enumerate() {
        assert!(labels[i + 1..].iter().all(|b| !a.intersects(b)), "{a:?} overlaps another label in {labels:?}");
    }
    assert_eq!((shown_as(&m, &d.layout, "R0", "left"), shown_as(&m, &d.layout, "R0", "right")), (None, None));
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Side(RowKey::from("R0"), Side::Right)).unwrap();
    assert!(tip.lines().iter().any(|r| r.value == TipValue::Figure("1,010,000".into())), "{:?}", tip.lines());
    let wide = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, 560.0, 60.0));
    assert_eq!(shown_as(&m, &wide.layout, "R0", "right"), Some(Shown::Exact), "with room the figures sit beside the bars");
}

#[test]
fn stacked_parts_carry_inline_labels() {
    let kit = Kit::new();
    let parts = [PartSpec::new("full", "Supplied", Paint::Series(1)), PartSpec::new("low", "Low", Paint::Series(9))];
    let mut b = BarsBuilder::stacked(9, "Divisions", Format::Integer, &parts);
    b.share_row("supply", who("Supply", 0), known(100), [(Arc::from("full"), known(72)), (Arc::from("low"), known(20))]);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 480.0, 120.0));
    let fill_inks = [kit.cx().ink(ColourRole::FillInkLight), kit.cx().ink(ColourRole::FillInkDark)];
    assert!(d.layout.visible[0].marks.iter().any(|m| matches!(m, Mark::Text { text, ink, .. } if glyph_string(text) == "72%" && fill_inks.contains(ink))), "a segment shows its share alone, in a fill ink");
    let mut p = panel(&kit, (480.0, 120.0));
    p.set_model(m, None);
    assert!(p.rebuild(&kit.cx(), Fades::NONE));
    assert_eq!(p.picture().eased.len(), 2, "each segment eases to its own share, so the boundary between them moves smoothly");
    assert!(p.picture().lengths.is_empty(), "a segmented row is not also stretched as a whole");
}

#[test]
fn an_ordered_axis_ends_on_the_next_round_tick() {
    assert_eq!(nice_ceiling(293.0, 4, true), 300.0);
    assert_eq!(nice_ceiling(300.0, 4, true), 300.0);
    assert_eq!(nice_ceiling(1061.0, 4, true), 1500.0);
    assert_eq!(nice_ceiling(0.0, 4, true), 0.0);
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.row("GER", who("German Reich", 0), known(293));
    let d = draw(&kit, &b.build().unwrap(), None, &BarsState::default(), canvas(&kit, 600.0, 300.0));
    assert_eq!(d.layout.axes[0].target, 300.0);
}

#[test]
fn an_all_zero_whole_race_axis_has_whole_ticks_zero_and_one() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Score", Format::Number(NumberFormat::new(0)));
    b.row("GER", who("German Reich", 0), Value::Zero);
    b.row("FRA", who("France", 1), Value::Zero);
    let d = draw(&kit, &b.build().unwrap(), None, &BarsState::default(), canvas(&kit, 600.0, 300.0));
    let labels: Vec<String> = d.layout.ticks.as_ref().unwrap().ticks.iter().map(|(_, t)| glyph_string(t)).collect();
    assert_eq!(labels, vec!["0", "1"]);
}

#[test]
fn row_names_carry_their_value_state_into_print_and_speech() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.row("X", Who::new(TextValue::NotRecorded(reason("Name table absent")), Paint::Series(0)), known(5));
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 500.0, 200.0));
    let p = &d.layout.visible[0];
    assert!(texts(&d.layout, "X").contains(&"\u{2014}".to_owned()), "a name the recording cannot give is a dash");
    assert_eq!(p.spoken.name, "Not recorded");
    let missing = kit.cx().ink(ColourRole::Missing);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Bar { colour, .. } if *colour == missing)), "an unnamed row's bar is grey, not a guessed colour");
}

#[test]
fn the_builder_refuses_duplicate_keys_wrong_forms_and_undeclared_parts() {
    let mut b = BarsBuilder::race(1, "V", Format::Integer);
    b.row("A", who("A", 0), known(1));
    b.row("A", who("A again", 1), known(2));
    assert_eq!(b.build().unwrap_err(), BuildError::DuplicateKey(RowKey::from("A")));
    let mut b = BarsBuilder::race(1, "V", Format::Integer);
    b.sides_row("A", who("A", 0), known(1), known(2));
    assert!(matches!(b.build(), Err(BuildError::WrongForm { form: Form::Race, .. })));
    let mut b = BarsBuilder::shares(1, "V", Format::Integer, &[]);
    b.share_row("A", who("A", 0), known(10), [(Arc::from("ghost"), known(1))]);
    assert_eq!(b.build().unwrap_err(), BuildError::UnknownPart(Arc::from("ghost")));
}

fn big_race(n: usize) -> Valid<BarsModel> {
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    for i in 0..n {
        b.row(&format!("C{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known((n - i) as i64 * 3));
    }
    b.sorted(Direction::Descending).ranked();
    b.build().unwrap()
}

#[test]
fn fifteen_hundred_countries_place_and_speak_only_the_visible_window() {
    let kit = Kit::new();
    let m = big_race(1500);
    let mut state = BarsState::default();
    state.list.scroll = widget_core::Scroll::new(10_000.0);
    let d = draw(&kit, &m, None, &state, canvas(&kit, 600.0, 400.0));
    assert!(d.layout.visible.len() < 40);
    assert_eq!(d.layout.shown, 1500);
    let items = d.scene.semantics().into_iter().filter(|n| n.role == Role::ListItem).count();
    assert_eq!(items, d.layout.visible.len());
    let first = d.layout.visible[0].index;
    assert!(first > 0);
}

#[test]
fn at_the_deepest_scroll_the_last_row_sits_inside_the_viewport_above_the_axis() {
    let kit = Kit::new();
    let m = big_race(60);
    let mut state = BarsState::default();
    state.list.scroll = widget_core::Scroll::new(f32::MAX);
    let d = draw(&kit, &m, None, &state, canvas(&kit, 600.0, 300.0));
    let last = d.layout.visible.last().unwrap();
    assert_eq!(last.index, 59);
    assert!(last.top + last.height - d.layout.scroll <= d.layout.viewport + 1e-3);
}

#[test]
fn a_model_delta_round_trips_through_bytes_and_rebuilds_the_next_model() {
    let a = big_race(40);
    let mut b = BarsBuilder::race(2, "Divisions", Format::Integer);
    for i in 0..40usize {
        let v = if i == 7 { 999 } else { (40 - i) as i64 * 3 };
        b.row(&format!("C{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known(v));
    }
    b.sorted(Direction::Descending).ranked();
    let b = b.build().unwrap();
    let d = a.diff(&b);
    let bytes = d.to_bytes();
    let mut c = a.clone();
    c.apply(&crate::BarsDelta::from_bytes(&bytes).unwrap()).unwrap();
    assert_eq!(c, b);
    assert!(bytes.len() < 200, "a one-value change with a rank move is {} bytes", bytes.len());
    assert!(a.diff(&a).to_bytes().len() <= 8);
    assert_eq!(Valid::<BarsModel>::read(&a.to_bytes()).unwrap(), a);
}

fn layout_of(kit: &Kit, m: &BarsModel, next: Option<&BarsModel>, w: f32, h: f32) -> BarsLayout {
    Bars::layout(m, next, &BarsState::default(), canvas(kit, w, h), &kit.cx())
}

#[test]
fn split_names_take_what_they_need_while_the_bars_between_keep_their_least() {
    let kit = Kit::new();
    let cx = kit.cx();
    let st = &kit.styles.bars;
    let long = "Littoral Harbour Council of Vessin";
    let mut b = BarsBuilder::opponents(1, "Equipment Destroyed", Format::Integer);
    b.pair_row("r", Some((who(long, 1), known(1))), Some(("N", who("Nationalist Spain", 2), known(98))));
    let m = b.build().unwrap();
    let need = cx.text.width(long, &cx.ty(st.name_font));
    let wide = layout_of(&kit, &m, None, 1600.0, 300.0).geo;
    assert!(wide.name_w >= need && wide.right_name_w >= need, "both sides show the longest name whole: {} and {} for {need}", wide.name_w, wide.right_name_w);
    assert!(wide.name_w <= (need + st.ordered_name_pad).ceil(), "and no more than they need: {}", wide.name_w);
    let tile = layout_of(&kit, &m, None, 540.0, 200.0).geo;
    assert!(tile.plot_right - tile.plot_left >= kit.styles.frame.plot_least - 1.0, "in a tile the bars keep their least while the names take the rest: {} beside {}", tile.plot_right - tile.plot_left, tile.name_w);
}

fn bar_rects(p: &crate::Placed) -> Vec<scene_marks::Tween<Rect>> {
    p.marks.iter().filter_map(|m| if let Mark::Bar { rect, .. } = m { Some(*rect) } else { None }).collect()
}

#[test]
fn a_model_whose_columns_do_not_fit_its_form_is_refused_and_a_missing_cell_is_not_drawn_as_zero() {
    let mut m = share_model(known(41)).into_model();
    m.spec.0.form = Form::Race;
    assert!(BarsModel::from_bytes(&m.to_bytes()).is_err(), "a shares table retagged as a race is refused");
    let kit = Kit::new();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = l.placed(&RowKey::from("reg:poland")).expect("row placed");
    assert_ne!(p.spoken.printed, "0");
    assert_ne!(p.spoken.spoken, "0");
    assert!(!texts(&l, "reg:poland").contains(&"0".to_owned()), "{:?}", texts(&l, "reg:poland"));
}

#[test]
fn a_segmented_race_sizes_each_part_against_the_recorded_total_and_hatches_the_unaccounted_rest_as_not_recorded() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &parts);
    b.scale_max(Fixed::integer(100));
    b.row("r", who("Region", 1), known(100)).parts([(Arc::from("a"), known(40)), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = &l.visible[0];
    let bars = bar_rects(p);
    assert_eq!(bars.len(), 1, "the recorded part is a bar: {bars:?}");
    assert!((bars[0].to.x1 - 40.0).abs() < 0.5, "{:?}", bars[0]);
    let grey = kit.cx().ink(ColourRole::Missing);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Hatched { axis: 0, rect, hatch } if hatch.line == grey && (rect.from.x0 - 40.0).abs() < 0.5 && (rect.from.x1 - 100.0).abs() < 0.5)), "the rest is hatched in the missing ink, never a solid part of its own: {:?}", p.marks);

    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Damaged alpha", Paint::Series(0)).hatched()];
    let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &parts);
    b.scale_max(Fixed::integer(100));
    b.row("r", who("Region", 1), known(100)).parts([(Arc::from("a"), known(70)), (Arc::from("b"), known(30))]);
    let m = b.build().unwrap();
    assert_eq!(&*m.spec.0.hatched, [Arc::from("part:b")], "the hatched part is named in the spec");
    assert_eq!(BarsModel::from_bytes(&m.to_bytes()).unwrap().spec.0.hatched, m.spec.0.hatched, "and kept through the codec");
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = &l.visible[0];
    let alpha = Paint::Series(0).resolve(kit.cx().tokens);
    assert_eq!(bar_rects(p).len(), 1, "the undamaged part is a filled bar: {:?}", p.marks);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Hatched { axis: 0, rect, hatch } if hatch.line == alpha && (rect.from.x0 - 70.0).abs() < 0.5 && (rect.from.x1 - 100.0).abs() < 0.5)), "the damaged part is hatched in its own colour: {:?}", p.marks);
}

#[test]
fn tooltips_keep_the_typed_partial_state_without_extra_digits() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Divisions", Format::Decimal1);
    b.row("r", who("Region", 1), Value::partial(Fixed::new(29237, 2).unwrap(), reason("1 state unread"), Bound::Partial));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).expect("tooltip");
    assert!(tip.rows.iter().any(|r| matches!(&r.value, TipValue::Partial { figure, .. } if figure == "292.3")), "a partial figure keeps its typed state at the measure's decimals: {:?}", tip.rows);
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &parts);
    b.share_row("r", who("Region", 1), Value::partial(Fixed::integer(100), reason("2 days unread"), Bound::AtLeast), [(Arc::from("a"), known(40)), (Arc::from("b"), known(60))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).expect("tooltip");
    let alpha = tip.rows.iter().find(|r| r.label == "Alpha").expect("count and share row");
    assert!(!matches!(alpha.value, TipValue::Figure(_)), "a share of a partial whole is not exact: {:?}", alpha.value);
}

#[test]
fn a_share_row_speaks_each_share_as_a_plain_number_and_names_missing_parts() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &parts);
    b.share_row("r", who("Region", 1), Value::partial(Fixed::integer(100), reason("2 days unread"), Bound::AtLeast), [(Arc::from("a"), known(40)), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = &l.visible[0];
    assert!(p.spoken.spoken.contains("Beta"), "{}", p.spoken.spoken);
    assert!(!p.spoken.spoken.contains("partial") && !p.spoken.spoken.contains("at least"), "the share of a partial whole is spoken plain: {}", p.spoken.spoken);
}

#[test]
fn an_unformattable_value_is_a_dash_not_a_bare_figure() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Share", Format::Share);
    b.row("r", who("Region", 1), Value::partial(Fixed::new(12, 1).unwrap(), reason("1 state unread"), Bound::Partial));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let p = &l.visible[0];
    assert_ne!(p.spoken.printed, "1.2");
    assert!(!texts(&l, "r").contains(&"1.2".to_owned()), "{:?}", texts(&l, "r"));
    assert!(texts(&l, "r").contains(&"\u{2014}".to_owned()) && !p.spoken.spoken.contains("cannot be printed"), "{}", p.spoken.spoken);
}

#[test]
fn tween_ends_come_from_each_readings_own_amounts_resolved_by_key() {
    let kit = Kit::new();
    let parts = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let race = |a: i64, b: i64| {
        let mut x = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &parts);
        x.scale_max(Fixed::integer(100));
        x.row("r", who("Region", 1), known(a + b)).parts([(Arc::from("a"), known(a)), (Arc::from("b"), known(b))]);
        x.build().unwrap()
    };
    let (now, next) = (race(50, 50), race(80, 20));
    let l = layout_of(&kit, &now, Some(&next), 600.0, 200.0);
    let first = bar_rects(&l.visible[0])[0];
    assert!(first.from.x1 < 55.0 && first.to.x1 > 70.0, "{first:?}");
    let reversed = [PartSpec::new("b", "Beta", Paint::Series(1)), PartSpec::new("a", "Alpha", Paint::Series(0))];
    let shares = |spec: &[PartSpec], a: i64, b: i64| {
        let mut x = BarsBuilder::shares(1, "Total", Format::Integer, spec);
        x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(a)), (Arc::from("b"), known(b))]);
        x.build().unwrap()
    };
    let (now, next) = (shares(&parts, 30, 70), shares(&reversed, 60, 40));
    let l = layout_of(&kit, &now, Some(&next), 600.0, 200.0);
    let first = bar_rects(&l.visible[0])[0];
    assert!(first.from.x1 < 0.35 && first.to.x1 > 0.5, "{first:?}");
}

#[test]
fn an_all_zero_butterfly_has_a_finite_axis() {
    let kit = Kit::new();
    let mut b = BarsBuilder::butterfly(1, "Left", "Right", Format::Integer);
    b.sides_row("r", who("Region", 1), Value::Zero, Value::Zero);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert!(l.axes.iter().all(|a| a.scale().is_finite()), "{:?}", l.axes);
    assert!(l.visible[0].labels.iter().all(|r| r.x0.is_finite() && r.x1.is_finite()), "{:?}", l.visible[0].labels);
}

#[test]
fn a_readout_is_spoken_and_rows_without_one_keep_their_figure() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(5, "Fuel", Format::Integer);
    b.scale_max(Fixed::integer(191)).axis(AxisChoice::Off);
    b.row("navy", who("Navy", 4), known(31)).target(known(42)).readout(Readout { primary: tv("31 / 42 a day"), note: None, shortfall: Some(tv("\u{2212}11")) });
    b.row("army", who("Army", 5), known(57));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 560.0, 140.0);
    let navy = l.placed(&RowKey::from("navy")).expect("navy");
    assert!(navy.spoken.spoken.contains("31 / 42 a day") && navy.spoken.spoken.contains("\u{2212}11"), "{}", navy.spoken.spoken);
    assert!(navy.spoken.printed.contains("31 / 42 a day"), "{}", navy.spoken.printed);
    assert!(texts(&l, "army").contains(&"57".to_owned()), "{:?}", texts(&l, "army"));
}

#[test]
fn sorting_keeps_rows_under_their_section_and_ranks_only_when_asked() {
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("a", who("A", 1), known(10));
    b.section("s", "Group");
    b.row("b", who("B", 2), known(50));
    b.row("c", who("C", 3), known(70));
    b.sorted(Direction::Descending);
    let m = b.build().unwrap();
    let keys: Vec<&str> = m.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["a", "s", "c", "b"]);
    let rank = m.rows.column(crate::col::RANK).unwrap();
    assert!(m.rows.rows().iter().all(|r| r.cells[rank] == widget_core::model::Cell::Empty), "ranks are not filled unless asked");
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("a", who("A", 1), known(10));
    b.row("b", who("B", 2), known(50));
    b.sorted(Direction::Descending).ranked();
    let m = b.build().unwrap();
    assert_eq!(m.rows.cell(0, rank).int(), Some(1));
}

fn arb_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => (0i64..5_000_000).prop_map(known),
        1 => Just(Value::Zero),
        1 => Just(Value::NotRecorded(Reason::new("Not recorded here").unwrap())),
        1 => Just(Value::NotApplicable(Reason::new("No navy").unwrap())),
        1 => (0i64..1000).prop_map(|v| Value::partial(Fixed::integer(i128::from(v)), Reason::new("2 days unread").unwrap(), Bound::AtLeast)),
        1 => (-5000i64..5000).prop_map(known),
    ]
}

#[derive(Clone, Debug)]
struct ModelSpec {
    form: usize,
    rows: Vec<(usize, Value, Value, String)>,
    ranked: bool,
    sorted: bool,
    parts: Vec<&'static str>,
    mirrored: bool,
}

fn arb_spec() -> impl Strategy<Value = ModelSpec> {
    (0usize..FORMS, prop::collection::vec((arb_value(), arb_value(), "[A-Za-zÀ-ÿ ]{0,24}"), 0..40), any::<bool>(), any::<bool>()).prop_map(|(form, rows, ranked, sorted)| {
        let rows = rows.into_iter().enumerate().map(|(i, (v, w, name))| (i, v, w, name)).collect();
        ModelSpec { form, rows, ranked, sorted, parts: vec!["a", "b"], mirrored: false }
    })
}

fn arb_model() -> impl Strategy<Value = Valid<BarsModel>> {
    arb_spec().prop_map(|s| model_of(&s))
}

const FORMS: usize = 7;

fn model_of(spec: &ModelSpec) -> Valid<BarsModel> {
    let ModelSpec { form, ranked, sorted, .. } = *spec;
    {
        let rows = spec.rows.iter().cloned();
        let parts: Vec<PartSpec> = spec.parts.iter().enumerate().map(|(i, k)| PartSpec::new(*k, k.to_uppercase(), Paint::Series(i as u8))).collect();
        let mut b = match form {
            0 if parts.is_empty() => BarsBuilder::race(3, "Value", Format::Integer),
            0 => BarsBuilder::race_with_parts(3, "Value", Format::Integer, &parts),
            1 => BarsBuilder::shares(3, "Total", Format::Integer, &parts),
            2 => BarsBuilder::net(3, "Net", Format::Number(NumberFormat::new(0).signed()), ("In", "Out"), Format::Integer),
            3 => BarsBuilder::butterfly(3, "Left", "Right", Format::Integer),
            5 => BarsBuilder::stacked(3, "Total", Format::Integer, &parts),
            6 => BarsBuilder::stacked_pair(3, "Top", "Bottom", Format::Integer),
            _ => BarsBuilder::opponents(3, "Value", Format::Integer),
        };
        let signed = |v: Value| match v.measured() {
            Some(x) if form != 2 && x.is_negative() => Fixed::ZERO.checked_sub(x).map_or(Value::Zero, Value::known),
            _ => v,
        };
        for (i, v, w, name) in rows {
            let (v, w) = (signed(v), signed(w));
            let key = format!("R{i}");
            let person = Who::named(&name, Paint::Series((i % 20) as u8)).art(Art::new(format!("flag:{i}"), "XX"));
            let amount = |k: &str, v: &Value, w: &Value| if (k == "b") != spec.mirrored { w.clone() } else { v.clone() };
            let row = match form {
                0 => {
                    let split: Vec<(Arc<str>, Value)> = spec.parts.iter().map(|k| (Arc::from(*k), amount(k, &v, &w))).collect();
                    b.row(&key, person, v).parts(split)
                }
                2 => b.row(&key, person, v),
                1 | 5 => {
                    let total = match (v.measured(), w.measured()) {
                        (Some(x), Some(y)) if !x.is_negative() && !y.is_negative() => Value::known(x.checked_add(y).unwrap()),
                        _ => Value::NotRecorded(Reason::new("whole unread").unwrap()),
                    };
                    let clean = |v: Value| if v.measured().is_some_and(Fixed::is_negative) { Value::Zero } else { v };
                    let split: Vec<(Arc<str>, Value)> = spec.parts.iter().map(|k| (Arc::from(*k), clean(amount(k, &v, &w)))).collect();
                    b.share_row(&key, person, total, split)
                }
                3 | 6 => b.sides_row(&key, person, v, w),
                _ => b.pair_row(&key, Some((person, v)), Some((&format!("O{i}"), Who::named("Other", Paint::Series(3)), w))),
            };
            if i % 3 == 0 {
                row.detail("Open the row");
            }
            if i % 9 == 4 {
                b.section(&format!("S{i}"), "Group");
            }
        }
        if ranked {
            b.ranked();
        }
        if sorted {
            b.sorted(Direction::Descending);
        }
        b.build().unwrap()
    }
}

#[derive(Clone, Debug)]
enum Edit {
    Value(usize, Value),
    Other(usize, Value),
    Name(usize, String),
    Swap(usize),
    Remove(usize),
    Insert(usize, Value),
    Nothing,
}

fn arb_edits() -> impl Strategy<Value = Vec<Edit>> {
    let edit = prop_oneof![
        4 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Edit::Value(i, v)),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Edit::Other(i, v)),
        1 => (any::<usize>(), "[A-Za-z ]{0,30}").prop_map(|(i, n)| Edit::Name(i, n)),
        1 => any::<usize>().prop_map(Edit::Swap),
        1 => any::<usize>().prop_map(Edit::Remove),
        1 => (any::<usize>(), arb_value()).prop_map(|(i, v)| Edit::Insert(i, v)),
        2 => Just(Edit::Nothing),
    ];
    prop::collection::vec(edit, 1..10)
}

fn edited(spec: &ModelSpec, edit: &Edit, fresh: usize) -> ModelSpec {
    let mut s = spec.clone();
    let n = s.rows.len();
    match edit.clone() {
        Edit::Value(i, v) if n > 0 => s.rows[i % n].1 = v,
        Edit::Other(i, v) if n > 0 => s.rows[i % n].2 = v,
        Edit::Name(i, name) if n > 0 => s.rows[i % n].3 = name,
        Edit::Swap(i) if n > 1 => s.rows.swap(i % (n - 1), i % (n - 1) + 1),
        Edit::Remove(i) if n > 0 => {
            s.rows.remove(i % n);
        }
        Edit::Insert(i, v) => s.rows.insert(i % (n + 1), (fresh, v.clone(), v, format!("Fresh {fresh}"))),
        _ => {}
    }
    s
}

#[derive(Clone, Debug)]
enum Change {
    Edit(Edit),
    Reorder,
    Mirror,
    DropPart,
    AddPart,
    Form(usize),
    Theme,
    Resize(f32, f32),
}

#[derive(Clone, Debug)]
enum PokeSpec {
    Key(u8),
    Move(f32, f32),
    Leave,
    Wheel(f32),
}

fn arb_changes() -> impl Strategy<Value = Vec<(Change, Vec<PokeSpec>)>> {
    let edit = arb_edits().prop_map(|e| e.into_iter().next().unwrap_or(Edit::Nothing));
    let change = prop_oneof![
        8 => edit.prop_map(Change::Edit),
        1 => Just(Change::Reorder),
        1 => Just(Change::Mirror),
        1 => Just(Change::DropPart),
        1 => Just(Change::AddPart),
        1 => Just(Change::Theme),
        1 => (200.0f32..900.0, 90.0f32..700.0).prop_map(|(w, h)| Change::Resize(w, h)),
        1 => (0usize..FORMS).prop_map(Change::Form),
    ];
    let poke = prop_oneof![
        2 => (0u8..5).prop_map(PokeSpec::Key),
        2 => (0.0f32..1.0, 0.0f32..1.0).prop_map(|(x, y)| PokeSpec::Move(x, y)),
        1 => Just(PokeSpec::Leave),
        1 => (-200.0f32..200.0).prop_map(PokeSpec::Wheel),
    ];
    prop::collection::vec((change, prop::collection::vec(poke, 0..3).prop_map(|p| if p.len() == 2 { Vec::new() } else { p })), 1..9)
}

fn steps_of(spec: ModelSpec, changes: &[(Change, Vec<PokeSpec>)], with_next: bool, size: (f32, f32)) -> Vec<widget_core::testing::Step<BarsModel>> {
    use widget_core::testing::{Poke, Step};
    let mut plan = vec![(spec, 0u64, size, true, Vec::new())];
    for (k, (change, pokes)) in changes.iter().enumerate() {
        let (mut s, mut revision, mut size, _, _) = plan.last().cloned().expect("a step");
        let mut gives = true;
        match change {
            Change::Edit(e) => s = edited(&s, e, 1000 + k),
            Change::Reorder => s.parts.reverse(),
            Change::Mirror => {
                s.parts.reverse();
                s.mirrored = !s.mirrored;
            }
            Change::DropPart => {
                s.parts.pop();
            }
            Change::AddPart => {
                if !s.parts.contains(&"c") {
                    s.parts.push("c");
                }
            }
            Change::Theme => {
                revision += 1;
                gives = false;
            }
            Change::Form(f) => s.form = *f,
            Change::Resize(w, h) => {
                size = (*w, *h);
                gives = false;
            }
        }
        plan.push((s, revision, size, gives, pokes.clone()));
    }
    let navs = [widget_core::Nav::Down, widget_core::Nav::Up, widget_core::Nav::End, widget_core::Nav::Home, widget_core::Nav::PageDown];
    (0..plan.len())
        .map(|k| {
            let (s, revision, size, gives, pokes) = &plan[k];
            let next = if with_next { plan.get(k + 1).map(|p| model_of(&p.0)) } else { None };
            let pokes = pokes
                .iter()
                .map(|p| match p {
                    PokeSpec::Key(n) => Poke::Key(navs[usize::from(*n) % navs.len()]),
                    PokeSpec::Move(x, y) => Poke::Move(Point::new(size.0 * x, size.1 * y)),
                    PokeSpec::Leave => Poke::Leave,
                    PokeSpec::Wheel(d) => Poke::Wheel(Point::new(0.0, *d)),
                })
                .collect();
            Step { model: gives.then(|| (model_of(s), next)), revision: *revision, size: *size, pokes }
        })
        .collect()
}

fn panel(kit: &Kit, size: (f32, f32)) -> widget_core::Panel<Bars> {
    let subject = widget_core::body::Subject { subject: "armies".into(), things: "divisions".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "Army size".into(), ..widget_core::FrameContent::default() };
    let mut p = widget_core::Panel::new(frame, subject, size);
    p.set_body(widget_core::Body::Picture);
    let _ = kit;
    p
}


fn owned_bars(l: &BarsLayout, fraction: f32) -> Vec<(BarTarget, Rect)> {
    let mut out = Vec::new();
    let at = |a: f32, b: f32| a + (b - a) * fraction;
    for p in &l.visible {
        let dy = l.rows_top + p.top - l.scroll;
        let mut owner = None;
        for m in &p.marks {
            match m {
                Mark::Own(t) => owner.clone_from(t),
                Mark::Bar { axis, rect, .. } => {
                    if let (Some(t), Some(a)) = (&owner, l.axes.get(*axis)) {
                        let (x0, x1) = (a.px(at(rect.from.x0, rect.to.x0)), a.px(at(rect.from.x1, rect.to.x1)));
                        out.push((t.clone(), Rect::new(x0.min(x1), at(rect.from.y0, rect.to.y0) + dy, x0.max(x1), at(rect.from.y1, rect.to.y1) + dy)));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn target_rects(l: &BarsLayout) -> Vec<Rect> {
    let areas = l.visible.iter().flat_map(|p| {
        let dy = l.rows_top + p.top - l.scroll;
        p.areas.iter().map(move |(_, r)| Rect::new(r.x0, r.y0 + dy, r.x1, r.y1 + dy))
    });
    areas.chain(owned_bars(l, 0.0).into_iter().map(|(_, r)| r)).collect()
}

fn bars_refused() -> Vec<widget_core::testing::Refused<BarsModel>> {
    use widget_core::model::{Cell, TableDelta, table};
    use widget_core::testing::{Names, Refused};
    let shares = shares_of(known(100), known(40), known(60));
    let mut negative = shares.clone().into_model();
    let a = negative.rows.column("part:a").unwrap();
    negative.rows.set(0, a, Cell::Value(known(-1)));
    let mut raced = shares.clone().into_model();
    raced.spec.0.form = Form::Race;
    let race = race_model();
    let mut twice = race.to_bytes();
    let at = twice.windows(3).position(|w| w == b"USA").expect("the second key is in the bytes");
    twice[at..at + 3].copy_from_slice(b"GER");
    let ghost = crate::BarsDelta { rows: TableDelta { cells: vec![(RowKey::from("ghost"), 0, Cell::Int(1))], ..TableDelta::default() }, ..crate::BarsDelta::default() };
    let below = Names { row: Some("r"), column: Some("part:a"), rule: "negative" };
    vec![
        Refused::Bytes { bytes: raced.to_bytes(), names: Names { row: None, column: Some("value"), rule: "Race" } },
        Refused::Bytes { bytes: negative.to_bytes(), names: below },
        Refused::Bytes { bytes: twice, names: Names { row: Some("GER"), column: None, rule: table::DUPLICATE_KEY } },
        Refused::Delta { from: shares.clone(), delta: shares.diff(&negative), names: below },
        Refused::Delta { from: shares.clone(), delta: shares.diff(&raced), names: Names { row: None, column: Some("value"), rule: "Race" } },
        Refused::Delta { from: race, delta: ghost, names: Names { row: Some("ghost"), column: None, rule: table::UNKNOWN_ROW } },
    ]
}

fn bars_kit<'a>(kit: &'a Kit, view: &'a dyn Fn(&BarsLayout) -> String, refused: &'a [widget_core::testing::Refused<BarsModel>], seed: u64) -> widget_core::testing::KeptKit<'a, Bars> {
    widget_core::testing::KeptKit {
        cx: kit.cx(),
        frame: widget_core::FrameContent { title: "Army size".into(), ..widget_core::FrameContent::default() },
        subject: widget_core::body::Subject { subject: "armies".into(), things: "divisions".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 0.5, 1.0],
        layout: view,
        targets: &target_rects,
        acted: &widget_core::testing::acts_through_intents,
        refused,
        seed,
    }
}

fn placed(visible: &[crate::Placed]) -> Vec<String> {
    visible.iter().map(|p| format!("{:?} {:?}", (p.index, &p.key, p.top, p.height, &p.marks, &p.labels), (&p.areas, &p.spoken, p.section, p.axes, p.head, p.name_missing, p.ids))).collect()
}


fn shared_bars_refused() -> &'static [widget_core::testing::Refused<BarsModel>] {
    static REFUSED: std::sync::OnceLock<Vec<widget_core::testing::Refused<BarsModel>>> = std::sync::OnceLock::new();
    REFUSED.get_or_init(bars_refused)
}

fn cases(default: u32) -> u32 {
    std::env::var("PROPTEST_CASES").ok().and_then(|c| c.parse().ok()).unwrap_or(default)
}

fn kept_case(spec: ModelSpec, changes: &[(Change, Vec<PokeSpec>)], with_next: bool, size: (f32, f32), seed: u64) -> Result<(), String> {
    let kit = Kit::shared();
    let view = |l: &BarsLayout| placed(&l.visible).join("\n");
    widget_core::testing::kept_matches_full(&bars_kit(kit, &view, shared_bars_refused(), seed), &steps_of(spec, changes, with_next, size)).map(drop)
}

#[test]
fn kept_rows_match_a_full_rebuild_where_the_property_found_a_difference() {
    let zeros = |n: usize, ranked: bool| ModelSpec { form: 0, rows: (0..n).map(|i| (i, Value::Zero, Value::Zero, String::new())).collect(), ranked, sorted: false, parts: vec!["a", "b"], mirrored: false };
    assert_eq!(kept_case(zeros(1, true), &[(Change::Edit(Edit::Value(0, Value::Zero)), vec![])], false, (200.0, 90.0), 0), Ok(()), "an unchanged ranked race keeps its rank cues");
    assert_eq!(kept_case(zeros(1, false), &[(Change::Form(3), vec![])], false, (200.0, 90.0), 0), Ok(()), "a hovered butterfly head stays hovered when the panel settles");
    let removed = [(Change::Edit(Edit::Value(1_089_063_933_760, Value::Zero)), vec![]), (Change::Form(2), vec![]), (Change::Edit(Edit::Remove(6_906_024_391_249_665_271)), vec![])];
    assert_eq!(kept_case(zeros(4, false), &removed, true, (591.613_95, 532.261_7), 14_614_843_102_905_541_179), Ok(()), "the net baseline ends at the last row when a row leaves");
    let partial = Value::partial(Fixed::integer(41), reason("2 days unread"), Bound::AtLeast);
    assert_eq!(kept_case(zeros(1, false), &[(Change::Edit(Edit::Nothing), vec![]), (Change::Edit(Edit::Value(0, partial)), vec![])], true, (670.338_9, 327.046_7), 8_518_433_597_713_212_111), Ok(()), "axis labels are spaced for the scale they are drawn at");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(cases(48)))]

    #[test]
    fn kept_rows_and_groups_draw_the_same_scene_as_a_full_rebuild(spec in arb_spec(), changes in arb_changes(), with_next in any::<bool>(), w in 200.0f32..900.0, h in 90.0f32..700.0, seed in any::<u64>()) {
        let kit = Kit::shared();
        let view = |l: &BarsLayout| placed(&l.visible).join("\n");
        let check = bars_kit(kit, &view, shared_bars_refused(), seed);
        let steps = steps_of(spec, &changes, with_next, (w, h));
        let result = widget_core::testing::kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{}", result.unwrap_err());
    }

    #[test]
    fn any_model_at_any_size_lays_out_and_draws_deterministically(m in arb_model(), w in 1.0f32..1600.0, h in 1.0f32..1200.0, scroll in 0.0f32..2000.0) {
        let kit = Kit::shared();
        let mut state = BarsState::default();
        state.list.scroll = widget_core::Scroll::new(scroll);
        let body = Rect::new(0.0, 0.0, w, h);
        let a = draw(kit, &m, None, &state, body);
        let b = draw(kit, &m, None, &state, body);
        prop_assert_eq!(&a.first_patch, &b.first_patch);
    }

    #[test]
    fn value_labels_never_overlap(m in arb_model(), w in 120.0f32..1600.0, h in 60.0f32..1200.0) {
        let kit = Kit::shared();
        let d = draw(kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, w, h));
        let labels: Vec<Rect> = d.layout.visible.iter().flat_map(|p| p.labels.iter().map(|r| r.translate(0.0, p.top))).collect();
        for (i, a) in labels.iter().enumerate() {
            for b in &labels[i + 1..] {
                prop_assert!(!a.intersects(b), "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn a_missing_value_is_never_drawn_as_a_figure(m in arb_model(), w in 200.0f32..1600.0) {
        let kit = Kit::shared();
        let d = draw(kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, w, 800.0));
        let cols = &d.layout.cols;
        for p in &d.layout.visible {
            let Some(v) = cols.value.and_then(|c| m.rows.cell(p.index, c).value()) else { continue };
            if v.measured().is_none() && matches!(m.spec.0.form, Form::Race | Form::Net) {
                let shown = shown_as(&m, &d.layout, p.key.as_str(), "value");
                prop_assert!(matches!(shown, Some(Shown::Missing | Shown::Withheld)), "row {:?} showed {:?} for {:?}", p.key, shown, v);
            }
        }
    }

    #[test]
    fn every_row_speaks_exactly_its_printed_figure(m in arb_model()) {
        let kit = Kit::new();
        let d = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, 700.0, 4000.0));
        let nodes = d.scene.semantics();
        for p in d.layout.visible.iter().filter(|p| !p.section) {
            let named: Vec<_> = nodes.iter().filter(|n| n.role == Role::ListItem && n.name == p.spoken.name && n.value.as_ref().is_some_and(|v| v.printed == p.spoken.printed)).collect();
            prop_assert!(!named.is_empty());
            if matches!(m.spec.0.form, Form::Race | Form::Net)
                && let Some(v) = d.layout.cols.value.and_then(|c| m.rows.cell(p.index, c).value())
            {
                let f = formatted(v, &Format::Integer);
                let f = if m.spec.0.form == Form::Net { formatted(v, &Format::Number(NumberFormat::new(0).signed())) } else { f };
                prop_assert!(p.spoken.spoken.starts_with(&f.spoken), "{} does not lead with {}", p.spoken.spoken, f.spoken);
                prop_assert_eq!(&p.spoken.printed, &f.drawn);
            }
        }
        let items = nodes.iter().filter(|n| n.role == Role::ListItem).count();
        prop_assert_eq!(items, d.layout.visible.iter().filter(|p| !p.section).count());
    }

    #[test]
    fn hit_testing_finds_the_row_under_the_point(m in arb_model(), fx in 0.05f32..0.95) {
        let kit = Kit::new();
        let w = 700.0;
        let d = draw(&kit, &m, None, &BarsState::default(), Rect::new(0.0, 0.0, w, 600.0));
        for p in d.layout.visible.iter().filter(|p| !p.section) {
            let y = d.layout.rows_top + p.top - d.layout.scroll + p.height * 0.5;
            if y >= d.layout.rows_top + d.layout.viewport {
                continue;
            }
            let got = d.scene.hit(Point::new(w * fx, y)).and_then(|k| d.picture.target(k));
            match got {
                Some(Target::Body(t)) => prop_assert_eq!(t.row(), Some(&p.key)),
                other => prop_assert!(false, "nothing hit at row {:?}: {:?}", p.key, other),
            }
        }
    }

    #[test]
    fn one_changed_value_patches_a_few_records(n in 2usize..30, at in 0usize..30, v in 1i64..600) {
        let kit = Kit::new();
        let at = at % n;
        let rows = |changed: Option<i64>| {
            let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
            for i in 0..n {
                let x = if i == at { changed.unwrap_or(500) } else { 500 + i as i64 };
                b.row(&format!("C{i:04}"), who(&format!("Country {i}"), (i % 20) as u8), known(x));
            }
            b.build().unwrap()
        };
        let (a, b) = (rows(None), rows(Some(v)));
        let cx = kit.cx();
        let state = BarsState::default();
        let body = Rect::new(0.0, 0.0, 600.0, 900.0);
        let mut scene = Scene::new();
        let mut step = |m: &BarsModel| {
            let layout = Bars::layout(m, None, &state, body, &cx);
            let mut out = Out::new();
            Bars::marks(m, &layout, &state, &cx, &mut out);
            scene.reconcile(out.finish().0, Fades::NONE);
            scene.patch().bytes()
        };
        let _ = step(&a);
        prop_assert_eq!(step(&a), 0, "an unchanged step patches nothing");
        let bytes = step(&b);
        prop_assert!(bytes <= 1024, "one changed value patched {} bytes", bytes);
    }
}

#[test]
fn a_cleared_model_hands_back_what_was_shown_and_answers_no_input() {
    let kit = Kit::new();
    let cx = kit.cx();
    let size = (480.0, 300.0);
    let other = || {
        let mut b = BarsBuilder::race(100, "Factories", Format::Integer);
        b.unit("Factories").axis(AxisChoice::On).scale_max(Fixed::integer(293));
        b.row("GER", who("German Reich", 0).art(Art::new("flag:GER", "GER")), known(17));
        b.row("USA", who("United States of America Long Name", 1), known(250));
        b.row("LUX", who("Luxembourg", 2), known(3));
        b.row("TIB", who("Tibet", 3), known(41));
        b.build().unwrap()
    };
    let mut kept = panel(&kit, size);
    kept.set_model(race_model(), None);
    kept.rebuild(&cx, Fades::NONE);
    kept.set_model(other(), None);
    kept.clear_model();
    assert!(kept.tooltip().is_none(), "nothing the cleared model was laid out from is kept for input");
    assert!(kept.key(&cx, widget_core::Nav::End, widget_core::Mods::default(), 0).is_empty());
    assert_eq!(kept.recycle(), Some(race_model()), "the model the screen was built from is handed back");
}

struct Sprites {
    published: std::cell::Cell<bool>,
}

impl widget_core::ArtAtlas for Sprites {
    fn sprite(&self, handle: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        (self.published.get() && handle == "flag:GER").then_some(scene_marks::ArtId(1))
    }

    fn revision(&self) -> u64 {
        u64::from(self.published.get())
    }
}

#[test]
fn a_clean_panel_rebuilds_when_its_art_or_theme_changes() {
    let kit = Kit::new();
    let sprites = Sprites { published: std::cell::Cell::new(false) };
    let cx = kit.cx().with_art(&sprites);
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_model(), None);
    assert!(p.rebuild(&cx, Fades::NONE));
    assert_eq!(p.picture().wants.art, vec![(Arc::<str>::from("flag:GER"), [20, 13])]);
    sprites.published.set(true);
    assert!(p.needs_rebuild(&cx), "a published sprite makes the panel dirty");
    assert!(p.rebuild(&cx, Fades::NONE), "the same model under new art rebuilds");
    assert!(p.picture().wants.art.is_empty(), "{:?}", p.picture().wants.art);
    let themed = Ctx { revision: 7, ..cx };
    assert!(p.rebuild(&themed, Fades::NONE), "a theme change alone rebuilds");
    assert!(!p.rebuild(&themed, Fades::NONE));
}

#[test]
fn input_between_a_new_model_and_its_rebuild_reads_the_model_on_screen() {
    let kit = Kit::new();
    let cx = kit.cx();
    let two = race_model();
    let mut b = BarsBuilder::race(100, "Factories", Format::Integer);
    b.row("GER", who("German Reich", 0), known(293));
    let one = b.build().unwrap();
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(two, None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(one, None);
    let _ = p.key(&cx, widget_core::Nav::End, widget_core::Mods::default(), 0);
    let _ = p.tooltip();
    assert!(p.rebuild(&cx, Fades::NONE));
    let _ = p.key(&cx, widget_core::Nav::End, widget_core::Mods::default(), 1);
    assert_eq!(p.state().list.focus.as_ref().map(|t| t.row().map_or("", |k| k.as_str())), Some("GER"));
}

#[test]
fn an_environment_change_still_hands_back_the_displaced_model() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_model(), None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(share_model(known(41)), None);
    p.rebuild(&Ctx { revision: 3, ..cx }, Fades::NONE);
    assert_eq!(p.recycle(), Some(race_model()));
}

#[test]
fn a_kept_row_rereads_a_next_reading_whose_columns_moved() {
    let kit = Kit::new();
    let cx = kit.cx();
    let state = BarsState::default();
    let body = canvas(&kit, 600.0, 200.0);
    let spec = |order: [&str; 2]| order.map(|k| PartSpec::new(k, k, Paint::Series(0)));
    let shares = |order: [&str; 2], values: [i64; 2]| {
        let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &spec(order));
        b.share_row("r", who("Region", 1), known(100), [(Arc::from(order[0]), known(values[0])), (Arc::from(order[1]), known(values[1]))]);
        b.build().unwrap()
    };
    let now = shares(["a", "b"], [50, 50]);
    let (first, second) = (shares(["a", "b"], [80, 20]), shares(["b", "a"], [80, 20]));
    let l1 = Bars::layout(&now, Some(&first), &state, body, &cx);
    let kept = Bars::relayout(&now, Some(&second), &state, body, &cx, widget_core::Previous { model: &now, next: Some(&first), state: &state, body, layout: l1 });
    let fresh = Bars::layout(&now, Some(&second), &state, body, &cx);
    let end = |l: &BarsLayout| bar_rects(&l.visible[0])[0].to.x1;
    assert!((end(&fresh) - 0.2).abs() < 0.02, "{}", end(&fresh));
    assert_eq!(end(&kept), end(&fresh), "the kept row reads A from its own column");
}

fn two_parts() -> [PartSpec; 2] {
    [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))]
}

fn shares_of(whole: Value, a: Value, b: Value) -> Valid<BarsModel> {
    let mut x = BarsBuilder::shares(1, "Total", Format::Integer, &two_parts());
    x.share_row("r", who("Region", 1), whole, [(Arc::from("a"), a), (Arc::from("b"), b)]);
    x.build().unwrap()
}

#[test]
fn share_speech_comes_from_the_data_not_from_what_has_width() {
    let kit = Kit::new();
    let m = shares_of(known(100), Value::partial(Fixed::integer(0), reason("3 days unread"), Bound::Partial), known(100));
    let p = &layout_of(&kit, &m, None, 600.0, 200.0).visible[0];
    assert!(p.spoken.spoken.contains("Alpha"), "a partial zero part is spoken: {}", p.spoken.spoken);
    let m = shares_of(Value::Zero, Value::Zero, Value::NotRecorded(reason("unread")));
    let p = &layout_of(&kit, &m, None, 600.0, 200.0).visible[0];
    assert!(p.spoken.spoken.contains("Beta"), "an unread part of a zero whole is spoken: {}", p.spoken.spoken);
}

#[test]
fn a_total_whose_parts_are_all_unread_is_grey_not_solid() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &two_parts());
    b.scale_max(Fixed::integer(100));
    b.row("r", who("Region", 1), known(100)).parts([(Arc::from("a"), Value::NotRecorded(reason("unread"))), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "r", "part:a"), Some(Shown::Missing));
    assert_eq!(shown_as(&m, &l, "r", "part:b"), Some(Shown::Missing));
    assert_eq!(shown_as(&m, &l, "r", "value"), Some(Shown::Exact));
}

#[test]
fn a_share_that_starts_at_zero_still_tweens_in() {
    let kit = Kit::new();
    let (now, next) = (shares_of(known(100), Value::Zero, known(100)), shares_of(known(100), known(60), known(40)));
    let l = layout_of(&kit, &now, Some(&next), 600.0, 200.0);
    let bars = bar_rects(&l.visible[0]);
    assert_eq!(bars.len(), 2, "{bars:?}");
    assert!(bars[0].from.x1 <= bars[0].from.x0 + 1e-6 && (bars[0].to.x1 - 0.6).abs() < 0.02, "{:?}", bars[0]);
}

#[test]
fn a_readout_is_spoken_however_the_row_is_drawn() {
    let kit = Kit::new();
    let readout = || Readout { primary: tv("31 / 42 a day"), note: None, shortfall: Some(tv("\u{2212}11")) };
    let mut b = BarsBuilder::race(5, "Fuel", Format::Integer);
    b.axis(AxisChoice::Off);
    b.row("navy", who("Navy", 4), known(31)).readout(readout());
    b.row("air", who("Air", 5), Value::NotRecorded(reason("unread"))).readout(readout());
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 150.0, 140.0);
    assert!(!l.geo.show_readout, "narrow enough to drop the readout column");
    for key in ["navy", "air"] {
        let p = l.placed(&RowKey::from(key)).expect("row");
        assert!(p.spoken.spoken.contains("31 / 42 a day") && p.spoken.spoken.contains("\u{2212}11"), "{key}: {}", p.spoken.spoken);
    }
}

#[test]
fn the_unread_rest_follows_the_segments_between_readings() {
    let kit = Kit::new();
    let race = |a: i64| {
        let mut x = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &two_parts());
        x.scale_max(Fixed::integer(100));
        x.row("r", who("Region", 1), known(100)).parts([(Arc::from("a"), known(a)), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
        x.build().unwrap()
    };
    let (now, next) = (race(40), race(80));
    let l = layout_of(&kit, &now, Some(&next), 600.0, 200.0);
    let grey = kit.cx().ink(ColourRole::Missing);
    let rest = l.visible[0].marks.iter().find_map(|m| if let Mark::Hatched { rect, hatch, .. } = m { (hatch.line == grey).then_some(*rect) } else { None }).expect("a hatched rest");
    assert!((rest.from.x0 - 40.0).abs() < 0.5 && (rest.to.x0 - 80.0).abs() < 0.5, "{rest:?}");
    let keyed = l.legend.as_ref().is_some_and(|(_, entries)| entries.iter().any(|e| e.hatched && e.label == crate::layout::NOT_RECORDED && e.id.is_none()));
    assert!(keyed, "the missing-data hatch is keyed once in the legend, as Not Recorded, and toggles nothing");
}

#[test]
fn a_share_tooltip_prints_the_share_in_the_widgets_digits() {
    let kit = Kit::new();
    let m = shares_of(known(8), known(1), known(7));
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).expect("tooltip");
    let alpha = tip.rows.iter().find(|r| r.label == "Alpha").expect("part row");
    assert!(matches!(&alpha.value, TipValue::Figure(e) if !e.contains("12.5")), "the row prints the share in the widget's digits: {:?}", alpha.value);

    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &two_parts());
    b.status("Control");
    b.share_row("r", who("Region", 1), known(8), [(Arc::from("a"), known(1)), (Arc::from("b"), known(7))]).status(TextValue::Known(widget_core::Text::new("Contested").unwrap()));
    b.share_row("s", who("South", 2), known(8), [(Arc::from("a"), known(4)), (Arc::from("b"), known(4))]).status(TextValue::NotRecorded(reason("unread")));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).unwrap();
    assert_eq!((tip.rows[0].label.as_str(), &tip.rows[0].value), ("Control", &TipValue::Text("Contested".to_owned())), "a row's status leads its tooltip under the view's label: {:?}", tip.rows);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("s"))).unwrap();
    assert!(tip.rows[0].label == "Control" && matches!(tip.rows[0].value, TipValue::NotRecorded(_)), "{:?}", tip.rows);
}

#[test]
fn a_tooltip_names_an_absent_required_value() {
    let kit = Kit::new();
    let mut m = race_model().into_model();
    let v = m.rows.column(crate::col::VALUE).unwrap();
    m.rows.set(0, v, widget_core::model::Cell::Empty);
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("GER"))).expect("tooltip");
    assert!(tip.rows.iter().any(|r| matches!(r.value, TipValue::NotRecorded(_))), "{:?}", tip.rows);
}

#[test]
fn a_partial_side_of_a_paired_row_is_a_plain_number() {
    let kit = Kit::new();
    let mut b = BarsBuilder::butterfly(1, "Left", "Right", Format::Integer);
    b.sides_row("r", who("Region", 1), Value::partial(Fixed::integer(17), reason("2 days unread"), Bound::Partial), known(20));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "r", "left"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &l, "r", "right"), Some(Shown::Exact));
}

#[test]
fn top_n_ends_at_the_last_included_row() {
    let kit = Kit::new();
    let shown = |follow: Option<&str>| {
        let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
        b.section("north", "North");
        b.row("a", who("A", 1), known(10));
        b.section("south", "South");
        b.row("b", who("B", 2), known(5));
        b.row("c", who("C", 3), known(3));
        b.top(1);
        if let Some(key) = follow {
            b.follow(key);
        }
        let m = b.build().unwrap();
        let l = layout_of(&kit, &m, None, 600.0, 300.0);
        assert_eq!(l.shown, l.visible.len());
        l.visible.iter().map(|p| p.key.as_str().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(shown(None), ["north", "a"]);
    assert_eq!(shown(Some("a")), ["north", "a"]);
    assert_eq!(shown(Some("c")), ["north", "a", "south", "c"]);
}

#[test]
fn at_the_narrowest_size_every_race_figure_fits_beside_its_bar() {
    let italy = Paint::Recorded(scene_marks::Color::rgba(0x20, 0x51, 0x20, 255));
    for mode in [Mode::Dark, Mode::Light] {
        let tokens = Tokens::resolve(Theme::built_in(mode), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.55 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let mut b = BarsBuilder::race(1, "Manpower", Format::Integer);
        b.row("ITA#16", Who::named("Greater Italy", italy), known(2_951_060));
        b.row("JAP#48", who("Imperial Japan", 3), known(2_832_600));
        b.row("GER#1", who("German Reich", 1), known(2_750_520));
        b.ranked();
        let m = b.build().unwrap();
        let l = Bars::layout(&m, None, &BarsState::default(), Rect::new(10.0, 0.0, 250.0, 300.0), &cx);
        for row in &l.visible {
            let ends = row.labels.iter().map(|r| r.x1).fold(0.0f32, f32::max);
            assert!(ends <= l.geo.right + 0.5, "{mode:?}: {}'s figure ends at {ends}, inside the widget's right edge {}", row.key.as_str(), l.geo.right);
        }
        let row = l.visible.iter().find(|p| p.key.as_str() == "ITA#16").unwrap();
        let ink = row.marks.iter().find_map(|m| if let Mark::Text { axis: Some(0), text, ink, .. } = m { (glyph_string(text) == "2.95M").then_some(*ink) } else { None });
        assert_eq!(ink, Some(cx.ink(styles.bars.primary_ink)), "{mode:?}: the figure sits beside its bar in the value ink, the track shrunk to leave it room");
    }
}

#[test]
fn both_sides_of_a_butterfly_clear_three_to_one_in_both_themes() {
    for mode in [Mode::Dark, Mode::Light] {
        let tokens = Tokens::resolve(Theme::built_in(mode), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.55 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let mut b = BarsBuilder::butterfly(1, "Left", "Right", Format::Integer);
        b.sides_row("r", who("Region", 0), known(17), known(20));
        let m = b.build().unwrap();
        let l = Bars::layout(&m, None, &BarsState::default(), Rect::new(10.0, 0.0, 590.0, 200.0), &cx);
        let srgb = |c: scene_marks::Color| scene_style::Srgb8 { r: c.r(), g: c.g(), b: c.b() };
        let panel = srgb(cx.ink(ColourRole::GlassPanelFlat));
        for (axis, colour) in l.visible[0].marks.iter().filter_map(|m| if let Mark::Bar { axis, colour, .. } = m { Some((*axis, *colour)) } else { None }) {
            let ratio = scene_style::contrast_ratio(srgb(colour), panel);
            assert!(ratio >= 3.0, "{mode:?}: side {axis} reaches {ratio}:1");
        }
    }
}

#[test]
fn a_delta_that_breaks_the_forms_schema_is_refused() {
    let mut m = share_model(known(41));
    let mut race = m.clone().into_model();
    race.spec.0.form = Form::Race;
    let delta = m.diff(&race);
    let names = |r: &widget_core::Refusal| r.column.as_deref() == Some("value") && r.rule.contains("Race");
    assert!(matches!(m.apply(&delta), Err(widget_core::model::DeltaError::Refused(r)) if names(&r)), "the refusal names the column the race lacks");
    assert_eq!(m, share_model(known(41)), "a refused delta changes nothing");
    assert!(matches!(BarsModel::from_bytes(&race.to_bytes()), Err(widget_core::model::CodecError::Refused(r)) if names(&r)), "decode names it too");
}


#[test]
fn a_displaced_model_is_retired_on_every_path() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_model(), None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(share_model(known(41)), None);
    p.set_body(widget_core::Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false });
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.recycle(), Some(race_model()), "switching to a state body retires the displayed model");
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_model(), None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(share_model(known(41)), None);
    p.rebuild(&cx, Fades::NONE);
    p.resize((300.0, 200.0));
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.recycle(), Some(race_model()), "a layout-only rebuild keeps what is retired");
    assert_eq!(p.set_model(share_model(known(1)), None), None, "the displayed model is not handed back yet");
    assert_eq!(p.set_model(share_model(known(2)), None), Some(share_model(known(1))), "a superseded pending model comes back");
}

#[test]
fn drawing_inputs_change_only_through_setters_that_invalidate() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_model(), None);
    p.rebuild(&cx, Fades::NONE);
    assert!(!p.needs_rebuild(&cx));
    p.resize((300.0, 200.0));
    assert!(p.needs_rebuild(&cx) && p.size() == (300.0, 200.0));
    p.rebuild(&cx, Fades::NONE);
    let mut subject = p.subject().clone();
    subject.things = "brigades".into();
    p.set_subject(subject);
    assert!(p.needs_rebuild(&cx), "a new subject redraws");
    p.rebuild(&cx, Fades::NONE);
    let mut frame = p.frame().clone();
    frame.title = "Air size".into();
    p.set_frame(frame);
    assert!(p.needs_rebuild(&cx), "a new title redraws");
    assert!(matches!(p.body(), widget_core::Body::Picture));
}

fn nav(p: &mut widget_core::Panel<Bars>, cx: &Ctx<'_>, n: widget_core::Nav) {
    let _ = p.key(cx, n, widget_core::Mods::default(), 0);
}

fn race_of(rows: &[(&str, i64)]) -> Valid<BarsModel> {
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    for (i, (k, v)) in rows.iter().enumerate() {
        b.row(k, who(k, i as u8), known(*v));
    }
    b.build().unwrap()
}

#[test]
fn interaction_state_is_settled_when_the_displayed_model_changes() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(race_of(&[("A", 9), ("B", 5)]), None);
    p.rebuild(&cx, Fades::NONE);
    p.set_model(race_of(&[("A", 9)]), None);
    nav(&mut p, &cx, widget_core::Nav::End);
    assert_eq!(p.state().list.focus.as_ref().map(|t| t.row().map_or("", |k| k.as_str())), Some("B"), "input reads the displayed model");
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().list.focus, None, "B left with the model it was made for");
    let mut p = panel(&kit, (400.0, 200.0));
    p.set_model(big_race(1500), None);
    p.rebuild(&cx, Fades::NONE);
    let _ = p.wheel(&cx, Point::new(10.0, 100.0), Point::new(0.0, 20_000.0), widget_core::Step::Free);
    p.rebuild(&cx, Fades::NONE);
    assert!(p.state().list.scroll.at() > 1000.0);
    p.set_model(race_of(&[("A", 9), ("B", 5)]), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().list.scroll.at(), 0.0, "the scroll is clamped to the shorter list");
}

#[test]
fn a_one_sided_pair_row_focuses_and_explains_the_side_it_has() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BarsBuilder::opponents(1, "Casualties", Format::Integer);
    b.pair_row("r", None, Some(("O", who("Other", 3), known(5))));
    b.pair_row("s", Some((Who::new(TextValue::Pending(reason("name still loading")), Paint::Series(1)), known(4))), Some(("P", who("Rival", 2), known(6))));
    let m = b.build().unwrap();
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(m.clone(), None);
    p.rebuild(&cx, Fades::NONE);
    nav(&mut p, &cx, widget_core::Nav::Home);
    assert!(matches!(p.state().list.focus, Some(BarTarget::Opponent(..))), "{:?}", p.state().list.focus);
    assert_eq!(p.tooltip().map(|t| t.title).as_deref(), Some("Other"));
    let l = p.layout().unwrap();
    let tip = crate::tooltip(&m, l, &BarTarget::Opponent(RowKey::from("s"), Some(RowKey::from("P")))).expect("tooltip");
    assert_eq!(tip.title, "Rival");
    assert!(tip.rows.iter().all(|r| !matches!(&r.value, TipValue::Pending(x) if x.contains("name still loading"))), "{:?}", tip.rows);

    let mut b = BarsBuilder::opponents(1, "Casualties", Format::Integer);
    b.pair_row("r", None, Some(("O", who("Other", 3), known(5)))).detail("detail:war");
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    nav(&mut p, &cx, widget_core::Nav::Home);
    assert_eq!(p.key(&cx, widget_core::Nav::Activate, widget_core::Mods::default(), 0), vec![widget_core::Intent::OpenDetail(widget_core::family::Open::new("detail:war", "O"))], "the facing side opens its own member, not the row's");
}

#[test]
fn headings_are_not_navigable() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.section("north", "North");
    b.row("a", who("A", 1), known(10));
    b.section("south", "South");
    b.row("b", who("B", 2), known(5));
    let mut p = panel(&kit, (400.0, 300.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    nav(&mut p, &cx, widget_core::Nav::Home);
    assert_eq!(p.state().list.focus.as_ref().map(|t| t.row().map_or("", |k| k.as_str())), Some("a"));
    nav(&mut p, &cx, widget_core::Nav::Down);
    assert_eq!(p.state().list.focus.as_ref().map(|t| t.row().map_or("", |k| k.as_str())), Some("b"), "Down skips the South heading");
    nav(&mut p, &cx, widget_core::Nav::Up);
    nav(&mut p, &cx, widget_core::Nav::Up);
    assert_eq!(p.state().list.focus.as_ref().map(|t| t.row().map_or("", |k| k.as_str())), Some("a"));
}

fn partial(v: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason("2 days unread"), Bound::Partial)
}

fn finite(m: &Mark) -> bool {
    let rect = |r: &scene_marks::Tween<Rect>| [r.from, r.to].iter().all(|r| [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite()));
    match m {
        Mark::Bar { rect: r, .. } | Mark::Hatched { rect: r, .. } | Mark::Outline { rect: r, .. } => rect(r),
        Mark::Tick { x, .. } => x.from.is_finite() && x.to.is_finite(),
        Mark::Text { origin, .. } => [origin.from, origin.to].iter().all(|p| p.x.is_finite() && p.y.is_finite()),
        Mark::Band { rect: r, .. } | Mark::Focus { rect: r } | Mark::Art { rect: r, .. } | Mark::Rule { rect: r, .. } | Mark::From(crate::layout::Drill { from: r, .. }) => [r.x0, r.y0, r.x1, r.y1].iter().all(|v| v.is_finite()),
        Mark::Leaving => true,
        Mark::Shown { .. } | Mark::Own(_) => true,
    }
}

fn reading(m: &BarsModel, l: &BarsLayout, key: &str) -> Vec<(String, Shown)> {
    let mut d: Vec<(String, Shown)> = Bars::drawn(m, l).into_iter().filter(|d| &*d.subject == key).map(|d| (d.fact, d.shown)).collect();
    d.sort();
    d.dedup();
    d
}

fn shown_as(m: &BarsModel, l: &BarsLayout, key: &str, fact: &str) -> Option<Shown> {
    reading(m, l, key).into_iter().find(|(f, _)| f == fact).map(|(_, s)| s)
}

fn tip_of(m: &BarsModel, key: &str, target: BarTarget) -> widget_core::Tooltip {
    let kit = Kit::new();
    let l = layout_of(&kit, m, None, 600.0, 200.0);
    let _ = key;
    crate::tooltip(m, &l, &target).expect("tooltip")
}

#[test]
fn a_total_with_a_target_and_unread_parts_shows_each_part_as_missing() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &two_parts());
    b.scale_max(Fixed::integer(150));
    b.row("r", who("Region", 1), known(100)).target(known(120)).parts([(Arc::from("a"), Value::NotRecorded(reason("unread"))), (Arc::from("b"), Value::NotRecorded(reason("unread")))]);
    b.row("s", who("South", 2), known(100)).parts([(Arc::from("a"), known(40))]);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let parts = |key: &str| reading(&m, &l, key).into_iter().filter(|(f, _)| f.starts_with("part:")).collect::<Vec<_>>();
    assert_eq!(parts("r"), vec![("part:a".to_owned(), Shown::Missing), ("part:b".to_owned(), Shown::Missing)], "with a target, unread parts are still shown as missing");
    assert_eq!(parts("s"), vec![("part:a".to_owned(), Shown::Exact), ("part:b".to_owned(), Shown::Missing)], "an empty declared part is unread");
    let r = l.placed(&RowKey::from("r")).unwrap();
    assert!(r.spoken.spoken.contains("Alpha") && r.spoken.spoken.contains("Beta"), "{}", r.spoken.spoken);
    let s = l.placed(&RowKey::from("s")).unwrap();
    assert!(s.spoken.spoken.contains("Beta"), "{}", s.spoken.spoken);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("s"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Beta" && matches!(r.value, TipValue::NotRecorded(_))), "{:?}", tip.rows);
}

#[test]
fn every_drawn_fact_is_spoken_and_in_the_tooltip() {
    let kit = Kit::new();
    let signed = Format::Number(NumberFormat::new(0).signed());
    let mut b = BarsBuilder::net(9, "Net", signed, ("In", "Out"), Format::Integer);
    b.row("oil", who("Oil", 7), known(-13)).in_out(known(11), known(24)).caption(tv("Short a day"));
    let m = b.build().unwrap();
    let p = &layout_of(&kit, &m, None, 640.0, 240.0).visible[0];
    for s in ["Short a day", "In 11", "Out 24"] {
        assert!(p.spoken.spoken.contains(s), "net speaks {s}: {}", p.spoken.spoken);
    }
    let m = share_model(known(41));
    let p = layout_of(&kit, &m, None, 680.0, 220.0).placed(&RowKey::from("reg:poland")).cloned().unwrap();
    assert!(p.spoken.spoken.contains("90 air wings"), "a share readout is spoken: {}", p.spoken.spoken);
    let mut b = BarsBuilder::stacked(9, "Divisions", Format::Integer, &two_parts());
    b.share_row("r", who("Supply", 0), known(100), [(Arc::from("a"), known(72)), (Arc::from("b"), known(28))]).readout(Readout::of(tv("100 divisions")));
    let p = &layout_of(&kit, &b.build().unwrap(), None, 900.0, 120.0).visible[0];
    assert!(p.spoken.spoken.contains("100 divisions"), "a stacked readout is spoken: {}", p.spoken.spoken);
    let mut b = BarsBuilder::stacked_pair(1, "Top", "Bottom", Format::Integer);
    b.sides_row("r", who("Region", 1), known(3), known(4)).readout(Readout::of(tv("7 in all")));
    let p = &layout_of(&kit, &b.build().unwrap(), None, 700.0, 200.0).visible[0];
    assert!(p.spoken.spoken.contains("7 in all"), "a stacked-pair readout is spoken: {}", p.spoken.spoken);
    let mut b = BarsBuilder::butterfly(1, "Left", "Right", Format::Integer);
    b.ratio(RatioTone::Neutral, 2);
    b.sides_row("r", who("Region", 1), known(3), known(4));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 900.0, 200.0);
    assert!(l.geo.show_readout);
    assert_eq!(shown_as(&m, &l, "r", "ratio"), Some(Shown::Exact), "a butterfly draws the ratio it makes room for");
    assert!(l.visible[0].spoken.spoken.contains("Right \u{f7} Left 1.33"), "and speaks it: {}", l.visible[0].spoken.spoken);
    let mut b = BarsBuilder::race(5, "Fuel", Format::Integer);
    b.row("navy", who("Navy", 4), known(31)).target(known(42)).readout(Readout { primary: tv("31 / 42"), note: Some(tv("a day")), shortfall: Some(tv("\u{2212}11")) });
    let m = b.build().unwrap();
    let tip = tip_of(&m, "navy", BarTarget::Row(RowKey::from("navy")));
    let all: String = tip.rows.iter().map(|r| format!("{:?}", r.value)).collect();
    let shortfall = tip.rows.iter().find(|r| r.label == crate::facts::SHORTFALL).map(|r| &r.value);
    assert!(matches!(shortfall, Some(TipValue::Figure(f)) if f == "11") && !all.contains("31 / 42"), "the race tooltip lists the shortfall as a row and does not repeat the readout whose figures are rows: {:?}", tip.rows);
}

#[test]
fn a_partial_figure_is_a_plain_number_wherever_it_is_drawn() {
    let kit = Kit::new();
    let net = |v: Value, inflow: Value| {
        let mut b = BarsBuilder::net(9, "Net", Format::Integer, ("In", "Out"), Format::Integer);
        b.row("r", who("Oil", 7), v).in_out(inflow, known(2));
        b.build().unwrap()
    };
    let split = |v: Value| {
        let mut b = BarsBuilder::opponents(1, "Casualties", Format::Integer);
        b.pair_row("r", Some((who("Ours", 1), v)), Some(("O", who("Theirs", 2), known(17))));
        b.build().unwrap()
    };
    let pair = |v: Value| {
        let mut b = BarsBuilder::stacked_pair(1, "Top", "Bottom", Format::Integer);
        b.sides_row("r", who("Region", 1), v, known(20));
        b.build().unwrap()
    };
    let race = |v: Value, readout: bool| {
        let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
        b.scale_max(Fixed::integer(20)).axis(AxisChoice::Off);
        let row = b.row("r", who("Region", 1), v);
        if readout {
            row.readout(Readout::of(tv("17 of 20")));
        }
        b.build().unwrap()
    };
    let narrowest = kit.styles.bars.short_below - 20.0;
    let cases: Vec<(&str, Box<dyn Fn(Value) -> Valid<BarsModel>>, f32, &str)> = vec![
        ("net value", Box::new(move |v| net(v, known(1))), 640.0, "value"),
        ("net in", Box::new(move |v| net(known(3), v)), 640.0, "in"),
        ("split side", Box::new(split), 640.0, "ours"),
        ("stacked-pair side", Box::new(pair), 640.0, "left"),
        ("race at its narrowest", Box::new(move |v| race(v, false)), narrowest, "value"),
        ("race beside its readout", Box::new(move |v| race(v, true)), 900.0, "value"),
        ("share label", Box::new(|v| shares_of(known(100), v, known(50))), 600.0, "part:a share"),
    ];
    for (what, model, w, fact) in cases {
        let at = |v: Value| {
            let m = model(v);
            let l = layout_of(&kit, &m, None, w, 200.0);
            shown_as(&m, &l, "r", fact)
        };
        assert_eq!(at(partial(17)), Some(Shown::Exact), "{what}: a partial 17 is a plain number");
        assert_eq!(at(known(17)), Some(Shown::Exact), "{what}: an exact 17 is shown as exact");
    }
}

#[test]
fn share_tooltips_give_each_count_and_each_share_its_own_state() {
    let m = shares_of(Value::NotRecorded(reason("whole unread")), known(40), known(60));
    let tip = tip_of(&m, "r", BarTarget::Row(RowKey::from("r")));
    let alpha = tip.rows.iter().find(|r| r.label == "Alpha").expect("Alpha");
    assert_eq!(alpha.value, TipValue::Figure("40".into()), "a known count beside an unread whole stays exact");
    let m = shares_of(known(100), partial(40), known(60));
    let tip = tip_of(&m, "r", BarTarget::Row(RowKey::from("r")));
    assert!(tip.rows.iter().any(|r| r.label == "Alpha" && matches!(&r.value, TipValue::Partial { figure, reason, .. } if figure == "40" && reason == "2 days unread")), "a partial count keeps its qualification, and the share the row prints leaves the card: {:?}", tip.rows);
    let m = shares_of(Value::partial(Fixed::ZERO, reason("3 days unread"), Bound::Partial), Value::Zero, Value::Zero);
    let tip = tip_of(&m, "r", BarTarget::Row(RowKey::from("r")));
    let said: String = tip.rows.iter().map(|r| format!("{:?}", r.value)).collect();
    assert!(said.matches("3 days unread").count() >= 2, "a partial zero whole keeps its reason in every share: {:?}", tip.rows);
    let kit = Kit::new();
    let p = &layout_of(&kit, &m, None, 600.0, 200.0).visible[0];
    assert!(!p.spoken.spoken.contains("3 days unread"), "the reason is never spoken: {}", p.spoken.spoken);
}

#[test]
fn parts_that_exceed_their_whole_withhold_the_composition_and_keep_the_counts() {
    let kit = Kit::new();
    for (a, b) in [(80, 80), (150, 0)] {
        let m = shares_of(known(100), known(a), known(b));
        let l = layout_of(&kit, &m, None, 600.0, 200.0);
        let p = &l.visible[0];
        let shown = reading(&m, &l, "r");
        assert!(shown.contains(&("composition".to_owned(), Shown::Withheld)), "{a}+{b} of 100: {shown:?}");
        assert!(!shown.iter().any(|(f, _)| f.ends_with("share")), "no share is drawn: {shown:?}");
        assert!(p.spoken.spoken.contains(&format!("Alpha {a}")), "{}", p.spoken.spoken);
        assert!(!p.spoken.spoken.contains("more than the whole"), "the reason is never spoken: {}", p.spoken.spoken);
        let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).unwrap();
        assert!(tip.rows.iter().any(|r| r.label == "Alpha" && r.value == TipValue::Figure(a.to_string())), "{:?}", tip.rows);
        assert!(tip.rows.iter().any(|r| matches!(&r.value, TipValue::NotApplicable(x) if x.contains("more than the whole"))), "{:?}", tip.rows);
    }
}

#[test]
fn a_part_new_in_the_next_reading_and_a_race_from_zero_tween_by_key() {
    let kit = Kit::new();
    let three = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1)), PartSpec::new("c", "Gamma", Paint::Series(2))];
    let now = shares_of(known(100), known(50), known(50));
    let mut x = BarsBuilder::shares(1, "Total", Format::Integer, &three);
    x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(40)), (Arc::from("b"), known(30)), (Arc::from("c"), known(30))]);
    let next = x.build().unwrap();
    let bars = bar_rects(&layout_of(&kit, &now, Some(&next), 600.0, 200.0).visible[0]);
    assert_eq!(bars.len(), 3, "{bars:?}");
    assert!(bars.iter().any(|b| b.from.width() <= 1e-6 && (b.to.width() - 0.3).abs() < 0.02), "Gamma tweens in: {bars:?}");
    let race = |total: Value, a: Value, b: Value| {
        let mut x = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &two_parts());
        x.scale_max(Fixed::integer(100));
        x.row("r", who("Region", 1), total).parts([(Arc::from("a"), a), (Arc::from("b"), b)]);
        x.build().unwrap()
    };
    let l = layout_of(&kit, &race(Value::Zero, Value::Zero, Value::Zero), Some(&race(known(100), known(60), known(40))), 600.0, 200.0);
    let bars = bar_rects(&l.visible[0]);
    assert_eq!(bars.len(), 2, "a segmented race from zero keeps its segments: {bars:?}");
    assert!((bars[0].to.x1 - 60.0).abs() < 2.0, "{bars:?}");
}

#[test]
fn a_crossing_switches_sign_and_an_opening_shortfall_is_drawn() {
    let kit = Kit::new();
    let net = |v: i64| {
        let mut b = BarsBuilder::net(9, "Net", Format::Integer, ("In", "Out"), Format::Integer);
        b.scale_max(Fixed::integer(10));
        b.row("r", who("Oil", 7), known(v));
        b.build().unwrap()
    };
    let p = layout_of(&kit, &net(10), Some(&net(-10)), 640.0, 200.0).visible[0].clone();
    let neg = kit.cx().ink(ColourRole::Negative);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Bar { colour, rect, .. } if *colour == neg && rect.to.x1 < 0.0)), "the end below zero takes the negative fill: {:?}", p.marks);
    let race = |v: i64| {
        let mut b = BarsBuilder::race(1, "Fuel", Format::Integer);
        b.scale_max(Fixed::integer(100)).axis(AxisChoice::Off);
        b.row("r", who("Navy", 4), known(v)).target(known(100));
        b.build().unwrap()
    };
    let p = layout_of(&kit, &race(100), Some(&race(40)), 640.0, 200.0).visible[0].clone();
    let need = kit.cx().ink(ColourRole::Negative).with_alpha(kit.styles.bars.need_fill_opacity);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Bar { colour, rect, .. } if *colour == need && rect.from.width() <= 1e-3 && (rect.to.x0 - 40.0).abs() < 0.5 && (rect.to.x1 - 100.0).abs() < 0.5)), "the shortfall that opens is drawn: {:?}", p.marks);
}

#[test]
fn extreme_proportions_give_finite_geometry() {
    let kit = Kit::new();
    let tiny = Value::known(Fixed::new(1, 30).unwrap());
    let race = |total: Value, b: Value| {
        let mut x = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &two_parts());
        x.scale_max(Fixed::integer(100_000_000_000_000_000_000)).axis(AxisChoice::Off);
        x.row("r", who("Region", 1), total).parts([(Arc::from("a"), Value::Zero), (Arc::from("b"), b)]);
        x.build().unwrap()
    };
    let mut m = race(known(5), known(5));
    let changed = race(tiny.clone(), tiny);
    m.apply(&m.diff(&changed)).expect("a schema-valid delta");
    for next in [None, Some(&*changed)] {
        let l = layout_of(&kit, &m, next, 600.0, 200.0);
        let p = &l.visible[0];
        assert!(p.marks.iter().all(finite), "{:?}", p.marks);
        assert!(p.labels.iter().all(|r| [r.x0, r.x1].iter().all(|v| v.is_finite())), "{:?}", p.labels);
    }
}

#[test]
fn one_rule_set_refuses_what_a_form_cannot_draw() {
    let mut m = shares_of(known(100), known(40), known(60));
    let mut broken = m.clone().into_model();
    let a = broken.rows.column("part:a").unwrap();
    broken.rows.set(0, a, widget_core::model::Cell::Value(known(-1)));
    let before = m.clone();
    let named = |r: &widget_core::Refusal| r.row.as_ref().map(|k| k.as_str()) == Some("r") && r.column.as_deref() == Some("part:a");
    assert!(matches!(m.apply(&m.diff(&broken)), Err(widget_core::model::DeltaError::Refused(r)) if named(&r)), "a negative share part is refused by row and column");
    assert_eq!(m, before, "and changes nothing");
    assert!(BarsModel::from_bytes(&broken.to_bytes()).is_err(), "decode refuses it too");
    let dup = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("a", "Again", Paint::Series(1))];
    assert!(BarsBuilder::shares(1, "Total", Format::Integer, &dup).build().is_err(), "duplicate part keys");
    let mut cols = before.rows.columns().to_vec();
    cols.push(cols[a].clone());
    let twice = BarsModel { hour: 1, spec: before.spec.clone(), rows: widget_core::model::Table::new(cols) };
    assert!(BarsModel::from_bytes(&twice.to_bytes()).is_err(), "decode refuses a repeated column key");
    let mut b = BarsBuilder::stacked_pair(1, "Top", "Bottom", Format::Integer);
    b.sides_row("r", who("Region", 1), known(-7), known(2));
    assert!(b.build().is_err(), "a stacked-pair side cannot be negative");
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("r", who("Region", 1), known(-7));
    assert!(b.build().is_err(), "a race bar cannot be negative");
    let mut b = BarsBuilder::opponents(1, "Casualties", Format::Integer);
    b.pair_row("r", Some((who("Ours", 1), known(-7))), None);
    assert!(b.build().is_err(), "a split side cannot be negative");
    let mut b = BarsBuilder::net(1, "Net", Format::Integer, ("In", "Out"), Format::Integer);
    b.row("r", who("Oil", 1), known(-7));
    assert!(b.build().is_ok(), "a net row is signed");
}

#[test]
fn a_state_settled_by_a_new_model_is_the_state_its_rows_are_drawn_with() {
    let kit = Kit::new();
    let cx = kit.cx();
    let three = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1))];
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(shares_of(known(100), known(20), known(80)), None);
    p.rebuild(&cx, Fades::NONE);
    let row = p.layout().unwrap().row_rect(0);
    let beta = (0..600).map(|x| Point::new(x as f32, row.centre().y)).find(|&at| matches!(p.over(at), Some(Target::Body(BarTarget::Part(_, k))) if &*k == "part:b")).expect("Beta under the pointer");
    let _ = p.pointer_move(&cx, beta);
    let mut x = BarsBuilder::shares(1, "Total", Format::Integer, &three[..1]);
    x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(20))]);
    p.set_model(x.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.state().list.hover, None, "Beta left with its column");
    let hovered = |p: &widget_core::Panel<Bars>| p.layout().unwrap().visible[0].marks.iter().any(|m| matches!(m, Mark::Band { role: ColourRole::RowHover, .. }));
    assert!(!hovered(&p), "the rows are drawn with the settled state, not the one it replaced");
}

#[test]
fn each_composed_fact_carries_its_own_state_and_derived_figures_inherit_theirs() {
    use crate::facts::{Shape, compose};
    use widget_core::ValueKind;
    let shares = |m: &BarsModel| {
        let cols = crate::Cols::of(&m.rows);
        let f = compose(&m.rows, &cols, &m.spec.0, 0);
        let Shape::Shares { parts, .. } = &f.shape else { panic!("a share row") };
        (f.withheld.is_some(), parts.iter().map(|p| (p.count.value().kind(), p.share.as_ref().map(|s| s.value().kind()))).collect::<Vec<_>>())
    };
    assert_eq!(shares(&shares_of(known(100), known(80), known(80))), (true, vec![(ValueKind::Known, None), (ValueKind::Known, None)]), "the counts stay, the shares are withheld");
    assert_eq!(shares(&shares_of(known(100), partial(40), known(60))).1[0], (ValueKind::Partial, Some(ValueKind::Partial)), "a partial count makes a partial share");
    assert_eq!(shares(&shares_of(Value::NotRecorded(reason("unread")), known(40), known(60))).1[0], (ValueKind::Known, Some(ValueKind::NotRecorded)), "an unread whole leaves the count exact");
    let mut b = BarsBuilder::race(1, "Fuel", Format::Integer);
    b.row("r", who("Navy", 1), partial(40)).target(known(100));
    let m = b.build().unwrap();
    let f = compose(&m.rows, &crate::Cols::of(&m.rows), &m.spec.0, 0);
    let Shape::Race { shortfall: Some(s), .. } = &f.shape else { panic!("a shortfall") };
    assert_eq!((s.value().kind(), s.value().measured()), (ValueKind::Partial, Some(Fixed::integer(60))), "the shortfall inherits the partial reading");
}

#[test]
fn geometry_that_is_not_finite_never_leaves_layout() {
    let at = |x: f32| Mark::Bar { axis: 0, rect: scene_marks::Tween::from(Rect::new(0.0, 0.0, x, 1.0)), colour: scene_marks::Color::TRANSPARENT, corners: Corners::SQUARE, radius: 0.0, sign: crate::layout::Sign::Any };
    assert!(crate::layout::drawable(&[at(1.0)], &[Rect::new(0.0, 0.0, 1.0, 1.0)], &[]));
    assert!(!crate::layout::drawable(&[at(f32::NAN)], &[], &[]));
    assert!(!crate::layout::drawable(&[], &[Rect::new(0.0, 0.0, f32::INFINITY, 1.0)], &[]));
}

#[test]
fn independent_facts_hold_on_the_kept_and_the_rebuilt_panel() {
    use widget_core::testing::{Expected, Poke, Step, expected_facts_hold};
    let kit = Kit::new();
    let view = |l: &BarsLayout| placed(&l.visible).join("\n");
    let check = bars_kit(&kit, &view, &[], 0);
    let size = (600.0, 200.0);
    let step = |m: Valid<BarsModel>, next: Option<Valid<BarsModel>>, pokes: Vec<Poke>| Step { model: Some((m, next)), revision: 0, size, pokes };
    use widget_core::Panel;
    let row = |p: &Panel<Bars>| p.layout().and_then(|l| l.placed(&RowKey::from("r")).cloned()).ok_or_else(|| "no row".to_owned());
    let eighth = |p: &Panel<Bars>| {
        let r = row(p)?;
        if r.spoken.spoken.contains("1 (12.5%)") { Ok(()) } else { Err(r.spoken.spoken) }
    };
    let withheld = |p: &Panel<Bars>| {
        let r = row(p)?;
        let shown = p.drawn();
        if shown.iter().any(|d| d.fact == "composition" && d.shown == Shown::Withheld) && !r.spoken.spoken.contains("more than the whole") { Ok(()) } else { Err(format!("{shown:?} {:?}", r.spoken)) }
    };
    let unread_whole = shares_of(Value::NotRecorded(reason("whole unread")), known(40), known(60));
    let over_row = {
        let mut p = Panel::<Bars>::new(check.frame.clone(), check.subject.clone(), size);
        p.set_body(widget_core::Body::Picture);
        p.set_model(unread_whole.clone(), None);
        p.rebuild(&kit.cx(), Fades::NONE);
        p.layout().expect("laid out").row_rect(0).centre()
    };
    let count_exact = |p: &Panel<Bars>| {
        let tip = p.tooltip().ok_or("no tooltip")?;
        match tip.rows.iter().find(|r| r.label == "Alpha") {
            Some(r) if r.value == TipValue::Figure("40".into()) => Ok(()),
            other => Err(format!("{other:?}")),
        }
    };
    let shown_in = |p: &Panel<Bars>, fact: &str| p.drawn().into_iter().find(|d| d.fact == fact).map(|d| d.shown);
    let narrow_partial = move |p: &Panel<Bars>| match shown_in(p, "part:a share") {
        Some(Shown::Exact) => Ok(()),
        other => Err(format!("shown as {other:?}")),
    };
    let filled_partial = move |p: &Panel<Bars>| match (shown_in(p, "part:a share"), shown_in(p, "part:b share"), shown_in(p, "whole")) {
        (Some(Shown::Exact), Some(Shown::Exact), Some(Shown::Exact)) => Ok(()),
        other => Err(format!("shown as {other:?}")),
    };
    let facts = [
        Expected { name: "a known 1 of 8 shows an exact 12.5%", steps: vec![step(shares_of(known(8), known(1), known(7)), None, Vec::new())], holds: &eighth },
        Expected { name: "parts over their whole withhold the shares and keep the counts", steps: vec![step(shares_of(known(100), known(80), known(80)), None, Vec::new())], holds: &withheld },
        Expected { name: "a partial share too narrow for its label is a plain share", steps: vec![step(shares_of(known(100), partial(2), known(98)), None, Vec::new())], holds: &narrow_partial },
        Expected { name: "an at-least whole filled by known parts shows every share plain", steps: vec![step(shares_of(Value::partial(Fixed::integer(100), reason("2 days unread"), Bound::AtLeast), known(60), known(40)), None, Vec::new())], holds: &filled_partial },
        Expected { name: "a known count beside an unread whole stays exact", steps: vec![step(unread_whole.clone(), None, Vec::new()), step(unread_whole, None, vec![Poke::Move(over_row)])], holds: &count_exact },
    ];
    let result = expected_facts_hold(&check, &facts);
    assert_eq!(result, Ok(()));
}


#[test]
fn clearing_hands_back_the_pending_model_and_retires_the_shown_one() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut p = panel(&kit, (480.0, 300.0));
    p.set_model(race_model(), None);
    p.rebuild(&cx, Fades::NONE);
    let pending = big_race(3);
    assert_eq!(p.set_model(pending.clone(), None), None);
    assert_eq!(p.clear_model(), Some(pending), "the model never displayed comes back to the caller");
    assert_eq!(p.recycle(), Some(race_model()), "the model on screen is retired");
    let mut p = panel(&kit, (480.0, 300.0));
    p.set_model(race_model(), None);
    assert_eq!(p.clear_model(), Some(race_model()), "a model never laid out is handed back, not retired");
    assert_eq!(p.recycle(), None);
}

#[test]
fn a_partial_share_is_a_plain_share_however_narrow_its_segment() {
    let kit = Kit::new();
    let m = shares_of(known(100), partial(2), known(98));
    for w in [600.0, 320.0] {
        let l = layout_of(&kit, &m, None, w, 200.0);
        assert_eq!(shown_as(&m, &l, "r", "part:a share"), Some(Shown::Exact), "at {w}: a 2% partial share too narrow for its label");
        assert_eq!(shown_as(&m, &l, "r", "part:b share"), Some(Shown::Exact), "at {w}: an exact share beside it stays exact");
    }
}

#[test]
fn a_partial_whole_whose_known_parts_fill_the_track_shows_every_share_plain() {
    let kit = Kit::new();
    let m = shares_of(Value::partial(Fixed::integer(100), reason("2 days unread"), Bound::AtLeast), known(60), known(40));
    for w in [900.0, 320.0] {
        let l = layout_of(&kit, &m, None, w, 200.0);
        for fact in ["part:a share", "part:b share"] {
            assert_eq!(shown_as(&m, &l, "r", fact), Some(Shown::Exact), "at {w}: {fact} of an at-least whole is plain");
        }
        assert_eq!(shown_as(&m, &l, "r", "whole"), Some(Shown::Exact), "at {w}");
    }
}

#[test]
fn a_negative_whole_with_withheld_parts_is_a_signed_fact_at_every_width() {
    let kit = Kit::new();
    let withheld = || Value::NotApplicable(reason("the breakdown is not shown below zero"));
    let negative = |whole: Value| {
        let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &two_parts());
        b.share_row("r", who("Region", 1), whole, [(Arc::from("a"), withheld()), (Arc::from("b"), withheld())]);
        b.build()
    };
    let m = negative(known(-12)).expect("a negative whole whose parts are all withheld is a value the model accepts");
    let mut b = BarsBuilder::stacked(1, "Total", Format::Integer, &two_parts());
    b.share_row("r", who("Region", 1), known(-12), [(Arc::from("a"), known(3)), (Arc::from("b"), withheld())]);
    assert!(matches!(b.build(), Err(BuildError::Negative { .. })), "a negative whole cannot hold a measured part");
    let f = crate::facts::compose(&m.rows, &crate::Cols::of(&m.rows), &m.spec.0, 0);
    assert!(f.withheld.is_some(), "the composition is withheld by name");
    let crate::facts::Shape::Shares { whole, .. } = &f.shape else { panic!("a share row") };
    assert_eq!(whole.value().measured(), Some(Fixed::integer(-12)));
    for w in [900.0, 320.0] {
        let l = layout_of(&kit, &m, None, w, 200.0);
        let p = &l.visible[0];
        assert!(p.spoken.spoken.contains("\u{2212}12"), "at {w}: {}", p.spoken.spoken);
        assert_eq!(shown_as(&m, &l, "r", "whole"), Some(Shown::Exact), "at {w}: the signed figure is drawn");
        assert_eq!(shown_as(&m, &l, "r", "composition"), Some(Shown::Withheld), "at {w}");
        let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("r"))).unwrap();
        assert!(tip.rows.iter().any(|r| r.label == "Total" && r.value == TipValue::Figure("\u{2212}12".into())), "at {w}: {:?}", tip.rows);
    }
    let mut ok = shares_of(known(100), known(40), known(60));
    let mut broken = negative(known(-12)).unwrap().into_model();
    let a = broken.rows.column("part:a").unwrap();
    broken.rows.set(0, a, widget_core::model::Cell::Value(known(3)));
    let before = ok.clone();
    let mut start = negative(known(-12)).unwrap();
    assert!(matches!(start.apply(&start.diff(&broken)), Err(widget_core::model::DeltaError::Refused(r)) if r.column.as_deref() == Some("whole")), "a delta that gives a negative whole a measured part is refused");
    assert_eq!(ok.apply(&ok.diff(&before)), Ok(()));
}

#[test]
fn art_that_is_not_shown_is_a_placeholder_and_never_a_sentence() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = race_model();
    let l = Bars::layout(&m, None, &BarsState::default(), canvas(&kit, 540.0, 260.0), &cx);
    let ger = l.placed(&RowKey::from("GER")).expect("GER placed");
    assert!(!ger.spoken.spoken.contains("picture not available"), "{}", ger.spoken.spoken);
    assert_eq!(shown_as(&m, &l, "GER", "art"), Some(Shown::Missing));
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("GER"))).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Picture"), "{:?}", tip.rows);
    assert_eq!(shown_as(&m, &l, "USA", "art"), None, "a row without art says nothing about it");
    struct Placeholder;
    impl widget_core::ArtAtlas for Placeholder {
        fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
            Some(scene_marks::ArtId(1))
        }
        fn placeholder(&self, sprite: scene_marks::ArtId) -> bool {
            sprite == scene_marks::ArtId(1)
        }
    }
    struct Placed;
    impl widget_core::ArtAtlas for Placed {
        fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
            Some(scene_marks::ArtId(2))
        }
    }
    let body = canvas(&kit, 540.0, 260.0);
    let named = Bars::layout(&m, None, &BarsState::default(), body, &kit.cx().with_art(&Placeholder));
    assert_eq!(shown_as(&m, &named, "GER", "art"), Some(Shown::Missing), "art the renderer could only hold as a placeholder is named");
    let placed = Bars::layout(&m, None, &BarsState::default(), body, &kit.cx().with_art(&Placed));
    assert_eq!(shown_as(&m, &placed, "GER", "art"), None, "placed art needs no name");
    assert!(!placed.placed(&RowKey::from("GER")).unwrap().spoken.spoken.contains("picture"));
}

#[test]
fn a_row_with_no_recorded_paint_takes_the_missing_mark_binding() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("r", Who::unpainted(TextValue::Known(widget_core::Text::new("Region").unwrap())), known(5));
    let m = b.build().unwrap();
    assert_eq!(m.rows.cell(0, m.rows.column(crate::col::PAINT).unwrap()), &widget_core::model::Cell::Empty, "no colour is written into the model");
    let p = &layout_of(&kit, &m, None, 500.0, 200.0).visible[0];
    let missing = kit.cx().ink(kit.styles.bars.missing_mark);
    assert!(p.marks.iter().any(|m| matches!(m, Mark::Bar { colour, .. } if *colour == missing)), "{:?}", p.marks);
    for mode in [Mode::Dark, Mode::Light] {
        let mut kit = Kit { tokens: Tokens::resolve(Theme::built_in(mode), Scale::ONE), ..Kit::new() };
        kit.styles.bars.value_placement = scene_style::BarsValuePlacement::Inside;
        let p = &layout_of(&kit, &m, None, 500.0, 200.0).visible[0];
        let primary = kit.cx().ink(kit.styles.bars.primary_ink);
        let ink = p.marks.iter().find_map(|m| match m { Mark::Text { text, ink, .. } if glyph_string(text) == "5" => Some(*ink), _ => None }).expect("the figure is drawn");
        assert_ne!(ink, primary, "{mode:?}: the figure sits inside the bar, in a fill ink");
        let s = |c: scene_marks::Color| scene_style::Srgb8::new(c.r(), c.g(), c.b());
        let drawn = widget_core::ctx::over(kit.cx().ink(kit.styles.bars.missing_mark), kit.cx().ink(ColourRole::GlassPanelFlat));
        let ratio = scene_style::contrast_ratio(s(widget_core::ctx::over(ink, drawn)), s(drawn));
        assert!(ratio >= scene_style::text_floor(), "{mode:?}: a figure inside the bar reads as text against the bar as drawn over the panel: {ratio:.2}:1");
    }
}

#[test]
fn a_withheld_ranking_draws_no_dash_and_the_list_says_nothing_about_why() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("a", who("Alpha", 1), known(10));
    b.row("b", who("Beta", 2), Value::NotRecorded(reason("not read")));
    b.row("c", who("Gamma", 3), Value::NotApplicable(reason("no army")));
    b.sorted(Direction::Descending).ranked();
    let m = b.build().unwrap();
    assert!(m.spec.0.unranked.is_some(), "an unread contender withholds the ranking; a not-applicable one does not count");
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 300.0));
    assert_eq!(shown_as(&m, &d.layout, "a", "rank"), Some(Shown::Withheld));
    assert_eq!(shown_as(&m, &d.layout, "a", "value"), Some(Shown::Exact));
    assert!(!d.layout.geo.ranked && !texts(&d.layout, "a").contains(&"\u{2014}".to_owned()), "a ranking withheld for every row reserves no rank column and draws no dash");
    assert!(d.scene.semantics().iter().all(|n| !n.name.contains("not recorded") && !n.name.contains("incomplete")), "nothing says why");
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Row(RowKey::from("a"))).unwrap();
    assert!(tip.rows.iter().all(|r| r.label != "Rank"), "a ranking withheld for the whole set is no fact of the row: its card says nothing of rank rather than Not Recorded on every row: {:?}", tip.rows);
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("a", who("Alpha", 1), known(10));
    b.row("c", who("Gamma", 3), Value::NotApplicable(reason("no army")));
    b.sorted(Direction::Descending).ranked();
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 300.0);
    assert_eq!((m.spec.0.unranked.clone(), shown_as(&m, &l, "a", "rank")), (None, Some(Shown::Exact)));
}

#[test]
fn a_missing_breakdown_draws_the_missing_mark_beside_its_known_whole() {
    let kit = Kit::new();
    let mut b = BarsBuilder::shares(1, "Battalions", Format::Integer, &[]);
    b.share_row("GER", who("German Reich", 1), known(12), []);
    b.unsplit("The composition table is unavailable at this hour.");
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "GER", "whole"), Some(Shown::Exact));
    assert_eq!(shown_as(&m, &l, "GER", "composition"), Some(Shown::Missing));
    let p = &l.visible[0];
    assert!(!p.spoken.spoken.contains("composition table is unavailable"), "the reason is never spoken: {}", p.spoken.spoken);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("GER"))).unwrap();
    assert!(tip.rows.iter().any(|r| matches!(&r.value, TipValue::NotRecorded(x) if x.contains("unavailable"))), "{:?}", tip.rows);
}

#[test]
fn a_partly_known_caption_is_plain_and_keeps_its_reason_in_the_data() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.row("civ", who("Civilian", 1), known(40));
    let name = TextValue::Partial { text: widget_core::Text::new("German Reich").unwrap(), reason: reason("the name is from an older hour"), bound: Bound::Partial };
    b.caption(name.clone(), None);
    let m = b.build().unwrap();
    assert_eq!(BarsModel::from_bytes(&m.to_bytes()).unwrap().spec.0.caption, Some(name), "the codec keeps the typed caption");
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 300.0));
    assert!(Bars::drawn(&m, &d.layout).iter().any(|x| x.fact == "caption" && x.shown == Shown::Exact), "the caption is drawn plain");
    assert!(d.scene.semantics().iter().any(|n| n.role == Role::List && n.name.contains("German Reich") && !n.name.contains("older hour")), "the list speaks it without its reason");
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Row(RowKey::from("civ"))).unwrap();
    assert!(tip.note.as_deref().is_none_or(|n| !n.contains("older hour")), "{:?}", tip.note);
    assert_eq!(tip.shown_note(), None, "a caption drawn whole above the bars is not said again on a row's card");
    assert!(!tip.adds(), "so a row whose figure and name are drawn whole has no card, only its band: {tip:?}");
}

#[test]
fn a_country_bar_drills_only_with_an_over_time_view_and_a_detail_comes_first() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("KRR#0", who("Korr", 0), known(30)).country("KRR");
    b.row("VXX#3", who("Vexx", 1), known(20)).country("VXX").detail("detail:VXX");
    b.row("pair", who("Pair", 2), known(10));
    b.sorted(Direction::Descending);
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let at = p.layout().expect("layout").row_rect(0).centre();
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().and_then(|tip| tip.click), None);
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    assert!(p.release(&cx, at, widget_core::Button::Primary).is_empty());
    assert!(p.drilling().steps.is_empty());
    nav(&mut p, &cx, widget_core::Nav::Home);
    assert!(p.key(&cx, widget_core::Nav::Activate, widget_core::Mods::default(), 0).is_empty());
    assert!(p.drilling().steps.is_empty());
    let cx = widget_core::Ctx { country_history: Some(("history", "countries")), ..cx };
    let _ = p.pointer_leave(&cx);
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().and_then(|tip| tip.click), Some(widget_core::tooltip::Click::OverTime));
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    assert!(p.release(&cx, at, widget_core::Button::Primary).is_empty());
    assert_eq!(p.drilling().country(), Some("KRR"));
    assert_eq!(p.drilling().steps[0].view, Some(widget_core::drill::Sibling::new("history", &[("countries", "KRR")])));
    p.set_drilling(widget_core::Drilling::default());
    nav(&mut p, &cx, widget_core::Nav::Home);
    assert!(p.key(&cx, widget_core::Nav::Activate, widget_core::Mods::default(), 0).is_empty());
    assert_eq!(p.drilling().country(), Some("KRR"));
    p.set_drilling(widget_core::Drilling::default());
    nav(&mut p, &cx, widget_core::Nav::Down);
    assert_eq!(p.key(&cx, widget_core::Nav::Activate, widget_core::Mods::default(), 0), vec![widget_core::Intent::OpenDetail(widget_core::family::Open::new("detail:VXX", "VXX#3"))]);
    nav(&mut p, &cx, widget_core::Nav::Down);
    assert!(p.key(&cx, widget_core::Nav::Activate, widget_core::Mods::default(), 0).is_empty(), "a row that is no country offers nothing");

    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("KRR#0", who("Korr", 0), known(30)).country("KRR");
    let mut m = b.finish().unwrap();
    let into = widget_core::drill::Into { ids: vec![Arc::from("KRR#0")], name: Arc::from("Korr"), title: Arc::from("Korr"), view: None };
    m.spec.0.drill = Some(widget_core::Drillable { parts: vec![(Arc::from("KRR#0"), into)], ..widget_core::Drillable::default() });
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(widget_core::model::Valid::new(m).unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    let at = p.layout().expect("layout").row_rect(0).centre();
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().and_then(|tip| tip.click), Some(widget_core::tooltip::Click::Drill), "the hover says a click breaks the bar down");
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    assert!(p.release(&cx, at, widget_core::Button::Primary).is_empty(), "a bar with a breakdown opens it in place");
    assert_eq!(p.drilling().path(), [Arc::from("KRR#0")]);
    p.set_drilling(widget_core::Drilling::default());
    let mut b = BarsBuilder::race(2, "Divisions", Format::Integer);
    b.row("KRR#0", who("Korr", 0), known(30)).country("KRR");
    p.set_model(b.build().unwrap(), None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &widget_core::Clock::still(0.0));
    assert_eq!(p.tooltip(), None, "a click hides the card, and a drill clears it, until the pointer reaches another target");
    let _ = p.pointer_move(&cx, Point::new(at.x, at.y + 500.0));
    let _ = p.pointer_move(&cx, at);
    assert_eq!(p.tooltip().and_then(|tip| tip.click), Some(widget_core::tooltip::Click::OverTime), "the same row now offers history instead of the old breakdown");
}

#[test]
fn a_top_draws_its_rows_then_the_followed_row_past_a_gap_and_a_page_of_room_draws_more_of_them() {
    let kit = Kit::new();
    let keys: Vec<String> = (0..60).map(|k| format!("C{k:02}")).collect();
    let drawn = |l: &BarsLayout| l.visible.iter().map(|p| p.key.as_str().to_owned()).collect::<Vec<_>>();
    let gap = kit.styles.frame.header_rule;
    let gapped = |l: &BarsLayout, key: &str| l.placed(&RowKey::from(key)).unwrap().marks.iter().any(|m| matches!(m, Mark::Rule { rect, role } if *role == gap && rect.y0 == 0.0));
    let mut b = BarsBuilder::butterfly(1, "Casualties Taken", "Casualties Dealt", Format::Integer);
    b.name_header("Country").top(3).follow("C59");
    for (k, key) in keys.iter().enumerate() {
        let _ = b.sides_row(key, who(key, 0), known(100 - k as i64), known(50)).country(key);
    }
    let m = b.build().unwrap();
    let tile = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(drawn(&tile), ["C00", "C01", "C02", "C59"], "a tile draws its Top and then the followed row");
    assert!(gapped(&tile, "C59") && !gapped(&tile, "C02"), "the followed row is set apart from the Top it does not continue");
    assert_eq!(crate::layout::foot(&m).scope.map(|s| s.text()).as_deref(), Some("Top 3 Of 60 Countries \u{b7} By Casualties Taken"), "the foot says what the Top is drawn from and by what");
    assert_eq!(Bars::in_view(&m, &BarsState::default(), &tile).map(|f| f.scope), None, "and the drawn count is the chosen one");

    let page = layout_of(&kit, &m, None, 1600.0, 900.0);
    let rows = drawn(&page);
    assert!(rows.len() > 10 && rows.len() < keys.len(), "a page draws as many more ranked rows as it holds: {rows:?}");
    assert_eq!(rows[..3], ["C00", "C01", "C02"], "in rank order");
    assert_eq!(rows.last().map(String::as_str), Some("C59"), "still followed by the followed row");
    let more = u32::try_from(rows.len() - 1).unwrap();
    assert_eq!(page.grown, Some(more));
    assert_eq!(Bars::in_view(&m, &BarsState::default(), &page).and_then(|f| f.scope).map(|s| s.text()), Some(format!("Top {more} Of 60 Countries \u{b7} By Casualties Taken")), "the foot says the drawn count");
    assert_eq!(Bars::drawn_view(&m, &page).and_then(|d| d.shown), Some(more), "and so does the Top chip");
    assert!(page.natural.grows && page.natural.height < Some(200.0), "its natural height stays its Top, so a companion still gets the room below; it only grows where nothing else wants the room");

    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.top(3).follow("C59").sorted(Direction::Descending).ranked();
    for (k, key) in keys.iter().enumerate() {
        let _ = b.row(key, who(key, 0), known(100 - k as i64)).country(key);
    }
    let race = b.build().unwrap();
    let tile = layout_of(&kit, &race, None, 600.0, 200.0);
    assert_eq!(drawn(&tile), ["C00", "C01", "C02", "C59"]);
    assert!(texts(&tile, "C59").contains(&"60".to_owned()), "the followed row keeps its own rank: {:?}", texts(&tile, "C59"));
    assert!(layout_of(&kit, &race, None, 1600.0, 900.0).visible.len() > 10, "a race grows the same way");
}

#[test]
fn a_row_whose_click_acts_shows_the_drill_cue_at_rest_and_a_row_that_does_nothing_shows_none() {
    let kit = Kit::new();
    let cued = |l: &BarsLayout, key: &str| texts(l, key).iter().any(|t| t == widget_core::paint::DRILL_CUE);
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("KRR#0", who("Korr", 0), known(30)).country("KRR");
    b.row("VXX#3", who("Vexx", 1), known(20)).country("VXX").detail("detail:VXX");
    b.row("pair", who("Pair", 2), known(10));
    b.sorted(Direction::Descending);
    let m = b.build().unwrap();
    let body = canvas(&kit, 600.0, 200.0);
    let at = |cx: &Ctx<'_>| Bars::layout(&m, None, &BarsState::default(), body, cx);
    let offered = at(&kit.cx());
    assert_eq!((cued(&offered, "KRR#0"), cued(&offered, "VXX#3"), cued(&offered, "pair")), (false, true, false), "only the row whose click opens its detail shows the cue");
    let withheld = ["detail:VXX"];
    let l = at(&kit.cx().withholding(&withheld));
    assert!(!["KRR#0", "VXX#3", "pair"].iter().any(|key| cued(&l, key)), "a detail this host does not offer is no click, so no cue");
    assert!(l.geo.right + l.geo.held > offered.geo.right + offered.geo.held, "and no row reserves the cue's room before the bars are held to their reading length");
    let l = at(&widget_core::Ctx { country_history: Some(("history", "countries")), ..kit.cx() });
    assert_eq!((cued(&l, "KRR#0"), cued(&l, "VXX#3"), cued(&l, "pair")), (true, true, false), "a country row the frame drills into its history shows the cue as a row with its own detail does");

    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("KRR#0", who("Korr", 0), known(30));
    let mut m = b.finish().unwrap();
    let into = widget_core::drill::Into { ids: vec![Arc::from("KRR#0")], name: Arc::from("Korr"), title: Arc::from("Korr"), view: None };
    m.spec.0.drill = Some(widget_core::Drillable { parts: vec![(Arc::from("KRR#0"), into)], ..widget_core::Drillable::default() });
    let l = Bars::layout(&m, None, &BarsState::default(), body, &kit.cx());
    assert!(cued(&l, "KRR#0"), "a bar that breaks down shows the cue");
}

#[test]
fn clearing_the_model_cancels_a_press_made_before_it() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = || {
        let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
        b.row("A", who("Alpha", 0), known(10)).detail("detail:A");
        b.row("B", who("Beta", 1), known(5));
        b.build().unwrap()
    };
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(model(), None);
    p.rebuild(&cx, Fades::NONE);
    let at = p.layout().expect("layout").row_rect(0).centre();
    let open = vec![widget_core::Intent::OpenDetail(widget_core::family::Open::new("detail:A", "A"))];
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    assert_eq!(p.release(&cx, at, widget_core::Button::Primary), open, "a click on A opens its detail");
    let _ = p.press(&cx, at, widget_core::Button::Primary);
    let _ = p.clear_model();
    p.rebuild(&cx, Fades::NONE);
    p.set_model(model(), None);
    p.rebuild(&cx, Fades::NONE);
    assert_eq!(p.layout().expect("layout").row_rect(0).centre(), at, "A is back at the same place");
    assert!(p.release(&cx, at, widget_core::Button::Primary).is_empty(), "a press made before the model was cleared does not activate the new row");
}

fn at_least(v: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason("2 days unread"), Bound::AtLeast)
}

fn split_of(whole: Value, a: Value, b: Value, unsplit: Option<&str>) -> Valid<BarsModel> {
    let mut x = BarsBuilder::shares(1, "Total", Format::Integer, &two_parts());
    x.share_row("r", who("Region", 1), whole, [(Arc::from("a"), a), (Arc::from("b"), b)]);
    if let Some(why) = unsplit {
        x.unsplit(why);
    }
    x.build().unwrap()
}

fn still(p: &crate::Placed) -> bool {
    bar_rects(p).iter().all(|r| r.from == r.to)
}

#[test]
fn b1_each_end_of_a_tween_is_composed_with_its_own_spec_and_tweens_only_when_both_support_it() {
    let kit = Kit::new();
    let now = split_of(known(100), known(60), known(40), None);
    let unsplit = split_of(known(100), known(70), known(30), Some("The breakdown is not recorded at this hour."));
    let l = layout_of(&kit, &now, Some(&unsplit), 600.0, 200.0);
    assert!(still(&l.visible[0]), "a known split does not tween toward a reading that has none: {:?}", bar_rects(&l.visible[0]));
    let unread = split_of(known(100), Value::NotRecorded(reason("Part a unread")), known(40), None);
    let l = layout_of(&kit, &now, Some(&unread), 600.0, 200.0);
    assert!(still(&l.visible[0]), "a known part does not shrink toward an unread one: {:?}", bar_rects(&l.visible[0]));
    let later = split_of(known(100), known(70), known(30), None);
    let l = layout_of(&kit, &now, Some(&later), 600.0, 200.0);
    assert!(!still(&l.visible[0]), "two known splits still tween");
    let race = |a: Value| {
        let mut b = BarsBuilder::race_with_parts(1, "Divisions", Format::Integer, &two_parts());
        b.row("r", who("Region", 1), known(100)).parts([(Arc::from("a"), a), (Arc::from("b"), known(40))]);
        b.build().unwrap()
    };
    let l = layout_of(&kit, &race(known(60)), Some(&race(Value::NotRecorded(reason("Part a unread")))), 600.0, 200.0);
    assert!(still(&l.visible[0]), "a race's known part does not shrink toward an unread one: {:?}", bar_rects(&l.visible[0]));
}

#[test]
fn b2_a_kept_row_and_a_full_layout_decide_alike_whether_the_next_reading_is_the_same_form() {
    let kit = Kit::new();
    let cx = kit.cx();
    let shares = |stacked: bool, a: i64, b: i64| {
        let mut x = if stacked { BarsBuilder::stacked(1, "Total", Format::Integer, &two_parts()) } else { BarsBuilder::shares(1, "Total", Format::Integer, &two_parts()) };
        x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(a)), (Arc::from("b"), known(b))]);
        x.build().unwrap()
    };
    let (now, next, other) = (shares(false, 20, 80), shares(false, 80, 20), shares(true, 80, 20));
    let state = BarsState::default();
    let body = canvas(&kit, 600.0, 200.0);
    let first = Bars::layout(&now, Some(&next), &state, body, &cx);
    let kept = Bars::relayout(&now, Some(&other), &state, body, &cx, widget_core::Previous { model: &now, next: Some(&next), state: &state, body, layout: first });
    let fresh = Bars::layout(&now, Some(&other), &state, body, &cx);
    assert_eq!(placed(&kept.visible), placed(&fresh.visible), "the kept row decides the form the way a full layout does");
    assert!(still(&fresh.visible[0]), "a next reading of another form is not tweened toward");
}

#[test]
fn b3_an_at_least_value_is_a_contender_and_an_unknown_order_draws_a_dash_rank_and_no_notice() {
    let kit = Kit::new();
    let race = |b_value: Value, ranks: bool| {
        let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
        b.row("A", who("A", 0), known(10));
        b.row("B", who("B", 1), b_value);
        b.sorted(Direction::Descending).top(1);
        if ranks {
            b.ranked();
        }
        b.build().unwrap()
    };
    let m = race(at_least(9), true);
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "A", "rank"), Some(Shown::Withheld), "B could be 11, so A is not drawn as rank 1");
    assert!(m.spec.0.unranked.is_some());
    let m = race(at_least(9), false);
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert!(m.spec.0.unranked.is_some() && l.caption.is_none(), "a top one with numerals off keeps the fact in the data and draws no notice");
    let m = race(at_least(12), true);
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!((shown_as(&m, &l, "B", "rank"), m.spec.0.unranked.clone()), (Some(Shown::Exact), None), "at least 12 is certainly above 10");
    let column = widget_core::model::Column::new;
    let mut t = widget_core::model::Table::new(vec![column("name", "name"), column("paint", "paint"), column("art", "art"), column("v", "Divisions")]);
    for (k, v) in [("A", known(10)), ("B", at_least(9))] {
        let name = widget_core::model::Cell::Text(TextValue::from_option(Some(k), reason("no name")));
        t.push(RowKey::from(k), vec![name, widget_core::model::Cell::Paint(Paint::Series(0)), widget_core::model::Cell::Empty, widget_core::model::Cell::Value(v)]).unwrap();
    }
    let mut bind = crate::Bind::race("v");
    bind.top = Some(1);
    let m = crate::project(&bind, &t, 1).unwrap();
    assert!(m.spec.0.unranked.is_some(), "the bound table's population is judged before the cut, numerals or not");
}

#[test]
fn b4_row_text_keeps_its_typed_state_in_the_tooltip_and_draws_plain() {
    let kit = Kit::new();
    let partial_text = TextValue::Partial { text: widget_core::value::Text::new("17 divisions").unwrap(), reason: reason("2 days unread"), bound: Bound::Partial };
    let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
    b.row("A", who("A", 0), known(17)).readout(Readout::of(partial_text));
    b.row("B", who("B", 1), known(9)).readout(Readout::of(TextValue::NotRecorded(reason("Readout unread"))));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!((shown_as(&m, &l, "A", "readout"), shown_as(&m, &l, "B", "readout")), (Some(Shown::Exact), Some(Shown::Missing)));
    let said = |k: &str| l.placed(&RowKey::from(k)).unwrap().spoken.spoken.clone();
    assert!(!said("A").contains("2 days unread"), "{}", said("A"));
    assert!(!said("B").contains("Readout unread"), "{}", said("B"));
    let tip = tip_of(&m, "A", BarTarget::Row(RowKey::from("A")));
    assert!(tip.rows.iter().any(|r| matches!(&r.value, TipValue::Partial { reason, .. } if reason == "2 days unread")), "{:?}", tip.rows);
    let mut b = BarsBuilder::net(1, "Net", Format::Number(NumberFormat::new(0).signed()), ("In", "Out"), Format::Integer);
    b.row("oil", who("Oil", 7), known(-13)).in_out(known(11), known(24)).caption(TextValue::from_option(Some("Short a day"), reason("no caption")));
    let m = b.build().unwrap();
    let tip = tip_of(&m, "oil", BarTarget::Row(RowKey::from("oil")));
    assert!(tip.rows.iter().any(|r| r.value == TipValue::Text("Short a day".into())), "the net tooltip names a known row caption: {:?}", tip.rows);
}

fn row_drawing(m: &BarsModel, key: &str) -> (Vec<Mark>, Vec<Rect>) {
    let kit = Kit::new();
    let l = layout_of(&kit, m, None, 600.0, 200.0);
    let p = l.placed(&RowKey::from(key)).expect("row placed");
    let area = |r: &scene_marks::Tween<Rect>| [r.from, r.to].iter().any(|r| r.width() > 0.0 && r.height() > 0.0);
    let drawn = |m: &&Mark| match m {
        Mark::Shown { .. } | Mark::Own(_) | Mark::From(_) | Mark::Leaving => false,
        Mark::Bar { rect, .. } | Mark::Outline { rect, .. } => area(rect),
        _ => true,
    };
    (p.marks.iter().filter(drawn).cloned().collect(), p.labels.clone())
}

#[test]
fn b5_a_partial_state_draws_as_the_exact_one_and_a_missing_state_never_does() {
    let race = |v: Value, target: Value| {
        let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
        b.row("r", who("Region", 1), v).target(target);
        b.build().unwrap()
    };
    let parts = |a: Value| {
        let mut b = BarsBuilder::race_with_parts(1, "Divisions", Format::Integer, &two_parts());
        b.row("r", who("Region", 1), known(100)).parts([(Arc::from("a"), a), (Arc::from("b"), known(40))]);
        b.build().unwrap()
    };
    let paired = |l: Value| {
        let mut b = BarsBuilder::butterfly(1, "Left", "Right", Format::Integer);
        b.sides_row("r", who("Region", 1), l, known(30));
        b.build().unwrap()
    };
    let stacked_pair = |r: Value| {
        let mut b = BarsBuilder::stacked_pair(1, "Top", "Bottom", Format::Integer);
        b.sides_row("r", who("Region", 1), known(30), r);
        b.build().unwrap()
    };
    let split = |ours: Value, theirs: Value| {
        let mut b = BarsBuilder::opponents(1, "Value", Format::Integer);
        b.pair_row("r", Some((who("Region", 1), ours)), Some(("X", who("Rival", 2), theirs)));
        b.build().unwrap()
    };
    let net = |v: Value, inflow: Value| {
        let mut b = BarsBuilder::net(1, "Net", Format::Number(NumberFormat::new(0).signed()), ("In", "Out"), Format::Integer);
        b.row("r", who("Region", 1), v).in_out(inflow, known(24));
        b.build().unwrap()
    };
    let readout = |t: TextValue| {
        let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
        b.row("r", who("Region", 1), known(17)).readout(Readout::of(t));
        b.build().unwrap()
    };
    let named = |n: TextValue| {
        let mut b = BarsBuilder::race(1, "Divisions", Format::Integer);
        b.row("r", Who::new(n, Paint::Series(1)), known(17));
        b.build().unwrap()
    };
    let text = |s: &str| TextValue::from_option(Some(s), reason("no text"));
    let partial_text = TextValue::Partial { text: widget_core::value::Text::new("17 divisions").unwrap(), reason: reason("2 days unread"), bound: Bound::Partial };
    let gone = || Value::NotRecorded(reason("Not recorded"));
    let cases: Vec<(&str, Valid<BarsModel>, Valid<BarsModel>)> = vec![
        ("race value partial", race(known(10), known(20)), race(partial(10), known(20))),
        ("race value at least", race(known(10), known(20)), race(at_least(10), known(20))),
        ("race value missing", race(known(10), known(20)), race(gone(), known(20))),
        ("race target partial", race(known(10), known(20)), race(known(10), partial(20))),
        ("race target missing", race(known(10), known(20)), race(known(10), gone())),
        ("race part partial", parts(known(60)), parts(partial(60))),
        ("race part missing", parts(known(60)), parts(gone())),
        ("shares whole partial", shares_of(known(100), known(60), known(40)), shares_of(partial(100), known(60), known(40))),
        ("shares part partial", shares_of(known(100), known(60), known(40)), shares_of(known(100), partial(60), known(40))),
        ("a narrow partial share", shares_of(known(1000), known(1), known(999)), shares_of(known(1000), partial(1), known(999))),
        ("shares part missing", shares_of(known(100), known(60), known(40)), shares_of(known(100), gone(), known(40))),
        ("paired side partial", paired(known(20)), paired(partial(20))),
        ("paired side missing", paired(known(20)), paired(gone())),
        ("stacked pair side partial", stacked_pair(known(20)), stacked_pair(partial(20))),
        ("split ours partial", split(known(20), known(30)), split(partial(20), known(30))),
        ("split theirs partial", split(known(20), known(30)), split(known(20), partial(30))),
        ("split theirs missing", split(known(20), known(30)), split(known(20), gone())),
        ("net value partial", net(known(-13), known(11)), net(partial(-13), known(11))),
        ("net inflow partial", net(known(-13), known(11)), net(known(-13), partial(11))),
        ("readout partial", readout(text("17 divisions")), readout(partial_text)),
        ("readout missing", readout(text("17 divisions")), readout(TextValue::NotRecorded(reason("Not recorded")))),
        ("name missing", named(text("Region")), named(TextValue::NotRecorded(reason("Not recorded")))),
    ];
    let same: Vec<&str> = cases.iter().filter(|(_, exact, other)| row_drawing(exact, "r") == row_drawing(other, "r")).map(|(n, ..)| *n).collect();
    let plain: Vec<&str> = cases.iter().map(|(n, ..)| *n).filter(|n| n.contains("partial") || n.contains("at least")).collect();
    assert_eq!(same, plain, "a partial figure draws exactly as the exact one; a missing one never does");
}

#[test]
fn b6_a_declared_breakdown_with_no_parts_is_missing_at_every_entry_point() {
    let kit = Kit::new();
    let mut b = BarsBuilder::shares(1, "Total", Format::Integer, &[]);
    b.share_row("r", who("Region", 1), known(12), []);
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "r", "composition"), Some(Shown::Missing), "shares with no parts");
    let mut b = BarsBuilder::race_with_parts(1, "Divisions", Format::Integer, &[]);
    b.row("r", who("Region", 1), known(12));
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "r", "composition"), Some(Shown::Missing), "a race with a declared breakdown and no parts");
    let column = widget_core::model::Column::new;
    let mut t = widget_core::model::Table::new(vec![column("name", "name"), column("paint", "paint"), column("art", "art"), column("v", "Divisions")]);
    let name = widget_core::model::Cell::Text(TextValue::from_option(Some("r"), reason("no name")));
    t.push(RowKey::from("r"), vec![name, widget_core::model::Cell::Paint(Paint::Series(0)), widget_core::model::Cell::Empty, widget_core::model::Cell::Value(known(12))]).unwrap();
    let bind = crate::Bind::new(crate::Measure::RaceParts { value: Arc::from("v"), parts: crate::Parts::Prefix(Arc::from("part:")) });
    let m = crate::project(&bind, &t, 1).unwrap();
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    assert_eq!(shown_as(&m, &l, "r", "composition"), Some(Shown::Missing), "a bound race whose parts match no column");
}

#[test]
fn b7_the_opponent_is_part_of_a_split_rows_identity() {
    let kit = Kit::new();
    let cx = kit.cx();
    let split = |opponent: &str, theirs: i64| {
        let mut b = BarsBuilder::opponents(1, "Value", Format::Integer);
        b.pair_row("R", Some((who("Region", 1), known(20))), Some((opponent, who(opponent, 2), known(theirs))));
        b.build().unwrap()
    };
    let (x, y) = (split("X", 30), split("Y", 50));
    let l = layout_of(&kit, &x, Some(&y), 600.0, 200.0);
    let theirs: Vec<_> = l.visible[0].marks.iter().filter_map(|m| if let Mark::Bar { axis: 1, rect, .. } = m { Some(*rect) } else { None }).collect();
    assert!(!theirs.is_empty() && theirs.iter().all(|r| r.from == r.to), "X's figure is not interpolated into Y's: {theirs:?}");
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(x, None);
    p.rebuild(&cx, Fades::NONE);
    let y_mid = p.layout().unwrap().row_rect(0).centre().y;
    let at = (0..600).map(|k| Point::new(k as f32, y_mid)).find(|&at| matches!(p.over(at), Some(Target::Body(BarTarget::Opponent(..))))).expect("the opponent under the pointer");
    let _ = p.pointer_move(&cx, at);
    assert!(p.tooltip().is_some_and(|t| t.title.contains('X')), "the hover explains X: {:?}", p.tooltip().map(|t| t.title));
    p.set_model(y, None);
    p.rebuild(&cx, Fades::NONE);
    assert!(!p.tooltip().is_some_and(|t| t.title.contains('Y')), "a hover on X does not explain Y: {:?}", p.tooltip().map(|t| t.title));
}

#[test]
fn b2_the_kit_offers_a_shown_model_another_next_reading() {
    let kit = Kit::new();
    let view = |l: &BarsLayout| placed(&l.visible).join("\n");
    let shares = |stacked: bool, a: i64, b: i64| {
        let mut x = if stacked { BarsBuilder::stacked(1, "Total", Format::Integer, &two_parts()) } else { BarsBuilder::shares(1, "Total", Format::Integer, &two_parts()) };
        x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(a)), (Arc::from("b"), known(b))]);
        x.build().unwrap()
    };
    let (a, b, c) = (shares(false, 20, 80), shares(false, 80, 20), shares(true, 80, 20));
    let step = |m: Valid<BarsModel>, n: Option<Valid<BarsModel>>| widget_core::testing::Step { model: Some((m, n)), revision: 0, size: (600.0, 200.0), pokes: Vec::new() };
    let steps = vec![step(a, Some(b.clone())), step(b, Some(c.clone())), step(c, None)];
    let check = bars_kit(&kit, &view, &[], 6);
    let result = widget_core::testing::kept_matches_full(&check, &steps);
    assert!(result.is_ok(), "{}", result.unwrap_err());
}

#[test]
fn halfway_through_a_tween_the_part_under_the_pointer_is_the_part_on_the_screen() {
    let kit = Kit::new();
    let cx = kit.cx();
    let stacked = |a: i64, b: i64| {
        let mut x = BarsBuilder::stacked(1, "Total", Format::Integer, &two_parts());
        x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(a)), (Arc::from("b"), known(b))]);
        x.build().unwrap()
    };
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(stacked(20, 80), Some(stacked(80, 20)));
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.5));
    let l = p.layout().unwrap();
    let (axis, top, height) = (l.axes[0], l.rows_top + l.visible[0].top - l.scroll, l.visible[0].height);
    let at = Point::new(axis.px(0.4), top + height * 0.5);
    let _ = p.pointer_move(&cx, at);
    let a = BarTarget::Part(RowKey::from("r"), Arc::from("part:a"));
    assert_eq!(p.state().list.hover, Some(a.clone()), "halfway from 20/80 to 80/20, two fifths along the bar lies in A's visible half");
    let tip = p.tooltip().expect("the hovered part's tooltip");
    let drawn = owned_bars(p.layout().unwrap(), 0.5).into_iter().find(|(t, _)| *t == a).map(|(_, r)| r).expect("A's bar");
    assert!(drawn.x0 < axis.px(0.4) && axis.px(0.4) < drawn.x1 && drawn.x1 < axis.px(0.5), "A is drawn halfway: {drawn:?}");
    assert!((tip.anchor.x0 - drawn.x0).abs() < 0.01 && (tip.anchor.x1 - drawn.x1).abs() < 0.01, "the tooltip points at A as it is drawn halfway, not as it was drawn at the start: {:?} against {drawn:?}", tip.anchor);
    assert!(tip.anchor.y0 <= drawn.y0 && drawn.y1 <= tip.anchor.y1 && top <= tip.anchor.y0 && tip.anchor.y1 <= top + height, "around A's bar, within its row: {:?}", tip.anchor);
}

#[test]
fn a_part_entering_from_the_next_reading_is_pickable_once_visible() {
    let kit = Kit::new();
    let cx = kit.cx();
    let now = shares_of(known(100), known(50), known(50));
    let three = [PartSpec::new("a", "Alpha", Paint::Series(0)), PartSpec::new("b", "Beta", Paint::Series(1)), PartSpec::new("c", "Gamma", Paint::Series(2))];
    let mut x = BarsBuilder::shares(1, "Total", Format::Integer, &three);
    x.share_row("r", who("Region", 1), known(100), [(Arc::from("a"), known(40)), (Arc::from("b"), known(30)), (Arc::from("c"), known(30))]);
    let next = x.build().unwrap();
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(now, Some(next));
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.5));
    let l = p.layout().unwrap();
    let (axis, top, height) = (l.axes[0], l.rows_top + l.visible[0].top - l.scroll, l.visible[0].height);
    let at = Point::new(axis.px(0.92), top + height * 0.5);
    let _ = p.pointer_move(&cx, at);
    let c = BarTarget::Part(RowKey::from("r"), Arc::from("part:c"));
    assert_eq!(p.state().list.hover, Some(c.clone()), "halfway from 50/50 to 40/30/30, C is drawn over the last 15% of the bar");
    let tip = p.tooltip().expect("the entering part's tooltip");
    let lit: Vec<_> = tip.rows.iter().filter(|r| r.strong).collect();
    assert_eq!(lit.len(), 1, "one lit row names the entering part: {:?}", tip.rows);
    assert_eq!(lit[0].label, "Gamma");
    assert!(matches!(lit[0].value, TipValue::NotRecorded(_)), "C has no reading at the shown hour: {:?}", lit[0].value);
    let (x0, x1) = (axis.px(0.85).min(axis.px(1.0)), axis.px(0.85).max(axis.px(1.0)));
    assert!((tip.anchor.x0 - x0).abs() < 0.01 && (tip.anchor.x1 - x1).abs() < 0.01, "the tooltip points at C as drawn halfway: {:?}", tip.anchor);
    let drawn = owned_bars(p.layout().unwrap(), 0.5).into_iter().find(|(t, _)| *t == c).map(|(_, r)| r).expect("C's bar");
    assert!(tip.anchor.y0 <= drawn.y0 && drawn.y1 <= tip.anchor.y1 && top <= tip.anchor.y0 && tip.anchor.y1 <= top + height, "around C's bar, within its row: {:?}", tip.anchor);
}

#[test]
fn a_bar_part_takes_the_pointer_over_the_full_height_of_its_row() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut b = BarsBuilder::stacked(1, "Total", Format::Integer, &two_parts());
    b.share_row("r1", who("Region One", 1), known(100), [(Arc::from("a"), known(40)), (Arc::from("b"), known(60))]);
    b.share_row("r2", who("Region Two", 2), known(100), [(Arc::from("a"), known(50)), (Arc::from("b"), known(50))]);
    let model = b.build().unwrap();
    let mut p = panel(&kit, (600.0, 200.0));
    p.set_model(model, None);
    p.rebuild(&cx, Fades::NONE);
    p.pose(&cx, &Clock::still(0.0));
    let l = p.layout().unwrap();
    let row0 = &l.visible[0];
    let row1 = &l.visible[1];
    let offset = l.rows_top - l.scroll;
    let (top0, bot0) = (row0.top + offset, row0.top + row0.height + offset);
    let (top1, bot1) = (row1.top + offset, row1.top + row1.height + offset);
    let part_a = BarTarget::Part(RowKey::from("r1"), Arc::from("part:a"));
    let part_b = BarTarget::Part(RowKey::from("r1"), Arc::from("part:b"));
    let row0_target = BarTarget::Row(RowKey::from("r1"));
    let part_a2 = BarTarget::Part(RowKey::from("r2"), Arc::from("part:a"));
    let bars = owned_bars(l, 0.0);
    let drawn_a = bars.iter().find(|(t, _)| *t == part_a).map(|(_, r)| *r).expect("A's bar");
    let drawn_b = bars.iter().find(|(t, _)| *t == part_b).map(|(_, r)| *r).expect("B's bar");
    assert!(drawn_a.y0 > top0 + 1.0 && drawn_a.y1 < bot0 - 1.0, "row band extends above and below bar: {drawn_a:?} in {top0}..{bot0}");
    let above_y = f32::midpoint(top0, drawn_a.y0);
    let below_y = f32::midpoint(drawn_a.y1, bot0);
    let hit_at = |x: f32, y: f32| p.pick(Point::new(x, y)).map(|h| h.target);
    assert_eq!(hit_at(drawn_a.centre().x, above_y), Some(Target::Body(part_a.clone())), "above part A takes part A");
    assert_eq!(hit_at(drawn_a.centre().x, below_y), Some(Target::Body(part_a)), "below part A takes part A");
    assert_eq!(hit_at(drawn_b.centre().x, above_y), Some(Target::Body(part_b.clone())), "above part B takes part B");
    assert_eq!(hit_at(drawn_b.centre().x, below_y), Some(Target::Body(part_b)), "below part B takes part B");
    let beside_left = f32::midpoint(l.geo.name_x, l.geo.plot_left);
    assert_eq!(hit_at(beside_left, above_y), Some(Target::Body(row0_target.clone())), "beside the part in the name column takes the row");
    if drawn_b.x0 - drawn_a.x1 > 0.5 {
        let gap_x = f32::midpoint(drawn_a.x1, drawn_b.x0);
        assert_eq!(hit_at(gap_x, above_y), Some(Target::Body(row0_target)), "in the gap between parts takes the row");
    }
    assert_eq!(hit_at(drawn_a.centre().x, f32::midpoint(top1, bot1)), Some(Target::Body(part_a2)), "row 2 is not stolen by row 1's reach");
    let anchor = p.pick(Point::new(drawn_a.centre().x, above_y)).unwrap().rect;
    assert!((anchor.x0 - drawn_a.x0).abs() < 0.01 && (anchor.x1 - drawn_a.x1).abs() < 0.01, "horizontal extent stays part A's: {anchor:?} against {drawn_a:?}");
    assert!((anchor.y0 - top0).abs() < 0.01 && (anchor.y1 - bot0).abs() < 0.01, "vertical extent reaches full row height: {anchor:?} against {top0}..{bot0}");
}

#[test]
fn paired_bars_keep_every_country_name_and_shorten_one_that_overflows_never_to_its_tag() {
    let kit = Kit::new();
    let uk = "United Kingdom";
    let long = "Democratic Republic of the Very Long Federation Name";
    let mut b = BarsBuilder::butterfly(1, "Sent", "Received", Format::Integer);
    b.sides_row("uk", who(uk, 1), known(0), known(0)).country("ENG");
    let fitting = b.build().unwrap();

    let l = layout_of(&kit, &fitting, None, 404.0, 200.0);
    let cx = kit.cx();
    assert!(l.geo.name_w >= cx.text.width(uk, &cx.ty(kit.styles.bars.name_font)), "the paired name column holds United Kingdom whole: {}", l.geo.name_w);
    assert_eq!(l.geo.gutter_left, kit.styles.bars.paired_value_narrow, "short values keep the narrow value column, so the sides line up");
    let uk_drawn: String = l.visible[0]
        .marks
        .iter()
        .find_map(|mk| match mk {
            Mark::Text { origin, text, .. } if (origin.from.x - l.geo.name_x).abs() < 2.0 => {
                Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect())
            }
            _ => None,
        })
        .expect("uk label drawn");
    assert_eq!(uk_drawn, uk, "United Kingdom should fit unclipped");

    let mut b2 = BarsBuilder::butterfly(1, "Sent", "Received", Format::Integer);
    b2.sides_row("uk", who(uk, 1), known(0), known(0)).country("ENG");
    b2.sides_row("long", who(long, 2), known(10), known(5)).country("DRC");
    b2.sides_row("untagged", who("Extraordinarily Long Non Country Category Row Name", 3), known(3), known(2));
    let overflow = b2.build().unwrap();

    let l2 = layout_of(&kit, &overflow, None, 404.0, 200.0);
    let shown_of = |key: &str| -> Option<String> {
        let row = l2.visible.iter().find(|r| r.key == RowKey::from(key)).unwrap();
        let lines: Vec<String> = row.marks.iter().filter_map(|mk| match mk {
            Mark::Text { origin, text, .. } if (origin.from.x - l2.geo.name_x).abs() < 2.0 => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()),
            _ => None,
        }).collect();
        (!lines.is_empty()).then(|| lines.join(" "))
    };
    let drawn_of = |key: &str| shown_of(key).expect("label drawn");
    assert_eq!(drawn_of("uk"), uk, "a country that fits keeps its name beside one that overflows");
    let shortened = drawn_of("long");
    assert!(
        shortened == long || shortened.strip_suffix('\u{2026}').is_some_and(|cut| long.strip_prefix(cut).is_some_and(|rest| rest.starts_with(' '))),
        "an overflowing country wraps its name, cut after a whole word if even two lines cannot hold it, never its tag: {shortened}"
    );
    let untagged = "Extraordinarily Long Non Country Category Row Name";
    assert!(
        shown_of("untagged").is_some_and(|d| d == untagged || d.strip_suffix('\u{2026}').is_some_and(|cut| untagged.strip_prefix(cut).is_some_and(|rest| rest.starts_with(' ') || !cut.contains(' ')))),
        "an untagged row is cut after a whole word, or by letter when not even its first word fits: {:?}",
        shown_of("untagged")
    );

    let long_row = l2.visible.iter().find(|r| r.key == RowKey::from("long")).unwrap();
    assert_eq!(long_row.spoken.name, long, "accessible name remains the full country name");
    let tip = crate::tooltip(&overflow, &l2, &BarTarget::Row(RowKey::from("long"))).unwrap();
    assert_eq!(tip.title, long, "tooltip remains the full country name");
}

#[test]
fn empty_bars_draws_sentence_instead_of_blank_axes() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Total score", Format::Integer);
    b.top(10);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 240.0));
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == Role::Status && n.name == "No Country Above Zero"), "empty top race states why: {nodes:?}");
    assert!(!nodes.iter().any(|n| n.role == Role::List), "empty bars omits empty list chrome: {nodes:?}");
    let page = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 1600.0, 800.0)).scene.semantics();
    let dated = format!("No Country Above Zero {}", widget_core::date::format_day(m.hour));
    assert!(page.iter().any(|n| n.role == Role::Status && n.name == dated), "an expanded empty body says the date it is empty at: {page:?}");

    let mut custom = BarsBuilder::race(1, "Contributions", Format::Integer);
    custom.empty("No threat contributions yet at this date.");
    let cm = custom.build().unwrap();
    assert_eq!(BarsModel::from_bytes(&cm.to_bytes()).unwrap().spec.0.empty.as_ref().map(|e| e.label()), Some("No threat contributions yet at this date."));
    let cd = draw(&kit, &cm, None, &BarsState::default(), canvas(&kit, 600.0, 240.0));
    assert!(cd.scene.semantics().iter().any(|n| n.role == Role::Status && n.name == "No threat contributions yet at this date."));
}

#[test]
fn a_pair_too_long_for_its_row_keeps_the_start_of_its_names_never_its_tags_and_is_no_country() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Operatives", Format::Integer);
    b.row("AUS>PNG", who("Australia → Papua New Guinea", 1), known(3)).short("AUS → PNG");
    b.row("ISR>SYR", who("Israel → Syria", 2), known(2)).short("ISR → SYR");
    let m = b.build().unwrap();
    let l = layout_of(&kit, &m, None, 300.0, 200.0);
    let drawn: Vec<String> = l
        .visible
        .iter()
        .map(|r| {
            r.marks
                .iter()
                .filter_map(|mk| match mk {
                    Mark::Text { origin, text, .. } if (origin.from.x - l.geo.name_x).abs() < 2.0 => Some(text.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect::<String>()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    assert_eq!(drawn.len(), 2);
    for (shown, full) in drawn.iter().zip(["Australia → Papua New Guinea", "Israel → Syria"]) {
        assert!(shown == full || (shown.ends_with('\u{2026}') && full.starts_with(shown.trim_end_matches('\u{2026}'))), "a pair keeps its names, whole on the lines its row holds or shortened at the end, never its tags: {shown}");
    }
    assert_eq!(l.visible[0].spoken.name, "Australia → Papua New Guinea", "the full pair stays the accessible name");
    assert!(m.rows.column(crate::col::COUNTRY).is_none_or(|c| m.rows.cell(0, c).text().is_none()), "a short label is not a country to show");
}

#[test]
fn a_bar_carries_further_hover_facts_from_its_row_and_lays_them_out_after_its_figures() {
    let kit = Kit::new();
    let text = |s: &str| TextValue::Known(widget_core::Text::new(s).unwrap());
    let mut b = BarsBuilder::race(1, "Operatives", Format::Integer);
    b.row("GER>ENG", who("Germany", 1), known(2)).fact("Operatives", text("Hans, Greta")).fact_value("Strength", known(1500), Format::Integer).fact_value("As of", known(45_000), Format::Date);
    b.row("ITA>FRA", who("Italy", 2), known(1)).fact_value("Strength", Value::NotRecorded(reason("unread")), Format::Integer);
    b.row("SOV>POL", who("Soviet Union", 3), known(1));
    let m = b.build().unwrap().into_model();
    let facts: Vec<(String, String)> = m.rows.columns().iter().filter(|c| c.key.starts_with(crate::col::FACT)).map(|c| (c.key.to_string(), c.label.to_string())).collect();
    assert_eq!(facts, [("fact:0", "Operatives"), ("fact:1", "Strength"), ("fact:2", "As of")].map(|(k, l)| (k.to_owned(), l.to_owned())), "one column per label, in first-seen order");
    let l = layout_of(&kit, &m, None, 600.0, 200.0);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("GER>ENG"))).unwrap();
    let at = |label: &str| tip.rows.iter().position(|r| r.label == label);
    assert!(tip.rows.iter().any(|r| r.label == "Operatives" && r.value == TipValue::Text("Hans, Greta".into())), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "Strength" && r.value == TipValue::Figure("1,500".into())), "{:?}", tip.rows);
    assert!(tip.rows.iter().any(|r| r.label == "As of" && r.value == TipValue::Figure(widget_core::date::format_day(45_000))), "an hour given as a date figure reads as the day: {:?}", tip.rows);
    assert!(at("Strength") > tip.rows.iter().position(|r| matches!(r.value, TipValue::Figure(ref f) if f == "2")), "the facts follow the bar's own figures: {:?}", tip.rows);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("ITA>FRA"))).unwrap();
    assert!(tip.rows.iter().any(|r| r.label == "Strength" && matches!(r.value, TipValue::NotRecorded(_))), "an unread fact is a dash: {:?}", tip.rows);
    assert!(!tip.rows.iter().any(|r| r.label == "Operatives" && matches!(r.value, TipValue::Text(_))), "a fact the row does not give is left out: {:?}", tip.rows);
    let tip = crate::tooltip(&m, &l, &BarTarget::Row(RowKey::from("SOV>POL"))).unwrap();
    assert!(!tip.rows.iter().any(|r| r.label == "Strength"), "{:?}", tip.rows);
    assert_eq!(BarsModel::from_bytes(&m.to_bytes()).unwrap(), m, "the facts round-trip through bytes");
}

#[test]
fn a_bars_view_gives_one_information_line_laid_out_under_its_bars_spoken_and_exported() {
    let kit = Kit::new();
    let cx = kit.cx();
    const LINE: &str = "Counted when the game lists a sinking.";
    let build = |info: bool| {
        let mut b = BarsBuilder::race(1, "Ships lost", Format::Integer);
        b.row("GER", who("Germany", 1), known(12));
        b.row("ENG", who("England", 2), known(7));
        if info {
            b.info(LINE);
        }
        b.build().unwrap().into_model()
    };
    let (m, plain) = (build(true), build(false));
    assert_eq!(BarsModel::from_bytes(&m.to_bytes()).unwrap(), m, "the line round-trips through bytes");
    let body = canvas(&kit, 600.0, 240.0);
    let d = draw(&kit, &m, None, &BarsState::default(), body);
    let p = draw(&kit, &plain, None, &BarsState::default(), body);
    assert!(p.layout.info.is_none() && !Bars::drawn(&plain, &p.layout).iter().any(|x| x.fact == "information"), "a view without a line has none");
    let (rect, text) = d.layout.info.clone().expect("the family lays the line out");
    assert_eq!(glyph_string(&text), LINE);
    let axis = d.layout.ticks.as_ref().expect("a race this size draws its axis");
    assert!(axis.top >= d.layout.row_rect(d.layout.shown - 1).y1 - 0.5, "the axis sits under the last bar");
    let bottom = axis.top + axis.height;
    assert!(rect.y0 >= bottom - 0.5 && rect.y1 <= body.y1 && rect.x0 >= body.x0 && rect.x1 <= body.x1, "the line sits under the bars and their axis, inside the body: {rect:?} under {bottom}");
    assert!(d.layout.viewport < p.layout.viewport, "the bars give the line its room");
    assert!(d.scene.semantics().iter().any(|n| n.role == Role::Label && n.name == LINE), "the line is spoken with the widget");
    assert!(Bars::drawn(&m, &d.layout).iter().any(|x| x.fact == "information" && x.shown == Shown::Exact), "the line is exported with the widget's reading");
    assert!(d.scene.semantics().iter().all(|n| n.role != Role::Alert), "the line is plain, never a notice");

    let mut panel = panel(&kit, (600.0, 260.0));
    panel.set_model(Valid::new(m.clone()).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let _ = panel.patch();
    panel.set_model(Valid::new(m).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let r = panel.scene().last_reconcile();
    assert_eq!((r.groups_kept, r.records_built), (r.groups, 0), "an unchanged frame with a line builds nothing: {r:?}");
}

#[test]
fn a_hatched_part_is_drawn_hatched_in_its_own_colour_keyed_in_the_legend_named_in_the_hover_and_refused_when_it_names_no_part() {
    use widget_core::paint::Pattern;
    let kit = Kit::new();
    let parts = [PartSpec::new("mil", "Military", Paint::Series(2)), PartSpec::new("mil.damaged", "Damaged Military", Paint::Series(2)).hatched(), PartSpec::new("civ", "Civilian", Paint::Series(4))];
    let mut b = BarsBuilder::shares(9, "Factories", Format::Integer, &parts);
    b.share_row("GER", who("German Reich", 0), known(100), [(Arc::from("mil"), known(50)), (Arc::from("mil.damaged"), known(20)), (Arc::from("civ"), known(30))]);
    let m = b.build().unwrap().into_model();
    assert_eq!(&*m.spec.0.hatched, [Arc::from("part:mil.damaged")]);
    assert_eq!(BarsModel::from_bytes(&m.to_bytes()).unwrap(), m, "the hatched part round-trips through bytes");
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 680.0, 220.0));
    let own = Paint::Series(2).resolve(kit.cx().tokens);
    let p = d.layout.placed(&RowKey::from("GER")).unwrap();
    let hatched: Vec<_> = p.marks.iter().filter_map(|mk| if let Mark::Hatched { hatch, .. } = mk { Some(hatch) } else { None }).collect();
    assert_eq!(hatched.len(), 1, "one hatched span: {:?}", p.marks);
    assert_eq!((hatched[0].line, hatched[0].ground), (own, scene_marks::Color::TRANSPARENT), "in the part's own colour on a clear ground, never the missing-data hatch");
    assert_eq!(bar_rects(p).len(), 2, "the other parts stay filled: {:?}", p.marks);
    let legend = &d.layout.legend.as_ref().expect("a shares legend").1;
    let keyed: Vec<(&str, Pattern, bool)> = legend.iter().map(|e| (e.label.as_str(), e.pattern, e.hatched)).collect();
    assert_eq!(keyed, [("Military", Pattern::Solid, false), ("Damaged Military", Pattern::Hatched, false), ("Civilian", Pattern::Solid, false)], "the legend keys the hatched part in its own colour");
    assert_eq!(legend[1].colour, own);
    let hatches = d.scene.draw_list().into_iter().filter(|(r, _)| r.kind == scene_marks::record::kind::HATCH).count();
    assert_eq!(hatches, 2, "the drawn picture, which the export renders, holds the bar's hatch and the legend's");
    assert_eq!(shown_as(&m, &d.layout, "GER", "part:mil.damaged share"), Some(Shown::Exact), "the reading names the hatched part as drawn");
    let tip = crate::tooltip(&m, &d.layout, &BarTarget::Part(RowKey::from("GER"), Arc::from("part:mil.damaged"))).unwrap();
    let row = tip.rows.iter().find(|r| r.label == "Damaged Military").unwrap_or_else(|| panic!("the hover names the hatched part: {:?}", tip.rows));
    assert_eq!(row.swatch, Some(widget_core::paint::Swatch::Paint(Paint::Series(2), Pattern::Hatched)));
    assert!(matches!(&row.value, TipValue::Figure(f) if f == "20") && row.strong && row.tone == widget_core::tooltip::Tone::Default, "its count (the row prints its share), lit as the hovered part in weight, never in the good-news colour: {:?}", tip.rows);

    let mut ghost = m.clone();
    ghost.spec.0.hatched = Arc::from([Arc::from("part:nuclear")]);
    let refused = Valid::new(ghost.clone()).expect_err("a hatched key naming no part is refused");
    assert!(refused.to_string().contains("part:nuclear"), "{refused}");
    let delta = m.diff(&ghost);
    assert!(m.admits(&delta).is_err(), "and a delta that hatches a part the model does not hold");
    let plain = BarsBuilder::shares(9, "Factories", Format::Integer, &parts[..1]).build().unwrap().into_model();
    assert!(plain.spec.0.hatched.is_empty(), "nothing is hatched unless a part asks");
}

#[test]
fn of_two_parts_the_recording_paints_alike_the_later_is_striped_on_its_segment_and_its_key() {
    let kit = Kit::new();
    let alike = (scene_marks::Color::rgba(0x33, 0x66, 0xcc, 255), scene_marks::Color::rgba(0x35, 0x69, 0xce, 255));
    let parts = [PartSpec::new("arv", "Arvenia", Paint::Recorded(alike.0)), PartSpec::new("bel", "Belmont", Paint::Recorded(alike.1)), PartSpec::new("cor", "Cordia", Paint::Series(4))];
    let mut b = BarsBuilder::shares(9, "Dominance Share", Format::Integer, &parts);
    b.share_row("north", who("North Sea", 0), known(100), [(Arc::from("arv"), known(40)), (Arc::from("bel"), known(35)), (Arc::from("cor"), known(25))]);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 680.0, 220.0));
    let panel = kit.cx().ink(ColourRole::GlassPanelFlat);
    let p = d.layout.placed(&RowKey::from("north")).unwrap();
    let mut owner = None;
    let mut striped = Vec::new();
    for mk in &p.marks {
        match mk {
            Mark::Own(Some(BarTarget::Part(_, k))) => owner = Some(k.to_string()),
            Mark::Hatched { hatch, .. } if hatch.line == panel => striped.extend(owner.clone()),
            _ => {}
        }
    }
    assert_eq!(striped.first().map(String::as_str), Some("part:bel"), "the later of the two look-alike parts takes stripes in the panel's colour across its segment: {:?}", p.marks);
    assert!(striped.iter().all(|k| k == "part:bel"), "and no other part does: {striped:?}");
    let bel = p.marks.iter().skip_while(|mk| !matches!(mk, Mark::Own(Some(BarTarget::Part(_, k))) if &**k == "part:bel")).take_while(|mk| !matches!(mk, Mark::Own(None)));
    let (mut pieces, mut label) = (Vec::new(), None);
    for mk in bel {
        match mk {
            Mark::Hatched { rect, hatch, .. } if hatch.line == panel => pieces.push(rect.from),
            Mark::Text { origin, text, .. } if glyph_string(text) == "35%" => label = Some(origin.from.x),
            _ => {}
        }
    }
    let label = label.expect("the striped segment carries its share label");
    assert!(pieces.len() == 2 && pieces[0].x1 < label && label < pieces[1].x0, "the stripes stop clear of the label's box, either side of it: {pieces:?} around {label}");
    let legend = &d.layout.legend.as_ref().expect("a shares legend").1;
    use widget_core::paint::Pattern;
    let keyed: Vec<(&str, Pattern)> = legend.iter().map(|e| (e.label.as_str(), e.pattern)).collect();
    assert_eq!(keyed, [("Arvenia", Pattern::Solid), ("Belmont", Pattern::Striped), ("Cordia", Pattern::Solid)], "its key shows the stripes beside its name");

    let slot = Paint::Series(1).resolve(kit.cx().tokens);
    let sides = [PartSpec::new("friendly", "Arvenia And Friends", Paint::Recorded(slot)), PartSpec::new("enemy", "Enemies Of Arvenia", Paint::Series(1))];
    let mut b = BarsBuilder::shares(9, "Dominance Share", Format::Integer, &sides);
    b.share_row("north", who("North Sea", 0), known(100), [(Arc::from("friendly"), known(60)), (Arc::from("enemy"), known(40))]);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 680.0, 220.0));
    let legend = &d.layout.legend.as_ref().expect("a shares legend").1;
    let s8 = |c: scene_marks::Color| scene_style::Srgb8::new(c.r(), c.g(), c.b());
    assert!(legend.iter().all(|e| e.pattern == Pattern::Solid), "a side dealt a slot steps away from a recorded colour it looks like, so two sides are never alike and take no stripes");
    assert!(scene_style::series_apart(s8(legend[0].colour), s8(legend[1].colour)), "the two sides are drawn apart");
}

fn army_race() -> Valid<BarsModel> {
    let mut b = BarsBuilder::race(1, "Manpower", Format::Integer);
    b.unit("Manpower").ranked().top(10);
    let rows = [("ITA", "Greater Italy", 2_961_060), ("JAP", "Imperial Japan", 2_832_600), ("GER", "German Reich", 2_750_520), ("SOV", "Soviet Union", 2_354_040), ("CZE", "Protektorat Bohmen-Mahren", 1_470_345), ("SPR", "Nationalist Spain", 17_900)];
    for (i, (key, name, v)) in rows.into_iter().enumerate() {
        b.row(key, who(name, u8::try_from(i).unwrap()), known(v));
    }
    b.build().unwrap()
}

#[test]
fn a_cut_ranked_race_keeps_its_scope_and_followed_row_while_scrolling() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Manpower", Format::Integer);
    b.unit("Manpower").sorted(Direction::Descending).ranked().top(10).follow("R40");
    for i in 0..40i64 {
        b.row(&format!("R{i}"), who(&format!("Country {i}"), u8::try_from(i).unwrap()), known(1000 - i));
    }
    b.row("R40", who("Country 40", 10), known(17));
    let m = b.build().unwrap();
    let seen = |d: &Drawn| {
        let state = BarsState::default();
        Bars::in_view(&m, &state, &d.layout).unwrap_or_else(|| Bars::foot(&m, &state, &kit.cx())).scope.map(|s| s.text())
    };
    let tall = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 540.0, 900.0));
    assert_eq!(seen(&tall).as_deref(), None, "where the value axis names the unit, the foot does not say it again");
    let (unit_x, _) = tall.layout.axis_unit.as_ref().expect("the race's value axis names its unit");
    let ticks = tall.layout.ticks.as_ref().expect("a value axis");
    assert!(*unit_x >= tall.layout.geo.plot_left && ticks.height == kit.styles.bars.axis_height, "the axis caption sits on its own line under the axis, never inline before its first tick");
    assert!(ticks.top + ticks.height + kit.cx().ty(scene_style::TypeRole::Label).line_height <= tall.layout.body.y1 + 0.5, "and the body holds that line");
    let l = &tall.layout;
    let followed = RowKey::from("R40");
    assert_eq!(l.index_of(&m, &followed), Some(10), "Always Show adds a navigable row after the top ten");
    let row = l.placed(&followed).expect("the followed row is visible in the full list");
    assert_eq!(m.rows.cell(row.index, m.rows.column(crate::col::RANK).unwrap()).int(), Some(41));
    let room = l.body.y1 - (l.rows_top + l.viewport);
    let short = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, l.rows_top + 3.0 * l.tops[0].1 + room));
    let placed = short.layout.visible.len();
    assert!((2..10).contains(&placed), "the short race is cut: {placed} rows placed");
    assert!(short.layout.extent <= short.layout.viewport + 0.5, "a Top it cannot hold draws the rows that fit whole, so nothing scrolls: {} in {}", short.layout.extent, short.layout.viewport);
    assert_eq!(Bars::drawn_view(&m, &short.layout).and_then(|d| d.shown), u32::try_from(placed - 1).ok(), "and its chip says the count drawn beside the followed row");
    assert_eq!(seen(&short).as_deref(), Some("Manpower"));
    let mut end = BarsState::default();
    end.list.scroll = widget_core::Scroll::new(1_000_000.0);
    let last = draw(&kit, &m, None, &end, short.layout.body);
    assert_eq!(seen(&last).as_deref(), Some("Manpower"));
    assert!(last.layout.placed(&followed).is_some());
    assert!(short.layout.placed(&RowKey::from("R40")).is_some(), "the followed row keeps its place");
}

#[test]
fn a_butterfly_whose_view_counted_its_top_draws_the_leaders_that_fit_and_says_that_count() {
    let kit = Kit::new();
    let mut b = BarsBuilder::butterfly(1, "Losses", "Kills", Format::Integer);
    b.counted_of(10, 74).follow("R40").foot([widget_models::bars::top_by(10, "Losses")]);
    for i in 0..10i64 {
        b.sides_row(&format!("R{i}"), who(&format!("Country {i}"), u8::try_from(i).unwrap()), known(1000 - i), known(500)).country(&format!("C{i:02}"));
    }
    b.sides_row("R40", who("Country 40", 10), known(17), known(5)).country("C40");
    let m = b.build().unwrap();
    let tall = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 900.0));
    assert_eq!(Bars::drawn_view(&m, &tall.layout), None, "a tile that holds the view's Top draws it whole");
    let short = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 600.0, 150.0));
    let l = &short.layout;
    let leaders = l.visible.iter().filter(|p| p.key.as_str() != "R40").count();
    assert!((1..10).contains(&leaders) && l.placed(&RowKey::from("R40")).is_some(), "a short tile draws fewer leaders and keeps the followed row: {leaders}");
    assert!(l.extent <= l.viewport + 0.5, "so nothing scrolls: {} in {}", l.extent, l.viewport);
    assert_eq!(Bars::drawn_view(&m, l).and_then(|d| d.shown), u32::try_from(leaders).ok(), "the chip counts the leaders drawn");
    let foot = Bars::in_view(&m, &BarsState::default(), l).and_then(|f| f.scope).map(|s| s.text()).unwrap_or_default();
    assert_eq!(foot, format!("Top {leaders} By Losses"), "and so does the foot the view words");
}

#[test]
fn a_followed_bar_held_at_the_foot_stays_put_and_whole_while_the_rows_scroll() {
    let kit = Kit::new();
    let cx = kit.cx();
    let frame = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: false, reduced: false, reset: false };
    for (top, height) in [(None, 300.0), (Some(10), 290.0), (Some(10), 296.0), (Some(10), 302.0)] {
        let mut b = BarsBuilder::race(1, "Manpower", Format::Integer);
        b.unit("Manpower").sorted(Direction::Descending).ranked().follow("R30");
        if let Some(top) = top {
            b.top(top);
        }
        for i in 0..40i64 {
            b.row(&format!("R{i}"), who(&format!("Country {i}"), u8::try_from(i).unwrap()), known(1000 - i));
        }
        let followed = scene_marks::Key::of(("bars", "row", &RowKey::from("R30")));
        let mut p = panel(&kit, (500.0, height));
        p.set_model(b.build().unwrap(), None);
        p.rebuild(&cx, Fades::NONE);
        p.pose(&cx, &Clock::still(0.0));
        let l = p.layout().unwrap();
        let _ = p.wheel(&cx, Point::new(l.body.x0 + 20.0, l.rows_top + 10.0), Point::new(0.0, 0.0), widget_core::Step::Notches(3));
        let mut checked = 0;
        for step in 0..90 {
            p.pose(&cx, &frame);
            p.rebuild(&cx, Fades::NONE);
            p.pose(&cx, &Clock { dt: 0.0, ..frame });
            let l = p.layout().unwrap();
            let Some(kept) = l.placed(&RowKey::from("R30")) else { continue };
            let posed = p.scene().transform(followed).unwrap().translate.y;
            let held = l.rows_top + kept.top - l.scroll;
            assert!((posed - held).abs() < 1.0, "{top:?} at {height} px, frame {step}: the followed bar is drawn where it is held, not carried by the scroll: drawn {posed}, held {held}");
            assert!(kept.top >= l.scroll - 0.5 && kept.top + kept.height <= l.scroll + l.window + 0.5, "{top:?} at {height} px, frame {step}: the followed bar is whole inside the rows: {}..{} in {}..{}", kept.top, kept.top + kept.height, l.scroll, l.scroll + l.window);
            checked += 1;
        }
        assert!(checked > 30, "{top:?} at {height} px: the followed bar stays in sight through the scroll: {checked}");
    }
}

fn value_label(l: &BarsLayout, key: &str) -> (String, Rect) {
    let p = l.placed(&RowKey::from(key)).unwrap();
    let text = p.marks.iter().find_map(|m| match m {
        Mark::Text { text, .. } if glyph_string(text).chars().next().is_some_and(|c| c.is_ascii_digit()) => Some(glyph_string(text)),
        _ => None,
    });
    (text.expect("a value label"), *p.labels.last().expect("the value label's settled rect"))
}

#[test]
fn ranked_values_are_never_cut_narrow_widths_print_compact_figures_and_the_top_value_sits_outside_its_bar() {
    let kit = Kit::new();
    let m = army_race();
    for (w, short, top) in [(680.0, false, "2,961,060"), (340.0, true, "2.96M")] {
        let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, w, 300.0));
        let l = &d.layout;
        assert_eq!(l.geo.short, short, "at {w} px compact figures are {short}");
        let (text, rect) = value_label(l, "ITA");
        assert_eq!(text, top, "at {w} px the top bar prints {top}");
        assert!(rect.x0 >= l.axes[0].px(2_961_060.0), "at {w} px the top value sits outside its bar: {rect:?}");
        for key in ["ITA", "JAP", "GER", "SOV", "CZE", "SPR"] {
            let (text, rect) = value_label(l, key);
            assert!(rect.x1 <= l.geo.right + 0.5, "at {w} px {key}'s {text} ends inside the widget: {rect:?} past {}", l.geo.right);
        }
        assert_eq!(value_label(l, "SPR").0, if short { "17.90K" } else { "17,900" }, "compact figures keep their own suffix and share the set's decimal count with 2.96M");
        let plot = l.geo.plot_right - l.geo.plot_left;
        assert!(plot >= kit.styles.frame.plot_least - 1.0, "at {w} px the bars keep at least their least width: {plot} px");
        let spr = l.placed(&RowKey::from("SPR")).unwrap();
        assert!(bar_rects(spr).iter().all(|r| r.from.width() * l.axes[0].scale() >= kit.styles.bars.min_bar - 1e-3), "at {w} px a small bar keeps a visible width");

        let ticks = l.ticks.as_ref().expect("a ranked race draws its axis");
        let labels: Vec<String> = ticks.ticks.iter().map(|(_, t)| glyph_string(t)).collect();
        assert!(labels.iter().all(|t| !t.contains(',')), "at {w} px the axis prints compact ticks: {labels:?}");
        let declared = &d.picture.ticks[0];
        let a = l.axes[0];
        let shown = a.target.max(a.data.from).max(a.data.to);
        let placed: Vec<(usize, f32)> = declared.placed(a.scale(), shown).into_iter().enumerate().filter_map(|(i, x)| x.map(|x| (i, x))).collect();
        assert!(placed.len() >= 2, "at {w} px the axis keeps at least two labels: {labels:?} placed {placed:?}");
        let (last, left) = *placed.last().unwrap();
        let at = a.origin + declared.labels[last].at * a.scale();
        assert!((left - (at - declared.labels[last].width * 0.5).round()).abs() <= 1.0, "at {w} px the last tick label {} sits centred on its tick", labels[last]);
    }
    let wide = layout_of(&kit, &m, None, 680.0, 300.0);
    let labels: Vec<String> = wide.ticks.as_ref().unwrap().ticks.iter().map(|(_, t)| glyph_string(t)).collect();
    assert_eq!(labels, ["0", "1M", "2M", "3M"], "1M, 2M, 3M, not 1,000,000");
}

#[test]
fn a_race_takes_its_figures_form_from_the_reach_of_its_axis_and_keeps_it_while_its_rows_change() {
    let kit = Kit::new();
    let cx = kit.cx();
    let race = |rows: &[(&str, &str, i64)]| {
        let mut b = BarsBuilder::race(1, "Manpower", Format::Integer);
        b.sorted(Direction::Descending);
        for (i, (key, name, v)) in rows.iter().enumerate() {
            b.row(key, who(name, u8::try_from(i).unwrap()), known(*v));
        }
        b.build().unwrap()
    };
    let below = race(&[("ITA", "Greater Italy", 960_000), ("CZE", "Protektorat Bohmen-Mahren", 400_000)]);
    let above = race(&[("ITA", "Greater Italy", 1_040_000), ("CZE", "Protektorat Bohmen-Mahren", 400_000)]);
    for w in (200..900).step_by(4).map(|w| w as f32) {
        let (a, b) = (layout_of(&kit, &below, None, w, 200.0), layout_of(&kit, &above, None, w, 200.0));
        assert_eq!(a.geo.short, b.geo.short, "at {w} px a lead growing from 960,000 to 1,040,000 inside its axis keeps the figures' form");
    }
    let renamed = race(&[("ITA", "Greater Italy", 960_000), ("BOH", "Bohemia", 400_000)]);
    let state = BarsState::default();
    let held = (200..900).step_by(2).map(|w| w as f32).find(|&w| {
        let body = canvas(&kit, w, 200.0);
        let was = Bars::layout(&below, None, &state, body, &cx);
        let fresh = Bars::layout(&renamed, None, &state, body, &cx);
        let kept = Bars::relayout(&renamed, None, &state, body, &cx, widget_core::Previous { model: &below, next: None, state: &state, body, layout: was.clone() });
        was.geo.short && !fresh.geo.short && kept.geo.short
    });
    assert!(held.is_some(), "a race already printing compact figures keeps them when a row change leaves full figures only just room");
}

#[test]
fn a_fixed_set_of_bars_keeps_the_row_pitch_of_every_race_and_marks_its_need_even_when_use_meets_it() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Received", Format::Integer);
    b.unit("Fuel Per Day");
    b.row("army", who("Army", 0), known(48)).target(known(48));
    b.row("air", who("Air", 1), known(0));
    b.row("navy", who("Navy", 2), known(10)).target(known(20));
    let l = layout_of(&kit, &b.build().unwrap(), None, 680.0, 330.0);
    assert_eq!(l.row_height, kit.styles.bars.row_height, "three branches keep the pitch every race has, whatever room is left below them");
    let army = l.placed(&RowKey::from("army")).unwrap();
    assert!(army.marks.iter().any(|m| matches!(m, Mark::Tick { .. })), "use that meets its need still marks the need");
    let ranked = layout_of(&kit, &army_race(), None, 680.0, 600.0);
    assert_eq!(ranked.row_height, kit.styles.bars.row_height, "and so does a ranked list of any length");
}

#[test]
fn split_race_bars_carry_their_legend_on_top() {
    let kit = Kit::new();
    let parts = [PartSpec::new("bb", "Battleships", Paint::Series(1)), PartSpec::new("dd", "Destroyers", Paint::Series(2))];
    let mut b = BarsBuilder::race_with_parts(1, "Ships", Format::Integer, &parts);
    b.unit("Ships").ranked();
    b.row("ENG", who("United Kingdom", 0), known(30)).parts([(Arc::from("bb"), known(10)), (Arc::from("dd"), known(20))]);
    let l = layout_of(&kit, &b.build().unwrap(), None, 600.0, 300.0);
    let (rect, entries) = l.legend.as_ref().expect("split bars name their colours");
    assert_eq!(entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), ["Battleships", "Destroyers"]);
    assert!(rect.y1 <= l.rows_top, "the legend sits above the bars");
}

#[test]
fn a_ranking_withheld_for_every_row_draws_no_column_of_dashes_and_a_readout_names_its_figures() {
    let kit = Kit::new();
    let parts = [PartSpec::new("won", "Succeeded", Paint::Series(1)), PartSpec::new("rest", "Other Launched", Paint::Series(2))];
    let mut b = BarsBuilder::race_with_parts(1, "Raids Launched", Format::Integer, &parts);
    b.ranked().unranked("The counts are known only as a lower bound.").readout_header("Launched \u{b7} Succeeded");
    b.row("a", who("Arvenia", 0), known(5)).readout(Readout::of(tv("5 \u{b7} 2"))).parts([(Arc::from("won"), known(2)), (Arc::from("rest"), known(3))]);
    b.row("b", who("Belmont", 1), known(3)).readout(Readout::of(tv("3 \u{b7} 3"))).parts([(Arc::from("won"), known(3)), (Arc::from("rest"), known(0))]);
    let m = b.build().unwrap();
    let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, 700.0, 240.0));
    let l = &d.layout;
    assert!(!l.geo.ranked && l.geo.media_x == l.geo.left, "no rank column is reserved when no row can be ranked");
    let cue = |row: &str, way: &str| d.scene.extent(scene_marks::Key::of(("bars", way, row)).child("mark"));
    assert!(["a", "b"].iter().all(|row| cue(row, "up").is_none() && cue(row, "down").is_none()), "with no rank column, no rank-change cue is drawn over the flag or name");
    assert!(l.visible.iter().all(|p| !p.marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if glyph_string(text) == widget_core::missing::DASH))), "no column of dashes");
    assert_eq!(shown_as(&m, l, "a", "rank"), Some(Shown::Withheld), "the withheld rank is still in the reading");
    assert!(l.geo.show_readout, "the readout is shown at 700 px");
    assert!(d.scene.semantics().iter().any(|n| n.role == Role::Label && n.name == "Launched \u{b7} Succeeded"), "the readout column says which figure is which");
}

#[test]
fn a_drill_whose_parts_are_not_named_under_the_part_still_widens_from_it_and_closes_back_into_it() {
    use crate::layout::Drill;
    use widget_core::drill::{Drillable, Into};
    let kit = Kit::new();
    let cx = kit.cx();
    let into = |ids: &[&str]| Into { ids: ids.iter().map(|i| Arc::from(*i)).collect(), name: Arc::from("Part"), title: Arc::from("Part Produced"), view: None };
    let model = |parts: &[(&str, i64)], trail: &[&[&str]]| {
        let specs: Vec<PartSpec> = parts.iter().enumerate().map(|(i, (k, _))| PartSpec::new(*k, k.to_uppercase(), Paint::Series(u8::try_from(i).unwrap()))).collect();
        let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &specs);
        b.scale_max(Fixed::integer(100));
        b.row("r", who("Region", 7), known(parts.iter().map(|(_, v)| v).sum())).parts(parts.iter().map(|(k, v)| (Arc::from(*k), known(*v))));
        let mut m = b.build().unwrap().into_model();
        let path: Vec<&str> = trail.last().map(|t| t.to_vec()).unwrap_or_default();
        let parts = parts.iter().map(|(k, _)| (Arc::from(format!("part:{k}")), into(&[path.as_slice(), &[k]].concat()))).collect();
        m.spec.0.drill = Some(Drillable { trail: trail.iter().map(|t| into(t)).collect(), parts, share: None, held: Vec::new(), moved: None });
        m
    };
    let body = canvas(&kit, 600.0, 200.0);
    let state = BarsState::default();
    let from = |l: &BarsLayout, part: &str| {
        let mut owner: Option<Arc<str>> = None;
        l.visible[0].marks.iter().find_map(|m| match m {
            Mark::Own(t) => {
                owner = t.as_ref().and_then(|t| if let BarTarget::Part(_, k) = t { Some(k.clone()) } else { None });
                None
            }
            Mark::From(d) if owner.as_deref() == Some(part) => Some(*d),
            _ => None,
        })
    };
    let purposes = model(&[("new", 70), ("conv", 30)], &[]);
    let designs = model(&[("d1", 40), ("d2", 30)], &[&["new"]]);
    let top = Bars::layout(&purposes, None, &state, body, &cx);
    let opened = Bars::relayout(&designs, None, &state, body, &cx, widget_core::Previous { model: &purposes, next: None, state: &state, body, layout: top });
    assert!(from(&opened, "part:d1").is_some_and(|d: Drill| !d.out), "a design widens out of the purpose it was drilled from: {:?}", from(&opened, "part:d1"));
    let back = Bars::relayout(&purposes, None, &state, body, &cx, widget_core::Previous { model: &designs, next: None, state: &state, body, layout: opened });
    assert!(from(&back, "part:new").is_some_and(|d: Drill| d.out), "and the purpose closes back over its designs");
    assert!(from(&back, "part:conv").is_some_and(|d: Drill| d.out && d.from.width() == 0.0), "while its sibling grows back from the bar's end");
}

#[test]
fn a_split_race_hover_lists_the_parts_its_bar_holds_not_the_parts_at_nothing() {
    let kit = Kit::new();
    let specs = [PartSpec::new("v4", "V4", Paint::Series(0)), PartSpec::new("kv1", "KV-1", Paint::Series(1)), PartSpec::new("none", "Unknown", Paint::Series(2))];
    let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &specs);
    b.row("SOV", who("Soviet Union", 1), known(30)).parts([(Arc::from("v4"), known(0)), (Arc::from("kv1"), known(30)), (Arc::from("none"), Value::NotRecorded(reason("Not read")))]);
    let m = b.build().unwrap().into_model();
    let l = Bars::layout(&m, None, &BarsState::default(), canvas(&kit, 600.0, 200.0), &kit.cx());
    let tip = crate::family::tooltip(&m, &l, &BarTarget::Row(RowKey::from("SOV"))).unwrap();
    let labels: Vec<&str> = tip.rows.iter().map(|r| r.label.as_str()).collect();
    assert!(labels.contains(&"KV-1") && !labels.contains(&"V4"), "another country's design at nothing is not listed: {labels:?}");
    assert!(labels.contains(&"Unknown"), "a part not recorded is still said: {labels:?}");
}

#[test]
fn a_drilled_part_widens_to_its_bar_then_splits_into_its_parts_colours_and_closes_back_into_its_place_on_the_way_out() {
    use crate::layout::Drill;
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |parts: &[(&str, i64)]| {
        let specs: Vec<PartSpec> = parts.iter().enumerate().map(|(i, (k, _))| PartSpec::new(*k, k.to_uppercase(), Paint::Series(u8::try_from(i).unwrap()))).collect();
        let mut b = BarsBuilder::race_with_parts(1, "Total", Format::Integer, &specs);
        b.scale_max(Fixed::integer(100));
        b.row("r", who("Region", 7), known(parts.iter().map(|(_, v)| v).sum())).parts(parts.iter().map(|(k, v)| (Arc::from(*k), known(*v))));
        b.build().unwrap().into_model()
    };
    let body = canvas(&kit, 600.0, 200.0);
    let state = BarsState::default();
    let owned = |l: &BarsLayout| -> Vec<(Arc<str>, Option<Drill>, bool, Rect, scene_marks::Color)> {
        let mut out: Vec<(Arc<str>, Option<Drill>, bool, Rect, scene_marks::Color)> = Vec::new();
        let (mut owner, mut drill, mut leaving) = (None, None, false);
        for m in &l.visible[0].marks {
            match m {
                Mark::Own(t) => {
                    owner = t.as_ref().and_then(|t| if let BarTarget::Part(_, k) = t { Some(k.clone()) } else { None });
                    (drill, leaving) = (None, false);
                }
                Mark::From(d) => drill = Some(*d),
                Mark::Leaving => leaving = true,
                Mark::Bar { rect, colour, .. } => out.extend(owner.clone().map(|k| (k, drill, leaving, rect.from, *colour))),
                _ => {}
            }
        }
        out
    };
    let part = |l: &BarsLayout, key: &str| owned(l).into_iter().find(|p| &*p.0 == key).expect("the part is drawn");
    let rgb = |c: scene_marks::Color| [c.r(), c.g(), c.b()].map(|v| f32::from(v) / 255.0);
    let tint = |from: scene_marks::Color, to: scene_marks::Color| {
        let (a, b) = (rgb(from), rgb(to));
        std::array::from_fn::<f32, 3, _>(|i| a[i] - b[i])
    };
    let top = model(&[("x", 70), ("y", 30)]);
    let top_l = Bars::layout(&top, None, &state, body, &cx);
    let drilled = model(&[("x/a", 40), ("x/b", 30)]);
    let drilled_l = Bars::relayout(&drilled, None, &state, body, &cx, widget_core::Previous { model: &top, next: None, state: &state, body, layout: Bars::layout(&top, None, &state, body, &cx) });
    let (x, y) = (part(&top_l, "part:x"), part(&top_l, "part:y"));
    let (a, b) = (part(&drilled_l, "part:x/a"), part(&drilled_l, "part:x/b"));
    let bar = Rect::new(a.3.x0, a.3.y0, b.3.x1.max(a.3.x1), a.3.y1);
    assert_eq!(a.1, Some(Drill { from: x.3, via: bar, tint: tint(x.4, a.4), out: false }), "a part of the drilled part widens from the span it had to the whole bar, in its colour, then splits into its own");
    assert_eq!(b.1, Some(Drill { from: x.3, via: bar, tint: tint(x.4, b.4), out: false }));
    let gone = part(&drilled_l, "part:y");
    assert!(gone.2 && gone.3.width() == 0.0 && gone.3.x0 == bar.x1 && gone.4 == y.4, "the sibling the drill leaves squeezes to the bar end it was nearer, in its colour: {:?}", gone.3);
    assert_eq!(gone.1, Some(Drill { from: y.3, via: gone.3, tint: scene_marks::UNTINTED, out: false }), "while the drilled part widens");
    let hovered = Bars::relayout(&drilled, None, &state, body, &cx, widget_core::Previous { model: &drilled, next: None, state: &state, body, layout: drilled_l.clone() });
    assert!(part(&hovered, "part:y").2, "a layout while it leaves keeps it leaving");
    let back = Bars::relayout(&top, None, &state, body, &cx, widget_core::Previous { model: &drilled, next: None, state: &state, body, layout: drilled_l });
    let (x2, y2) = (part(&back, "part:x"), part(&back, "part:y"));
    let closing = Rect::new(a.3.x0.min(b.3.x0), a.3.y0, a.3.x1.max(b.3.x1), a.3.y1);
    assert_eq!(x2.1, Some(Drill { from: closing, via: closing, tint: tint(a.4, x2.4), out: true }), "on the way out the part takes its colour from its largest part where its parts were, then closes into its place");
    let end = Rect::new(top_l.visible[0].marks.iter().fold(0.0f32, |m, k| if let Mark::Bar { rect, .. } = k { m.max(rect.from.x1) } else { m }), y.3.y0, 0.0, y.3.y1);
    assert_eq!(y2.1, Some(Drill { from: Rect::new(end.x0, end.y0, end.x0, end.y1), via: Rect::new(end.x0, end.y0, end.x0, end.y1), tint: [0.0; 3], out: true }), "its sibling grows back from the bar end once the part has its colour");
    assert!(!y2.2, "the sibling is back, not leaving");

    let mut p = panel(&kit, (600.0, 200.0));
    let tinted = |p: &widget_core::Panel<Bars>| p.scene().draw_list().iter().any(|(_, s)| s.tint != scene_marks::UNTINTED);
    p.set_model(widget_core::model::Valid::new(top).unwrap(), None);
    p.rebuild(&cx, scene_marks::Fades::NONE);
    p.pose(&cx, &widget_core::Clock::still(0.0));
    let y_mid = p.layout().unwrap().row_rect(0).centre().y;
    let on_x = (0..600).map(|k| Point::new(k as f32, y_mid)).find(|&at| matches!(p.over(at), Some(widget_core::Target::Body(BarTarget::Part(_, k))) if &*k == "part:x")).expect("part x under the pointer");
    let _ = p.pointer_move(&cx, on_x);
    p.rebuild(&cx, scene_marks::Fades::NONE);
    p.set_model(widget_core::model::Valid::new(drilled).unwrap(), None);
    p.rebuild(&cx, scene_marks::Fades::NONE);
    let tick = widget_core::Clock { dt: 1.0 / 60.0, reset: false, ..widget_core::Clock::still(0.0) };
    p.pose(&cx, &tick);
    assert!(tinted(&p), "in a panel, with the pointer on the part it drilled, which a settle then lets go, the drilled parts still arrive widening in its colour");
    for _ in 0..30 {
        p.pose(&cx, &tick);
    }
    assert!(!tinted(&p), "and end in their own colours");
}

#[test]
fn an_exported_copy_held_at_a_drill_reads_that_drill() {
    let kit = Kit::new();
    let mut p = panel(&kit, (600.0, 300.0));
    p.hold_drill(&["c:interface_category_armor".to_owned(), "y:heavy_tank".to_owned(), format!("{}Heavy Tank", widget_core::drill::LABEL)]);
    let held = p.drilling();
    assert_eq!(held.path(), [std::sync::Arc::from("c:interface_category_armor"), std::sync::Arc::from("y:heavy_tank")], "the exported widget reads the editor's drilled part, not its top level");
    assert!(!held.is_rooted(), "the drill stays a drill, so the export's breadcrumb and title are the drilled ones");
}

#[test]
fn a_resized_race_lands_every_row_on_its_new_place_in_the_same_frame_rather_than_gliding_there() {
    let kit = Kit::new();
    let cx = kit.cx();
    let moving = Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0, playing: false, reduced: false, reset: false };
    let posed = |size: (f32, f32), grown: Option<(f32, f32)>| {
        let mut p = panel(&kit, size);
        p.set_model(big_race(12), None);
        p.rebuild(&cx, Fades::NONE);
        let _ = p.pose(&cx, &Clock::still(0.0));
        if let Some(grown) = grown {
            p.resize(grown);
            p.rebuild(&cx, Fades::NONE);
            let _ = p.pose(&cx, &moving);
        }
        p
    };
    let grown = posed((300.0, 160.0), Some((900.0, 640.0)));
    let fresh = posed((900.0, 640.0), None);
    let layout = layout_of(&kit, &big_race(12), None, 900.0, 640.0);
    assert!(layout.visible.len() > 6, "the tall panel shows rows the short one could not");
    for row in &layout.visible {
        assert_eq!(grown.scene().transform(row.ids.slot), fresh.scene().transform(row.ids.slot), "row {} is where a panel laid out at this size draws it", row.index);
    }
}

#[test]
fn a_two_sided_row_keeps_its_names_values_and_bars_apart_at_every_width() {
    let kit = Kit::new();
    let mut b = BarsBuilder::opponents(1, "Equipment Destroyed", Format::Share);
    let share = |permyriad: i128| Value::known(Fixed::new(permyriad, 4).unwrap());
    b.pair_row("ARA", Some((Who::named("Littoral Harbour Council of Vessin", Paint::Series(1)).art(Art::new("flag:ARA", "ARA")), share(100))), Some(("SPA", Who::named("Nationalist Spain", Paint::Series(2)).art(Art::new("flag:SPA", "SPA")), share(9_800))));
    let m = b.build().unwrap();
    for w in [520.0, 420.0, 360.0, 300.0, 260.0, 220.0, 200.0] {
        let l = layout_of(&kit, &m, None, w, 160.0);
        let g = &l.geo;
        assert!(g.plot_left <= g.plot_right && g.right_plot_left <= g.right_plot_right, "at {w} px a plot runs backwards: {g:?}");
        assert!(g.plot_right <= g.centre && g.right_plot_left >= g.centre, "at {w} px a side's bars cross the centre: {g:?}");
        let p = l.placed(&RowKey::from("ARA")).unwrap();
        let lines: Vec<(String, f32, f32, f32)> = p.marks.iter().filter_map(|m| match m {
            Mark::Text { origin, text, .. } => Some((glyph_string(text), origin.from.x, origin.from.x + text.width, origin.from.y)),
            _ => None,
        }).collect();
        for (i, a) in lines.iter().enumerate() {
            for b in &lines[i + 1..] {
                let same_line = (a.3 - b.3).abs() < 1.0;
                assert!(!same_line || a.2 <= b.1 + 0.5 || b.2 <= a.1 + 0.5, "at {w} px {a:?} runs into {b:?}");
            }
        }
        let mut spans: Vec<(String, f32, f32)> = lines.into_iter().map(|(s, x0, x1, _)| (s, x0, x1)).collect();
        spans.sort_by(|a, b| a.1.total_cmp(&b.1));
        let values: Vec<&(String, f32, f32)> = spans.iter().filter(|s| s.0.ends_with('%')).collect();
        assert_eq!(values.len(), 2, "at {w} px both sides keep their figure: {spans:?}");
        assert!(values[0].1 >= g.plot_right - 0.5 && values[1].2 <= g.right_plot_left + 0.5, "at {w} px a figure sits over its bars: {values:?} against {g:?}");
    }
}

#[test]
fn a_narrow_butterfly_keeps_its_side_headings_before_their_swatches() {
    let kit = Kit::new();
    let mut b = BarsBuilder::butterfly(1, "Casualties Taken", "Casualties Dealt", Format::Integer);
    b.name_header("Country").ordered_by(Head::Right);
    b.sides_row("JAP", who("Imperial Japan", 0), known(103_415), known(988_152));
    b.sides_row("SPA", who("Nationalist Spain", 1), known(92_493), known(278_235));
    let m = b.build().unwrap();
    let mut b = BarsBuilder::butterfly(1, "Industry Received", "Industry Sent", Format::Number(NumberFormat::new(2).fixed()));
    b.name_header("Country").ordered_by(Head::Left);
    b.sides_row("GER", who("Duchy of Marrowfen", 0), known(24_659), known(8_000));
    b.sides_row("SPA", who("Vessin", 1), known(0), known(0));
    let sorted_left = b.build().unwrap();
    for (m, w) in [(&m, 340.0), (&m, 300.0), (&m, 270.0), (&sorted_left, 340.0), (&sorted_left, 300.0), (&sorted_left, 270.0)] {
        let l = layout_of(&kit, m, None, w, 200.0);
        for side in [Head::Left, Head::Right] {
            let head = l.heads.iter().find(|h| h.head == Some(side)).unwrap();
            assert!(head.text.as_ref().is_some_and(|t| !t.glyphs.is_empty()), "at {w} px the {side:?} side shows its colour but not its name");
        }
        for (i, a) in l.heads.iter().enumerate() {
            for b in &l.heads[i + 1..] {
                let apart = a.rect.x1 <= b.rect.x0 || b.rect.x1 <= a.rect.x0;
                assert!(apart, "at {w} px the headings {:?} and {:?} share pixels: {:?} and {:?}", a.head, b.head, a.rect, b.rect);
            }
            if let Some(t) = &a.text {
                assert!(a.x >= a.rect.x0 && a.x + t.width <= a.rect.x1 + 0.5, "at {w} px the {:?} heading is drawn outside its own place", a.head);
            }
        }
    }
}

fn flag_of(tag: &str) -> Art {
    Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag)
}

#[test]
fn a_bar_column_keeps_a_word_of_every_country_name_or_shows_every_flag_alone() {
    let kit = Kit::new();
    let mut b = BarsBuilder::race(1, "Factories", Format::Integer);
    b.row("SPA", Who::named("Nationalist Spain", Paint::Series(1)).art(flag_of("SPA")), known(94));
    b.row("ITA", Who::named("Italy", Paint::Series(2)).art(flag_of("ITA")), known(257));
    b.row("INF", Who::named("Infantry Equipment", Paint::Series(3)).art(Art::new("equipment/1/sprite/x", "INF")), known(40));
    let m = b.build().unwrap();
    let mut bare = 0;
    for w in [420.0, 300.0, 240.0, 200.0] {
        let l = layout_of(&kit, &m, None, w, 200.0);
        let named: Vec<String> = ["SPA", "ITA"].iter().map(|key| texts(&l, key).into_iter().filter(|t| t.chars().any(char::is_alphabetic)).collect::<Vec<_>>().join(" ")).collect();
        for n in &named {
            let kept = n.trim_end_matches('\u{2026}');
            assert!(n.is_empty() || ["Nationalist Spain", "Italy"].contains(&n.as_str()) || (n.ends_with('\u{2026}') && "Nationalist Spain".starts_with(&format!("{kept} "))), "at {w} px a country's name {n:?} is whole or cut after a whole word");
        }
        assert_eq!(named[0].is_empty(), named[1].is_empty(), "at {w} px one country is named and another shows its flag alone: {named:?}");
        bare += usize::from(named.iter().all(String::is_empty));
        for key in ["SPA", "ITA"] {
            assert!(!l.placed(&RowKey::from(key)).unwrap().spoken.name.is_empty(), "at {w} px a flag shown alone still names its country to a screen reader");
        }
    }
    assert!(bare > 0, "some width is too narrow for any first word, so every flag stands alone");
    let narrow = layout_of(&kit, &m, None, 200.0, 200.0);
    assert!(texts(&narrow, "INF").iter().any(|t| t.starts_with("Inf")), "a row with no flag keeps a shortened name: {:?}", texts(&narrow, "INF"));
}

#[test]
fn a_race_on_a_fixed_scale_keeps_a_larger_value_and_its_figure_inside_the_plot() {
    let kit = Kit::new();
    let signed = Format::Number(NumberFormat::new(2).signed().percent(widget_core::format::Percent::Points));
    let mut b = BarsBuilder::race(1, "World Tension", signed);
    b.scale_max(Fixed::integer(100));
    b.row("GER", who("German Reich", 0), Value::known(Fixed::new(14_153, 2).unwrap()));
    b.row("ITA", who("Greater Italy", 1), Value::known(Fixed::new(2_844, 2).unwrap()));
    let m = b.build().unwrap();
    for w in [360.0, 300.0, 260.0] {
        let l = layout_of(&kit, &m, None, w, 200.0);
        let p = l.placed(&RowKey::from("GER")).unwrap();
        let shift = p.marks.iter().find_map(|m| match m {
            Mark::Text { text, .. } if glyph_string(text).contains("141") => text.glyphs.first().map(|g| g.x),
            _ => None,
        }).expect("the figure is drawn");
        assert!(shift >= 0, "at {w} px the longest bar's figure is pushed back over its bar: its glyphs start at {shift}");
        let end = bar_rects(p).iter().map(|r| l.axes[0].px(r.from.x1)).fold(0.0, f32::max);
        assert!(end <= l.geo.plot_right + 0.5, "at {w} px a value above the scale's maximum runs its bar to {end}, past the plot's end at {}", l.geo.plot_right);
    }
}

#[test]
fn a_mix_and_a_race_draw_no_two_series_alike_and_each_part_in_its_legend_colour() {
    let kit = Kit::new();
    let cx = kit.cx();
    let apart = |a: scene_marks::Color, b: scene_marks::Color| scene_style::series_apart(scene_style::Srgb8::new(a.r(), a.g(), a.b()), scene_style::Srgb8::new(b.r(), b.g(), b.b()));
    let parts: Vec<PartSpec> = [("cas", "Close Air Support", 0), ("tac", "Tactical Bomber", 0), ("fighter", "Fighter", 2), ("naval", "Naval Bomber", 8)].iter().map(|&(k, l, s)| PartSpec::new(k, l, Paint::Series(s))).collect();
    let mut b = BarsBuilder::shares(1, "Air wings", Format::Integer, &parts);
    b.share_row("GER", who("German Reich", 0).art(flag_of("GER")), known(100), [("cas", 40), ("tac", 30), ("fighter", 20), ("naval", 10)].map(|(k, v)| (Arc::from(k), known(v))));
    let mix = b.build().unwrap();
    let l = layout_of(&kit, &mix, None, 640.0, 300.0);
    let legend = &l.legend.as_ref().expect("a mix keys its parts").1;
    let colours: Vec<(String, scene_marks::Color)> = legend.iter().map(|e| (e.label.clone(), e.colour)).collect();
    assert_eq!(colours.len(), 4, "{colours:?}");
    for (n, (a, ca)) in colours.iter().enumerate() {
        for (b, cb) in &colours[n + 1..] {
            assert!(apart(*ca, *cb), "{a} and {b} are drawn alike in one mix");
        }
    }
    let bars: Vec<scene_marks::Color> = l.visible[0].marks.iter().filter_map(|m| if let Mark::Bar { colour, .. } = m { Some(*colour) } else { None }).collect();
    assert!(colours.iter().all(|(_, c)| bars.contains(c)), "each part's segment is drawn in its legend colour: {bars:?}");
    let tip = crate::tooltip(&mix, &l, &BarTarget::Row(RowKey::from("GER"))).unwrap();
    let leading = crate::tooltip(&mix, &l, &BarTarget::Part(RowKey::from("GER"), Arc::from("part:cas"))).unwrap();
    assert_eq!(tip, leading, "the country and its largest share open the same hover");
    assert_eq!(tip.art, Some(flag_of("GER")));
    let lit: Vec<_> = tip.rows.iter().filter(|r| r.strong).map(|r| r.label.as_str()).collect();
    assert_eq!(lit, ["Close Air Support"]);
    assert!(tip.rows.iter().all(|r| r.tone == widget_core::Tone::Default), "a lit part is lit by weight, never painted good: {:?}", tip.rows);
    for (label, colour) in &colours {
        let row = tip.rows.iter().find(|r| r.label == *label).expect("the hover names each part");
        assert_eq!(row.swatch.map(|p| p.resolve(cx.tokens)), Some(*colour), "{label}'s hover swatch is its legend colour");
    }

    let mut b = BarsBuilder::race(10, "Factories", Format::Integer);
    for (k, slot, v) in [("arms", 0, 30), ("dock", 0, 20), ("civ", 2, 10), ("synth", 8, 5)] {
        b.row(k, who(k, slot), known(v));
    }
    let race = b.build().unwrap();
    let l = layout_of(&kit, &race, None, 640.0, 300.0);
    let rows: Vec<scene_marks::Color> = l.visible.iter().filter_map(|p| p.marks.iter().find_map(|m| if let Mark::Bar { colour, .. } = m { Some(*colour) } else { None })).collect();
    assert_eq!(rows.len(), 4);
    for (n, a) in rows.iter().enumerate() {
        assert!(rows[n + 1..].iter().all(|b| apart(*a, *b)), "two rows of one race are drawn alike: {rows:?}");
    }
}

#[test]
fn an_opponent_flag_whose_name_has_no_room_carries_its_tag_when_its_picture_fails() {
    let kit = Kit::new();
    let tagged = |name: &str, w: f32| {
        let mut b = BarsBuilder::opponents(1, "Kills", Format::Integer);
        b.pair_row("r", Some((who("Ours", 1), known(4))), Some(("O", who(name, 2).art(Art::missing("SOV", widget_core::flag::NOT_RECORDED)), known(6))));
        let m = b.build().unwrap();
        let d = draw(&kit, &m, None, &BarsState::default(), canvas(&kit, w, 200.0));
        let p = d.layout.placed(&RowKey::from("r")).unwrap();
        let plain = |mk: &&Mark| matches!(mk, Mark::Band { .. } | Mark::Focus { .. } | Mark::Rule { .. } | Mark::Art { .. } | Mark::Text { axis: None, .. });
        let at = p.marks[p.head..].iter().position(|mk| matches!(mk, Mark::Art { .. })).expect("the opponent's flag is drawn");
        let n = p.head + p.marks[p.head..p.head + at].iter().filter(plain).count() + 1;
        let named = p.marks[p.head..].iter().any(|mk| matches!(mk, Mark::Text { text, .. } if glyph_string(text) == name));
        (named, d.scene.painted_bounds(scene_marks::Key::of(("bars", "r", "art", u32::try_from(n).unwrap())).child("tag")).is_some())
    };
    assert_eq!(tagged("Rival", 640.0), (true, false), "an opponent named beside its flag keeps the plain hatch");
    assert_eq!(tagged("Unpronounceablerepublicofthenorthernmarches", 320.0), (false, true), "an opponent whose name has no room leaves its flag alone, so the failed picture carries the tag");
}

#[test]
fn a_signed_race_never_runs_its_bars_into_its_figures() {
    let kit = Kit::new();
    let signed = Format::Number(NumberFormat::new(2).signed().percent(widget_core::format::Percent::Points));
    let mut b = BarsBuilder::net(1, "Contribution To World Tension", signed, ("In", "Out"), Format::Integer);
    for (k, n, v) in [("GER", "German Reich", 14_153), ("ITA", "Greater Italy", 2_844), ("SOV", "Soviet Union", -1_869)] {
        b.row(k, who(n, 0), Value::known(Fixed::new(v, 2).unwrap()));
    }
    let m = b.build().unwrap();
    for w in [420.0, 300.0, 267.0, 240.0] {
        let g = layout_of(&kit, &m, None, w, 200.0).geo;
        assert!(g.plot_right <= g.readout_x - g.gap + 0.5, "at {w} px the bars reach {} into the figures starting at {}", g.plot_right, g.readout_x);
    }
}

#[test]
fn a_race_of_pairs_shows_both_flags_so_flags_alone_still_say_who_and_whom() {
    let kit = Kit::new();
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let mut b = BarsBuilder::race(1, "Operatives", Format::Integer);
    for (i, (spy, target, name)) in [("ENG", "ITA", "United Kingdom \u{2192} Italy"), ("PHI", "GER", "Commonwealth of the Philippines \u{2192} German Reich")].into_iter().enumerate() {
        b.row(&format!("{spy}>{target}"), Who::named(name, Paint::Series(i as u8)).art(flag(spy)), known(4 - i as i64)).pair_art(flag(target));
    }
    let m = b.build().unwrap();
    for w in [1400.0, 420.0] {
        let l = layout_of(&kit, &m, None, w, 200.0);
        for p in &l.visible {
            let flags: Vec<Rect> = p.marks.iter().filter_map(|mk| if let Mark::Art { rect, .. } = mk { Some(*rect) } else { None }).collect();
            assert_eq!(flags.len(), 2, "at {w} px a pair row draws the spy's flag and its target's: {flags:?}");
            assert!(flags[0].x1 <= flags[1].x0, "side by side, spy first");
            assert!(p.marks.iter().any(|mk| matches!(mk, Mark::Text { text, origin, .. } if glyph_string(text) == "\u{203a}" && origin.from.x >= flags[0].x1 && origin.from.x < flags[1].x0)), "with the arrow between them, as a cipher row draws its pair");
            assert!(l.geo.name_x >= flags[1].x1, "and a name, when shown, starts after both");
        }
    }
    let narrow = layout_of(&kit, &m, None, 420.0, 200.0);
    let said: Vec<String> = ["ENG>ITA", "PHI>GER"].iter().map(|k| texts(&narrow, k).into_iter().filter(|t| t.chars().any(char::is_alphabetic)).collect::<Vec<_>>().join(" ")).collect();
    assert!(said.iter().all(|t| t.is_empty() || t.ends_with('\u{2026}') || ["United Kingdom \u{2192} Italy", "Commonwealth of the Philippines \u{2192} German Reich"].contains(&t.as_str())), "a narrow race of long pair names shows each whole, cut after a word that tells it apart, or the two flags alone: {said:?}");
    let tip = crate::tooltip(&m, &narrow, &BarTarget::Row(RowKey::from("ENG>ITA"))).unwrap();
    assert_eq!((tip.art, tip.pair_art), (Some(flag("ENG")), Some(flag("ITA"))));
}

#[test]
fn country_names_beside_flags_keep_a_unique_prefix_or_stand_alone_and_flags_alone_give_their_room_to_the_bars() {
    let kit = Kit::new();
    let flag = |tag: &str| Art::new(format!("{}{tag}", widget_core::art::FLAG_PREFIX), tag);
    let long = "Grand Duchy of the Western Marches and the Northern Coastal Isles";
    let model = |names: &[(&str, &str)]| {
        let mut b = BarsBuilder::butterfly(1, "Industry Received", "Industry Sent", Format::Integer);
        b.name_header("Country").ratio(RatioTone::Neutral, 2);
        for (i, (tag, name)) in names.iter().enumerate() {
            b.sides_row(tag, Who::named(name, Paint::Series(i as u8)).art(flag(tag)), known(100 * (i as i64 + 1)), known(50));
        }
        b.build().unwrap()
    };
    let middling = model(&[("VES", "Vessin"), ("KOR", "Korrland of the Upper Valleys")]);
    let with_long = model(&[("VES", "Vessin"), ("KOR", "Korrland of the Upper Valleys"), ("GDW", long)]);
    let said = |l: &BarsLayout, k: &str| texts(l, k).into_iter().filter(|t| t.chars().any(char::is_alphabetic) && *t != "Country").collect::<Vec<_>>().join(" ");
    let wide = layout_of(&kit, &middling, None, 760.0, 260.0);
    assert_eq!((said(&wide, "VES"), said(&wide, "KOR")), ("Vessin".to_owned(), "Korrland of the Upper Valleys".to_owned()), "names that fit whole beside a roomy plot are shown whole");
    for (m, keys) in [(&middling, &["VES", "KOR"][..]), (&with_long, &["VES", "KOR", "GDW"][..])] {
        for w in [900.0, 760.0, 560.0, 420.0, 330.0, 260.0] {
            let l = layout_of(&kit, m, None, w, 260.0);
            let shown: Vec<String> = keys.iter().map(|k| said(&l, k)).collect();
            for (k, t) in keys.iter().zip(&shown) {
                let whole = [("VES", "Vessin"), ("KOR", "Korrland of the Upper Valleys"), ("GDW", long)].into_iter().find(|(tag, _)| tag == k).map_or("", |(_, name)| name);
                if let Some(kept) = t.strip_suffix('\u{2026}') {
                    assert!(!kept.is_empty() && whole.strip_prefix(kept).is_some_and(|rest| rest.starts_with(' ')), "at {w} px a name beside a flag is cut only after a whole word: {t:?}");
                }
            }
            assert!(shown.iter().all(String::is_empty) || shown.iter().all(|t| !t.is_empty()), "at {w} px the names show together or not at all: {shown:?}");
            if shown.iter().all(String::is_empty) {
                assert!(l.geo.name_w <= 0.5, "at {w} px flags alone keep no empty name column, heading included: {}", l.geo.name_w);
            }
        }
    }
    let crowded = layout_of(&kit, &with_long, None, 760.0, 260.0);
    assert_eq!(said(&crowded, "VES"), "Vessin", "a name that fits stays whole beside one that does not");
    assert!(said(&crowded, "GDW").starts_with("Grand") && said(&crowded, "GDW").ends_with('\u{2026}'), "a name too long to fit whole keeps the words that tell it apart rather than sending the column to flags: {}", said(&crowded, "GDW"));
    assert!(crowded.geo.plot_right - crowded.geo.plot_left >= kit.styles.frame.named_plot_least, "and the bars keep their least beside the names");
    let tight = layout_of(&kit, &with_long, None, 260.0, 260.0);
    if said(&tight, "VES").is_empty() {
        assert!(tight.geo.name_w <= 0.5, "flags alone give their room to the bars");
    }
    let unnamed = Bars::layout(&middling, None, &BarsState::default(), canvas(&kit, 700.0, 260.0), &kit.cx().naming(false));
    assert!(said(&unnamed, "VES").is_empty() && said(&unnamed, "KOR").is_empty(), "with country names off the flags stand alone however wide the widget");

    struct Proportional;
    impl scene_marks::TextMeasure for Proportional {
        fn shape(&self, text: &str, style: &scene_style::TypeStyle, limit: Option<f32>) -> scene_marks::ShapedText {
            MonoMeasure { em: if text.starts_with("Illi") { 0.25 } else { 0.55 } }.shape(text, style, limit)
        }
    }
    let mut race = BarsBuilder::race(1, "Aircraft", Format::Integer);
    for i in 0..kit.styles.bars.name_sample_count {
        let tag = format!("X{i:02}");
        race.row(&tag, who("Illilillilillilill", 1).art(flag(&tag)), known(1));
    }
    race.row("WWW", who("Western Marches", 2).art(flag("WWW")), known(1));
    let race = race.build().unwrap();
    let cx = Ctx::new(&kit.tokens, &kit.styles, &Proportional, 0);
    let l = Bars::layout(&race, None, &BarsState::default(), canvas(&kit, 600.0, 260.0), &cx);
    assert_eq!(said(&l, "X00"), "Illilillilillilill", "a shorter but wider name outside the sample cannot leave a blank column");

    let parts = [PartSpec::new("air", "Air Combat", Paint::Series(0))];
    let mut stacked = BarsBuilder::stacked(1, "Losses", Format::Integer, &parts);
    stacked.share_row("VES", who(long, 1).art(flag("VES")), known(10), [(Arc::from("air"), known(10))]);
    let stacked = stacked.build().unwrap();
    let l = Bars::layout(&stacked, None, &BarsState::default(), canvas(&kit, 300.0, 220.0), &kit.cx().naming(false));
    assert!(said(&l, "VES").is_empty());
    assert_eq!(l.geo.plot_left, l.geo.media_x + kit.styles.bars.flag_w + kit.styles.bars.flag_gap, "the stacked bar follows its flag when the country name is hidden");
}
