use crate::local_subunit_changes::{Changes, Counts, equipment_content_quiet};
use engine_allocation as allocation;
use engine_deployment::{
    cdeployment_status as native, cdeployment_status::Deployment,
    cdeployment_status::HeldLocalSubunits, cdeployment_status::LocalRequirement,
    cdeployment_status::LocalSelection, cdeployment_status::LocalSubunitRow,
    cdeployment_status::LocalSubunitWalk,
    subunit_designs,
    unit_bonuses,
};
use engine_native_memory::walk::Outcome;
use std::{cell::Cell, ops::Range};

#[derive(Clone, Debug)]
struct HeldCountry {
    pointer: usize,
    slot: u32,
    id: u32,
    deployment: Deployment,
    certificate: Option<(u64, u64)>,
    rows: Range<usize>,
}

#[derive(Default)]
struct DesignStore {
    quiet: Option<(u64, u64)>,
    equipment_quiet: Option<(u64, u64)>,
    globals: Range<usize>,
    countries: Vec<HeldCountry>,
    rows: Vec<subunit_designs::Row>,
    values: Vec<i64>,
    requirements: Vec<LocalRequirement>,
    tokens: Vec<u32>,
    grants: Vec<unit_bonuses::Grant>,
    grant_stats: Vec<unit_bonuses::Stat>,
    next: Vec<HeldCountry>,
}

impl DesignStore {
    fn forget(&mut self) {
        self.quiet = None;
        self.equipment_quiet = None;
        self.globals = 0..0;
        self.countries.clear();
        self.rows.clear();
        self.values.clear();
        self.requirements.clear();
        self.tokens.clear();
        self.grants.clear();
        self.grant_stats.clear();
        self.next.clear();
    }

    fn allocated_bytes(&self) -> usize {
        (self.countries.capacity() + self.next.capacity()) * size_of::<HeldCountry>()
            + self.rows.capacity() * size_of::<subunit_designs::Row>()
            + self.values.capacity() * size_of::<i64>()
            + self.requirements.capacity() * size_of::<LocalRequirement>()
            + self.tokens.capacity() * size_of::<u32>()
            + self.grants.capacity() * size_of::<unit_bonuses::Grant>()
            + self.grant_stats.capacity() * size_of::<unit_bonuses::Stat>()
    }

    #[allow(clippy::too_many_arguments)]
    fn hold(
        &mut self,
        quiet: (u64, u64),
        equipment_quiet: (u64, u64),
        globals: Range<usize>,
        rows: &[subunit_designs::Row],
        values: &[i64],
        requirements: &[LocalRequirement],
        tokens: &[u32],
        grants: &[unit_bonuses::Grant],
        grant_stats: &[unit_bonuses::Stat],
    ) {
        let copied = allocation::advisory(|| {
            self.rows.clear();
            self.values.clear();
            self.requirements.clear();
            self.tokens.clear();
            self.grants.clear();
            self.grant_stats.clear();
            allocation::reserve(&mut self.rows, rows.len())?;
            allocation::reserve(&mut self.values, values.len())?;
            allocation::reserve(&mut self.requirements, requirements.len())?;
            allocation::reserve(&mut self.tokens, tokens.len())?;
            allocation::reserve(&mut self.grants, grants.len())?;
            allocation::reserve(&mut self.grant_stats, grant_stats.len())
        });
        if copied.is_err() {
            self.forget();
            return;
        }
        self.rows.extend_from_slice(rows);
        self.values.extend_from_slice(values);
        self.requirements.extend_from_slice(requirements);
        self.tokens.extend_from_slice(tokens);
        self.grants.extend_from_slice(grants);
        self.grant_stats.extend_from_slice(grant_stats);
        std::mem::swap(&mut self.countries, &mut self.next);
        self.next.clear();
        self.globals = globals;
        self.quiet = Some(quiet);
        self.equipment_quiet = Some(equipment_quiet);
    }
}

#[derive(Default)]
pub struct LocalStore {
    quiet: Option<(u64, u64)>,
    countries: Vec<HeldCountry>,
    rows: Vec<LocalSubunitRow>,
    requirements: Vec<LocalRequirement>,
    next: Vec<HeldCountry>,
    designs: DesignStore,
}

impl LocalStore {
    pub fn forget(&mut self) {
        self.quiet = None;
        self.countries.clear();
        self.rows.clear();
        self.requirements.clear();
        self.next.clear();
        self.designs.forget();
    }

    pub fn allocated_bytes(&self) -> usize {
        (self.countries.capacity() + self.next.capacity()) * size_of::<HeldCountry>()
            + self.rows.capacity() * size_of::<LocalSubunitRow>()
            + self.requirements.capacity() * size_of::<LocalRequirement>()
            + self.designs.allocated_bytes()
    }

    fn hold(
        &mut self,
        quiet: (u64, u64),
        rows: &[LocalSubunitRow],
        requirements: &[LocalRequirement],
    ) {
        let copied = allocation::advisory(|| {
            self.rows.clear();
            self.requirements.clear();
            allocation::reserve(&mut self.rows, rows.len())?;
            allocation::reserve(&mut self.requirements, requirements.len())
        });
        if copied.is_err() {
            self.forget();
            return;
        }
        self.rows.extend_from_slice(rows);
        self.requirements.extend_from_slice(requirements);
        std::mem::swap(&mut self.countries, &mut self.next);
        self.next.clear();
        self.quiet = Some(quiet);
    }
}

fn held<'a>(
    country: &HeldCountry,
    rows: &'a [LocalSubunitRow],
    requirements: &'a [LocalRequirement],
) -> HeldLocalSubunits<'a> {
    HeldLocalSubunits {
        rows: &rows[country.rows.clone()],
        requirements,
    }
}

pub fn capture(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    store: &mut LocalStore,
    changes: &dyn Changes,
    rows: &mut Vec<LocalSubunitRow>,
    requirements: &mut Vec<LocalRequirement>,
) -> LocalSubunitWalk {
    let before = changes.quiet();
    let quiet = before.is_some() && before == store.quiet;
    let mut counts = Counts {
        quiet,
        ..Counts::default()
    };
    let LocalStore {
        countries: held_countries,
        rows: held_rows,
        requirements: held_requirements,
        next,
        ..
    } = &mut *store;
    let (held_countries, held_rows, held_requirements) =
        (&*held_countries, &*held_rows, &*held_requirements);
    next.clear();
    let cursor = Cell::new(0);
    let current = Cell::new(None::<usize>);
    let mut stored = Ok(());
    let walk = native::walk_local_subunits_selected(
        memory,
        base,
        game_state,
        rows,
        requirements,
        |country| {
            let mut index = cursor.get();
            while held_countries
                .get(index)
                .is_some_and(|entry| entry.slot < country.canonical_slot)
            {
                index += 1;
            }
            cursor.set(index);
            current.set(None);
            let Some(entry) = held_countries.get(index).filter(|entry| {
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            }) else {
                return LocalSelection::Read;
            };
            current.set(Some(index));
            let certified = entry.certificate.is_some()
                && (quiet || entry.certificate == changes.sequence(entry.deployment.status));
            let kept = held(entry, held_rows, held_requirements);
            match (certified, quiet) {
                (false, _) => LocalSelection::Read,
                (true, true) => LocalSelection::Carry(kept),
                (true, false) => LocalSelection::Confirm {
                    deployment: entry.deployment,
                    held: kept,
                },
            }
        },
        |visit| {
            let entry = current.get().map(|index| &held_countries[index]);
            let Some(deployment) = visit.deployment.or(entry.map(|entry| entry.deployment)) else {
                unreachable!("only a held country is carried");
            };
            let certificate = if visit.read {
                counts.read += 1;
                counts.read_rows += visit.rows.len() as u64;
                changes.sequence(deployment.status)
            } else {
                counts.reused += 1;
                counts.reused_rows += visit.rows.len() as u64;
                entry.and_then(|entry| entry.certificate)
            };
            if stored.is_ok() {
                stored = allocation::advisory(|| allocation::reserve(next, 1));
                if stored.is_ok() {
                    next.push(HeldCountry {
                        pointer: visit.country.pointer,
                        slot: visit.country.canonical_slot,
                        id: visit.country.id,
                        deployment,
                        certificate,
                        rows: visit.rows,
                    });
                }
            }
        },
    );
    let complete = match walk.outcome {
        Outcome::Rows { len } => rows
            .get(..len)
            .zip(requirements.get(..walk.requirements_len)),
        _ => None,
    };
    match (complete, before) {
        (Some((walked, walked_requirements)), Some(before))
            if stored.is_ok() && changes.quiet() == Some(before) =>
        {
            store.hold(before, walked, walked_requirements)
        }
        _ => store.forget(),
    }
    crate::local_subunit_changes::record(
        &counts,
        complete.map(|_| (counts.read + counts.reused) as usize),
    );
    walk
}

#[allow(clippy::too_many_arguments)]
pub fn capture_designs(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    force_full: bool,
    store: &mut LocalStore,
    changes: &dyn Changes,
    rows: &mut Vec<subunit_designs::Row>,
    values: &mut Vec<i64>,
    requirements: &mut Vec<LocalRequirement>,
    tokens: &mut Vec<u32>,
    grants: &mut Vec<unit_bonuses::Grant>,
    grant_stats: &mut Vec<unit_bonuses::Stat>,
) -> subunit_designs::Walk {
    let before = changes.quiet();
    let eq_before = equipment_content_quiet();
    let eq_same = eq_before.is_some() && eq_before == store.designs.equipment_quiet;
    let quiet = eq_same && before.is_some() && before == store.designs.quiet;
    if !force_full
        && quiet
        && !store.designs.rows.is_empty()
        && subunit_designs::countries_match(
            memory,
            base,
            game_state,
            store.designs.countries.len(),
            |i, country| {
                let entry = &store.designs.countries[i];
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            },
        )
        && changes.quiet() == before
        && equipment_content_quiet() == eq_before
    {
        return subunit_designs::Walk {
            outcome: Outcome::Unavailable {
                reason: replay_data::cadence::SKIPPED_REASON,
            },
            written: subunit_designs::Counts::default(),
            required: subunit_designs::Counts::default(),
        };
    }
    let DesignStore {
        globals: held_globals_range,
        countries: held_countries,
        rows: held_rows,
        values: held_values,
        requirements: held_requirements,
        tokens: held_tokens,
        grants: held_grants,
        grant_stats: held_grant_stats,
        next,
        ..
    } = &mut store.designs;
    let held_globals = (eq_same && held_globals_range.start < held_globals_range.end).then(|| subunit_designs::HeldDesigns {
        rows: &held_rows[held_globals_range.clone()],
        values: held_values,
        requirements: held_requirements,
        tokens: held_tokens,
        grants: held_grants,
        grant_stats: held_grant_stats,
    });
    let read_globals = held_globals.is_none();
    let held_countries = &*held_countries;
    let (held_rows, held_values, held_requirements, held_tokens, held_grants, held_grant_stats) = (
        &*held_rows,
        &*held_values,
        &*held_requirements,
        &*held_tokens,
        &*held_grants,
        &*held_grant_stats,
    );
    next.clear();
    let cursor = Cell::new(0);
    let current = Cell::new(None::<usize>);
    let mut new_globals = 0..0;
    let mut any_read = false;
    let mut stored = Ok(());
    let walk = subunit_designs::walk_selected(
        memory,
        base,
        game_state,
        subunit_designs::Buffers::growing(rows, values, requirements, tokens, grants, grant_stats),
        held_globals,
        |range| new_globals = range,
        |country| {
            if !eq_same {
                return subunit_designs::DesignSelection::Read;
            }
            let mut index = cursor.get();
            while held_countries
                .get(index)
                .is_some_and(|entry| entry.slot < country.canonical_slot)
            {
                index += 1;
            }
            cursor.set(index);
            current.set(None);
            let Some(entry) = held_countries.get(index).filter(|entry| {
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            }) else {
                return subunit_designs::DesignSelection::Read;
            };
            current.set(Some(index));
            let certified = entry.certificate.is_some()
                && (quiet || entry.certificate == changes.sequence(entry.deployment.status));
            let kept = subunit_designs::HeldDesigns {
                rows: &held_rows[entry.rows.clone()],
                values: held_values,
                requirements: held_requirements,
                tokens: held_tokens,
                grants: held_grants,
                grant_stats: held_grant_stats,
            };
            match (certified, quiet) {
                (false, _) => subunit_designs::DesignSelection::Read,
                (true, true) => subunit_designs::DesignSelection::Carry(kept),
                (true, false) => subunit_designs::DesignSelection::Confirm {
                    deployment: entry.deployment,
                    held: kept,
                },
            }
        },
        |visit| {
            let entry = current.get().map(|index| &held_countries[index]);
            let Some(deployment) = visit.deployment.or(entry.map(|entry| entry.deployment)) else {
                unreachable!("only a held country is carried");
            };
            let certificate = if visit.read {
                any_read = true;
                changes.sequence(deployment.status)
            } else {
                entry.and_then(|entry| entry.certificate)
            };
            if stored.is_ok() {
                stored = allocation::advisory(|| allocation::reserve(next, 1));
                if stored.is_ok() {
                    next.push(HeldCountry {
                        pointer: visit.country.pointer,
                        slot: visit.country.canonical_slot,
                        id: visit.country.id,
                        deployment,
                        certificate,
                        rows: visit.rows,
                    });
                }
            }
        },
    );
    let complete = match walk.outcome {
        Outcome::Rows { len } => rows
            .get(..len)
            .zip(values.get(..walk.written.values))
            .zip(requirements.get(..walk.written.requirements))
            .zip(tokens.get(..walk.written.tokens))
            .zip(grants.get(..walk.written.grants))
            .zip(grant_stats.get(..walk.written.grant_stats)),
        _ => None,
    };
    match (complete, before, eq_before) {
        (
            Some((((((w_rows, w_values), w_reqs), w_tokens), w_grants), w_gstats)),
            Some(before),
            Some(eq_before),
        ) if stored.is_ok()
            && changes.quiet() == Some(before)
            && equipment_content_quiet() == Some(eq_before) =>
        {
            let unchanged = !read_globals
                && !any_read
                && new_globals == store.designs.globals
                && store.designs.next.len() == store.designs.countries.len()
                && store.designs.next.iter().zip(&store.designs.countries).all(|(a, b)| {
                    (a.pointer, a.slot, a.id, a.rows.clone())
                        == (b.pointer, b.slot, b.id, b.rows.clone())
                });
            if unchanged {
                store.designs.quiet = Some(before);
                store.designs.equipment_quiet = Some(eq_before);
                store.designs.next.clear();
            } else {
                store.designs.hold(
                    before,
                    eq_before,
                    new_globals,
                    w_rows,
                    w_values,
                    w_reqs,
                    w_tokens,
                    w_grants,
                    w_gstats,
                );
            }
        }
        _ => store.designs.forget(),
    }
    walk
}

#[cfg(test)]
mod tests;
