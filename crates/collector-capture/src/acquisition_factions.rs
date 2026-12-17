use collector_primitives::clock::qpc;
use collector_states::acquisition_gather::{Report as GatherReport, Request as GatherRequest};
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::cfaction::{self, system as cfaction_system};
use engine_native_intelligence::country_memory::Cache;

#[derive(Default)]
pub(crate) struct Names {
    rows: Vec<cfaction::Row>,
    bytes: Vec<u8>,
    bytes_len: usize,
    required_bytes: usize,
}

impl Names {
    pub(crate) fn take(rows: &mut Vec<cfaction::Row>, bytes: &mut Vec<u8>) -> Self {
        Self {
            rows: std::mem::take(rows),
            bytes: std::mem::take(bytes),
            bytes_len: 0,
            required_bytes: 0,
        }
    }

    fn restore(self, rows: &mut Vec<cfaction::Row>, bytes: &mut Vec<u8>) {
        *rows = self.rows;
        *bytes = self.bytes;
    }

    fn walk(&mut self, memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
        let names = cfaction::walk(memory, base, game_state, &mut self.rows, &mut self.bytes);
        self.bytes_len = names.bytes_len;
        self.required_bytes = names.required_bytes;
        names.outcome
    }
}

pub(crate) struct Request {
    pub countries: engine_allocation::SharedBox<Cache>,
    pub factions: GatherRequest<Names>,
    pub members: GatherRequest<Vec<cfaction_system::MemberRow>>,
    pub(crate) goal_store: Option<Box<collector_factions::faction_goals::Store>>,
    pub(crate) goals: collector_factions::faction_goals::Captured,
    pub(crate) companion_store: Option<Box<collector_factions::faction_companions::Store>>,
    pub(crate) companions: collector_factions::faction_companions::Captured,
    pub force_full: bool,
}

impl Request {
    pub(crate) fn restore(
        self,
        factions: &mut Vec<cfaction::Row>,
        names: &mut Vec<u8>,
        members: &mut Vec<cfaction_system::MemberRow>,
    ) -> (usize, usize) {
        let payload = self.factions.payload;
        let lengths = (payload.bytes_len, payload.required_bytes);
        payload.restore(factions, names);
        self.members.restore(members);
        lengths
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Report {
    pub factions: GatherReport,
    pub members: GatherReport,
    pub ticks: [u64; 2],
    pub(crate) goal_ticks: u64,
    pub(crate) companion_ticks: u64,
}

impl Report {
    pub(crate) fn failed(reason: &'static str) -> Self {
        Self {
            factions: GatherReport {
                result: Outcome::Unavailable { reason },
            },
            members: GatherReport {
                result: Outcome::Unavailable { reason },
            },
            ticks: [0; 2],
            goal_ticks: 0,
            companion_ticks: 0,
        }
    }
}

pub(crate) fn run(request: &mut Request, memory: &impl Memory) -> Report {
    run_with(request, memory)
}

fn run_with(request: &mut Request, memory: &impl Memory) -> Report {
    let _factions_reads =
        collector_memory::read_accounting::table(replay_data::rows::TableId::Factions);
    let cached = request.countries.view(memory);
    let names = &mut request.factions;
    let (members, members_ticks) = {
        let _members_reads =
            collector_memory::read_accounting::table(replay_data::rows::TableId::FactionMembers);
        let members = &mut request.members;
        let (base, game_state) = (members.base, members.game_state);
        let started = qpc();
        let members =
            members.run(|rows| cfaction_system::walk_members(&cached, base, game_state, rows));
        let members_ticks = qpc().saturating_sub(started).max(0) as u64;
        (members, members_ticks)
    };
    let started = qpc();
    let (base, game_state) = (names.base, names.game_state);
    let mut goal_ticks = 0;
    let mut companion_ticks = 0;
    let factions = if request.goal_store.is_some() || request.companion_store.is_some() {
        // SAFETY: this Factions worker holds the native world's quiescent acquisition lease and
        // the registries' capture side alone, which is all three growth calls need, whichever of
        // the goal and companion stores the request holds.
        unsafe {
            collector_factions::faction_goal_changes::install_growth();
            collector_factions::faction_companion_changes::install_growth();
            collector_observers::country_input_changes::accumulator_install_growth();
        }
        let changes = collector_factions::faction_goal_changes::Observer;
        let companions = collector_factions::faction_companion_changes::Observer;
        if let Some(store) = request.goal_store.as_mut() {
            store.begin(&changes, request.force_full);
        }
        if let Some(store) = request.companion_store.as_mut() {
            store.begin(&companions, request.force_full);
        }
        let mut complete = false;
        let report = names.run(|payload| {
            let (names, identity_complete) = cfaction::walk_with(
                &cached,
                base,
                game_state,
                &mut payload.rows,
                &mut payload.bytes,
                |pointer, id| {
                    if let Some(store) = request.goal_store.as_mut() {
                        store.visit(&cached, base, pointer, id, &changes);
                    }
                    if let Some(store) = request.companion_store.as_mut() {
                        store.visit(&cached, base, pointer, id, &companions);
                    }
                },
            );
            payload.bytes_len = names.bytes_len;
            payload.required_bytes = names.required_bytes;
            complete = identity_complete;
            names.outcome
        });
        if let Some(store) = request.goal_store.as_mut() {
            let finish = qpc();
            // SAFETY: Admitted faction worker records goal demand for the active session.
            unsafe { store.finish(complete, &changes, &mut request.goals) };
            goal_ticks = store.read_ticks + qpc().saturating_sub(finish).max(0) as u64;
        }
        if let Some(store) = request.companion_store.as_mut() {
            let read_ticks = store.ticks();
            let rest_started = qpc();
            // SAFETY: Admitted faction worker records companion/account demand for the active session.
            unsafe {
                store.acquire_accounts(
                    &cached,
                    base,
                    game_state,
                    &companions,
                    if matches!(members.result, Outcome::Rows { .. }) {
                        &request.members.payload
                    } else {
                        &[]
                    },
                );
                store.finish(complete, &companions, &mut request.companions);
            }
            companion_ticks = read_ticks + qpc().saturating_sub(rest_started).max(0) as u64;
        }
        report
    } else {
        names.run(|payload| payload.walk(&cached, base, game_state))
    };
    let faction_ticks = (qpc().saturating_sub(started).max(0) as u64)
        .saturating_sub(goal_ticks.saturating_add(companion_ticks));
    Report {
        factions,
        members,
        ticks: [faction_ticks, members_ticks],
        goal_ticks,
        companion_ticks,
    }
}
