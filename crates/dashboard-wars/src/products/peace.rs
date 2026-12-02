
use dashboard_world::products::holder_tags::{HolderTags, Identity};
use dashboard_base::{Source, span::HourSpan};
use dashboard_query::{Query, identity::Holder, log, read};
use replay_data::rows::{PeaceConferenceSpanRow, PeaceOutcomeRow, PeaceSettlementRow, TableId, tables};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
    sync::atomic::AtomicBool,
};

#[cfg(test)]
mod tests;

fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub mod tail;

pub use game_model::peace::{
    Outcome, PeaceCaptured, PeaceCapturedAction, PeaceCapturedSubject, PeaceCapturedTransfer, PeaceChange, PeaceDates, PeaceDeal, PeaceGovernment, PeaceItem,
    PeaceObservation, PeaceReleasedState, PeaceTransferCountry, PeaceTransferredState, PeaceWarning, deal_hour, deal_known_at,
};

const _: () = assert!(
    game_model::peace::OBSERVATION_RECORDED == PeaceOutcomeRow::RECORDED
        && game_model::peace::OBSERVATION_NOT_RECORDED == PeaceOutcomeRow::NOT_RECORDED
        && game_model::peace::OBSERVATION_UNKNOWN == PeaceOutcomeRow::UNKNOWN
        && game_model::peace::CHANGE_TRANSFER == PeaceOutcomeRow::TRANSFER
        && game_model::peace::CHANGE_NEW_SUBJECT == PeaceOutcomeRow::NEW_SUBJECT
        && game_model::peace::CHANGE_GOVERNMENT == PeaceOutcomeRow::GOVERNMENT
        && game_model::peace::CHANGE_RELEASED == PeaceOutcomeRow::RELEASED
        && game_model::peace::COMPARISON_WAITING == PeaceConferenceSpanRow::WAITING
        && game_model::peace::COMPARISON_COMPARED == PeaceConferenceSpanRow::COMPARED
        && game_model::peace::COMPARISON_NO_BEFORE == PeaceConferenceSpanRow::NO_BEFORE
        && game_model::peace::COMPARISON_OVERLAPPED == PeaceConferenceSpanRow::OVERLAPPED
);

#[derive(Clone, Debug, PartialEq, Default)]
pub struct PeaceUnobserved {
    pub settlements: Vec<HourSpan>,
    pub ownership: Vec<HourSpan>,
}

#[derive(Clone, Debug)]
pub struct Settled {
    pub publication_hour: i32,
    pub row: PeaceSettlementRow,
}

#[derive(Default)]
pub struct Joins {
    pub holders: HolderTags,
    pub raw: HashMap<(u32, i32), (Identity, String)>,
    pub subjects: HashMap<(Identity, Identity, i32), (i32, Option<String>)>,
    pub governments: HashMap<(Identity, i32), PeaceGovernment>,
}

impl game_model::peace::Joins for Joins {
    fn tag_at(&self, identity: Identity, hour: i32) -> Option<&str> {
        self.holders.tag_at(identity, hour)
    }

    fn raw(&self, raw: u32, hour: i32) -> Option<(Identity, &str)> {
        self.raw.get(&(raw, hour)).map(|(identity, tag)| (*identity, tag.as_str()))
    }

    fn subject(&self, overlord: Identity, subject: Identity, hour: i32) -> Option<&(i32, Option<String>)> {
        self.subjects.get(&(overlord, subject, hour))
    }

    fn government(&self, country: Identity, hour: i32) -> Option<&PeaceGovernment> {
        self.governments.get(&(country, hour))
    }
}

fn plain_span(row: &PeaceConferenceSpanRow) -> game_model::peace::ConferenceSpan {
    game_model::peace::ConferenceSpan {
        conference: row.conference,
        hour: row.hour,
        first_observed_hour: row.first_observed_hour,
        last_observed_hour: row.last_observed_hour,
        first_finalized_hour: row.first_finalized_hour,
        first_absent_hour: row.first_absent_hour,
        comparison: row.comparison,
        compared_hour: row.compared_hour,
    }
}

fn plain_settlement(Settled { publication_hour, row }: &Settled) -> game_model::peace::Settlement {
    use game_model::peace::{SettledAction, SettledSubject, SettledTransfer, Settlement};
    Settlement {
        publication_hour: *publication_hour,
        sequence: row.sequence,
        conference: row.conference,
        hour: row.hour,
        winners: row.winners.clone(),
        losers: row.losers.clone(),
        actions: row
            .actions
            .iter()
            .map(|action| SettledAction {
                country: action.country,
                turn: action.turn,
                ordinal: action.ordinal,
                taker: action.taker,
                giver: action.giver,
                form: action.form,
                state: action.state,
                country_operand: action.country_operand,
                ship: action.ship,
            })
            .collect(),
        transfers: row.transfers.iter().map(|transfer| SettledTransfer { state: transfer.state, taker: transfer.taker, automatic: transfer.automatic }).collect(),
        subjects: row.subjects.iter().map(|subject| SettledSubject { overlord: subject.overlord, subject: subject.subject }).collect(),
        failure: row.failure.clone(),
        omitted: row.omitted,
    }
}

pub fn fold(spans: &[PeaceConferenceSpanRow], outcomes: &[Outcome], settled: &[Settled], joins: &Joins) -> (Vec<PeaceDeal>, Vec<PeaceWarning>) {
    let spans: Vec<_> = spans.iter().map(plain_span).collect();
    let settled: Vec<_> = settled.iter().map(plain_settlement).collect();
    game_model::peace::fold(&spans, outcomes, &settled, joins)
}

fn complement(reads: &[(i32, i32)], first: i32, last: i32, out: &mut Vec<HourSpan>) {
    let mut at = i64::from(first);
    for &(a, b) in reads {
        if i64::from(a) > at {
            out.push(HourSpan { first_hour: at as i32, last_hour: a - 1 });
        }
        at = at.max(i64::from(b) + 1);
    }
    if at <= i64::from(last) {
        out.push(HourSpan { first_hour: at as i32, last_hour: last });
    }
}

fn number(cells: &[log::Cell], at: usize) -> Option<i64> {
    match cells.get(at) {
        Some(log::Cell::Number(value)) => Some(*value),
        _ => None,
    }
}

fn logged(query: &Query<'_>, name: &str) -> io::Result<Vec<log::Row>> {
    let declared = dashboard_declare::log(name).ok_or_else(|| invalid(format!("No log is declared as {name}")))?;
    let reader = log::Reader::new(query, declared)?;
    let mut rows = Vec::new();
    for stretch in &query.timeline.stretches {
        rows.extend(reader.inserted(stretch.run, &[(stretch.first, stretch.last)])?);
    }
    Ok(rows)
}

fn slot_holders(query: &Query<'_>) -> HashMap<u32, Vec<(u32, String, i32, i32)>> {
    let mut slots: HashMap<u32, Vec<(u32, String, i32, i32)>> = HashMap::new();
    for (tag, runs) in &query.holders.tags {
        for run in runs {
            if let Holder::Found { slot, id } = run.holder {
                slots.entry(slot).or_default().push((id, tag.clone(), run.first, run.last));
            }
        }
    }
    slots
}

pub(crate) struct Assembled {
    pub(crate) deals: Vec<PeaceDeal>,
    pub(crate) unobserved: PeaceUnobserved,
    pub(crate) warnings: Vec<PeaceWarning>,
}

pub(crate) fn assemble(source: &Source, branch: u64, cancelled: &AtomicBool) -> io::Result<Assembled> {
    let query = dashboard_base::queries::query(source, branch)?;
    let recording = query.replay.recording();
    let mut warnings = Vec::new();
    let mut unobserved = PeaceUnobserved::default();
    let mut rows = Vec::new();
    for stretch in &query.timeline.stretches {
        dashboard_text::metadata::check_cancel(cancelled)?;
        let (first, last, run) = (stretch.first, stretch.last, stretch.run);
        complement(&replay_lanes::lanes::complete_reads(recording, run, TableId::PeaceSettlements, first, last)?, first, last, &mut unobserved.settlements);
        complement(&replay_lanes::lanes::complete_reads(recording, run, TableId::PeaceOutcomes, first, last)?, first, last, &mut unobserved.ownership);
    }
    let span_columns = SPAN_COLUMNS.map(|name| dashboard_declare::field(TableId::PeaceConferenceSpans, name).unwrap_or(usize::MAX));
    if span_columns.contains(&usize::MAX) {
        return Err(invalid("peace conference spans does not hold the columns the peace deals read"));
    }
    for row in logged(&query, "peace-conference-spans")? {
        match conference_span(&row, &span_columns) {
            Some(span) => rows.push(span),
            None => warnings.push(PeaceWarning::at(row.hour, format!("A peace conference's span at hour {} is not recorded in full; it is not shown.", row.hour))),
        }
    }
    for gap in &query.timeline.unheld {
        for held in [&mut unobserved.settlements, &mut unobserved.ownership] {
            held.push(HourSpan { first_hour: gap.first, last_hour: gap.last });
        }
    }
    for held in [&mut unobserved.settlements, &mut unobserved.ownership] {
        *held = dashboard_world::products::subjects::settle(std::mem::take(held));
    }
    let columns: [usize; 11] = [
        "observation", "conference", "before_hour", "change", "group", "state", "from_slot", "from_id", "to_slot", "to_id", "victory_points",
    ]
    .map(|name| dashboard_declare::field(TableId::PeaceOutcomes, name).unwrap_or(usize::MAX));
    if columns.contains(&usize::MAX) {
        return Err(invalid("peace outcomes does not hold the columns the peace deals read"));
    }
    let mut outcomes = Vec::new();
    for row in logged(&query, "peace-outcomes")? {
        match outcome(&row, &columns) {
            Some(outcome) => outcomes.push(outcome),
            None => warnings.push(PeaceWarning::at(row.hour, format!("A peace outcome at hour {} is not recorded in full; it is not shown.", row.hour))),
        }
    }
    dashboard_text::metadata::check_cancel(cancelled)?;
    let settlement_columns = SETTLEMENT_COLUMNS.map(|name| dashboard_declare::field(TableId::PeaceSettlements, name).unwrap_or(usize::MAX));
    if settlement_columns.contains(&usize::MAX) {
        return Err(invalid("peace settlements does not hold the columns the peace deals read"));
    }
    let mut settled = Vec::new();
    for row in logged(&query, "peace-settlements")? {
        match settlement(&row, &settlement_columns) {
            Some(settlement) => settled.push(Settled { publication_hour: row.hour, row: settlement }),
            None => warnings.push(PeaceWarning::at(row.hour, format!("A peace settlement at hour {} is not recorded in full; it is not shown.", row.hour))),
        }
    }
    dashboard_text::metadata::check_cancel(cancelled)?;
    let joins = joins(source, &query, &outcomes, &settled, &mut warnings)?;
    let settled: Vec<_> = settled.iter().map(plain_settlement).collect();
    let (deals, more) = game_model::peace::fold(&game_model::peace::listings(rows.iter().map(plain_span)), &outcomes, &settled, &joins);
    warnings.extend(more);
    Ok(Assembled { deals, unobserved, warnings })
}


const SETTLEMENT_COLUMNS: [&str; 9] = ["conference", "hour", "winners", "losers", "actions", "transfers", "failure", "omitted", "subjects"];

fn settlement(row: &log::Row, columns: &[usize; 9]) -> Option<PeaceSettlementRow> {
    let cell = |index: usize| row.cells.get(columns[index]);
    let optional = |index: usize| match cell(index) {
        Some(log::Cell::Number(value)) => Some(Some(*value)),
        Some(log::Cell::Missing) => Some(None),
        _ => None,
    };
    fn list(cell: Option<&log::Cell>) -> Option<Option<&[u8]>> {
        match cell {
            Some(log::Cell::List(bytes)) if !bytes.is_empty() => Some(Some(&bytes[..])),
            Some(log::Cell::List(_) | log::Cell::Missing) => Some(None),
            _ => None,
        }
    }
    let u32s = |index: usize| -> Option<Vec<u32>> {
        let bytes = list(cell(index))?.unwrap_or_default();
        (bytes.len() % 4 == 0).then(|| bytes.chunks_exact(4).map(|item| u32::from_le_bytes([item[0], item[1], item[2], item[3]])).collect())
    };
    fn decoded<T: replay_data::value::Value>(bytes: Option<&[u8]>) -> Option<T> {
        T::decode(&mut replay_data::codec::Decoder::new(bytes?)).ok()
    }
    fn listed<T: replay_data::value::Value + Default>(bytes: Option<&[u8]>) -> Option<T> {
        match bytes {
            Some(bytes) => T::decode(&mut replay_data::codec::Decoder::new(bytes)).ok(),
            None => Some(T::default()),
        }
    }
    Some(PeaceSettlementRow {
        sequence: row.key as u64,
        conference: optional(0)?.map(|value| value as u64),
        hour: optional(1)?.map(|value| value as i32),
        winners: u32s(2)?,
        losers: u32s(3)?,
        actions: listed(list(cell(4))?)?,
        transfers: listed(list(cell(5))?)?,
        failure: match list(cell(6))? {
            None => None,
            bytes => decoded(bytes)?,
        },
        omitted: number(&row.cells, columns[7])? as u64,
        subjects: listed(list(cell(8))?)?,
    })
}

const SPAN_COLUMNS: [&str; 9] = [
    "first_observed_hour", "last_observed_hour", "current_turn", "finalized", "first_finalized_hour", "first_absent_hour", "comparison", "before_hour", "compared_hour",
];

fn conference_span(row: &log::Row, columns: &[usize; 9]) -> Option<PeaceConferenceSpanRow> {
    let at = |index: usize| number(&row.cells, columns[index]);
    let optional = |index: usize| match row.cells.get(columns[index]) {
        Some(log::Cell::Number(value)) => Some(Some(*value as i32)),
        Some(log::Cell::Missing) => Some(None),
        _ => None,
    };
    Some(PeaceConferenceSpanRow {
        conference: (row.key >> 32) as u64,
        hour: row.key as u32 as i32,
        first_observed_hour: at(0)? as i32,
        last_observed_hour: at(1)? as i32,
        current_turn: at(2)? as i32,
        finalized: at(3)? as u8,
        first_finalized_hour: optional(4)?,
        first_absent_hour: optional(5)?,
        comparison: at(6)? as u8,
        before_hour: optional(7)?,
        compared_hour: optional(8)?,
    })
}

fn outcome(row: &log::Row, columns: &[usize; 11]) -> Option<Outcome> {
    let at = |index: usize| number(&row.cells, columns[index]);
    Some(Outcome {
        after: (row.key >> 32) as u32 as i32,
        ordinal: row.key as u32,
        observation: at(0)? as u8,
        conference: at(1).map(|value| value as u64),
        before: at(2)? as i32,
        change: at(3)? as u8,
        group: at(4)? as u32,
        state: at(5)? as u32,
        from: (at(6)? as u32, at(7)? as u32),
        to: (at(8)? as u32, at(9)? as u32),
        victory_points: at(10),
    })
}

fn joins(source: &Source, query: &Query<'_>, outcomes: &[Outcome], settled: &[Settled], warnings: &mut Vec<PeaceWarning>) -> io::Result<Joins> {
    let recording = query.replay.recording();
    let mut joins = Joins { holders: HolderTags::new(query), ..Joins::default() };
    let slots = slot_holders(query);
    for Settled { publication_hour, row } in settled {
        let hour = row.hour.unwrap_or(*publication_hour);
        let Some(stretch) = query.timeline.at(hour).or_else(|| query.timeline.at(*publication_hour)) else { continue };
        let links = dashboard_base::queries::links(source, stretch.run)?;
        let raws = row
            .winners
            .iter()
            .chain(&row.losers)
            .copied()
            .chain(row.actions.iter().flat_map(|action| [action.country, action.taker, action.giver, action.negotiator]))
            .chain(row.actions.iter().filter_map(|action| action.country_operand))
            .chain(row.transfers.iter().map(|transfer| transfer.taker))
            .chain(row.subjects.iter().flat_map(|subject| [subject.overlord, subject.subject]));
        for raw in raws {
            if joins.raw.contains_key(&(raw, hour)) {
                continue;
            }
            let Some(slot) = links.slot_at(raw, hour) else { continue };
            let holder = slots.get(&slot).and_then(|runs| runs.iter().find(|run| run.2 <= hour && hour <= run.3));
            if let Some((id, tag, ..)) = holder {
                joins.raw.insert((raw, hour), ((slot, *id), tag.clone()));
            }
        }
    }
    for row in outcomes.iter().filter(|row| row.change == PeaceOutcomeRow::NEW_SUBJECT) {
        let Some(stretch) = query.timeline.at(row.after) else { continue };
        let subjects = dashboard_world::products::subjects::cached_subjects(source, stretch.run)?;
        if let Some(relation) = subjects.relation_at(row.to.1, row.from.1, row.after) {
            joins.subjects.insert((row.to, row.from, row.after), relation);
        }
    }
    let mut wanted: BTreeMap<i32, BTreeSet<Identity>> = BTreeMap::new();
    for row in outcomes.iter().filter(|row| row.change == PeaceOutcomeRow::GOVERNMENT) {
        wanted.entry(row.before).or_default().insert(row.from);
        wanted.entry(row.after).or_default().insert(row.from);
    }
    for (hour, countries) in wanted {
        let Some(stretch) = query.timeline.at(hour) else { continue };
        let keys: Vec<u128> = countries.iter().map(|identity| u128::from(identity.1)).collect();
        let reads = [
            read::Read { table: TableId::Politics, columns: None, keys: read::Keys::These(&keys) },
            read::Read::all(TableId::PoliticalParties),
            read::Read { table: TableId::CountryAppearance, columns: None, keys: read::Keys::These(&keys) },
        ];
        let frame = replay_lanes::at::frame(recording, stretch.run, hour, &reads)?;
        let (politics, parties, appearances) = match (frame.complete::<tables::Politics>(), frame.complete::<tables::PoliticalParties>(), frame.complete::<tables::CountryAppearance>()) {
            (Ok(politics), Ok(parties), Ok(appearances)) => (politics, parties, appearances),
            _ => {
                warnings.push(PeaceWarning::at(hour, format!("Governments are not recorded at hour {hour}; government changes there are not shown.")));
                continue;
            }
        };
        for identity in countries {
            let Some(ruling) = politics.iter().find(|row| row.country == identity.1) else { continue };
            let party_token = ruling.ruling_party.and_then(|party| parties.iter().find(|row| row.country == identity.1 && row.id == party)).and_then(|row| std::str::from_utf8(&row.token).ok()).map(str::to_owned);
            let leader_ideology = appearances.iter().find(|row| row.country == identity.1).and_then(|row| std::str::from_utf8(&row.leader_ideology).ok()).map(str::to_owned);
            joins.governments.insert((identity, hour), PeaceGovernment { ruling_party: ruling.ruling_party, party_token, leader_ideology });
        }
    }
    Ok(joins)
}
