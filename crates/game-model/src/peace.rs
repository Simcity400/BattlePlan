use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub type Identity = (u32, u32);

pub const OBSERVATION_RECORDED: u8 = 0;
pub const OBSERVATION_NOT_RECORDED: u8 = 1;
pub const OBSERVATION_UNKNOWN: u8 = 2;
pub const CHANGE_TRANSFER: u8 = 0;
pub const CHANGE_NEW_SUBJECT: u8 = 1;
pub const CHANGE_GOVERNMENT: u8 = 2;
pub const CHANGE_RELEASED: u8 = 3;
pub const COMPARISON_WAITING: u8 = 0;
pub const COMPARISON_COMPARED: u8 = 1;
pub const COMPARISON_NO_BEFORE: u8 = 2;
pub const COMPARISON_OVERLAPPED: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceDates {
    pub before_hour: i32,
    pub after_hour: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeaceGovernment {
    pub ruling_party: Option<u32>,
    pub party_token: Option<String>,
    pub leader_ideology: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeaceChange {
    StateTransfer {
        state: u32,
        from: String,
        to: String,
        from_country: PeaceTransferCountry,
        to_country: PeaceTransferCountry,
        victory_points: Option<String>,
        victory_points_read_hour: Option<i32>,
    },
    NewSubject {
        overlord: String,
        subject: String,
        autonomy_state: String,
        start_hour: i32,
    },
    GovernmentChange {
        country: String,
        before: PeaceGovernment,
        after: PeaceGovernment,
    },
    CountryReleased {
        country: String,
        from: Vec<String>,
        states: Vec<u32>,
        to_country: PeaceTransferCountry,
        transfers: Vec<PeaceReleasedState>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceReleasedState {
    pub state: u32,
    pub from_country: PeaceTransferCountry,
    pub victory_points: Option<String>,
    pub victory_points_read_hour: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceItem {
    pub derived: bool,
    pub dates: PeaceDates,
    pub winner: Option<String>,
    pub change: PeaceChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeaceObservation {
    RecordedConference,
    ConferenceNotRecorded,
    ConferenceUnknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceTransferCountry {
    pub slot: u32,
    pub country_id: u32,
    pub tag: String,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceTransferredState {
    pub state: u32,
    pub from_country: PeaceTransferCountry,
    pub to_country: PeaceTransferCountry,
    pub dates: PeaceDates,
    pub victory_points: Option<String>,
    pub victory_points_read_hour: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceCapturedAction {
    pub country: u32,
    pub turn: u32,
    pub ordinal: u32,
    pub giver: u32,
    pub taker_tag: Option<String>,
    pub giver_tag: Option<String>,
    pub form: u8,
    pub state: Option<i32>,
    pub country_operand: Option<u32>,
    pub country_operand_tag: Option<String>,
    pub ship: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceCapturedTransfer {
    pub state: i32,
    pub to: Option<String>,
    pub from: Option<String>,
    pub from_country: Option<PeaceTransferCountry>,
    pub to_country: Option<PeaceTransferCountry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceCapturedSubject {
    pub subject: u32,
    pub overlord_tag: Option<String>,
    pub subject_tag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceCaptured {
    pub hour: i32,
    pub publication_hour: i32,
    pub winners: Vec<Option<String>>,
    pub losers: Vec<Option<String>>,
    pub actions: Vec<PeaceCapturedAction>,
    pub transfers: Vec<PeaceCapturedTransfer>,
    pub subjects: Vec<PeaceCapturedSubject>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PeaceDeal {
    pub id: String,
    pub derived: bool,
    pub observation: PeaceObservation,
    pub conference_id: Option<String>,
    pub first_observed_hour: i32,
    pub last_observed_hour: i32,
    pub first_finalized_hour: Option<i32>,
    pub end_hour: Option<i32>,
    pub end_is_by: bool,
    pub first_absent_hour: Option<i32>,
    pub winners: Vec<String>,
    pub losers: Vec<String>,
    pub items: Vec<PeaceItem>,
    pub captured: Option<PeaceCaptured>,
    pub capture_unavailable: Option<String>,
    pub capture_observed_hour: Option<i32>,
    pub capture_unavailable_hour: Option<i32>,
    pub transfers: Vec<PeaceTransferredState>,
    pub limitations: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub after: i32,
    pub ordinal: u32,
    pub observation: u8,
    pub conference: Option<u64>,
    pub before: i32,
    pub change: u8,
    pub group: u32,
    pub state: u32,
    pub from: Identity,
    pub to: Identity,
    pub victory_points: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConferenceSpan {
    pub conference: u64,
    pub hour: i32,
    pub first_observed_hour: i32,
    pub last_observed_hour: i32,
    pub first_finalized_hour: Option<i32>,
    pub first_absent_hour: Option<i32>,
    pub comparison: u8,
    pub compared_hour: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SettledAction {
    pub country: u32,
    pub turn: u32,
    pub ordinal: u32,
    pub taker: u32,
    pub giver: u32,
    pub form: u8,
    pub state: Option<i32>,
    pub country_operand: Option<u32>,
    pub ship: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettledTransfer {
    pub state: i32,
    pub taker: u32,
    pub automatic: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SettledSubject {
    pub overlord: u32,
    pub subject: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settlement {
    pub publication_hour: i32,
    pub sequence: u64,
    pub conference: Option<u64>,
    pub hour: Option<i32>,
    pub winners: Vec<u32>,
    pub losers: Vec<u32>,
    pub actions: Vec<SettledAction>,
    pub transfers: Vec<SettledTransfer>,
    pub subjects: Vec<SettledSubject>,
    pub failure: Option<Vec<u8>>,
    pub omitted: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeaceWarning {
    pub hour: Option<i32>,
    pub text: String,
}

impl PeaceWarning {
    pub fn at(hour: i32, text: String) -> Self {
        Self { hour: Some(hour), text }
    }
}

pub trait Joins {
    fn tag_at(&self, identity: Identity, hour: i32) -> Option<&str>;
    fn raw(&self, raw: u32, hour: i32) -> Option<(Identity, &str)>;
    fn subject(&self, overlord: Identity, subject: Identity, hour: i32) -> Option<&(i32, Option<String>)>;
    fn government(&self, country: Identity, hour: i32) -> Option<&PeaceGovernment>;
}

fn country(joins: &dyn Joins, identity: Identity, hour: i32) -> Option<PeaceTransferCountry> {
    let tag = joins.tag_at(identity, hour)?;
    Some(PeaceTransferCountry { slot: identity.0, country_id: identity.1, tag: tag.to_owned(), hour })
}

fn raw_tag(joins: &dyn Joins, raw: u32, hour: i32) -> Option<String> {
    joins.raw(raw, hour).map(|(_, tag)| tag.to_owned())
}

fn raw_country(joins: &dyn Joins, raw: u32, hour: i32) -> Option<PeaceTransferCountry> {
    joins.raw(raw, hour).map(|((slot, id), tag)| PeaceTransferCountry { slot, country_id: id, tag: tag.to_owned(), hour })
}

pub fn deal_hour(deal: &PeaceDeal) -> i32 {
    if let Some(captured) = &deal.captured {
        return captured.hour;
    }
    let base = deal.end_hour.or(deal.first_finalized_hour).unwrap_or(deal.first_observed_hour);
    deal.items.iter().fold(base, |hour, item| hour.max(item.dates.after_hour))
}

pub fn deal_known_at(deal: &PeaceDeal) -> i32 {
    let hour = deal_hour(deal).max(deal.capture_observed_hour.unwrap_or(i32::MIN));
    match (&deal.captured, deal.end_hour) {
        (Some(captured), _) => hour.max(captured.publication_hour),
        (None, Some(_)) => hour.max(deal.first_absent_hour.unwrap_or(hour)),
        (None, None) => hour,
    }
}

pub fn listings(rows: impl IntoIterator<Item = ConferenceSpan>) -> Vec<ConferenceSpan> {
    let mut spans: BTreeMap<(u64, i32), ConferenceSpan> = BTreeMap::new();
    for span in rows {
        let listing = (span.conference, span.first_observed_hour);
        if spans.get(&listing).is_none_or(|held| held.hour <= span.hour) {
            spans.insert(listing, span);
        }
    }
    spans.into_values().collect()
}

fn card(id: String, observation: PeaceObservation, hour: i32) -> PeaceDeal {
    PeaceDeal {
        id,
        derived: true,
        observation,
        conference_id: None,
        first_observed_hour: hour,
        last_observed_hour: hour,
        first_finalized_hour: None,
        end_hour: None,
        end_is_by: false,
        first_absent_hour: None,
        winners: Vec::new(),
        losers: Vec::new(),
        items: Vec::new(),
        captured: None,
        capture_unavailable: None,
        capture_observed_hour: None,
        capture_unavailable_hour: None,
        transfers: Vec::new(),
        limitations: vec!["Conference participants and war name are not recorded; sides are inferred only from qualifying transfers.".into()],
    }
}

fn vp_text(vp: Option<i64>) -> Option<String> {
    vp.map(|vp| vp.to_string())
}

fn populate(deal: &mut PeaceDeal, rows: &[&Outcome], joins: &dyn Joins) {
    let Some(first) = rows.first() else { return };
    let (before, after) = (first.before, first.after);
    let dates = PeaceDates { before_hour: before, after_hour: after };
    let mut items = Vec::new();
    let mut winners = BTreeSet::new();
    let mut losers = BTreeSet::new();
    let mut unnamed = BTreeSet::new();
    let mut released: BTreeMap<Identity, Vec<&Outcome>> = BTreeMap::new();
    for row in rows {
        match row.change {
            CHANGE_TRANSFER => {
                let (Some(from), Some(to)) = (country(joins, row.from, before), country(joins, row.to, after)) else {
                    unnamed.insert(row.state);
                    continue;
                };
                winners.insert(to.tag.clone());
                losers.insert(from.tag.clone());
                items.push(PeaceItem {
                    derived: true,
                    dates: dates.clone(),
                    winner: Some(to.tag.clone()),
                    change: PeaceChange::StateTransfer {
                        state: row.state,
                        from: from.tag.clone(),
                        to: to.tag.clone(),
                        from_country: from,
                        to_country: to,
                        victory_points: vp_text(row.victory_points),
                        victory_points_read_hour: row.victory_points.map(|_| after),
                    },
                });
            }
            CHANGE_NEW_SUBJECT => {
                let (subject, overlord) = (joins.tag_at(row.from, after), joins.tag_at(row.to, after));
                match (overlord, subject, joins.subject(row.to, row.from, after)) {
                    (Some(overlord), Some(subject), Some((start, level))) => items.push(PeaceItem {
                        derived: true,
                        dates: dates.clone(),
                        winner: Some(overlord.to_owned()),
                        change: PeaceChange::NewSubject {
                            overlord: overlord.to_owned(),
                            subject: subject.to_owned(),
                            autonomy_state: level.clone().unwrap_or_default(),
                            start_hour: *start,
                        },
                    }),
                    _ => deal.limitations.push(format!("A new subject at hour {after} is not recorded with its countries and relation; it is not shown.")),
                }
            }
            CHANGE_GOVERNMENT => {
                let Some(country) = joins.tag_at(row.from, after) else {
                    deal.limitations.push(format!("A government change at hour {after} names a country that holds no tag; it is not shown."));
                    continue;
                };
                match (joins.government(row.from, before), joins.government(row.from, after)) {
                    (Some(old), Some(new)) => items.push(PeaceItem {
                        derived: true,
                        dates: dates.clone(),
                        winner: None,
                        change: PeaceChange::GovernmentChange { country: country.to_owned(), before: old.clone(), after: new.clone() },
                    }),
                    _ => deal.limitations.push(format!("Government of {country} is not recorded at both reads.")),
                }
            }
            CHANGE_RELEASED => released.entry(row.to).or_default().push(row),
            _ => {}
        }
    }
    for (released_country, rows) in released {
        let Some(to_country) = country(joins, released_country, after) else {
            unnamed.extend(rows.iter().map(|row| row.state));
            continue;
        };
        let mut from = BTreeSet::new();
        let mut transfers = Vec::new();
        for row in &rows {
            let Some(owner) = country(joins, row.from, before) else {
                unnamed.insert(row.state);
                continue;
            };
            from.insert(owner.tag.clone());
            transfers.push(PeaceReleasedState {
                state: row.state,
                from_country: owner,
                victory_points: vp_text(row.victory_points),
                victory_points_read_hour: row.victory_points.map(|_| after),
            });
        }
        if transfers.is_empty() {
            continue;
        }
        transfers.sort_by_key(|transfer| transfer.state);
        items.push(PeaceItem {
            derived: true,
            dates: dates.clone(),
            winner: None,
            change: PeaceChange::CountryReleased {
                country: to_country.tag.clone(),
                from: from.into_iter().collect(),
                states: transfers.iter().map(|transfer| transfer.state).collect(),
                to_country,
                transfers,
            },
        });
    }
    if !unnamed.is_empty() {
        deal.limitations.push(format!("States {unnamed:?} changed hands between countries that hold no tag at hours {before} or {after}; the outcome list is incomplete."));
    }
    if items.is_empty() {
        deal.limitations.push("No attributable transfers were observed; an empty list does not prove a white peace or no settlement actions.".into());
    }
    if winners.is_empty() {
        deal.limitations.push("Without qualifying transfers, participant sides and subject/government-only settlements cannot be attributed.".into());
    }
    if before.checked_add(1) != Some(after) {
        deal.limitations.push("The outcome reads span several hours; only their net difference is known, not individual action times.".into());
    }
    deal.winners = winners.into_iter().collect();
    deal.losers = losers.into_iter().collect();
    items.sort_by(|a, b| item_order(a).cmp(&item_order(b)));
    deal.items = items;
}

fn item_order(item: &PeaceItem) -> (u8, &str, u32) {
    match &item.change {
        PeaceChange::StateTransfer { state, to, .. } => (0, to, *state),
        PeaceChange::NewSubject { subject, .. } => (1, subject, 0),
        PeaceChange::GovernmentChange { country, .. } => (2, country, 0),
        PeaceChange::CountryReleased { country, .. } => (3, country, 0),
    }
}

fn conference_card(span: &ConferenceSpan, rows: &[&Outcome], joins: &dyn Joins) -> PeaceDeal {
    let mut deal = card(format!("conference:{}:{}", span.conference, span.first_observed_hour), PeaceObservation::RecordedConference, span.first_observed_hour);
    deal.conference_id = Some(span.conference.to_string());
    deal.last_observed_hour = span.last_observed_hour;
    deal.first_finalized_hour = span.first_finalized_hour;
    deal.first_absent_hour = span.first_absent_hour;
    match (span.first_absent_hour, span.first_finalized_hour) {
        (Some(absent), _) => {
            deal.end_is_by = span.last_observed_hour.checked_add(1) != Some(absent);
            deal.end_hour = Some(if deal.end_is_by { absent } else { span.last_observed_hour });
        }
        (None, Some(finalized)) => {
            deal.end_hour = Some(finalized);
            deal.end_is_by = true;
        }
        (None, None) => {}
    }
    match span.comparison {
        COMPARISON_COMPARED => populate(&mut deal, rows, joins),
        COMPARISON_NO_BEFORE => deal.limitations.push("No complete ownership and war read before settlement; outcomes are not recorded.".into()),
        COMPARISON_OVERLAPPED => deal.limitations.push("Sampled conferences overlap this comparison; outcomes cannot be assigned to one.".into()),
        _ if deal.end_hour.is_some() => deal.limitations.push("No complete ownership and war read after settlement; outcomes are not recorded.".into()),
        _ => deal.limitations.push("No end was observed; the conference outcome is not recorded.".into()),
    }
    deal
}

fn outcome_card(rows: &[&Outcome], joins: &dyn Joins) -> PeaceDeal {
    let first = rows[0];
    let observation = if first.observation == OBSERVATION_NOT_RECORDED { PeaceObservation::ConferenceNotRecorded } else { PeaceObservation::ConferenceUnknown };
    let mut deal = card(format!("outcome:{}:{}", first.after, first.group), observation, first.after);
    deal.end_hour = Some(first.after);
    deal.end_is_by = true;
    populate(&mut deal, rows, joins);
    deal.limitations.push("Connected war-end transfer pairs group this outcome; the data cannot prove how many conferences produced it.".into());
    deal
}

fn captured_action(action: &SettledAction, joins: &dyn Joins, hour: i32) -> PeaceCapturedAction {
    let tag = |raw: u32| raw_tag(joins, raw, hour);
    PeaceCapturedAction {
        country: action.country,
        turn: action.turn,
        ordinal: action.ordinal,
        giver: action.giver,
        taker_tag: tag(action.taker),
        giver_tag: tag(action.giver),
        form: action.form,
        state: action.state,
        country_operand: action.country_operand,
        country_operand_tag: action.country_operand.and_then(tag),
        ship: action.ship.map(|value| value.to_string()),
    }
}

fn add_transfers(transfers_out: &mut Vec<PeaceTransferredState>, item: &PeaceItem, keep: &dyn Fn(u32) -> bool) {
    match &item.change {
        PeaceChange::StateTransfer { state, from_country, to_country, victory_points, victory_points_read_hour, .. } => transfers_out.push(PeaceTransferredState {
            state: *state,
            from_country: from_country.clone(),
            to_country: to_country.clone(),
            dates: item.dates.clone(),
            victory_points: victory_points.clone(),
            victory_points_read_hour: *victory_points_read_hour,
        }),
        PeaceChange::CountryReleased { to_country, transfers, .. } => {
            for transfer in transfers.iter().filter(|transfer| keep(transfer.state)) {
                transfers_out.push(PeaceTransferredState {
                    state: transfer.state,
                    from_country: transfer.from_country.clone(),
                    to_country: to_country.clone(),
                    dates: item.dates.clone(),
                    victory_points: transfer.victory_points.clone(),
                    victory_points_read_hour: transfer.victory_points_read_hour,
                });
            }
        }
        PeaceChange::NewSubject { .. } | PeaceChange::GovernmentChange { .. } => {}
    }
}

pub fn fold(spans: &[ConferenceSpan], outcomes: &[Outcome], settled: &[Settlement], joins: &dyn Joins) -> (Vec<PeaceDeal>, Vec<PeaceWarning>) {
    let mut warnings = Vec::new();
    let mut recorded: HashMap<u64, Vec<&Outcome>> = HashMap::new();
    let mut unsampled: BTreeMap<(i32, u32), Vec<&Outcome>> = BTreeMap::new();
    for row in outcomes {
        match (row.observation, row.conference) {
            (OBSERVATION_RECORDED, Some(conference)) => recorded.entry(conference).or_default().push(row),
            (OBSERVATION_RECORDED, None) => warnings.push(PeaceWarning::at(row.after, format!("A compared conference's outcome at hour {} names no conference; it is not shown.", row.after))),
            _ => unsampled.entry((row.after, row.group)).or_default().push(row),
        }
    }
    let mut deals: Vec<PeaceDeal> = Vec::new();
    for span in spans {
        let rows: Vec<&Outcome> = recorded.get(&span.conference).into_iter().flatten().copied().filter(|row| Some(row.after) == span.compared_hour).collect();
        deals.push(conference_card(span, &rows, joins));
    }
    for rows in unsampled.values() {
        deals.push(outcome_card(rows, joins));
    }
    let vps: HashMap<(u32, i32), i64> = outcomes.iter().filter_map(|row| Some(((row.state, row.after), row.victory_points?))).collect();
    let mut indices: HashMap<String, Vec<(i32, usize)>> = HashMap::new();
    for (at, deal) in deals.iter().enumerate() {
        if let Some(id) = &deal.conference_id {
            indices.entry(id.clone()).or_default().push((deal.first_observed_hour, at));
        }
    }
    for listings in indices.values_mut() {
        listings.sort_unstable();
    }
    let mut exact_states: HashSet<(u32, i32)> = HashSet::new();
    let mut kept_releases: HashMap<usize, Vec<PeaceItem>> = HashMap::new();
    let mut seen = HashSet::new();
    for row in settled {
        if !seen.insert(row.sequence) {
            continue;
        }
        let publication_hour = row.publication_hour;
        let Some(id) = row.conference else {
            warnings.push(PeaceWarning::at(publication_hour, format!("A finalizer conference identity was unavailable: {}", String::from_utf8_lossy(row.failure.as_deref().unwrap_or_default()))));
            continue;
        };
        let id = id.to_string();
        let listings = indices.entry(id.clone()).or_default();
        let ends = row.hour.unwrap_or(publication_hour);
        let index = match listings.iter().rev().find(|&&(first, _)| first <= ends).or(listings.first()) {
            Some(&(_, at)) => at,
            None => {
                let mut deal = card(format!("captured:{id}:{}", row.sequence), PeaceObservation::RecordedConference, ends);
                deal.conference_id = Some(id.clone());
                deal.capture_observed_hour = Some(publication_hour);
                deals.push(deal);
                listings.push((ends, deals.len() - 1));
                deals.len() - 1
            }
        };
        let deal = &mut deals[index];
        let Some(hour) = row.hour.filter(|_| row.failure.is_none() && row.omitted == 0) else {
            let reason = format!(
                "Finalizer capture unavailable or truncated (at least {} unread operands): {}",
                row.omitted,
                row.failure.as_deref().map(String::from_utf8_lossy).unwrap_or_else(|| if row.hour.is_none() { "finalizer hour unavailable".into() } else { "capture capacity exceeded".into() })
            );
            deal.capture_unavailable = Some(reason.clone());
            deal.capture_unavailable_hour = Some(publication_hour);
            deal.limitations.push(reason);
            continue;
        };
        deal.derived = false;
        deal.capture_unavailable = None;
        deal.capture_unavailable_hour = None;
        deal.first_finalized_hour = Some(hour);
        deal.last_observed_hour = deal.last_observed_hour.max(hour);
        deal.end_hour = Some(hour);
        deal.end_is_by = false;
        deal.limitations = vec!["Finalization destroys ordered actions; a completed save can validate retained outcomes only.".into()];
        deal.winners = row.winners.iter().filter_map(|&raw| raw_tag(joins, raw, hour)).collect();
        deal.losers = row.losers.iter().filter_map(|&raw| raw_tag(joins, raw, hour)).collect();
        if deal.winners.len() != row.winners.len() || deal.losers.len() != row.losers.len() {
            deal.limitations.push("Some participant tags are not recorded at the finalizer hour; their raw references are preserved.".into());
        }
        let actions: Vec<PeaceCapturedAction> = row.actions.iter().map(|action| captured_action(action, joins, hour)).collect();
        let mut givers: HashMap<i32, Option<u32>> = HashMap::new();
        for action in &actions {
            if let Some(state) = action.state {
                givers.entry(state).and_modify(|old| if *old != Some(action.giver) { *old = None }).or_insert(Some(action.giver));
            }
        }
        let transfers: Vec<PeaceCapturedTransfer> = row
            .transfers
            .iter()
            .map(|transfer| {
                let giver = if transfer.automatic { None } else { givers.get(&transfer.state).copied().flatten() };
                PeaceCapturedTransfer {
                    state: transfer.state,
                    to: raw_tag(joins, transfer.taker, hour),
                    from: giver.and_then(|raw| raw_tag(joins, raw, hour)),
                    from_country: giver.and_then(|raw| raw_country(joins, raw, hour)),
                    to_country: raw_country(joins, transfer.taker, hour),
                }
            })
            .collect();
        let fallback = std::mem::take(&mut deal.items);
        let undrawable: HashSet<u32> = transfers.iter().filter(|t| t.from_country.is_none() || t.to_country.is_none()).filter_map(|t| u32::try_from(t.state).ok()).collect();
        for transfer in &transfers {
            let (Some(from_country), Some(to_country), Ok(state)) = (&transfer.from_country, &transfer.to_country, u32::try_from(transfer.state)) else { continue };
            exact_states.insert((state, publication_hour));
            let vp = vps.get(&(state, publication_hour)).copied();
            deal.items.push(PeaceItem {
                derived: false,
                dates: PeaceDates { before_hour: hour, after_hour: hour },
                winner: Some(to_country.tag.clone()),
                change: PeaceChange::StateTransfer {
                    state,
                    from: from_country.tag.clone(),
                    to: to_country.tag.clone(),
                    from_country: from_country.clone(),
                    to_country: to_country.clone(),
                    victory_points: vp_text(vp),
                    victory_points_read_hour: vp.map(|_| publication_hour),
                },
            });
        }
        let kept: Vec<PeaceItem> = fallback
            .iter()
            .filter(|item| item.derived && item.dates.after_hour == publication_hour)
            .filter_map(|item| {
                let mut kept = item.clone();
                let PeaceChange::CountryReleased { transfers, .. } = &mut kept.change else { return None };
                transfers.retain(|transfer| undrawable.contains(&transfer.state));
                (!transfers.is_empty()).then_some(kept)
            })
            .collect();
        if !kept.is_empty() {
            kept_releases.entry(index).or_default().extend(kept);
        }
        deal.items.extend(fallback.into_iter().filter(|item| {
            item.derived && item.dates.after_hour == publication_hour && matches!(&item.change, PeaceChange::StateTransfer { state, .. } if undrawable.contains(state))
        }));
        if !undrawable.is_empty() {
            deal.limitations.push(format!(
                "{} transfers with unrecorded event-hour endpoint identities remain in captured transfers; the country graph cannot draw those endpoints.",
                transfers.iter().filter(|t| t.from_country.is_none() || t.to_country.is_none()).count()
            ));
        }
        deal.captured = Some(PeaceCaptured {
            hour,
            publication_hour,
            winners: row.winners.iter().map(|&raw| raw_tag(joins, raw, hour)).collect(),
            losers: row.losers.iter().map(|&raw| raw_tag(joins, raw, hour)).collect(),
            actions,
            transfers,
            subjects: row
                .subjects
                .iter()
                .map(|subject| PeaceCapturedSubject {
                    subject: subject.subject,
                    overlord_tag: raw_tag(joins, subject.overlord, hour),
                    subject_tag: raw_tag(joins, subject.subject, hour),
                })
                .collect(),
        });
    }
    for (index, deal) in deals.iter_mut().enumerate() {
        deal.items.retain(|item| !item.derived || !matches!(&item.change, PeaceChange::StateTransfer { state, .. } if exact_states.contains(&(*state, item.dates.after_hour))));
        let kept = kept_releases.remove(&index).unwrap_or_default();
        for item in deal.items.iter().chain(&kept) {
            let keep = |state: u32| !exact_states.contains(&(state, item.dates.after_hour));
            add_transfers(&mut deal.transfers, item, &keep);
        }
    }
    deals.retain(|deal| !deal.derived || deal.conference_id.is_some() || !deal.items.is_empty());
    deals.sort_by(|a, b| b.end_hour.unwrap_or(b.last_observed_hour).cmp(&a.end_hour.unwrap_or(a.last_observed_hour)).then_with(|| a.id.cmp(&b.id)));
    (deals, warnings)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move<'a> {
    pub shown: i32,
    pub to: &'a PeaceTransferCountry,
    pub from: &'a PeaceTransferCountry,
    pub worth: Option<(i32, i128)>,
}

pub fn moves(deals: &[PeaceDeal]) -> Vec<Move<'_>> {
    let mut moves: Vec<Move<'_>> = Vec::new();
    for deal in deals {
        let known = deal_known_at(deal);
        for state in &deal.transfers {
            let shown = state.dates.after_hour.max(known);
            let worth = match (state.victory_points.as_deref().map(str::parse::<i128>), state.victory_points_read_hour) {
                (Some(Ok(points)), Some(read)) => Some((read.max(shown), points)),
                _ => None,
            };
            moves.push(Move { shown, to: &state.to_country, from: &state.from_country, worth });
        }
    }
    moves.sort_by_key(|item| item.shown);
    moves
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TallyStep {
    pub hour: i32,
    pub gained: u32,
    pub lost: u32,
    pub named: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TallyRead {
    pub hour: i32,
    pub points: i128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tally {
    pub identity: Identity,
    pub names: Vec<(String, i32)>,
    pub steps: Vec<TallyStep>,
    pub reads: Vec<TallyRead>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted<'a> {
    pub identity: Identity,
    pub tag: &'a str,
    pub hour: i32,
    pub gained: u32,
    pub lost: u32,
    pub net: i64,
    pub net_victory_points: Option<i128>,
}

impl Tally {
    pub fn at(&self, through: i32) -> Option<Counted<'_>> {
        let counted = self.steps.partition_point(|step| step.hour <= through);
        let step = self.steps.get(counted.checked_sub(1)?)?;
        let read = self.reads.partition_point(|read| read.hour <= through);
        let (tag, hour) = &self.names[step.named];
        Some(Counted {
            identity: self.identity,
            tag,
            hour: *hour,
            gained: step.gained,
            lost: step.lost,
            net: i64::from(step.gained) - i64::from(step.lost),
            net_victory_points: (read == counted).then(|| self.reads[read - 1].points),
        })
    }
}

pub fn tallies(moves: &[Move<'_>]) -> Vec<Tally> {
    let mut histories: BTreeMap<Identity, Tally> = BTreeMap::new();
    for item in moves {
        for (country, gained) in [(item.to, true), (item.from, false)] {
            let identity = (country.slot, country.country_id);
            let history = histories.entry(identity).or_insert_with(|| Tally { identity, names: Vec::new(), steps: Vec::new(), reads: Vec::new() });
            let (mut gains, mut losses, mut named) = history.steps.last().map_or((0, 0, None), |step| (step.gained, step.lost, Some(step.named)));
            if gained { gains += 1 } else { losses += 1 }
            if named.is_none_or(|at| country.hour >= history.names[at].1) {
                history.names.push((country.tag.clone(), country.hour));
                named = Some(history.names.len() - 1);
            }
            history.steps.push(TallyStep { hour: item.shown, gained: gains, lost: losses, named: named.unwrap_or_default() });
            if let Some((hour, points)) = item.worth {
                history.reads.push(TallyRead { hour, points: if gained { points } else { -points } });
            }
        }
    }
    let mut countries: Vec<Tally> = histories.into_values().collect();
    for history in &mut countries {
        history.reads.sort_by_key(|read| read.hour);
        let mut sum = 0_i128;
        for read in &mut history.reads {
            sum += read.points;
            read.points = sum;
        }
    }
    countries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Held {
        tags: HashMap<Identity, &'static str>,
        raws: HashMap<u32, Identity>,
    }

    impl Joins for Held {
        fn tag_at(&self, identity: Identity, _hour: i32) -> Option<&str> {
            self.tags.get(&identity).copied()
        }
        fn raw(&self, raw: u32, _hour: i32) -> Option<(Identity, &str)> {
            let identity = *self.raws.get(&raw)?;
            Some((identity, self.tags.get(&identity)?))
        }
        fn subject(&self, _overlord: Identity, _subject: Identity, _hour: i32) -> Option<&(i32, Option<String>)> {
            None
        }
        fn government(&self, _country: Identity, _hour: i32) -> Option<&PeaceGovernment> {
            None
        }
    }

    const A: Identity = (1, 11);
    const B: Identity = (2, 22);
    const C: Identity = (3, 33);

    fn joins() -> Held {
        Held { tags: HashMap::from([(A, "AAA"), (B, "BBB"), (C, "CCC")]), raws: HashMap::from([(11, A), (22, B), (33, C)]) }
    }

    fn outcome(after: i32, conference: Option<u64>, change: u8, state: u32, from: Identity, to: Identity) -> Outcome {
        let observation = if conference.is_some() { OBSERVATION_RECORDED } else { OBSERVATION_UNKNOWN };
        Outcome { after, ordinal: state, observation, conference, before: after - 1, change, group: 0, state, from, to, victory_points: Some(i64::from(state) * 10) }
    }

    fn transfers(deal: &PeaceDeal) -> Vec<(u32, &str, &str)> {
        deal.transfers.iter().map(|t| (t.state, t.from_country.tag.as_str(), t.to_country.tag.as_str())).collect()
    }

    #[test]
    fn a_captured_settlement_replaces_the_derived_transfers_it_certifies_and_keeps_those_it_cannot_draw() {
        let span = ConferenceSpan { conference: 7, hour: 101, first_observed_hour: 90, last_observed_hour: 100, first_absent_hour: Some(101), comparison: COMPARISON_COMPARED, compared_hour: Some(100), ..ConferenceSpan::default() };
        let outcomes = [outcome(100, Some(7), CHANGE_TRANSFER, 5, A, B), outcome(100, Some(7), CHANGE_TRANSFER, 6, A, B)];
        let settled = [Settlement {
            publication_hour: 100,
            sequence: 1,
            conference: Some(7),
            hour: Some(100),
            winners: vec![22],
            losers: vec![11],
            actions: vec![SettledAction { country: 22, taker: 22, giver: 11, state: Some(5), ..SettledAction::default() }],
            transfers: vec![SettledTransfer { state: 5, taker: 22, automatic: false }, SettledTransfer { state: 6, taker: 99, automatic: false }],
            ..Settlement::default()
        }];
        let (deals, warnings) = fold(&[span], &outcomes, &settled, &joins());
        assert!(warnings.is_empty());
        assert_eq!(deals.len(), 1);
        let deal = &deals[0];
        assert!(!deal.derived);
        assert_eq!((deal.winners.as_slice(), deal.losers.as_slice()), (&["BBB".to_owned()][..], &["AAA".to_owned()][..]));
        assert_eq!(transfers(deal), [(5, "AAA", "BBB"), (6, "AAA", "BBB")], "the certified transfer, then the derived one whose taker the capture cannot name");
        assert!(deal.items.iter().any(|item| !item.derived) && deal.items.iter().any(|item| item.derived));
        assert_eq!(deal.transfers[0].victory_points.as_deref(), Some("50"));
        assert_eq!(deal_hour(deal), 100);
        assert_eq!(deal_known_at(deal), 100);
    }

    #[test]
    fn unsampled_outcomes_group_by_hour_and_group_and_a_release_is_one_item_per_released_country() {
        let outcomes = [
            Outcome { group: 3, ..outcome(160, None, CHANGE_RELEASED, 4, A, C) },
            Outcome { group: 3, ..outcome(160, None, CHANGE_RELEASED, 2, B, C) },
            Outcome { group: 3, ..outcome(160, None, CHANGE_TRANSFER, 8, A, (9, 99)) },
        ];
        let (deals, _) = fold(&[], &outcomes, &[], &joins());
        assert_eq!(deals.len(), 1);
        let deal = &deals[0];
        assert_eq!(deal.id, "outcome:160:3");
        assert_eq!(deal.observation, PeaceObservation::ConferenceUnknown);
        assert_eq!(transfers(deal), [(2, "BBB", "CCC"), (4, "AAA", "CCC")]);
        assert!(deal.limitations.iter().any(|text| text.contains("States {8}")), "a transfer to a country holding no tag is named as missing, not dropped silently");
    }

    #[test]
    fn the_latest_listing_of_a_conference_span_wins() {
        let first = ConferenceSpan { conference: 1, hour: 10, first_observed_hour: 5, ..ConferenceSpan::default() };
        let later = ConferenceSpan { hour: 12, ..first.clone() };
        let other = ConferenceSpan { first_observed_hour: 30, hour: 31, ..first.clone() };
        assert_eq!(listings([later.clone(), first, other.clone()]), [later, other]);
    }

    #[test]
    fn gains_and_losses_are_counted_per_identity_as_they_become_known_with_net_victory_points_only_when_every_read_is_known() {
        let country = |identity: Identity, tag: &str, hour: i32| PeaceTransferCountry { slot: identity.0, country_id: identity.1, tag: tag.into(), hour };
        let transfer = |state: u32, from: Identity, to: Identity, after: i32, vp: Option<&str>| PeaceTransferredState {
            state,
            from_country: country(from, if from == A { "AAA" } else { "BBB" }, after - 1),
            to_country: country(to, if to == A { "AAA" } else { "BBB" }, after),
            dates: PeaceDates { before_hour: after - 1, after_hour: after },
            victory_points: vp.map(str::to_owned),
            victory_points_read_hour: vp.map(|_| after),
        };
        let mut first = card("one".into(), PeaceObservation::ConferenceUnknown, 100);
        first.end_hour = Some(100);
        first.first_absent_hour = Some(104);
        first.transfers = vec![transfer(1, A, B, 100, Some("5")), transfer(2, A, B, 100, Some("7"))];
        let mut second = card("two".into(), PeaceObservation::ConferenceUnknown, 200);
        second.end_hour = Some(200);
        second.transfers = vec![transfer(3, B, A, 200, None)];
        let deals = [first, second];
        let moves = moves(&deals);
        assert_eq!(moves.iter().map(|m| m.shown).collect::<Vec<_>>(), [104, 104, 200], "a transfer counts once its deal is known");
        let tallies = tallies(&moves);
        let b = tallies.iter().find(|tally| tally.identity == B).unwrap();
        assert_eq!(b.at(103), None);
        let at = b.at(150).unwrap();
        assert_eq!((at.gained, at.lost, at.net, at.net_victory_points), (2, 0, 2, Some(12)));
        let later = b.at(200).unwrap();
        assert_eq!((later.gained, later.lost, later.net, later.net_victory_points), (2, 1, 1, None), "a state whose points are not known leaves the net points unknown");
        let a = tallies.iter().find(|tally| tally.identity == A).unwrap().at(150).unwrap();
        assert_eq!((a.gained, a.lost, a.net, a.net_victory_points, a.tag), (0, 2, -2, Some(-12), "AAA"));
    }
}
