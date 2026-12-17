
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    msvc_tree_node::Cursor as RoleTree,
    read,
    read_slice,
    walk::Outcome,
};
use engine_native::{cadvisor, ccharacter::{self, at, manager::Roster}, cunit_leader};
use engine_native_politics::{ccountry_leader, character_leader_node};
use engine_native_parts::{
    character_advisor_node,
    creference_registry,
    cunit_leader_skill,
    cunit_leader_trait,
    null_unit_leader_skill,
};
use crate::cscientist;

fn site(base: usize, key: engine_sites::Rva) -> Result<usize, &'static str> {
    engine_sites::at(base, key).ok_or("character address overflow")
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    CountryLeader(i32),
    Advisor(u32),
    #[default]
    Scientist,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Trait {
    pub token: u32,
    pub ordinal: Option<u32>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TraitRow {
    pub character: u32,
    pub role: Role,
    pub start: usize,
    pub len: usize,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Leader {
    pub category: i32,
    pub owner: u32,
    pub skill_level: Option<i32>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct OperativeRow {
    pub character: u32,
    pub reference: u64,
    pub leader: Option<Leader>,
    pub start: usize,
    pub len: usize,
    pub name: Option<engine_native::cname_group_member::Span>,
    pub codename: Option<engine_native::cname_group_member::Inputs>,
    pub name_reason: Option<&'static str>,
    pub codename_reason: Option<&'static str>,
    pub codename_heap: [bool; 2],
}

pub struct Buffers<'a> {
    pub traits: &'a mut Vec<TraitRow>,
    pub trait_values: &'a mut Vec<Trait>,
    pub operatives: &'a mut Vec<OperativeRow>,
    pub definitions: &'a mut Vec<u32>,
    pub bytes: &'a mut Vec<u8>,
}
struct Storage<'a> {
    traits: engine_native_memory::walk::Buffer<'a, TraitRow>,
    trait_values: engine_native_memory::walk::Buffer<'a, Trait>,
    operatives: engine_native_memory::walk::Buffer<'a, OperativeRow>,
    definitions: engine_native_memory::walk::Buffer<'a, u32>,
    bytes: engine_native_memory::walk::Buffer<'a, u8>,
}
struct Names<'a> {
    bytes: engine_native_memory::walk::Buffer<'a, u8>,
    len: usize,
    required: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub traits: Outcome,
    pub operatives: Outcome,
    pub required_trait_values: usize,
    pub required_definitions: usize,
    pub bytes_len: usize,
    pub required_bytes: usize,
}

const PAGE: usize = 64;
const IDENTITY: usize = 16;
const ROLE_SPAN: usize = ccharacter::OPERATIVE + 8 - ccharacter::LEADER_MAP_HEAD;
const ROW: usize = IDENTITY + ROLE_SPAN;
const _: () = assert!(
    ccharacter::LEADER_MAP_SIZE == ccharacter::LEADER_MAP_HEAD + 8
        && ccharacter::UNIT_LEADER == ccharacter::LEADER_MAP_HEAD + 16
        && ccharacter::ADVISOR_MAP_HEAD == ccharacter::LEADER_MAP_HEAD + 24
        && ccharacter::ADVISOR_MAP_SIZE == ccharacter::LEADER_MAP_HEAD + 32
        && ccharacter::SCIENTIST == ccharacter::LEADER_MAP_HEAD + 40
        && ccharacter::OPERATIVE == ccharacter::LEADER_MAP_HEAD + 48
        && ROW == 72
);
const FIELDS: [RecordField; 2] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: IDENTITY,
    },
    RecordField {
        source_offset: ccharacter::LEADER_MAP_HEAD,
        destination_offset: IDENTITY,
        len: ROLE_SPAN,
    },
];
const LAYOUT: RecordLayout<'static> = match RecordLayout::new(&FIELDS, ROW) {
    Some(layout) => layout,
    None => panic!("character input layout"),
};
const TRAITS_PER_READ: usize = 32;
const MAPS: [usize; 2] = [ccharacter::LEADER_MAP_HEAD, ccharacter::ADVISOR_MAP_HEAD];
const SENTINEL: usize = 26;
const SENTINEL_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: SENTINEL,
}];
const SENTINEL_LAYOUT: RecordLayout<'static> = match RecordLayout::new(&SENTINEL_FIELDS, SENTINEL) {
    Some(layout) => layout,
    None => panic!("role map sentinel layout"),
};

struct Table<'a, R, V> {
    rows: engine_native_memory::walk::Buffer<'a, R>,
    values: engine_native_memory::walk::Buffer<'a, V>,
    len: usize,
    values_len: usize,
    required: usize,
    unread_rows: u32,
    failure: Option<&'static str>,
}

impl<'a, R: Default, V: Default> Table<'a, R, V> {
    fn new(rows: engine_native_memory::walk::Buffer<'a, R>, values: engine_native_memory::walk::Buffer<'a, V>) -> Self {
        Self {
            rows,
            values,
            len: 0,
            values_len: 0,
            required: 0,
            unread_rows: 0,
            failure: None,
        }
    }

    fn reserve(&mut self, count: usize) -> Result<Option<usize>, &'static str> {
        self.required = self
            .required
            .checked_add(count)
            .ok_or("character input value count overflow")?;
        self.rows.ensure(
            self.len
                .checked_add(1)
                .ok_or("character input row count overflow")?,
        )?;
        self.values.ensure(
            self.values_len
                .checked_add(count)
                .ok_or("character input value count overflow")?,
        )?;
        if self.unread_rows == 0
            && self.len < self.rows.len()
            && count <= self.values.len() - self.values_len
        {
            let start = self.values_len;
            self.values_len += count;
            return Ok(Some(start));
        }
        self.unread_rows = self
            .unread_rows
            .checked_add(1)
            .ok_or("character input row count overflow")?;
        Ok(None)
    }

    fn push(&mut self, row: R) {
        self.rows[self.len] = row;
        self.len += 1;
    }

    fn run(&mut self, step: impl FnOnce(&mut Self) -> Result<(), &'static str>) {
        if self.failure.is_none()
            && let Err(reason) = step(self)
        {
            self.failure = Some(reason);
        }
    }

    fn outcome(&self, shared: Option<&'static str>) -> Outcome {
        match self.failure.or(shared) {
            Some(reason) => Outcome::Unavailable { reason },
            None if self.unread_rows == 0 => Outcome::Rows { len: self.len },
            None => Outcome::Truncated {
                len: self.len,
                unread_rows: self.unread_rows,
            },
        }
    }
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    buffers: Buffers<'_>,
) -> Walk {
    walk_storage(
        memory,
        base,
        game_state,
        Storage {
            traits: engine_native_memory::walk::Buffer::Growing(buffers.traits),
            trait_values: engine_native_memory::walk::Buffer::Growing(buffers.trait_values),
            operatives: engine_native_memory::walk::Buffer::Growing(buffers.operatives),
            definitions: engine_native_memory::walk::Buffer::Growing(buffers.definitions),
            bytes: engine_native_memory::walk::Buffer::Growing(buffers.bytes),
        },
    )
}
pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Walk {
    walk_storage(
        memory,
        base,
        game_state,
        Storage {
            traits: engine_native_memory::walk::Buffer::Count,
            trait_values: engine_native_memory::walk::Buffer::Count,
            operatives: engine_native_memory::walk::Buffer::Count,
            definitions: engine_native_memory::walk::Buffer::Count,
            bytes: engine_native_memory::walk::Buffer::Count,
        },
    )
}

fn walk_storage(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    buffers: Storage<'_>,
) -> Walk {
    let mut traits = Table::new(buffers.traits, buffers.trait_values);
    let mut operatives = Table::new(buffers.operatives, buffers.definitions);
    let mut resolver = creference_registry::HeaderResolver::default();
    let mut names = Names {
        bytes: buffers.bytes,
        len: 0,
        required: 0,
    };
    let mut page_pointers = [0_usize; PAGE];
    let mut page_records = [0_u8; PAGE * ROW];
    let mut page_heads = [0_usize; PAGE * MAPS.len()];
    let mut page_sentinels = [0_u8; PAGE * MAPS.len() * SENTINEL];
    let result = (|| {
        let character_vtable = site(base, ccharacter::VTABLE_RVA)? as u64;
        let roster = Roster::read(memory, base, game_state)?;
        for (array, _) in roster.sections() {
            let mut first = 0;
            while first < array.count {
                let count = ((array.count - first) as usize).min(PAGE);
                let pointers = &mut page_pointers[..count];
                copy_pointers(memory, array.slice(first, count as u32, 8)?, pointers)?;
                let records = &mut page_records[..count * ROW];
                if memory.copy_records(RecordSources::Pointers(pointers), &LAYOUT, records)
                    != count * FIELDS.len()
                {
                    return Err("character identity or role fields unreadable");
                }
                if records.chunks_exact(ROW).any(|record| {
                    u64_at(record, 0) != character_vtable
                        || u32_at(record, ccharacter::TYPE) != ccharacter::REFERENCE_TYPE
                }) {
                    return Err("character vtable or reference type mismatch");
                }
                let sentinels = &mut page_sentinels[..count * MAPS.len() * SENTINEL];
                traits.run(|_| {
                    let heads = &mut page_heads[..count * MAPS.len()];
                    for (index, head) in heads.iter_mut().enumerate() {
                        let record = &records[index / MAPS.len() * ROW..][..ROW];
                        *head = RoleTree::header(map_header(record, MAPS[index % MAPS.len()]))?.0;
                    }
                    if memory.copy_records(
                        RecordSources::Pointers(heads),
                        &SENTINEL_LAYOUT,
                        sentinels,
                    ) != heads.len()
                    {
                        return Err("character role map sentinel unreadable");
                    }
                    Ok(())
                });
                for (index, (&pointer, record)) in
                    pointers.iter().zip(records.chunks_exact(ROW)).enumerate()
                {
                    let character = u32_at(record, ccharacter::ID);
                    let field = |offset: usize| {
                        u64_at(record, IDENTITY + offset - ccharacter::LEADER_MAP_HEAD)
                    };
                    let maps: [([u8; 16], [u8; SENTINEL]); 2] = std::array::from_fn(|map| {
                        let at = (index * MAPS.len() + map) * SENTINEL;
                        (
                            map_header(record, MAPS[map]),
                            sentinels[at..at + SENTINEL].try_into().unwrap(),
                        )
                    });
                    traits.run(|table| {
                        role_traits(memory, base, pointer, character, maps, &field, table)
                    });
                    let reference = field(ccharacter::OPERATIVE);
                    if reference != 0 {
                        operatives.run(|table| {
                            let object = resolver.resolve(memory, base, reference)?;
                            operative(
                                memory, base, object, character, reference, table, &mut names,
                            )
                        });
                    }
                }
                first += count as u32;
            }
        }
        Ok(())
    })();
    let shared = result.err();
    Walk {
        traits: traits.outcome(shared),
        operatives: operatives.outcome(shared),
        required_trait_values: traits.required,
        required_definitions: operatives.required,
        bytes_len: names.len,
        required_bytes: names.required,
    }
}

pub const CENSUS_PAGE: usize = PAGE;
pub const MAP_SENTINEL: usize = SENTINEL;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Occupant {
    pub pointer: usize,
    pub character: u32,
    pub leaders: [u8; 16],
    pub advisors: [u8; 16],
    pub scientist: u64,
    pub operative: u64,
}

pub struct CensusWalk<'a> {
    traits: Table<'a, TraitRow, Trait>,
    operatives: Table<'a, OperativeRow, u32>,
    resolver: creference_registry::HeaderResolver,
    names: Names<'a>,
}

impl<'a> CensusWalk<'a> {
    pub fn new(buffers: Buffers<'a>) -> Self {
        Self::storage(Storage {
            traits: engine_native_memory::walk::Buffer::Growing(buffers.traits),
            trait_values: engine_native_memory::walk::Buffer::Growing(buffers.trait_values),
            operatives: engine_native_memory::walk::Buffer::Growing(buffers.operatives),
            definitions: engine_native_memory::walk::Buffer::Growing(buffers.definitions),
            bytes: engine_native_memory::walk::Buffer::Growing(buffers.bytes),
        })
    }

    fn storage(buffers: Storage<'a>) -> Self {
        Self {
            traits: Table::new(buffers.traits, buffers.trait_values),
            operatives: Table::new(buffers.operatives, buffers.definitions),
            resolver: creference_registry::HeaderResolver::default(),
            names: Names {
                bytes: buffers.bytes,
                len: 0,
                required: 0,
            },
        }
    }

    pub fn sentinels(&mut self, memory: &impl Memory, headers: &[[u8; 16]], output: &mut [u8]) {
        self.traits.run(|_| {
            if headers.len() > PAGE * MAPS.len() || output.len() != headers.len() * SENTINEL {
                return Err("character role map sentinel batch exceeds its page");
            }
            if headers.is_empty() {
                return Ok(());
            }
            let mut heads = [0_usize; PAGE * MAPS.len()];
            for (head, header) in heads.iter_mut().zip(headers) {
                *head = RoleTree::header(*header)?.0;
            }
            let heads = &heads[..headers.len()];
            if memory.copy_records(RecordSources::Pointers(heads), &SENTINEL_LAYOUT, output)
                != heads.len()
            {
                return Err("character role map sentinel unreadable");
            }
            Ok(())
        });
    }

    pub fn roles(
        &mut self,
        memory: &impl Memory,
        base: usize,
        occupant: &Occupant,
        sentinels: [[u8; SENTINEL]; 2],
    ) {
        let maps = [
            (occupant.leaders, sentinels[0]),
            (occupant.advisors, sentinels[1]),
        ];
        self.traits.run(|table| {
            map_role_traits(
                memory,
                base,
                occupant.pointer,
                occupant.character,
                maps,
                table,
            )
        });
    }

    pub fn carry(&mut self, rows: &[TraitRow], values: &[Trait]) {
        self.traits.run(|table| {
            for row in rows {
                let source = row
                    .start
                    .checked_add(row.len)
                    .and_then(|end| values.get(row.start..end))
                    .ok_or("carried character role traits outside their arena")?;
                if row.len == 0 {
                    return Err("carried character role row has no traits");
                }
                let Some(start) = table.reserve(row.len)? else {
                    continue;
                };
                table.values[start..start + row.len].copy_from_slice(source);
                table.push(TraitRow { start, ..*row });
            }
            Ok(())
        });
    }

    pub fn scientist(&mut self, memory: &impl Memory, base: usize, occupant: &Occupant) {
        self.traits.run(|table| {
            scientist_traits(memory, base, occupant.scientist, occupant.character, table)
        });
    }

    pub fn operative(&mut self, memory: &impl Memory, base: usize, occupant: &Occupant) {
        if occupant.operative == 0 {
            return;
        }
        if let Some(object) = self.resolve_operative(memory, base, occupant.operative) {
            self.operative_resolved(memory, base, occupant, object);
        }
    }

    pub fn resolve_operative(
        &mut self,
        memory: &impl Memory,
        base: usize,
        reference: u64,
    ) -> Option<Option<usize>> {
        let Self {
            operatives,
            resolver,
            ..
        } = self;
        let mut resolved = None;
        operatives.run(|_| {
            resolved = Some(resolver.resolve(memory, base, reference)?);
            Ok(())
        });
        resolved
    }

    pub fn operative_resolved(
        &mut self,
        memory: &impl Memory,
        base: usize,
        occupant: &Occupant,
        object: Option<usize>,
    ) {
        let Self {
            operatives, names, ..
        } = self;
        operatives.run(|table| {
            operative(
                memory,
                base,
                object,
                occupant.character,
                occupant.operative,
                table,
                names,
            )
        });
    }

    pub fn operatives_stored(&self) -> usize {
        self.operatives.len
    }

    pub fn last_operative(&self, text: &mut Vec<u8>) -> Option<(OperativeRow, &[u32])> {
        let len = self.operatives.len;
        let row = *self.operatives.rows.get(len.checked_sub(1)?)?;
        let definitions = self.operatives.values.get(row.start..row.start + row.len)?;
        let bytes = self.names.bytes.get(..self.names.len)?;
        let spans = row.name.into_iter().chain(
            row.codename
                .into_iter()
                .flat_map(|inputs| [inputs.group, inputs.custom]),
        );
        text.clear();
        crate::allocation::reserve(text, spans.map(|(_, len)| len).sum()).ok()?;
        let mut take = |(at, len): engine_native::cname_group_member::Span| {
            let moved = text.len();
            text.extend_from_slice(bytes.get(at..at + len)?);
            Some((moved, len))
        };
        let name = match row.name {
            Some(span) => Some(take(span)?),
            None => None,
        };
        let codename = match row.codename {
            Some(mut inputs) => {
                inputs.group = take(inputs.group)?;
                if engine_native::cname_group_member::custom_copied(&inputs) {
                    inputs.custom = take(inputs.custom)?;
                }
                Some(inputs)
            }
            None => None,
        };
        Some((
            OperativeRow {
                start: 0,
                name,
                codename,
                ..row
            },
            definitions,
        ))
    }

    pub fn carry_operative(&mut self, row: &OperativeRow, definitions: &[u32], text: &[u8]) {
        let Self {
            operatives, names, ..
        } = self;
        operatives.run(|table| {
            let held = |(at, len): engine_native::cname_group_member::Span| {
                text.get(at..at + len)
                    .ok_or("carried operative text out of range")
            };
            let mut pending = Names {
                bytes: names.bytes.suffix(0),
                len: names.len,
                required: names.required,
            };
            let mut carried = *row;
            if let Some(span) = row.name {
                (carried.name, carried.name_reason) = match place(&mut pending, held(span)?) {
                    Ok(Some(at)) => (Some((at, span.1)), None),
                    Ok(None) => (None, Some("operative name byte capacity exceeded")),
                    Err(reason) => (None, Some(reason)),
                };
            }
            if let Some(inputs) = row.codename {
                use engine_native::cname_group_member::{self as naming, Naming};
                let codename_start = pending.len;
                let group = held(inputs.group)?;
                let custom = if naming::custom_copied(&inputs) {
                    Some(held(inputs.custom)?)
                } else {
                    None
                };
                let mut arena = naming::Names {
                    bytes: pending.bytes.suffix(0),
                    len: pending.len,
                    required: pending.required,
                };
                let placed =
                    naming::carry_codename(&mut arena, inputs, group, custom, row.codename_heap);
                (pending.len, pending.required) = (arena.len, arena.required);
                (carried.codename, carried.codename_reason) = match placed {
                    Ok(Naming::Row(inputs)) => {
                        pending.len += inputs.custom.1;
                        (Some(inputs), None)
                    }
                    Ok(Naming::DoesNotFit) => {
                        (None, Some("operative codename byte capacity exceeded"))
                    }
                    Err(reason) => (None, Some(reason)),
                };
                if carried.codename.is_none() {
                    pending.len = codename_start;
                }
            }
            let (bytes_len, required_bytes) = (pending.len, pending.required);
            names.required = required_bytes;
            let Some(start) = table.reserve(definitions.len())? else {
                return Ok(());
            };
            table.values[start..start + definitions.len()].copy_from_slice(definitions);
            names.len = bytes_len;
            table.push(OperativeRow { start, ..carried });
            Ok(())
        });
    }

    pub fn stored(&self) -> (usize, usize) {
        (self.traits.len, self.traits.values_len)
    }

    pub fn stored_since(&self, from: (usize, usize)) -> (&[TraitRow], &[Trait]) {
        (
            &self.traits.rows[from.0.min(self.traits.len)..self.traits.len],
            &self.traits.values[..self.traits.values_len],
        )
    }

    pub fn traits_complete(&self) -> bool {
        self.traits.failure.is_none() && self.traits.unread_rows == 0
    }

    pub fn finish(self) -> Walk {
        Walk {
            traits: self.traits.outcome(None),
            operatives: self.operatives.outcome(None),
            required_trait_values: self.traits.required,
            required_definitions: self.operatives.required,
            bytes_len: self.names.len,
            required_bytes: self.names.required,
        }
    }
}

fn map_header(record: &[u8], map: usize) -> [u8; 16] {
    let at = IDENTITY + map - ccharacter::LEADER_MAP_HEAD;
    record[at..at + 16].try_into().unwrap()
}

fn role_traits(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    character: u32,
    maps: [([u8; 16], [u8; SENTINEL]); 2],
    field: &impl Fn(usize) -> u64,
    table: &mut Table<'_, TraitRow, Trait>,
) -> Result<(), &'static str> {
    map_role_traits(memory, base, pointer, character, maps, table)?;
    scientist_traits(memory, base, field(ccharacter::SCIENTIST), character, table)
}

fn map_role_traits(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    character: u32,
    [leaders, advisors]: [([u8; 16], [u8; SENTINEL]); 2],
    table: &mut Table<'_, TraitRow, Trait>,
) -> Result<(), &'static str> {
    let country_leader_trait = site(base, ccountry_leader::TRAIT_VTABLE_RVA)? as u64;
    let mut leaders = RoleTree::from_parts(leaders.0, leaders.1)?;
    let mut advisors = RoleTree::from_parts(advisors.0, advisors.1)?;
    if leaders.count() != 0 {
        let vtable = site(base, engine_native_parts::ccountry_leader_layout::VTABLE_RVA)? as u64;
        while let Some(node) = leaders.next(memory)? {
            let value = read::<[u8; 16]>(memory, at(node, character_leader_node::IDEOLOGY)?)
                .ok_or("country leader ideology unreadable")?;
            let ideology = i32::from_le_bytes(value[..4].try_into().unwrap());
            let role = non_null(u64_at(&value, 8), "country leader role unreadable or null")?;
            let header =
                read::<[u8; 16]>(memory, role).ok_or("country leader role header unreadable")?;
            if u64_at(&header, 0) != vtable
                || u64_at(&header, engine_native_parts::ccountry_leader_layout::CHARACTER) != pointer as u64
            {
                return Err("country leader role vtable or character parent mismatch");
            }
            let array = Array::read(memory, at(role, ccountry_leader::TRAITS)?, 8)
                .ok_or("country leader trait array unreadable or invalid")?;
            push_traits(
                memory,
                array,
                country_leader_trait,
                true,
                table,
                character,
                Role::CountryLeader(ideology),
            )?;
        }
    }
    if advisors.count() != 0 {
        let vtable = site(base, cadvisor::VTABLE_RVA)? as u64;
        let mut ordinal = 0;
        while let Some(node) = advisors.next(memory)? {
            let role = read::<u64>(memory, at(node, character_advisor_node::ADVISOR)?)
                .ok_or("advisor role unreadable or null")?;
            let role = non_null(role, "advisor role unreadable or null")?;
            let header = read::<[u8; 24]>(memory, role).ok_or("advisor role fields unreadable")?;
            if u64_at(&header, 0) != vtable
                || u64_at(&header, cadvisor::CHARACTER) != pointer as u64
            {
                return Err("advisor role vtable or character parent mismatch");
            }
            let array = Array::read(memory, at(role, cadvisor::TRAITS)?, 8)
                .ok_or("advisor trait array unreadable or invalid")?;
            push_traits(
                memory,
                array,
                country_leader_trait,
                true,
                table,
                character,
                Role::Advisor(ordinal),
            )?;
            ordinal += 1;
        }
    }
    Ok(())
}

fn scientist_traits(
    memory: &impl Memory,
    base: usize,
    scientist: u64,
    character: u32,
    table: &mut Table<'_, TraitRow, Trait>,
) -> Result<(), &'static str> {
    if scientist != 0 {
        let scientist = non_null(scientist, "scientist pointer overflow")?;
        if read::<u64>(memory, scientist) != Some(site(base, cscientist::VTABLE_RVA)? as u64) {
            return Err("scientist vtable mismatch");
        }
        let array = Array::read(memory, at(scientist, cscientist::TRAIT_DATA)?, 8)
            .ok_or("scientist trait array unreadable or invalid")?;
        push_traits(
            memory,
            array,
            site(base, cscientist::TRAIT_VTABLE_RVA)? as u64,
            false,
            table,
            character,
            Role::Scientist,
        )?;
    }
    Ok(())
}

fn non_null(value: u64, reason: &'static str) -> Result<usize, &'static str> {
    usize::try_from(value)
        .ok()
        .filter(|&pointer| pointer != 0)
        .ok_or(reason)
}

fn push_traits(
    memory: &impl Memory,
    array: Array,
    vtable: u64,
    ordinal: bool,
    table: &mut Table<'_, TraitRow, Trait>,
    character: u32,
    role: Role,
) -> Result<(), &'static str> {
    const _: () = assert!(ccountry_leader::TRAIT_TOKEN == 8 && cscientist::TRAIT_TOKEN == 8);
    if array.count == 0 {
        return Ok(());
    }
    let len = array.count as usize;
    let Some(start) = table.reserve(len)? else {
        return Ok(());
    };
    elements(
        memory,
        array,
        &mut table.values[start..start + len],
        |pointer| {
            let mut header = [0; 12];
            let mut definition = [0; 4];
            let read = if ordinal {
                memory.copy_scattered(
                    [pointer, at(pointer, ccountry_leader::TRAIT_ORDINAL)?],
                    &mut [&mut header, &mut definition],
                ) == 2
            } else {
                memory.copy(pointer, &mut header)
            };
            if !read {
                return Err("trait unreadable");
            }
            if u64_at(&header, 0) != vtable {
                return Err("trait vtable mismatch");
            }
            Ok(Trait {
                token: u32_at(&header, 8),
                ordinal: ordinal.then(|| u32::from_le_bytes(definition)),
            })
        },
    )?;
    table.push(TraitRow {
        character,
        role,
        start,
        len,
    });
    Ok(())
}

fn elements<V>(
    memory: &impl Memory,
    array: Array,
    output: &mut [V],
    mut value: impl FnMut(usize) -> Result<V, &'static str>,
) -> Result<(), &'static str> {
    let mut pointers = [0_u8; TRAITS_PER_READ * 8];
    for (batch, output) in output.chunks_mut(TRAITS_PER_READ).enumerate() {
        let window = array.slice((batch * TRAITS_PER_READ) as u32, output.len() as u32, 8)?;
        let bytes = &mut pointers[..output.len() * 8];
        if !read_slice(memory, window.data, bytes) {
            return Err("trait pointers unreadable");
        }
        for (slot, pointer) in output.iter_mut().zip(bytes.chunks_exact(8)) {
            let pointer = u64::from_le_bytes(pointer.try_into().unwrap());
            *slot = value(non_null(pointer, "trait pointer null")?)?;
        }
    }
    Ok(())
}

fn place(names: &mut Names<'_>, bytes: &[u8]) -> Result<Option<usize>, &'static str> {
    const OVERFLOW: &str = "unit leader name byte count overflow";
    names.required = names.required.checked_add(bytes.len()).ok_or(OVERFLOW)?;
    let start = names.len;
    let end = start.checked_add(bytes.len()).ok_or(OVERFLOW)?;
    if !names.bytes.ensure(end)? {
        return Ok(None);
    }
    names.bytes[start..end].copy_from_slice(bytes);
    names.len = end;
    Ok(Some(start))
}

fn operative(
    memory: &impl Memory,
    base: usize,
    object: Option<usize>,
    character: u32,
    reference: u64,
    table: &mut Table<'_, OperativeRow, u32>,
    names: &mut Names<'_>,
) -> Result<(), &'static str> {
    let Some(object) = object else {
        if let Some(start) = table.reserve(0)? {
            table.push(OperativeRow {
                character,
                reference,
                leader: None,
                start,
                len: 0,
                name: None,
                codename: None,
                name_reason: None,
                codename_reason: None,
                codename_heap: [false; 2],
            });
        }
        return Ok(());
    };
    let (kind, _, _) = cunit_leader::identity(memory, base, object)?;
    let mut owner = [0; 4];
    let mut traits = [0; 16];
    let mut skill = [0; 8];
    let mut category = [0; 4];
    if memory.copy_scattered(
        [
            at(object, cunit_leader::OWNER)?,
            at(object, cunit_leader::TRAIT_DATA)?,
            at(object, cunit_leader::SKILL)?,
            at(object, cunit_leader::CATEGORY)?,
        ],
        &mut [&mut owner, &mut traits, &mut skill, &mut category],
    ) != 4
    {
        return Err("operative unit leader fields unreadable");
    }
    let skill = u64::from_le_bytes(skill);
    let skill_level = if skill == 0 {
        None
    } else {
        let skill = non_null(skill, "operative skill pointer overflow")?;
        let mut vtable = [0; 8];
        let mut level = [0; 4];
        if memory.copy_scattered(
            [skill, at(skill, cunit_leader_skill::LEVEL)?],
            &mut [&mut vtable, &mut level],
        ) != 2
        {
            return Err("operative skill unreadable");
        }
        let vtable = u64::from_le_bytes(vtable);
        let skills = [
            cunit_leader_skill::VTABLE_RVA,
            null_unit_leader_skill::VTABLE_RVA,
        ];
        if usize::try_from(vtable)
            .ok()
            .and_then(|vtable| engine_sites::which(base, vtable, &skills))
            .is_none()
        {
            return Err("operative skill vtable mismatch");
        }
        Some(i32::from_le_bytes(level))
    };
    let array = Array::from_header(traits, 8).ok_or("operative trait array invalid")?;
    let len = array.count as usize;
    let mut pending = Names {
        bytes: names.bytes.suffix(0),
        len: names.len,
        required: names.required,
    };
    let (name, name_reason) = match cunit_leader::read_name_buffer(
        memory,
        object,
        pending.bytes.suffix(0),
        &mut pending.len,
        &mut pending.required,
    ) {
        Ok(Some(span)) => (Some(span), None),
        Ok(None) => (None, Some("operative name byte capacity exceeded")),
        Err(reason) => (None, Some(reason)),
    };
    let category = i32::from_le_bytes(category);
    let codename_start = pending.len;
    let mut codename_heap = [false; 2];
    let (codename, codename_reason) = if cunit_leader::has_codename(kind) {
        match cunit_leader::read_codename_buffer(
            memory,
            base,
            object,
            pending.bytes.suffix(0),
            &mut pending.len,
            &mut pending.required,
            &mut codename_heap,
        ) {
            Ok(engine_native::cname_group_member::Naming::Row(row)) => (Some(row), None),
            Ok(engine_native::cname_group_member::Naming::DoesNotFit) => {
                pending.len = codename_start;
                (None, Some("operative codename byte capacity exceeded"))
            }
            Err(reason) => {
                pending.len = codename_start;
                (None, Some(reason))
            }
        }
    } else {
        (None, None)
    };
    let (bytes_len, required_bytes) = (pending.len, pending.required);
    names.required = required_bytes;
    let Some(start) = table.reserve(len)? else {
        return Ok(());
    };
    let trait_vtable = site(base, cunit_leader_trait::VTABLE_RVA)? as u64;
    elements(
        memory,
        array,
        &mut table.values[start..start + len],
        |pointer| {
            let mut vtable = [0; 8];
            let mut ordinal = [0; 4];
            if memory.copy_scattered(
                [pointer, at(pointer, cunit_leader_trait::ORDINAL)?],
                &mut [&mut vtable, &mut ordinal],
            ) != 2
            {
                return Err("operative trait unreadable");
            }
            if u64::from_le_bytes(vtable) != trait_vtable {
                return Err("operative trait vtable mismatch");
            }
            Ok(u32::from_le_bytes(ordinal))
        },
    )?;
    names.len = bytes_len;
    table.push(OperativeRow {
        character,
        reference,
        leader: Some(Leader {
            category,
            owner: u32::from_le_bytes(owner),
            skill_level,
        }),
        start,
        len,
        name,
        codename,
        name_reason,
        codename_reason,
        codename_heap,
    });
    Ok(())
}

fn copy_pointers(
    memory: &impl Memory,
    array: Array,
    output: &mut [usize],
) -> Result<(), &'static str> {
    let source = array
        .slice(0, output.len() as u32, 8)
        .map_err(|_| "character roster pointers unreadable")?;
    engine_native_memory::cpdx_array::pointers(
        memory,
        source,
        "character roster pointers unreadable",
        |index, pointer| {
            if pointer == 0 {
                return Err("character roster pointer unreadable or null");
            }
            output[index as usize] = pointer;
            Ok(())
        },
    )
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}
