use super::*;
use engine_native::cgame_state;
use engine_native_memory::msvc_string;
use std::collections::BTreeMap;

mod reference;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Fields,
    Wars,
    Totals,
    Popularity,
    Interception,
    Children,
    ChildHeads,
    Ideas,
    Leader,
    Ideology,
    Advisors,
    Statics,
    Dynamic,
    ScaledStatics,
    Matching,
    Emission,
}

thread_local! {
    static PHASE: std::cell::Cell<Phase> = const { std::cell::Cell::new(Phase::Fields) };
}

pub(super) fn set_phase(phase: Phase) {
    PHASE.with(|current| current.set(phase));
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CopyCall {
    phase: Phase,
    operands: Vec<(usize, usize, bool)>,
}

struct Copies<'a> {
    source: &'a World,
    calls: std::cell::RefCell<Vec<CopyCall>>,
    fault: std::cell::Cell<Option<usize>>,
    persistent: bool,
}

impl<'a> Copies<'a> {
    fn new(source: &'a World) -> Self {
        Self {
            source,
            calls: Default::default(),
            fault: Default::default(),
            persistent: false,
        }
    }

    fn operand(&self, address: usize, destination: &mut [u8]) -> bool {
        if destination.is_empty() {
            return true;
        }
        let failed = self
            .fault
            .get()
            .is_some_and(|at| at >= address && at - address < destination.len());
        if failed && !self.persistent {
            self.fault.set(None);
        }
        let copied = !failed && self.source.copy(address, destination);
        self.calls.borrow_mut().last_mut().unwrap().operands.push((
            address,
            destination.len(),
            copied,
        ));
        copied
    }

    fn begin(&self) {
        self.calls.borrow_mut().push(CopyCall {
            phase: PHASE.with(|phase| phase.get()),
            operands: Vec::new(),
        });
    }

}

impl Memory for Copies<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.begin();
        self.operand(address, destination)
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.begin();
        for (index, (address, destination)) in addresses
            .into_iter()
            .zip(destinations.iter_mut())
            .enumerate()
        {
            if !destination.is_empty()
                && (address == 0
                    || address.checked_add(destination.len()).is_none()
                    || !self.operand(address, destination))
            {
                return index;
            }
        }
        N
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        self.begin();
        let Some(count) = layout.count(sources, destination.len()) else {
            return 0;
        };
        let mut completed = 0;
        for row in 0..sources.len() {
            for field in layout.fields() {
                if field.len != 0 {
                    let Some(address) = sources
                        .pointer(row)
                        .filter(|&p| p != 0)
                        .and_then(|p| p.checked_add(field.source_offset))
                        .filter(|p| p.checked_add(field.len).is_some())
                    else {
                        return completed;
                    };
                    let start = row * layout.stride() + field.destination_offset;
                    if !self.operand(address, &mut destination[start..start + field.len]) {
                        return completed;
                    }
                }
                completed += 1;
            }
        }
        assert_eq!(completed, count);
        completed
    }
}

const BASE: usize = 0x1_4000_0000;
const GS: usize = 0x1000;
const COUNTRIES: usize = 0x2000;
const LINKS: usize = 0x2100;
const C1: usize = 0x10000;
const C2: usize = 0x20000;
const D1: usize = 0x30000;
const D2: usize = 0x30800;
const R1: usize = 0x31000;
const RELATIONS: usize = 0x31800;
const STATUS: usize = 0x32000;
const PARTY: usize = 0x32400;
const LEADER: usize = 0x32800;
const GROUP: usize = 0x33000;
const IDEAS: usize = 0x33800;
const IDEA_A: usize = 0x34000;
const IDEA_B: usize = 0x34400;
const CHARACTER_77: usize = 0x35000;
const CHARACTER_88: usize = 0x35100;
const CHARACTERS: usize = 0x36000;
const ADVISORS: usize = 0x36400;
const ADVISOR: usize = 0x36800;
const ENTRY: usize = 0x37000;
const DEFINITION: usize = 0x37400;
const VALUES: usize = 0x37800;
const VALUE_ROWS: usize = 0x37900;
const STATS: usize = 0x38000;
const RING_OBJECT: usize = 0x38100;
const RING_SLOTS: usize = 0x38200;
const RING_ROW: usize = 0x38300;
const RING_VALUES: usize = 0x38400;
const WORLD: usize = 0x39000;
const LANGUAGE_ROOT: usize = 0x39400;
const LANGUAGE: usize = 0x39500;
const DATABASE: usize = 0x3a000;
const AT_WAR: usize = 0x3a800;
const TABLE: usize = 0x40000;
const CHILDREN: usize = 0x50000;
const CHILD: usize = 0x51000;
const ENTRIES: usize = 0x60000;
const HEAP: usize = 0x70000;

type ChildSpec<'a> = (&'a [(u32, i64)], &'a [u8]);

#[derive(Default)]
struct World {
    bytes: BTreeMap<usize, u8>,
    entries: usize,
    heap: usize,
}

impl Memory for World {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        for (index, byte) in destination.iter_mut().enumerate() {
            let Some(value) = self.bytes.get(&(address + index)) else {
                return false;
            };
            *byte = *value;
        }
        true
    }
}

impl World {
    fn put(&mut self, address: usize, bytes: &[u8]) {
        self.bytes
            .extend(bytes.iter().enumerate().map(|(i, &b)| (address + i, b)));
    }
    fn u64(&mut self, address: usize, value: u64) {
        self.put(address, &value.to_le_bytes());
    }
    fn u32(&mut self, address: usize, value: u32) {
        self.put(address, &value.to_le_bytes());
    }
    fn i64(&mut self, address: usize, value: i64) {
        self.put(address, &value.to_le_bytes());
    }
    fn array(&mut self, address: usize, data: usize, count: u32) {
        self.u64(address, data as u64);
        self.u32(address + 8, count);
        self.u32(address + 12, count);
    }
    fn string(&mut self, address: usize, value: &[u8]) {
        let mut storage = [0_u8; 16];
        let capacity = if value.len() <= 15 {
            storage[..value.len()].copy_from_slice(value);
            15_u64
        } else {
            let heap = HEAP + self.heap;
            self.heap += value.len() + 1;
            storage[..8].copy_from_slice(&(heap as u64).to_le_bytes());
            self.put(heap, value);
            self.put(heap + value.len(), &[0]);
            value.len() as u64 | 31
        };
        self.put(address, &storage);
        self.u64(address + msvc_string::LENGTH, value.len() as u64);
        self.u64(address + msvc_string::CAPACITY, capacity);
    }
    fn modifier(&mut self, address: usize, entries: &[(u32, i64)], display: &[u8]) {
        let data = ENTRIES + self.entries;
        self.entries += 0x200.max(entries.len() * modifier_entry::STRIDE);
        for (index, (key, value)) in entries.iter().enumerate() {
            self.u32(data + index * 16, *key);
            self.u32(data + index * 16 + 4, 0);
            self.i64(data + index * 16 + 8, *value);
        }
        self.array(address + cmodifier::ACCUMULATOR, data, entries.len() as u32);
        self.string(address + cmodifier::DISPLAY_NAME, display);
    }
    fn vtable(&mut self, address: usize, rva: usize) {
        self.u64(address, (BASE + rva) as u64);
    }
    fn children(&mut self, children: &[ChildSpec<'_>]) {
        self.array(C1 + MODIFIER_CHILDREN, CHILDREN, children.len() as u32);
        for (index, (entries, display)) in children.iter().enumerate() {
            let child = CHILD + index * 0x100;
            self.u64(CHILDREN + index * 8, child as u64);
            self.vtable(child, cmodifier::VTABLE_RVA.0);
            self.modifier(child, entries, display);
        }
    }
}

const STABILITY_KEY: u32 = 5;
const WAR_SUPPORT_KEY: u32 = 7;
const COMMAND_KEY: u32 = 9;

fn keys() -> Keys {
    let mut keys = [None; TRACKED];
    keys[0] = Some(STABILITY_KEY);
    keys[5] = Some(WAR_SUPPORT_KEY);
    keys[8] = Some(COMMAND_KEY);
    Keys {
        keys,
        table: Array {
            data: TABLE,
            count: 16,
        },
    }
}

fn world() -> World {
    let mut w = World::default();
    w.array(GS + cgame_state::COUNTRIES, COUNTRIES, 3);
    w.array(GS + cgame_state::COUNTRY_LINKS, LINKS, 3);
    w.u64(COUNTRIES, 0);
    for (slot, country, diplomacy) in [(1, C1, D1), (2, C2, D2)] {
        w.u64(COUNTRIES + slot * 8, country as u64);
        w.u32(LINKS + slot * 4, slot as u32);
        w.vtable(country, ccountry::VTABLE_RVA.0);
        w.u32(country + ccountry::ID, slot as u32);
        w.u64(country + ccountry::DIPLOMACY_STATUS, diplomacy as u64);
        w.vtable(diplomacy, engine_native_parts::cdiplomacy_status_layout::VTABLE_RVA.0);
        w.u64(diplomacy + engine_native_parts::cdiplomacy_status_layout::COUNTRY, country as u64);
        w.array(diplomacy + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, 0, 0);
        w.u32(diplomacy + cdiplomacy_status::ENEMY_COUNTRY_COUNT, 0);
        w.put(country + PRIDE_OF_THE_FLEET_SUNK_ACTIVE, &[0]);
        w.i64(
            country + engine_native_memory::country_identity::MANPOWER + engine_native_parts::ccountry_manpower::MOBILIZATION,
            250_000,
        );
        w.u32(diplomacy + engine_native_parts::ccountry_manpower::HOST, 0);
    }
    w.u32(D2 + DIPLOMACY_HOSTING, 0);
    w.array(D1 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, RELATIONS, 1);
    w.u64(RELATIONS, R1 as u64);
    w.vtable(R1, cwar_relation::VTABLE_RVA.0);
    w.u32(R1 + crelation::TYPE_ID, engine_sites::FixedToken::WarRelation.id());
    w.u32(R1 + 0xc, 0);
    w.u32(R1 + crelation::FIRST_COUNTRY, 1);
    w.u32(R1 + crelation::SECOND_COUNTRY, 2);
    w.put(R1 + cwar_relation::FIRST_WAS_INSTIGATOR, &[1]);
    w.i64(C1 + ccountry::STABILITY, 50_000);
    w.i64(C1 + ccountry::WAR_SUPPORT, 40_000);
    for (index, value) in [-3277_i64, -1, -2, -3, -4].into_iter().enumerate() {
        w.i64(C1 + PROPAGANDA_STABILITY_PENALTY + index * 8, value);
    }
    w.i64(C1 + COASTAL_PROTECTION_STABILITY, 2_500);
    w.u64(C1 + AIR_STATISTICS, STATS as u64);
    w.u64(STATS + RING, RING_OBJECT as u64);
    w.put(RING_OBJECT, &[0; 0x29]);
    w.u64(RING_OBJECT + RING_DATA, RING_SLOTS as u64);
    w.u32(RING_OBJECT + RING_SIZE, 2);
    w.u32(RING_OBJECT + RING_SIZE + 4, 1);
    w.u64(RING_SLOTS, RING_ROW as u64);
    w.u64(RING_ROW, RING_VALUES as u64);
    w.i64(RING_VALUES + 8, 777);
    let data = ENTRIES + 0x8000;
    for (index, (key, value)) in [
        (STABILITY_KEY, 30_000_i64),
        (WAR_SUPPORT_KEY, 12_000),
        (COMMAND_KEY, 600),
    ]
    .into_iter()
    .enumerate()
    {
        w.u32(data + index * 16, key);
        w.u32(data + index * 16 + 4, 0);
        w.i64(data + index * 16 + 8, value);
    }
    w.array(C1 + engine_native_memory::country_identity::MODIFIER_ACCUMULATOR, data, 3);
    w.u64(C1 + ccountry::POLITICAL_STATUS, STATUS as u64);
    w.vtable(STATUS, engine_native_parts::cpolitical_status_layout::VTABLE_RVA.0);
    w.u64(STATUS + engine_native_parts::cpolitical_status_layout::RULING_PARTY, PARTY as u64);
    w.array(STATUS + cpolitical_status::IDEAS, IDEAS, 2);
    for (index, (idea, token, entries)) in [
        (IDEA_A, b"idea_a".as_slice(), [(STABILITY_KEY, 10_000_i64)]),
        (IDEA_B, b"idea_b".as_slice(), [(3, 1)]),
    ]
    .into_iter()
    .enumerate()
    {
        w.u64(IDEAS + index * 8, idea as u64);
        w.vtable(idea, cidea::VTABLE_RVA.0);
        w.string(idea + cidea::TOKEN, token);
        w.modifier(idea + IDEA_MODIFIER, &entries, b"built label");
    }
    w.vtable(PARTY, engine_native_parts::cpolitical_party_layout::VTABLE_RVA.0);
    w.i64(PARTY + cpolitical_party::POPULARITY, 4_500_000);
    w.u64(PARTY + engine_native_parts::cpolitical_party_layout::IDEOLOGY_GROUP, GROUP as u64);
    w.array(PARTY + engine_native_parts::cpolitical_party_layout::COUNTRY_LEADERS, LEADER - 0x100, 1);
    w.u64(LEADER - 0x100, LEADER as u64);
    w.vtable(LEADER, engine_native_parts::ccountry_leader_layout::VTABLE_RVA.0);
    w.u64(LEADER + engine_native_parts::ccountry_leader_layout::CHARACTER, CHARACTER_77 as u64);
    w.modifier(
        LEADER + LEADER_MODIFIER,
        &[(WAR_SUPPORT_KEY, 2_000)],
        b"Leader Name",
    );
    w.vtable(GROUP, cideology_group::VTABLE_RVA.0);
    w.string(GROUP + cideology_group::TOKEN, b"fascism");
    w.modifier(GROUP + IDEOLOGY_GROUP_MODIFIER, &[], b"Fascism");
    for (character, id) in [(CHARACTER_77, 77), (CHARACTER_88, 88)] {
        w.vtable(character, ccharacter::VTABLE_RVA.0);
        w.u32(character + ccharacter::TYPE, ccharacter::REFERENCE_TYPE);
        w.u32(character + ccharacter::ID, id);
    }
    w.u64(C1 + ccountry::CHARACTERS, CHARACTERS as u64);
    w.vtable(CHARACTERS, engine_native::ccountry::rosters::VTABLE_RVA.0);
    w.u64(CHARACTERS + engine_native::ccountry::rosters::OWNER, C1 as u64);
    w.array(
        CHARACTERS + ccountry_characters::APPOINTED_ADVISORS,
        ADVISORS,
        1,
    );
    w.u64(ADVISORS, ADVISOR as u64);
    w.put(ADVISOR, &[0; 0x20]);
    w.vtable(ADVISOR, cadvisor::VTABLE_RVA.0);
    w.u64(ADVISOR + cadvisor::CHARACTER, CHARACTER_88 as u64);
    w.string(ADVISOR + cadvisor::IDEA_TOKEN, b"adv_idea");
    w.modifier(
        ADVISOR + ADVISOR_MODIFIER,
        &[(WAR_SUPPORT_KEY, 10_000)],
        b"Advisor",
    );
    let container = C1 + ccountry::DYNAMIC_MODIFIERS;
    w.array(container + cdynamic_modifier_container::ENTRIES, ENTRY, 1);
    w.put(ENTRY, &[0; dynamic_modifier_entry::STRIDE]);
    w.vtable(ENTRY, dynamic_modifier_entry::VTABLE_RVA.0);
    w.u32(ENTRY + dynamic_modifier_entry::SCOPE_COUNTRY, 1);
    w.u32(ENTRY + dynamic_modifier_entry::DAYS_REMAINING, u32::MAX);
    w.u64(
        ENTRY + dynamic_modifier_entry::DEFINITION,
        DEFINITION as u64,
    );
    w.put(ENTRY + dynamic_modifier_entry::ENABLED, &[1]);
    w.array(ENTRY + dynamic_modifier_entry::VALUES, VALUES, 1);
    w.i64(VALUES, 0);
    w.vtable(DEFINITION, cdynamic_modifier::VTABLE_RVA.0);
    w.string(DEFINITION + cdynamic_modifier::ID, b"dyn_mod");
    w.modifier(DEFINITION + DYNAMIC_CONSTANT, &[(COMMAND_KEY, 100)], b"Dyn");
    w.u32(DEFINITION + cdynamic_modifier::VALUE_COUNT, 1);
    w.u64(DEFINITION + DYNAMIC_VALUE_ROWS, VALUE_ROWS as u64);
    w.u32(VALUE_ROWS, STABILITY_KEY);
    w.u64(BASE + STATIC_DATABASE_RVA.0, DATABASE as u64);
    for slot in STATIC_SLOTS {
        w.u64(DATABASE + slot.offset, 0);
    }
    w.u64(DATABASE + 0x398, AT_WAR as u64);
    w.vtable(AT_WAR, cstatic_modifier::VTABLE_RVA.0);
    w.modifier(AT_WAR, &[(STABILITY_KEY, 5_000)], b"At war");
    w.string(AT_WAR + STATIC_NAME, b"country_is_at_war");
    for (index, rva) in DEFINE_RVAS.into_iter().enumerate() {
        w.i64(BASE + rva.0, 1_000 + index as i64);
    }
    w.u64(GS + cgame_state::WORLD_THREAT, WORLD as u64);
    w.put(WORLD, &[0; 0x40]);
    w.vtable(WORLD, cworld_threat::VTABLE_RVA.0);
    w.i64(WORLD + cworld_threat::TOTAL, 12_345);
    w.u64(
        BASE + localization_root_layout::SINGLETON_RVA.0,
        LANGUAGE_ROOT as u64,
    );
    w.u64(LANGUAGE_ROOT, LANGUAGE as u64);
    w.string(LANGUAGE, b"l_english");
    w.u64(BASE + modifier_definition::TABLE_RVA.0, TABLE as u64);
    for key in [STABILITY_KEY, WAR_SUPPORT_KEY, COMMAND_KEY] {
        let row = TABLE + key as usize * modifier_definition::STRIDE;
        w.u32(row + modifier_definition::FEATURE_SELECTOR, 0);
        w.u32(row + modifier_definition::FLAGS, 3);
    }
    w.children(&[
        (&[(STABILITY_KEY, 10_000)], b"Politics: Idea A"),
        (&[(WAR_SUPPORT_KEY, 2_000)], b"Leader Name"),
        (
            &[(STABILITY_KEY, 15_000), (COMMAND_KEY, 500)],
            b"Decision: X",
        ),
        (&[(WAR_SUPPORT_KEY, 10_000)], b"Advisor"),
        (&[(STABILITY_KEY, 5_000)], b"At war"),
        (&[(COMMAND_KEY, 100)], b"Dyn"),
    ]);
    w
}

struct Walked {
    result: Result<CountryWalk, &'static str>,
    input: InputRow,
    lines: Vec<LineRow>,
    bytes: Vec<u8>,
}

fn walk(w: &World, capacity: usize) -> Walked {
    let countries = ccountry::Reader::new(w, BASE, GS).unwrap();
    let country = countries.at(1).unwrap().unwrap();
    let context = Context::read(w, BASE, GS, keys()).unwrap();
    let mut scratch = Scratch::new();
    let mut input = InputRow::default();
    let mut lines = vec![LineRow::default(); capacity];
    let mut bytes = vec![0; 256];
    let result = walk_country(
        w,
        BASE,
        &countries,
        country,
        &context,
        &mut scratch,
        &mut input,
        &mut lines,
        &mut bytes,
        0,
        0,
    );
    Walked {
        result,
        input,
        lines,
        bytes,
    }
}

fn text(walked: &Walked, span: Span) -> &[u8] {
    &walked.bytes[span.start..span.start + span.len]
}

#[test]
fn context_reads_defines_tension_language_and_statics() {
    let w = world();
    let context = Context::read(&w, BASE, GS, keys()).unwrap();
    assert_eq!(context.defines[0], 1_000);
    assert_eq!(context.defines[DEFINES - 1], 1_011);
    assert_eq!(context.world_tension_raw, 12_345);
    assert_eq!(context.language.as_slice(), b"l_english");
    let mut w = world();
    w.u64(BASE + localization_root_layout::SINGLETON_RVA.0, 0);
    assert_eq!(
        Context::read(&w, BASE, GS, keys()).unwrap().language.len(),
        0
    );
    let mut w = world();
    w.vtable(AT_WAR, cmodifier::VTABLE_RVA.0);
    assert!(Context::read(&w, BASE, GS, keys()).is_err());
}

#[test]
fn inputs_copy_every_operand_exactly() {
    let walked = walk(&world(), 16);
    walked.result.unwrap();
    let input = walked.input;
    assert_eq!(
        (input.country, input.stability_raw, input.war_support_raw),
        (1, 50_000, 40_000)
    );
    assert!(input.at_war && input.offensive_war && !input.defensive_war);
    assert_eq!(input.ruling_party_popularity_raw, 4_500_000);
    assert_eq!(
        [
            input.propaganda_stability_q15,
            input.bombing_q15,
            input.heroes_q15,
            input.convoys_q15,
            input.propaganda_war_support_q15
        ],
        [-3277, -1, -2, -3, -4]
    );
    assert_eq!(input.coastal_protection_stability_raw, 2_500);
    assert_eq!(input.interception_sum_raw, 777);
    assert_eq!(input.children, 6);
    let mut totals = [None; TOTALS];
    totals[0] = Some(30_000);
    totals[5] = Some(12_000);
    assert_eq!(input.totals, totals);
}

#[test]
fn children_pair_with_their_sources_and_the_rest_keep_their_text() {
    let walked = walk(&world(), 16);
    let CountryWalk { lines, .. } = walked.result.unwrap();
    assert_eq!(lines, Outcome::Rows { len: 7 });
    let rows: Vec<_> = walked.lines[..7]
        .iter()
        .map(|row| {
            (
                row.line,
                row.key,
                row.kind,
                text(&walked, row.identity).to_vec(),
                row.identity_id,
                row.value,
                text(&walked, row.text).to_vec(),
            )
        })
        .collect();
    let v = |bytes: &[u8]| bytes.to_vec();
    assert_eq!(
        rows,
        [
            (
                0,
                STABILITY_KEY,
                Kind::Idea,
                v(b"idea_a"),
                0,
                10_000,
                v(b"")
            ),
            (
                1,
                WAR_SUPPORT_KEY,
                Kind::CountryLeader,
                v(b""),
                77,
                2_000,
                v(b"")
            ),
            (
                2,
                STABILITY_KEY,
                Kind::Unpaired,
                v(b""),
                0,
                15_000,
                v(b"Decision: X")
            ),
            (
                2,
                COMMAND_KEY,
                Kind::Unpaired,
                v(b""),
                0,
                500,
                v(b"Decision: X")
            ),
            (
                3,
                WAR_SUPPORT_KEY,
                Kind::Advisor,
                v(b"adv_idea"),
                88,
                10_000,
                v(b"")
            ),
            (
                4,
                STABILITY_KEY,
                Kind::Static,
                v(b"country_is_at_war"),
                0,
                5_000,
                v(b"")
            ),
            (
                5,
                COMMAND_KEY,
                Kind::DynamicModifier,
                v(b"dyn_mod"),
                1,
                100,
                v(b"")
            ),
        ]
    );
    for (key, total) in [
        (STABILITY_KEY, 30_000),
        (WAR_SUPPORT_KEY, 12_000),
        (COMMAND_KEY, 600),
    ] {
        let sum: i64 = walked.lines[..7]
            .iter()
            .filter(|row| row.key == key)
            .map(|row| row.value)
            .sum();
        assert_eq!(sum, total, "key {key}");
    }

    let mut w = world();
    const INACTIVE_PEACE: usize = 0x3b000;
    const INACTIVE_ATTACHE: usize = 0x3b400;
    const UNWITNESSED_CG: usize = 0x3b800;
    const UNWITNESSED_SCALED: usize = 0x3bc00;
    for (slot_offset, address, name, entries, display) in [
        (
            0x390,
            INACTIVE_PEACE,
            b"country_is_at_peace".as_slice(),
            [(STABILITY_KEY, 15_000), (COMMAND_KEY, 500)].as_slice(),
            b"Decision: X".as_slice(),
        ),
        (
            0x90,
            INACTIVE_ATTACHE,
            b"attache_sent".as_slice(),
            [(STABILITY_KEY, 4_000)].as_slice(),
            b"Mod line A".as_slice(),
        ),
        (
            0x60,
            UNWITNESSED_CG,
            b"lacking_consumer_goods".as_slice(),
            [(STABILITY_KEY, 3_000)].as_slice(),
            b"Mod line B".as_slice(),
        ),
        (
            0x78,
            UNWITNESSED_SCALED,
            b"war_support_good".as_slice(),
            [(STABILITY_KEY, 1)].as_slice(),
            b"Mod line C".as_slice(),
        ),
    ] {
        w.u64(DATABASE + slot_offset, address as u64);
        w.vtable(address, cstatic_modifier::VTABLE_RVA.0);
        w.modifier(address, entries, display);
        w.string(address + STATIC_NAME, name);
    }
    w.children(&[
        (&[(STABILITY_KEY, 10_000)], b"Politics: Idea A"),
        (&[(WAR_SUPPORT_KEY, 2_000)], b"Leader Name"),
        (&[(WAR_SUPPORT_KEY, 10_000)], b"Advisor"),
        (&[(STABILITY_KEY, 4_000)], b"Mod line A"),
        (&[(STABILITY_KEY, 3_000)], b"Mod line B"),
        (
            &[(STABILITY_KEY, 15_000), (COMMAND_KEY, 500)],
            b"Decision: X",
        ),
        (&[(STABILITY_KEY, 5_000)], b"At war"),
        (&[(COMMAND_KEY, 100)], b"Dyn"),
        (&[(STABILITY_KEY, 9_000)], b"Mod line C"),
    ]);
    let walked = walk(&w, 16);
    let CountryWalk { lines, .. } = walked.result.unwrap();
    assert_eq!(lines, Outcome::Rows { len: 10 });
    let observed: Vec<_> = walked.lines[..10]
        .iter()
        .map(|row| {
            (
                row.line,
                row.key,
                row.kind,
                text(&walked, row.identity).to_vec(),
                row.value,
                text(&walked, row.text).to_vec(),
            )
        })
        .collect();
    assert_eq!(
        observed,
        [
            (0, STABILITY_KEY, Kind::Idea, v(b"idea_a"), 10_000, v(b"")),
            (1, WAR_SUPPORT_KEY, Kind::CountryLeader, v(b""), 2_000, v(b"")),
            (2, WAR_SUPPORT_KEY, Kind::Advisor, v(b"adv_idea"), 10_000, v(b"")),
            (3, STABILITY_KEY, Kind::Unpaired, v(b""), 4_000, v(b"Mod line A")),
            (4, STABILITY_KEY, Kind::Unpaired, v(b""), 3_000, v(b"Mod line B")),
            (5, STABILITY_KEY, Kind::Unpaired, v(b""), 15_000, v(b"Decision: X")),
            (5, COMMAND_KEY, Kind::Unpaired, v(b""), 500, v(b"Decision: X")),
            (6, STABILITY_KEY, Kind::Static, v(b"country_is_at_war"), 5_000, v(b"")),
            (7, COMMAND_KEY, Kind::DynamicModifier, v(b"dyn_mod"), 100, v(b"")),
            (8, STABILITY_KEY, Kind::Unpaired, v(b""), 9_000, v(b"Mod line C")),
        ]
    );
}

#[test]
fn witnessed_conditional_statics_attribute_only_when_their_native_predicate_holds() {
    let mut w = world();
    const PEACE: usize = 0x3b000;
    const ATTACHE: usize = 0x3b400;
    const SUNK: usize = 0x3b800;
    const WAR_SCALED: usize = 0x3bc00;
    const ATTACHE_REL: usize = 0x31400;
    for (slot_offset, address, name, entries, display) in [
        (
            0x390,
            PEACE,
            b"country_is_at_peace".as_slice(),
            [(STABILITY_KEY, 2_000)].as_slice(),
            b"At peace".as_slice(),
        ),
        (
            0x90,
            ATTACHE,
            b"attache_sent".as_slice(),
            [(WAR_SUPPORT_KEY, 4_000)].as_slice(),
            b"Attache".as_slice(),
        ),
        (
            0xc0,
            SUNK,
            b"pride_of_the_fleet_sunk_temporary".as_slice(),
            [(WAR_SUPPORT_KEY, -3_000)].as_slice(),
            b"Pride sunk".as_slice(),
        ),
        (
            0x88,
            WAR_SCALED,
            b"war_support_during_war".as_slice(),
            [(STABILITY_KEY, -1)].as_slice(),
            b"War support".as_slice(),
        ),
    ] {
        w.u64(DATABASE + slot_offset, address as u64);
        w.vtable(address, cstatic_modifier::VTABLE_RVA.0);
        w.modifier(address, entries, display);
        w.string(address + STATIC_NAME, name);
    }
    w.array(D1 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, 0, 0);
    w.children(&[
        (&[(WAR_SUPPORT_KEY, 4_000)], b"Attache"),
        (&[(STABILITY_KEY, 2_000)], b"At peace"),
        (&[(STABILITY_KEY, 5_000)], b"At war"),
        (&[(WAR_SUPPORT_KEY, -3_000)], b"Pride sunk"),
        (&[(STABILITY_KEY, -700)], b"War support"),
    ]);
    let walked = walk(&w, 16);
    assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 5 });
    assert_eq!(walked.lines[0].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[0].text), b"Attache");
    assert_eq!(walked.lines[1].kind, Kind::Static);
    assert_eq!(text(&walked, walked.lines[1].identity), b"country_is_at_peace");
    assert_eq!(walked.lines[2].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[2].text), b"At war");
    assert_eq!(walked.lines[3].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[3].text), b"Pride sunk");
    assert_eq!(walked.lines[4].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[4].text), b"War support");

    w.u32(D1 + cdiplomacy_status::ENEMY_COUNTRY_COUNT, 1);
    w.put(C1 + PRIDE_OF_THE_FLEET_SUNK_ACTIVE, &[1]);
    w.array(D1 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, RELATIONS, 1);
    w.u64(RELATIONS, ATTACHE_REL as u64);
    w.vtable(ATTACHE_REL, cattache_relation::VTABLE_RVA.0);
    w.u32(ATTACHE_REL + crelation::TYPE_ID, engine_sites::FixedToken::AttacheRelation.id());
    w.u32(ATTACHE_REL + 0xc, 0);
    w.u32(ATTACHE_REL + crelation::FIRST_COUNTRY, 2);
    w.u32(ATTACHE_REL + crelation::SECOND_COUNTRY, 1);
    let walked = walk(&w, 16);
    assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 5 });
    assert_eq!(walked.lines[0].kind, Kind::Unpaired);
    assert_eq!(walked.lines[1].kind, Kind::Unpaired);
    assert_eq!(walked.lines[2].kind, Kind::Static);
    assert_eq!(text(&walked, walked.lines[2].identity), b"country_is_at_war");
    assert_eq!(walked.lines[3].kind, Kind::Static);
    assert_eq!(
        text(&walked, walked.lines[3].identity),
        b"pride_of_the_fleet_sunk_temporary"
    );
    assert_eq!(walked.lines[4].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[4].text), b"War support");
    assert_eq!(walked.lines[4].value, -700);

    w.u32(ATTACHE_REL + crelation::FIRST_COUNTRY, 1);
    w.u32(ATTACHE_REL + crelation::SECOND_COUNTRY, 2);
    let walked = walk(&w, 16);
    assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 5 });
    assert_eq!(walked.lines[0].kind, Kind::Static);
    assert_eq!(text(&walked, walked.lines[0].identity), b"attache_sent");
    assert_eq!(walked.lines[4].kind, Kind::Unpaired);
}

#[test]
fn failed_witness_reads_preserve_stability_and_leave_only_that_static_unpaired() {
    const PEACE: usize = 0x3b000;
    const ATTACHE: usize = 0x3b400;
    const SUNK: usize = 0x3b800;
    const ATTACHE_REL: usize = 0x31400;
    let fixture = || {
        let mut w = world();
        for (slot_offset, address, name, entries, display) in [
            (
                0x390,
                PEACE,
                b"country_is_at_peace".as_slice(),
                [(STABILITY_KEY, 2_000)].as_slice(),
                b"At peace".as_slice(),
            ),
            (
                0x90,
                ATTACHE,
                b"attache_sent".as_slice(),
                [(WAR_SUPPORT_KEY, 4_000)].as_slice(),
                b"Attache".as_slice(),
            ),
            (
                0xc0,
                SUNK,
                b"pride_of_the_fleet_sunk_temporary".as_slice(),
                [(WAR_SUPPORT_KEY, -3_000)].as_slice(),
                b"Pride sunk".as_slice(),
            ),
        ] {
            w.u64(DATABASE + slot_offset, address as u64);
            w.vtable(address, cstatic_modifier::VTABLE_RVA.0);
            w.modifier(address, entries, display);
            w.string(address + STATIC_NAME, name);
        }
        w.children(&[
            (&[(WAR_SUPPORT_KEY, 4_000)], b"Attache"),
            (&[(STABILITY_KEY, 2_000)], b"At peace"),
            (&[(STABILITY_KEY, 5_000)], b"At war"),
            (&[(WAR_SUPPORT_KEY, -3_000)], b"Pride sunk"),
        ]);
        w
    };

    let mut pride_fault = fixture();
    pride_fault
        .bytes
        .remove(&(C1 + PRIDE_OF_THE_FLEET_SUNK_ACTIVE));
    let walked = walk(&pride_fault, 16);
    assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 4 });
    assert_eq!(walked.input.stability_raw, 50_000);
    assert_eq!(walked.lines[2].kind, Kind::Static);
    assert_eq!(text(&walked, walked.lines[2].identity), b"country_is_at_war");
    assert_eq!(walked.lines[3].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[3].text), b"Pride sunk");

    let mut enemy_fault = fixture();
    enemy_fault.array(D1 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, 0, 0);
    enemy_fault.put(C1 + PRIDE_OF_THE_FLEET_SUNK_ACTIVE, &[1]);
    enemy_fault
        .bytes
        .remove(&(D1 + cdiplomacy_status::ENEMY_COUNTRY_COUNT));
    let walked = walk(&enemy_fault, 16);
    assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 4 });
    assert_eq!(walked.input.stability_raw, 50_000);
    assert_eq!(walked.lines[1].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[1].text), b"At peace");
    assert_eq!(walked.lines[2].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[2].text), b"At war");
    assert_eq!(walked.lines[3].kind, Kind::Static);
    assert_eq!(
        text(&walked, walked.lines[3].identity),
        b"pride_of_the_fleet_sunk_temporary"
    );

    for bad_link in [false, true] {
        let mut attache_fault = fixture();
        attache_fault.u32(D1 + cdiplomacy_status::ENEMY_COUNTRY_COUNT, 1);
        attache_fault.array(D1 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, RELATIONS, 1);
        attache_fault.u64(RELATIONS, ATTACHE_REL as u64);
        attache_fault.vtable(
            ATTACHE_REL,
            if bad_link {
                cattache_relation::VTABLE_RVA.0
            } else {
                cwar_relation::VTABLE_RVA.0
            },
        );
        attache_fault.u32(ATTACHE_REL + crelation::TYPE_ID, engine_sites::FixedToken::AttacheRelation.id());
        attache_fault.u32(ATTACHE_REL + 0xc, 0);
        attache_fault.u32(
            ATTACHE_REL + crelation::FIRST_COUNTRY,
            if bad_link { 99 } else { 1 },
        );
        attache_fault.u32(ATTACHE_REL + crelation::SECOND_COUNTRY, 2);
        let walked = walk(&attache_fault, 16);
        assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 4 });
        assert_eq!(walked.input.stability_raw, 50_000);
        assert_eq!(walked.lines[0].kind, Kind::Unpaired);
        assert_eq!(text(&walked, walked.lines[0].text), b"Attache");
        assert_eq!(walked.lines[2].kind, Kind::Static);
        assert_eq!(text(&walked, walked.lines[2].identity), b"country_is_at_war");
    }

    let mut endpoint_fault = fixture();
    endpoint_fault.u32(D1 + cdiplomacy_status::ENEMY_COUNTRY_COUNT, 1);
    endpoint_fault.array(D1 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, RELATIONS, 1);
    endpoint_fault.u64(RELATIONS, ATTACHE_REL as u64);
    endpoint_fault.vtable(ATTACHE_REL, cattache_relation::VTABLE_RVA.0);
    endpoint_fault.u32(ATTACHE_REL + crelation::TYPE_ID, engine_sites::FixedToken::AttacheRelation.id());
    let walked = walk(&endpoint_fault, 16);
    assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 4 });
    assert_eq!(walked.input.stability_raw, 50_000);
    assert_eq!(walked.lines[0].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[0].text), b"Attache");
    assert_eq!(walked.lines[2].kind, Kind::Static);
    assert_eq!(text(&walked, walked.lines[2].identity), b"country_is_at_war");
    assert_same_walk(
        &observed_walk(&Copies::new(&endpoint_fault), true, &mut Memo::default(), 16, None),
        &observed_walk(&Copies::new(&endpoint_fault), false, &mut Memo::default(), 16, None),
    );

    let mut withheld_site = fixture();
    withheld_site.u32(D1 + cdiplomacy_status::ENEMY_COUNTRY_COUNT, 1);
    withheld_site.array(D1 + engine_native_parts::cdiplomacy_status_layout::OWNED_RELATIONS, RELATIONS, 1);
    withheld_site.u64(RELATIONS, ATTACHE_REL as u64);
    withheld_site.vtable(ATTACHE_REL, cattache_relation::VTABLE_RVA.0);
    withheld_site.u32(ATTACHE_REL + crelation::TYPE_ID, engine_sites::FixedToken::AttacheRelation.id());
    withheld_site.u32(ATTACHE_REL + crelation::FIRST_COUNTRY, 1);
    withheld_site.u32(ATTACHE_REL + crelation::SECOND_COUNTRY, 2);
    let _ = engine_sites::take_taint();
    let (old, new, taint) = engine_sites::with_synthetic_withheld(
        cattache_relation::VTABLE_RVA,
        || {
            let old = observed_walk(&Copies::new(&withheld_site), true, &mut Memo::default(), 16, None);
            let new = observed_walk(&Copies::new(&withheld_site), false, &mut Memo::default(), 16, None);
            (old, new, engine_sites::take_taint())
        },
    );
    assert_eq!(taint, None);
    assert_same_walk(&old, &new);
    assert_eq!(new.result.unwrap().lines, Outcome::Rows { len: 4 });
    assert_eq!(new.lines[0].kind, Kind::Unpaired);
    assert_eq!(text(&new, new.lines[0].text), b"Attache");
    assert_eq!(new.lines[2].kind, Kind::Static);
    assert_eq!(text(&new, new.lines[2].identity), b"country_is_at_war");
}

#[test]
fn equal_sources_that_could_each_be_the_child_leave_it_unpaired() {
    let mut w = world();
    let data = ENTRIES + 0x9000;
    w.u32(data, STABILITY_KEY);
    w.u32(data + 4, 0);
    w.i64(data + 8, 10_000);
    w.array(IDEA_B + IDEA_MODIFIER + cmodifier::ACCUMULATOR, data, 1);
    let walked = walk(&w, 16);
    walked.result.unwrap();
    assert_eq!(walked.lines[0].line, 0);
    assert_eq!(walked.lines[0].kind, Kind::Unpaired);
    assert_eq!(text(&walked, walked.lines[0].text), b"Politics: Idea A");
    assert_eq!(walked.lines[1].kind, Kind::CountryLeader);
}

#[test]
fn every_short_read_fails_the_country() {
    for address in [
        CHILDREN + 8,
        CHILD + 0x100 + cmodifier::DISPLAY_NAME,
        R1 + cwar_relation::FIRST_WAS_INSTIGATOR,
        RING_VALUES + 8,
        PARTY + cpolitical_party::POPULARITY,
        VALUES,
        ADVISOR + cadvisor::IDEA_TOKEN,
    ] {
        let mut w = world();
        w.bytes.remove(&address);
        assert!(walk(&w, 16).result.is_err(), "{address:#x}");
    }
    let mut w = world();
    w.children(&[(&[(7, 1), (5, 1)], b"x")]);
    w.array(C1 + MODIFIER_CHILDREN, CHILDREN, 1);
    assert!(walk(&w, 16).result.is_err());
}

#[test]
fn a_dynamic_modifiers_evaluated_values_pair_as_their_own_line() {
    let mut w = world();
    w.i64(VALUES, 250);
    w.children(&[
        (&[(STABILITY_KEY, 10_000)], b"Politics: Idea A"),
        (&[(WAR_SUPPORT_KEY, 2_000)], b"Leader Name"),
        (
            &[(STABILITY_KEY, 15_000), (COMMAND_KEY, 500)],
            b"Decision: X",
        ),
        (&[(WAR_SUPPORT_KEY, 10_000)], b"Advisor"),
        (&[(STABILITY_KEY, 5_000)], b"At war"),
        (&[(COMMAND_KEY, 100)], b"Dyn"),
        (&[(STABILITY_KEY, 250)], b"Dyn"),
    ]);
    let walked = walk(&w, 16);
    assert_eq!(walked.result.unwrap().lines, Outcome::Rows { len: 8 });
    let last = walked.lines[7];
    assert_eq!(
        (last.line, last.kind, last.identity_id, last.value),
        (6, Kind::DynamicModifierValues, 1, 250)
    );
    assert_eq!(text(&walked, last.identity), b"dyn_mod");
    w.children(&[
        (&[(STABILITY_KEY, 10_000)], b"Politics: Idea A"),
        (&[(WAR_SUPPORT_KEY, 2_000)], b"Leader Name"),
        (
            &[(STABILITY_KEY, 15_000), (COMMAND_KEY, 500)],
            b"Decision: X",
        ),
        (&[(WAR_SUPPORT_KEY, 10_000)], b"Advisor"),
        (&[(STABILITY_KEY, 250)], b"A Landmark"),
        (&[(STABILITY_KEY, 5_000)], b"At war"),
        (&[(COMMAND_KEY, 100)], b"Dyn"),
        (&[(STABILITY_KEY, 250)], b"Dyn"),
    ]);
    let walked = walk(&w, 16);
    walked.result.unwrap();
    let kinds: Vec<_> = walked.lines[..9]
        .iter()
        .map(|row| (row.line, row.kind))
        .collect();
    assert_eq!(kinds[5], (4, Kind::Unpaired));
    assert_eq!(kinds[6], (5, Kind::Static));
    assert_eq!(kinds[8], (7, Kind::DynamicModifierValues));
    w.bytes.remove(&VALUE_ROWS);
    assert!(walk(&w, 16).result.is_err());
}

#[test]
fn defensive_wars_and_hosted_counterparts_follow_the_engine_predicates() {
    let mut w = world();
    w.put(R1 + cwar_relation::FIRST_WAS_INSTIGATOR, &[0]);
    w.u32(D2 + DIPLOMACY_HOSTING, 1);
    let walked = walk(&w, 16);
    walked.result.unwrap();
    assert!(!walked.input.at_war && !walked.input.offensive_war && walked.input.defensive_war);
}

#[test]
fn native_interception_ring_has_no_collector_population_cap() {
    let mut w = world();
    const SLOTS: usize = 0x6000_0000;
    const COUNT: u32 = 5_000;
    w.u64(RING_OBJECT + RING_DATA, SLOTS as u64);
    w.u32(RING_OBJECT + RING_SIZE, COUNT);
    w.u32(RING_OBJECT + RING_SIZE + 4, COUNT);
    for slot in 0..COUNT as usize {
        w.u64(SLOTS + slot * 8, RING_ROW as u64);
    }
    assert_eq!(interception(&w, C1), Ok(i64::from(COUNT) * 777));
}

#[test]
fn active_language_preserves_the_native_string_without_a_size_cap() {
    let mut w = world();
    let language = vec![b'L'; 4_097];
    w.string(LANGUAGE, &language);
    assert_eq!(
        Context::read(&w, BASE, GS, keys()).unwrap().language,
        language
    );
}

fn observed_walk(
    copies: &Copies<'_>,
    old: bool,
    memo: &mut Memo,
    capacity: usize,
    fault: Option<usize>,
) -> Walked {
    observed_walk_bytes(copies, old, memo, capacity, 256, fault)
}

fn observed_walk_bytes(
    copies: &Copies<'_>,
    old: bool,
    memo: &mut Memo,
    capacity: usize,
    byte_capacity: usize,
    fault: Option<usize>,
) -> Walked {
    let countries = ccountry::Reader::new(copies, BASE, GS).unwrap();
    let country = countries.at(1).unwrap().unwrap();
    let context = Context::read(copies, BASE, GS, keys()).unwrap();
    copies.calls.borrow_mut().clear();
    copies.fault.set(fault);
    let mut scratch = Scratch::vacant();
    let mut input = InputRow::default();
    let mut lines = vec![LineRow::default(); capacity];
    let mut bytes = vec![0; byte_capacity];
    let result = if old {
        reference::walk_country(
            copies,
            BASE,
            &countries,
            country,
            &context,
            &mut scratch,
            &mut input,
            &mut lines,
            &mut bytes,
        )
    } else {
        walk_country_buffers(
            memo,
            copies,
            BASE,
            &countries,
            country,
            &context,
            &mut scratch,
            &mut input,
            Buffer::Growing(&mut lines),
            Buffer::Growing(&mut bytes),
            0,
            0,
            None,
            None,
        )
        .map(|carry| carry.walk)
    };
    copies.fault.set(None);
    Walked {
        result,
        input,
        lines,
        bytes,
    }
}

fn assert_same_walk(old: &Walked, new: &Walked) {
    assert_eq!(new.result, old.result);
    assert_eq!(new.input, old.input);
    assert_eq!(new.lines, old.lines);
    assert_eq!(new.bytes, old.bytes);
}

fn scaled_world() -> World {
    let mut w = world();
    const SUNK: usize = 0x6100_0000;
    w.put(C1 + PRIDE_OF_THE_FLEET_SUNK_ACTIVE, &[1]);
    w.u64(DATABASE + 0xc0, SUNK as u64);
    w.vtable(SUNK, cstatic_modifier::VTABLE_RVA.0);
    w.modifier(SUNK, &[(STABILITY_KEY, 7)], b"Pride sunk");
    w.string(SUNK + STATIC_NAME, b"pride_sunk");
    w.i64(VALUES, 250);
    w.children(&[
        (&[(STABILITY_KEY, 10_000)], b"Politics: Idea A"),
        (&[(WAR_SUPPORT_KEY, 2_000)], b"Leader Name"),
        (
            &[(STABILITY_KEY, 15_000), (COMMAND_KEY, 500)],
            b"Decision: X",
        ),
        (&[(WAR_SUPPORT_KEY, 10_000)], b"Advisor"),
        (&[(STABILITY_KEY, 5_000)], b"At war"),
        (&[(STABILITY_KEY, 7)], b"Pride sunk"),
        (&[(COMMAND_KEY, 100)], b"Dyn"),
        (&[(STABILITY_KEY, 250)], b"Dyn"),
    ]);
    w
}




#[test]
fn manpower_refusals_preserve_stability_and_the_other_scalar() {
    let w = world();
    for (address, expected) in [
        (
            C1 + engine_native_memory::country_identity::MANPOWER + engine_native_parts::ccountry_manpower::MOBILIZATION,
            engine_native_parts::ccountry_manpower::Row {
                host: Some(0),
                ..Default::default()
            },
        ),
        (
            D1 + engine_native_parts::ccountry_manpower::HOST,
            engine_native_parts::ccountry_manpower::Row {
                ratio: Some(250_000),
                ..Default::default()
            },
        ),
    ] {
        let serial = Copies {
            persistent: true,
            ..Copies::new(&w)
        };
        let batched = Copies {
            persistent: true,
            ..Copies::new(&w)
        };
        let old = observed_walk(&serial, true, &mut Memo::default(), 16, Some(address));
        let new = observed_walk(&batched, false, &mut Memo::default(), 16, Some(address));
        assert_same_walk(&old, &new);
        assert!(new.result.is_ok());
        assert_eq!(new.input.manpower, expected);
        assert_eq!(new.input.stability_raw, 50_000);
    }
}

#[test]
fn stability_shared_static_observations_expire_with_each_hour() {
    let mut w = scaled_world();
    let mut memo = Memo::default();
    let first = Copies::new(&w);
    let first_walk = observed_walk(&first, false, &mut memo, 16, None);
    assert!(first_walk.result.is_ok());
    let next = Copies::new(&w);
    let next_walk = observed_walk(&next, false, &mut memo, 16, None);
    assert_same_walk(&first_walk, &next_walk);
    assert!(next.calls.borrow().len() < first.calls.borrow().len());
    w.string(AT_WAR + STATIC_NAME, b"changed_static_name");
    memo.clear();
    let next_hour = Copies::new(&w);
    let captured = observed_walk(&next_hour, false, &mut memo, 16, None);
    assert_same_walk(
        &observed_walk(&Copies::new(&w), true, &mut Memo::default(), 16, None),
        &captured,
    );
    assert_eq!(
        text(&captured, captured.lines[5].identity),
        b"changed_static_name"
    );
}


#[test]
fn stability_copy_memo_preserves_the_changed_children_consistency_reread() {
    struct ChangedChildren<'a> {
        source: &'a World,
        reads: std::cell::Cell<usize>,
    }
    impl Memory for ChangedChildren<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            if !self.source.copy(address, destination) {
                return false;
            }
            if address == C1 + MODIFIER_CHILDREN && destination.len() == 16 {
                self.reads.set(self.reads.get() + 1);
                if self.reads.get() == 2 {
                    destination[12..16].copy_from_slice(&5_u32.to_le_bytes());
                }
            }
            true
        }
    }
    let w = world();
    for old in [false, true] {
        let memory = ChangedChildren {
            source: &w,
            reads: Default::default(),
        };
        let countries = ccountry::Reader::new(&memory, BASE, GS).unwrap();
        let country = countries.at(1).unwrap().unwrap();
        let context = Context::read(&memory, BASE, GS, keys()).unwrap();
        let mut scratch = Scratch::vacant();
        let result = if old {
            reference::walk_country(
                &memory,
                BASE,
                &countries,
                country,
                &context,
                &mut scratch,
                &mut InputRow::default(),
                &mut Vec::new(),
                &mut Vec::new(),
            )
        } else {
            walk_country(
                &memory,
                BASE,
                &countries,
                country,
                &context,
                &mut scratch,
                &mut InputRow::default(),
                &mut Vec::new(),
                &mut Vec::new(),
                0,
                0,
            )
        };
        assert_eq!(result, Err("country modifier tree changed during the walk"));
        assert_eq!(memory.reads.get(), 2);
    }
}




