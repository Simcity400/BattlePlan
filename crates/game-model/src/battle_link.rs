use std::collections::BTreeMap;

pub const NO_BATTLE_FOR_SINKING: &str = "The recording names no battle for this sinking";
pub const AMBIGUOUS_BATTLE: &str = "More than one battle with this reference was live then";
pub const BATTLE_NOT_RECORDED_AT_HOUR: &str = "The battle wasn't recorded at this hour";
pub const PLACE_NOT_RECORDED: &str = "Place not recorded";
pub const LEAD_ATTACKER_NOT_RECORDED: &str = "The recording does not name the battle's primary attacker";
pub const LEAD_TAG_NOT_RECORDED: &str = "The recording does not name the attacker's country";
pub const NO_PLAYABLE_HOURS: &str = "The recording has no hours of this battle to play";
pub const SCOPE_MISMATCH: &str = "This battle belongs to a different recording or branch";
pub const OCCURRENCE_KEY_MISSING: &str = "The log row carries no recorded battle key";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Scope {
    pub revision: String,
    pub branch: u64,
}

impl Scope {
    pub fn new(revision: impl Into<String>, branch: u64) -> Self {
        Self { revision: revision.into(), branch }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OccurrenceId {
    pub born: i32,
    pub id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BattleKind {
    Land,
    Naval,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HourSpan {
    pub first: i32,
    pub last: i32,
}

impl HourSpan {
    pub const fn new(first: i32, last: i32) -> Option<Self> {
        if first <= last {
            Some(Self { first, last })
        } else {
            None
        }
    }

    pub const fn contains(self, hour: i32) -> bool {
        self.first <= hour && hour <= self.last
    }

    pub fn clamped_through(self, as_of_hour: i32) -> Option<Self> {
        Self::new(self.first, self.last.min(as_of_hour))
    }
}

pub fn merge_spans(spans: impl IntoIterator<Item = HourSpan>) -> Vec<HourSpan> {
    let mut items: Vec<HourSpan> = spans.into_iter().filter(|s| s.first <= s.last).collect();
    items.sort_unstable_by_key(|s| (s.first, s.last));
    let mut out: Vec<HourSpan> = Vec::with_capacity(items.len());
    for span in items {
        match out.last_mut() {
            Some(prev) if i64::from(span.first) <= i64::from(prev.last) + 1 => {
                prev.last = prev.last.max(span.last);
            }
            _ => out.push(span),
        }
    }
    out
}

pub fn clamp_open_span(open_from: i32, as_of_hour: i32, dark_runs: &[HourSpan]) -> Option<HourSpan> {
    if open_from > as_of_hour {
        return None;
    }
    let mut cap = as_of_hour;
    for run in dark_runs {
        if run.last < open_from {
            continue;
        }
        if run.first <= open_from {
            return None;
        }
        cap = cap.min(run.first.saturating_sub(1));
    }
    HourSpan::new(open_from, cap)
}

pub fn encode_spans(spans: &[HourSpan]) -> String {
    let mut out = String::new();
    for (index, span) in spans.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!("{}:{}", span.first, span.last));
    }
    out
}

pub fn parse_spans(text: &str) -> Option<Vec<HourSpan>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for part in text.split(',') {
        let (first, last) = part.split_once(':')?;
        let first: i32 = parse_i32(first)?;
        let last: i32 = parse_i32(last)?;
        out.push(HourSpan::new(first, last)?);
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LandBattleKey {
    pub combat: u64,
    pub start_hour: i32,
    pub result_only_hour: Option<i32>,
}

impl LandBattleKey {
    pub fn encode(self) -> String {
        match self.result_only_hour {
            Some(written) => format!("land:{}:{}:{written}", self.combat, self.start_hour),
            None => format!("land:{}:{}", self.combat, self.start_hour),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let rest = text.strip_prefix("land:")?;
        let mut parts = rest.split(':');
        let combat = parse_u64(parts.next()?)?;
        let start_hour = parse_i32(parts.next()?)?;
        let result_only_hour = match parts.next() {
            Some(written) => Some(parse_i32(written)?),
            None => None,
        };
        parts.next().is_none().then_some(Self { combat, start_hour, result_only_hour })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NavalBattleKey {
    Live { combat: u64, first_hour: i32 },
    Result { id: u64 },
}

impl NavalBattleKey {
    pub fn encode(self) -> String {
        match self {
            Self::Live { combat, first_hour } => format!("combat:{combat}:{first_hour}"),
            Self::Result { id } => format!("result:{id}"),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        if let Some(rest) = text.strip_prefix("combat:") {
            let mut parts = rest.split(':');
            let combat = parse_u64(parts.next()?)?;
            let first_hour = parse_i32(parts.next()?)?;
            return parts.next().is_none().then_some(Self::Live { combat, first_hour });
        }
        if let Some(rest) = text.strip_prefix("result:") {
            return Some(Self::Result { id: parse_u64(rest)? });
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NavalCombatRef(pub u64);

impl NavalCombatRef {
    pub fn encode(self) -> String {
        format!("combat-ref:{}", self.0)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let raw = text.strip_prefix("combat-ref:")?;
        let combat = parse_u64(raw)?;
        (combat != 0).then_some(Self(combat))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResultRef {
    pub id: u64,
    pub from_hour: i32,
    pub result_hour: i32,
}

impl ResultRef {
    pub fn encode(self) -> String {
        format!("{}:{}:{}", self.id, self.from_hour, self.result_hour)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(':');
        let id = parse_u64(parts.next()?)?;
        let from_hour = parse_i32(parts.next()?)?;
        let result_hour = parse_i32(parts.next()?)?;
        parts.next().is_none().then_some(Self { id, from_hour, result_hour })
    }

    pub const fn available_from(self) -> i32 {
        if self.from_hour >= self.result_hour {
            self.from_hour
        } else {
            self.result_hour
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceSpan {
    pub combat: u64,
    pub start_hour: i32,
    pub end_hour: i32,
}

pub fn encode_source_spans(spans: &[SourceSpan]) -> String {
    let mut out = String::new();
    for (index, span) in spans.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!("{}:{}:{}", span.combat, span.start_hour, span.end_hour));
    }
    out
}

pub fn parse_source_spans(text: &str) -> Option<Vec<SourceSpan>> {
    if text.is_empty() {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for part in text.split(',') {
        let mut pieces = part.split(':');
        let combat = parse_u64(pieces.next()?)?;
        let start_hour = parse_i32(pieces.next()?)?;
        let end_hour = parse_i32(pieces.next()?)?;
        if pieces.next().is_some() {
            return None;
        }
        out.push(SourceSpan { combat, start_hour, end_hour });
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveIncarnation {
    pub first_hour: i32,
    pub last_hour: i32,
    pub deletion_hour: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResultSourceLink {
    pub result_id: u64,
    pub result_hour: i32,
    pub from_hour: i32,
    pub start_hour: i32,
    pub end_hour: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SinkingLinkRefusal {
    NoBattle,
    Ambiguous,
    NotRecordedAtHour,
}

impl SinkingLinkRefusal {
    pub const fn message(self) -> &'static str {
        match self {
            Self::NoBattle => NO_BATTLE_FOR_SINKING,
            Self::Ambiguous => AMBIGUOUS_BATTLE,
            Self::NotRecordedAtHour => BATTLE_NOT_RECORDED_AT_HOUR,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SinkingMatch {
    Linked {
        combat: u64,
        live_first_hour: Option<i32>,
        result: Option<ResultRef>,
    },
    Unlinked(SinkingLinkRefusal),
}

pub fn proven_deletion_hour(
    gone: bool,
    last_hour: i32,
    as_of_hour: i32,
    combats_complete_at_last: bool,
    combats_complete_at_next: bool,
    restarted_at_next: bool,
) -> Option<i32> {
    if !gone || restarted_at_next || !combats_complete_at_last || !combats_complete_at_next {
        return None;
    }
    let next = last_hour.checked_add(1)?;
    (next <= as_of_hour).then_some(next)
}

pub fn resolve_sinking(
    combat: u64,
    sink_hour: i32,
    incarnations: &[LiveIncarnation],
    result_links: &[ResultSourceLink],
) -> SinkingMatch {
    if combat == 0 {
        return SinkingMatch::Unlinked(SinkingLinkRefusal::NoBattle);
    }

    let mut exact_live: Option<LiveIncarnation> = None;
    let mut exact_count = 0usize;
    for &inc in incarnations {
        if inc.first_hour <= sink_hour && sink_hour <= inc.last_hour {
            exact_count += 1;
            if exact_count > 1 {
                return SinkingMatch::Unlinked(SinkingLinkRefusal::Ambiguous);
            }
            exact_live = Some(inc);
        }
    }

    let live = if let Some(one) = exact_live {
        Some(one)
    } else {
        let mut deleted_live: Option<LiveIncarnation> = None;
        let mut deleted_count = 0usize;
        for &inc in incarnations {
            if inc.deletion_hour == Some(sink_hour) {
                deleted_count += 1;
                if deleted_count > 1 {
                    return SinkingMatch::Unlinked(SinkingLinkRefusal::Ambiguous);
                }
                deleted_live = Some(inc);
            }
        }
        deleted_live
    };

    let mut matched_results: BTreeMap<u64, ResultRef> = BTreeMap::new();
    for &link in result_links {
        if link.start_hour <= sink_hour && sink_hour <= link.end_hour {
            matched_results
                .entry(link.result_id)
                .and_modify(|held| {
                    held.from_hour = held.from_hour.min(link.from_hour);
                    held.result_hour = held.result_hour.min(link.result_hour);
                })
                .or_insert(ResultRef {
                    id: link.result_id,
                    from_hour: link.from_hour,
                    result_hour: link.result_hour,
                });
        }
    }
    if matched_results.len() > 1 {
        return SinkingMatch::Unlinked(SinkingLinkRefusal::Ambiguous);
    }
    let result = matched_results.into_values().next();

    match (live, result) {
        (Some(inc), Some(res)) => {
            if inc.first_hour > res.result_hour {
                return SinkingMatch::Unlinked(SinkingLinkRefusal::NotRecordedAtHour);
            }
            SinkingMatch::Linked {
                combat,
                live_first_hour: Some(inc.first_hour),
                result: Some(res),
            }
        }
        (None, Some(res)) => SinkingMatch::Linked {
            combat,
            live_first_hour: None,
            result: Some(res),
        },
        (Some(inc), None) => SinkingMatch::Linked {
            combat,
            live_first_hour: Some(inc.first_hour),
            result: None,
        },
        (None, None) => SinkingMatch::Unlinked(SinkingLinkRefusal::NotRecordedAtHour),
    }
}

pub fn gate_sinking_at_hour(matched: SinkingMatch, as_of_hour: i32) -> (SinkingMatch, Option<i32>) {
    match matched {
        SinkingMatch::Linked { combat, live_first_hour, result } => {
            if let Some(first) = live_first_hour
                && first > as_of_hour
            {
                return (SinkingMatch::Unlinked(SinkingLinkRefusal::NotRecordedAtHour), Some(first));
            }
            if let Some(res) = result {
                let at = res.available_from();
                if at > as_of_hour {
                    return match live_first_hour {
                        Some(first) => (
                            SinkingMatch::Linked { combat, live_first_hour: Some(first), result: None },
                            Some(at),
                        ),
                        None => (SinkingMatch::Unlinked(SinkingLinkRefusal::NotRecordedAtHour), Some(at)),
                    };
                }
            }
            (SinkingMatch::Linked { combat, live_first_hour, result }, None)
        }
        unlinked => (unlinked, None),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observer {
    pub slot: u32,
    pub tag: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CombatSelection {
    Land(u64),
    Naval(u64),
    NavalResult(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BattleLink {
    pub scope: Scope,
    pub occurrence: OccurrenceId,
    pub kind: BattleKind,
    pub combat: Option<u64>,
    pub live_spans: Vec<HourSpan>,
    pub province: Option<u32>,
    pub lead_slot: Option<u32>,
    pub lead_tag: Option<String>,
    pub lead_missing: Option<String>,
    pub result: Option<ResultRef>,
    pub start_hour: i32,
    pub end_hour: Option<i32>,
    pub end_seen: bool,
    pub within_hour: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BattleSelection {
    pub scope: Scope,
    pub occurrence: OccurrenceId,
    pub kind: BattleKind,
    pub combat: Option<u64>,
    pub live_spans: Vec<HourSpan>,
    pub province: Option<u32>,
    pub lead_slot: Option<u32>,
    pub lead_tag: Option<String>,
    pub lead_missing: Option<String>,
    pub result: Option<ResultRef>,
    pub start_hour: i32,
    pub end_hour: Option<i32>,
    pub end_seen: bool,
    pub as_of_hour: i32,
    pub playback_span: Option<HourSpan>,
    pub initial_hour: i32,
    pub within_hour: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkResolution {
    Linked(BattleLink),
    Unlinked {
        scope: Scope,
        occurrence: OccurrenceId,
        reason: String,
    },
}

impl BattleLink {
    pub fn for_scope(&self, scope: &Scope) -> Result<&Self, &'static str> {
        if self.scope == *scope {
            Ok(self)
        } else {
            Err(SCOPE_MISMATCH)
        }
    }

    pub fn observer(&self) -> Result<Observer, &str> {
        match (self.lead_slot, self.lead_tag.as_deref()) {
            (Some(slot), Some(tag)) if !tag.is_empty() => Ok(Observer { slot, tag: tag.to_owned() }),
            (Some(_), _) => Err(self.lead_missing.as_deref().unwrap_or(LEAD_TAG_NOT_RECORDED)),
            (None, _) => Err(self.lead_missing.as_deref().unwrap_or(LEAD_ATTACKER_NOT_RECORDED)),
        }
    }

    pub fn at_hour(
        &self,
        as_of_hour: i32,
        branch_span: HourSpan,
        initial_hour: Option<i32>,
    ) -> Result<BattleSelection, String> {
        let result = self.result.filter(|r| r.available_from() <= as_of_hour);
        let live_spans: Vec<HourSpan> = self
            .live_spans
            .iter()
            .filter_map(|span| span.clamped_through(as_of_hour))
            .collect();

        if self.kind == BattleKind::Naval && self.combat.is_none() && result.is_none() {
            return Err(BATTLE_NOT_RECORDED_AT_HOUR.to_owned());
        }
        if live_spans.is_empty() && result.is_none() && self.start_hour > as_of_hour {
            return Err(BATTLE_NOT_RECORDED_AT_HOUR.to_owned());
        }

        let end_hour = self.end_hour.filter(|&e| e <= as_of_hour);
        let still_live = live_spans.last().is_some_and(|s| s.last == as_of_hour);
        let ongoing = result.is_none() && (still_live || (!self.end_seen && end_hour.is_none()));
        let end_seen = !ongoing && (self.end_seen || result.is_some() || end_hour.is_some());
        let cap = as_of_hour.min(branch_span.last);
        let live_last = live_spans.last().map(|s| s.last);

        let playback_span = match self.kind {
            BattleKind::Land => {
                let first = self.start_hour.max(branch_span.first);
                if first > cap {
                    None
                } else {
                    let raw_last = if ongoing {
                        cap
                    } else {
                        end_hour.or(live_last).unwrap_or(first)
                    };
                    HourSpan::new(first, raw_last.min(cap).max(first))
                }
            }
            BattleKind::Naval => {
                let live_end = if ongoing { Some(as_of_hour) } else { live_last };
                let first = match (live_end, result) {
                    (None, Some(res)) => res.from_hour,
                    _ => self.start_hour,
                }
                .max(branch_span.first);
                let ending = if ongoing {
                    None
                } else {
                    live_end.map(|last| last.saturating_add(1))
                };
                let raw_end = if ongoing {
                    Some(as_of_hour)
                } else if let Some(res) = result {
                    Some(res.from_hour)
                } else {
                    ending
                };
                raw_end
                    .filter(|_| first <= cap)
                    .and_then(|end| HourSpan::new(first, end.min(cap).max(first)))
            }
        };

        let initial_hour = match (playback_span, initial_hour) {
            (Some(span), Some(wanted)) => wanted.clamp(span.first, span.last),
            (Some(span), None) => span.first,
            (None, Some(wanted)) => wanted,
            (None, None) => self.start_hour,
        };

        Ok(BattleSelection {
            scope: self.scope.clone(),
            occurrence: self.occurrence,
            kind: self.kind,
            combat: self.combat,
            live_spans,
            province: self.province,
            lead_slot: self.lead_slot,
            lead_tag: self.lead_tag.clone(),
            lead_missing: self.lead_missing.clone(),
            result,
            start_hour: self.start_hour,
            end_hour,
            end_seen,
            as_of_hour,
            playback_span,
            initial_hour,
            within_hour: self.within_hour && self.start_hour > branch_span.first,
        })
    }
}

impl BattleSelection {
    pub fn for_scope(&self, scope: &Scope) -> Result<&Self, &'static str> {
        if self.scope == *scope {
            Ok(self)
        } else {
            Err(SCOPE_MISMATCH)
        }
    }

    pub fn observer(&self) -> Result<Observer, &str> {
        match (self.lead_slot, self.lead_tag.as_deref()) {
            (Some(slot), Some(tag)) if !tag.is_empty() => Ok(Observer { slot, tag: tag.to_owned() }),
            (Some(_), _) => Err(self.lead_missing.as_deref().unwrap_or(LEAD_TAG_NOT_RECORDED)),
            (None, _) => Err(self.lead_missing.as_deref().unwrap_or(LEAD_ATTACKER_NOT_RECORDED)),
        }
    }

    pub fn selection_at(&self, local_hour: i32) -> Result<CombatSelection, &'static str> {
        match self.kind {
            BattleKind::Land => {
                if let Some(combat) = self.combat
                    && self.live_spans.iter().any(|span| span.contains(local_hour))
                {
                    Ok(CombatSelection::Land(combat))
                } else {
                    Err(BATTLE_NOT_RECORDED_AT_HOUR)
                }
            }
            BattleKind::Naval => {
                if let Some(res) = self.result
                    && local_hour >= res.from_hour
                {
                    return Ok(CombatSelection::NavalResult(res.id));
                }
                if let Some(combat) = self.combat
                    && self.live_spans.iter().any(|span| span.contains(local_hour))
                {
                    Ok(CombatSelection::Naval(combat))
                } else {
                    Err(BATTLE_NOT_RECORDED_AT_HOUR)
                }
            }
        }
    }

    pub fn map_tab_refusal(&self) -> Option<&'static str> {
        self.province.is_none().then_some(PLACE_NOT_RECORDED)
    }

    pub fn battle_tab_refusal(&self, local_hour: i32) -> Option<&str> {
        if self.playback_span.is_none() {
            return Some(NO_PLAYABLE_HOURS);
        }
        if let Err(why) = self.selection_at(local_hour) {
            return Some(why);
        }
        if let Err(why) = self.observer() {
            return Some(why);
        }
        None
    }
}

fn parse_u64(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn parse_i32(text: &str) -> Option<i32> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_keys_and_spans_round_trip_and_reject_malformed_input() {
        let live_land = LandBattleKey { combat: u64::MAX, start_hour: -12, result_only_hour: None };
        assert_eq!(LandBattleKey::parse(&live_land.encode()), Some(live_land));
        let res_land = LandBattleKey { combat: 42, start_hour: 100, result_only_hour: Some(105) };
        assert_eq!(LandBattleKey::parse(&res_land.encode()), Some(res_land));
        assert_eq!(LandBattleKey::parse("land:+42:100"), None);
        assert_eq!(LandBattleKey::parse("land:42:100:105:extra"), None);

        let live_naval = NavalBattleKey::Live { combat: u64::MAX - 5, first_hour: 200 };
        assert_eq!(NavalBattleKey::parse(&live_naval.encode()), Some(live_naval));
        let res_naval = NavalBattleKey::Result { id: 777 };
        assert_eq!(NavalBattleKey::parse(&res_naval.encode()), Some(res_naval));
        assert_eq!(NavalBattleKey::parse("combat:7"), None);
        assert_eq!(NavalBattleKey::parse("result:+7"), None);

        assert_eq!(NavalCombatRef::parse(&NavalCombatRef(99).encode()), Some(NavalCombatRef(99)));
        assert_eq!(NavalCombatRef::parse("combat-ref:0"), None);

        let spans = merge_spans([
            HourSpan::new(10, 12).unwrap(),
            HourSpan::new(2, 3).unwrap(),
            HourSpan::new(4, 6).unwrap(),
            HourSpan::new(11, 14).unwrap(),
        ]);
        assert_eq!(spans, vec![HourSpan { first: 2, last: 6 }, HourSpan { first: 10, last: 14 }]);
        assert_eq!(parse_spans(&encode_spans(&spans)), Some(spans));

        let dark = [HourSpan { first: 5, last: 7 }, HourSpan { first: 15, last: 18 }];
        assert_eq!(clamp_open_span(2, 20, &dark), Some(HourSpan { first: 2, last: 4 }));
        assert_eq!(clamp_open_span(6, 20, &dark), None);
        assert_eq!(clamp_open_span(8, 20, &dark), Some(HourSpan { first: 8, last: 14 }));
        assert_eq!(clamp_open_span(19, 25, &dark), Some(HourSpan { first: 19, last: 25 }));
    }

    #[test]
    fn resolve_sinking_handles_live_deletion_reused_ambiguous_merged_and_causal_gating() {
        assert_eq!(
            resolve_sinking(0, 101, &[], &[]),
            SinkingMatch::Unlinked(SinkingLinkRefusal::NoBattle)
        );
        assert_eq!(SinkingLinkRefusal::NoBattle.message(), NO_BATTLE_FOR_SINKING);

        let inc_early = LiveIncarnation {
            first_hour: 100,
            last_hour: 101,
            deletion_hour: proven_deletion_hour(true, 101, 106, true, true, false),
        };
        assert_eq!(inc_early.deletion_hour, Some(102));

        let inc_reused = LiveIncarnation { first_hour: 105, last_hour: 106, deletion_hour: None };
        let res_early = ResultSourceLink {
            result_id: 50,
            result_hour: 104,
            from_hour: 104,
            start_hour: 100,
            end_hour: 104,
        };

        let at_101 = resolve_sinking(9, 101, &[inc_early, inc_reused], &[res_early]);
        assert_eq!(
            at_101,
            SinkingMatch::Linked {
                combat: 9,
                live_first_hour: Some(100),
                result: Some(ResultRef { id: 50, from_hour: 104, result_hour: 104 }),
            }
        );

        assert_eq!(
            gate_sinking_at_hour(at_101, 103),
            (SinkingMatch::Linked { combat: 9, live_first_hour: Some(100), result: None }, Some(104))
        );
        assert_eq!(gate_sinking_at_hour(at_101, 104), (at_101, None));

        assert_eq!(resolve_sinking(9, 102, &[inc_early, inc_reused], &[res_early]), at_101);
        assert_eq!(
            resolve_sinking(9, 105, &[inc_early, inc_reused], &[res_early]),
            SinkingMatch::Linked { combat: 9, live_first_hour: Some(105), result: None }
        );

        let merged = resolve_sinking(12, 103, &[], &[ResultSourceLink { result_id: 50, result_hour: 104, from_hour: 104, start_hour: 103, end_hour: 104 }]);
        assert_eq!(
            gate_sinking_at_hour(merged, 103),
            (SinkingMatch::Unlinked(SinkingLinkRefusal::NotRecordedAtHour), Some(104))
        );
        assert_eq!(
            gate_sinking_at_hour(merged, 104),
            (SinkingMatch::Linked { combat: 12, live_first_hour: None, result: Some(ResultRef { id: 50, from_hour: 104, result_hour: 104 }) }, None)
        );

        let gap_del = proven_deletion_hour(true, 102, 106, true, false, false);
        assert_eq!(gap_del, None);
        assert_eq!(
            resolve_sinking(14, 103, &[LiveIncarnation { first_hour: 101, last_hour: 102, deletion_hour: gap_del }], &[]),
            SinkingMatch::Unlinked(SinkingLinkRefusal::NotRecordedAtHour)
        );

        let restarted_del = proven_deletion_hour(true, 102, 106, true, true, true);
        assert_eq!(restarted_del, None);

        let overlapping = [
            LiveIncarnation { first_hour: 100, last_hour: 104, deletion_hour: None },
            LiveIncarnation { first_hour: 102, last_hour: 105, deletion_hour: None },
        ];
        assert_eq!(
            resolve_sinking(9, 103, &overlapping, &[]),
            SinkingMatch::Unlinked(SinkingLinkRefusal::Ambiguous)
        );
        assert_eq!(SinkingLinkRefusal::Ambiguous.message(), AMBIGUOUS_BATTLE);

        let two_results = [
            ResultSourceLink { result_id: 50, result_hour: 104, from_hour: 104, start_hour: 100, end_hour: 104 },
            ResultSourceLink { result_id: 51, result_hour: 104, from_hour: 104, start_hour: 101, end_hour: 104 },
        ];
        assert_eq!(
            resolve_sinking(9, 103, &[], &two_results),
            SinkingMatch::Unlinked(SinkingLinkRefusal::Ambiguous)
        );
    }

    #[test]
    fn battle_selection_scopes_gates_results_and_reports_tab_refusals() {
        let scope = Scope::new("rev-1", 1);
        let link = BattleLink {
            scope,
            occurrence: OccurrenceId { born: 100, id: 0 },
            kind: BattleKind::Naval,
            combat: Some(9),
            live_spans: vec![HourSpan { first: 100, last: 101 }],
            province: None,
            lead_slot: Some(1),
            lead_tag: Some("KQA".to_owned()),
            lead_missing: None,
            result: Some(ResultRef { id: 50, from_hour: 107, result_hour: 106 }),
            start_hour: 100,
            end_hour: Some(106),
            end_seen: true,
            within_hour: false,
        };
        assert_eq!(link.for_scope(&Scope::new("rev-1", 2)), Err(SCOPE_MISMATCH));
        assert_eq!(link.for_scope(&Scope::new("rev-2", 1)), Err(SCOPE_MISMATCH));

        let branch = HourSpan { first: 100, last: 110 };
        let at_103 = link.at_hour(103, branch, Some(101)).unwrap();
        assert_eq!(at_103.result, None);
        assert_eq!(at_103.playback_span, Some(HourSpan { first: 100, last: 102 }));
        assert_eq!(at_103.initial_hour, 101);
        assert_eq!(at_103.selection_at(101), Ok(CombatSelection::Naval(9)));
        assert_eq!(at_103.selection_at(102), Err(BATTLE_NOT_RECORDED_AT_HOUR));
        assert_eq!(at_103.map_tab_refusal(), Some(PLACE_NOT_RECORDED));
        assert_eq!(at_103.battle_tab_refusal(101), None);

        let at_107 = link.at_hour(107, branch, Some(102)).unwrap();
        assert_eq!(at_107.result, Some(ResultRef { id: 50, from_hour: 107, result_hour: 106 }));
        assert_eq!(at_107.playback_span, Some(HourSpan { first: 100, last: 107 }));
        assert_eq!(at_107.initial_hour, 102);
        assert_eq!(at_107.selection_at(101), Ok(CombatSelection::Naval(9)));
        assert_eq!(at_107.selection_at(106), Err(BATTLE_NOT_RECORDED_AT_HOUR));
        assert_eq!(at_107.selection_at(107), Ok(CombatSelection::NavalResult(50)));
    }
}
