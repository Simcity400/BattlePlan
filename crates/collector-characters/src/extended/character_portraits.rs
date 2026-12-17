use collector_primitives::{
    clock::qpc,
    table_capture::{Arena, CaptureRows},
};
use collector_projection::{
    projection::{Projection, Witness, held_input, ledger_table},
    table_conversion::unavailable,
};
use engine_allocation::{collect_vec, copy_vec, map_slice, owned_vec, reserve_exact};
use engine_native_memory::{Memory, walk::Outcome};
use replay_data::{rows::CharacterPortraitRow, rows::TableId, rows::tables};
use replay_frame::frame::TableInput;
use std::cell::RefCell;
pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::CharacterPortraits];

#[derive(Clone, Copy, Debug)]
pub struct CaptureContext {
    pub base: usize,
    pub game_state: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureReport {
    pub ticks: [u64; N],
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
    arena: usize,
}

collector_primitives::capacity_max!(Capacities { rows, arena });
impl Capacities {
    pub fn presize(
        &mut self,
        memory: &impl Memory,
        base: usize,
        state: usize,
    ) -> Result<(), &'static str> {
        let acquired = engine_native_politics::character_portraits::count_portraits(memory, base, state, Default::default());
        let count = collector_extended_support::demand::rows(acquired.outcome)?;
        collector_primitives::table_capture::grow_capacity(&mut self.rows, count.div_ceil(PARTS));
        collector_primitives::table_capture::grow_capacity(
            &mut self.arena,
            acquired.required.div_ceil(PARTS),
        );
        Ok(())
    }
}
pub const PARTS: usize = 4;

#[derive(Clone, Copy)]
struct Certificate {
    scope: (usize, usize, usize, bool),
    revision: (u64, u64),
    acquired: engine_native::cprovince::UnitOrderWalk,
    watched: bool,
}

pub struct Part {
    rows: CaptureRows<engine_native_politics::character_portraits::PortraitRow>,
    arena: Arena<engine_native_politics::character_portrait_entry::Row<engine_native_memory::capture_text::Owned>>,
    cache: engine_native_politics::portrait_cache::Cache,
    plan: collector_snapshots::snapshot_plan::SnapshotPlan,
    certified: Option<Certificate>,
    matched: Option<u64>,
    witness: Option<[u64; 6]>,
}

impl Part {
    fn new(c: &Capacities) -> Self {
        Self {
            rows: CaptureRows::new(c.rows),
            arena: Arena::new(c.arena),
            cache: engine_native_politics::portrait_cache::Cache::new(
                if cfg!(feature = "portrait_changes") {
                    c.rows
                } else {
                    0
                },
            )
            .map_err(collector_memory::terminal::io)
            .unwrap_or_else(|_| engine_native_politics::portrait_cache::Cache::empty()),
            plan: collector_snapshots::snapshot_plan::SnapshotPlan::default(),
            certified: None,
            matched: None,
            witness: None,
        }
    }
    pub fn vacant() -> Self {
        Self {
            rows: CaptureRows::new(0),
            arena: Arena::new(0),
            cache: engine_native_politics::portrait_cache::Cache::empty(),
            plan: collector_snapshots::snapshot_plan::SnapshotPlan::default(),
            certified: None,
            matched: None,
            witness: None,
        }
    }
    fn reset(&mut self) {
        self.witness = None;
        self.rows.reset();
        self.arena.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.arena.allocated_bytes()
            + self
                .arena
                .first
                .iter()
                .map(|entry| entry.identity.allocated_bytes())
                .sum::<usize>()
            + self.cache.allocated_bytes()
            + self.plan.allocated_bytes()
    }
    fn grow(&mut self, c: &mut Capacities) {
        self.rows.grow(&mut c.rows);
        self.arena.grow(&mut c.arena);
        if cfg!(feature = "portrait_changes")
            && self
                .cache
                .grow(c.rows)
                .map_err(collector_memory::terminal::io)
                .is_err()
        {
            return;
        }
        self.plan.prepare();
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        context: CaptureContext,
        part: usize,
        census: Option<&engine_native::ccharacter::manager::PortraitCensus>,
    ) -> u64 {
        self.capture_observed(
            memory,
            context,
            part,
            census,
            &crate::portrait_changes::Observer,
        )
    }

    pub fn capture_observed(
        &mut self,
        memory: &impl Memory,
        context: CaptureContext,
        part: usize,
        census: Option<&engine_native::ccharacter::manager::PortraitCensus>,
        observer: &dyn engine_native_politics::portrait_cache::Changes,
    ) -> u64 {
        let _reads = collector_memory::read_accounting::table(TableId::CharacterPortraits);
        let begin = qpc();
        self.reset();
        let before = observer.quiet_revision();
        let roster = collector_observers::roster_changes::roster();
        let before_any = observer.any_revision();
        let identities = census.and_then(|census| census.rows(context.base, context.game_state));
        let scope = (context.base, context.game_state, part, identities.is_some());
        let stamp = census.map(engine_native::ccharacter::manager::PortraitCensus::stamp);
        let same_census = identities.is_none_or(|rows| {
            (stamp.is_some() && self.matched == stamp)
                || self.cache.matches_census_strided(rows, part, PARTS)
        });
        let quiet_since =
            |previous: Certificate| previous.watched && Some(previous.revision) == before;
        let quiet_unchanged = before.is_some()
            && identities.is_some()
            && self
                .certified
                .is_some_and(|previous| previous.scope == scope && quiet_since(previous));
        let certified = before.is_some()
            && same_census
            && self.certified.is_some_and(|previous| {
                previous.scope == scope && (quiet_since(previous) || self.cache.unchanged(observer))
            });
        let quiet = certified && identities.is_some() && self.certified.is_some_and(quiet_since);
        self.matched = stamp.filter(|_| quiet);
        if quiet {
            crate::portrait_changes::record_quiet_part();
        }
        if quiet || self.plan.begin(memory, certified) {
            if before == observer.quiet_revision() {
                let previous = self.certified.expect("certified previous rows");
                let acquired = previous.acquired;
                self.certified = before.map(|revision| Certificate {
                    scope,
                    revision,
                    acquired,
                    watched: previous.watched,
                });
                self.rows.outcome = acquired.outcome;
                self.arena.len = acquired.len;
                self.arena.required = acquired.required;
                crate::portrait_changes::record(engine_native_politics::portrait_cache::Counts {
                    reused_characters: acquired.outcome.len() as u64,
                    reused_entries: acquired.len as u64,
                    ..Default::default()
                });
                crate::portrait_changes::record_planned_part();
                if quiet
                    && let (Some(revision), Some(token)) = (before, roster)
                    && collector_observers::roster_changes::roster() == roster
                {
                    self.witness = Some([
                        context.base as u64,
                        context.game_state as u64,
                        revision.0,
                        revision.1,
                        token.0,
                        token.1,
                    ]);
                }
                let ticks = qpc().saturating_sub(begin).max(0) as u64;
                crate::portrait_changes::record_work(true, ticks);
                return ticks;
            }
            self.invalidate();
            self.plan.begin(memory, false);
        }
        let observation = cfg!(feature = "portrait_changes").then_some((&mut self.cache, observer));
        let mut acquired = engine_native_politics::character_portraits::walk_portraits(
            &self.plan.view(memory),
            context.base,
            context.game_state,
            &mut self.rows.rows,
            &mut self.arena.first,
            engine_native_politics::character_portraits::PortraitWalk {
                part,
                parts: PARTS,
                observation,
                census,
                quiet_unchanged: cfg!(feature = "portrait_changes") && quiet_unchanged,
            },
        );
        if cfg!(feature = "portrait_changes")
            && quiet_unchanged
            && before != observer.quiet_revision()
        {
            acquired.outcome = Outcome::Unavailable {
                reason: "character portrait mutated during acquisition",
            };
            self.cache.invalidate();
        }
        if cfg!(feature = "portrait_changes") {
            crate::portrait_changes::record(self.cache.counts);
        }
        self.rows.outcome = acquired.outcome;
        self.arena.len = acquired.len;
        self.arena.required = acquired.required;
        let complete = matches!(acquired.outcome, Outcome::Rows { .. });
        let reusable_trace = complete
            && cfg!(feature = "portrait_changes")
            && self.cache.counts.read_characters == 0;
        if !self.plan.finish(reusable_trace) {
            self.rows.outcome = Outcome::Unavailable {
                reason: "character portrait prepared prefix differs",
            };
            self.cache.invalidate();
        }
        let watched = cfg!(feature = "portrait_changes") && self.cache.all_watched();
        self.certified = before
            .filter(|_| {
                complete
                    && before == observer.quiet_revision()
                    && before_any == observer.any_revision()
            })
            .map(|revision| Certificate {
                scope,
                revision,
                acquired,
                watched,
            });
        let ticks = qpc().saturating_sub(begin).max(0) as u64;
        crate::portrait_changes::record_work(false, ticks);
        ticks
    }

    fn invalidate(&mut self) {
        self.cache.invalidate();
        self.plan.invalidate();
        self.certified = None;
        self.matched = None;
        self.witness = None;
    }
}

pub struct Captured {
    parts: Vec<Part>,
    ordering: RefCell<Vec<(usize, usize)>>,
    terminal_failure: Option<&'static str>,
}
impl Captured {
    pub fn vacant() -> Self {
        Self {
            parts: Vec::new(),
            ordering: RefCell::default(),
            terminal_failure: None,
        }
    }

    pub fn with_capacities(c: &Capacities) -> Self {
        Self {
            parts: owned_vec(collect_vec((0..PARTS).map(|_| Part::new(c)))),
            ordering: RefCell::default(),
            terminal_failure: None,
        }
    }
    pub fn reset(&mut self) {
        self.terminal_failure = None;
        for part in &mut self.parts {
            part.reset();
        }
    }
    pub fn allocated_bytes(&self) -> usize {
        self.parts.iter().map(Part::allocated_bytes).sum::<usize>()
            + self.ordering.borrow().capacity() * size_of::<(usize, usize)>()
    }
    pub fn grow(&mut self, c: &mut Capacities) {
        for part in &mut self.parts {
            part.grow(c);
        }
    }
    pub fn take_part(&mut self, part: usize) -> Part {
        std::mem::replace(&mut self.parts[part], Part::vacant())
    }
    pub fn restore_part(&mut self, part: usize, mut share: Part) {
        if self.terminal_failure.is_some() {
            share.invalidate();
        }
        self.parts[part] = share;
    }


    pub fn fail_owned_capture(&mut self, reason: &'static str) -> CaptureReport {
        self.terminal_failure = Some(reason);
        for part in &mut self.parts {
            part.invalidate();
        }
        CaptureReport::default()
    }

    pub fn outcomes(&self) -> [Outcome; N] {
        if let Some(reason) = self.terminal_failure {
            return [Outcome::Unavailable { reason }];
        }
        let (mut len, mut unread) = (0_usize, 0_u32);
        for part in &self.parts {
            match part.rows.outcome {
                Outcome::Unavailable { reason } => return [Outcome::Unavailable { reason }],
                Outcome::Rows { len: rows } => len += rows,
                Outcome::Truncated {
                    len: rows,
                    unread_rows,
                } => {
                    len += rows;
                    unread = unread.saturating_add(unread_rows);
                }
            }
        }
        [if unread == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: unread,
            }
        }]
    }


    fn witness(&self) -> Option<Witness> {
        if self.terminal_failure.is_some() {
            return None;
        }
        let first = self.parts.first()?.witness?;
        self.parts
            .iter()
            .all(|part| part.witness == Some(first))
            .then(|| Witness::new(first))
    }

    pub fn table_inputs(&self, projection: Option<&mut Projection<'_>>) -> [TableInput; N] {
        [held_input::<tables::CharacterPortraits>(
            projection,
            self.witness(),
            |projection| {
                let [input] = self.projected(projection);
                input
            },
        )]
    }

    fn projected(&self, projection: Option<&mut Projection<'_>>) -> [TableInput; N] {
        let outcome = self.outcomes()[0];
        if let Outcome::Unavailable { reason } = outcome {
            return [unavailable(reason).into()];
        }
        let mut rows = self.ordering.borrow_mut();
        let additional = outcome.len().saturating_sub(rows.len());
        if reserve_exact(&mut rows, additional).is_err() {
            return [unavailable("collector allocation failed").into()];
        }
        for part in &self.parts {
            let Some(source) = part.rows.rows.get(..part.rows.outcome.len()) else {
                return [unavailable("walker row count exceeds allocated buffer").into()];
            };
            let Some(entries) = part.arena.first.get(..part.arena.len) else {
                return [unavailable("character portraits exceed captured arena").into()];
            };
            for row in source {
                let Some(_) = row.portraits[0]
                    .checked_add(row.portraits[1])
                    .and_then(|end| entries.get(row.portraits[0]..end))
                else {
                    return [unavailable("character portraits exceed captured arena").into()];
                };
            }
        }
        if rows.len() != outcome.len()
            || rows.iter().any(|&(part, row)| {
                self.parts
                    .get(part)
                    .is_none_or(|part| row >= part.rows.outcome.len())
            })
        {
            rows.clear();
            for (part, share) in self.parts.iter().enumerate() {
                rows.extend((0..share.rows.outcome.len()).map(|row| (part, row)));
            }
        }
        let character = |&(part, row): &(usize, usize)| self.parts[part].rows.rows[row].character;
        if !rows
            .windows(2)
            .all(|pair| character(&pair[0]) < character(&pair[1]))
        {
            rows.sort_unstable_by_key(character);
        }
        if rows
            .windows(2)
            .any(|pair| character(&pair[0]) == character(&pair[1]))
        {
            return [unavailable("duplicate character portrait identity").into()];
        }
        [ledger_table::<tables::CharacterPortraits, _, u32>(
            projection,
            outcome,
            &rows,
            |entry| u128::from(character(entry)),
            |_, &(part, row), record| {
                let part = &self.parts[part];
                let row = &part.rows.rows[row];
                let portraits =
                    &part.arena.first[row.portraits[0]..row.portraits[0] + row.portraits[1]];
                record.word(portraits.len() as i64);
                for portrait in portraits {
                    record.word(
                        (u64::from(portrait.category) | (u64::from(portrait.size) << 32)) as i64,
                    );
                    record.word(
                        (u64::from(portrait.kind) | (u64::from(portrait.is_set) << 32)) as i64,
                    );
                    record.bytes(Some(portrait.identity.as_bytes()));
                }
                Some(row.character)
            },
            |(part, r)| {
                let part = &self.parts[*part];
                let r = &part.rows.rows[*r];
                CharacterPortraitRow {
                    character: r.character,
                    portraits: owned_vec(map_slice(
                        &part.arena.first[r.portraits[0]..r.portraits[0] + r.portraits[1]],
                        |p| replay_data::rows::CharacterPortrait {
                            category: p.category,
                            size: p.size,
                            is_set: p.is_set,
                            kind: p.kind,
                            identity: owned_vec(copy_vec(p.identity.as_bytes())),
                        },
                    )),
                }
            },
        )]
    }
}
