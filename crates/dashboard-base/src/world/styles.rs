
use crate::products::{
    BranchParams, ContentOptions, LoadContext, Product,
    scoped_text::{Scope, ScopedText},
};
use dashboard_core::protocol::validate_tag;
use crate::{Source, catalogue::plain_text, content};
use dashboard_core::invalid;
use crate::world::country_flags::{CountryFlagChoice, FlagFolders};
use dashboard_query::{Query, read};
use content_reader_country_names::country_names::{CountryName, CountryNames};
use recording_identities::{self as identities, Built, NO_COLOUR, NOT_A_COUNTRY, Stretch, flag_chain, format_problem, resolve_look_name};
use content_reader_localisation::localisation::Localisation;
use replay_looks::Look;
use replay_recording::columnar_frames::Recording;
use replay_data::rows::TableId;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    io,
    sync::{Arc, atomic::AtomicBool},
};
#[cfg(any(test, feature = "export-types"))]
use ts_rs::TS;

const UNKNOWN: &str = "the country tables are not complete at this hour";

pub fn country_name(names: &CountryNames<'_>, slot: u32) -> Result<String, String> {
    names
        .name(slot)
        .and_then(|name| plain_text(&name).map_err(|reason| format!("its name holds {reason}")))
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CountryStyleParams {
    pub branch_id: String,
    pub hour: i32,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct CountryStyle {
    pub tag: String,
    #[doc = " The name the game showed; null when it could not be resolved."]
    pub name: Option<String>,
    #[doc = " The recorded map colour as sRGB bytes; null when not recorded this hour."]
    pub color: Option<[u8; 3]>,
    #[doc = " The inclusive `[first, last]` hour interval this style or absence is proven for."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub valid: Option<[i32; 2]>,
    #[doc = " True when the tag is proven not to exist as a country across `valid`."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub absent: Option<bool>,
    #[doc = " Why the style or part of it is missing at this hour."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub reason: Option<String>,
    #[doc = " The dated flag choice for this country across `valid`."]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub flag_choice: Option<CountryFlagChoice>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct CountryStyleReply {
    pub branch_id: String,
    pub hour: i32,
    pub styles: Vec<CountryStyle>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct CountryFactsReply {
    pub branch_id: String,
    #[doc = " The hours the runs answer, as `[first, last]` spans in order."]
    pub known: Vec<[i32; 2]>,
    #[doc = " Names, each once; a run holds its index."]
    pub names: Vec<String>,
    #[doc = " Why part of a style is missing, each once; a run holds its index."]
    pub reasons: Vec<String>,
    #[doc = " Flag choices, each once; a run holds its index."]
    pub flags: Vec<CountryFlagChoice>,
    pub countries: Vec<CountryFactRuns>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct CountryFactRuns {
    pub tag: String,
    #[doc = " `[hour, name, colour, reason, flag]` from `hour` until the next run: the name's index in"]
    #[doc = " `names`, the colour as `0xRRGGBB`, the reason's index in `reasons` and the flag choice's"]
    #[doc = " index in `flags`, each -1 when there is none. A tag that is not a country has a run with"]
    #[doc = " no name, colour or flag and its reason."]
    pub runs: Vec<[i32; 5]>,
}

crate::reply_warnings!(CountryStyleReply, CountryFactsReply);


pub fn style_with(
    tag: &str,
    look: &Look,
    localisation: Option<&Localisation>,
    expand: impl FnOnce(&str, &str, u32) -> Result<String, String>,
) -> (CountryStyle, Option<String>) {
    let (name, unnamed) = match localisation {
        None => (None, None),
        Some(localisation) => match resolve_look_name(look, localisation, expand) {
            Ok(name) => (Some(name), None),
            Err(reason) => (None, Some(reason)),
        },
    };
    let problem = format_problem(unnamed, look.colour);
    (
        CountryStyle {
            tag: tag.to_owned(),
            name,
            color: look.colour,
            valid: None,
            absent: None,
            reason: None,
            flag_choice: None,
        },
        problem,
    )
}

pub use recording_identities::RunLooks;

fn run_end(first_hour: i32, ordinals: u32) -> io::Result<i32> {
    i32::try_from(i64::from(first_hour) + i64::from(ordinals) - 1).map_err(|_| io::Error::other(format!("a run of {ordinals} hours from hour {first_hour} ends outside the hour range")))
}

pub fn run_looks(recording: &Recording, run: u32) -> io::Result<RunLooks> {
    let held = recording.run(run)?;
    let end = run_end(held.first_hour, held.ordinals)?;
    let (mut looks, mut raw_looks, mut tags) = (HashMap::new(), HashMap::new(), HashMap::new());
    let mut failed = None;
    let held = read::at(recording, run, &[read::Read::all(TableId::LookFacts), read::Read::all(TableId::TagNames)], end)?;
    let rows = held[0].view();
    for slot in rows.rows() {
        let (Some(key), Some(bytes)) = (rows.key(slot), read::text(&rows, 0, slot)) else { continue };
        match Look::decode(bytes) {
            Ok(look) => {
                looks.insert(key as u32, look);
                raw_looks.insert(key as u32, Box::from(bytes));
            }
            Err(error) => failed = Some(error),
        }
    }
    let rows = held[1].view();
    for slot in rows.rows() {
        let (Some(key), Some(bytes)) = (rows.key(slot), read::text(&rows, 0, slot)) else { continue };
        tags.insert(key as u32, Arc::from(String::from_utf8_lossy(bytes).as_ref()));
    }
    if let Some(error) = failed {
        return Err(error);
    }
    let lifetimes = dashboard_query::cost::lifetimes(recording, run, TableId::LookSpans)?;
    Ok(RunLooks::from_lifetimes(lifetimes.into_iter().map(|(key, first, last)| (key, first as i32, last as i32)), looks, raw_looks, tags, Vec::new()))
}


fn localisation_result(source: &Source, content: Option<&ContentOptions>, warnings: &mut Vec<String>) -> io::Result<Result<Arc<Localisation>, String>> {
    let localisation = content::name_localisation(source, content);
    match (&localisation, content) {
        (Err(reason), _) => warnings.push(reason.clone()),
        (Ok(_), Some(content)) => content::check_replay(source.replay_ref(), content.allow_unverified, warnings)?,
        (Ok(_), None) => {}
    }
    Ok(localisation)
}

pub fn localisation(source: &Source, content: Option<&ContentOptions>, warnings: &mut Vec<String>) -> io::Result<Option<Arc<Localisation>>> {
    Ok(localisation_result(source, content, warnings)?.ok())
}

#[derive(Default)]
struct CachedFlagFolders(Option<(Arc<content_reader_layers::ResolvedContent>, Arc<FlagFolders>)>);

fn flag_folders(source: &Source, content: Option<&ContentOptions>) -> io::Result<Result<Arc<FlagFolders>, String>> {
    let Some(content) = content else {
        return Ok(Err("flags cannot be chosen: Game content is not configured".to_owned()));
    };
    let resolved = match content::check_replay(source.replay_ref(), content.allow_unverified, &mut Vec::new()).and_then(|()| source.content(&content.options)) {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
        Err(error) => return Ok(Err(format!("flags cannot be chosen: {error}"))),
    };
    let state = source.state::<CachedFlagFolders>();
    if let Some((held_content, held_folders)) = state.lock().unwrap_or_else(|error| error.into_inner()).0.as_ref()
        && Arc::ptr_eq(held_content, &resolved)
    {
        return Ok(Ok(Arc::clone(held_folders)));
    }
    match FlagFolders::read(&resolved) {
        Ok(folders) => {
            let folders = Arc::new(folders);
            state.lock().unwrap_or_else(|error| error.into_inner()).0 = Some((resolved, Arc::clone(&folders)));
            Ok(Ok(folders))
        }
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Err(error),
        Err(error) => Ok(Err(format!("flags cannot be chosen: {error}"))),
    }
}

fn built(source: &Source, query: &Query<'_>, context: &LoadContext, localisation: Result<&Localisation, &str>, cancelled: &AtomicBool) -> io::Result<Built> {
    let stretches: Vec<Stretch> = query.timeline.stretches.iter().map(|stretch| Stretch { run: stretch.run, first: stretch.first, last: stretch.last }).collect();
    let mut evaluator: Option<ScopedText<'static>> = None;
    let mut expand = |run: u32, hour: i32, slot: u32, key: &str, text: &str| {
        let eval = evaluator.get_or_insert_with(|| crate::stamps::span("identities: scripted catalogue", || ScopedText::for_source(source, context.content.as_ref())));
        eval.expand_raw(run, hour, Scope::Country(slot), key, text)
    };
    crate::stamps::span("identities: looks and names", || identities::build(&stretches, &mut |run| cached_looks(source, run), localisation, Some(&mut expand), cancelled))
}

fn facts(source: &Source, query: &Query<'_>, branch_id: &str, context: &LoadContext, cancelled: &AtomicBool) -> io::Result<CountryFactsReply> {
    let mut warnings = Vec::new();
    let localisation = crate::stamps::span("identities: localisation", || localisation_result(source, context.content.as_ref(), &mut warnings))?;
    let folders = crate::stamps::span("identities: flag folders", || flag_folders(source, context.content.as_ref()))?.map_err(|reason| CountryFlagChoice {
        keys: [None, None, None],
        reasons: [Some(reason.clone()), Some(reason.clone()), Some(reason)],
        searched: Default::default(),
    });
    let built = built(source, query, context, localisation.as_deref().map_err(String::as_str), cancelled)?;
    if let Ok(folders) = &folders {
        folders.warm_all(&built.chains);
    }
    let mut flags: Vec<CountryFlagChoice> = Vec::new();
    let mut flag_numbers: HashMap<CountryFlagChoice, i32> = HashMap::new();
    let mut chosen: Vec<i32> = Vec::with_capacity(built.chains.len());
    for chain in &built.chains {
        dashboard_text::metadata::check_cancel(cancelled)?;
        let choice = match &folders {
            Ok(folders) => folders.choose(chain)?,
            Err(none) => none.clone(),
        };
        chosen.push(*flag_numbers.entry(choice).or_insert_with_key(|choice| {
            flags.push(choice.clone());
            flags.len() as i32 - 1
        }));
    }
    let countries = built
        .countries
        .into_iter()
        .map(|(tag, held)| {
            let mut runs: Vec<[i32; 5]> = Vec::with_capacity(held.len());
            for mut run in held {
                if let Some(&choice) = usize::try_from(run[4]).ok().and_then(|at| chosen.get(at)) {
                    run[4] = choice;
                }
                if runs.last().is_some_and(|last| last[1..] == run[1..]) {
                    continue;
                }
                runs.push(run);
            }
            CountryFactRuns { tag, runs }
        })
        .collect();
    Ok(CountryFactsReply { branch_id: branch_id.to_owned(), known: built.known, names: built.names, reasons: built.reasons, flags, countries, warnings })
}

pub fn recorded(source: &Source, branch: u64, context: &LoadContext, cancelled: &AtomicBool) -> io::Result<Built> {
    let query = crate::stamps::span("identities: branch query", || crate::queries::query(source, branch))?;
    let localisation = crate::stamps::span("identities: localisation", || localisation_result(source, context.content.as_ref(), &mut Vec::new()))?;
    built(source, &query, context, localisation.as_deref().map_err(String::as_str), cancelled)
}

pub struct CountryFacts;

impl Product for CountryFacts {
    const KEY: &'static str = "country-facts";
    const CONTENT_DEPENDENT: bool = true;
    type Params = BranchParams;
    const FIELDS: crate::products::Fields = crate::fields![branchId];
    type Reply = CountryFactsReply;

    #[cfg(any(test, feature = "export-types"))]
    fn types() -> Vec<String> {
        vec![CountryFactRuns::decl(), CountryFlagChoice::decl(), CountryFactsReply::decl()]
    }

    fn validate(params: &Self::Params) -> Result<(), &'static str> {
        params.branch_id.parse::<u64>().map(|_| ()).map_err(|_| "Invalid country facts branch")
    }

    fn load(source: &Source, params: &Self::Params, context: &LoadContext, cancelled: &AtomicBool) -> io::Result<Self::Reply> {
        let branch = params.branch_id.parse::<u64>().map_err(|_| invalid("Invalid country facts branch"))?;
        let query = crate::queries::query(source, branch)?;
        facts(source, &query, &params.branch_id, context, cancelled)
    }
}

pub struct CountryStyles;

impl Product for CountryStyles {
    const KEY: &'static str = "country-styles";
    const CONTENT_DEPENDENT: bool = true;
    const INTERACTIVE: bool = true;
    type Params = CountryStyleParams;
    const FIELDS: crate::products::Fields = crate::fields![branchId, hour: Read, tags];
    type Reply = CountryStyleReply;

    #[cfg(any(test, feature = "export-types"))]
    fn types() -> Vec<String> {
        vec![CountryStyleParams::decl(), CountryStyle::decl(), CountryStyleReply::decl()]
    }

    fn validate(params: &Self::Params) -> Result<(), &'static str> {
        if params.tags.is_empty() {
            return Err("Invalid country style selection");
        }
        for tag in &params.tags {
            validate_tag(tag)?;
        }
        params.branch_id.parse::<u64>().map(|_| ()).map_err(|_| "Invalid country style branch")
    }

    fn load(source: &Source, params: &Self::Params, context: &LoadContext, cancelled: &AtomicBool) -> io::Result<Self::Reply> {
        dashboard_text::metadata::check_cancel(cancelled)?;
        let branch = params.branch_id.parse::<u64>().map_err(|_| invalid("Invalid country style branch"))?;
        let query = crate::queries::query(source, branch)?;
        if query.timeline.at(params.hour).is_none() {
            let reason = query.timeline.reason(params.hour);
            return Err(crate::gap_error(&reason, format!("Country styles unavailable at this hour: {reason}")));
        }
        let mut warnings = Vec::new();
        let localisation = localisation_result(source, context.content.as_ref(), &mut warnings)?;
        let folders = flag_folders(source, context.content.as_ref())?.map_err(|reason| CountryFlagChoice {
            keys: [None, None, None],
            reasons: [Some(reason.clone()), Some(reason.clone()), Some(reason)],
            searched: Default::default(),
        });
        let stretch = query.timeline.at(params.hour).copied().ok_or_else(|| invalid("The timeline holds no such hour"))?;
        let run = crate::world::styles::cached_looks(source, stretch.run)?;
        let unknown_span = run
            .unknown
            .iter()
            .copied()
            .find(|&(a, b)| a <= params.hour && params.hour <= b)
            .map(|(a, b)| [a.max(stretch.first), b.min(stretch.last)]);
        let known = unknown_span.is_none();
        let mut known_first = stretch.first;
        let mut known_last = stretch.last;
        if known {
            for &(a, b) in &run.unknown {
                if b < params.hour {
                    known_first = known_first.max(b.saturating_add(1));
                } else if a > params.hour {
                    known_last = known_last.min(a.saturating_sub(1));
                }
            }
        }
        let wanted: std::collections::HashSet<&str> = params.tags.iter().map(String::as_str).collect();
        let mut at: HashMap<&str, (&Look, i32, i32)> = HashMap::new();
        let mut prev_end: HashMap<&str, i32> = HashMap::new();
        let mut next_start: HashMap<&str, i32> = HashMap::new();
        if known {
            for &(number, look, first, last) in &run.spans {
                let (first, last) = (first.max(known_first), last.min(known_last));
                if first > last {
                    continue;
                }
                let Some(tag) = run.tags.get(&number).map(Arc::as_ref) else { continue };
                if !wanted.contains(tag) {
                    continue;
                }
                if first <= params.hour && params.hour <= last {
                    if let Some(look) = run.looks.get(&look) {
                        at.insert(tag, (look, first, last));
                    }
                } else if last < params.hour {
                    prev_end.entry(tag).and_modify(|end| *end = (*end).max(last)).or_insert(last);
                } else {
                    next_start.entry(tag).and_modify(|start| *start = (*start).min(first)).or_insert(first);
                }
            }
        }
        let mut styles = Vec::with_capacity(params.tags.len());
        let mut evaluator: Option<ScopedText<'static>> = None;
        for tag in &params.tags {
            match at.get(tag.as_str()) {
                Some(&(look, first, last)) => {
                    let mut was_scripted = false;
                    let (mut built, problem) = match localisation.as_deref() {
                        Ok(loc) => style_with(tag, look, Some(loc), |key, text, slot| {
                            was_scripted = true;
                            let eval = evaluator.get_or_insert_with(|| ScopedText::for_source(source, context.content.as_ref()));
                            eval.expand_raw(stretch.run, params.hour, Scope::Country(slot), key, text)
                        }),
                        Err(loc_reason) => (
                            CountryStyle {
                                tag: tag.to_owned(),
                                name: None,
                                color: look.colour,
                                valid: None,
                                absent: None,
                                reason: None,
                                flag_choice: None,
                            },
                            format_problem(Some(loc_reason.to_owned()), look.colour),
                        ),
                    };
                    let choice = match &folders {
                        Ok(folders) => folders.choose(&flag_chain(tag, look))?,
                        Err(none) => none.clone(),
                    };
                    if localisation.is_ok()
                        && let Some(ref text) = problem
                    {
                        warnings.push(format!("{tag}: {text}"));
                    }
                    built.valid = Some(if was_scripted { [params.hour, params.hour] } else { [first, last] });
                    built.reason = problem;
                    built.flag_choice = Some(choice);
                    styles.push(built);
                }
                _ if !known => {
                    warnings.push(format!("{tag}: {UNKNOWN}"));
                    styles.push(CountryStyle {
                        tag: tag.clone(),
                        name: None,
                        color: None,
                        valid: unknown_span,
                        absent: None,
                        reason: Some(UNKNOWN.to_owned()),
                        flag_choice: None,
                    });
                }
                _ => {
                    warnings.push(format!("{tag}: {NOT_A_COUNTRY}"));
                    let absent_first = prev_end.get(tag.as_str()).map_or(known_first, |&end| end.saturating_add(1).max(known_first));
                    let absent_last = next_start.get(tag.as_str()).map_or(known_last, |&start| start.saturating_sub(1).min(known_last));
                    styles.push(CountryStyle {
                        tag: tag.clone(),
                        name: None,
                        color: None,
                        valid: Some([absent_first, absent_last]),
                        absent: Some(true),
                        reason: Some(NOT_A_COUNTRY.to_owned()),
                        flag_choice: None,
                    });
                }
            }
        }
        Ok(CountryStyleReply {
            branch_id: params.branch_id.clone(),
            hour: params.hour,
            styles,
            warnings,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolvedCountryLook {
    pub name: Option<String>,
    pub color: Option<[u8; 3]>,
    pub name_missing: Option<String>,
    pub color_missing: Option<String>,
}

struct IndexedRunLooks {
    unknown_dates: std::sync::OnceLock<Vec<i32>>,
    run: Arc<RunLooks>,
    by_tag: HashMap<Arc<str>, Vec<(i32, i32, u32)>>,
    scripted_looks: HashSet<u32>,
}

impl IndexedRunLooks {
    fn new(run: Arc<RunLooks>, validity_localisation: Option<&Localisation>) -> Self {
        let mut by_tag: HashMap<Arc<str>, Vec<(i32, i32, u32)>> = HashMap::new();
        for &(number, look, first, last) in &run.spans {
            if let Some(tag) = run.tags.get(&number) {
                by_tag.entry(Arc::clone(tag)).or_default().push((first, last, look));
            }
        }
        for spans in by_tag.values_mut() {
            spans.sort_unstable_by_key(|&(first, last, _)| (first, last));
        }
        let scripted_looks = match validity_localisation {
            Some(localisation) => run
                .looks
                .iter()
                .filter_map(|(&id, look)| {
                    let names = CountryNames::recorded(localisation, look.chain.iter().cloned().collect(), look.built);
                    matches!(names.resolve_name(look.slot), Ok(CountryName::Scripted { .. })).then_some(id)
                })
                .collect(),
            None => HashSet::new(),
        };
        Self { run, by_tag, unknown_dates: Default::default(), scripted_looks }
    }

    fn next_change(&self, hour: i32) -> i32 {
        let spans = self.run.spans.iter().map(|&(_, _, first, last)| (first, last));
        let normal = spans
            .chain(self.run.unknown.iter().copied())
            .flat_map(|(first, last)| [first, last.saturating_add(1)])
            .filter(|&boundary| boundary > hour)
            .min()
            .unwrap_or(i32::MAX);
        if !self.scripted_looks.is_empty()
            && self
                .run
                .spans
                .iter()
                .any(|&(_, look, first, last)| first <= hour && hour <= last && self.scripted_looks.contains(&look))
        {
            return hour.saturating_add(1).min(normal);
        }
        normal
    }

    fn next_for(&self, tag: &str, hour: i32) -> Option<i32> {
        let spans = self.by_tag.get(tag).map_or(&[][..], Vec::as_slice);
        let at = spans.partition_point(|&(first, _, _)| first <= hour);
        let next = spans.get(at).map(|span| span.0);
        if let Some((_, last, look)) = at.checked_sub(1).map(|previous| spans[previous])
            && hour <= last && self.run.looks.contains_key(&look) {
            let end = if self.scripted_looks.contains(&look) {
                hour.checked_add(1)
            } else {
                last.checked_add(1)
            };
            return [end, next].into_iter().flatten().min();
        }
        let unknown = self.unknown_dates.get_or_init(|| {
            let mut dates: Vec<_> = self.run.unknown.iter().flat_map(|&(first, last)| [first, last.saturating_add(1)]).collect();
            dates.sort_unstable();
            dates.dedup();
            dates
        });
        let boundary = unknown.get(unknown.partition_point(|&at| at <= hour)).copied();
        [next, boundary].into_iter().flatten().min()
    }

    fn has_scripted_names(&self) -> bool {
        !self.scripted_looks.is_empty()
    }

    fn resolve(
        &self,
        tag: &str,
        hour: i32,
        localisation: Option<&Localisation>,
        expand: impl FnOnce(&str, &str, u32) -> Result<String, String>,
    ) -> ResolvedCountryLook {
        let known = !self.run.unknown.iter().any(|&(a, b)| a <= hour && hour <= b);
        if let Some(spans) = self.by_tag.get(tag) {
            let at = spans.partition_point(|&(first, _, _)| first <= hour);
            if let Some(&(_, last, look_id)) = at.checked_sub(1).and_then(|index| spans.get(index))
                && hour <= last
                && let Some(look) = self.run.looks.get(&look_id)
            {
                let (name, name_missing) = match localisation {
                    None => (None, Some("Game content is not configured".to_owned())),
                    Some(localisation) => match resolve_look_name(look, localisation, expand) {
                        Ok(name) => (Some(name), None),
                        Err(reason) => (None, Some(reason)),
                    },
                };
                let color_missing = look.colour.is_none().then(|| NO_COLOUR.to_owned());
                return ResolvedCountryLook { name, color: look.colour, name_missing, color_missing };
            }
        }
        let reason = if known { NOT_A_COUNTRY } else { UNKNOWN }.to_owned();
        ResolvedCountryLook { name: None, color: None, name_missing: Some(reason.clone()), color_missing: Some(reason) }
    }
}

pub struct LookResolver<'a> {
    source: &'a Source,
    timeline: &'a dashboard_query::timeline::Timeline,
    content: Option<ContentOptions>,
    localisation: Option<Arc<Localisation>>,
    evaluator: Option<ScopedText<'static>>,
    runs: HashMap<u32, IndexedRunLooks>,
}

impl<'a> LookResolver<'a> {
    pub fn new(source: &'a Source, timeline: &'a dashboard_query::timeline::Timeline, context: &LoadContext, warnings: &mut Vec<String>) -> io::Result<Self> {
        let localisation = localisation(source, context.content.as_ref(), warnings)?;
        Ok(Self { source, timeline, content: context.content.clone(), localisation, evaluator: None, runs: HashMap::new() })
    }

    pub fn at(&mut self, tag: &str, hour: i32) -> io::Result<ResolvedCountryLook> {
        let Some(stretch) = self.timeline.at(hour) else {
            let reason = self.timeline.reason(hour);
            return Ok(ResolvedCountryLook { name: None, color: None, name_missing: Some(reason.clone()), color_missing: Some(reason) });
        };
        let run = match self.runs.entry(stretch.run) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(slot) => slot.insert(IndexedRunLooks::new(cached_looks(self.source, stretch.run)?, None)),
        };
        let source = self.source;
        let content = self.content.as_ref();
        let evaluator = &mut self.evaluator;
        Ok(run.resolve(tag, hour, self.localisation.as_deref(), |key, text, slot| {
            let eval = evaluator.get_or_insert_with(|| ScopedText::for_source(source, content));
            eval.expand_raw(stretch.run, hour, Scope::Country(slot), key, text)
        }))
    }
}

pub struct BranchLooks {
    timeline: dashboard_query::timeline::Timeline,
    localisation: Option<Arc<Localisation>>,
    evaluator: Option<ScopedText<'static>>,
    runs: HashMap<u32, IndexedRunLooks>,
}

impl BranchLooks {
    pub fn load(source: &Source, timeline: &dashboard_query::timeline::Timeline, context: &LoadContext, warnings: &mut Vec<String>) -> io::Result<Self> {
        let localisation = localisation(source, context.content.as_ref(), warnings)?;
        let mut runs = HashMap::new();
        for stretch in &timeline.stretches {
            if let std::collections::hash_map::Entry::Vacant(slot) = runs.entry(stretch.run) {
                slot.insert(IndexedRunLooks::new(cached_looks(source, stretch.run)?, localisation.as_deref()));
            }
        }
        let evaluator = runs
            .values()
            .any(IndexedRunLooks::has_scripted_names)
            .then(|| ScopedText::for_source(source, context.content.as_ref()));
        Ok(Self { timeline: timeline.clone(), localisation, evaluator, runs })
    }

    pub fn next_change(&self, hour: i32) -> i32 {
        self.timeline.at(hour).and_then(|stretch| self.runs.get(&stretch.run)).map_or(i32::MAX, |run| run.next_change(hour))
    }

    pub fn next_for(&self, tag: &str, hour: i32) -> Option<i32> {
        let stretch = self.timeline.at(hour)?;
        self.runs.get(&stretch.run)?.next_for(tag, hour)
    }

    pub fn at(&self, tag: &str, hour: i32) -> ResolvedCountryLook {
        let Some(stretch) = self.timeline.at(hour) else {
            let reason = self.timeline.reason(hour);
            return ResolvedCountryLook { name: None, color: None, name_missing: Some(reason.clone()), color_missing: Some(reason) };
        };
        match self.runs.get(&stretch.run) {
            Some(run) => run.resolve(tag, hour, self.localisation.as_deref(), |key, text, slot| {
                match self.evaluator.as_ref() {
                    Some(eval) => eval.expand_raw(stretch.run, hour, Scope::Country(slot), key, text),
                    None => Err(format!("localisation {key} uses unsupported scripted text")),
                }
            }),
            None => ResolvedCountryLook { name: None, color: None, name_missing: Some(UNKNOWN.to_owned()), color_missing: Some(UNKNOWN.to_owned()) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_ending_at_the_last_hour_of_the_range_ends_there() {
        assert_eq!(run_end(i32::MAX, 1).unwrap(), i32::MAX);
        assert_eq!(run_end(i32::MAX - 9, 10).unwrap(), i32::MAX);
        assert_eq!(run_end(100, 24).unwrap(), 123);
        assert!(run_end(i32::MAX, 2).is_err(), "a run past the last hour is refused, not wrapped");
        assert!(run_end(i32::MIN, 0).is_err(), "a run with no hour before the first is refused, not wrapped");
    }

    #[test]
    fn a_style_request_naming_1500_countries_is_valid() {
        let params = CountryStyleParams { branch_id: "1".into(), hour: 0, tags: (0..1_500).map(|at| format!("X{at:04}")).collect() };
        assert_eq!(CountryStyles::validate(&params), Ok(()));
    }

    #[test]
    fn two_hours_for_the_same_tag_keep_distinct_recorded_colours() {
        let red = Look { colour: Some([200, 40, 40]), ..Look::default() };
        let blue = Look { colour: Some([40, 80, 220]), ..Look::default() };
        let run = Arc::new(RunLooks {
            spans: vec![(1, 10, 0, 71), (1, 20, 72, 200), (2, 10, 12, 21)],
            unknown: vec![(212, 216)],
            looks: HashMap::from([(10, red), (20, blue)]),
            raw_looks: HashMap::new(),
            tags: HashMap::from([(1, Arc::from("GER")), (2, Arc::from("USA"))]),
        });
        let indexed = IndexedRunLooks::new(run, None);
        let no_script = |key: &str, _: &str, _: u32| Err(format!("localisation {key} uses unsupported scripted text"));
        assert_eq!(indexed.resolve("GER", 0, None, no_script).color, Some([200, 40, 40]));
        assert_eq!(indexed.resolve("GER", 72, None, no_script).color, Some([40, 80, 220]));
        assert_eq!([indexed.next_change(0), indexed.next_change(72), indexed.next_change(200), indexed.next_change(201)], [12, 201, 201, 212], "a name or colour holds until the next look starts or ends");
        assert_eq!([indexed.next_for("GER", 0), indexed.next_for("USA", 0), indexed.next_for("USA", 12), indexed.next_for("GER", 210)], [Some(72), Some(12), Some(22), Some(212)]);
        let missing = indexed.resolve("GER", 250, None, no_script);
        assert_eq!(missing.color, None);
        assert_eq!(missing.color_missing.as_deref(), Some(NOT_A_COUNTRY));
    }

    #[test]
    fn scripted_country_name_evaluates_bounds_validity_and_preserves_key_on_failure() {
        use content_reader_country_names::country_names::Operands;
        let loc: Localisation = [
            ("AAA_fascism".to_owned(), "[GetDate] Reich".to_owned()),
            ("BBB".to_owned(), "Plain Republic".to_owned()),
        ]
        .into_iter()
        .collect();
        let scripted_look = Look {
            slot: 1,
            chain: vec![(1, Ok(Operands::for_tag("AAA", Some("fascism"))))],
            colour: Some([10, 20, 30]),
            ..Look::default()
        };
        let plain_look = Look {
            slot: 2,
            chain: vec![(2, Ok(Operands::for_tag("BBB", None)))],
            colour: Some([40, 50, 60]),
            ..Look::default()
        };
        let resolved = resolve_look_name(&scripted_look, &loc, |key, text, slot| {
            assert_eq!((key, text, slot), ("AAA_fascism", "[GetDate] Reich", 1));
            Ok("Northern Reich".to_owned())
        });
        assert_eq!(resolved, Ok("Northern Reich".to_owned()));
        let failed = resolve_look_name(&scripted_look, &loc, |key, _, _| {
            Err(format!("localisation {key}: scripted trigger unavailable"))
        });
        let err = failed.unwrap_err();
        assert!(err.contains("AAA_fascism") && err.contains("scripted trigger unavailable"), "{err}");
        let plain = resolve_look_name(&plain_look, &loc, |_, _, _| panic!("plain name never invokes scripted evaluator"));
        assert_eq!(plain, Ok("Plain Republic".to_owned()));

        let run = Arc::new(RunLooks {
            spans: vec![(1, 10, 0, 48), (2, 20, 0, 48)],
            unknown: Vec::new(),
            looks: HashMap::from([(10, scripted_look), (20, plain_look)]),
            raw_looks: HashMap::new(),
            tags: HashMap::from([(1, Arc::from("AAA")), (2, Arc::from("BBB"))]),
        });
        let indexed = IndexedRunLooks::new(run, Some(&loc));
        assert!(indexed.has_scripted_names());
        assert_eq!(indexed.next_change(10), 11, "scripted look invalidates on the next hour");
        assert_eq!(indexed.next_for("AAA", 10), Some(11), "scripted tag re-reads at the next hour even inside one look span");
        assert_eq!(indexed.next_for("BBB", 10), Some(49), "plain tag keeps its full look span");
        let h10 = indexed.resolve("AAA", 10, Some(&loc), |_, _, _| Ok("Day 1 Reich".to_owned()));
        let h34 = indexed.resolve("AAA", 34, Some(&loc), |_, _, _| Ok("Day 2 Reich".to_owned()));
        assert_ne!(h10.name, h34.name, "two hours sharing one look evaluate distinct scripted names");

        let (cat, _dir) = crate::catalogue::tests::folder_catalogue(&[
            ("common/defines/synthetic.lua", "NDefines={NGame={MAX_SCRIPTED_LOC_RECURSION=7}}"),
            (
                "localisation/english/date_l_english.yml",
                "\u{feff}l_english:\n AAA_fascism:0 \"[GetDate] Reich\"\n",
            ),
        ]);
        let eval = ScopedText::with_reader(Ok(Arc::new(cat)), |_, _, tables| {
            panic!("date-only scripted name must not read replay tables: {tables:?}")
        });
        let d0 = eval.expand_raw(0, 0, Scope::Country(1), "AAA_fascism", "[GetDate] Reich").unwrap();
        let d24 = eval.expand_raw(0, 24, Scope::Country(1), "AAA_fascism", "[GetDate] Reich").unwrap();
        assert_ne!(d0, d24, "real [GetDate] expansion distinguishes two hours with zero table reads ({d0:?} vs {d24:?})");
        assert!(d0.ends_with(" Reich") && d24.ends_with(" Reich"), "{d0:?} vs {d24:?}");
    }
}

enum RunKey {}

type Runs = crate::queries::RunCache<RunKey, RunLooks>;

pub fn forget(source: &crate::Source) {
    Runs::forget(source);
    source.state::<CachedFlagFolders>().lock().unwrap_or_else(|error| error.into_inner()).0 = None;
}

pub fn cached_looks(source: &crate::Source, run: u32) -> io::Result<std::sync::Arc<RunLooks>> {
    Runs::held(&source.state::<Runs>(), run, || run_looks(source.replay_ref().recording(), run))
}
