use super::*;
use engine_native_memory::memory::SliceMemory;
use engine_native_parts::cequipment_type;

struct Fixture(Vec<u8>);
impl Memory for Fixture {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        if address == definition::DATABASE_RVA.0 && output.len() == 8 {
            output.copy_from_slice(&(DATABASE as u64).to_le_bytes());
            return true;
        }
        SliceMemory { base: 0, bytes: &self.0 }.copy(address, output)
    }
}
impl Fixture {
    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }
    fn word(&mut self, at: usize, value: u64) {
        self.put(at, &value.to_le_bytes());
    }
    fn array(&mut self, at: usize, data: usize, count: u32) {
        self.word(at, data as u64);
        self.put(at + 8, &count.to_le_bytes());
        self.put(at + 12, &count.to_le_bytes());
    }
    fn equipment(&mut self, at: usize, token: u32) {
        self.word(at, cequipment_type::VTABLE_RVA.0 as u64);
        self.put(at + cequipment_type::TOKEN, &token.to_le_bytes());
        self.0[at + cequipment_type::ACTIVE] = 1;
    }
    fn adjuster(&mut self, at: usize, [attack, defence, movement]: [i64; 3]) {
        self.word(at, definition::UNIT_ADJUSTER_VTABLE_RVA.0 as u64);
        self.put(at + definition::UNIT_ADJUSTER_ATTACK, &attack.to_le_bytes());
        self.put(at + definition::UNIT_ADJUSTER_DEFENCE, &defence.to_le_bytes());
        self.put(at + definition::UNIT_ADJUSTER_MOVEMENT, &movement.to_le_bytes());
    }
    fn definition(&mut self, at: usize, token: u32) {
        self.word(at, definition::VTABLE_RVA.0 as u64);
        self.put(at + definition::TOKEN, &token.to_le_bytes());
        self.0[at + definition::IS_REAL] = 1;
    }
}

const DATABASE: usize = 0x1800;
const COUNTRY: usize = 0x3000;
const DEPLOYMENT: usize = 0x3800;
const GLOBAL_DEFINITION: usize = 0x4000;
const CLONE: usize = 0x5000;
const INFANTRY_EQUIPMENT: usize = 0x6000;
const MOTORIZED: usize = 0x6100;
const CATEGORY: usize = 0x6200;
const REQUIREMENTS: usize = 0x6400;
const ESSENTIALS: usize = 0x6500;
const CATEGORIES: usize = 0x6600;
const MULTS: usize = 0x6700;
const MULT_STATS: usize = 0x6800;
const NEED_GROUPS: usize = 0x6900;
const NEEDS: usize = 0x6a00;
const TERRAIN: usize = 0x6b00;

const ADJUSTED: [[i64; 3]; 7] = [[-10_000, 0, 0], [0, 15_000, 0], [-20_000, 0, -5_000], [-30_000, -1, 0], [0, 0, -40_000], [5_000, 6_000, 7_000], [-8_000, 0, 1]];

fn fixture() -> Fixture {
    let mut memory = Fixture(vec![0; 0x7000]);
    memory.array(0x1000 + engine_native::cgame_state::COUNTRIES, 0x2000, 2);
    memory.array(0x1000 + engine_native::cgame_state::COUNTRY_LINKS, 0x2100, 2);
    memory.word(0x2008, COUNTRY as u64);
    memory.put(0x2104, &1_u32.to_le_bytes());
    memory.word(COUNTRY, ccountry::VTABLE_RVA.0 as u64);
    memory.put(COUNTRY + ccountry::ID, &1_u32.to_le_bytes());
    memory.word(COUNTRY + ccountry::DEPLOYMENT_MANAGER, DEPLOYMENT as u64);
    memory.word(DEPLOYMENT, cdeployment_status::VTABLE_RVA.0 as u64);
    memory.word(DEPLOYMENT + cdeployment_status::OWNER, COUNTRY as u64);
    memory.array(DEPLOYMENT + cdeployment_status::LOCAL_SUBUNITS, 0x2200, 1);
    memory.word(0x2200, CLONE as u64);
    memory.array(DATABASE + definition::DATABASE_VECTOR, 0x2300, 2);
    memory.word(0x2308, GLOBAL_DEFINITION as u64);
    memory.definition(GLOBAL_DEFINITION, 41);
    memory.definition(CLONE, 41);
    memory.equipment(INFANTRY_EQUIPMENT, 0x100);
    memory.equipment(MOTORIZED, 0x200);
    memory.word(INFANTRY_EQUIPMENT + cequipment_type::FILL_WEIGHT, 300_000);
    memory.put(CATEGORY + unit_bonuses::CATEGORY_TOKEN, &0x300_u32.to_le_bytes());
    memory.word(CLONE + definition::TRANSPORT, MOTORIZED as u64);
    memory.word(CLONE + definition::EQUIPMENT_FUEL_FACTOR, 120_000);
    memory.word(CLONE + definition::COMBAT_WIDTH, 200_000);
    memory.put(CLONE + definition::STATS, &(-5_i64).to_le_bytes());
    memory.put(CLONE + definition::STATS + 77 * 8, &9_i64.to_le_bytes());
    memory.put(CLONE + definition::GROUP, &0x2f9c_u32.to_le_bytes());
    memory.word(CLONE + definition::AIR_FLAGS, 1 << 24);
    memory.0[CLONE + definition::AFFECTS_SPEED] = 1;
    memory.array(CLONE + definition::ARCHETYPE_REQUIREMENTS_DATA, REQUIREMENTS, 1);
    memory.word(REQUIREMENTS, INFANTRY_EQUIPMENT as u64);
    memory.word(REQUIREMENTS + 8, 10_000_000);
    memory.array(CLONE + definition::ESSENTIAL_ARCHETYPES, ESSENTIALS, 1);
    memory.word(ESSENTIALS, INFANTRY_EQUIPMENT as u64);
    memory.array(CLONE + definition::CATEGORIES, CATEGORIES, 1);
    memory.word(CATEGORIES, CATEGORY as u64);
    memory.array(CLONE + definition::BATTALION_MULTS, MULTS, 1);
    memory.word(MULTS + unit_bonuses::GRANT_CATEGORY, CATEGORY as u64);
    memory.array(MULTS + unit_bonuses::GRANT_STATS, MULT_STATS, 1);
    memory.0[MULTS + unit_bonuses::GRANT_ADD] = 1;
    memory.put(MULT_STATS, &0x3c_u32.to_le_bytes());
    memory.put(MULT_STATS + unit_bonuses::GRANT_STAT_AMOUNT, &4_000_i64.to_le_bytes());
    memory.0[CLONE + definition::UNLOCKED] = 1;
    memory.put(GLOBAL_DEFINITION + definition::DESIGN_COST_MODIFIER, &0x2a7_u32.to_le_bytes());
    memory.put(CLONE + definition::DESIGN_COST_MODIFIER, &0x2a7_u32.to_le_bytes());
    for (at, offset) in definition::DESIGNER_ADJUSTERS.into_iter().enumerate() {
        memory.adjuster(CLONE + offset, ADJUSTED[at]);
    }
    memory.array(CLONE + definition::MOVEMENT_TERRAIN_ADJUSTERS, TERRAIN, 2);
    memory.adjuster(TERRAIN, ADJUSTED[5]);
    memory.adjuster(TERRAIN + definition::UNIT_ADJUSTER_STRIDE, ADJUSTED[6]);
    memory.array(CLONE + definition::MODULE_NEEDS, NEED_GROUPS, 2);
    memory.array(NEED_GROUPS, NEEDS, 2);
    memory.array(NEED_GROUPS + definition::MODULE_NEED_GROUP_STRIDE, NEEDS + 2 * definition::MODULE_NEED_STRIDE, 1);
    for (at, (token, amount)) in [(0x400_u32, 1_i32), (0x401, 2), (0x402, 1)].into_iter().enumerate() {
        memory.put(NEEDS + at * definition::MODULE_NEED_STRIDE, &token.to_le_bytes());
        memory.put(NEEDS + at * definition::MODULE_NEED_STRIDE + 4, &amount.to_le_bytes());
    }
    memory
}

#[derive(Default)]
struct Captured {
    rows: Vec<Row>,
    values: Vec<i64>,
    requirements: Vec<LocalRequirement>,
    tokens: Vec<u32>,
    grants: Vec<Grant>,
    grant_stats: Vec<Stat>,
    module_needs: Vec<ModuleNeed>,
}

fn capture(memory: &Fixture) -> (Walk, Captured) {
    let mut captured = Captured::default();
    let walk = walk(
        memory,
        0,
        0x1000,
        Buffers::growing(
            &mut captured.rows,
            &mut captured.values,
            &mut captured.requirements,
            &mut captured.tokens,
            &mut captured.grants,
            &mut captured.grant_stats,
            &mut captured.module_needs,
        ),
    );
    (walk, captured)
}

#[test]
fn globals_then_every_clone_keep_the_whole_stat_block_and_designer_inputs() {
    let memory = fixture();
    let (walk, captured) = capture(&memory);
    assert_eq!(walk.outcome, Outcome::Rows { len: 2 });
    assert_eq!(walk.written, walk.required);
    let demand = super::walk(&memory, 0, 0x1000, Buffers::demand());
    assert_eq!(demand.required, walk.required);
    let (global, clone) = (captured.rows[0], captured.rows[1]);
    assert_eq!((global.scope, global.token, global.transport, global.requirements.len), (GLOBAL, 41, 0, 0));
    assert_eq!((clone.scope, clone.token, clone.transport), (1, 41, 0x200));
    assert_eq!((clone.fuel_factor, clone.combat_width, clone.group, clone.types, clone.affects_speed), (120_000, 200_000, 0x2f9c, 1 << 24, 1));
    let stats = &captured.values[clone.stats.start..clone.stats.start + clone.stats.len];
    assert_eq!((stats.len(), stats[0], stats[77]), (78, -5, 9));
    assert_eq!(captured.requirements[clone.requirements.start], LocalRequirement { archetype_token: 0x100, amount_raw: 10_000_000 });
    assert_eq!(captured.tokens[clone.essentials.start..clone.essentials.start + 1], [0x100]);
    assert_eq!(captured.tokens[clone.categories.start..clone.categories.start + 1], [0x300]);
    let grant = captured.grants[clone.battalion_mults.start];
    assert_eq!((grant.category_token, grant.add), (0x300, 1));
    assert_eq!(captured.grant_stats[grant.stats.start], Stat { selector: 0x3c, value_raw: 4_000 });
    let weight = LocalRequirement { archetype_token: 0x100, amount_raw: 300_000 };
    assert_eq!(captured.requirements[clone.weights.start..clone.weights.start + clone.weights.len], [weight, weight], "each needed and essential archetype's fill weight, in order");
    assert_eq!((global.ordinal, global.unlocked, global.module_needs.len), (1, 0, 0), "a global definition is listed at its database index");
    assert_eq!((clone.ordinal, clone.unlocked), (0, 1), "a clone is listed at its place in the country's own list, with its unlocked byte");
    assert_eq!((global.cost_modifier, clone.cost_modifier), (0x2a7, 0x2a7), "every definition names the country modifier that scales its designer edit cost (+0x5f0)");
    let needs = |captured: &Captured, row: Row| captured.module_needs[row.module_needs.start..row.module_needs.start + row.module_needs.len].to_vec();
    let expected = vec![
        ModuleNeed { group: 0, token: 0x400, amount: 1 },
        ModuleNeed { group: 0, token: 0x401, amount: 2 },
        ModuleNeed { group: 1, token: 0x402, amount: 1 },
    ];
    assert_eq!(needs(&captured, clone), expected, "every module need in group order, each with its group");
    let adjusters = |captured: &Captured, row: Row| row.adjusters.map(|span| captured.values[span.start..span.start + span.len].to_vec());
    assert_eq!(adjusters(&captured, clone), Some(ADJUSTED.concat()), "the night, fort, river, amphibious and snow adjusters, then each terrain's, as attack, defence and movement");
    assert_eq!(global.adjusters, None, "a definition whose adjusters do not verify keeps every other fact and holds no adjusters");
    engine_sites::with_postern_1_20_2(|| {
        let mut expanded = fixture();
        let first = CLONE + definition::MAXIMUM_SPEED;
        expanded.0.copy_within(first..CLONE + definition::DESIGNER_SPAN, first + 8);
        expanded.word(first, 333);
        expanded.word(INFANTRY_EQUIPMENT + cequipment_type::FILL_WEIGHT + 8, 333_000);
        expanded.put(MULT_STATS, &63_u32.to_le_bytes());
        let (walk, updated) = capture(&expanded);
        assert_eq!(walk.outcome, Outcome::Rows { len: 2 });
        let row = updated.rows[1];
        let values = &updated.values[row.stats.start..row.stats.start + row.stats.len];
        assert_eq!(&values[..78], stats);
        assert_eq!(values[78], 333);
        assert_eq!(updated.grant_stats[0].selector, 62);
        assert_eq!(updated.requirements[row.weights.start].amount_raw, 333_000);
        assert_eq!(row.group, clone.group);
        assert_eq!(row.affects_speed, clone.affects_speed);
        assert_eq!(row.unlocked, clone.unlocked);
        assert_eq!(row.cost_modifier, clone.cost_modifier, "the edit cost key moves with the inserted stat");
        assert_eq!(needs(&updated, row), expected);
        assert_eq!(adjusters(&updated, row), Some(ADJUSTED.concat()), "the adjusters move with the inserted stat");
    });
    let mut unreadable = fixture();
    unreadable.array(CLONE + definition::MOVEMENT_TERRAIN_ADJUSTERS, 0x7000 - definition::UNIT_ADJUSTER_STRIDE, 2);
    let (walk, captured) = capture(&unreadable);
    assert_eq!((walk.outcome, captured.rows[1].adjusters), (Outcome::Rows { len: 2 }, None), "an unreadable terrain adjuster leaves the row's adjusters unrecorded");
    assert_eq!(walk.written, walk.required, "and takes back the values it had counted");
}

#[test]
fn a_definition_that_is_not_real_refuses_the_walk() {
    let mut memory = fixture();
    memory.0[CLONE + definition::IS_REAL] = 0;
    assert_eq!(capture(&memory).0.outcome, Outcome::Unavailable { reason: "sub-unit definition identity mismatch" });
}

#[test]
fn walk_selected_carry_and_confirm_match_full_walk_bit_for_bit() {
    let memory = fixture();
    let (full_walk, full) = capture(&memory);
    assert_eq!(full_walk.outcome, Outcome::Rows { len: 2 });
    let held_globals = HeldDesigns {
        rows: &full.rows[0..1],
        values: &full.values,
        requirements: &full.requirements,
        tokens: &full.tokens,
        grants: &full.grants,
        grant_stats: &full.grant_stats,
        module_needs: &full.module_needs,
    };
    let held_country = HeldDesigns {
        rows: &full.rows[1..2],
        values: &full.values,
        requirements: &full.requirements,
        tokens: &full.tokens,
        grants: &full.grants,
        grant_stats: &full.grant_stats,
        module_needs: &full.module_needs,
    };
    let mut carried = Captured::default();
    let mut visited_read = None;
    let carried_walk = walk_selected(
        &memory,
        0,
        0x1000,
        Buffers::growing(
            &mut carried.rows,
            &mut carried.values,
            &mut carried.requirements,
            &mut carried.tokens,
            &mut carried.grants,
            &mut carried.grant_stats,
            &mut carried.module_needs,
        ),
        Some(held_globals),
        |range| assert_eq!(range, 0..1),
        |_| DesignSelection::Carry(held_country),
        |visit| visited_read = Some(visit.read),
    );
    assert_eq!(carried_walk, full_walk);
    assert_eq!(visited_read, Some(false));
    assert_eq!(&carried.rows[..carried_walk.written.rows], &full.rows[..full_walk.written.rows]);
    assert_eq!(&carried.values[..carried_walk.written.values], &full.values[..full_walk.written.values]);
    assert_eq!(&carried.requirements[..carried_walk.written.requirements], &full.requirements[..full_walk.written.requirements]);
    assert_eq!(&carried.tokens[..carried_walk.written.tokens], &full.tokens[..full_walk.written.tokens]);
    assert_eq!(&carried.grants[..carried_walk.written.grants], &full.grants[..full_walk.written.grants]);
    assert_eq!(&carried.grant_stats[..carried_walk.written.grant_stats], &full.grant_stats[..full_walk.written.grant_stats]);
    assert_eq!(&carried.module_needs[..carried_walk.written.module_needs], &full.module_needs[..full_walk.written.module_needs]);
}
