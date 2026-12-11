use std::sync::Arc;
use dataset::chart_read::Source;
use dataset::level::{self, LEVELS};
use dataset::{Cadence, Descriptor, Shape};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::{Quality, Span};
use views::{Family, Options, Program, Read as Reads, Stepping, View};
use widget_core::model::Valid;
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Format};
use widget_time_chart::TimeChartModel;
use dashboard_engine::cadence::Clock;
use dashboard_engine::core::{Content, Found};
use dashboard_engine::page::{Page, Placement};

pub(crate) static SCORES: Descriptor = Descriptor {
    name: "test.scores",
    version: 1,
    title: "Synthetic scores",
    shape: Shape::Series,
    key: "country",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The synthetic recording holds no score for this country at this hour.",
};

pub(crate) static PAIRS: Descriptor = Descriptor {
    name: "test.pairs",
    version: 1,
    title: "Synthetic pairs",
    shape: Shape::History,
    key: "pair",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The synthetic recording holds no pair at this hour.",
};

pub(crate) const ABSENT: &str = "The synthetic recording holds no row for this country at this hour.";
pub(crate) struct Memory {
    pub chunks: Vec<Span>,
    pub hours: Vec<Vec<(i32, Vec<u8>)>>,
    pub levels: Vec<[Vec<(i32, Vec<u8>)>; LEVELS.len()]>,
}

impl Memory {
    pub(crate) fn of(branch: Span, hours: &[(i32, Vec<u8>)]) -> Self {
        let chunks = dataset::chunks(branch);
        let per: Vec<Vec<(i32, Vec<u8>)>> = chunks.iter().map(|c| hours.iter().filter(|(h, _)| c.contains(*h)).cloned().collect()).collect();
        let levels = chunks.iter().zip(&per).map(|(c, h)| level::build(*c, h).unwrap()).collect();
        Memory { chunks, hours: per, levels }
    }
}

fn serve(entries: &[(i32, Vec<u8>)], from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> i32 {
    let mut shows = from - 1;
    for (at, bytes) in entries.iter().filter(|(at, _)| (from..=through).contains(at)) {
        each(*at, bytes);
        shows = *at;
    }
    shows
}

impl Source for Memory {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        Ok(serve(&self.hours[chunk], from, through, each))
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        Ok(serve(&self.levels[chunk][level], from, through, each))
    }
}

pub(crate) const LOOK: views::series::Look = views::series::Look { measure: "Score", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };
pub(crate) fn chart(_: &Options, slice: &views::Slice, _: &views::Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, views::Blocked> {
    views::series::chart(&LOOK, &views::series::Lines::default(), slice, hour)
}

pub(crate) fn chart_step(_: &Options, slice: &views::Slice, _: &views::Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, views::Gain)], hour: i32) -> Result<(), views::Blocked> {
    views::series::step(&LOOK, &views::series::Lines::default(), slice, model, gains, hour)
}

pub(crate) static CHART: View = View {
    kind: "test",
    view: "scores",
    title: "Synthetic scores",
    group: "Test",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Reads { dataset: &SCORES, params: &[] }],
    options: &[],
    program: Program::TimeChart(Stepping { project: chart, step: chart_step, trailing: |_| None }),
    choose: None,
};

pub(crate) struct Kit {
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub text: MonoMeasure,
}

impl Kit {
    pub(crate) fn new() -> Self {
        Self { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    pub(crate) fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

const YEAR: i32 = 8_760;

fn page(views: &[(&'static View, Rect)], branch: Span) -> Page {
    Page::new(views.iter().enumerate().map(|(i, (view, rect))| Placement { key: u64::try_from(i).unwrap(), view, options: view.options(Vec::new()).unwrap(), rect: *rect }).collect(), branch).unwrap()
}

fn army_state(hour: i32) -> Arc<dataset::State> {
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Fixed, Reason, TextValue, Value};
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("manpower", "Fielded manpower")]);
    for (i, tag) in ["AAA", "BBB"].into_iter().enumerate() {
        let name = TextValue::from_option(Some(tag), Reason::new("no name").unwrap());
        table.push(RowKey::from(tag), vec![Cell::Text(name), Cell::Paint(Paint::Series(u8::try_from(i).unwrap())), Cell::Empty, Cell::Value(Value::known(Fixed::from(i64::from(hour % 50) + 10 * i64::try_from(i).unwrap()))), Cell::Value(Value::known(Fixed::from(i64::from(hour % 50) + 10 * i64::try_from(i).unwrap())))]).unwrap();
    }
    Arc::new(dataset::State::new(table))
}

fn battalions(state: &dataset::State) -> Vec<(String, widget_core::Value)> {
    let t = &state.table;
    let Some(column) = t.column("battalions") else { return Vec::new() };
    (0..t.len()).map(|i| (t.rows()[i].key.as_str().to_owned(), t.cell(i, column).value().cloned().unwrap())).collect()
}

fn meter(_: &Options, state: &dataset::State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_card::meter::MeterModel>, views::Blocked> {
    let mut b = widget_card::meter::MeterBuilder::new(hour, "Battalions", Format::Integer);
    for (key, value) in battalions(state) {
        b.meter(&key, widget_card::meter::Who::named(&key), value, widget_core::Value::known(widget_core::Fixed::from(100)));
    }
    b.build().map_err(|e| e.to_string()).map_err(views::not_recorded)
}

const ARMY_READS: &[Reads] = &[Reads { dataset: &dataset::catalogue::ARMY, params: &[] }];

fn per_hour(view: &'static str, family: Family, program: Program) -> View {
    View { kind: "test", view, title: "Synthetic army", group: "Test", label: view, family, reads: ARMY_READS, options: &[], program, choose: None }
}

fn needs_holders(options: &Options, state: &dataset::State, population: &dataset::rows::Population, beside: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_card::meter::MeterModel>, views::Blocked> {
    match beside.of(&dataset::holders::HOLDERS) {
        Some(views::Side::Without(why)) => Err(views::not_recorded(why)),
        _ => meter(options, state, population, beside, hour),
    }
}

const SIDED_READS: &[Reads] = &[Reads { dataset: &dataset::catalogue::ARMY, params: &[] }, views::series::HOLDERS];

static SIDED: std::sync::LazyLock<View> = std::sync::LazyLock::new(|| View { reads: SIDED_READS, ..per_hour("sided", Family::Meter, Program::Meter(needs_holders)) });

#[test]
fn a_read_beside_the_first_that_the_recording_cannot_give_shows_its_plain_refusal_never_data_missing() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let mut page = page(&[(&*SIDED, Rect::new(0.0, 0.0, 520.0, 300.0))], Span::new(0, 5_000).unwrap());
    let clock = Clock { position: 700.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let refused = "world.holders is not in this recording format: the recording holds no form named world.holders";
    for _ in 0..4 {
        for request in page.requests(&clock) {
            let found = if page.engine().instance(request.source).name() == dataset::holders::HOLDERS.name {
                Found::NotShown(refused.to_owned())
            } else {
                Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(army_state(request.hour)) }
            };
            page.deliver(dashboard_engine::core::Delivery { request, found });
        }
        page.update(&kit.cx(), &clock, 0.0, Fades::NONE, |_, _| {});
    }
    assert_eq!(page.hosted(0).body(), &Body::NotShown { detail: refused.to_owned() }, "the side's refusal by name is the widget's own, said plainly with its key kept for Details");
}

#[test]
fn the_shift_a_window_is_read_at_is_the_pixels_need_or_the_stored_level_one_step_coarser() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::store::shift_for;
    assert_eq!(shift_for(i64::from(10 * YEAR), 512), 8, "ten years at 512 px: the 256-hour level, one record a bucket");
    assert_eq!(shift_for(i64::from(10 * YEAR), 1_024), 8, "ten years at 1,024 px need 128-hour buckets: the 256-hour level is read instead of eight 16-hour records a bucket");
    assert_eq!(shift_for(i64::from(10 * YEAR), 2_048), 6, "at 2,048 px, 64-hour buckets fold four 16-hour records");
    assert_eq!(shift_for(i64::from(YEAR), 1_024), 4, "a year at 1,024 px needs 8-hour buckets: the 16-hour level is read instead of the hours");
    assert_eq!(shift_for(720, 1_024), 0);
    assert_eq!(shift_for(720, 0), 0, "a history has no shift");
}

static RIVALS: Descriptor = Descriptor { name: "test.rivals", title: "Synthetic rival scores", ..SCORES };

static BOTH: View = View {
    kind: "test",
    view: "both",
    title: "Synthetic scores and pairs",
    group: "Test",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Reads { dataset: &SCORES, params: &[] }, Reads { dataset: &RIVALS, params: &[] }],
    options: &[],
    program: Program::TimeChart(Stepping { project: chart, step: chart_step, trailing: |_| None }),
    choose: None,
};

static MARKED_BY_PAIRS: View = View { view: "marked", reads: &[Reads { dataset: &SCORES, params: &[] }, Reads { dataset: &PAIRS, params: &[] }], ..BOTH };

#[test]
fn a_view_with_two_declared_reads_cannot_silently_run_on_only_the_first() {
    crate::install();
    widget_frame::install();
    let branch = Span::new(0, 1_000).unwrap();
    let placed = Page::new(vec![Placement { key: 0, view: &BOTH, options: BOTH.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 300.0) }], branch);
    let refused = placed.err().expect("a view that reads two datasets is not hosted on the first");
    assert_eq!(refused, views::ViewError::Beside { view: "test/both".to_owned(), dataset: "test.rivals" });
    assert!(Page::new(vec![Placement { key: 0, view: &MARKED_BY_PAIRS, options: MARKED_BY_PAIRS.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 300.0) }], branch).is_ok(), "a history beside a chart is read as its markers, not dropped");
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let again = page.arrange(vec![Placement { key: 0, view: &BOTH, options: BOTH.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 300.0) }]);
    assert!(matches!(again, Err(views::ViewError::Beside { .. })), "nor arranged onto a page: {again:?}");
}
