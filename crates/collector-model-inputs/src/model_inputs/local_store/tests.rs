use super::*;
use crate::local_subunit_changes::Watches;
use engine_deployment::cdeployment_status;
use engine_native::{ccountry, cgame_state};
use engine_native_parts::{cequipment_type, csub_unit_definition};

struct World(Vec<u8>);
const STATE: usize = 0x1000;
const DATABASE: usize = 0x9800;
const ARCHETYPE: usize = 0xa000;
const GLOBAL: usize = 0xb000;
impl engine_native_memory::Memory for World {
    fn copy(&self, at: usize, output: &mut [u8]) -> bool {
        if at == csub_unit_definition::DATABASE_RVA.0 && output.len() == 8 {
            output.copy_from_slice(&(DATABASE as u64).to_le_bytes());
            return true;
        }
        engine_native_memory::memory::SliceMemory {
            base: 0,
            bytes: &self.0,
        }
        .copy(at, output)
    }
}
impl World {
    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }
    fn word(&mut self, at: usize, value: usize) {
        self.put(at, &(value as u64).to_le_bytes());
    }
    fn array(&mut self, at: usize, data: usize, count: u32) {
        self.word(at, data);
        self.put(at + 8, &count.to_le_bytes());
        self.put(at + 12, &count.to_le_bytes());
    }
    fn subunit(&mut self, at: usize, amount: i64) {
        self.word(at, csub_unit_definition::VTABLE_RVA.0);
        self.put(at + csub_unit_definition::TOKEN, &5_u32.to_le_bytes());
        self.0[at + csub_unit_definition::IS_REAL] = 1;
        self.put(
            at + csub_unit_definition::DATABASE_INDEX,
            &1_i32.to_le_bytes(),
        );
        self.array(
            at + csub_unit_definition::ARCHETYPE_REQUIREMENTS_DATA,
            at + 0x700,
            1,
        );
        self.word(at + 0x700, ARCHETYPE);
        self.put(at + 0x708, &amount.to_le_bytes());
        for adjuster in csub_unit_definition::DESIGNER_ADJUSTERS {
            self.word(at + adjuster, csub_unit_definition::UNIT_ADJUSTER_VTABLE_RVA.0);
        }
    }
    fn country(id: usize) -> usize {
        0x4000 + (id - 1) * 0x2000
    }
    fn status(id: usize) -> usize {
        Self::country(id) + 0x1400
    }
    fn clone_of(id: usize) -> usize {
        0x10000 + id * 0x1000
    }
}

fn world() -> World {
    let mut world = World(vec![0; 0x14000]);
    world.array(STATE + cgame_state::COUNTRIES, 0x2000, 3);
    world.array(STATE + cgame_state::COUNTRY_LINKS, 0x2100, 3);
    for id in 1..=2 {
        let country = World::country(id);
        let status = World::status(id);
        world.word(0x2000 + id * 8, country);
        world.put(0x2100 + id * 4, &(id as u32).to_le_bytes());
        world.word(country, ccountry::VTABLE_RVA.0);
        world.put(country + ccountry::ID, &(id as u32).to_le_bytes());
        world.word(country + ccountry::DEPLOYMENT_MANAGER, status);
        world.word(status, cdeployment_status::VTABLE_RVA.0);
        world.word(status + cdeployment_status::OWNER, country);
        world.array(
            status + cdeployment_status::LOCAL_SUBUNITS,
            status + 0x100,
            1,
        );
        world.word(status + 0x100, World::clone_of(id));
        world.subunit(World::clone_of(id), 200_000 + id as i64);
    }
    world.subunit(GLOBAL, 100_000);
    world.array(DATABASE + csub_unit_definition::DATABASE_VECTOR, 0x9900, 2);
    world.word(0x9908, GLOBAL);
    world.word(ARCHETYPE, cequipment_type::VTABLE_RVA.0);
    world.put(ARCHETYPE + cequipment_type::TOKEN, &71_u32.to_le_bytes());
    world.0[ARCHETYPE + cequipment_type::ACTIVE] = 1;
    world
}

struct Hour {
    rows: Vec<LocalSubunitRow>,
    requirements: Vec<LocalRequirement>,
}

fn hour(world: &World, store: &mut LocalStore, watches: &Watches) -> Hour {
    let (mut rows, mut requirements) = (Vec::new(), Vec::new());
    let walk = capture(world, 0, STATE, store, watches, &mut rows, &mut requirements);
    rows.truncate(walk.outcome.len());
    requirements.truncate(walk.requirements_len);
    Hour { rows, requirements }
}

fn amounts(hour: &Hour) -> Vec<(u32, i64)> {
    hour.rows
        .iter()
        .map(|row| {
            (
                row.country,
                hour.requirements[row.requirements.start].amount_raw,
            )
        })
        .collect()
}

#[test]
fn quiet_hours_carry_and_a_written_country_is_read_again() {
    let mut world = world();
    let watches = Watches::enabled(16);
    let mut store = LocalStore::default();
    let first = hour(&world, &mut store, &watches);
    assert_eq!(amounts(&first), [(1, 200_001), (2, 200_002)]);
    assert!(store.quiet.is_some());
    world.word(World::country(1) + ccountry::DEPLOYMENT_MANAGER, 0);
    let quiet = hour(&world, &mut store, &watches);
    assert_eq!(amounts(&quiet), amounts(&first));
    world.word(
        World::country(1) + ccountry::DEPLOYMENT_MANAGER,
        World::status(1),
    );
    world.subunit(World::clone_of(2), 300_000);
    drop(watches.notify(Some(World::status(2)), 1));
    world.subunit(World::clone_of(1), 400_000);
    let written = hour(&world, &mut store, &watches);
    assert_eq!(amounts(&written), [(1, 200_001), (2, 300_000)]);
    world.array(
        World::status(1) + cdeployment_status::LOCAL_SUBUNITS,
        World::status(1) + 0x100,
        2,
    );
    world.word(World::status(1) + 0x108, World::clone_of(1) + 0x800);
    world.subunit(World::clone_of(1) + 0x800, 100_000);
    drop(watches.notify(Some(0xdead), 0));
    let appended = hour(&world, &mut store, &watches);
    assert_eq!(amounts(&appended), [(1, 400_000), (2, 300_000)]);
    assert!(!watches.poisoned());
}

#[test]
fn a_failed_walk_forgets_the_store() {
    let mut world = world();
    let watches = Watches::enabled(16);
    let mut store = LocalStore::default();
    hour(&world, &mut store, &watches);
    world.word(World::status(2), 0);
    drop(watches.notify(Some(World::status(2)), 2));
    let failed = hour(&world, &mut store, &watches);
    assert!(failed.rows.is_empty());
    assert!(store.quiet.is_none() && store.countries.is_empty());
}

#[test]
fn recorder_oracle_quiet_design_capture_skips_when_not_forced_and_replays_when_forced() {
    crate::local_subunit_changes::enable_equipment_for_tests();
    let mut world = world();
    let watches = Watches::enabled(16);
    let mut store = LocalStore::default();
    let run = |world: &World, store: &mut LocalStore, force_full: bool| {
        let mut frame = super::super::Captured::vacant();
        let walk = capture_designs(world, 0, STATE, force_full, store, &watches, &mut frame);
        frame.designs.outcome = walk.outcome;
        (walk, frame)
    };
    let amounts = |frame: &super::super::Captured| {
        let replay_frame::frame::TableView::Complete(replay_data::rows::TableRows::SubunitDesigns(rows)) = frame.design_table() else {
            panic!("expected complete design snapshot");
        };
        rows.iter().map(|row| (row.scope, row.design.requirements[0].amount_raw)).collect::<Vec<_>>()
    };
    let (first_walk, first) = run(&world, &mut store, true);
    assert_eq!(first_walk.outcome, Outcome::Rows { len: 3 });
    assert_eq!(amounts(&first), [(0, 100_000), (1, 200_001), (2, 200_002)]);
    let (quiet_walk, quiet) = run(&world, &mut store, false);
    assert_eq!(
        quiet_walk.outcome,
        Outcome::Unavailable {
            reason: replay_data::cadence::SKIPPED_REASON,
        }
    );
    let (forced_walk, forced) = run(&world, &mut store, true);
    assert_eq!(forced_walk.outcome, first_walk.outcome);
    assert_eq!(amounts(&forced), amounts(&first));
    world.subunit(World::clone_of(2), 350_000);
    drop(watches.notify(Some(World::status(2)), 1));
    let (dirty_walk, dirty) = run(&world, &mut store, false);
    assert_eq!(dirty_walk.outcome, first_walk.outcome);
    assert_eq!(dirty_walk.written.rows, 2, "only write globals and the changed country");
    assert_eq!(amounts(&dirty), [(0, 100_000), (1, 200_001), (2, 350_000)]);

    let mut encoder = replay_frame::frame::FrameEncoder::new();
    let mut scratch = collector_projection::projection::ProjectionScratch::default();
    let branch: replay_data::BranchId = 1;
    let commit = |encoder: &mut replay_frame::frame::FrameEncoder,
                  scratch: &mut collector_projection::projection::ProjectionScratch,
                  hour: i32,
                  frame: &super::super::Captured| {
        let mut projection =
            collector_projection::projection::Projection::new(encoder, branch, hour, false, scratch);
        let [_, _, _, design, _] = frame.table_inputs(Some(&mut projection));
        let kind = match &design {
            replay_frame::frame::TableInput::SharedComplete(_) => (0u8, Vec::new()),
            replay_frame::frame::TableInput::ComparedEqual(_) => (1u8, Vec::new()),
            replay_frame::frame::TableInput::SliceUpdate { update, .. } => {
                let replay_data::rows::TableRows::SubunitDesigns(rows) = &update.rows else {
                    panic!("expected SubunitDesigns slice update");
                };
                (
                    2u8,
                    rows.iter()
                        .map(|r| (r.scope, r.design.requirements[0].amount_raw))
                        .collect(),
                )
            }
            other => panic!("unexpected design input at hour {hour}: {other:?}"),
        };
        let mut input = replay_frame::frame::FrameInput {
            branch,
            hour,
            tables: std::array::from_fn(|_| {
                collector_projection::table_conversion::unavailable("fixture").into()
            }),
            metrics: replay_frame::frame::Metrics::default(),
        };
        input.tables[replay_data::rows::TableId::SubunitDesigns.index()] = design;
        let mut segments = [const { None }; replay_data::rows::TABLE_COUNT];
        let prepared = encoder
            .prepare_contained_keeping(input, false, &mut segments, |_| false, |_, err| Err(err))
            .unwrap();
        encoder
            .commit_retiring_mode(prepared, |table| {
                if table == replay_data::rows::TableId::SubunitDesigns {
                    replay_frame::frame::BaselineRetention::Meta
                } else {
                    replay_frame::frame::BaselineRetention::Full
                }
            })
            .unwrap();
        kind
    };
    assert_eq!(commit(&mut encoder, &mut scratch, 0, &first).0, 0);
    assert_eq!(commit(&mut encoder, &mut scratch, 1, &quiet).0, 1);
    assert_eq!(
        commit(&mut encoder, &mut scratch, 2, &dirty),
        (2, vec![(2, 350_000)])
    );

    world.subunit(GLOBAL, 450_000);
    drop(watches.notify(None, 4));
    let (walk, refreshed) = run(&world, &mut store, true);
    assert_eq!(walk.outcome, first_walk.outcome);
    assert_eq!(amounts(&refreshed), [(0, 450_000), (1, 200_001), (2, 350_000)]);
    store.forget();
    assert_eq!(amounts(&first), [(0, 100_000), (1, 200_001), (2, 200_002)]);
    assert_eq!(amounts(&dirty), [(0, 100_000), (1, 200_001), (2, 350_000)]);
}

#[test]
fn design_group_cold_freeze_roundtrips_all_fields() {
    use engine_native::creferenced_division_template::Span;
    let mut rows = Vec::new();
    let mut values = Vec::new();
    let mut requirements = Vec::new();
    let mut tokens = Vec::new();
    let mut grants = Vec::new();
    let mut grant_stats = Vec::new();
    let mut module_needs = Vec::new();
    for i in 0..400u32 {
        let stats_start = values.len();
        values.extend_from_slice(&[i64::from(i), i64::from(i) * 10]);
        let req_start = requirements.len();
        requirements.push(LocalRequirement {
            archetype_token: 10 + (i % 7),
            amount_raw: 100_000 + i64::from(i),
        });
        let weight_start = requirements.len();
        requirements.push(LocalRequirement {
            archetype_token: 20 + (i % 5),
            amount_raw: 50_000,
        });
        let ess_start = tokens.len();
        tokens.push(30 + (i % 3));
        let cat_start = tokens.len();
        tokens.push(40 + (i % 4));
        let gs_start = grant_stats.len();
        grant_stats.push(unit_bonuses::Stat {
            selector: i % 11,
            value_raw: -2500,
        });
        let grant_start = grants.len();
        grants.push(unit_bonuses::Grant {
            category_token: 50 + (i % 6),
            add: (i % 2) as u8,
            display_as_percentage: 1,
            stats: Span {
                start: gs_start,
                len: 1,
            },
        });
        let need_start = module_needs.len();
        module_needs.push(subunit_designs::ModuleNeed {
            group: 60 + (i % 3),
            token: 70 + (i % 5),
            amount: (i % 9) as i32 - 2,
        });
        rows.push(subunit_designs::Row {
            scope: 7,
            token: 1000 + i,
            stats: Span {
                start: stats_start,
                len: 2,
            },
            transport: 1,
            fuel_factor: 1000,
            combat_width: 2000,
            group: 3,
            types: 1u64 << (i % 16),
            affects_speed: 1,
            requirements: Span {
                start: req_start,
                len: 1,
            },
            essentials: Span {
                start: ess_start,
                len: 1,
            },
            categories: Span {
                start: cat_start,
                len: 1,
            },
            battalion_mults: Span {
                start: grant_start,
                len: 1,
            },
            weights: Span {
                start: weight_start,
                len: 1,
            },
            ordinal: i,
            unlocked: (i % 2) as u8,
            module_needs: Span {
                start: need_start,
                len: 1,
            },
            cost_modifier: i * 10,
            adjusters: (i % 2 == 0).then_some(Span {
                start: stats_start,
                len: 2,
            }),
        });
    }
    let held = subunit_designs::HeldDesigns {
        rows: &rows,
        values: &values,
        requirements: &requirements,
        tokens: &tokens,
        grants: &grants,
        grant_stats: &grant_stats,
        module_needs: &module_needs,
    };
    let group = DesignGroup::capture(held).expect("capture group");
    let reused_hot = DesignGroup::capture_or_reuse(held, Some(&group)).expect("reuse hot group");
    assert_eq!(reused_hot.id(), group.id());
    let hot_bytes = group.allocated_bytes();
    assert!(hot_bytes >= COLD_DESIGN_MIN_BYTES);
    group.freeze_cold();
    let cold_bytes = group.allocated_bytes();
    assert!(
        cold_bytes * 2 < hot_bytes,
        "expected cold group to shrink: hot={hot_bytes} cold={cold_bytes}"
    );
    let reused_cold = DesignGroup::capture_or_reuse(held, Some(&group)).expect("reuse cold group");
    assert_eq!(reused_cold.id(), group.id());
    let mut changed_values = values.clone();
    changed_values[0] += 1;
    let changed = subunit_designs::HeldDesigns {
        values: &changed_values,
        ..held
    };
    let replaced = DesignGroup::capture_or_reuse(changed, Some(&group)).expect("replace group");
    assert_ne!(replaced.id(), group.id());
    group
        .with_view(|view| {
            assert_eq!(view.rows, rows.as_slice());
            assert_eq!(view.values, values.as_slice());
            assert_eq!(view.requirements, requirements.as_slice());
            assert_eq!(view.tokens, tokens.as_slice());
            assert_eq!(view.grants, grants.as_slice());
            assert_eq!(view.grant_stats, grant_stats.as_slice());
            assert_eq!(view.module_needs, module_needs.as_slice());
        })
        .expect("cold decode");
}
