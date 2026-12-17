use crate::land_events::{LIVE, Observer};
use crate::land_events::Drain;
use collector_primitives::table_capture::{grow_capacity, grow_vec};
use engine_allocation as allocation;
use engine_native_memory::walk::Outcome;
use engine_land_inputs::land_edges as edges;
use replay_data::{
    rows::CombatLogObserverRow, rows::DestroyedDivisionsRow, rows::LandCombatEdgesRow,
    rows::LandCombatResultsRow, rows::LandDivisionDamageRow, rows::LandEquipmentLoss,
    rows::LandEventCoverageRow, rows::LandResultSide, rows::LandSideLosses, rows::TableId,
    rows::TableRows,
};
use replay_frame::frame::TableView;
pub const N: usize = 6;
pub const TABLES: [TableId; N] = [
    TableId::LandCombatResults,
    TableId::DestroyedDivisions,
    TableId::LandEventCoverage,
    TableId::LandCombatEdges,
    TableId::LandCombatResultObservers,
    TableId::LandDivisionDamage,
];
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    pub words: usize,
}

collector_primitives::capacity_max!(Capacities { words });
pub struct Captured {
    words: Vec<u64>,
    drained: Option<Drain>,
    damage: Vec<LandDivisionDamageRow>,
    damage_refused: Option<&'static str>,
}
impl Captured {
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities::default())
    }
    /// # Safety
    /// Caller must own the active session's capture or publication failure path when invalidating
    /// live land-event observation.
    pub unsafe fn fail(&mut self, hour: i32, reason: &'static str) {
        // SAFETY: Caller owns the capture or publication failure path for land events.
        self.drained = Some(unsafe { crate::land_events::lost_drain(hour, reason) });
        self.damage.clear();
        self.damage_refused = Some(reason);
    }
    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            words: allocation::owned_vec(allocation::default_vec(c.words)),
            drained: None,
            damage: Vec::new(),
            damage_refused: None,
        }
    }
    pub fn reset(&mut self) {
        self.drained = None;
        self.damage.clear();
        self.damage_refused = None;
    }
    pub fn allocated_bytes(&self) -> usize {
        self.words.capacity() * size_of::<u64>()
            + self.damage.capacity() * size_of::<LandDivisionDamageRow>()
    }
    /// # Safety
    /// Caller holds exclusive `&mut` access to this frame while land-event storage stays live for
    /// the active session (or an isolated test) and teardown is excluded. Different frames may grow
    /// concurrently across spool and sizing threads because `land_events::prepare` locks `LOG_SWAP`.
    pub unsafe fn grow(&mut self, c: &mut Capacities) {
        self.grow_from(&LIVE, c);
    }

    pub(crate) fn grow_from(&mut self, observer: &Observer, c: &mut Capacities) {
        observer.prepare();
        c.words = c.words.max(observer.capacity());
        if let Some(d) = self.drained {
            grow_capacity(&mut c.words, d.required);
        }
        grow_vec(&mut self.words, c.words);
    }
    /// # Safety
    /// Only the admitted hour's sole observer boundary (or an isolated test owning land-event
    /// observation) may drain the shared land-event log and install offered storage while storage
    /// remains live and teardown is excluded.
    pub unsafe fn drain(&mut self, hour: i32, invalidating: bool) -> u64 {
        self.drain_from(&LIVE, hour, invalidating)
    }

    pub(crate) fn drain_from(&mut self, observer: &Observer, hour: i32, invalidating: bool) -> u64 {
        let start = collector_primitives::clock::qpc();
        let drained = observer.drain(&mut self.words, hour, invalidating);
        self.drained = Some(drained);
        let mut fold = observer.damage.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.damage_refused = if drained.complete {
            fold.apply(&self.words[..drained.words], drained.first, (drained.from_hour, drained.to_hour), &mut self.damage).err()
        } else {
            fold.clear();
            self.damage.clear();
            Some(drained.reason)
        };
        drop(fold);
        observer.install_offered();
        collector_primitives::clock::qpc()
            .saturating_sub(start)
            .max(0) as u64
    }

    /// # Safety
    /// Caller must hold hourly capture admission for the active session (or an isolated test
    /// owning land-event observation) so global casualty-read loss accounting belongs to this pass.
    pub unsafe fn lost_casualty_reads(&mut self, count: u64) {
        self.lost_casualty_reads_from(&LIVE, count);
    }

    pub(crate) fn lost_casualty_reads_from(&mut self, observer: &Observer, count: u64) {
        if count != 0 {
            let lost = observer.lost_casualty_reads(count);
            if let Some(drain) = &mut self.drained {
                drain.lost = drain.lost.max(lost);
            }
        }
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        let coverage = if self.drained.is_some() {
            Outcome::Rows { len: 1 }
        } else {
            Outcome::Unavailable {
                reason: "land event drain unavailable",
            }
        };
        let counts = self
            .drained
            .map_or(Err("land event drain unavailable"), |d| {
                if d.complete {
                    counts(&self.words[..d.words])
                } else {
                    Err(d.reason)
                }
            });
        let withheld = !crate::land_events::edges_armed();
        let damage = if withheld {
            Outcome::Unavailable { reason: EDGES_WITHHELD }
        } else if !crate::land_events::damage_armed() {
            Outcome::Unavailable { reason: DAMAGE_WITHHELD }
        } else if let Some(reason) = self.damage_refused {
            Outcome::Unavailable { reason }
        } else {
            Outcome::Rows { len: self.damage.len() }
        };
        match counts {
            Ok([a, b, c, d]) => [
                Outcome::Rows { len: a },
                Outcome::Rows { len: b },
                coverage,
                if withheld {
                    Outcome::Unavailable { reason: EDGES_WITHHELD }
                } else {
                    Outcome::Rows { len: c }
                },
                Outcome::Rows { len: d },
                damage,
            ],
            Err(reason) => [
                Outcome::Unavailable { reason },
                Outcome::Unavailable { reason },
                coverage,
                Outcome::Unavailable { reason },
                Outcome::Unavailable { reason },
                Outcome::Unavailable { reason },
            ],
        }
    }
    pub fn tables(&self) -> [TableView; N] {
        self.tables_with(crate::land_events::edges_withheld(), crate::land_events::damage_withheld())
    }

    fn tables_with(&self, edges_withheld: Option<String>, damage_withheld: Option<String>) -> [TableView; N] {
        let Some(d) = self.drained else {
            return std::array::from_fn(|_| TableView::Unavailable {
                reason: "land event drain unavailable".into(),
            });
        };
        let mut coverage = LandEventCoverageRow {
            id: 0,
            epoch: d.epoch,
            from_hour: d.from_hour,
            to_hour: d.to_hour,
            complete: d.complete,
            lost_events: d.lost,
        };
        let result = if d.complete {
            decode(&self.words[..d.words], d.first, d.to_hour).and_then(
                |(results, destroyed, mut edges, observers)| {
                    if results
                        .iter()
                        .any(|r| r.end_hour < d.from_hour || r.end_hour > d.to_hour)
                        || destroyed
                            .iter()
                            .any(|r| r.hour < d.from_hour || r.hour > d.to_hour)
                    {
                        return Err("land event timestamp outside observed interval");
                    }
                    let edges = if edges.iter().any(|r| r.hour < d.from_hour || r.hour > d.to_hour)
                    {
                        Err(EDGE_OUTSIDE_INTERVAL)
                    } else {
                        edges.sort_unstable_by_key(|row| (row.combat, row.id));
                        Ok(edges)
                    };
                    Ok((results, destroyed, edges, observers))
                },
            )
        } else {
            Err(d.reason)
        };
        match result {
            Ok((results, destroyed, edges, observers)) => {
                let edges_refused = edges.as_ref().err().map(|reason| (*reason).to_owned());
                [
                TableView::Complete(TableRows::LandCombatResults(results)),
                TableView::Complete(TableRows::DestroyedDivisions(destroyed)),
                coverage_table(coverage),
                match (edges_withheld.clone(), edges) {
                    (Some(reason), _) => TableView::Unavailable { reason },
                    (None, Err(reason)) => TableView::Unavailable {
                        reason: reason.into(),
                    },
                    (None, Ok(edges)) => TableView::Complete(TableRows::LandCombatEdges(edges)),
                },
                TableView::Complete(TableRows::LandCombatResultObservers(observers)),
                self.damage_table(edges_withheld.or(edges_refused), damage_withheld),
                ]
            }
            Err(reason) => {
                coverage.complete = false;
                [
                    TableView::Unavailable {
                        reason: reason.into(),
                    },
                    TableView::Unavailable {
                        reason: reason.into(),
                    },
                    coverage_table(coverage),
                    TableView::Unavailable {
                        reason: reason.into(),
                    },
                    TableView::Unavailable {
                        reason: reason.into(),
                    },
                    TableView::Unavailable {
                        reason: reason.into(),
                    },
                ]
            }
        }
    }

    fn damage_table(&self, edges_withheld: Option<String>, damage_withheld: Option<String>) -> TableView {
        if let Some(reason) = edges_withheld.or(damage_withheld) {
            return TableView::Unavailable { reason };
        }
        if let Some(reason) = self.damage_refused {
            return TableView::Unavailable { reason: reason.into() };
        }
        let mut rows = match allocation::collect_vec(self.damage.iter().cloned()) {
            Ok(rows) => rows,
            Err(_) => return collector_projection::table_conversion::unavailable("collector allocation failed"),
        };
        rows.sort_unstable_by_key(|row| (row.combat, row.id));
        TableView::Complete(TableRows::LandDivisionDamage(rows))
    }
}
fn coverage_table(row: LandEventCoverageRow) -> TableView {
    match allocation::collect_vec([row]) {
        Ok(rows) => TableView::Complete(TableRows::LandEventCoverage(rows)),
        Err(_) => {
            collector_projection::table_conversion::unavailable("collector allocation failed")
        }
    }
}
const EDGES_WITHHELD: &str = "land combat edge hooks withheld";
const DAMAGE_WITHHELD: &str = "division damage hook withheld";
const EDGE_OUTSIDE_INTERVAL: &str = "land combat edge timestamp outside observed interval";
const _: () = {
    assert!(edges::COMBAT_UNREADABLE == LandCombatEdgesRow::COMBAT_UNREADABLE);
    assert!(edges::DIVISION_UNREADABLE == LandCombatEdgesRow::DIVISION_UNREADABLE);
    assert!(edges::SIDE_UNKNOWN == LandCombatEdgesRow::SIDE_UNKNOWN);
    assert!(edges::HOUR_UNREADABLE == LandCombatEdgesRow::HOUR_UNREADABLE);
    assert!(edges::NO_SIDE == LandCombatEdgesRow::NO_SIDE);
};

fn counts(words: &[u64]) -> Result<[usize; 4], &'static str> {
    let mut counts = [0; 4];
    let mut at = 0;
    while at < words.len() {
        let size = usize::try_from(words[at]).map_err(|_| "land event size overflow")?;
        let end = at
            .checked_add(size)
            .filter(|end| size >= 4 && *end <= words.len())
            .ok_or("land event framing invalid")?;
        match words[at + 1] {
            0 => counts[0] += 1,
            1 | 7 => counts[1] += 1,
            edges::OPENED => {
                let members = words.get(at + 5).copied().ok_or("land event framing invalid")?;
                counts[2] += usize::try_from(members)
                    .map_err(|_| "land event size overflow")?
                    .max(1);
            }
            edges::EXITED => counts[2] += 1,
            edges::HIT => {}
            9 => counts[3] += 1,
            2..=6 | 8 => {}
            _ => return Err("land event kind unsupported"),
        };
        at = end;
    }
    Ok(counts)
}
struct Words<'a> {
    words: &'a [u64],
    at: usize,
}
impl Words<'_> {
    fn word(&mut self) -> Result<u64, &'static str> {
        let word = *self.words.get(self.at).ok_or("land event record short")?;
        self.at += 1;
        Ok(word)
    }
    fn tags(&mut self) -> Result<Vec<u32>, &'static str> {
        let count = usize::try_from(self.word()?).map_err(|_| "land tag count overflow")?;
        if count > self.words.len() - self.at {
            return Err("land tag list short");
        }
        let mut tags = allocation::vec(count).map_err(|_| "collector allocation failed")?;
        for _ in 0..count {
            tags.push(self.word()? as u32);
        }
        Ok(tags)
    }
    fn null_tag(&mut self) -> Result<Vec<u8>, &'static str> {
        let len = self.word()?;
        let len = usize::try_from(len).map_err(|_| "null tag length overflow")?;
        if len.div_ceil(8) > self.words.len() - self.at {
            return Err("null tag payload short");
        }
        let mut bytes = allocation::vec(len).map_err(|_| "collector allocation failed")?;
        for _ in 0..len.div_ceil(8) {
            let word = self.word()?.to_le_bytes();
            let n = (len - bytes.len()).min(8);
            bytes.extend_from_slice(&word[..n]);
        }
        Ok(bytes)
    }
    fn losses(&mut self) -> Result<LandSideLosses, &'static str> {
        let manpower = self.word()? as i32;
        let count = usize::try_from(self.word()?).map_err(|_| "land loss count overflow")?;
        if count > (self.words.len() - self.at) / 2 {
            return Err("land loss pool short");
        }
        let mut equipment = allocation::vec(count).map_err(|_| "collector allocation failed")?;
        for _ in 0..count {
            equipment.push(LandEquipmentLoss {
                variant: self.word()?,
                amount_raw: self.word()? as i64,
            });
        }
        Ok(LandSideLosses {
            manpower,
            equipment,
        })
    }
    fn side(&mut self) -> Result<LandResultSide, &'static str> {
        let outcome_flags = self.word()? as u8;
        let progress = self.word()? as i64;
        let countries = self.tags()?;
        let secondary_countries = self.tags()?;
        let count = usize::try_from(self.word()?).map_err(|_| "land commander count overflow")?;
        if count > (self.words.len() - self.at) / 3 {
            return Err("land commander candidates short");
        }
        let mut commander = 0;
        let mut selected_skill = 0;
        let mut selected_category = 0;
        for _ in 0..count {
            let handle = self.word()?;
            let skill = self.word()? as i32;
            let category = self.word()? as i32;
            if handle != 0
                && (commander == 0
                    || skill > selected_skill
                    || (skill == selected_skill && selected_category == 0 && category == 1))
            {
                commander = handle;
                selected_skill = skill;
                selected_category = category;
            }
        }
        Ok(LandResultSide {
            countries,
            secondary_countries,
            commander,
            outcome_flags,
            progress,
        })
    }
}
type Decoded = (
    Vec<LandCombatResultsRow>,
    Vec<DestroyedDivisionsRow>,
    Vec<LandCombatEdgesRow>,
    Vec<CombatLogObserverRow>,
);

fn edge_hour(word: u64, to_hour: i32, withheld: &mut u8) -> i32 {
    edges::unpack(word).unwrap_or_else(|| {
        *withheld |= edges::HOUR_UNREADABLE;
        to_hour
    })
}

fn decode(words: &[u64], first: u64, to_hour: i32) -> Result<Decoded, &'static str> {
    let mut at = 0;
    let mut results = Vec::new();
    let mut destroyed = Vec::new();
    let mut edge_rows = Vec::new();
    let mut verdicts = std::collections::HashMap::new();
    let mut participants = std::collections::HashMap::new();
    let mut commanders = std::collections::HashMap::new();
    let mut histories = std::collections::HashMap::new();
    let mut losses = std::collections::HashMap::new();
    let mut observers: std::collections::HashMap<
        u64,
        Vec<replay_data::rows::LandTerminalObserver>,
    > = std::collections::HashMap::new();
    let mut destructions = std::collections::HashMap::new();
    while at < words.len() {
        let size = usize::try_from(words[at]).map_err(|_| "land event length overflow")?;
        if size < 4 {
            return Err("land event record invalid");
        }
        let end = at
            .checked_add(size)
            .filter(|end| *end <= words.len())
            .ok_or("land event length exceeds drain")?;
        let mut reader = Words {
            words: &words[at + 1..end],
            at: 0,
        };
        let kind = reader.word()?;
        let id = first + at as u64;
        match kind {
            0 | 3 => {
                let combat = reader.word()?;
                let province = reader.word()? as u32;
                let day = reader.word()? as i32;
                let duration = reader.word()? as i32;
                let end_hour = reader.word()? as i32;
                let winners = reader.word()? as u8;
                let border_war = reader.word()? != 0;
                let packed = reader.word()?;
                let sides = [reader.side()?, reader.side()?];
                let border_end_flags = [packed as u8, (packed >> 8) as u8, (packed >> 16) as u8];
                let border_terminating = [(packed >> 24) as u8, (packed >> 32) as u8];
                if !border_war
                    && winners
                        != engine_land_inputs::land_events::winners(
                            sides.each_ref().map(|s| s.outcome_flags),
                            sides.each_ref().map(|s| s.progress),
                        )
                {
                    return Err("land result verdict differs from raw inputs");
                }
                let row = LandCombatResultsRow {
                    id,
                    combat,
                    province,
                    day,
                    duration,
                    end_hour,
                    winners,
                    border_war,
                    border_end_flags,
                    border_terminating,
                    history_countries: Default::default(),
                    on_action_winners: None,
                    history_tags: Default::default(),
                    sides,
                    losses: Default::default(),
                    observers: Default::default(),
                };
                if kind == 3 {
                    if insert(&mut participants, combat, row.sides)? {
                        return Err("duplicate termination participants");
                    }
                } else {
                    allocation::reserve_push_batch(&mut results, 1)
                        .map_err(|_| "collector allocation failed")?;
                    results.push(row);
                }
            }
            1 => {
                let division = reader.word()?;
                let owner = reader.word()? as u32;
                let killer_country = reader.word()? as u32;
                let killer_division = reader.word()?;
                let province = reader.word()? as u32;
                let destination = reader.word()? as u32;
                let hour = reader.word()? as i32;
                let count = usize::try_from(reader.word()?)
                    .map_err(|_| "destroyed combat count overflow")?;
                if count > reader.words.len() - reader.at {
                    return Err("destroyed combat list short");
                }
                let mut combats =
                    allocation::vec(count).map_err(|_| "collector allocation failed")?;
                for _ in 0..count {
                    combats.push(reader.word()?);
                }
                allocation::reserve_push_batch(&mut destroyed, 1)
                    .map_err(|_| "collector allocation failed")?;
                allocation::reserve_map(&mut destructions, 1)
                    .map_err(|_| "collector allocation failed")?;
                destructions.insert(id, destroyed.len());
                destroyed.push(DestroyedDivisionsRow {
                    id,
                    division,
                    owner,
                    killer_country,
                    killer_division: Some(killer_division),
                    province,
                    destination: Some(destination),
                    combats,
                    hour,
                    triggering_combat: None,
                    combat_province: None,
                });
            }
            2 => {
                let combat = reader.word()?;
                let packed = reader.word()?;
                let inputs = [
                    reader.word()?,
                    reader.word()?,
                    reader.word()?,
                    reader.word()?,
                ];
                if insert(&mut verdicts, combat, (packed, inputs))? {
                    return Err("duplicate border verdict");
                }
            }
            4 => {
                let combat = reader.word()?;
                let leaders = [reader.word()?, reader.word()?];
                let winner = reader.word()? as u8;
                if winner != 1 && winner != 2 {
                    return Err("land on-action winner invalid");
                }
                if insert(&mut commanders, combat, (leaders, winner))? {
                    return Err("duplicate termination commanders");
                }
            }
            5 => {
                let combat = reader.word()?;
                let countries = [reader.word()? as u32, reader.word()? as u32];
                let tags = [reader.null_tag()?, reader.null_tag()?];
                if insert(&mut histories, combat, (countries, tags))? {
                    return Err("duplicate final history projection");
                }
            }
            6 => {
                let entry = reader.word()?;
                let killer = reader.word()?;
                let index = destructions
                    .remove(&entry)
                    .ok_or("killer observation has no destruction entry")?;
                destroyed[index].killer_division = Some(killer);
            }
            7 => {
                let hour = reader.word()? as i32;
                let division = reader.word()?;
                let owner = reader.word()? as u32;
                let killer_country = reader.word()? as u32;
                let province = reader.word()? as u32;
                let combat_province = reader.word()? as u32;
                let triggering_combat = reader.word()?;
                let count = usize::try_from(reader.word()?)
                    .map_err(|_| "destroyed combat count overflow")?;
                if count > reader.words.len() - reader.at {
                    return Err("destroyed combat list short");
                }
                let mut combats =
                    allocation::vec(count).map_err(|_| "collector allocation failed")?;
                for _ in 0..count {
                    combats.push(reader.word()?);
                }
                allocation::reserve_push_batch(&mut destroyed, 1)
                    .map_err(|_| "collector allocation failed")?;
                destroyed.push(DestroyedDivisionsRow {
                    id,
                    division,
                    owner,
                    killer_country,
                    killer_division: None,
                    province,
                    destination: None,
                    combats,
                    hour,
                    triggering_combat: Some(triggering_combat),
                    combat_province: Some(combat_province),
                });
            }
            8 => {
                let combat = reader.word()?;
                let sides = [reader.losses()?, reader.losses()?];
                if insert(&mut losses, combat, sides)? {
                    return Err("duplicate terminal land losses");
                }
            }
            9 => {
                let combat = reader.word()?;
                let side = reader.word()?;
                let kind = reader.word()?;
                if side > 1 || kind > u8::MAX as u64 {
                    return Err("terminal observer identity invalid");
                }
                let item = reader.word()?;
                let values = [
                    reader.word()?,
                    reader.word()?,
                    reader.word()?,
                    reader.word()?,
                    reader.word()?,
                ];
                if !observers.contains_key(&combat) {
                    allocation::reserve_map(&mut observers, 1)
                        .map_err(|_| "collector allocation failed")?;
                }
                let rows = observers.entry(combat).or_default();
                allocation::reserve_push_batch(rows, 1)
                    .map_err(|_| "collector allocation failed")?;
                rows.push(replay_data::rows::LandTerminalObserver {
                    attacker: side == 0,
                    kind: kind as u8,
                    item,
                    values,
                });
            }
            edges::OPENED => {
                let combat = reader.word()?;
                let hour_word = reader.word()?;
                let mut withheld = reader.word()? as u8;
                let hour = edge_hour(hour_word, to_hour, &mut withheld);
                let count = usize::try_from(reader.word()?)
                    .map_err(|_| "land opening count overflow")?;
                if count > (reader.words.len() - reader.at) / edges::MEMBER_WORDS {
                    return Err("land opening roster short");
                }
                allocation::reserve_push_batch(&mut edge_rows, count.max(1))
                    .map_err(|_| "collector allocation failed")?;
                if count == 0 {
                    edge_rows.push(LandCombatEdgesRow {
                        id,
                        kind: LandCombatEdgesRow::OPENED,
                        hour,
                        combat,
                        side: LandCombatEdgesRow::NO_SIDE,
                        withheld,
                        ..Default::default()
                    });
                }
                for _ in 0..count {
                    let member = id + 1 + reader.at as u64;
                    let packed = reader.word()?;
                    let division = reader.word()?;
                    let side = packed as u8;
                    if side > 1 {
                        return Err("land opening side invalid");
                    }
                    edge_rows.push(LandCombatEdgesRow {
                        id: member,
                        kind: LandCombatEdgesRow::OPENED,
                        hour,
                        combat,
                        division: (division != 0).then_some(division),
                        side,
                        manpower: edges::unpack(reader.word()?),
                        casualties_before: edges::unpack(reader.word()?),
                        casualties_after: None,
                        withheld: withheld | (packed >> 8) as u8,
                        pending_strength_raw: None,
                    });
                }
            }
            edges::EXITED => {
                let combat = reader.word()?;
                let hour_word = reader.word()?;
                let mut withheld = reader.word()? as u8;
                let hour = edge_hour(hour_word, to_hour, &mut withheld);
                let side = reader.word()? as u8;
                let division = reader.word()?;
                if side > 1 && side != LandCombatEdgesRow::NO_SIDE {
                    return Err("land exit side invalid");
                }
                let casualties_before = edges::unpack(reader.word()?);
                let casualties_after = edges::unpack(reader.word()?);
                let manpower = edges::unpack(reader.word()?);
                let pool = reader.word()? as i64;
                allocation::reserve_push_batch(&mut edge_rows, 1)
                    .map_err(|_| "collector allocation failed")?;
                edge_rows.push(LandCombatEdgesRow {
                    id,
                    kind: LandCombatEdgesRow::EXITED,
                    hour,
                    combat,
                    division: (division != 0).then_some(division),
                    side,
                    casualties_before,
                    casualties_after,
                    manpower,
                    withheld: withheld & !edges::POOL_UNREADABLE,
                    pending_strength_raw: (withheld & edges::POOL_UNREADABLE == 0).then_some(pool),
                });
            }
            edges::HIT => reader.at = reader.words.len(),
            _ => return Err("land event kind unsupported"),
        }
        if reader.at != reader.words.len() {
            return Err("land event trailing words");
        }
        at = end;
    }
    for result in results.iter_mut().filter(|r| r.border_war) {
        let (packed, inputs) = verdicts
            .remove(&result.combat)
            .ok_or("border verdict missing")?;
        let flags = [packed as u8, (packed >> 8) as u8, (packed >> 16) as u8];
        if flags != result.border_end_flags {
            return Err("border flags differ");
        }
        result.border_terminating = [(packed >> 24) as u8, (packed >> 32) as u8];
        for n in 0..2 {
            result.sides[n].outcome_flags = inputs[n * 2] as u8;
            result.sides[n].progress = inputs[n * 2 + 1] as i64;
        }
        result.winners =
            engine_land_inputs::land_events::border_winners(flags, result.border_terminating)?;
    }
    let mut result_observers = Vec::new();
    for result in &mut results {
        let (countries, tags) = histories
            .remove(&result.combat)
            .ok_or("final history projection missing")?;
        result.history_countries = countries;
        result.history_tags = tags;
        result.losses = losses
            .remove(&result.combat)
            .ok_or("terminal land losses missing")?;
        let combat_observers = observers
            .remove(&result.combat)
            .ok_or("terminal observers missing")?;
        for attacker in [true, false] {
            if combat_observers
                .iter()
                .filter(|r| {
                    r.attacker == attacker
                        && r.kind == engine_land_inputs::combat_log_events::OBSERVER_STATE as u8
                })
                .count()
                != 1
            {
                return Err("terminal observer side state missing or repeated");
            }
        }
        allocation::reserve_push_batch(&mut result_observers, combat_observers.len())
            .map_err(|_| "collector allocation failed")?;
        let mut ordinal = 0u64;
        for attacker in [true, false] {
            for obs in combat_observers.iter().filter(|r| r.attacker == attacker) {
                let mut row = CombatLogObserverRow::from_fact(
                    result.combat,
                    obs.attacker,
                    obs.kind,
                    obs.item,
                    obs.values,
                )?;
                row.ordinal = ordinal;
                ordinal += 1;
                result_observers.push(row);
            }
        }
        if let Some(sides) = participants.remove(&result.combat) {
            let (leaders, winner) = commanders
                .remove(&result.combat)
                .ok_or("termination commanders missing")?;
            result.on_action_winners = Some(winner);
            for (n, side) in sides.into_iter().enumerate() {
                result.sides[n].countries = side.countries;
                result.sides[n].secondary_countries = side.secondary_countries;
                result.sides[n].commander = leaders[n];
            }
        }
    }
    if !participants.is_empty() || !commanders.is_empty() {
        return Err("termination snapshot has no final result");
    }
    if !verdicts.is_empty() {
        return Err("border verdict has no entry snapshot");
    }
    if !losses.is_empty() {
        return Err("terminal land losses have no final result");
    }
    if !observers.is_empty() {
        return Err("terminal observers have no final result");
    }
    if !histories.is_empty() {
        return Err("history projection has no final result");
    }
    if !destructions.is_empty() {
        return Err("destruction killer observation missing");
    }
    result_observers.sort_unstable_by_key(CombatLogObserverRow::key);
    Ok((results, destroyed, edge_rows, result_observers))
}
fn insert<T>(
    entries: &mut std::collections::HashMap<u64, T>,
    key: u64,
    value: T,
) -> Result<bool, &'static str> {
    if entries.contains_key(&key) {
        return Ok(true);
    }
    allocation::reserve_map(entries, 1).map_err(|_| "collector allocation failed")?;
    entries.insert(key, value);
    Ok(false)
}
