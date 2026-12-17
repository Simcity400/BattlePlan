use super::super::*;
use super::*;
use crate::carmy::organisation_movement::{
    LOW_ORGANISATION_FOR_ATTACK_RVA,
    land_speed_demand,
};

fn below_threshold(current: i64, maximum: i64, threshold: i64) -> Result<bool, &'static str> {
    let share = if (current as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        MOVEMENT_ONE
    } else {
        cunit::eta_ratio(current, maximum)?.clamp(0, MOVEMENT_ONE)
    };
    Ok(share < threshold)
}

fn land_province(
    memory: &impl Memory,
    base: usize,
    province: usize,
) -> Result<(u32, u8), &'static str> {
    let definition = movement_definition(memory, base, province)?;
    Ok((
        presentation_field(memory, province, cprovince::ID)?,
        presentation_field::<u8>(
            memory,
            definition,
            crate::cprovince::definition::TERRAIN_FLAGS,
        )?,
    ))
}

fn capture_serial(
    packet: &mut StatusPacket,
    memory: &impl Memory,
    base: usize,
    state: usize,
    seeds: &[DivisionSeed],
) -> u64 {
    let mut refused = 0;
    let mut threshold = None;
    for index in 0..packet.units.len() {
        let value = (|| -> Result<Option<[i64; 2]>, &'static str> {
            let seed = seeds.get(index).ok_or("organisation census missing")?;
            let route = seed
                .ordinary_route
                .and_then(|h| Array::from_header(h, 4))
                .ok_or("organisation movement route unreadable")?;
            if route.count == 0 {
                return Ok(None);
            }
            if seed
                .naval_transfer_membership
                .is_some_and(|value| value != 0)
            {
                return Ok(None);
            }
            let location = seed.location.ok_or("organisation location unreadable")?;
            let (ordinary, route_refused) = land_speed_demand(
                land_province(memory, base, location),
                (0..route.count).map(|index| {
                    movement_route_province(memory, base, state, route, index)
                        .and_then(|province| land_province(memory, base, province))
                }),
            );
            refused += route_refused.saturating_sub(u64::from(ordinary.is_err()));
            if !ordinary? {
                return Ok(None);
            }
            seed.naval_transfer_membership
                .ok_or("organisation transfer unreadable")?;
            if seed
                .strategic_redeployment
                .ok_or("organisation redeployment unreadable")?
                != 0
            {
                let roster = || seed.roster_owner.ok_or("organisation roster unreadable");
                let expeditionary = seed
                    .expeditionary_owner
                    .ok_or("organisation owner unreadable")?;
                let raw = if expeditionary as i32 > 0 {
                    expeditionary
                } else {
                    roster()?
                };
                let owner = ccountry::Reader::new(memory, base, state)?.resolve(raw)?;
                let inputs = strategic_action::read_inputs(
                    memory,
                    base,
                    state,
                    raw,
                    owner.pointer,
                    roster,
                    || movement_pointer(memory, location, cprovince::STATE),
                )
                .map_err(|failure| failure.reason())?;
                if !inputs.blocked() {
                    return Ok(None);
                }
            }
            let current = seed
                .organisation
                .ok_or("movement organisation unreadable")?;
            let maximum = packet
                .unit_maxima(index)
                .ok_or("movement maximum organisation unreadable")?
                .effective()
                .1;
            let limit = *threshold.get_or_insert_with(|| {
                presentation_global(memory, base, LOW_ORGANISATION_FOR_ATTACK_RVA)
            });
            if !below_threshold(current, maximum, limit?)? {
                return Ok(None);
            }
            if !movement_attacking(memory, base, state, seed.pointer)? {
                return Ok(None);
            }
            Ok(Some([current, maximum]))
        })();
        refused += u64::from(value.is_err());
        packet.units[index].movement_organisation = value.ok();
    }
    refused
}

fn fixture(count: usize) -> (PresentationMemory, Vec<DivisionSeed>) {
    let mut source = normal_route_fixture();
    p64(
        &mut source.bytes,
        0x11000 + engine_native_parts::csub_unit_definition::MAXIMUM_ORGANISATION,
        1_000_000,
    );
    p64(&mut source.bytes, A1 + ORGANISATION, 1_000_000);
    let mut seed = [DivisionSeed {
        pointer: A1,
        division: presentation_source()[0].division,
        ..Default::default()
    }];
    capture_division_seeds(&source, &mut seed);
    let seeds = (0..count)
        .map(|index| {
            let division = ((index as u64 + 1) << 32) | 9;
            DivisionSeed {
                division,
                handle: Some(division),
                ..seed[0]
            }
        })
        .collect();
    (source, seeds)
}

fn packet(source: &impl Memory, seeds: &[DivisionSeed]) -> StatusPacket {
    let mut packet = StatusPacket::new(seeds.len()).unwrap();
    assert_eq!(
        packet.capture(
            source,
            0,
            GS,
            seeds,
            Outcome::Rows { len: seeds.len() },
        ),
        Outcome::Rows { len: seeds.len() }
    );
    packet
}

fn projected(packet: &StatusPacket) -> Vec<StatusRow> {
    let mut rows = vec![StatusRow::default(); packet.units.len()];
    assert_eq!(
        project_status(packet, &mut rows),
        Outcome::Rows { len: rows.len() }
    );
    rows
}


#[test]
fn division_status_organisation_transient_faults_do_not_poison_later_divisions() {
    use std::cell::Cell;
    struct Once<'a> {
        source: &'a PresentationMemory,
        fault: usize,
        spent: Cell<bool>,
    }
    impl Memory for Once<'_> {
        fn copy(&self, address: usize, out: &mut [u8]) -> bool {
            if address == self.fault && !self.spent.replace(true) {
                return false;
            }
            self.source.copy(address, out)
        }
    }
    let (source, seeds) = fixture(3);
    for fault in [
        P1,
        P1 + cprovince::DEFINITION,
        P1 + cprovince::ID,
        0x12000 + crate::cprovince::definition::ID,
        0x12000 + crate::cprovince::definition::TERRAIN_FLAGS,
        GS + cgame_state::PROVINCES,
    ] {
        let mut expected = packet(&source, &seeds);
        let mut actual = packet(&source, &seeds);
        let old = capture_serial(
            &mut expected,
            &Once {
                source: &source,
                fault,
                spent: Cell::new(false),
            },
            0,
            GS,
            &seeds,
        );
        let new = actual.capture_movement_organisation(
            &Once {
                source: &source,
                fault,
                spent: Cell::new(false),
            },
            0,
            GS,
            &seeds,
        );
        assert_eq!(new, old, "{fault:#x}");
        assert_eq!(projected(&actual), projected(&expected), "{fault:#x}");
        assert!(
            actual.units[1..]
                .iter()
                .all(|unit| unit.movement_organisation.is_some())
        );
    }
}
