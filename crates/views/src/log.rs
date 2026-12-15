use std::sync::Arc;

use widget_data::missing::Missing;
use dataset::Descriptor;
use dataset::log::Filter;
use dataset::log_read::Page;
use dataset::log_sift::{Order, Search, Sift};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_data::{TextValue, Value};
use widget_models::table::{TableBuilder, TableModel};

use crate::options::Held;
use crate::window::{Base, Gain, Slice};
use crate::{Beside, OptionKind, OptionSpec, OptionValue, Options, Side, Unset};

pub const ROWS: u32 = 256;

pub fn offset_for(seen: u64) -> u32 {
    let step = u64::from(ROWS / 4).max(1);
    u32::try_from((seen / step).saturating_sub(1) * step).unwrap_or(u32::MAX)
}

const NOT_LOG: &str = "This table reads a log window, and its source answered another kind";
const WAITING: &str = "Waiting to find the chosen country's history";
const NO_HOLDERS: &str = "The chosen country's history is not known";
const PROMOTED_STEP: &str = "This log window gained a newly matching row on step and must be read again from the store";

pub type Project = fn(&Options, &Page, &Beside<'_>, i32) -> Result<Valid<TableModel>, crate::Blocked>;

pub type Sifting = fn(&Options, &Beside<'_>) -> Sift;

#[derive(Clone, Copy)]
pub struct LogProgram {
    pub project: Project,
    pub filter: fn(&Options) -> Option<Filter>,
    pub sift: Sifting,
}

pub const SEARCH: OptionSpec = OptionSpec { name: "search", label: "Search", kind: OptionKind::Text { max: 120 } };
pub const ORDER: &str = "sort";
pub const DATE: &str = "date";
pub const REVERSED: OptionSpec = OptionSpec { name: "reversed", label: "Reverse Order", kind: OptionKind::Toggle { default: false } };

pub fn searched(options: &Options, _: &Beside<'_>) -> Sift {
    Sift { search: Search::new(options.text(SEARCH.name)), ..Sift::default() }
}

#[derive(Clone, Copy, Debug)]
pub struct Sort {
    pub choice: &'static str,
    pub shown: &'static str,
    pub stored: usize,
    pub descending: bool,
    pub countries: bool,
}

fn sort_of<'a>(sorts: &'a [Sort], options: &Options) -> Option<&'a Sort> {
    let chosen = options.choice(ORDER);
    sorts.iter().find(|sort| sort.choice == chosen)
}

pub fn ordered(sorts: &[Sort], options: &Options, beside: &Beside<'_>) -> Option<Order> {
    let sort = sort_of(sorts, options)?;
    let reversed = options.toggle(REVERSED.name);
    if sort.choice == DATE && !reversed {
        return None;
    }
    let order = Order::new(u8::try_from(sort.stored).ok()?, sort.descending != reversed);
    Some(if sort.countries { order.ranked(crate::labels::Labels::of(beside).name_ranks()) } else { order })
}

pub fn stored(t: &mut TableBuilder, sorts: &[Sort], options: &Options) {
    let reversed = options.toggle(REVERSED.name);
    let sort = sort_of(sorts, options);
    let direction = |descending: bool| if descending != reversed { Direction::Descending } else { Direction::Ascending };
    let columns = sorts.iter().map(|sort| (Arc::from(sort.shown), Arc::from(sort.choice))).collect();
    let stored = widget_models::table::Stored { option: Arc::from(ORDER), reverse: Arc::from(REVERSED.name), reversed, columns };
    t.stored(stored, sort.map(|sort| (sort.shown, direction(sort.descending))));
    t.by_date(sort.is_none_or(|sort| sort.choice == DATE));
}

pub fn sifted(program: &LogProgram, options: &Options, beside: &Beside<'_>) -> Sift {
    (program.sift)(options, beside)
}

fn logged(gains: &[(i32, Gain)]) -> impl Iterator<Item = (i32, &[dataset::log::Entry])> {
    gains.iter().filter_map(|(_, gain)| match gain {
        Gain::Log { hour, entries } => Some((*hour, entries.as_slice())),
        Gain::Series(_) | Gain::History { .. } => None,
    })
}

pub fn page(slice: &Slice, hour: i32) -> Result<Page, String> {
    let Base::Log(base) = &slice.window.base else { return Err(NOT_LOG.to_owned()) };
    let through = hour.min(slice.through);
    slice.window.gains(None, through, |gains| base.stepped(logged(gains), through)).ok_or_else(|| PROMOTED_STEP.to_owned())
}

pub fn step(page: &Page, gains: &[(i32, Gain)], through: i32) -> Result<Page, String> {
    page.stepped(logged(gains), through).ok_or_else(|| PROMOTED_STEP.to_owned())
}

pub fn still(page: &Page, gains: &[(i32, Gain)], through: i32) -> bool {
    page.still(logged(gains), through)
}

pub fn gaps(t: &mut TableBuilder, page: &Page) {
    for gap in &page.gaps {
        t.gap(gap.first, gap.last, gap.darkness(), dataset::rows::reason(gap.dark.reason()));
    }
}

pub fn stamped(project: Project, options: &Options, page: &Page, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    let stamped = project(options, page, beside, crate::stamp::UNSTAMPED).ok().and_then(|mut model| crate::stamp::stamp(&mut model, hour).is_ok().then_some(model));
    stamped.map_or_else(|| project(options, page, beside, hour), Ok)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    Ready(Options, Option<Filter>),
    Waiting,
    Refused(Missing),
}

fn started(specs: &[OptionSpec], options: &Options, beside: &Beside<'_>) -> Option<Options> {
    let mut started = options.clone();
    for spec in specs.iter().filter(|spec| matches!(spec.kind, OptionKind::Row(_)) && options.row(spec.name).is_none()) {
        let Some(choices) = spec.kind.choices().filter(|choices| choices.unset.follows()) else { continue };
        if matches!(choices.unset, Unset::Lead(_) | Unset::Follow(_)) && options.country(crate::common::COUNTRY.name).is_none() {
            continue;
        }
        beside.of(choices.dataset)?;
        if let Some(key) = crate::choices::start(spec, &started, beside) {
            started = started.started(spec.name, &key);
        }
    }
    Some(started)
}

pub fn chosen(program: &LogProgram, specs: &[OptionSpec], options: &Options, beside: &Beside<'_>) -> Chosen {
    let Some(options) = started(specs, options, beside) else { return Chosen::Waiting };
    let options = &options;
    let mut tags = options.plain_tags().peekable();
    if tags.peek().is_none() {
        return Chosen::Ready(options.clone(), (program.filter)(options));
    }
    let state = match beside.of(&dataset::holders::HOLDERS) {
        None => return Chosen::Waiting,
        Some(Side::Without(why)) => return Chosen::Refused(why.clone()),
        Some(Side::Read(state)) => state,
    };
    if let Some(why) = &state.missing {
        return Chosen::Refused(why.clone());
    }
    let table = &state.table;
    let (Some(tag_col), Some(slot_col)) = (table.column(dataset::TAG.key), table.column(dataset::holders::SLOT.key)) else {
        return Chosen::Refused(Missing::whole(NO_HOLDERS));
    };
    let mut held: Held = tags.map(|tag| (Arc::clone(tag), Vec::new())).collect();
    for row in 0..table.rows().len() {
        let Some(tag) = table.cell(row, tag_col).text().and_then(TextValue::text) else { continue };
        let Some(slots) = held.get_mut(tag.as_str()) else { continue };
        if let Some(slot) = table.cell(row, slot_col).value().and_then(Value::measured).and_then(|v| i64::try_from(v.trunc()).ok()).and_then(|v| u64::try_from(v).ok()) {
            slots.push(slot);
        }
    }
    for slots in held.values_mut() {
        slots.sort_unstable();
        slots.dedup();
    }
    let options = options.holding(Arc::new(held));
    let filter = (program.filter)(&options);
    Chosen::Ready(options, filter)
}

pub fn ready(program: &LogProgram, specs: &[OptionSpec], options: &Options, slice: &Slice, answered: &Beside<'_>) -> bool {
    let Base::Log(base) = &slice.window.base else { return true };
    match chosen(program, specs, options, answered) {
        Chosen::Ready(_, filter) => base.ask.filter == filter && base.ask.sift == sifted(program, options, answered),
        Chosen::Waiting => false,
        Chosen::Refused(_) => true,
    }
}

pub fn asked(program: &LogProgram, specs: &[OptionSpec], options: &Options, beside: &Beside<'_>) -> Option<Filter> {
    match chosen(program, specs, options, beside) {
        Chosen::Ready(_, filter) => filter,
        Chosen::Waiting | Chosen::Refused(_) => (program.filter)(&options.holding(Arc::default())),
    }
}

pub fn options_for(program: &LogProgram, specs: &[OptionSpec], options: &Options, beside: &Beside<'_>) -> Result<Options, Missing> {
    match chosen(program, specs, options, beside) {
        Chosen::Ready(options, _) => Ok(options),
        Chosen::Waiting => Err(Missing::whole(WAITING)),
        Chosen::Refused(why) => Err(why),
    }
}

pub fn project(program: &LogProgram, specs: &[OptionSpec], options: &Options, slice: &Slice, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, crate::Blocked> {
    let options = options_for(program, specs, options, beside).map_err(crate::not_recorded)?;
    let model = (program.project)(&options, &page(slice, hour).map_err(crate::not_recorded)?, beside, hour)?;
    matched(program, &options, beside, model)
}

pub const CLEAR_FILTER: &str = "Clear Filter";
pub const CLEAR_SEARCH: &str = "Clear Search";

fn clearing(program: &LogProgram, options: &Options) -> Option<(&'static str, Vec<Arc<str>>)> {
    let filtered = (program.filter)(options)?;
    options.filter_options().find_map(|(name, value)| {
        let tags: Vec<Arc<str>> = match value {
            OptionValue::Country(Some(tag)) => vec![Arc::clone(tag)],
            OptionValue::Countries(tags) if !tags.is_empty() => tags.clone(),
            _ => return None,
        };
        ((program.filter)(&options.cleared(name)).as_ref() != Some(&filtered)).then_some((name, tags))
    })
}

fn showing(tags: &[Arc<str>], beside: &Beside<'_>) -> Option<widget_data::body::Why> {
    match tags {
        [tag] => {
            let labels = crate::labels::Labels::of(beside);
            let [slot] = labels.slots(tag)[..] else { return None };
            labels.who(slot).0.text().map(|name| widget_data::body::Why::sentence(&format!("Showing {} only", name.as_str())))
        }
        many => Some(widget_data::body::Why::sentence(&format!("Showing {} chosen countries only", many.len()))),
    }
}

pub fn matched(program: &LogProgram, options: &Options, beside: &Beside<'_>, model: Valid<TableModel>) -> Result<Valid<TableModel>, crate::Blocked> {
    use widget_data::body::{Action, Ask, Blocked, Pick};
    if !model.is_empty() || !model.spec().gaps.is_empty() {
        return Ok(model);
    }
    let Some(empty) = model.spec().empty.clone() else { return Ok(model) };
    let sift = sifted(program, options, beside);
    if sift.search.is_some() {
        return Err(Blocked::NoMatch(Ask::titled(&empty.message).offering(Action::Pick(Pick::every(SEARCH.name, CLEAR_SEARCH)))));
    }
    if !sift.keep.is_empty() {
        return Ok(model);
    }
    match clearing(program, options) {
        Some((option, tags)) => {
            let ask = Ask::titled(&empty.message).offering(Action::Pick(Pick::every(option, CLEAR_FILTER)));
            Err(Blocked::NoMatch(match empty.why.or_else(|| showing(&tags, beside)) {
                Some(why) => ask.because(why),
                None => ask,
            }))
        }
        None => match empty.unfiltered.clone() {
            Some(message) => {
                let mut unfiltered = model.into_model();
                unfiltered.spec.0.empty = Some(widget_models::table::Empty { message, unfiltered: None, ..empty });
                Valid::new(unfiltered).map_err(crate::not_built)
            }
            None => Ok(model),
        },
    }
}

pub fn column(descriptor: &Descriptor, key: &str) -> Option<u8> {
    descriptor.columns.iter().position(|c| c.key == key && c.indexed).and_then(|at| u8::try_from(at).ok())
}

fn slots(options: &Options, chosen: &str) -> Vec<u64> {
    match chosen.rsplit_once('#') {
        Some((_, slot)) => slot.parse().ok().into_iter().collect(),
        None => options.held(chosen).to_vec(),
    }
}

pub fn country(descriptor: &Descriptor, key: &str, options: &Options, option: &str) -> Option<Filter> {
    let column = column(descriptor, key)?;
    Some(Filter::new(column, slots(options, options.country(option)?)))
}

pub fn narrowed(page: &Page) -> bool {
    page.ask.sift.search.is_some() || !page.ask.sift.keep.is_empty()
}

pub fn none(options: &Options, option: &str, beside: &Beside<'_>, page: &Page, of: impl Fn(&str) -> String, all: &str) -> Option<String> {
    if !page.gaps.is_empty() || narrowed(page) {
        return None;
    }
    match options.country(option) {
        Some(tag) => crate::series::Labels::of(beside).tag_name(tag).map(|name| of(&name)),
        None => Some(all.to_owned()),
    }
}

pub fn none_among(options: &Options, option: &str, beside: &Beside<'_>, page: &Page, of: impl Fn(&str) -> String, all: &str) -> Option<String> {
    if !page.gaps.is_empty() || narrowed(page) {
        return None;
    }
    match options.countries(option) {
        [] => Some(all.to_owned()),
        tags => crate::series::Labels::of(beside).names_of(tags).map(|names| of(&names)),
    }
}

pub fn countries(descriptor: &Descriptor, key: &str, options: &Options, option: &str) -> Option<Filter> {
    let column = column(descriptor, key)?;
    let chosen = options.countries(option);
    if chosen.is_empty() {
        return None;
    }
    Some(Filter::new(column, chosen.iter().flat_map(|tag| slots(options, tag))))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape};
    use dataset::log::Filter;

    use super::{Chosen, LogProgram, asked, chosen, countries, country};
    use crate::common::{COUNTRIES, COUNTRY};
    use crate::{Beside, OptionValue, Options, Side};

    static LOG: Descriptor = Descriptor {
        name: "test.log",
        version: 1,
        title: "Test log",
        shape: Shape::Log,
        key: "row",
        columns: &[ColumnSpec::new("what", CellKind::Value, "What"), ColumnSpec::new("country", CellKind::Value, "Country").indexed()],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "",
    };

    #[test]
    fn countries_builds_a_canonical_multi_value_filter_and_empty_is_unfiltered() {
        let schema = &[COUNTRIES];
        let empty = Options::defaults(schema);
        assert_eq!(countries(&LOG, "country", &empty, COUNTRIES.name), None);

        let several = Options::of(schema, [(COUNTRIES.name.to_owned(), OptionValue::Countries(vec![Arc::from("MNN#4"), Arc::from("KRR#1"), Arc::from("MNN#4")]))]).unwrap();
        assert_eq!(countries(&LOG, "country", &several, COUNTRIES.name), Some(Filter::new(1, [1, 4])));
        assert_eq!(countries(&LOG, "what", &several, COUNTRIES.name), None);

        let single = Options::of(&[COUNTRY], [(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from("KRR#2"))))]).unwrap();
        assert_eq!(country(&LOG, "country", &single, COUNTRY.name), Some(Filter::one(1, 2)));
    }

    fn unprojected(_: &Options, _: &dataset::log_read::Page, _: &Beside<'_>, _: i32) -> Result<widget_data::model::Valid<widget_models::table::TableModel>, crate::Blocked> {
        Err(crate::not_recorded("these tests ask only for the filter".to_owned()))
    }

    const ONE: LogProgram = LogProgram { project: unprojected, filter: |o| country(&LOG, "country", o, COUNTRY.name), sift: super::searched };
    const SEVERAL: LogProgram = LogProgram { project: unprojected, filter: |o| countries(&LOG, "country", o, COUNTRIES.name), sift: super::searched };
    const READS: &[crate::Read] = &[crate::series::HOLDERS];

    fn chooser(tag: &str) -> Options {
        Options::of(&[COUNTRY], [(COUNTRY.name.to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap()
    }

    #[test]
    fn a_log_asked_for_a_plain_tag_from_the_chooser_finds_the_country_under_every_slot_it_held() {
        let holders = [Side::Read(crate::tests::holders_state(&[("KQA", 7, 0, Some(23), "Kaqa", 1), ("KQA", 3, 24, None, "Kaqa", 1), ("KQD", 5, 0, None, "Kade", 2)]))];
        let beside = Beside::new(READS, &holders);

        assert_eq!(asked(&ONE, &[], &chooser("KQA"), &beside), Some(Filter::new(1, [3, 7])), "the tag the chooser writes is the country across both of its slots");
        assert_eq!(asked(&ONE, &[], &chooser("KQD"), &beside), Some(Filter::one(1, 5)));
        assert_eq!(asked(&ONE, &[], &chooser("KQZ"), &beside), Some(Filter::new(1, [])), "a country that held no slot by the hour matches no row, never every row");
        assert_eq!(asked(&ONE, &[], &chooser("KQD#5"), &Beside::NONE), Some(Filter::one(1, 5)), "a slot named outright needs no holders");
        assert_eq!(asked(&ONE, &[], &Options::defaults(&[COUNTRY]), &beside), None, "no country chosen reads every row");

        let both = Options::of(&[COUNTRIES], [(COUNTRIES.name.to_owned(), OptionValue::Countries(vec![Arc::from("KQD"), Arc::from("KQA")]))]).unwrap();
        assert_eq!(asked(&SEVERAL, &[], &both, &beside), Some(Filter::new(1, [3, 5, 7])));

        assert_eq!(chosen(&ONE, &[], &chooser("KQA"), &Beside::NONE), Chosen::Waiting, "before the holders answer, the log waits");
        assert_eq!(asked(&ONE, &[], &chooser("KQA"), &Beside::NONE), Some(Filter::new(1, [])), "and reads no row while it waits");
        let refused = [Side::Without(widget_data::missing::Missing::whole("The holder history was not read"))];
        assert_eq!(chosen(&ONE, &[], &chooser("KQA"), &Beside::new(READS, &refused)), Chosen::Refused(widget_data::missing::Missing::whole("The holder history was not read")));
    }

    #[test]
    fn a_filter_that_matches_nothing_names_itself_and_offers_clear_filter_and_no_filter_never_says_matching() {
        use widget_data::body::{Action, Ask, Blocked, Pick};
        let empty = |why: Option<&str>| {
            let mut b = widget_models::table::TableBuilder::new(0);
            b.who("item", "Battle");
            b.empty_matching("No Matching Battles", "No Battles", why);
            b.build().unwrap()
        };
        let holders = [Side::Read(crate::tests::holders_state(&[("KQA", 7, 0, None, "Kaqa", 1)]))];
        let beside = Beside::new(READS, &holders);
        let filtered = super::options_for(&ONE, &[], &chooser("KQA"), &beside).unwrap();
        let clear = Action::Pick(Pick::every(COUNTRY.name, super::CLEAR_FILTER));
        assert_eq!(super::matched(&ONE, &filtered, &beside, empty(None)).unwrap_err(), Blocked::NoMatch(Ask::titled("No Matching Battles").because(widget_data::body::Why::sentence("Showing Kaqa only")).offering(clear.clone())), "the filter is named by the country's recorded name, with the way to clear it");
        assert_eq!(super::matched(&ONE, &filtered, &beside, empty(Some("Kaqa has fought no land battle"))).unwrap_err(), Blocked::NoMatch(Ask::titled("No Matching Battles").because("Kaqa has fought no land battle").offering(clear)), "a view's own reason line wins");
        let unfiltered = super::matched(&ONE, &Options::defaults(&[COUNTRY]), &beside, empty(None)).unwrap();
        assert_eq!(unfiltered.spec().empty.as_ref().map(|e| &*e.message), Some("No Battles"), "with no filter the log says what it lacks, never Matching");
        let following = filtered.following_header();
        assert_eq!((ONE.filter)(&following), Some(Filter::one(1, 7)), "following the selected country still reads only its battles");
        let own = super::matched(&ONE, &following, &beside, empty(Some("Kaqa has fought no land battle"))).unwrap();
        let state = own.spec().empty.as_ref().unwrap();
        assert_eq!((&*state.message, state.why.as_deref()), ("No Battles", Some("Kaqa has fought no land battle")), "the page's country is the default scope, with no local filter to clear");
    }
}
