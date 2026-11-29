
use super::{
    AirMode, AirSide, AirSuperiorityAt, AirSuperiorityParams, BAD_BELOW, GOOD_ABOVE, RecordedSideResolver, SCALE, ScoreOwners, ScoreReading, ScoreWitness, SideResolver,
    assignment::AssignedSide,
    compose::{Cell, Compose, Operands, Pair, Roster, View},
    index::{self, AirIndex},
    names, region_name, score_operands, score_owners, score_pairs, score_reading, scores_with_owners, side_of,
};
use dashboard_base::{Source, products::{LoadContext, MAX_PRODUCT_REPLY_BYTES, Product, at_hour::{self, AtHour, Read}, regions::{ActiveRegions, NoRegions, automatic, no_regions}}, span::HourSpan};
use dashboard_query::{Query, identity::Holders, timeline::Stretch};
use rayon::prelude::*;
use replay_lanes::lanes::{self, Chart};
use replay_data::rows::{CountryLinkRow, RaidAirScoreRow, TableId, tables};
use replay_frame::frame::DecodedFrame;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    io,
    mem::size_of,
    sync::{Arc, Weak, atomic::AtomicBool},
};
#[cfg(any(test, feature = "export-types"))]
use ts_rs::TS;

#[cfg(test)]
mod tests;
mod playback;
pub use playback::panel;

pub const DAY: i32 = replay_data::cadence::STAGGER_PERIOD;
const BUCKET: i32 = replay_columnar::summary::BASE_HOURS as i32;
const SERIES: &str = "air-scores";
const TOP: usize = 10;
const ABSENT: u32 = u32::MAX;

#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AirTimelineParams {
    pub branch_id: String,
    pub first_hour: i32,
    pub last_hour: i32,
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub mode: Option<AirMode>,
    #[doc = " A side's key, or a country (its slot or tag) with `viewpointCountry`."]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub viewpoint: Option<dashboard_base::products::Country>,
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub viewpoint_country: Option<bool>,
    #[doc = " The side keys compared; all when none."]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub sides: Option<Vec<String>>,
    #[serde(default)]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub pinned_regions: Option<Vec<u32>>,
    #[serde(default)]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub hidden_regions: Option<Vec<u32>>,
    #[doc = " The air theatres whose regions are shown; all when none."]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub theatres: Option<Vec<String>>,
    #[doc = " How many of the regions most active at `lastHour` follow the user's regions."]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub top: Option<usize>,
    #[doc = " Every region with a score in the view, unranked, and `absent`: the cells of a region without one."]
    #[serde(default)]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub every: Option<bool>,
}

impl AirTimelineParams {
    fn moment(&self) -> AirSuperiorityParams {
        AirSuperiorityParams {
            branch_id: self.branch_id.clone(),
            mode: self.mode,
            viewpoint: self.viewpoint.clone(),
            viewpoint_country: self.viewpoint_country,
            sides: self.sides.clone(),
            pinned_regions: None,
            hidden_regions: None,
            theatres: self.theatres.clone(),
            order: None,
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        self.moment().validate()?;
        if self.first_hour > self.last_hour {
            return Err("Air timeline hours are reversed");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct AirDayPart {
    pub side: u32,
    pub tag: String,
    pub friendly: String,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct AirDaySides {
    pub parts: Vec<AirDayPart>,
    #[doc = " A leaderless side and the country whose read it shows."]
    pub viewpoints: Vec<(u32, String)>,
    pub unknown: Vec<u32>,
    pub no_air_object: Vec<u32>,
    #[doc = " Only the chosen sides are compared."]
    pub filtered: bool,
    #[doc = " Who leads the day, compared in exact integers."]
    pub lead: AirLead,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AirLead {
    Leading { side: u32, share_bp: i32 },
    Contested,
    NoActivity,
    Unknown,
}

impl AirDaySides {
    pub fn new(parts: Vec<AirDayPart>, viewpoints: Vec<(u32, String)>, unknown: Vec<u32>, no_air_object: Vec<u32>, filtered: bool) -> Self {
        let lead = if unknown.is_empty() { lead_of(&parts) } else { AirLead::Unknown };
        Self { parts, viewpoints, unknown, no_air_object, filtered, lead }
    }
}

fn lead_of(parts: &[AirDayPart]) -> AirLead {
    let mut total: i128 = 0;
    let mut best: Option<(u32, i128)> = None;
    for part in parts {
        let score = part.friendly.parse::<i128>().unwrap_or(0).max(0);
        total += score;
        if best.is_none_or(|(_, top)| score > top) {
            best = Some((part.side, score));
        }
    }
    match best {
        Some((side, score)) if total > 0 && score * 2 > total => AirLead::Leading { side, share_bp: ((score * 10_000 + total / 2) / total) as i32 },
        _ if total > 0 => AirLead::Contested,
        _ => AirLead::NoActivity,
    }
}

fn view_share(friendly: &str, enemy: &str) -> Option<i32> {
    let f = friendly.parse::<i128>().unwrap_or(0).max(0);
    let total = f + enemy.parse::<i128>().unwrap_or(0).max(0);
    (total > 0).then(|| ((f * 10_000 + total / 2) / total) as i32)
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AirDayCell {
    Reason { reason: String },
    Sides(AirDaySides),
    View {
        side: Option<u32>,
        leader: Option<String>,
        friendly: String,
        enemy: String,
        #[doc = " The friendly share in basis points, from exact integers; none without activity."]
        share_bp: Option<i32>,
    },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AirReadout {
    Leading { side: u32, share_bp: i32, as_of_hour: i32 },
    Contested { as_of_hour: i32 },
    Viewpoint { side: Option<u32>, share_bp: i32, as_of_hour: i32 },
    NoActivity { as_of_hour: i32 },
    NotRecorded { reason: String },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct AirTimelineRow {
    pub region: u32,
    pub name: Option<String>,
    #[doc = " Why the name is not shown."]
    pub name_missing: Option<String>,
    pub pinned: bool,
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub readout: Option<AirReadout>,
    #[doc = " Runs of days: how many, and their cell; none for days the recording holds no hour of."]
    pub cells: Vec<(u32, Option<AirDayCell>)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(any(test, feature = "export-types"), derive(TS))]
#[serde(rename_all = "camelCase")]
pub struct AirTimelineReply {
    #[doc = " The first hour of the view's first day."]
    pub first_hour: i32,
    pub last_hour: i32,
    pub day_hours: i32,
    #[doc = " Each day's read hour: its last recorded hour in the view; none where none is recorded."]
    pub days: Vec<Option<i32>>,
    #[doc = " Each day's sides of the comparison left out, without an air object."]
    pub excluded: Vec<u32>,
    #[doc = " The sides the cells name, by index."]
    pub sides: Vec<AirSide>,
    pub legend: Vec<u32>,
    #[doc = " The viewpoint side's index, at the last day it is present."]
    pub viewpoint: Option<u32>,
    pub gaps: Vec<HourSpan>,
    pub rows: Vec<AirTimelineRow>,
    #[doc = " Why the automatic rows are not known at `lastHour`; none are listed then, and the user's regions stay."]
    pub rank_missing: Option<String>,
    #[doc = " Why no row is listed; set only when `rows` is empty."]
    pub empty: Option<NoRegions>,
    pub active_unlisted: ActiveRegions,
    #[doc = " With `every`: the days of a region without a score, as runs."]
    #[cfg_attr(any(test, feature = "export-types"), ts(optional))]
    pub absent: Option<Vec<(u32, Option<AirDayCell>)>>,
    pub scale: i32,
    pub bad_below: i32,
    pub good_above: i32,
    pub warnings: Vec<String>,
}

dashboard_base::reply_warnings!(AirTimelineReply);

pub(crate) struct DayRead {
    pub hour: i32,
    pub sample: ScoreSample,
    pub complete: bool,
    pub links: Option<Arc<Vec<CountryLinkRow>>>,
}

pub(crate) enum ScoreSample {
    Exact(Vec<ScoreReading>),
    Summary(Vec<ScoreWitness>),
}

pub(crate) trait RegionRows {
    fn rows(&self, day: usize, region: u32, omit_neutral: bool, out: &mut Vec<ScoreReading>);
}

pub(crate) struct Composed<'c> {
    pub epoch: usize,
    pub hour: i32,
    pub has_roster: bool,
    pub sides: &'c [AssignedSide],
    pub compose: &'c Compose<'c, &'c str>,
    pub scores: &'c BTreeMap<u32, Vec<Pair>>,
}

impl Composed<'_> {
    fn pairs(&self, region: u32) -> &[Pair] {
        self.scores.get(&region).map_or(&[], Vec::as_slice)
    }
}

const NOT_RECORDED: &str = "Air scores were not recorded at this hour, so the most active regions are not known";
const READ_IN_PART: &str = "Air scores were read only in part at this hour, so the most active regions are not known";
const THEATRES_NOT_RECORDED: &str = "Air theatres were not recorded at this hour, so the most active regions in them are not known";

pub(crate) struct AtHourRank {
    pub regions: Vec<u32>,
    pub missing: Option<String>,
    pub outside: u32,
}

impl AtHourRank {
    fn unranked(reason: &str) -> Self {
        Self { regions: Vec::new(), missing: Some(reason.to_owned()), outside: 0 }
    }
}

pub(crate) struct Days<'a> {
    pub index: &'a AirIndex,
    pub holders: &'a Holders,
    pub days: &'a [Option<DayRead>],
    pub rows: &'a dyn RegionRows,
    pub params: &'a AirTimelineParams,
    pub theatres: Option<&'a [Option<Result<HashSet<u32>, ()>>]>,
}

struct DayOwners<'a> {
    links: &'a Arc<Vec<CountryLinkRow>>,
    epoch: Option<usize>,
    first: i32,
    next: Option<i32>,
    by_id: Option<ScoreOwners<'a>>,
    coverage: Option<(bool, &'a [ScoreWitness], Operands<&'a str>)>,
}

impl<'a> DayOwners<'a> {
    fn coverage(&mut self, complete: bool, witnesses: &'a [ScoreWitness], present: &Arc<BTreeSet<String>>) -> (&Operands<&'a str>, Option<&ScoreOwners<'a>>) {
        if self.coverage.as_ref().is_none_or(|(held, prior, _)| *held != complete || *prior != witnesses) {
            self.coverage = Some((complete, witnesses, score_operands(witnesses, complete, self.by_id.as_ref(), present)));
        }
        (&self.coverage.as_ref().expect("daily score coverage").2, self.by_id.as_ref())
    }
}

impl<'a> Days<'a> {
    fn keep(&self) -> Option<HashSet<&'a str>> {
        self.params.sides.as_ref().filter(|keys| !keys.is_empty()).map(|keys| keys.iter().map(String::as_str).collect())
    }

    fn view(&self, sides: &[AssignedSide], hour: i32) -> View<'a> {
        let viewpoint = super::viewpoint_name(self.params.viewpoint.as_ref(), self.params.viewpoint_country == Some(true), self.holders, hour);
        match self.params.mode.unwrap_or_default() {
            AirMode::Sides => View::Sides,
            AirMode::Viewpoint if self.params.viewpoint_country == Some(true) => View::Country(viewpoint),
            AirMode::Viewpoint => View::Side(sides.iter().position(|side| side.key == viewpoint).map(|at| at as u32)),
        }
    }

    fn viewpoint_not_known(&self, hour: i32) -> Option<String> {
        let viewpoint = self.params.viewpoint.as_ref().filter(|_| self.params.mode == Some(AirMode::Viewpoint) && self.params.viewpoint_country == Some(true))?;
        self.holders.tag_at(viewpoint, hour).is_none().then(|| self.holders.not_known(viewpoint, hour)).flatten()
    }

    fn theatre_reason(&self, day: usize, region: u32) -> Option<&'static str> {
        match self.theatres?.get(day)? {
            None | Some(Err(())) => Some("theatres-not-recorded"),
            Some(Ok(regions)) if region != ABSENT && !regions.contains(&region) => Some("outside-theatres"),
            Some(Ok(_)) => None,
        }
    }

    fn each(&self, regions: &[u32], days: std::ops::Range<usize>, cancelled: &AtomicBool, mut each: impl FnMut(usize, Option<&Composed<'_>>)) -> io::Result<()> {
        let empty = Arc::default();
        let mut rows = Vec::new();
        let mut owners: Option<DayOwners<'_>> = None;
        for (at, day) in self.days.iter().enumerate().take(days.end).skip(days.start) {
            if at % 64 == 0 {
                dashboard_text::metadata::check_cancel(cancelled)?;
            }
            let Some(day) = day else {
                each(at, None);
                continue;
            };
            let epoch = self.index.epochs.partition_point(|epoch| epoch.last < day.hour);
            let held = self.index.epochs.get(epoch).filter(|held| held.first <= day.hour);
            let present = held.map_or(&empty, |held| &held.present);
            let identity = held.map(|_| epoch);
            let owner = if let Some(links) = &day.links {
                if owners.as_ref().is_none_or(|owner| {
                    !Arc::ptr_eq(owner.links, links) || owner.epoch != identity || day.hour < owner.first || owner.next.is_some_and(|next| day.hour >= next)
                }) {
                    owners = Some(DayOwners {
                        links,
                        epoch: identity,
                        first: day.hour,
                        next: self.holders.next_change(day.hour),
                        by_id: score_owners(links, self.holders, present, day.hour),
                        coverage: None,
                    });
                }
                owners.as_mut()
            } else {
                None
            };
            let (summary, exact, missing);
            let (operands, pairs) = match &day.sample {
                ScoreSample::Exact(rows) => {
                    exact = scores_with_owners(rows.iter().copied(), day.complete, owner.and_then(|owner| owner.by_id.as_ref()), present);
                    (&exact.operands, &exact.pairs)
                }
                ScoreSample::Summary(witnesses) => {
                    let (operands, by_id) = match owner {
                        Some(owner) => owner.coverage(day.complete, witnesses, present),
                        None => {
                            missing = score_operands(witnesses, day.complete, None, present);
                            (&missing, None)
                        }
                    };
                    summary = by_id.map_or_else(BTreeMap::new, |owners| {
                        let all_known = operands.complete && !operands.unresolved && operands.invalid.is_empty();
                        let omit_neutral = all_known && owners.aliases.is_empty();
                        rows.clear();
                        for &region in regions {
                            self.rows.rows(at, region, omit_neutral, &mut rows);
                        }
                        score_pairs(rows.iter().copied(), owners, all_known, |_, _| {})
                    });
                    (operands, &summary)
                }
            };
            let roster = held.and_then(|held| held.roster.as_ref());
            let sides = roster.map_or(&[][..], Roster::sides);
            let compose = Compose::new(roster, operands, self.view(sides, day.hour));
            each(at, Some(&Composed { epoch, hour: day.hour, has_roster: roster.is_some(), sides, compose: &compose, scores: pairs }));
        }
        Ok(())
    }

    fn activity(&self, composed: &Composed<'_>, region: u32, keep: Option<&HashSet<&str>>) -> u128 {
        let pairs = composed.pairs(region);
        match (self.params.mode.unwrap_or_default(), keep) {
            (AirMode::Sides, None) => composed.compose.activity(pairs),
            (AirMode::Sides, Some(keys)) => {
                let mut total = 0;
                composed.compose.scores(pairs, |position, score| {
                    if keys.contains(composed.sides[position as usize].key.as_str()) {
                        total += score;
                    }
                });
                total
            }
            (AirMode::Viewpoint, _) => composed.compose.view_activity(pairs),
        }
    }

    pub fn rank_at(&self, candidates: &[u32], cancelled: &AtomicBool) -> io::Result<AtHourRank> {
        let Some(day) = self.days.len().checked_sub(1) else {
            return Ok(AtHourRank::unranked(NOT_RECORDED));
        };
        if let Some(read) = self.days[day].as_ref().filter(|read| read.hour == self.params.last_hour)
            && let Some(reason) = self.viewpoint_not_known(read.hour)
        {
            return Ok(AtHourRank::unranked(&reason));
        }
        match &self.days[day] {
            Some(read) if read.hour != self.params.last_hour => return Ok(AtHourRank::unranked(NOT_RECORDED)),
            Some(read) if !read.complete => return Ok(AtHourRank::unranked(READ_IN_PART)),
            None => return Ok(AtHourRank::unranked(NOT_RECORDED)),
            Some(_) => {}
        }
        let keep = self.keep();
        let mut active: Vec<(u32, u128)> = Vec::new();
        let mut outside = 0u32;
        let mut theatres_unknown = false;
        self.each(candidates, day..day + 1, cancelled, |at, composed| {
            let Some(composed) = composed else { return };
            for &region in candidates {
                let amount = self.activity(composed, region, keep.as_ref());
                if amount == 0 {
                    continue;
                }
                match self.theatre_reason(at, region) {
                    None => active.push((region, amount)),
                    Some("outside-theatres") => outside += 1,
                    Some(_) => theatres_unknown = true,
                }
            }
        })?;
        if theatres_unknown {
            return Ok(AtHourRank::unranked(THEATRES_NOT_RECORDED));
        }
        active.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        Ok(AtHourRank { regions: active.into_iter().map(|(region, _)| region).collect(), missing: None, outside })
    }

    #[cfg(test)]
    pub fn shown(&self, regions: &[u32], index: &AirIndex, cancelled: &AtomicBool) -> io::Result<Shown> {
        let mut null = super::NullSideResolver;
        self.shown_with_resolver(regions, index, &mut null, cancelled)
    }

    pub(crate) fn shown_with_resolver(&self, regions: &[u32], index: &AirIndex, resolver: &mut dyn SideResolver, cancelled: &AtomicBool) -> io::Result<Shown> {
        let mut dictionary = Dictionary::default();
        let composed = self.compose(regions, index, &mut dictionary, resolver, cancelled)?;
        let hours: Vec<Option<i32>> = self.days.iter().map(|day| day.as_ref().map(|day| day.hour)).collect();
        Ok(finish(composed, &hours, &dictionary.sides, self.params.mode.unwrap_or_default()))
    }

    fn compose(&self, regions: &[u32], index: &AirIndex, dictionary: &mut Dictionary, resolver: &mut dyn SideResolver, cancelled: &AtomicBool) -> io::Result<Composition> {
        let keep = self.keep();
        let mut cells: Vec<Vec<(u32, Option<AirDayCell>)>> = vec![Vec::new(); regions.len()];
        let mut excluded = vec![0u32; self.days.len()];
        let mut viewpoints = vec![DayViewpoint::Keep; self.days.len()];
        self.each(regions, 0..self.days.len(), cancelled, |day, composed| {
            let unknown = composed.and_then(|composed| self.viewpoint_not_known(composed.hour));
            let mut unscored = None;
            for (row, &region) in cells.iter_mut().zip(regions) {
                let cell = composed.map(|composed| match (&unknown, self.theatre_reason(day, region)) {
                    (Some(reason), _) => AirDayCell::Reason { reason: reason.clone() },
                    (None, Some(reason)) => AirDayCell::Reason { reason: reason.into() },
                    (None, None) => {
                        let pairs = composed.pairs(region);
                        let mut make = || day_cell(composed.compose.cell(Some(pairs)), composed, region, keep.as_ref(), &mut |position| {
                            dictionary.index(index, composed.epoch, composed.hour, composed.sides, position, resolver)
                        });
                        if pairs.is_empty() { unscored.get_or_insert_with(make).clone() } else { make() }
                    }
                });
                push_days(row, (1, cell));
            }
            if let Some(composed) = composed {
                if matches!(self.params.mode.unwrap_or_default(), AirMode::Sides) {
                    excluded[day] = composed.compose.excluded() as u32;
                }
                viewpoints[day] = match self.view(composed.sides, composed.hour) {
                    View::Side(Some(position)) => DayViewpoint::Side(dictionary.index(index, composed.epoch, composed.hour, composed.sides, position, resolver)),
                    View::Side(None) if composed.has_roster => DayViewpoint::Clear,
                    _ => DayViewpoint::Keep,
                };
            }
        })?;
        Ok(Composition { cells, excluded, viewpoints })
    }
}

type DayRuns = Vec<(u32, Option<AirDayCell>)>;

fn push_days(row: &mut DayRuns, (count, cell): (u32, Option<AirDayCell>)) {
    match row.last_mut() {
        Some((repeat, held)) if *held == cell => *repeat += count,
        _ => row.push((count, cell)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DayViewpoint {
    Keep,
    Clear,
    Side(u32),
}

struct Composition {
    cells: Vec<DayRuns>,
    excluded: Vec<u32>,
    viewpoints: Vec<DayViewpoint>,
}

fn renumber(cell: &mut AirDayCell, order: &[u32]) {
    let at = |side: &mut u32| *side = order[*side as usize];
    match cell {
        AirDayCell::Reason { .. } => {}
        AirDayCell::Sides(sides) => {
            sides.parts.iter_mut().for_each(|part| at(&mut part.side));
            sides.viewpoints.iter_mut().for_each(|(side, _)| at(side));
            sides.unknown.iter_mut().for_each(at);
            sides.no_air_object.iter_mut().for_each(at);
            if let AirLead::Leading { side, .. } = &mut sides.lead {
                at(side);
            }
        }
        AirDayCell::View { side, .. } => side.iter_mut().for_each(at),
    }
}

fn finish(composition: Composition, hours: &[Option<i32>], sides: &[AirSide], mode: AirMode) -> Shown {
    let Composition { mut cells, excluded, viewpoints } = composition;
    let mut order: Vec<Option<u32>> = vec![None; sides.len()];
    let mut placed: Vec<u32> = Vec::with_capacity(sides.len());
    let mut meet = |side: u32| {
        if order[side as usize].is_none() {
            order[side as usize] = Some(placed.len() as u32);
            placed.push(side);
        }
    };
    let mut latest_by_key: BTreeMap<&str, (i32, u32)> = BTreeMap::new();
    let mut viewpoint = None;
    let mut cursors = vec![(0usize, 0u32); cells.len()];
    for (day, hour) in hours.iter().enumerate() {
        for (row, cursor) in cells.iter().zip(cursors.iter_mut()) {
            let Some((count, cell)) = row.get(cursor.0) else { continue };
            cursor.1 += 1;
            if cursor.1 == *count {
                *cursor = (cursor.0 + 1, 0);
            }
            match cell {
                Some(AirDayCell::Sides(cell)) => {
                    cell.parts.iter().map(|part| part.side).chain(cell.viewpoints.iter().map(|(side, _)| *side)).chain(cell.unknown.iter().copied()).chain(cell.no_air_object.iter().copied()).for_each(&mut meet);
                    if let Some(hour) = *hour {
                        for side in cell.parts.iter().map(|part| part.side).chain(cell.unknown.iter().copied()).chain(cell.no_air_object.iter().copied()) {
                            let key = sides[side as usize].key.as_str();
                            match latest_by_key.get_mut(key) {
                                Some(entry) if hour >= entry.0 => *entry = (hour, side),
                                Some(_) => {}
                                None => {
                                    latest_by_key.insert(key, (hour, side));
                                }
                            }
                        }
                    }
                }
                Some(AirDayCell::View { side: Some(side), .. }) => meet(*side),
                _ => {}
            }
        }
        match viewpoints[day] {
            DayViewpoint::Side(side) => {
                meet(side);
                viewpoint = Some(side);
            }
            DayViewpoint::Clear => viewpoint = None,
            DayViewpoint::Keep => {}
        }
    }
    for side in 0..sides.len() as u32 {
        meet(side);
    }
    let order: Vec<u32> = order.into_iter().map(|at| at.unwrap_or_default()).collect();
    for row in &mut cells {
        for (_, cell) in row.iter_mut() {
            if let Some(cell) = cell {
                renumber(cell, &order);
            }
        }
    }
    let legend = match mode {
        AirMode::Sides => latest_by_key.into_values().map(|(_, side)| order[side as usize]).collect(),
        AirMode::Viewpoint => viewpoint.into_iter().map(|side: u32| order[side as usize]).collect(),
    };
    let last_hour = hours.last().copied().flatten();
    let readouts = cells.iter().map(|runs| readout_of(runs.last().and_then(|(_, cell)| cell.as_ref()), last_hour)).collect();
    Shown { cells, excluded, sides: placed.iter().map(|&side| sides[side as usize].clone()).collect(), legend, viewpoint: viewpoint.map(|side| order[side as usize]), readouts }
}

pub(crate) fn readout_of(cell: Option<&AirDayCell>, hour: Option<i32>) -> AirReadout {
    let Some(as_of_hour) = hour else {
        return AirReadout::NotRecorded { reason: "Not recorded at this date".into() };
    };
    let Some(cell) = cell else {
        return AirReadout::NotRecorded { reason: "Not recorded at this date".into() };
    };
    match cell {
        AirDayCell::Reason { reason } => AirReadout::NotRecorded { reason: reason.clone() },
        AirDayCell::Sides(sides) => match sides.lead {
            AirLead::Unknown => AirReadout::NotRecorded { reason: "A side's air score was not recorded".into() },
            AirLead::NoActivity => AirReadout::NoActivity { as_of_hour },
            AirLead::Contested => AirReadout::Contested { as_of_hour },
            AirLead::Leading { side, share_bp } => AirReadout::Leading { side, share_bp, as_of_hour },
        },
        AirDayCell::View { side, share_bp, .. } => match share_bp {
            Some(share_bp) => AirReadout::Viewpoint { side: *side, share_bp: *share_bp, as_of_hour },
            None => AirReadout::NoActivity { as_of_hour },
        },
    }
}

pub(crate) struct Shown {
    pub cells: Vec<Vec<(u32, Option<AirDayCell>)>>,
    pub excluded: Vec<u32>,
    pub sides: Vec<AirSide>,
    pub legend: Vec<u32>,
    pub viewpoint: Option<u32>,
    pub readouts: Vec<AirReadout>,
}

#[derive(Default)]
struct Dictionary {
    sides: Vec<AirSide>,
    day: Option<(usize, i32)>,
    at: Vec<Option<u32>>,
}

impl Dictionary {
    fn index(&mut self, index: &AirIndex, epoch: usize, hour: i32, sides: &[AssignedSide], position: u32, resolver: &mut dyn SideResolver) -> u32 {
        if self.day != Some((epoch, hour)) {
            self.day = Some((epoch, hour));
            self.at.clear();
            self.at.resize(sides.len(), None);
        }
        let held = &mut self.at[position as usize];
        if let Some(at) = *held {
            return at;
        }
        let side = side_of(index, &sides[position as usize], hour, resolver);
        let at = match self.sides.iter().position(|held| *held == side) {
            Some(at) => at as u32,
            None => {
                self.sides.push(side);
                (self.sides.len() - 1) as u32
            }
        };
        *held = Some(at);
        at
    }
}

fn find<'p>(pairs: &'p [Pair], tag: &str) -> Option<&'p Pair> {
    pairs.binary_search_by(|held| held.tag.as_str().cmp(tag)).ok().map(|at| &pairs[at])
}

fn day_cell(cell: Cell, composed: &Composed<'_>, region: u32, keep: Option<&HashSet<&str>>, place: &mut dyn FnMut(u32) -> u32) -> AirDayCell {
    let pairs = composed.pairs(region);
    let kept = |position: u32| keep.is_none_or(|keys| keys.contains(composed.sides[position as usize].key.as_str()));
    match cell {
        Cell::Reason(reason) => AirDayCell::Reason { reason: reason.to_owned() },
        Cell::Sides(cell) => AirDayCell::Sides(AirDaySides::new(
            cell.parts
                .iter()
                .filter(|(position, ..)| kept(*position))
                .map(|(position, tag, _)| AirDayPart { side: place(*position), tag: tag.clone(), friendly: find(pairs, tag).map_or(0, |pair| pair.friendly).to_string() })
                .collect(),
            cell.viewpoints.iter().filter(|(position, _)| kept(*position)).map(|(position, tag)| (place(*position), tag.clone())).collect(),
            cell.unknown.iter().filter(|position| kept(**position)).map(|position| place(*position)).collect(),
            cell.no_air_object.iter().filter(|position| kept(**position)).map(|position| place(*position)).collect(),
            keep.is_some(),
        )),
        Cell::View { side, leader, row } => {
            let read = row.and(leader.as_deref()).and_then(|tag| find(pairs, tag));
            let (friendly, enemy) = (read.map_or(0, |pair| pair.friendly).to_string(), read.map_or(0, |pair| pair.enemy).to_string());
            AirDayCell::View { side: side.map(&mut *place), share_bp: view_share(&friendly, &enemy), friendly, enemy, leader }
        }
    }
}

struct Part {
    scores: ScoreCharts,
    regions: HashMap<u32, Vec<usize>>,
}

enum ScoreCharts {
    Samples { first_day: i32, values: lanes::ValueSamples<2> },
    Charts(Box<FallbackCharts>),
}

struct FallbackCharts {
    friendly: Chart,
    enemy: Chart,
    enemy_of: Vec<Option<usize>>,
}

impl ScoreCharts {
    fn keys(&self) -> &[u128] {
        match self {
            Self::Samples { values, .. } => &values.keys,
            Self::Charts(charts) => &charts.friendly.keys,
        }
    }

    fn scores(&self, at: usize, day: i32, hour: i32) -> Option<(i64, i64)> {
        let (friendly, enemy) = match self {
            Self::Samples { first_day, values } => {
                let [friendly, enemy] = values.at(at, (day - first_day) as usize);
                (friendly, enemy)
            }
            Self::Charts(charts) => (
                at_end(&charts.friendly, at, day, hour),
                charts.enemy_of[at].and_then(|at| at_end(&charts.enemy, at, day, hour)),
            ),
        };
        Some((friendly?, enemy.unwrap_or(0)))
    }
}

fn at_end(chart: &Chart, at: usize, day: i32, hour: i32) -> Option<i64> {
    let bin = (i64::from(day) * i64::from(DAY) - chart.first_bin_hour).div_euclid(i64::from(DAY));
    let bin = chart.values(at).get(usize::try_from(bin).ok()?)?;
    (bin.hours > 0 && bin.last_bucket == hour.div_euclid(BUCKET)).then_some(bin.last)
}

#[derive(Clone, Copy)]
struct DayAt {
    hour: i32,
    part: usize,
}

type DayRows = (Vec<RaidAirScoreRow>, bool, Option<Arc<Vec<CountryLinkRow>>>);

struct Charted<'p> {
    parts: &'p [Part],
    days: &'p [Option<DayAt>],
    first_day: i32,
}

impl Charted<'_> {
    fn row(part: &Part, at: usize, day: i32, hour: i32) -> Option<(u32, u32, i64, i64)> {
        let key = part.scores.keys()[at];
        let (friendly, enemy) = part.scores.scores(at, day, hour)?;
        Some(((key >> 32) as u32, key as u32, friendly, enemy))
    }

    fn witnesses(&self, day: usize) -> Vec<ScoreWitness> {
        let Some(read) = self.days[day] else { return Vec::new() };
        let part = &self.parts[read.part];
        let mut out: Vec<ScoreWitness> = Vec::new();
        for at in 0..part.scores.keys().len() {
            let Some(row) = Self::row(part, at, self.first_day + day as i32, read.hour) else { continue };
            let witness = ScoreWitness::of(row);
            match out.last_mut() {
                Some(held) if held.country == witness.country => held.invalid |= witness.invalid,
                _ => out.push(witness),
            }
        }
        out
    }
}

impl RegionRows for Charted<'_> {
    fn rows(&self, day: usize, region: u32, omit_neutral: bool, out: &mut Vec<ScoreReading>) {
        let Some(read) = self.days[day] else { return };
        let part = &self.parts[read.part];
        for &at in part.regions.get(&region).into_iter().flatten() {
            if let Some(row) = Self::row(part, at, self.first_day + day as i32, read.hour)
                && (!omit_neutral || row.2 != 0 || row.3 != 0)
            {
                out.push(row);
            }
        }
    }
}

fn score_source(measure: &str) -> io::Result<u32> {
    let series = dashboard_declare::series(SERIES).ok_or_else(|| dashboard_core::invalid("The air scores series is not declared"))?;
    let measure = series.measure(measure).ok_or_else(|| dashboard_core::invalid("The air scores series has no such measure"))?;
    dashboard_declare::summary_id(TableId::RaidAirScores, measure)
}

fn part(query: &Query<'_>, stretch: &Stretch) -> io::Result<Part> {
    let ids = [score_source("friendly")?, score_source("enemy")?];
    let recording = query.replay.recording();
    let table = TableId::RaidAirScores;
    let first_day = stretch.first.div_euclid(DAY);
    let hours: Vec<i32> = (first_day..=stretch.last.div_euclid(DAY))
        .map(|day| stretch.last.min(day * DAY + DAY - 1)).collect();
    let samples = dashboard_query::cost::storage(|| lanes::value_samples(recording, stretch.run, table, ids, stretch.first, stretch.last, &hours));
    let scores = match samples {
        Ok(Some(values)) => ScoreCharts::Samples { first_day, values },
        _ => {
            let chart = |source| dashboard_query::cost::storage(|| lanes::chart_at(recording, stretch.run, table, source, None, stretch.first, stretch.last, 0, i64::from(DAY)));
            let friendly = chart(ids[0])?;
            let enemy = chart(ids[1])?;
            let enemy_at: HashMap<u128, usize> = enemy.keys.iter().enumerate().map(|(at, &key)| (key, at)).collect();
            let enemy_of = friendly.keys.iter().map(|key| enemy_at.get(key).copied()).collect();
            ScoreCharts::Charts(Box::new(FallbackCharts { friendly, enemy, enemy_of }))
        }
    };
    let mut regions: HashMap<u32, Vec<usize>> = HashMap::new();
    for (at, &key) in scores.keys().iter().enumerate() {
        regions.entry(key as u32).or_default().push(at);
    }
    Ok(Part { scores, regions })
}

struct Links {
    runs: Vec<(u32, i32, i32, u32)>,
    cuts: Vec<i32>,
}

fn links(query: &Query<'_>, stretch: &Stretch) -> Option<Links> {
    let slot = dashboard_declare::field(TableId::CountryLinks, "canonical_slot").ok()?;
    let history = dashboard_query::cost::storage(|| lanes::history(query.replay.recording(), stretch.run, TableId::CountryLinks, &[slot], lanes::Keys::All, stretch.first, stretch.last)).ok()?;
    let mut runs = Vec::new();
    let mut cuts = BTreeSet::new();
    for (key, held) in history.runs(slot)? {
        for (first, last, cell) in held {
            if let Some(lanes::Cell::Number(slot)) = cell {
                runs.push((key as u32, first, last, slot as u32));
                cuts.insert(first);
                cuts.insert(last.saturating_add(1));
            }
        }
    }
    Some(Links { runs, cuts: cuts.into_iter().collect() })
}

impl Links {
    fn at(&self, hour: i32) -> Vec<CountryLinkRow> {
        let mut out: Vec<CountryLinkRow> = self.runs.iter().filter(|(_, first, last, _)| *first <= hour && hour <= *last).map(|&(id, _, _, slot)| CountryLinkRow { id, canonical_slot: slot }).collect();
        out.sort_by_key(|link| link.id);
        out
    }
}

fn theatre_ranges(theatres: impl IntoIterator<Item = u64>) -> Vec<(u128, u128)> {
    theatres.into_iter().map(|id| {
        let first = u128::from(id) << 32;
        (first, first | u128::from(u32::MAX))
    }).collect()
}

fn bucket_end(hour: i32) -> i32 {
    hour.saturating_add(BUCKET - 1 - hour.rem_euclid(BUCKET))
}

fn theatres_in(query: &Query<'_>, run: u32, first: i32, last: i32, theatres: &[u64]) -> Option<(Vec<(i32, i32)>, Vec<(u32, i32, i32)>)> {
    let table = TableId::AirTheatreRegions;
    let recording = query.replay.recording();
    let ranges = theatre_ranges(theatres.iter().copied());
    let column = dashboard_declare::field(table, "wings").ok()?;
    let read = dashboard_query::cost::storage(|| lanes::reads(recording, run, table, first, last)).ok()?;
    let history = dashboard_query::cost::storage(|| lanes::history(recording, run, table, &[column], lanes::Keys::Ranges(&ranges), first, last)).ok()?;
    let runs = history.runs(column)?.into_iter().flat_map(|(key, runs)| runs.into_iter().filter(|run| run.2.is_some()).map(move |(first, last, _)| (key as u32, first, last))).collect();
    Some((read, runs))
}

fn theatre_days(query: &Query<'_>, stretches: &[Stretch], days: &[Option<DayRead>], at: &[Option<DayAt>], ids: &[String]) -> Vec<Option<Result<HashSet<u32>, ()>>> {
    let theatres: Vec<u64> = ids.iter().filter_map(|id| id.parse().ok()).collect::<BTreeSet<u64>>().into_iter().collect();
    let held: Vec<Option<(Vec<(i32, i32)>, Vec<(u32, i32, i32)>)>> = stretches.iter().map(|stretch| theatres_in(query, stretch.run, stretch.first, stretch.last, &theatres)).collect();
    days.iter()
        .zip(at)
        .map(|(read, at)| {
            let (read, at) = (read.as_ref()?, at.as_ref()?);
            Some(match &held[at.part] {
                Some((reads, runs)) if reads.iter().any(|(first, last)| *first <= read.hour && read.hour <= *last) => {
                    Ok(runs.iter().filter(|(_, first, last)| *first <= read.hour && read.hour <= *last).map(|(region, ..)| *region).collect())
                }
                _ => Err(()),
            })
        })
        .collect()
}

struct Window {
    first_day: i32,
    days: Vec<Option<DayAt>>,
    parts: Vec<Part>,
    at_hours: HashMap<usize, DayRows>,
    reads: Vec<Option<DayRead>>,
    theatres: Option<Vec<Option<Result<HashSet<u32>, ()>>>>,
    unread: Vec<(usize, i32, String)>,
    truncated: Vec<(usize, i32, String)>,
}

impl Window {
    fn charted(&self) -> Charted<'_> {
        Charted { parts: &self.parts, days: &self.days, first_day: self.first_day }
    }

    fn candidates(&self) -> BTreeSet<u32> {
        self.parts.iter().flat_map(|part| part.regions.keys().copied()).chain(self.at_hours.values().flat_map(|(rows, ..)| rows.iter().map(|row| row.region))).collect()
    }
}

fn day_span(view_first: i32, view_last: i32) -> io::Result<(i32, i32, usize)> {
    let first_day = view_first.div_euclid(DAY);
    let first_hour = first_day.checked_mul(DAY).ok_or_else(|| dashboard_core::invalid("Air timeline start is outside the calendar range"))?;
    let count = (i64::from(view_last.div_euclid(DAY)) - i64::from(first_day) + 1) as usize;
    if count.saturating_mul(2).saturating_sub(1) > MAX_PRODUCT_REPLY_BYTES {
        return Err(dashboard_core::refused("The air timeline's days pass the reply budget: choose a shorter range"));
    }
    Ok((first_day, first_hour, count))
}

fn window(query: &Query<'_>, params: &AirTimelineParams, view_first: i32, view_last: i32, current: Option<&DecodedFrame>, cancelled: &AtomicBool) -> io::Result<Window> {
    let (first_day, first_hour, count) = day_span(view_first, view_last)?;
    let stretches: Vec<Stretch> = query.timeline.within(first_hour, view_last).collect();
    let mut days: Vec<Option<DayAt>> = vec![None; count];
    for (at, stretch) in stretches.iter().enumerate() {
        for day in stretch.first.div_euclid(DAY)..=stretch.last.div_euclid(DAY) {
            days[(day - first_day) as usize] = Some(DayAt { hour: stretch.last.min(day * DAY + DAY - 1), part: at });
        }
    }
    dashboard_text::metadata::check_cancel(cancelled)?;

    let recording = query.replay.recording();
    let status_runs: Vec<(Vec<replay_lanes::lanes::StatusRun>, HashMap<u32, String>)> = stretches
        .iter()
        .map(|stretch| {
            let held = dashboard_query::cost::storage(|| replay_lanes::lanes::statuses(recording, stretch.run, TableId::RaidAirScores, stretch.first, stretch.last))?;
            let reasons = dashboard_query::cost::storage(|| replay_lanes::lanes::status_reasons(recording, stretch.run, TableId::RaidAirScores, &held))?;
            Ok((held, reasons))
        })
        .collect::<io::Result<_>>()?;
    let mut at_hours: HashMap<usize, DayRows> = HashMap::new();
    let mut unread: HashSet<usize> = HashSet::new();
    let mut unread_notes: Vec<(usize, i32, String)> = Vec::new();
    let mut truncated_notes: Vec<(usize, i32, String)> = Vec::new();
    for (at, read) in days.iter().enumerate() {
        let Some(read) = read else { continue };
        let (runs, reasons) = &status_runs[read.part];
        let bucket_start = read.hour - read.hour.rem_euclid(BUCKET);
        let needs_exact = match runs.iter().find(|run| run.first <= read.hour && read.hour <= run.last) {
            Some(run) => match crate::products::status_rows(run.status, reasons, query.replay.capture_mode).into_rows(TableId::RaidAirScores, read.hour) {
                Ok(((), None)) => runs.iter().any(|run| {
                    run.first <= read.hour
                        && run.last >= bucket_start
                        && !replay_recording::columnar_frames::complete(run.status)
                }),
                Ok(((), Some(_))) => true,
                Err(why) => {
                    unread_notes.push((at, read.hour, why));
                    unread.insert(at);
                    continue;
                }
            },
            None => false,
        };
        if !needs_exact && (read.hour != stretches[read.part].last || read.hour == bucket_end(read.hour)) {
            continue;
        }
        let reads = [Read::all(TableId::RaidAirScores), Read::all(TableId::CountryLinks)];
        let exact;
        let frame = if let Some(frame) = current.filter(|frame| frame.hour == read.hour) { frame } else {
            exact = at_hour::frame_with(query, read.hour, &reads, AirSuperiorityAt::columns, "Air superiority")?;
            &exact
        };
        match dashboard_text::metadata::recorded_rows::<tables::RaidAirScores>(frame)?.into_rows(TableId::RaidAirScores, read.hour) {
            Ok((rows, incomplete)) => {
                let complete = incomplete.is_none();
                if let Some(why) = incomplete {
                    truncated_notes.push((at, read.hour, why));
                }
                let links = frame.complete::<tables::CountryLinks>().ok().map(|links| Arc::new(links.to_vec()));
                at_hours.insert(at, (rows.to_vec(), complete, links));
            }
            Err(why) => {
                unread_notes.push((at, read.hour, why));
                unread.insert(at);
            }
        }
    }
    let exact_day = count == 1 && params.every != Some(true) && at_hours.contains_key(&0);
    let (parts, links) = if exact_day {
        (Vec::new(), Vec::new())
    } else {
        let parts = stretches.par_iter().map(|stretch| part(query, stretch)).collect::<io::Result<Vec<_>>>().map_err(|error| dashboard_core::refused(format!("Air scores are not summarized in this recording: {error}")))?;
        let links = stretches.par_iter().map(|stretch| links(query, stretch)).collect();
        (parts, links)
    };
    let charted = Charted { parts: &parts, days: &days, first_day };
    let mut held_links: HashMap<(usize, usize), Arc<Vec<CountryLinkRow>>> = HashMap::new();
    let mut reads: Vec<Option<DayRead>> = Vec::with_capacity(count);
    for (at, day) in days.iter().enumerate() {
        let Some(day) = day else {
            reads.push(None);
            continue;
        };
        if let Some((rows, complete, links)) = at_hours.get(&at) {
            reads.push(Some(DayRead { hour: day.hour, sample: ScoreSample::Exact(rows.iter().map(score_reading).collect()), complete: *complete, links: links.clone() }));
            continue;
        }
        if unread.contains(&at) {
            reads.push(None);
            continue;
        }
        let complete = status_runs[day.part]
            .0
            .iter()
            .any(|run| replay_recording::columnar_frames::complete(run.status) && run.first <= day.hour && day.hour <= run.last);
        let links = links[day.part].as_ref().map(|links| {
            let cut = links.cuts.partition_point(|cut| *cut <= day.hour);
            Arc::clone(held_links.entry((day.part, cut)).or_insert_with(|| Arc::new(links.at(day.hour))))
        });
        reads.push(Some(DayRead { hour: day.hour, sample: ScoreSample::Summary(charted.witnesses(at)), complete, links }));
    }
    dashboard_text::metadata::check_cancel(cancelled)?;
    let theatres = params.theatres.as_deref().filter(|ids| !ids.is_empty()).map(|ids| theatre_days(query, &stretches, &reads, &days, ids));
    Ok(Window { first_day, days, parts, at_hours, reads, theatres, unread: unread_notes, truncated: truncated_notes })
}

struct AirHistory {
    through: i32,
    hours: Vec<Option<i32>>,
    excluded: Vec<u32>,
    viewpoints: Vec<DayViewpoint>,
    sides: Vec<AirSide>,
    regions: Vec<(u32, DayRuns)>,
    absent: DayRuns,
    unread: Vec<(usize, i32, String)>,
    truncated: Vec<(usize, i32, String)>,
}

impl AirHistory {
    fn read(query: &Query<'_>, index: &AirIndex, params: &AirTimelineParams, resolver: &mut dyn SideResolver, cancelled: &AtomicBool) -> io::Result<Self> {
        let window = window(query, params, params.first_hour, params.last_hour, None, cancelled)?;
        let mut regions: Vec<u32> = window.candidates().into_iter().collect();
        regions.push(ABSENT);
        let charted = window.charted();
        let days = Days { index, holders: &query.holders, days: &window.reads, rows: &charted, params, theatres: window.theatres.as_deref() };
        let mut dictionary = Dictionary::default();
        let Composition { mut cells, excluded, viewpoints } = days.compose(&regions, index, &mut dictionary, resolver, cancelled)?;
        let absent = cells.pop().unwrap_or_default();
        regions.pop();
        Ok(Self {
            through: params.last_hour,
            hours: window.reads.iter().map(|read| read.as_ref().map(|read| read.hour)).collect(),
            excluded,
            viewpoints,
            sides: dictionary.sides,
            regions: regions.into_iter().zip(cells).collect(),
            absent,
            unread: window.unread,
            truncated: window.truncated,
        })
    }

    fn retained_bytes(&self) -> usize {
        let notices = |values: &Vec<(usize, i32, String)>| {
            vec_bytes(values) + values.iter().map(|(_, _, text)| text.capacity()).sum::<usize>()
        };
        size_of::<Self>() + 2 * size_of::<usize>()
            + vec_bytes(&self.hours) + vec_bytes(&self.excluded) + vec_bytes(&self.viewpoints)
            + vec_bytes(&self.regions) + self.regions.iter().map(|(_, runs)| runs_bytes(runs)).sum::<usize>()
            + runs_bytes(&self.absent) + notices(&self.unread) + notices(&self.truncated)
            + vec_bytes(&self.sides) + self.sides.iter().map(side_bytes).sum::<usize>()
    }
}

fn vec_bytes<T>(values: &Vec<T>) -> usize {
    values.capacity() * size_of::<T>()
}

fn runs_bytes(runs: &DayRuns) -> usize {
    vec_bytes(runs) + runs.iter().filter_map(|(_, cell)| cell.as_ref()).map(|cell| match cell {
        AirDayCell::Reason { reason } => reason.capacity(),
        AirDayCell::View { leader, friendly, enemy, .. } => leader.as_ref().map_or(0, String::capacity) + friendly.capacity() + enemy.capacity(),
        AirDayCell::Sides(sides) => {
            vec_bytes(&sides.parts) + sides.parts.iter().map(|part| part.tag.capacity() + part.friendly.capacity()).sum::<usize>()
                + vec_bytes(&sides.viewpoints) + sides.viewpoints.iter().map(|(_, tag)| tag.capacity()).sum::<usize>()
                + vec_bytes(&sides.unknown) + vec_bytes(&sides.no_air_object)
        }
    }).sum::<usize>()
}

fn side_bytes(side: &AirSide) -> usize {
    side.key.capacity()
        + [&side.faction, &side.colour_faction, &side.tag, &side.leader, &side.color_missing, &side.name, &side.name_missing]
            .into_iter().filter_map(Option::as_ref).map(String::capacity).sum::<usize>()
        + vec_bytes(&side.factions) + side.factions.iter().map(String::capacity).sum::<usize>()
        + side.anchor.as_ref().map_or(0, |anchor| anchor.tag.capacity())
}

const HISTORY_BYTES: usize = 16 * 1024 * 1024;
const HISTORY_ENTRIES: usize = 64;

struct HeldHistories {
    entries: VecDeque<RetainedHistory>,
    bytes: usize,
}

impl Default for HeldHistories {
    fn default() -> Self {
        let entries = VecDeque::with_capacity(HISTORY_ENTRIES);
        let bytes = size_of::<Self>() + entries.capacity() * size_of::<RetainedHistory>();
        Self { entries, bytes }
    }
}

type ContentGeneration = Option<Arc<content_reader_layers::ResolvedContent>>;

struct RetainedHistory {
    branch: u64,
    key: String,
    history: Arc<AirHistory>,
    generation: Option<Weak<content_reader_layers::ResolvedContent>>,
    bytes: usize,
}

impl RetainedHistory {
    fn new(branch: u64, key: String, history: Arc<AirHistory>, generation: &ContentGeneration) -> Self {
        let generation_bytes = generation.as_ref().map_or(0, |_| size_of::<content_reader_layers::ResolvedContent>() + 2 * size_of::<usize>());
        let bytes = key.capacity() + history.retained_bytes() + generation_bytes;
        Self { branch, key, history, generation: generation.as_ref().map(Arc::downgrade), bytes }
    }
}

impl HeldHistories {
    fn get(&mut self, branch: u64, key: &str, last: i32, generation: &ContentGeneration) -> Option<Arc<AirHistory>> {
        let at = self.entries.iter().position(|entry| entry.branch == branch && entry.key == key && entry.history.through == last)?;
        let RetainedHistory { history, generation: built, .. } = &self.entries[at];
        match (built.as_ref(), generation.as_ref()) {
            (None, None) => {}
            (Some(built), Some(generation)) if Weak::ptr_eq(built, &Arc::downgrade(generation)) => {}
            _ => return None,
        }
        let found = Arc::clone(history);
        let entry = self.entries.remove(at).expect("retained history");
        self.entries.push_front(entry);
        Some(found)
    }

    fn keep(&mut self, entry: RetainedHistory) {
        let bytes = entry.bytes;
        let index_bytes = size_of::<Self>() + self.entries.capacity() * size_of::<RetainedHistory>();
        if bytes > HISTORY_BYTES - index_bytes {
            return;
        }
        if let Some(at) = self.entries.iter().position(|held| held.branch == entry.branch && held.key == entry.key) {
            self.bytes -= self.entries.remove(at).expect("replaced history").bytes;
        }
        while self.bytes > HISTORY_BYTES - bytes || self.entries.len() == HISTORY_ENTRIES {
            self.bytes -= self.entries.pop_back().expect("oldest history").bytes;
        }
        self.entries.push_front(entry);
        self.bytes += bytes;
    }
}

fn history(source: &Source, query: &Query<'_>, index: &AirIndex, params: &AirTimelineParams, load: &LoadContext, warnings: &mut Vec<String>, cancelled: &AtomicBool) -> io::Result<Arc<AirHistory>> {
    let (first, last) = (params.first_hour, params.last_hour);
    let bound_generation = || load.content.as_ref().and_then(|options| source.bound_content(&options.options));
    let generation = bound_generation();
    let mut resolver = RecordedSideResolver::new(source, query, load, cancelled, warnings)?;
    let cacheable = || load.content.is_none() || generation.as_ref().zip(bound_generation()).is_some_and(|(before, after)| Arc::ptr_eq(before, &after));
    let content = load.content.as_ref().map(|options| (dashboard_base::content::content_key(Some(options)), options.presentation.identity().clone()));
    let key = format!("{}|{:?}|{:?}|{:?}|{:?}|{:?}|{content:?}", first.div_euclid(DAY), params.mode, params.viewpoint, params.viewpoint_country, params.sides, params.theatres);
    let state = source.state::<HeldHistories>();
    let branch = query.timeline.id;
    if cacheable() && let Some(held) = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(branch, &key, last, &generation) {
        return Ok(held);
    }
    let history = Arc::new(AirHistory::read(query, index, params, &mut resolver, cancelled)?);
    if cacheable() {
        let entry = RetainedHistory::new(branch, key, Arc::clone(&history), &generation);
        state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keep(entry);
    }
    Ok(history)
}

fn unread_warnings(unread: &[(usize, i32, String)], count: usize) -> Vec<String> {
    unread
        .iter()
        .map(|(at, hour, error)| match at + 1 == count {
            true => format!("Air scores are not recorded at the view's last hour: {error}"),
            false => format!("Air scores are not recorded at hour {hour}: {error}"),
        })
        .collect()
}

fn truncated_warnings(truncated: &[(usize, i32, String)], count: usize) -> Vec<String> {
    truncated
        .iter()
        .map(|(at, hour, error)| match at + 1 == count {
            true => format!("Air scores were read only in part at the view's last hour: {error}"),
            false => format!("Air scores were read only in part at hour {hour}: {error}"),
        })
        .collect()
}

fn timeline(source: &Source, params: &AirTimelineParams, load: &LoadContext, current: Option<&DecodedFrame>, cancelled: &AtomicBool) -> io::Result<AirTimelineReply> {
    let branch = params.branch_id.parse::<u64>().map_err(|_| dashboard_core::invalid("Invalid air branch"))?;
    let query = dashboard_base::queries::query(source, branch)?;
    let index = index::index(source, branch).map_err(|error| dashboard_core::refused(format!("Air sides are not known: {error}")))?;
    dashboard_text::metadata::check_cancel(cancelled)?;
    let (view_first, view_last) = (params.first_hour, params.last_hour);
    let names = names(source, load);
    let mut warnings = names.warnings.clone();
    let (_, first_hour, _) = day_span(view_first, view_last)?;
    let gaps: Vec<HourSpan> = query
        .timeline
        .unheld
        .iter()
        .filter_map(|gap| {
            let a = gap.first.max(first_hour);
            let b = gap.last.min(view_last);
            (a <= b).then_some(HourSpan { first_hour: a, last_hour: b })
        })
        .collect();
    let pinned_set: HashSet<u32> = params.pinned_regions.iter().flatten().copied().collect();
    let hidden_set: HashSet<u32> = params.hidden_regions.iter().flatten().copied().collect();
    let pinned_list: Vec<u32> = {
        let mut seen = HashSet::new();
        params.pinned_regions.iter().flatten().copied().filter(|id| seen.insert(*id)).collect()
    };
    let named = |regions: &[u32], cells: Vec<Vec<(u32, Option<AirDayCell>)>>, readouts: Vec<Option<AirReadout>>| -> Vec<AirTimelineRow> {
        regions
            .iter()
            .zip(cells.into_iter().chain(std::iter::repeat_with(Vec::new)))
            .zip(readouts.into_iter().chain(std::iter::repeat(None)))
            .map(|((&region, cells), readout)| {
                let (name, name_missing) = region_name(&names, region);
                let pinned = pinned_set.contains(&region);
                AirTimelineRow { region, name, name_missing, pinned, readout, cells }
            })
            .collect()
    };
    let every = params.every == Some(true);
    let mut rank_missing = None;
    let mut filtered = (0u32, 0u32);
    let mut active_unlisted = ActiveRegions::default();
    let mut resolved = Vec::new();
    let (shown, mut cells, days) = if every {
        let history = history(source, &query, &index, params, load, &mut resolved, cancelled)?;
        warnings.extend(unread_warnings(&history.unread, history.hours.len()));
        warnings.extend(truncated_warnings(&history.truncated, history.hours.len()));
        let mut shown: Vec<u32> = history.regions.iter().map(|(region, _)| *region).collect();
        shown.push(ABSENT);
        let cells = history.regions.iter().map(|(_, cells)| cells.clone()).chain([history.absent.clone()]).collect();
        let composition = Composition { cells, excluded: history.excluded.clone(), viewpoints: history.viewpoints.clone() };
        let cells = finish(composition, &history.hours, &history.sides, params.mode.unwrap_or_default());
        (shown, cells, history.hours.clone())
    } else {
        let shown_window = window(&query, params, view_first, view_last, current, cancelled)?;
        warnings.extend(unread_warnings(&shown_window.unread, shown_window.reads.len()));
        warnings.extend(truncated_warnings(&shown_window.truncated, shown_window.reads.len()));
        let charted = shown_window.charted();
        let composer = Days { index: &index, holders: &query.holders, days: &shown_window.reads, rows: &charted, params, theatres: shown_window.theatres.as_deref() };
        let candidates: Vec<u32> = shown_window.candidates().into_iter().filter(|region| !pinned_set.contains(region)).collect();
        let ranked = composer.rank_at(&candidates, cancelled)?;
        filtered = (ranked.regions.iter().filter(|region| hidden_set.contains(region)).count() as u32, ranked.outside);
        let last_day_note = |notes: &[(usize, i32, String)]| {
            notes
                .iter()
                .rev()
                .find(|(at, _, _)| *at + 1 == shown_window.reads.len())
                .map(|(_, _, reason)| format!("{reason}; the most active regions are not known"))
        };
        rank_missing = last_day_note(&shown_window.unread)
            .or_else(|| last_day_note(&shown_window.truncated))
            .or(ranked.missing);
        let chosen = automatic(ranked.regions, &hidden_set, params.top.unwrap_or(TOP), rank_missing.clone());
        active_unlisted = chosen.active_unlisted;
        let mut shown = pinned_list;
        shown.extend(chosen.listed);
        let mut resolver = RecordedSideResolver::new(source, &query, load, cancelled, &mut resolved)?;
        let cells = composer.shown_with_resolver(&shown, &index, &mut resolver, cancelled)?;
        (shown, cells, shown_window.reads.iter().map(|read| read.as_ref().map(|read| read.hour)).collect())
    };
    warnings.extend(resolved);
    let absent = every.then(|| cells.cells.pop().unwrap_or_default());
    if every {
        cells.readouts.pop();
    }
    let shown = &shown[..cells.cells.len()];
    let rows = named(shown, cells.cells, cells.readouts.into_iter().map(Some).collect());
    let empty = no_regions(every || !rows.is_empty(), rank_missing.as_deref(), filtered.0, filtered.1);
    Ok(AirTimelineReply {
        first_hour,
        last_hour: view_last,
        day_hours: DAY,
        days,
        excluded: cells.excluded,
        sides: cells.sides,
        legend: cells.legend,
        viewpoint: cells.viewpoint,
        gaps,
        rows,
        rank_missing,
        empty,
        active_unlisted,
        absent,
        scale: SCALE,
        bad_below: BAD_BELOW,
        good_above: GOOD_ABOVE,
        warnings,
    })
}

pub struct AirSuperiorityTimeline;

impl Product for AirSuperiorityTimeline {
    const KEY: &'static str = "air-superiority-timeline";
    const CONTENT_DEPENDENT: bool = true;
    type Params = AirTimelineParams;
    const FIELDS: dashboard_base::products::Fields = dashboard_base::fields![branchId, firstHour: Start, lastHour: End, every, mode, viewpoint, viewpointCountry, sides, pinnedRegions, hiddenRegions, theatres, top, "pinnedRegions[]", "hiddenRegions[]"];
    type Reply = AirTimelineReply;

    #[cfg(any(test, feature = "export-types"))]
    fn types() -> Vec<String> {
        vec![AirTimelineParams::decl(), AirTimelineReply::decl(), AirTimelineRow::decl(), AirDayCell::decl(), AirDaySides::decl(), AirLead::decl(), AirDayPart::decl(), AirReadout::decl(), ActiveRegions::decl(), HourSpan::decl()]
    }

    fn validate(params: &Self::Params) -> Result<(), &'static str> {
        params.validate()
    }

    fn load(source: &Source, params: &Self::Params, context: &LoadContext, cancelled: &AtomicBool) -> io::Result<Self::Reply> {
        timeline(source, params, context, None, cancelled)
    }
}
