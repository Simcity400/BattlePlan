use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use content_reader_country_names::country_names::{CountryName, CountryNames};
use content_reader_country_names::flag_chain::{self, Chain};
use content_reader_localisation::localisation::{Localisation, plain_text};
use dataset::{Identities, Identity};
use replay_data::rows::{Recorded, TagHolderRow};
use replay_looks::Look;
use scene_marks::Color;
use widget_core::model::Paint;
use widget_core::{Art, TextValue};

mod looks;
mod scripted;

pub use looks::on_reader;

pub const NO_COLOUR: &str = "no recorded map colour";
pub const NOT_A_COUNTRY: &str = "not a country at this hour";
const NO_NAME: &str = "The recording holds no name for this country at this hour";

pub struct RunLooks {
    pub spans: Vec<(u32, u32, i32, i32)>,
    pub unknown: Vec<(i32, i32)>,
    pub looks: HashMap<u32, Look>,
    pub raw_looks: HashMap<u32, Box<[u8]>>,
    pub tags: HashMap<u32, Arc<str>>,
    pub boundary: Option<u32>,
}

impl RunLooks {
    pub fn from_lifetimes(lifetimes: impl IntoIterator<Item = (u128, i32, i32)>, looks: HashMap<u32, Look>, raw_looks: HashMap<u32, Box<[u8]>>, tags: HashMap<u32, Arc<str>>, mut unknown: Vec<(i32, i32)>) -> Self {
        let mut spans = Vec::new();
        for (key, first, last) in lifetimes {
            let (number, look) = ((key >> 64) as u32, (key >> 32) as u32);
            if number == TagHolderRow::UNKNOWN {
                unknown.push((first, last));
            } else {
                spans.push((number, look, first, last));
            }
        }
        Self { spans: one_look_a_tag(spans, &looks), unknown, looks, raw_looks, tags, boundary: None }
    }

    pub fn with_boundary(self, boundary: Option<u32>) -> Self {
        Self { boundary, ..self }
    }

    fn vacant(&self, look: &Look) -> bool {
        self.boundary.is_some_and(|boundary| look.slot >= boundary) && matches!(look.flag.appearance, Some((_, Recorded::Value(Some(reference)), _)) if reference <= 0)
    }
}

fn one_look_a_tag(mut spans: Vec<(u32, u32, i32, i32)>, looks: &HashMap<u32, Look>) -> Vec<(u32, u32, i32, i32)> {
    spans.sort_unstable_by_key(|&(number, _, first, last)| (number, first, last));
    if spans.windows(2).all(|pair| pair[0].0 != pair[1].0 || pair[0].3 < pair[1].2) {
        return spans;
    }
    let mut out: Vec<(u32, u32, i32, i32)> = Vec::with_capacity(spans.len());
    for held in spans.chunk_by(|a, b| a.0 == b.0) {
        let mut edges: Vec<i64> = held.iter().flat_map(|&(_, _, first, last)| [i64::from(first), i64::from(last) + 1]).collect();
        edges.sort_unstable();
        edges.dedup();
        for pair in edges.windows(2) {
            let Some(&(number, look, ..)) = held
                .iter()
                .filter(|&&(_, _, first, last)| i64::from(first) <= pair[0] && pair[0] <= i64::from(last))
                .min_by_key(|&&(_, look, ..)| looks.get(&look).map_or(u32::MAX, |shown| shown.id))
            else {
                continue;
            };
            let (first, last) = (pair[0] as i32, (pair[1] - 1) as i32);
            match out.last_mut() {
                Some((held_number, held_look, _, held_last)) if *held_number == number && *held_look == look && i64::from(*held_last) + 1 == pair[0] => *held_last = last,
                _ => out.push((number, look, first, last)),
            }
        }
    }
    out
}

pub fn format_problem(unnamed: Option<String>, colour: Option<[u8; 3]>) -> Option<String> {
    match (unnamed, colour) {
        (Some(reason), None) => Some(format!("{reason}; {NO_COLOUR}")),
        (Some(reason), Some(_)) => Some(reason),
        (None, None) => Some(NO_COLOUR.to_owned()),
        (None, Some(_)) => None,
    }
}

pub fn resolve_look_name(look: &Look, localisation: &Localisation, expand: impl FnOnce(&str, &str, u32) -> Result<String, String>) -> Result<String, String> {
    let names = CountryNames::recorded(localisation, look.chain.iter().cloned().collect(), look.built);
    match names.resolve_name(look.slot) {
        Ok(CountryName::Plain(name)) => plain_text(&name).map_err(|reason| format!("its name holds {reason}")),
        Ok(CountryName::Scripted { key, text }) => expand(&key, &text, look.slot),
        Err(reason) => Err(reason),
    }
}

pub fn flag_chain(tag: &str, look: &Look) -> Chain {
    if (look.id as i32) <= 0 {
        return Chain { candidates: Vec::new(), refusal: Some(format!("country {} names no country object", look.id)) };
    }
    let appearance = look.flag.appearance.as_ref().map(|(cosmetic, reference, original)| flag_chain::Appearance {
        cosmetic,
        reference: *reference,
        original: match original {
            Recorded::NotRecorded => Recorded::NotRecorded,
            Recorded::Value(original) => Recorded::Value(original.as_deref()),
        },
    });
    flag_chain::Operands::of(look.id, tag.as_bytes(), appearance, look.flag.ruling, look.flag.group.as_deref()).chain()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stretch {
    pub run: u32,
    pub first: i32,
    pub last: i32,
}

pub type Expand<'a> = dyn FnMut(u32, i32, u32, &str, &str) -> Result<String, String> + 'a;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Built {
    pub known: Vec<[i32; 2]>,
    pub names: Vec<String>,
    pub reasons: Vec<String>,
    pub chains: Vec<Chain>,
    pub countries: Vec<(String, Vec<[i32; 5]>)>,
}

#[derive(Default)]
struct Dictionary {
    numbered: HashMap<String, i32>,
    texts: Vec<String>,
}

impl Dictionary {
    fn number(&mut self, text: &str) -> i32 {
        if let Some(&number) = self.numbered.get(text) {
            return number;
        }
        let number = self.texts.len() as i32;
        self.numbered.insert(text.to_owned(), number);
        self.texts.push(text.to_owned());
        number
    }
}

fn check(cancelled: &AtomicBool) -> io::Result<()> {
    if cancelled.load(Ordering::Relaxed) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
    }
    Ok(())
}

fn packed(colour: Option<[u8; 3]>) -> i32 {
    colour.map_or(-1, |[red, green, blue]| (i32::from(red) << 16) | (i32::from(green) << 8) | i32::from(blue))
}

pub fn build(stretches: &[Stretch], looks: &mut dyn FnMut(u32) -> io::Result<Arc<RunLooks>>, localisation: Result<&Localisation, &str>, scripted: &mut Expand<'_>, cancelled: &AtomicBool) -> io::Result<Built> {
    let (mut names, mut reasons) = (Dictionary::default(), Dictionary::default());
    let mut known: Vec<[i32; 2]> = Vec::new();
    let mut runs_read: HashMap<u32, Arc<RunLooks>> = HashMap::new();
    let mut unique_index: HashMap<(Arc<str>, Box<[u8]>), usize> = HashMap::new();
    let mut unique_looks: Vec<(Arc<str>, u32, u32)> = Vec::new();
    let mut raw_segments: HashMap<Arc<str>, Vec<(i32, i32, u32, usize)>> = HashMap::new();
    for stretch in stretches {
        check(cancelled)?;
        if let std::collections::hash_map::Entry::Vacant(slot) = runs_read.entry(stretch.run) {
            slot.insert(looks(stretch.run)?);
        }
        let run = &runs_read[&stretch.run];
        let mut cursor = stretch.first;
        let mut unknown: Vec<(i32, i32)> = run.unknown.iter().map(|&(a, b)| (a.max(stretch.first), b.min(stretch.last))).filter(|(a, b)| a <= b).collect();
        unknown.sort_unstable();
        for (a, b) in unknown {
            if a > cursor {
                known.push([cursor, a - 1]);
            }
            cursor = cursor.max(b + 1);
        }
        if cursor <= stretch.last {
            known.push([cursor, stretch.last]);
        }
        for &(number, look_number, first, last) in &run.spans {
            let (first, last) = (first.max(stretch.first), last.min(stretch.last));
            if first > last {
                continue;
            }
            let Some(tag) = run.tags.get(&number) else { continue };
            let Some(raw) = run.raw_looks.get(&look_number) else {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "A look span names no look"));
            };
            let key = (Arc::clone(tag), raw.clone());
            let id = *unique_index.entry(key).or_insert_with(|| {
                let id = unique_looks.len();
                unique_looks.push((Arc::clone(tag), stretch.run, look_number));
                id
            });
            raw_segments.entry(Arc::clone(tag)).or_default().push((first, last, stretch.run, id));
        }
    }
    let mut chains: Vec<Chain> = Vec::new();
    let mut chain_numbers: HashMap<Chain, i32> = HashMap::new();
    enum FactEntry {
        Vacant,
        Fixed([i32; 4]),
        Scripted { slot: u32, colour: Option<[u8; 3]>, key: String, text: String, flag: i32 },
    }
    let mut resolved_facts: Vec<FactEntry> = Vec::with_capacity(unique_looks.len());
    for (tag, run_id, look_number) in &unique_looks {
        check(cancelled)?;
        let run = &runs_read[run_id];
        let look = &run.looks[look_number];
        if run.vacant(look) {
            resolved_facts.push(FactEntry::Vacant);
            continue;
        }
        let chain = flag_chain(tag, look);
        let flag = match chain_numbers.get(&chain) {
            Some(&flag) => flag,
            None => {
                let flag = chains.len() as i32;
                chain_numbers.insert(chain.clone(), flag);
                chains.push(chain);
                flag
            }
        };
        let colour = packed(look.colour);
        let mut fixed = |name: Option<&str>, unnamed: Option<String>| {
            let problem = format_problem(unnamed, look.colour);
            FactEntry::Fixed([name.map_or(-1, |name| names.number(name)), colour, problem.map_or(-1, |problem| reasons.number(&problem)), flag])
        };
        let entry = match localisation {
            Err(reason) => fixed(None, Some(reason.to_owned())),
            Ok(localisation) => match CountryNames::recorded(localisation, look.chain.iter().cloned().collect(), look.built).resolve_name(look.slot) {
                Ok(CountryName::Scripted { key, text }) => FactEntry::Scripted { slot: look.slot, colour: look.colour, key, text, flag },
                Ok(CountryName::Plain(raw)) => match plain_text(&raw) {
                    Ok(plain) => fixed(Some(&plain), None),
                    Err(reason) => fixed(None, Some(format!("its name holds {reason}"))),
                },
                Err(reason) => fixed(None, Some(reason)),
            },
        };
        resolved_facts.push(entry);
    }
    let mut segments: Vec<(Arc<str>, Vec<(i32, i32, Option<[i32; 4]>)>)> = Vec::with_capacity(raw_segments.len());
    struct ScriptedSpan {
        tag_idx: usize,
        first: i32,
        last: i32,
        fact_id: usize,
    }
    let mut scripted_by_run: BTreeMap<u32, Vec<ScriptedSpan>> = BTreeMap::new();
    for (tag, held) in raw_segments {
        let tag_idx = segments.len();
        let mut out = Vec::with_capacity(held.len());
        for (first, last, run_id, id) in held {
            match &resolved_facts[id] {
                FactEntry::Vacant => out.push((first, last, Some(VACANT))),
                FactEntry::Fixed(fact) => out.push((first, last, Some(*fact))),
                FactEntry::Scripted { .. } => {
                    scripted_by_run.entry(run_id).or_default().push(ScriptedSpan { tag_idx, first, last, fact_id: id });
                }
            }
        }
        segments.push((tag, out));
    }
    {
        struct ActiveSpan {
            tag_idx: usize,
            last: i32,
            fact_id: usize,
            run_start: i32,
            run_fact: Option<[i32; 4]>,
        }
        for (run_id, mut spans) in scripted_by_run {
            spans.sort_unstable_by_key(|span| span.first);
            let mut active: Vec<ActiveSpan> = Vec::new();
            let mut next = 0;
            let mut hour = 0i32;
            while !active.is_empty() || next < spans.len() {
                if active.is_empty() {
                    hour = spans[next].first;
                }
                while next < spans.len() && spans[next].first == hour {
                    let span = &spans[next];
                    active.push(ActiveSpan { tag_idx: span.tag_idx, last: span.last, fact_id: span.fact_id, run_start: span.first, run_fact: None });
                    next += 1;
                }
                let mut i = 0;
                while i < active.len() {
                    check(cancelled)?;
                    let item = &mut active[i];
                    let FactEntry::Scripted { slot, colour, key, text, flag } = &resolved_facts[item.fact_id] else {
                        unreachable!();
                    };
                    let (name, unnamed) = match scripted(run_id, hour, *slot, key, text) {
                        Ok(name) => (Some(name), None),
                        Err(reason) => (None, Some(reason)),
                    };
                    let problem = format_problem(unnamed, *colour);
                    let fact = [name.as_deref().map_or(-1, |name| names.number(name)), packed(*colour), problem.map_or(-1, |problem| reasons.number(&problem)), *flag];
                    match item.run_fact {
                        Some(prev) if prev == fact => {}
                        Some(prev) => {
                            segments[item.tag_idx].1.push((item.run_start, hour - 1, Some(prev)));
                            item.run_start = hour;
                            item.run_fact = Some(fact);
                        }
                        None => {
                            item.run_start = hour;
                            item.run_fact = Some(fact);
                        }
                    }
                    if hour >= item.last {
                        if let Some(prev) = item.run_fact {
                            segments[item.tag_idx].1.push((item.run_start, item.last, Some(prev)));
                        }
                        active.swap_remove(i);
                    } else {
                        i += 1;
                    }
                }
                if !active.is_empty() {
                    hour = hour.checked_add(1).expect("scripted hour overflow");
                }
            }
        }
    }
    known.sort_unstable();
    let mut joined: Vec<[i32; 2]> = Vec::with_capacity(known.len());
    for span in known {
        match joined.last_mut() {
            Some(held) if i64::from(held[1]) + 1 >= i64::from(span[0]) => held[1] = held[1].max(span[1]),
            _ => joined.push(span),
        }
    }
    let known = joined;
    let not_a_country = [-1, -1, -2, -1];
    let mut countries: Vec<(String, Vec<[i32; 5]>)> = segments
        .into_iter()
        .map(|(tag, mut held)| {
            held.sort_unstable_by_key(|segment| segment.0);
            let mut runs: Vec<[i32; 5]> = Vec::new();
            let mut last: Option<[i32; 4]> = None;
            let mut give = |hour: i32, fact: [i32; 4], runs: &mut Vec<[i32; 5]>| {
                if last != Some(fact) {
                    runs.push([hour, fact[0], fact[1], fact[2], fact[3]]);
                    last = Some(fact);
                }
            };
            let mut next = 0;
            for &[first, end] in &known {
                let mut cursor = first;
                while next < held.len() && held[next].0 <= end {
                    let (a, b, fact) = held[next];
                    if a > cursor {
                        give(cursor, not_a_country, &mut runs);
                    }
                    give(a.max(cursor), fact.unwrap_or(not_a_country), &mut runs);
                    cursor = b + 1;
                    next += 1;
                }
                if cursor <= end {
                    give(cursor, not_a_country, &mut runs);
                }
            }
            (tag.to_string(), runs)
        })
        .filter(|(_, runs)| !runs.is_empty())
        .collect();
    countries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    if countries.iter().flat_map(|(_, runs)| runs).any(|run| run[3] == -2) {
        let reason = reasons.number(NOT_A_COUNTRY);
        for run in countries.iter_mut().flat_map(|(_, runs)| runs.iter_mut()) {
            if run[3] == -2 {
                run[3] = reason;
            }
        }
    }
    Ok(Built { known, names: names.texts, reasons: reasons.texts, chains, countries })
}

const VACANT: [i32; 4] = [-2, -1, -1, -1];

fn text(index: i32, from: &[String]) -> Option<&str> {
    usize::try_from(index).ok().and_then(|i| from.get(i)).map(String::as_str)
}

fn identity(built: &Built, tag: &str, run: [i32; 5]) -> Identity {
    let [_, name, colour, reason, flag] = run;
    let why = text(reason, &built.reasons).unwrap_or(NO_NAME);
    let name = match text(name, &built.names) {
        Some(name) => TextValue::from_option(Some(name), dataset::rows::reason(why)),
        None => TextValue::NotRecorded(dataset::rows::reason(why)),
    };
    let paint = u32::try_from(colour).ok().map_or(Paint::Role(scene_style::ColourRole::Missing), |rgb| {
        let [_, r, g, b] = rgb.to_be_bytes();
        Paint::Recorded(Color::rgba(r, g, b, u8::MAX))
    });
    let art = usize::try_from(flag).ok().and_then(|i| built.chains.get(i)).and_then(Chain::art_key).map(|key| Art::new(key, tag));
    Identity { name, paint, art }
}

pub fn identities(built: &Built) -> Identities {
    let mut out = Identities::default();
    for &[first, last] in &built.known {
        out.known(first, last);
    }
    for (tag, runs) in &built.countries {
        for &run in runs {
            if run[1..] == VACANT {
                out.vacant(tag, run[0]);
            } else {
                out.push(tag, run[0], identity(built, tag, run));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::Built;
    use content_reader_country_names::flag_chain::Chain;

    #[test]
    fn a_dynamic_slot_holds_no_country_until_the_game_gives_it_one() {
        use std::collections::HashMap;
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        use replay_data::rows::Recorded;
        use replay_looks::{FlagInputs, Look};

        let look = |slot: u32, id: u32, reference: i32| Look { slot, id, flag: FlagInputs { appearance: Some((Vec::new(), Recorded::Value(Some(reference)), Recorded::Value(Some(Vec::new())))), ..FlagInputs::default() }, ..Look::default() };
        let looks = HashMap::from([(1, look(9, 9, 0)), (2, look(9, 40, 3)), (3, look(4, 4, 0))]);
        let raw = looks.iter().map(|(&number, shown)| (number, shown.encode().into_boxed_slice())).collect();
        let tags = HashMap::from([(1, Arc::from("D01")), (2, Arc::from("AAA"))]);
        let spans = [(1u128 << 64 | 1 << 32, 0, 4), (1 << 64 | 2 << 32, 5, 9), (2 << 64 | 3 << 32, 0, 9)];
        let run = Arc::new(super::RunLooks::from_lifetimes(spans, looks, raw, tags, Vec::new()).with_boundary(Some(5)));
        let built = super::build(&[super::Stretch { run: 0, first: 0, last: 9 }], &mut |_| Ok(Arc::clone(&run)), Err("no localisation in the test"), &mut |_, _, _, _, _| Err("unexpanded".into()), &AtomicBool::new(false)).unwrap();
        let identities = super::identities(&built);
        assert!(!identities.holds_country("D01", 2), "a dynamic slot whose country has no original tag is the game's placeholder, not a country");
        assert!(identities.holds_country("D01", 6), "the slot holds a country once the game creates one with an original tag");
        assert!(identities.holds_country("AAA", 2), "a slot below the dynamic boundary is a country whatever its original tag");
    }

    #[test]
    fn a_rows_art_is_the_recorded_flag_chain_whatever_is_installed() {
        let built = Built {
            known: vec![[0, 9]],
            names: vec!["Zedland".into()],
            reasons: Vec::new(),
            chains: vec![Chain { candidates: vec!["ZZA_red".into(), "ZZA".into()], refusal: None }],
            countries: vec![("ZZA".into(), vec![[0, 0, 0x10_20_30, -1, 0]])],
        };
        let identity = super::identity(&built, "ZZA", built.countries[0].1[0]);
        let key = identity.art.map(|art| art.handle.to_string());
        assert_eq!(key.as_deref(), Some("flag-chain/1/ZZA_red;ZZA"), "the row carries what the recording says the flag is, not the file an installation gave");
        assert_eq!(key.as_deref().and_then(Chain::from_art_key).as_ref(), Some(&built.chains[0]), "the loader rebuilds the chain from the key alone");
    }
}
