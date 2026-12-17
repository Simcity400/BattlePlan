use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use viewer_layer_core::playhead_host::whole_picture_drawn;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FallbackKey {
    pub recording: String,
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Probing {
        failures: BTreeSet<String>,
        excused: BTreeSet<String>,
        frames_needed: u32,
        frames_seen: u32,
    },
    Confirmed {
        failures: BTreeSet<String>,
        excused: BTreeSet<String>,
    },
    Restored { excused: BTreeSet<String> },
}

impl Decision {
    pub fn under(&self) -> Under {
        match self {
            Self::Probing { failures, .. } | Self::Confirmed { failures, .. } => Under::Recording {
                failures: failures.clone(),
            },
            Self::Restored { excused } => Under::Mods {
                excused: excused.clone(),
            },
        }
    }

    pub fn reason(&self) -> Option<String> {
        let (failures, verb) = match self {
            Self::Probing { failures, .. } => (
                failures,
                "the map checks whether the recording alone refuses the same",
            ),
            Self::Confirmed { failures, .. } => {
                (failures, "the recording alone does not refuse the same")
            }
            Self::Restored { .. } => return None,
        };
        Some(format!(
            "{verb}: {}",
            failures.iter().cloned().collect::<Vec<_>>().join("; ")
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Under {
    Mods { excused: BTreeSet<String> },
    Recording { failures: BTreeSet<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    pub key: FallbackKey,
    pub under: Under,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub built: Built,
    pub refusals: BTreeSet<String>,
    pub settled: bool,
}

#[derive(Debug, Default)]
struct State {
    decision: Option<Decision>,
    seen: BTreeSet<String>,
    modded: u32,
}

#[derive(Debug, Default)]
pub struct Fallbacks {
    states: BTreeMap<FallbackKey, State>,
}

pub type Shared = Arc<Mutex<Fallbacks>>;

pub fn recording(source_id: &str, revision: &str) -> String {
    format!("{source_id}@{revision}")
}

pub fn lock(shared: &Shared) -> std::sync::MutexGuard<'_, Fallbacks> {
    shared.lock().unwrap_or_else(|error| error.into_inner())
}

impl Fallbacks {
    pub fn decisions(&self, recording: &str) -> BTreeMap<FallbackKey, Decision> {
        self.states
            .iter()
            .filter(|(key, _)| key.recording == recording)
            .filter_map(|(key, state)| Some((key.clone(), state.decision.clone()?)))
            .collect()
    }

    pub fn under(&self, key: &FallbackKey) -> Under {
        self.states
            .get(key)
            .and_then(|state| state.decision.as_ref())
            .map_or(
                Under::Mods {
                    excused: BTreeSet::new(),
                },
                Decision::under,
            )
    }

    pub fn current(&self, built: &Built) -> bool {
        self.under(&built.key) == built.under
    }

    pub fn adopt(&mut self, key: FallbackKey, decision: Decision) {
        let state = self.states.entry(key).or_default();
        if state
            .decision
            .as_ref()
            .is_none_or(|held| matches!(held, Decision::Restored { .. }))
        {
            state.decision = Some(decision);
            state.seen.clear();
        }
    }

    pub fn reduce(&mut self, reports: Vec<Report>) -> BTreeSet<FallbackKey> {
        let mut changed = BTreeSet::new();
        let mut by_key: BTreeMap<FallbackKey, Vec<Report>> = BTreeMap::new();
        for report in reports {
            if self.current(&report.built) {
                by_key
                    .entry(report.built.key.clone())
                    .or_default()
                    .push(report);
            }
        }
        for (key, reports) in by_key {
            let under = self.under(&key);
            let state = self.states.entry(key.clone()).or_default();
            let settled = reports.iter().any(|report| report.settled);
            let refused: BTreeSet<String> = reports
                .into_iter()
                .flat_map(|report| report.refusals)
                .collect();
            match under {
                Under::Mods { excused } => {
                    let failures: BTreeSet<String> =
                        refused.difference(&excused).cloned().collect();
                    if failures.is_empty() {
                        state.modded = state.modded.saturating_add(u32::from(settled));
                        continue;
                    }
                    state.decision = Some(Decision::Probing {
                        failures,
                        excused,
                        frames_needed: state.modded,
                        frames_seen: 0,
                    });
                    state.seen.clear();
                    state.modded = 0;
                    changed.insert(key);
                }
                Under::Recording { .. } => {
                    state.seen.extend(refused);
                    let Some(decision) = state.decision.as_mut() else {
                        continue;
                    };
                    let (failures, excused) = match decision {
                        Decision::Probing {
                            failures, excused, ..
                        }
                        | Decision::Confirmed { failures, excused } => {
                            (failures.clone(), excused.clone())
                        }
                        Decision::Restored { .. } => continue,
                    };
                    if failures.is_subset(&state.seen) {
                        *decision = Decision::Restored {
                            excused: excused.union(&failures).cloned().collect(),
                        };
                        state.seen.clear();
                        changed.insert(key);
                        continue;
                    }
                    if let Decision::Probing {
                        frames_needed,
                        frames_seen,
                        ..
                    } = decision
                    {
                        *frames_seen = frames_seen.saturating_add(u32::from(settled));
                        if settled && *frames_seen >= (*frames_needed).max(1) {
                            *decision = Decision::Confirmed { failures, excused };
                        }
                    }
                }
            }
        }
        changed
    }
}

pub fn settled(
    drew: bool,
    requested: (replay_data::BranchId, i32),
    rendered: Option<(replay_data::BranchId, i32)>,
    shown: Option<(replay_data::BranchId, i32, bool)>,
    loading: bool,
) -> bool {
    drew && rendered == Some(requested)
        && shown.is_some_and(|(branch, hour, failed)| {
            branch == requested.0 && whole_picture_drawn(!failed, Some(hour), requested.1..=requested.1)
        })
        && !loading
}
