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
    countries: Vec<HeldCountry>,
    groups: Option<DesignGroups>,
}

pub(super) type DesignGroups = allocation::SharedBox<Vec<allocation::SharedBox<DesignGroup>>>;

#[derive(Default)]
pub(super) struct DesignGroup {
    rows: Vec<subunit_designs::Row>,
    values: Vec<i64>,
    requirements: Vec<LocalRequirement>,
    tokens: Vec<u32>,
    grants: Vec<unit_bonuses::Grant>,
    grant_stats: Vec<unit_bonuses::Stat>,
    module_needs: Vec<subunit_designs::ModuleNeed>,
}

impl DesignGroup {
    fn capture(source: subunit_designs::HeldDesigns<'_>) -> std::io::Result<allocation::SharedBox<Self>> {
        let Some((first, last)) = source.rows.first().zip(source.rows.last()) else {
            return allocation::shared(Self::default());
        };
        let mut rows = allocation::copy_vec(source.rows)?;
        let values = allocation::copy_vec(&source.values[first.stats.start..last.stats.start + last.stats.len])?;
        let requirements = allocation::copy_vec(
            &source.requirements[first.requirements.start..last.weights.start + last.weights.len],
        )?;
        let tokens = allocation::copy_vec(
            &source.tokens[first.essentials.start..last.categories.start + last.categories.len],
        )?;
        let mut grants = allocation::copy_vec(
            &source.grants[first.battalion_mults.start..last.battalion_mults.start + last.battalion_mults.len],
        )?;
        let grant_stats = if let Some((head, tail)) = grants.first().zip(grants.last()) {
            let start = head.stats.start;
            let stats = allocation::copy_vec(&source.grant_stats[start..tail.stats.start + tail.stats.len])?;
            for grant in &mut grants {
                grant.stats.start -= start;
            }
            stats
        } else {
            Vec::new()
        };
        let module_needs = allocation::copy_vec(
            &source.module_needs[first.module_needs.start..last.module_needs.start + last.module_needs.len],
        )?;
        for row in &mut rows {
            row.stats.start -= first.stats.start;
            row.requirements.start -= first.requirements.start;
            row.weights.start -= first.requirements.start;
            row.essentials.start -= first.essentials.start;
            row.categories.start -= first.essentials.start;
            row.battalion_mults.start -= first.battalion_mults.start;
            row.module_needs.start -= first.module_needs.start;
        }
        allocation::shared(Self { rows, values, requirements, tokens, grants, grant_stats, module_needs })
    }

    pub(super) fn view(&self) -> subunit_designs::HeldDesigns<'_> {
        subunit_designs::HeldDesigns {
            rows: &self.rows,
            values: &self.values,
            requirements: &self.requirements,
            tokens: &self.tokens,
            grants: &self.grants,
            grant_stats: &self.grant_stats,
            module_needs: &self.module_needs,
        }
    }

    fn allocated_bytes(&self) -> usize {
        allocation::SharedBox::<Self>::BYTES
            + self.rows.capacity() * size_of::<subunit_designs::Row>()
            + self.values.capacity() * size_of::<i64>()
            + self.requirements.capacity() * size_of::<LocalRequirement>()
            + self.tokens.capacity() * size_of::<u32>()
            + self.grants.capacity() * size_of::<unit_bonuses::Grant>()
            + self.grant_stats.capacity() * size_of::<unit_bonuses::Stat>()
            + self.module_needs.capacity() * size_of::<subunit_designs::ModuleNeed>()
    }
}

impl DesignStore {
    fn allocated_bytes(&self) -> usize {
        self.countries.capacity() * size_of::<HeldCountry>()
            + self.groups.as_ref().map_or(0, |groups| {
                DesignGroups::BYTES
                    + groups.capacity() * size_of::<allocation::SharedBox<DesignGroup>>()
                    + groups.iter().map(|group| group.allocated_bytes()).sum::<usize>()
            })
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
    modules: EquipmentModules,
}

#[derive(Default)]
pub(super) struct EquipmentModules {
    pub(super) memo: engine_native::cproduction_status::equipment_modules::Memo,
    pub(super) published: Option<std::sync::Arc<replay_data::rows::TableRows>>,
}

impl EquipmentModules {
    pub(super) fn forget(&mut self) {
        self.memo.forget();
        self.published = None;
    }

    fn allocated_bytes(&self) -> usize {
        self.memo.allocated_bytes()
            + self.published.as_ref().map_or(0, |rows| rows.allocated_bytes() + rows.heap_bytes())
    }
}

impl LocalStore {
    pub fn forget(&mut self) {
        self.quiet = None;
        self.countries.clear();
        self.rows.clear();
        self.requirements.clear();
        self.next.clear();
        self.forget_designs();
        self.modules.forget();
    }

    pub(super) fn equipment_modules(&mut self) -> &mut EquipmentModules {
        &mut self.modules
    }

    pub(super) fn forget_designs(&mut self) {
        self.designs = DesignStore::default();
    }

    pub fn allocated_bytes(&self) -> usize {
        (self.countries.capacity() + self.next.capacity()) * size_of::<HeldCountry>()
            + self.rows.capacity() * size_of::<LocalSubunitRow>()
            + self.requirements.capacity() * size_of::<LocalRequirement>()
            + self.designs.allocated_bytes()
            + self.modules.allocated_bytes()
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

pub(super) fn capture_designs(
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    force_full: bool,
    store: &mut LocalStore,
    changes: &dyn Changes,
    frame: &mut super::Captured,
) -> subunit_designs::Walk {
    frame.design_groups = None;
    let held = &mut store.designs;
    let (Some(before), Some(equipment)) = (changes.quiet(), equipment_content_quiet()) else {
        *held = DesignStore::default();
        return subunit_designs::walk(memory, base, game_state, frame.design_buffers());
    };
    let same_equipment = held.equipment_quiet == Some(equipment);
    let quiet = same_equipment && held.quiet == Some(before);
    let still_valid = || changes.quiet() == Some(before) && equipment_content_quiet() == Some(equipment);
    if !force_full
        && quiet
        && held.groups.as_ref().is_some_and(|groups| groups.iter().any(|group| !group.rows.is_empty()))
        && subunit_designs::countries_match(
            memory,
            base,
            game_state,
            held.countries.len(),
            |i, country| {
                let entry = &held.countries[i];
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            },
        )
        && still_valid()
    {
        return subunit_designs::Walk {
            outcome: Outcome::Unavailable {
                reason: replay_data::cadence::SKIPPED_REASON,
            },
            written: subunit_designs::Counts::default(),
            required: subunit_designs::Counts::default(),
        };
    }
    let cursor = Cell::new(0);
    let current = Cell::new(None::<usize>);
    let mut globals = 0..0;
    let mut visits = Vec::new();
    let mut stored = Ok(());
    let mut walk = subunit_designs::walk_selected(
        memory,
        base,
        game_state,
        frame.design_buffers(),
        None,
        |range| globals = range,
        |country| {
            current.set(None);
            if !same_equipment {
                return subunit_designs::DesignSelection::Read;
            }
            let mut index = cursor.get();
            while held.countries.get(index).is_some_and(|entry| entry.slot < country.canonical_slot) {
                index += 1;
            }
            cursor.set(index);
            let Some(entry) = held.countries.get(index).filter(|entry| {
                (entry.pointer, entry.slot, entry.id)
                    == (country.pointer, country.canonical_slot, country.id)
            }) else {
                return subunit_designs::DesignSelection::Read;
            };
            if entry.certificate.is_none()
                || (!quiet && entry.certificate != changes.sequence(entry.deployment.status))
            {
                return subunit_designs::DesignSelection::Read;
            }
            current.set(Some(index));
            subunit_designs::DesignSelection::Share {
                confirm: (!quiet).then_some(entry.deployment),
            }
        },
        |visit| {
            if stored.is_err() {
                return;
            }
            let reused = current.get().filter(|_| !visit.read);
            let (deployment, certificate) = match reused {
                Some(index) => {
                    let entry = &held.countries[index];
                    (entry.deployment, entry.certificate)
                }
                None => {
                    let deployment = visit.deployment.expect("a fresh country has a deployment");
                    (deployment, changes.sequence(deployment.status))
                }
            };
            stored = allocation::advisory(|| allocation::reserve(&mut visits, 1));
            if stored.is_ok() {
                let country = HeldCountry {
                    pointer: visit.country.pointer,
                    slot: visit.country.canonical_slot,
                    id: visit.country.id,
                    deployment,
                    certificate,
                    rows: visit.rows,
                };
                visits.push((country, reused));
            }
        },
    );
    if matches!(walk.outcome, Outcome::Unavailable { .. }) {
        *held = DesignStore::default();
        return walk;
    }
    if matches!(walk.outcome, Outcome::Rows { .. }) && stored.is_ok() && still_valid() {
        let snapshot = allocation::advisory(|| -> std::io::Result<DesignGroups> {
            let capture = |range: Range<usize>| DesignGroup::capture(subunit_designs::HeldDesigns {
                rows: &frame.designs.rows[range],
                values: &frame.design_values.first[..walk.written.values],
                requirements: &frame.design_requirements.first[..walk.written.requirements],
                tokens: &frame.design_tokens.first[..walk.written.tokens],
                grants: &frame.design_grants.first[..walk.written.grants],
                grant_stats: &frame.design_grant_stats.first[..walk.written.grant_stats],
                module_needs: &frame.design_module_needs.first[..walk.written.module_needs],
            });
            let mut groups = allocation::vec(visits.len() + 1)?;
            groups.push(capture(globals)?);
            for (country, reused) in &visits {
                groups.push(match reused {
                    Some(index) => held.groups.as_ref().expect("a certified country has a snapshot")[index + 1].clone(),
                    None => capture(country.rows.clone())?,
                });
            }
            let groups = allocation::shared(groups)?;
            held.countries.clear();
            allocation::reserve(&mut held.countries, visits.len())?;
            held.countries.extend(visits.into_iter().map(|(country, _)| country));
            Ok(groups)
        });
        if let Ok(groups) = snapshot {
            walk.outcome = Outcome::Rows { len: groups.iter().map(|group| group.rows.len()).sum() };
            held.quiet = Some(before);
            held.equipment_quiet = Some(equipment);
            held.groups = Some(groups.clone());
            frame.design_groups = Some(groups);
            return walk;
        }
    }
    *held = DesignStore::default();
    subunit_designs::walk(memory, base, game_state, frame.design_buffers())
}

#[cfg(test)]
mod tests;
