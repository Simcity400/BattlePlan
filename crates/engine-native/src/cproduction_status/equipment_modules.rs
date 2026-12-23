use super::{COUNTRY, VTABLE_RVA};
use crate::ccountry;
use engine_native_memory::{
    Memory,
    country_identity::Country,
    cpdx_array::{self, Array},
    memory::{RecordField, RecordLayout, RecordSources},
};
use engine_native_parts::cequipment_module;

pub const UNLOCKED: usize = 0x100;
pub(crate) const NEWEST: usize = 0x118;
const HEADER: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unlocks {
    pub country: u32,
    pub unlocked: Vec<u32>,
    pub newest: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Headers {
    status: usize,
    unlocked: Array,
    newest: Array,
}

#[derive(Debug, Default)]
struct Held {
    slot: u32,
    headers: Headers,
    unlocks: Unlocks,
}

#[derive(Debug, Default)]
pub struct Memo {
    held: Vec<Held>,
    next: Vec<Held>,
    current: bool,
    pointers: Vec<usize>,
}

impl Memo {
    pub fn forget(&mut self) {
        self.held.clear();
        self.next.clear();
        self.current = false;
    }

    pub fn countries(&self) -> impl ExactSizeIterator<Item = &Unlocks> {
        self.held.iter().map(|held| &held.unlocks)
    }

    pub fn allocated_bytes(&self) -> usize {
        (self.held.capacity() + self.next.capacity()) * size_of::<Held>()
            + self.pointers.capacity() * size_of::<usize>()
            + self
                .held
                .iter()
                .map(|held| (held.unlocks.unlocked.capacity() + held.unlocks.newest.capacity()) * size_of::<u32>())
                .sum::<usize>()
    }

    pub fn refresh(&mut self, memory: &impl Memory, base: usize, game_state: usize) -> Result<bool, &'static str> {
        let result = self.read(memory, base, game_state);
        if result.is_err() {
            self.forget();
        }
        result
    }

    fn read(&mut self, memory: &impl Memory, base: usize, game_state: usize) -> Result<bool, &'static str> {
        let vtables = Vtables {
            status: engine_sites::at(base, VTABLE_RVA).ok_or("production status vtable withheld")?,
            module: engine_sites::at(base, cequipment_module::VTABLE_RVA).ok_or("equipment module vtable withheld")?,
        };
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        self.next.clear();
        engine_allocation::reserve(&mut self.next, countries.count().saturating_sub(1) as usize)
            .map_err(|_| "equipment module memo allocation failed")?;
        let mut changed = !self.current;
        let mut cursor = 0;
        let mut batch = [None::<Country>; BATCH];
        let mut pending = 0;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            batch[pending] = Some(country);
            pending += 1;
            if pending == BATCH {
                changed |= self.read_batch(memory, &vtables, &batch[..pending], &mut cursor)?;
                pending = 0;
            }
        }
        changed |= self.read_batch(memory, &vtables, &batch[..pending], &mut cursor)?;
        changed |= cursor != self.held.len();
        std::mem::swap(&mut self.held, &mut self.next);
        self.next.clear();
        self.current = true;
        Ok(changed)
    }

    fn read_batch(
        &mut self,
        memory: &impl Memory,
        vtables: &Vtables,
        batch: &[Option<Country>],
        cursor: &mut usize,
    ) -> Result<bool, &'static str> {
        let count = batch.len();
        if count == 0 {
            return Ok(false);
        }
        let mut headers = [Headers::default(); BATCH];
        gather_headers(memory, vtables, batch, &mut headers[..count])?;
        let mut changed = false;
        for (country, headers) in batch.iter().zip(&headers[..count]) {
            let country = country.expect("batched country");
            while self.held.get(*cursor).is_some_and(|held| held.slot < country.canonical_slot) {
                *cursor += 1;
                changed = true;
            }
            let previous = self
                .held
                .get_mut(*cursor)
                .filter(|held| held.slot == country.canonical_slot && held.unlocks.country == country.id);
            let unlocks = match previous {
                Some(held) if held.headers == *headers => {
                    *cursor += 1;
                    std::mem::take(&mut held.unlocks)
                }
                previous => {
                    if previous.is_some() {
                        *cursor += 1;
                    }
                    changed = true;
                    read_unlocks(memory, vtables, country.id, *headers, &mut self.pointers)?
                }
            };
            self.next.push(Held {
                slot: country.canonical_slot,
                headers: *headers,
                unlocks,
            });
        }
        Ok(changed)
    }
}

struct Vtables {
    status: usize,
    module: usize,
}

const BATCH: usize = 32;
const POINTER_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: ccountry::PRODUCTION_STATUS,
    destination_offset: 0,
    len: 8,
}];
const POINTER_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&POINTER_FIELDS, 8).expect("valid production status pointer layout");
const STATUS_FIELDS: [RecordField; 3] = [
    RecordField {
        source_offset: 0,
        destination_offset: 0,
        len: 8,
    },
    RecordField {
        source_offset: COUNTRY,
        destination_offset: 8,
        len: 8,
    },
    RecordField {
        source_offset: UNLOCKED,
        destination_offset: 16,
        len: NEWEST + HEADER - UNLOCKED,
    },
];
const STATUS_BYTES: usize = 16 + NEWEST + HEADER - UNLOCKED;
const STATUS_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&STATUS_FIELDS, STATUS_BYTES).expect("valid production status module layout");

fn gather_headers(
    memory: &impl Memory,
    vtables: &Vtables,
    batch: &[Option<Country>],
    output: &mut [Headers],
) -> Result<(), &'static str> {
    let count = batch.len();
    let mut pointers = [0_usize; BATCH];
    for (pointer, country) in pointers.iter_mut().zip(batch) {
        *pointer = country.expect("batched country").pointer;
    }
    let mut words = [0_u8; BATCH * 8];
    let mut statuses = [0_usize; BATCH];
    let gathered = memory.copy_records(
        RecordSources::Pointers(&pointers[..count]),
        &POINTER_LAYOUT,
        &mut words[..count * 8],
    ) == count
        && statuses[..count].iter_mut().zip(words.chunks_exact(8)).all(|(status, word)| {
            *status = usize::try_from(u64::from_le_bytes(word.try_into().unwrap())).unwrap_or(0);
            *status != 0
        });
    let mut records = [0_u8; BATCH * STATUS_BYTES];
    if gathered
        && memory.copy_records(
            RecordSources::Pointers(&statuses[..count]),
            &STATUS_LAYOUT,
            &mut records[..count * STATUS_BYTES],
        ) == count * STATUS_FIELDS.len()
    {
        for (((country, record), status), headers) in batch
            .iter()
            .zip(records.chunks_exact(STATUS_BYTES))
            .zip(statuses)
            .zip(output.iter_mut())
        {
            *headers = decode_headers(vtables, country.expect("batched country"), status, record)?;
        }
        return Ok(());
    }
    engine_native_memory::batch_fallback::record(engine_native_memory::batch_fallback::Batch::CountryEquipmentModules);
    for (country, headers) in batch.iter().zip(output.iter_mut()) {
        let country = country.expect("batched country");
        let status = super::pointer(memory, country.pointer)?;
        let mut record = [0_u8; STATUS_BYTES];
        let (identity, arrays) = record.split_at_mut(16);
        let (vtable, owner) = identity.split_at_mut(8);
        let copied = memory.copy_scattered_prefetched(
            [status, status.checked_add(COUNTRY).unwrap_or(0), status.checked_add(UNLOCKED).unwrap_or(0)],
            &mut [vtable, owner, arrays],
        );
        if copied < STATUS_FIELDS.len() {
            return Err(if copied == 0 {
                "production status vtable mismatch"
            } else {
                "production status equipment modules unreadable"
            });
        }
        *headers = decode_headers(vtables, country, status, &record)?;
    }
    Ok(())
}

fn decode_headers(vtables: &Vtables, country: Country, status: usize, record: &[u8]) -> Result<Headers, &'static str> {
    let word = |offset: usize| u64::from_le_bytes(record[offset..offset + 8].try_into().unwrap());
    if word(0) != vtables.status as u64 {
        return Err("production status vtable mismatch");
    }
    if word(8) != country.pointer as u64 {
        return Err("production status country mismatch");
    }
    let array = |offset: usize| {
        let at = 16 + offset - UNLOCKED;
        Array::from_header(record[at..at + HEADER].try_into().unwrap(), 8)
    };
    Ok(Headers {
        status,
        unlocked: array(UNLOCKED).ok_or("unlocked equipment module array invalid")?,
        newest: array(NEWEST).ok_or("newest equipment module array invalid")?,
    })
}

fn read_unlocks(
    memory: &impl Memory,
    vtables: &Vtables,
    country: u32,
    headers: Headers,
    scratch: &mut Vec<usize>,
) -> Result<Unlocks, &'static str> {
    let mut unlocked = engine_allocation::vec(headers.unlocked.count as usize)
        .map_err(|_| "equipment module allocation failed")?;
    let mut newest = engine_allocation::vec(headers.newest.count as usize)
        .map_err(|_| "equipment module allocation failed")?;
    scratch.clear();
    engine_allocation::reserve(scratch, headers.unlocked.count as usize)
        .map_err(|_| "equipment module allocation failed")?;
    read_tokens(memory, vtables, headers.unlocked, &mut unlocked, Some(scratch))?;
    read_tokens(memory, vtables, headers.newest, &mut newest, None)?;
    scratch.sort_unstable();
    if scratch.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("unlocked equipment modules repeat a module");
    }
    let mut chain_heads = Ok(());
    cpdx_array::pointers(memory, headers.newest, "newest equipment module pointers unreadable", |_, pointer| {
        if scratch.binary_search(&pointer).is_err() {
            chain_heads = Err("a newest equipment module is not unlocked");
        }
        Ok(())
    })?;
    chain_heads?;
    Ok(Unlocks { country, unlocked, newest })
}

const MODULE_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: 12,
}];
const MODULE_LAYOUT: RecordLayout<'static> = RecordLayout::new(&MODULE_FIELDS, 12).expect("valid equipment module layout");

fn read_tokens(
    memory: &impl Memory,
    vtables: &Vtables,
    array: Array,
    tokens: &mut Vec<u32>,
    mut pointers: Option<&mut Vec<usize>>,
) -> Result<(), &'static str> {
    let mut records = [0_u8; cpdx_array::POINTER_PAGE * 12];
    cpdx_array::pointer_pages(memory, array, "equipment module pointers unreadable", |_, page| {
        if page.contains(&0) {
            return Err("equipment module pointer null");
        }
        if memory.copy_records(RecordSources::Pointers(page), &MODULE_LAYOUT, &mut records[..page.len() * 12]) < page.len() {
            return Err("equipment module unreadable");
        }
        for record in records[..page.len() * 12].chunks_exact(12) {
            if u64::from_le_bytes(record[..8].try_into().unwrap()) != vtables.module as u64 {
                return Err("equipment module vtable mismatch");
            }
            tokens.push(u32::from_le_bytes(record[8..12].try_into().unwrap()));
        }
        if let Some(pointers) = pointers.as_deref_mut() {
            pointers.extend_from_slice(page);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ccountry::synthetic::World;

    struct Fixture {
        world: World,
        statuses: [usize; 2],
        modules: Vec<usize>,
    }

    impl Fixture {
        fn new() -> Self {
            let mut world = World::new(0, 2, 0x1600);
            let statuses = [1, 2].map(|slot| {
                let status = world.alloc(0x300);
                world.u64(status, VTABLE_RVA.0 as u64);
                world.u64(status + COUNTRY, world.object(slot) as u64);
                world.u64(world.object(slot) + ccountry::PRODUCTION_STATUS, status as u64);
                status
            });
            let modules = (0..4)
                .map(|index| {
                    let module = world.alloc(0x20);
                    world.u64(module, cequipment_module::VTABLE_RVA.0 as u64);
                    world.u32(module + 8, 0x4000 + index);
                    module
                })
                .collect();
            Self { world, statuses, modules }
        }

        fn grant(&mut self, slot: usize, offset: usize, modules: &[usize]) {
            let data = self.world.alloc(modules.len().max(1) * 8);
            for (index, module) in modules.iter().enumerate() {
                self.world.u64(data + index * 8, self.modules[*module] as u64);
            }
            self.world.array(self.statuses[slot] + offset, data, modules.len() as u32);
        }

        fn refresh(&self, memo: &mut Memo) -> Result<bool, &'static str> {
            memo.refresh(&self.world.memory(), 0, self.world.game_state())
        }
    }

    fn tokens(memo: &Memo) -> Vec<(u32, Vec<u32>, Vec<u32>)> {
        memo.countries()
            .map(|unlocks| (unlocks.country, unlocks.unlocked.clone(), unlocks.newest.clone()))
            .collect()
    }

    #[test]
    fn unlocked_modules_read_as_tokens_and_reread_only_when_a_header_moves() {
        let mut fixture = Fixture::new();
        fixture.grant(0, UNLOCKED, &[0, 1, 2]);
        fixture.grant(0, NEWEST, &[2]);
        let mut memo = Memo::default();
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
        assert_eq!(
            tokens(&memo),
            [(1, vec![0x4000, 0x4001, 0x4002], vec![0x4002]), (2, vec![], vec![])]
        );
        assert_eq!(fixture.refresh(&mut memo), Ok(false));
        fixture.world.u32(fixture.modules[2] + 8, 0x9999);
        assert_eq!(fixture.refresh(&mut memo), Ok(false), "held tokens are reused while both headers stay");
        assert_eq!(tokens(&memo)[0].1[2], 0x4002);
        fixture.grant(1, UNLOCKED, &[3]);
        fixture.grant(1, NEWEST, &[3]);
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
        assert_eq!(tokens(&memo)[0].1[2], 0x4002, "an unmoved country keeps its held tokens");
        assert_eq!(tokens(&memo)[1], (2, vec![0x4003], vec![0x4003]));
        memo.forget();
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
        assert_eq!(tokens(&memo)[0].1[2], 0x9999);
    }

    #[test]
    fn a_wrong_layout_or_foreign_object_refuses_the_read_by_name_and_forgets_the_memo() {
        let mut fixture = Fixture::new();
        fixture.grant(0, UNLOCKED, &[0, 1]);
        fixture.grant(0, NEWEST, &[1]);
        let mut memo = Memo::default();
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
        fixture.grant(0, NEWEST, &[3]);
        assert_eq!(fixture.refresh(&mut memo), Err("a newest equipment module is not unlocked"));
        assert_eq!(memo.countries().len(), 0);
        fixture.grant(0, UNLOCKED, &[0, 1, 1]);
        fixture.grant(0, NEWEST, &[1]);
        assert_eq!(fixture.refresh(&mut memo), Err("unlocked equipment modules repeat a module"));
        fixture.grant(0, UNLOCKED, &[0, 1]);
        fixture.world.u64(fixture.modules[0], 0x1234);
        assert_eq!(fixture.refresh(&mut memo), Err("equipment module vtable mismatch"));
        fixture.world.u64(fixture.modules[0], cequipment_module::VTABLE_RVA.0 as u64);
        fixture.world.u64(fixture.statuses[1] + COUNTRY, fixture.world.object(1) as u64);
        assert_eq!(fixture.refresh(&mut memo), Err("production status country mismatch"));
        fixture.world.u64(fixture.statuses[1] + COUNTRY, fixture.world.object(2) as u64);
        engine_sites::with_synthetic_withheld(cequipment_module::VTABLE_RVA, || {
            assert_eq!(fixture.refresh(&mut memo), Err("equipment module vtable withheld"));
        });
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
    }

    #[test]
    fn a_country_that_leaves_or_returns_changes_the_table() {
        let mut fixture = Fixture::new();
        let mut memo = Memo::default();
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
        let header = fixture.world.game_state() + crate::cgame_state::COUNTRIES - ccountry::synthetic::START;
        let table = u64::from_le_bytes(fixture.world.bytes[header..header + 8].try_into().unwrap()) as usize;
        let second = table + 2 * 8;
        fixture.world.u64(second, 0);
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
        assert_eq!(tokens(&memo).len(), 1);
        assert_eq!(fixture.refresh(&mut memo), Ok(false));
        fixture.world.u64(second, fixture.world.object(2) as u64);
        assert_eq!(fixture.refresh(&mut memo), Ok(true));
        assert_eq!(tokens(&memo).len(), 2);
    }
}
