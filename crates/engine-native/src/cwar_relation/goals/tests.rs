use super::*;
use crate::ccountry::synthetic::World;

fn fixture(countries: u32) -> (World, Vec<usize>) {
    let mut world = World::new(0x4000_0000, countries, 0x1100);
    let definition = world.alloc(0x10);
    world.u32(definition + TYPE_TOKEN, 123);
    let mut goals = Vec::new();
    for country in 1..=countries {
        let owner = world.object(country);
        let diplomacy = world.alloc(0x300);
        let list = world.alloc(8);
        let goal = world.alloc(0x90);
        let state_list = world.alloc(32);
        let first = world.alloc(cstate::ID + 4);
        let second = world.alloc(cstate::ID + 4);
        world.u64(owner + ccountry::DIPLOMACY_STATUS, diplomacy as u64);
        world.u64(
            diplomacy,
            (world.module + engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA.0) as u64,
        );
        world.u64(diplomacy + engine_native_parts::cdiplomacy_status_layout::COUNTRY, owner as u64);
        world.array(diplomacy + engine_native_parts::cdiplomacy_status_layout::OWNED_WARGOALS, list, 1);
        world.u64(list, goal as u64);
        world.u64(goal, (world.module + VTABLE_RVA.0) as u64);
        world.u32(goal + RECIPIENT, 0x8000_0000 | country);
        world.u64(goal + GOAL_TYPE, definition as u64);
        world.array(goal + STATES, state_list, 4);
        world.u64(state_list, first as u64);
        world.u64(state_list + 8, 0);
        world.u64(state_list + 16, second as u64);
        world.u64(state_list + 24, first as u64);
        world.u32(first + cstate::ID, country);
        world.u32(second + cstate::ID, country + 10_000);
        goals.push(goal);
    }
    (world, goals)
}

fn capture(world: &World, rows: &mut Vec<Row>, states: &mut Vec<u32>) -> Walk {
    walk(
        &world.memory(),
        world.module,
        world.game_state(),
        rows,
        states,
    )
}

#[test]
fn owned_rosters_preserve_order_raw_targets_tokens_nulls_and_demand() {
    let (world, _) = fixture(4);
    let mut rows = vec![Row::default(); 4];
    let mut states = vec![0; 16];
    let captured = capture(&world, &mut rows, &mut states);
    assert_eq!(captured.outcome, Outcome::Rows { len: 4 });
    assert_eq!(
        captured.required,
        Demand {
            rows: 4,
            states: 16,
        }
    );
    for (index, row) in rows.iter().enumerate() {
        let country = index as u32 + 1;
        assert_eq!(
            (row.country, row.ordinal, row.recipient, row.goal_type),
            (country, 0, 0x8000_0000 | country, 123)
        );
        assert_eq!(
            &states[row.state_start..row.state_start + row.state_count],
            &[country, 0, country + 10_000, country]
        );
    }
    let demand = walk_buffer(
        &world.memory(),
        world.module,
        world.game_state(),
        engine_native_memory::walk::Buffer::Count,
        engine_native_memory::walk::Buffer::Count,
    );
    assert_eq!(demand.required, captured.required);
    assert_eq!(
        demand.outcome,
        Outcome::Truncated {
            len: 0,
            unread_rows: 4,
        }
    );
}

#[test]
fn an_observed_empty_roster_is_complete_and_missing_or_null_inputs_are_unavailable() {
    let (mut world, goals) = fixture(1);
    let owner = world.object(1);
    let diplomacy =
        read::<u64>(&world.memory(), owner + ccountry::DIPLOMACY_STATUS).unwrap() as usize;
    world.array(diplomacy + engine_native_parts::cdiplomacy_status_layout::OWNED_WARGOALS, 0, 0);
    assert_eq!(
        capture(&world, &mut Vec::new(), &mut Vec::new()).outcome,
        Outcome::Rows { len: 0 }
    );
    world.u64(owner + ccountry::DIPLOMACY_STATUS, 0);
    assert_eq!(
        capture(&world, &mut Vec::new(), &mut Vec::new()).outcome,
        Outcome::Unavailable {
            reason: "owned wargoal diplomacy root is null",
        }
    );
    world.u64(owner + ccountry::DIPLOMACY_STATUS, diplomacy as u64);
    let list = world.alloc(8);
    world.array(diplomacy + engine_native_parts::cdiplomacy_status_layout::OWNED_WARGOALS, list, 1);
    world.u64(list, goals[0] as u64);
    world.u64(goals[0] + GOAL_TYPE, 0);
    assert_eq!(
        capture(&world, &mut vec![Row::default()], &mut vec![0; 4]).outcome,
        Outcome::Unavailable {
            reason: "owned wargoal type pointer is null or invalid",
        }
    );
    world.u64(list, 0);
    assert_eq!(
        capture(&world, &mut Vec::new(), &mut Vec::new()).outcome,
        Outcome::Unavailable {
            reason: "owned wargoal pointer is null",
        }
    );
}
