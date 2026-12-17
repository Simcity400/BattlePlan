#[cfg(test)]
use engine_air_history::air_kamikaze::TaskForceCombat;

#[cfg(test)]
fn combat(province: u32, region: u32) -> TaskForceCombat {
    TaskForceCombat { province, region }
}

#[cfg(test)]
fn patrols(scratch: &mut [u64]) -> usize {
    scratch[..3].copy_from_slice(&[2 << 32 | 5, 1 << 32 | 9, 1 << 32 | 5]);
    3
}

#[cfg(test)]
fn walk(
    slot: u32,
    emit: &mut dyn FnMut(TaskForceCombat) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let fleet: &[TaskForceCombat] = match slot {
        1 => &[combat(10, 7), combat(11, 9), combat(12, 5)],
        2 => &[combat(20, 5)],
        _ => &[],
    };
    fleet.iter().try_for_each(|&combat| emit(combat))
}

#[test]
fn patrol_combats_keep_order_filter_regions_and_list_the_regions() {
    let mut scratch = vec![0; 6];
    let count = patrols(&mut scratch);
    let mut rows = vec![rows::AirNavalPatrolCombatRow::default(); 4];
    let (outcome, (first, len)) = patrol_combats(&mut scratch, count, &mut rows, walk).unwrap();
    assert_eq!(outcome, Outcome::Rows { len: 3 });
    let row = |country, ordinal, province, region| rows::AirNavalPatrolCombatRow {
        country,
        ordinal,
        province,
        region,
    };
    assert_eq!(
        rows[..3],
        [row(1, 0, 11, 9), row(1, 1, 12, 5), row(2, 0, 20, 5)]
    );
    assert_eq!(scratch[first..first + len], [5, 9]);
}

use super::*;

impl Capacities {
    pub fn fixture() -> Self {
        Self {
            rows: [8192, 2048, 4096, 1024, 2048, 4096, 1024, 64, 64],
            ace_names: 65_536,
            wings: 8192,
            sorties: air_sorties::Capacities {
                missions: 4096,
                reached: 65_536,
                rows: 2048,
                keys: 8192,
                hosts: 256,
            },
            scores: ScoreCapacities {
                rows: 4096,
                regions: 0,
                countries: 0,
            },
        }
    }
}

impl AirStatsJob {
    pub fn fixture() -> Self {
        Self {
            log: RawLog::new(1 << 16, 4 << 20),
            ..Self::default()
        }
    }
}

impl AirBasesJob {
    pub fn fixture() -> Self {
        let mut job = Self {
            log: RawLog::new(1 << 17, 8 << 20),
            census: Vec::with_capacity(1024),
            roster: engine_native::ccountry::RosterSnapshot::try_with_capacity(1024).unwrap(),
            seen_links: Vec::with_capacity(1024),
            seen_link_index: vec![usize::MAX; 1024],
            ..Self::default()
        };
        job.carrier.presize(cair_base::CarrierDemand {
            bases: 2048,
            registrations: 2048,
            raw_spans: 4096,
            raw_bytes: 256 << 10,
            ..Default::default()
        });
        job.update_capacity_charge();
        job
    }
}

impl AirWingJob {
    pub fn fixture() -> Self {
        let mut job = Self {
            names: vec![0; 65_536],
            map_rows: vec![Default::default(); 8192],
            transport: cair_wing::transport_operands::Scratch::owned(8192),
            sources: vec![Default::default(); 8192],
            identities: vec![Default::default(); 8192],
            equipment: vec![Default::default(); 8192],
            cumulative: vec![Default::default(); 4096],
            memberships: vec![Default::default(); 8192],
            ..Self::default()
        };
        job.update_capacity_charge();
        job
    }
}

#[test]
fn growing_air_raw_jobs_and_decode_publish_complete_mod_populations_from_cold_storage() {
    let capacity = Capacities {
        rows: [0; SIZED],
        ace_names: 0,
        ..Default::default()
    };
    let mut captured = Captured::with_capacities(&capacity);
    let mut stats = AirStatsJob {
        log: RawLog::new(0, 0),
        ..Default::default()
    };
    let mut bases = AirBasesJob {
        log: RawLog::new(0, 0),
        ..Default::default()
    };
    for count in [5_000_usize, 12_000] {
        let bytes = stats_test_kit::mod_fixture(count);
        let report = copy_air_stats_refresh(
            &stats_test_kit::memory(&bytes),
            AirStatsCopyContext {
                base: stats_test_kit::BASE,
                game_state: stats_test_kit::GAME_STATE,
                hour: 0,
                force_full: true,
            },
            &mut stats,
        );
        assert!(report.raw_ok);
        captured.statistics.rows.clear();
        decode_air_stats_payload(&mut captured, stats_test_kit::BASE, &stats, &mut [0]);
        assert_eq!(captured.statistics.outcome, Outcome::Rows { len: count });

        let bytes = air_bases_test_kit::mod_fixture(count);
        let report = copy_air_bases_fixture(
            &air_bases_test_kit::memory(&bytes),
            AirBasesCopyContext {
                base: air_bases_test_kit::BASE,
                game_state: air_bases_test_kit::GAME_STATE,
                hour: 0,
                force_full: true,
            },
            &mut bases,
        );
        assert!(report.raw_ok);
        captured.bases.rows.clear();
        captured.aces.rows.clear();
        captured.names.first.clear();
        captured.decode_air_bases_payload(air_bases_test_kit::BASE, &bases, &mut [0; 3]);
        assert_eq!(captured.bases.outcome, Outcome::Rows { len: count + 2 });
        assert_eq!(captured.aces.outcome, Outcome::Rows { len: count });
        assert_eq!(captured.names.len, captured.names.required);
    }
}

#[test]
fn yearly_statistics_original_capacities_survive_cold_and_later_owned_decode() {
    use super::stats_test_kit as kit;
    let mut job = AirStatsJob::default();
    let mut captured = Captured::with_capacities(&Capacities::default());
    for (count, capacity) in [(5_000, 7), (12_000, 97)] {
        let mut bytes = kit::mod_fixture(count);
        kit::set_yearly_capacity(&mut bytes, capacity);
        let memory = kit::memory(&bytes);
        assert!(
            copy_air_stats_refresh(
                &memory,
                AirStatsCopyContext {
                    base: kit::BASE,
                    game_state: kit::GAME_STATE,
                    hour: 0,
                    force_full: true,
                },
                &mut job,
            )
            .raw_ok
        );
        decode_air_stats_payload(&mut captured, kit::BASE, &job, &mut [0]);
        assert_eq!(captured.statistics.outcome, Outcome::Rows { len: count });
        assert!(
            captured.statistics.rows[..count]
                .iter()
                .enumerate()
                .all(|(region, row)| {
                    row.region == region as u32
                        && row.country == 2
                        && row.year_slot == capacity - 1
                        && row.year_window_wrapped == 1
                        && row.channels
                            == cloop_history::air_stats::CHANNELS
                                .map(|channel| 1_000 + channel as i64)
                })
        );
        let mut direct = Vec::new();
        assert_eq!(
            cloop_history::walk(&memory, kit::BASE, kit::GAME_STATE, &mut direct),
            captured.statistics.outcome
        );
        assert_eq!(captured.statistics.rows[..count], direct[..count]);
    }
}

#[cfg(test)]
use replay_data::rows::TableSchema;

#[cfg(test)]
fn small() -> (Capacities, Captured) {
    let capacity = Capacities {
        rows: [3; SIZED],
        ace_names: 8,
        wings: 8192,
        sorties: Default::default(),
        scores: Default::default(),
    };
    let captured = Captured::with_capacities(&capacity);
    (capacity, captured)
}

#[cfg(test)]
fn complete<S: TableSchema>(table: &TableView) -> &[S::Row] {
    let TableView::Complete(rows) = table else {
        panic!("expected complete table");
    };
    rows.rows::<S>().unwrap()
}

#[test]
fn equipment_capture_preserves_full_handles_order_and_exact_capacity() {
    use engine_native::cequipment_variant::{pool as cequipment_variant_pool};
    use engine_native_memory::memory::SliceMemory;
    const WING: usize = 0x1000;
    const ENTRIES: usize = 0x1400;
    const VARIANT: usize = 0x1480;
    const HANDLE: u64 = 0xfedc_ba98_0000_0046;
    let mut bytes = vec![0; 0x500];
    let pool = cair_wing::EQUIPMENT_POOL;
    bytes[pool..pool + 8]
        .copy_from_slice(&(cequipment_variant_pool::VTABLE_RVA.0 as u64).to_le_bytes());
    bytes[pool + cequipment_variant_pool::ITEMS..pool + cequipment_variant_pool::ITEMS + 8]
        .copy_from_slice(&(ENTRIES as u64).to_le_bytes());
    bytes[pool + cequipment_variant_pool::CAPACITY..pool + cequipment_variant_pool::CAPACITY + 4]
        .copy_from_slice(&2_i32.to_le_bytes());
    bytes[pool + cequipment_variant_pool::COUNT..pool + cequipment_variant_pool::COUNT + 4]
        .copy_from_slice(&2_i32.to_le_bytes());
    bytes[VARIANT - WING..VARIANT - WING + 8]
        .copy_from_slice(&(engine_native_parts::equipment_variant_identity::VTABLE_RVA.0 as u64).to_le_bytes());
    bytes[VARIANT - WING + 8..VARIANT - WING + 16].copy_from_slice(&HANDLE.to_le_bytes());
    for (ordinal, amount) in [0_i64, i64::MIN].into_iter().enumerate() {
        let at = ENTRIES - WING + ordinal * equipment_entry::STRIDE;
        bytes[at..at + 8].copy_from_slice(&(VARIANT as u64).to_le_bytes());
        bytes[at + 8..at + 16].copy_from_slice(&amount.to_le_bytes());
    }
    let memory = SliceMemory {
        base: WING,
        bytes: &bytes,
    };
    let row = cair_wing::Row {
        id: u64::MAX,
        ..Default::default()
    };
    let source = WingSource {
        pointer: WING,
        row: &row,
    };
    let mut output = Vec::new();
    let mut variants = VariantMemo::new();
    assert_eq!(
        read_equipment_buffer(
            &memory,
            0,
            &source,
            engine_native_memory::walk::Buffer::Growing(&mut output),
            0,
            &mut variants,
        )
        .0,
        Outcome::Rows { len: 2 }
    );
    assert!(
        output
            .iter()
            .all(|row| row.wing == u64::MAX && row.variant == HANDLE)
    );
    assert_eq!((output[0].ordinal, output[1].ordinal), (0, 1));
    assert_eq!((output[0].amount_raw, output[1].amount_raw), (0, i64::MIN));
}

#[test]
fn ace_bytes_and_native_widths_survive_conversion_but_invalid_ranges_refuse() {
    let (_, mut captured) = small();
    captured.equipment.outcome = Outcome::Rows { len: 1 };
    captured.equipment.rows[0] = rows::WingEquipmentRow {
        wing: u64::MAX,
        ordinal: u32::MAX,
        variant: u64::MAX - 1,
        amount_raw: i64::MIN,
    };
    captured.cumulative.outcome = Outcome::Rows { len: 1 };
    captured.cumulative.rows[0] = cair_wing::CumulativeRow {
        id: u64::MAX,
        accidents: i32::MIN,
        experience: i64::MAX,
    };
    captured.aces.outcome = Outcome::Rows { len: 1 };
    captured.aces.rows[0] = cace::Row {
        id: u64::MAX,
        alive: 0,
        handled: 0,
        death: Some(cace::Death {
            killer_ace: u64::MAX - 2,
            killer_country: u32::MAX,
        }),
        name: cace::TextRange { start: 0, len: 3 },
        ..Default::default()
    };
    captured.names.first[..3].copy_from_slice(&[0xff, 0, b'a']);
    captured.names.len = 3;
    captured.names.required = 3;
    let views = captured.tables();
    let equipment = &complete::<tables::WingEquipment>(&views[0])[0];
    assert_eq!(
        (
            equipment.wing,
            equipment.ordinal,
            equipment.variant,
            equipment.amount_raw
        ),
        (u64::MAX, u32::MAX, u64::MAX - 1, i64::MIN)
    );
    assert_eq!(
        complete::<tables::WingCumulative>(&views[2])[0].experience,
        i64::MAX
    );
    let ace = &complete::<tables::AirAces>(&views[3])[0];
    assert_eq!(ace.name, [0xff, 0, b'a']);
    assert_eq!(ace.death.as_ref().unwrap().killer_ace, u64::MAX - 2);
    for range in [
        cace::TextRange {
            start: usize::MAX,
            len: 1,
        },
        cace::TextRange { start: 2, len: 2 },
    ] {
        captured.aces.rows[0].name = range;
        assert!(matches!(
            captured.ace_table(captured.aces.outcome),
            TableView::Unavailable { .. }
        ));
    }
}

#[test]
fn source_failure_never_certifies_a_prefix_and_capacity_counts_remain_exact() {
    let partial = Outcome::Truncated {
        len: 3,
        unread_rows: 4,
    };
    assert_eq!(
        append(
            partial,
            Outcome::Truncated {
                len: 0,
                unread_rows: 7
            }
        ),
        Outcome::Truncated {
            len: 3,
            unread_rows: 11
        }
    );
    assert!(matches!(
        append(
            Outcome::Truncated {
                len: 0,
                unread_rows: u32::MAX
            },
            Outcome::Truncated {
                len: 0,
                unread_rows: 1
            }
        ),
        Outcome::Unavailable { .. }
    ));
    assert_eq!(require_parent(Outcome::Rows { len: 5 }, partial), partial);
    assert!(matches!(
        require_parent(partial, Outcome::Rows { len: 0 }),
        Outcome::Unavailable { .. }
    ));
    assert_eq!(
        require_parent(
            Outcome::Unavailable {
                reason: "late wing root"
            },
            Outcome::Rows { len: 2 }
        ),
        Outcome::Unavailable {
            reason: "late wing root"
        }
    );
    let (_, mut captured) = small();
    captured.equipment.outcome = Outcome::Unavailable {
        reason: "equipment source fault",
    };
    captured.cumulative.outcome = Outcome::Rows { len: 0 };
    assert!(matches!(
        captured.outcomes()[0],
        Outcome::Unavailable { .. }
    ));
    assert_eq!(captured.outcomes()[2], Outcome::Rows { len: 0 });
}

#[test]
fn wing_copy_includes_assigned_mission_region_and_skips_null_country_slots() {
    use super::wing_test_kit as kit;
    use engine_native_air::air_mission;
    use engine_native_parts::cstrategic_region;
    let mut bytes = kit::fixture();
    let region = 0x3a000;
    let put = |bytes: &mut [u8], address: usize, value: u64| {
        bytes[address..address + 8].copy_from_slice(&value.to_le_bytes());
    };
    put(
        &mut bytes,
        kit::WING + cair_wing::MISSION + air_mission::REGION,
        region as u64,
    );
    put(
        &mut bytes,
        region,
        (kit::BASE + cstrategic_region::VTABLE_RVA.0) as u64,
    );
    put(
        &mut bytes,
        region + cstrategic_region::SECONDARY,
        (kit::BASE + cstrategic_region::SECONDARY_VTABLE_RVA.0) as u64,
    );
    bytes[region + cstrategic_region::ID..region + cstrategic_region::ID + 4]
        .copy_from_slice(&17u32.to_le_bytes());
    put(&mut bytes, 0x11000 + 16, 0);
    let memory = kit::memory(&bytes);
    let direct = kit::direct(&memory);
    let (split, report, _) = kit::split(&memory);
    assert!(report.raw_ok);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(split.equipment_outcome, Outcome::Rows { len: 3 });
    assert_eq!(split.cumulative_outcome, Outcome::Rows { len: 2 });
}

#[test]
fn wing_split_copy_matches_direct_walk_on_fault_matrix() {
    use super::wing_test_kit as kit;
    use engine_native_memory::memory::SliceMemory;
    struct Fault<'a> {
        memory: SliceMemory<'a>,
        fault: std::ops::Range<usize>,
    }
    impl engine_native_memory::Memory for Fault<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            let Some(end) = address.checked_add(output.len()) else {
                return false;
            };
            if address < self.fault.end && end > self.fault.start {
                return false;
            }
            self.memory.copy(address, output)
        }
    }
    for fault in [
        kit::GAME_STATE + engine_native::cgame_state::COUNTRIES,
        kit::WING,
        kit::WING + engine_native_air::cair_wing::EXPERIENCE,
        kit::WING + engine_native_air::cair_wing::EQUIPMENT_POOL,
    ] {
        let bytes = kit::fixture();
        let memory = Fault {
            memory: SliceMemory {
                base: 0,
                bytes: &bytes,
            },
            fault: fault..fault + 1,
        };
        let direct = kit::direct(&memory);
        let (split, report, _) = kit::split(&memory);
        assert!(report.raw_ok, "fault={fault:x}");
        kit::assert_matches_direct(&split, &direct);
    }
}

#[test]
fn air_bases_split_copy_matches_direct_walk() {
    use super::air_bases_test_kit as kit;
    let bytes = kit::fixture();
    let memory = kit::memory(&bytes);
    let direct = kit::direct(&memory);
    let (split, report, _) = kit::split(&memory);
    assert!(report.raw_ok);
    kit::assert_matches_direct(&split, &direct);
    assert_eq!(split.bases_outcome, Outcome::Rows { len: 3 });
    assert_eq!(split.aces_outcome, Outcome::Rows { len: 2 });
    assert_eq!(split.regs.outcome, Outcome::Rows { len: 2 });
    assert_eq!(
        split.regs.wings,
        vec![kit::WING_HANDLE_0, kit::WING_HANDLE_1]
    );
    assert_eq!(split.bases[0].state, Some(1));
    assert_eq!(split.bases[0].province, Some(5));
    assert_eq!(split.bases[2].state, None);
    assert_eq!(split.aces[0].alive, 1);
    assert_eq!(split.aces[1].alive, 0);
    assert!(split.aces[1].death.is_some());
}

#[test]
fn air_bases_split_copy_matches_direct_walk_on_fault_matrix() {
    use super::air_bases_test_kit as kit;
    use engine_native_memory::memory::SliceMemory;
    struct Fault<'a> {
        memory: SliceMemory<'a>,
        fault: std::ops::Range<usize>,
    }
    impl engine_native_memory::Memory for Fault<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            let Some(end) = address.checked_add(output.len()) else {
                return false;
            };
            if address < self.fault.end && end > self.fault.start {
                return false;
            }
            self.memory.copy(address, output)
        }
    }
    for fault in [
        kit::GAME_STATE + engine_native::cgame_state::COUNTRIES,
        kit::C0,
        kit::LTAB + 4,
        kit::MANAGER,
        kit::SVEC,
        kit::B0,
        kit::B0 + engine_native_parts::cair_base_layout::HOST_REFERENCE,
        kit::S0,
        kit::CONT1,
        kit::CONT1 + engine_native_air::ccountry_air_container::COUNTRY,
        kit::POOL0,
        kit::W0,
        kit::W0 + engine_native_parts::cair_wing_layout::POOL,
        kit::W1 + engine_native_parts::cair_wing_layout::POOL + 7,
        kit::C0 + engine_native::ccountry::ACES,
        kit::A0,
        kit::A0 + engine_native_air::cace::ALIVE,
        kit::NSTR,
    ] {
        let bytes = kit::fixture();
        let memory = Fault {
            memory: SliceMemory {
                base: 0,
                bytes: &bytes,
            },
            fault: fault..fault + 1,
        };
        let direct = kit::direct(&memory);
        let (split, report, job) = kit::split(&memory);
        assert!(report.raw_ok, "fault={fault:x}");
        kit::assert_matches_direct(&split, &direct);
        assert_eq!(
            job.registration_demand.filter(|_| !job.log.fault[1]),
            matches!(direct.regs.outcome, Outcome::Rows { .. }).then_some([2, 2]),
            "fault={fault:x}"
        );
        if matches!(direct.regs.outcome, Outcome::Unavailable { .. }) {
            let direct = kit::collect_typed(&memory, [8; SIZED], 256, 0, 0);
            let (split, _, job) = kit::collect_split(&memory, [8; SIZED], 256, 0, 0);
            kit::assert_matches_direct(&split, &direct);
            assert_eq!(job.registration_demand.filter(|_| !job.log.fault[1]), None);
        }
    }
}

#[test]
fn air_bases_registration_demand_counts_duplicate_occurrences_and_empty_rows() {
    use super::air_bases_test_kit as kit;
    let mut bytes = kit::fixture();
    let vector = kit::MANAGER + cstrategic_air_manager::STATE_GUN_BASES;
    kit::put64(&mut bytes, vector, kit::SVEC as u64);
    kit::put32(&mut bytes, vector + 8, 3);
    kit::put32(&mut bytes, vector + 12, 3);
    for (header, pointer, count) in [
        (kit::CONT1 + ccountry_air_container::POOLS, kit::POOL0, 2),
        (kit::POOL0 + cair_wing_pool::WINGS, kit::W0, 3),
    ] {
        let array = u64::from_le_bytes(bytes[header..header + 8].try_into().unwrap()) as usize;
        kit::put64(&mut bytes, array + (count - 1) * 8, pointer as u64);
        kit::put32(&mut bytes, header + 8, count as u32);
        kit::put32(&mut bytes, header + 12, count as u32);
    }
    let memory = kit::memory(&bytes);
    let expected = kit::collect_typed(&memory, [8; SIZED], 256, 4, 12);
    for capacity in [0, 1] {
        let (split, report, mut job) =
            kit::collect_split(&memory, [8; SIZED], 256, capacity, capacity);
        assert!(report.raw_ok);
        assert_eq!(job.registration_demand, Some([4, 12]));
        kit::assert_matches_direct(&split, &expected);
        assert_eq!(split.regs.outcome, Outcome::Rows { len: 4 });
        assert_eq!(
            split
                .regs
                .rows
                .iter()
                .filter(|row| row.wings_len == 0)
                .count(),
            2
        );
        assert_eq!(split.regs.wings.len(), 12);
        assert_eq!(
            split.regs.wings,
            [
                kit::WING_HANDLE_0,
                kit::WING_HANDLE_1,
                kit::WING_HANDLE_0,
                kit::WING_HANDLE_0,
                kit::WING_HANDLE_1,
                kit::WING_HANDLE_0,
            ]
            .repeat(2)
        );
        job.clear();
        assert_eq!(job.registration_demand, None);
    }
    for (address, value) in [
        (kit::W0 + engine_native_parts::cair_wing_layout::REFERENCE_TYPE, 0),
        (kit::W0 + engine_native_parts::cair_wing_layout::POOL, 0),
        (kit::W0 + engine_native_parts::cair_wing_layout::POOL, kit::POOL0 as u64 + 0x100),
    ] {
        let mut invalid = bytes.clone();
        kit::put64(&mut invalid, address, value);
        let memory = kit::memory(&invalid);
        let direct = kit::collect_typed(&memory, [8; SIZED], 256, 0, 0);
        let (split, _, job) = kit::collect_split(&memory, [8; SIZED], 256, 0, 0);
        assert!(matches!(split.regs.outcome, Outcome::Unavailable { .. }));
        assert_eq!(job.registration_demand, None);
        kit::assert_matches_direct(&split, &direct);
    }
}

#[cfg(test)]
fn linear_air_link(
    log: &mut RawLog<AIR_BASES_N>,
    memory: &impl Memory,
    links: &Array,
    seen: &mut Vec<(u32, u32)>,
    countries: u32,
    raw: u32,
) -> Option<u32> {
    if let Some((_, slot)) = seen.iter().find(|(key, _)| *key == raw) {
        return Some(*slot);
    }
    if raw == 0 || raw >= links.count {
        return None;
    }
    let offset = (raw as usize).checked_mul(4)?;
    let start = bspan(
        log,
        memory,
        links.data.checked_add(offset),
        4,
        AIR_REGISTRATIONS_MASK,
    )?;
    let slot = bases_pool_u32(log, start);
    if slot >= countries {
        return None;
    }
    seen.push((raw, slot));
    Some(slot)
}

#[derive(Default)]
#[cfg(test)]
struct AirLinkMemory {
    value: std::cell::Cell<Option<u32>>,
    calls: std::cell::RefCell<Vec<(usize, usize)>>,
}

#[cfg(test)]
impl Memory for AirLinkMemory {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.calls.borrow_mut().push((address, output.len()));
        assert_eq!(output.len(), 4);
        output.fill(0xa5);
        let Some(value) = self.value.get() else {
            return false;
        };
        output.copy_from_slice(&value.to_le_bytes());
        true
    }
}

#[test]
fn air_bases_link_index_matches_linear_collisions_faults_and_growth() {
    let steps = [
        (0, Some(1)),
        (1, Some(2)),
        (3, Some(1)),
        (1, None),
        (3, Some(0)),
        (2, None),
        (2, Some(8)),
        (2, Some(0)),
        (2, None),
        (4, Some(3)),
        (4, Some(1)),
        (8, Some(1)),
        (u32::MAX, Some(1)),
    ];
    for index_len in [0, 1, 2, 8] {
        for capacity in [0, 1, 2, 8] {
            let links = Array {
                data: 0x1000,
                count: 8,
            };
            let mut actual = RawLog::new(32, 128);
            let mut expected = RawLog::new(32, 128);
            let mut seen = Vec::with_capacity(capacity);
            let mut linear_seen = Vec::with_capacity(capacity);
            let mut index = vec![usize::MAX; index_len];
            let index_capacity = index.capacity();
            let memory = AirLinkMemory::default();
            let reference = AirLinkMemory::default();
            let mut results = Vec::new();
            for (raw, value) in steps {
                memory.value.set(value);
                reference.value.set(value);
                let result =
                    resolve_link(&mut actual, &memory, &links, &mut seen, &mut index, 4, raw);
                assert_eq!(
                    result,
                    linear_air_link(&mut expected, &reference, &links, &mut linear_seen, 4, raw),
                    "index {index_len}, seen capacity {capacity}, raw {raw}"
                );
                results.push(result);
                assert!(actual.logs_equal(&expected));
                assert_eq!(actual.fault, expected.fault);
                assert_eq!(actual.raw_bytes, expected.raw_bytes);
                assert_eq!(actual.overflowed, expected.overflowed);
                assert_eq!(seen, linear_seen);
                assert_eq!(*memory.calls.borrow(), *reference.calls.borrow());
                assert_eq!(index.capacity(), index_capacity);
            }
            assert!(!actual.overflowed);
            assert_eq!(
                results,
                [
                    None,
                    Some(2),
                    Some(1),
                    Some(2),
                    Some(1),
                    None,
                    None,
                    Some(0),
                    Some(0),
                    Some(3),
                    Some(3),
                    None,
                    None,
                ]
            );
            assert_eq!(
                *memory.calls.borrow(),
                [
                    (0x1004, 4),
                    (0x100c, 4),
                    (0x1008, 4),
                    (0x1008, 4),
                    (0x1008, 4),
                    (0x1010, 4),
                ]
            );
        }
    }
}

#[cfg(test)]
fn kit_memory(bytes: &[u8]) -> engine_native_memory::memory::SliceMemory<'_> {
    engine_native_memory::memory::SliceMemory { base: 0, bytes }
}

#[cfg(test)]
struct SlotReads<'a> {
    inner: engine_native_memory::memory::SliceMemory<'a>,
    reads: std::cell::RefCell<Vec<usize>>,
}

#[cfg(test)]
impl engine_native_memory::Memory for SlotReads<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.borrow_mut().push(address);
        self.inner.copy(address, output)
    }
}

#[cfg(test)]
const SPARSE_GAME: usize = 0x10000;
#[cfg(test)]
const SPARSE_SLOTS: usize = 0x70000;
#[cfg(test)]
const SPARSE_COUNTRIES: u32 = 5_001;
#[cfg(test)]
const SPARSE_HANDLE: u64 = (0x43_u64 << 32) | engine_native_parts::cair_base_layout::TYPE as u64;

#[cfg(test)]
fn sparse_slot_world(stray: Option<u32>) -> Vec<u8> {
    use engine_native::{ccountry, cgame_state};
    use engine_native_air::{ccountry_air_container, cstrategic_air_manager};
    const MANAGER: usize = 0x20000;
    const HOSTS: usize = 0x21000;
    const HOST: usize = 0x22000;
    const DENSE: usize = 0x23000;
    const TABLE: usize = 0x30000;
    const LINKS: usize = 0x40000;
    const OBJECTS: usize = 0x50000;
    const CONTAINERS: usize = 0x100000;
    let put32 = |bytes: &mut Vec<u8>, at: usize, value: u32| {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    let put64 = |bytes: &mut Vec<u8>, at: usize, value: u64| {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    };
    let header = |bytes: &mut Vec<u8>, at: usize, data: usize, count: u32| {
        put64(bytes, at, data as u64);
        put32(bytes, at + 8, count);
        put32(bytes, at + 12, count);
    };
    let mut bytes = vec![0; CONTAINERS + 4 * 0x100];
    let game = SPARSE_GAME;
    header(
        &mut bytes,
        game + cgame_state::COUNTRIES,
        TABLE,
        SPARSE_COUNTRIES,
    );
    header(
        &mut bytes,
        game + cgame_state::COUNTRY_LINKS,
        LINKS,
        SPARSE_COUNTRIES,
    );
    put64(
        &mut bytes,
        game + cgame_state::STRATEGIC_AIR_MANAGER,
        MANAGER as u64,
    );
    put64(
        &mut bytes,
        MANAGER,
        cstrategic_air_manager::VTABLE_RVA.0 as u64,
    );
    header(
        &mut bytes,
        MANAGER + cstrategic_air_manager::STATELESS_AIR_BASES,
        HOSTS,
        1,
    );
    put64(&mut bytes, HOSTS, HOST as u64);
    put64(
        &mut bytes,
        HOST,
        engine_native_parts::cair_base_layout::VTABLE_RVA.0 as u64,
    );
    put64(
        &mut bytes,
        HOST + engine_native_parts::cair_base_layout::HANDLE,
        SPARSE_HANDLE,
    );
    put64(
        &mut bytes,
        HOST + engine_native_parts::cair_base_layout::HOST_REFERENCE,
        (3 << 32) | 51,
    );
    header(
        &mut bytes,
        HOST + engine_native_air::cair_base::COUNTRY_CONTAINERS,
        SPARSE_SLOTS,
        SPARSE_COUNTRIES,
    );
    header(
        &mut bytes,
        HOST + engine_native_air::cair_base::REGISTERED_CONTAINERS,
        DENSE,
        3,
    );
    for slot in 1..SPARSE_COUNTRIES {
        let object = OBJECTS + slot as usize * 16;
        put64(&mut bytes, TABLE + slot as usize * 8, object as u64);
        put32(&mut bytes, LINKS + slot as usize * 4, slot);
        put64(&mut bytes, object, ccountry::VTABLE_RVA.0 as u64);
        put32(&mut bytes, object + ccountry::ID, slot);
    }
    let occupied = [1_u32, 2600, 5000];
    for (index, slot) in occupied.into_iter().chain(stray).enumerate() {
        let container = CONTAINERS + index * 0x100;
        put64(
            &mut bytes,
            container,
            ccountry_air_container::VTABLE_RVA.0 as u64,
        );
        put32(
            &mut bytes,
            container + ccountry_air_container::COUNTRY,
            slot,
        );
        put64(
            &mut bytes,
            container + ccountry_air_container::CAPACITY_RAW,
            u64::from(slot),
        );
        put64(
            &mut bytes,
            SPARSE_SLOTS + slot as usize * 8,
            container as u64,
        );
        if index < occupied.len() {
            put64(&mut bytes, DENSE + index * 8, container as u64);
        }
    }
    bytes
}

#[cfg(test)]
fn sparse_slot_copy(
    bytes: &[u8],
    run: crate::air_base_changes::SlotRun,
) -> (AirBasesJob, Vec<usize>) {
    let memory = SlotReads {
        inner: kit_memory(bytes),
        reads: Default::default(),
    };
    let ctx = AirBasesCopyContext {
        hour: 0,
        force_full: false,
        base: 0,
        game_state: SPARSE_GAME,
    };
    let mut job = AirBasesJob::fixture();
    job.slot_run = run;
    if !copy_air_bases_fixture(&memory, ctx, &mut job).raw_ok {
        assert!(job.grow_for_next());
        job.grow();
        job.clear();
    }
    memory.reads.borrow_mut().clear();
    assert!(copy_air_bases_fixture(&memory, ctx, &mut job).raw_ok);
    (job, memory.reads.into_inner())
}

#[cfg(test)]
fn sparse_slot_decode(
    bytes: &[u8],
    job: &AirBasesJob,
) -> (
    crate::extended::fog::RegistrationsSnapshot,
    crate::extended::fog::RegistrationsSnapshot,
) {
    use crate::extended::fog;
    let rows = 8;
    let mut owned = fog::Captured::with_capacities(&fog::Capacities {
        rows: [0, 0, 0, 0, 0, rows, 0],
        radar_provinces: 0,
        area_provinces: 0,
        wings: 1,
    });
    let mut ticks = [0; AIR_BASES_N];
    owned.registrations_raw_mode = true;
    owned.decode_registrations_payload(0, job, &mut ticks);
    let direct =
        fog::Captured::collect_registrations_direct(rows, 1, &kit_memory(bytes), 0, SPARSE_GAME);
    (owned.registrations_snapshot(), direct)
}

#[test]
fn a_container_the_dense_list_lacks_is_missed_by_the_plan_alone() {
    let _hint = crate::sizing::hint_guard();
    use crate::air_base_changes::SlotRun;
    for stray in [2, 4000] {
        let bytes = sparse_slot_world(Some(stray));
        let (job, _) = sparse_slot_copy(&bytes, SlotRun { dense: true });
        let (missed, direct) = sparse_slot_decode(&bytes, &job);
        assert_eq!(direct.outcome, Outcome::Rows { len: 4 });
        assert_eq!(missed.outcome, Outcome::Rows { len: 3 });
        let (job, _) = sparse_slot_copy(&bytes, SlotRun { dense: false });
        assert_eq!(job.slot_report.full, 1);
        let (decoded, direct) = sparse_slot_decode(&bytes, &job);
        assert_eq!(
            (decoded.outcome, &decoded.rows, &decoded.wings),
            (direct.outcome, &direct.rows, &direct.wings)
        );
    }
}

#[test]
fn supply_merges_into_sorted_ground_crews_and_adds_flagged_rows() {
    use engine_map_air::map_air_supply::Summary;
    let crew = |country, region, enabled| rows::AirGroundCrewRow::without_supply(country, region, enabled);
    let sample = |country, region, needed| Summary {
        country_pointer: 0x100 * country as usize,
        region_pointer: if region == u32::MAX { 0 } else { 0x10 * region as usize },
        country,
        region,
        severity: 1,
        needed,
        supplied: 2,
        deficit: 3,
    };
    let mut ground = vec![crew(1, 4, Some(1)), crew(1, 9, Some(1)), crew(3, 2, None)];
    let supply = [
        sample(1, 4, 10),
        sample(1, 6, 11),
        sample(1, u32::MAX, 0),
        sample(2, u32::MAX, 0),
    ];
    let mut merged = Vec::new();
    let mut asked = Vec::new();
    super::merge_supply(&mut ground, &mut merged, &supply, |country, region| {
        asked.push((country, region));
        Some(1)
    })
    .unwrap();
    let keys: Vec<_> = ground.iter().map(|row| (row.country, row.region, row.enabled)).collect();
    assert_eq!(
        keys,
        [
            (1, 4, Some(1)),
            (1, 6, Some(1)),
            (1, 9, Some(1)),
            (1, u32::MAX, None),
            (2, u32::MAX, None),
            (3, 2, None),
        ]
    );
    assert_eq!(asked, [(0x100, 0x60)]);
    let supply = |at: usize| match ground[at].supply_summary() {
        rows::Recorded::Value(supply) => supply,
        rows::Recorded::NotRecorded => panic!("a captured row records its supply"),
    };
    assert_eq!(
        supply(0),
        Some(rows::AirSupplySummary {
            severity: 1,
            needed: 10,
            supplied: 2,
            deficit: 3,
        })
    );
    assert_eq!(ground[0].supply, rows::Recorded::Value(None));
    assert_eq!(supply(2), None);
    assert_eq!(supply(5), None);
}
