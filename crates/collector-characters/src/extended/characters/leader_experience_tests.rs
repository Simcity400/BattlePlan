use super::{
    census_tests::{MODULE, World, capacities, context},
    *,
};
use collector_observers::unit_leader_changes::Watches;

struct DailyReadGuard<'a> {
    world: &'a World,
}
impl Memory for DailyReadGuard<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        let end = address.saturating_add(output.len());
        let overlaps = |start: usize, len| address < start + len && start < end;
        for index in 0..self.world.characters {
            if let Some(pointer) = World::unit(index) {
                for field in [
                    cunit_leader::TRAIT_EXPERIENCE_DATA,
                    cunit_leader::TRAIT_EXPERIENCE_FACTORS,
                ] {
                    assert!(
                        !overlaps(pointer + field, 16),
                        "off-slot training vector read"
                    );
                }
            }
        }
        self.world.copy(address, output)
    }
}

fn acquire(memory: &impl Memory, job: &mut CharactersJob, daily: bool, full: bool) -> Captured {
    let mut active = PART_MASKS[0];
    active[5] = daily || full;
    let mut ctx = context(active);
    ctx.force_full = full;
    let report = copy_characters(memory, ctx, job, Roles::Gather);
    assert!(report.raw_ok && !report.plan_failed);
    let mut frame = Captured::with_capacities(&capacities());
    frame.set_character_activity(active);
    frame.decode_characters_payload(MODULE, job, &mut [0; N]);
    frame.remember_templates(job);
    job.prepare_read_plans();
    job.clear();
    frame
}

fn xp(frame: &Captured, id: u32) -> i64 {
    let TableView::Complete(TableRows::UnitLeaders(rows)) = frame.tables()[3].clone() else {
        panic!("complete leaders: {:?}", frame.outcomes());
    };
    rows.iter().find(|row| row.id == id).unwrap().experience
}

fn observed_job(world: &World, leaders: &'static Watches) -> CharactersJob {
    leaders.enable(world.characters);
    let mut job = CharactersJob::new_part(0);
    job.unit_carry = leader_carry::UnitCarry::with(leaders, leader_carry::UNITS);
    job
}

#[test]
fn leader_xp_stays_current_across_jobs_while_training_waits_for_its_slot() {
    let _globals = crate::extended::characters::test_globals();
    let mut world = World::new(8);
    let army = World::unit(5).unwrap();
    let mut first = CharactersJob::new_part(0);
    let before = acquire(&world, &mut first, true, true);
    assert_ne!(xp(&before, 2_000_005), -765_432);
    assert!(matches!(before.tables()[5], TableView::Complete(_)));
    world.patch(
        army + cunit_leader::EXPERIENCE,
        &(-765_432_i64).to_le_bytes(),
    );
    world.patch(army + carmy_leader::ATTACK, &77_i32.to_le_bytes());
    world.characters = 12;
    world.historical = 11;
    let navy = World::unit(9).unwrap();
    world.patch(navy + cunit_leader::EXPERIENCE, &(-123_i64).to_le_bytes());
    let guard = DailyReadGuard { world: &world };
    let mut next = CharactersJob::new_part(0);
    let after = acquire(&guard, &mut next, false, false);
    assert_eq!(xp(&after, 2_000_005), -765_432);
    assert_eq!(xp(&after, 2_000_009), -123, "new roles read immediately");
    assert!(
        matches!(after.tables()[5], TableView::Unavailable { ref reason }
        if reason == replay_data::cadence::SKIPPED_REASON)
    );
    assert_eq!(
        after
            .units
            .rows
            .rows
            .iter()
            .find(|row| row.native.id == 2_000_005)
            .unwrap()
            .native
            .components[0],
        77
    );
    world.patch(army + cunit_leader::ID, &99_u32.to_le_bytes());
    let guard = DailyReadGuard { world: &world };
    let reused = acquire(&guard, &mut first, false, false);
    assert_eq!(xp(&reused, 99), -765_432);
    world.patch(army + cunit_leader::EXPERIENCE, &i64::MIN.to_le_bytes());
    let refreshed = acquire(&world, &mut next, false, true);
    assert_eq!(xp(&refreshed, 99), i64::MIN);
    assert!(matches!(refreshed.tables()[5], TableView::Complete(_)));
}

#[test]
fn leader_xp_repeated_unwind_cannot_restore_an_old_sample() {
    let _globals = crate::extended::characters::test_globals();
    struct Unwind;
    impl Memory for Unwind {
        fn copy(&self, _: usize, _: &mut [u8]) -> bool {
            panic!("synthetic character acquisition unwind");
        }
    }
    let mut world = World::new(8);
    let pointer = World::unit(5).unwrap();
    static LEADERS: Watches = Watches::new();
    let mut job = observed_job(&world, &LEADERS);
    acquire(&world, &mut job, true, true);
    world.patch(
        pointer + cunit_leader::EXPERIENCE,
        &(-987_i64).to_le_bytes(),
    );
    for _ in 0..2 {
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                acquire(&Unwind, &mut job, false, false)
            }))
            .is_err()
        );
    }
    let recovered = acquire(&world, &mut job, false, false);
    assert_eq!(xp(&recovered, 2_000_005), -987);
}

#[test]
fn leader_xp_refresh_revokes_samples_even_when_the_worker_does_not_start() {
    let _globals = crate::extended::characters::test_globals();
    let mut world = World::new(8);
    let pointer = World::unit(5).unwrap();
    static LEADERS: Watches = Watches::new();
    let mut job = observed_job(&world, &LEADERS);
    acquire(&world, &mut job, true, true);
    world.patch(pointer + cunit_leader::EXPERIENCE, &(-17_i64).to_le_bytes());
    drop(LEADERS.notify(pointer, 23));
    let changed = acquire(&DailyReadGuard { world: &world }, &mut job, false, false);
    assert_eq!(xp(&changed, 2_000_005), -17);
    world.patch(pointer + cunit_leader::EXPERIENCE, &i64::MIN.to_le_bytes());
    let mut rejected = Captured::with_capacities(&capacities());
    rejected.prepare_hour(true);
    let recovered = acquire(&world, &mut job, false, false);
    assert_eq!(xp(&recovered, 2_000_005), i64::MIN);
}
